use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::{FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf},
};
use windows_sys::Win32::{
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ,
    },
    System::{
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};

pub fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}

pub fn same_interactive_session(pid: u32) -> bool {
    let (mut current, mut peer) = (0, 0);
    unsafe {
        ProcessIdToSessionId(std::process::id(), &mut current) != 0
            && ProcessIdToSessionId(pid, &mut peer) != 0
            && current != 0
            && current == peer
    }
}

pub fn open_locked(path: &Path) -> io::Result<Vec<File>> {
    let rejected = || io::Error::from(io::ErrorKind::PermissionDenied);
    if !path.is_absolute() {
        return Err(rejected());
    }
    let mut opened = Vec::new();
    let mut current = PathBuf::new();
    let mut components = path.components().peekable();
    while let Some(component) = components.next() {
        current.push(component);
        match component {
            Component::Prefix(prefix)
                if matches!(
                    prefix.kind(),
                    std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
                ) =>
            {
                continue
            }
            Component::RootDir => continue,
            Component::Normal(_) => {}
            _ => return Err(rejected()),
        }
        let final_component = components.peek().is_none();
        let mut options = OpenOptions::new();
        options.read(true).share_mode(FILE_SHARE_READ).custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT
                | if final_component {
                    0
                } else {
                    FILE_FLAG_BACKUP_SEMANTICS
                },
        );
        if !final_component {
            // FILE_READ_ATTRIBUTES avoids unnecessarily requesting data access on each parent.
            options.access_mode(0x80);
        }
        let handle = options.open(&current)?;
        let info = handle.metadata()?;
        if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || final_component != info.is_file()
        {
            return Err(rejected());
        }
        opened.push(handle);
    }
    if opened.is_empty() {
        return Err(rejected());
    }
    Ok(opened)
}

pub fn verified_parent(pid: u32, expected_name: &str) -> io::Result<(OwnedHandle, Vec<File>)> {
    let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
    if !same_interactive_session(pid) {
        return Err(denied());
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(denied());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(process) };
    let mut name = vec![0; 32768];
    let mut length = name.len() as u32;
    if unsafe { QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut length) } == 0 {
        return Err(denied());
    }
    let actual = PathBuf::from(OsString::from_wide(&name[..length as usize]));
    let expected = std::env::current_exe()?.with_file_name(expected_name);
    let files = open_locked(&actual)?;
    let actual = files.last().ok_or_else(denied)?.metadata()?;
    let expected_files = open_locked(&expected)?;
    let expected = expected_files.last().ok_or_else(denied)?.metadata()?;
    // File IDs distinguish short names and case aliases without resolving a junction.
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    fn identity(file: &File) -> io::Result<(u32, u32, u32)> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ))
    }
    let same_directory = files.len() == expected_files.len()
        && files.iter().zip(&expected_files).all(|(left, right)| {
            identity(left)
                .ok()
                .zip(identity(right).ok())
                .is_some_and(|(a, b)| a == b)
        });
    let same_name = Path::new(&OsString::from_wide(&name[..length as usize]))
        .file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(expected_name));
    if !same_name || !same_directory || actual.len() != expected.len() {
        return Err(denied());
    }
    Ok((handle, files))
}

use tokio::sync::watch;
use windows_sys::Win32::Devices::{
    DeviceAndDriverInstallation::{
        CM_Register_Notification, CM_Unregister_Notification, CM_NOTIFY_ACTION,
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL,
        CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_0_0,
        CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CR_SUCCESS, HCMNOTIFICATION,
    },
    Display::GUID_DEVINTERFACE_DISPLAY_ADAPTER,
};

pub struct DisplayChanges {
    handle: HCMNOTIFICATION,
    sender: *mut watch::Sender<bool>,
    changed: watch::Receiver<bool>,
}

