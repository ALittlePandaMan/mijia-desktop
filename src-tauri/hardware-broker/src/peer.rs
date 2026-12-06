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
        Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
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