impl DisplayChanges {
    pub fn register() -> io::Result<Self> {
        let (sender, changed) = watch::channel(false);
        let sender = Box::into_raw(Box::new(sender));
        let mut filter = CM_NOTIFY_FILTER {
            cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            ..Default::default()
        };
        filter.u.DeviceInterface = CM_NOTIFY_FILTER_0_0 {
            ClassGuid: GUID_DEVINTERFACE_DISPLAY_ADAPTER,
        };
        let mut handle = std::ptr::null_mut();
        let status = unsafe {
            CM_Register_Notification(&filter, sender.cast(), Some(display_changed), &mut handle)
        };
        if status != CR_SUCCESS {
            unsafe {
                drop(Box::from_raw(sender));
            }
            return Err(io::Error::other(
                "Windows display device notifications unavailable",
            ));
        }
        Ok(Self {
            handle,
            sender,
            changed,
        })
    }

    pub fn changed(&self) -> bool {
        *self.changed.borrow()
    }

    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.changed.clone()
    }

    pub async fn wait(&mut self) {
        let _ = self.changed.wait_for(|changed| *changed).await;
    }
}

impl Drop for DisplayChanges {
    fn drop(&mut self) {
        if unsafe { CM_Unregister_Notification(self.handle) } == CR_SUCCESS {
            unsafe {
                drop(Box::from_raw(self.sender));
            }
        }
    }
}

unsafe extern "system" fn display_changed(
    _: HCMNOTIFICATION,
    context: *const std::ffi::c_void,
    action: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    if matches!(
        action,
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL | CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL
    ) {
        let changed = unsafe { &*context.cast::<watch::Sender<bool>>() };
        changed.send_replace(true);
    }
    0
}

// ============================================================================
// Plugin API v3: 5-Layer Anti-LPE Named Pipe Authentication (Section 4.3)
// ============================================================================

use crate::protocol::v3::{BrokerErrorCodeV3, BrokerMode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    io::{Read, Seek, SeekFrom},
    os::windows::io::AsRawHandle,
    ptr,
};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::{LocalFree, HANDLE},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetSecurityInfo, SE_KERNEL_OBJECT, SDDL_REVISION_1,
        },
        GetTokenInformation, IsWellKnownSid, TokenUser, WinBuiltinAdministratorsSid,
        WinLocalSystemSid, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY,
        TOKEN_USER,
    },
    Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, SYNCHRONIZE},
    System::{
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        RemoteDesktop::WTSGetActiveConsoleSessionId,
        Services::{
            CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
            SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
            SERVICE_STATUS_PROCESS,
        },
    },
};

pub fn random_uuid() -> uuid::Uuid {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let mut hasher = Sha256::new();
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    hasher.update(nanos.to_le_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes)
}

pub const SERVICE_NAME: &str = "MijiaDesktopHardwareControl";
pub const BROKER_MANIFEST_FILE: &str = "hardware-broker.manifest.json";
pub const PORTABLE_PIPE_SDDL: &str = "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)";
pub const SERVICE_PIPE_SDDL: &str = "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrokerManifestV3 {
    pub schema_version: u32,
    pub client_executable: String,
    pub client_sha256: String,
}

impl BrokerManifestV3 {
    pub fn valid(&self) -> bool {
        self.schema_version == 1
            && !self.client_executable.is_empty()
            && !self.client_executable.contains(['\\', '/', ':'])
            && self.client_sha256.len() == 64
            && self
                .client_sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
}

pub struct VerifiedPeerV3 {
    pub pid: u32,
    pub session_id: u32,
    pub sha256: String,
    pub process_handle: OwnedHandle,
    pub locked_files: Vec<File>,
}

pub fn current_session_id() -> Option<u32> {
    let mut id = 0u32;
    (unsafe { ProcessIdToSessionId(std::process::id(), &mut id) } != 0).then_some(id)
}

pub fn process_session_id(pid: u32) -> Option<u32> {
    let mut id = 0u32;
    (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
}

/// Service-mode (Session 0) interactive session check:
/// client session must be non-zero AND match `WTSGetActiveConsoleSessionId()`.
pub fn is_active_interactive_session(pid: u32) -> Option<u32> {
    let session = process_session_id(pid)?;
    let active = unsafe { WTSGetActiveConsoleSessionId() };
    if session == 0 || active == 0xFFFF_FFFF || session != active {
        return None;
    }
    Some(session)
}

pub fn sddl_for_mode(mode: BrokerMode) -> &'static str {
    match mode {
        BrokerMode::Service => SERVICE_PIPE_SDDL,
        BrokerMode::Session | BrokerMode::InteractiveWorker => PORTABLE_PIPE_SDDL,
    }
}

fn current_process_user_sid_string() -> Option<String> {
    let mut token: HANDLE = ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0
        || token.is_null()
    {
        return None;
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut needed = 0u32;
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            ptr::null_mut(),
            0,
            &mut needed,
        );
    }
    if needed == 0 || needed > 4096 {
        return None;
    }
    let mut buf = vec![0u8; needed as usize];
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    } == 0
    {
        return None;
    }
    let user = unsafe { &*(buf.as_ptr().cast::<TOKEN_USER>()) };
    if user.User.Sid.is_null() {
        return None;
    }
    let mut sid_wide: *mut u16 = ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut sid_wide) } == 0 || sid_wide.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while *sid_wide.add(len) != 0 && len < 256 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(sid_wide, len);
        let text = String::from_utf16_lossy(slice);
        LocalFree(sid_wide.cast());
        Some(text)
    }
}

/// Creates a Named Pipe server with strict SDDL and `reject_remote_clients(true)`.
/// Portable / Session / InteractiveWorker pipes also enforce `first_pipe_instance(true)` and `max_instances(1)`.
pub fn create_secured_pipe_server(name: &str, mode: BrokerMode) -> io::Result<NamedPipeServer> {
    // Under Windows split-token UAC, an elevated `--v3-session` broker's default owner SID is
    // BUILTIN\Administrators (`BA`), while its Medium-integrity `mijia-desktop.exe` parent runs as
    // the exact logged-in user SID (`TokenUser`). Appending `(A;;GRGW;;;<TokenUser>)` keeps the
    // pipe owner `BA` (so client reverse owner verification passes) and allows ONLY that same user
    // while still rejecting Network logon (`NU`), remote clients, and non-matching processes.
    let sddl_str = match mode {
        BrokerMode::Session => match current_process_user_sid_string() {
            Some(sid) => format!("{PORTABLE_PIPE_SDDL}(A;;GRGW;;;{sid})"),
            None => sddl_for_mode(mode).to_owned(),
        },
        _ => sddl_for_mode(mode).to_owned(),
    };
    let sddl = wide(&sddl_str);
    let mut sd: *mut c_void = ptr::null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            ptr::null_mut(),
        )
    };
    if ok == 0 || sd.is_null() {
        return Err(io::Error::last_os_error());
    }
    struct SdGuard(*mut c_void);
    impl Drop for SdGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    LocalFree(self.0);
                }
            }
        }
    }
    let _sd_guard = SdGuard(sd);

    let mut sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };

    let mut opts = ServerOptions::new();
    opts.reject_remote_clients(true);
    match mode {
        BrokerMode::Session | BrokerMode::InteractiveWorker => {
            opts.first_pipe_instance(true).max_instances(1);
        }
        BrokerMode::Service => {
            opts.max_instances(8);
        }
    }
    unsafe { opts.create_with_security_attributes_raw(name, (&mut sa as *mut SECURITY_ATTRIBUTES).cast()) }
}

/// Computes lowercase SHA-256 hex directly from an already-locked `File` handle
/// (eliminating TOCTOU races between path validation and hash verification).
pub fn sha256_locked_file(file: &mut File) -> io::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn file_identity(file: &File) -> io::Result<(u32, u32, u32)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}

fn approved_privileged_sid(owner: PSID) -> bool {
    !owner.is_null()
        && unsafe {
            IsWellKnownSid(owner, WinLocalSystemSid) != 0
                || IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0
        }
}

pub fn handle_has_trusted_owner(handle: HANDLE) -> bool {
    let mut descriptor = ptr::null_mut();
    let mut owner: *mut c_void = ptr::null_mut();
    let status = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    let trusted = status == 0 && approved_privileged_sid(owner);
    if !descriptor.is_null() {
        unsafe {
            LocalFree(descriptor.cast());
        }
    }
    trusted
}

/// Reads and verifies `hardware-broker.manifest.json` using `open_locked()` (zero reparse points).
/// When `require_privileged_owner` is true (Service mode), also enforces SYSTEM/Administrators ownership.
pub fn read_verified_manifest(
    manifest_path: &Path,
    require_privileged_owner: bool,
) -> Result<BrokerManifestV3, BrokerErrorCodeV3> {
    let mut files = open_locked(manifest_path).map_err(|_| BrokerErrorCodeV3::DigestMismatch)?;
    let last = files.last_mut().ok_or(BrokerErrorCodeV3::DigestMismatch)?;
    if require_privileged_owner && !handle_has_trusted_owner(last.as_raw_handle()) {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }
    let mut raw = Vec::new();
    last.read_to_end(&mut raw)
        .map_err(|_| BrokerErrorCodeV3::DigestMismatch)?;
    if raw.len() > 8192 {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }
    let manifest: BrokerManifestV3 =
        serde_json::from_slice(&raw).map_err(|_| BrokerErrorCodeV3::DigestMismatch)?;
    if !manifest.valid() {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }
    Ok(manifest)
}

/// Server-side 5-layer verification of a Named Pipe client PID against an expected executable path
/// and optional pinned SHA-256 digest (required in Service mode).
pub fn verify_client_pid(
    client_pid: u32,
    mode: BrokerMode,
    expected_exe_path: &Path,
    expected_sha256: Option<&str>,
) -> Result<VerifiedPeerV3, BrokerErrorCodeV3> {
    if client_pid == 0 {
        return Err(BrokerErrorCodeV3::InvalidTarget);
    }
    let session_id = match mode {
        BrokerMode::Session => {
            if !same_interactive_session(client_pid) {
                return Err(BrokerErrorCodeV3::SessionNotInteractive);
            }
            process_session_id(client_pid).ok_or(BrokerErrorCodeV3::SessionNotInteractive)?
        }
        BrokerMode::Service => {
            is_active_interactive_session(client_pid)
                .ok_or(BrokerErrorCodeV3::SessionNotInteractive)?
        }
        BrokerMode::InteractiveWorker => {
            // InteractiveWorker runs in the active console session and accepts connections
            // from its Session 0 parent service (or same interactive session in offline tests).
            let sid = process_session_id(client_pid)
                .ok_or(BrokerErrorCodeV3::SessionNotInteractive)?;
            if sid != 0 && !same_interactive_session(client_pid) {
                return Err(BrokerErrorCodeV3::SessionNotInteractive);
            }
            sid
        }
    };

    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE,
            0,
            client_pid,
        )
    };
    if process.is_null() {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }
    let process_handle = unsafe { OwnedHandle::from_raw_handle(process) };

    let mut name = vec![0u16; 32768];
    let mut length = name.len() as u32;
    if unsafe { QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut length) } == 0 {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }
    let actual_path = PathBuf::from(OsString::from_wide(&name[..length as usize]));

    // Layer 3: open_locked rejects any symlink / junction reparse point on every path component.
    let mut actual_files =
        open_locked(&actual_path).map_err(|_| BrokerErrorCodeV3::DigestMismatch)?;
    let expected_files =
        open_locked(expected_exe_path).map_err(|_| BrokerErrorCodeV3::DigestMismatch)?;

    let expected_name = expected_exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(BrokerErrorCodeV3::DigestMismatch)?;
    let same_name = actual_path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(expected_name));
    if !same_name || actual_files.len() != expected_files.len() {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }
    let same_volume_and_index = actual_files.iter().zip(&expected_files).all(|(left, right)| {
        file_identity(left)
            .ok()
            .zip(file_identity(right).ok())
            .is_some_and(|(a, b)| a == b)
    });
    if !same_volume_and_index {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }

    let actual_len = actual_files
        .last()
        .and_then(|f| f.metadata().ok())
        .map(|m| m.len())
        .ok_or(BrokerErrorCodeV3::DigestMismatch)?;
    let expected_len = expected_files
        .last()
        .and_then(|f| f.metadata().ok())
        .map(|m| m.len())
        .ok_or(BrokerErrorCodeV3::DigestMismatch)?;
    if actual_len != expected_len {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }

    // Layer 4: hash the already-locked file handle (zero TOCTOU).
    let actual_sha256 = sha256_locked_file(actual_files.last_mut().unwrap())
        .map_err(|_| BrokerErrorCodeV3::DigestMismatch)?;
    if let Some(pinned) = expected_sha256 {
        if !actual_sha256.eq_ignore_ascii_case(pinned) {
            return Err(BrokerErrorCodeV3::DigestMismatch);
        }
    }

    Ok(VerifiedPeerV3 {
        pid: client_pid,
        session_id,
        sha256: actual_sha256,
        process_handle,
        locked_files: actual_files,
    })
}

/// Server-side verification extracting `GetNamedPipeClientProcessId` from a live pipe server handle.
pub fn verify_pipe_client(
    pipe_handle: HANDLE,
    mode: BrokerMode,
    expected_exe_path: &Path,
    expected_sha256: Option<&str>,
) -> Result<VerifiedPeerV3, BrokerErrorCodeV3> {
    let mut client_pid = 0u32;
    if unsafe { GetNamedPipeClientProcessId(pipe_handle, &mut client_pid) } == 0 {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }
    verify_client_pid(client_pid, mode, expected_exe_path, expected_sha256)
}

/// Queries the running PID of a Windows service from SCM (`OpenSCManagerW` + `QueryServiceStatusEx`).
pub fn query_service_pid(service_name: &str) -> Option<u32> {
    struct ScHandle(windows_sys::Win32::System::Services::SC_HANDLE);
    impl Drop for ScHandle {
        fn drop(&mut self) {
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
    let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return None;
    }
    let scm = ScHandle(scm);
    let name = wide(service_name);
    let service = unsafe { OpenServiceW(scm.0, name.as_ptr(), SERVICE_QUERY_STATUS) };
    if service.is_null() {
        return None;
    }
    let service = ScHandle(service);
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    let ok = unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
            std::mem::size_of_val(&status) as u32,
            &mut needed,
        )
    };
    (ok != 0 && status.dwCurrentState == SERVICE_RUNNING && status.dwProcessId != 0)
        .then_some(status.dwProcessId)
}

/// Client-side reverse verification of the Broker Named Pipe server (Section 4.3 item 3):
/// `GetNamedPipeServerProcessId` + `trusted_owner` (SYSTEM/Administrators) + SCM PID cross-check.
pub fn verify_server_pipe_owner(
    pipe_handle: HANDLE,
    expected_service_name: Option<&str>,
) -> Result<u32, BrokerErrorCodeV3> {
    let mut server_pid = 0u32;
    if unsafe { GetNamedPipeServerProcessId(pipe_handle, &mut server_pid) } == 0 || server_pid == 0
    {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }
    if !handle_has_trusted_owner(pipe_handle) {
        return Err(BrokerErrorCodeV3::DigestMismatch);
    }
    if let Some(svc) = expected_service_name {
        if query_service_pid(svc) != Some(server_pid) {
            return Err(BrokerErrorCodeV3::DigestMismatch);
        }
    }
    Ok(server_pid)
}

/// Like `verified_parent`, but opens the parent handle with `SYNCHRONIZE` permission so Watchdog
/// can `WaitForSingleObject` for millisecond crash detection, and optionally permits Session 0 parent
/// (when Watchdog or `--interactive-worker` is launched by the `MijiaDesktopHardwareControl` service).
pub fn verified_parent_with_sync(
    pid: u32,
    expected_name: &str,
    allow_session0_parent: bool,
) -> io::Result<(OwnedHandle, Vec<File>)> {
    let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
    let session_ok = if allow_session0_parent {
        process_session_id(pid).is_some()
            && (same_interactive_session(pid) || process_session_id(pid) == Some(0))
    } else {
        same_interactive_session(pid)
    };
    if !session_ok {
        return Err(denied());
    }
    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE,
            0,
            pid,
        )
    };
    if process.is_null() {
        return Err(denied());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(process) };
    let mut name = vec![0u16; 32768];
    let mut length = name.len() as u32;
    if unsafe { QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut length) } == 0 {
        return Err(denied());
    }
    let actual = PathBuf::from(OsString::from_wide(&name[..length as usize]));
    let expected = std::env::current_exe()?.with_file_name(expected_name);
    let files = open_locked(&actual)?;
    let actual_meta = files.last().ok_or_else(denied)?.metadata()?;
    let expected_files = open_locked(&expected)?;
    let expected_meta = expected_files.last().ok_or_else(denied)?.metadata()?;
    let same_directory = files.len() == expected_files.len()
        && files.iter().zip(&expected_files).all(|(left, right)| {
            file_identity(left)
                .ok()
                .zip(file_identity(right).ok())
                .is_some_and(|(a, b)| a == b)
        });
    let same_name = actual
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(expected_name));
    if !same_name || !same_directory || actual_meta.len() != expected_meta.len() {
        return Err(denied());
    }
    Ok((handle, files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::windows::named_pipe::ClientOptions;

    #[tokio::test]
    async fn secured_pipe_rejects_mismatched_path_and_digest_and_accepts_pinned_self() {
        let exe = std::env::current_exe().unwrap();
        let mut locked = open_locked(&exe).unwrap();
        let real_sha = sha256_locked_file(locked.last_mut().unwrap()).unwrap();
        drop(locked);

        let pipe_name = format!(r"\\.\pipe\mijia-peer-test-{}", random_uuid());
        let server = create_secured_pipe_server(&pipe_name, BrokerMode::Session).unwrap();

        let client_pipe = pipe_name.clone();
        let client_task = tokio::spawn(async move {
            ClientOptions::new().open(&client_pipe).unwrap()
        });
        server.connect().await.unwrap();
        let _client = client_task.await.unwrap();

        // 1. Exact path + exact SHA-256 passes.
        let verified = verify_pipe_client(
            server.as_raw_handle(),
            BrokerMode::Session,
            &exe,
            Some(&real_sha),
        )
        .expect("matching path and SHA-256 must pass");
        assert_eq!(verified.pid, std::process::id());
        assert_eq!(verified.sha256, real_sha);

        // 2. Wrong pinned SHA-256 is 100% rejected with DigestMismatch.
        let wrong_sha = "0".repeat(64);
        assert_eq!(
            verify_pipe_client(
                server.as_raw_handle(),
                BrokerMode::Session,
                &exe,
                Some(&wrong_sha),
            )
            .err(),
            Some(BrokerErrorCodeV3::DigestMismatch)
        );

        // 3. Unauthorized executable path (different file) is 100% rejected.
        let temp_dir = std::env::temp_dir().join(format!("mijia-peer-{}", random_uuid()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let decoy = temp_dir.join("mijia-desktop.exe");
        std::fs::write(&decoy, b"decoy-binary").unwrap();
        assert_eq!(
            verify_pipe_client(server.as_raw_handle(), BrokerMode::Session, &decoy, None).err(),
            Some(BrokerErrorCodeV3::DigestMismatch)
        );
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn open_locked_blocks_directory_junction_hijacking() {
        let base = std::env::temp_dir().join(format!("mijia-junction-{}", random_uuid()));
        let real_dir = base.join("real");
        let link_dir = base.join("junction");
        std::fs::create_dir_all(&real_dir).unwrap();
        let real_file = real_dir.join("mijia-desktop.exe");
        std::fs::write(&real_file, b"payload").unwrap();

        // Create an NTFS directory junction (works without admin rights via cmd `mklink /J`).
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link_dir.to_string_lossy(),
                &real_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");

        let hijacked_path = link_dir.join("mijia-desktop.exe");
        assert!(open_locked(&real_file).is_ok());
        assert_eq!(
            open_locked(&hijacked_path).err().map(|e| e.kind()),
            Some(io::ErrorKind::PermissionDenied),
            "open_locked MUST reject NTFS junction / reparse point hijacking"
        );

        let _ = std::process::Command::new("cmd")
            .args(["/C", "rmdir", &link_dir.to_string_lossy()])
            .status();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sddl_strings_match_architecture_plan_exact_spec() {
        assert_eq!(
            sddl_for_mode(BrokerMode::Session),
            "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)"
        );
        assert_eq!(
            sddl_for_mode(BrokerMode::Service),
            "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)"
        );
    }
}
