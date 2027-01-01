//! Windows Service (`MijiaDesktopHardwareControl`), Session 0 driver probe & zero-UAC
//! interactive trampoline proxy (ADR-05), and hardened v3 broker connection server.
//!
//! Safety guarantees enforced here:
//! - Win32 global bus mutexes (`Win32MutexGuard`) are ONLY acquired inside synchronous
//!   `tokio::task::spawn_blocking` closures and NEVER held across `.await` or Watchdog IPC.
//! - Every manual fan write (`FanMode = 1` OR direct `FanTargetPercent`) MUST arm Watchdog
//!   first and verify `accepted == true` before touching the GPU fan driver.
//! - Active connection loops monitor `shutdown` (`SERVICE_CONTROL_STOP` / `PRESHUTDOWN`),
//!   S0ix `PowerEvent::Suspend/Resume`, and 2-second `ThermalAndSensorGuard` polls inside
//!   `tokio::select!` (with pinned read future so partial frames are never corrupted).
use crate::{
    bus_lock::{
        required_mutexes_for_bus, win32 as bus_win32, BusContentionTracker, BusLockError,
        HardwareLeaseTable,
    },
    gpu::{self, Control, GpuDevice, GpuFanControl, GpuMetric},
    peer,
    protocol::{
        self,
        v3::{
            BrokerCommandV3, BrokerErrorCodeV3, BrokerHandshakeV3, BrokerMode, BrokerReplyV3,
            BrokerRequestV3, HardwareBusKind, HardwareLeaseKey, HardwareRestoreAction,
            HardwareRestorePlan, HardwareTargetV3, RestoreTriggerReason, WatchdogCommandV3,
            BUS_MUTEX_TIMEOUT_MS, PROTOCOL_VERSION_V3, SERVICE_PIPE_NAME_V3,
            WATCHDOG_GRACEFUL_EXIT_TIMEOUT_MS,
        },
    },
    recovery_v3::{
        validate_write_bounds, BrokerPowerSignals, PowerEvent, ThermalAndSensorGuard,
        ThermalTelemetrySample, WatchdogV3,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ffi::c_void,
    future::Future,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    pin::Pin,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::windows::named_pipe::ClientOptions,
    sync::{broadcast, Notify},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FreeLibrary, GetLastError, LocalFree, HANDLE, WAIT_OBJECT_0},
    Security::{
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW,
            SDDL_REVISION_1, SE_FILE_OBJECT,
        },
        DuplicateTokenEx, GetSecurityDescriptorDacl, SecurityImpersonation, SetTokenInformation,
        TokenPrimary, TokenSessionId, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_ALL_ACCESS, TOKEN_ASSIGN_PRIMARY,
        TOKEN_DUPLICATE, TOKEN_QUERY,
    },
    Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT},
    System::{
        LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
        RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken},
        Services::{
            ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
            CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
            RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW,
            StartServiceW, SC_MANAGER_ALL_ACCESS, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
            SERVICE_ACCEPT_POWEREVENT, SERVICE_ACCEPT_PRESHUTDOWN, SERVICE_ACCEPT_STOP,
            SERVICE_ALL_ACCESS, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONTROL_INTERROGATE,
            SERVICE_CONTROL_POWEREVENT, SERVICE_CONTROL_PRESHUTDOWN, SERVICE_CONTROL_STOP,
            SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_NO_CHANGE,
            SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS,
            SERVICE_STATUS_HANDLE, SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOPPED,
            SERVICE_STOP_PENDING, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
        },
        Threading::{
            CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken,
            TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_INFORMATION,
            STARTUPINFOW,
        },
    },
    UI::WindowsAndMessaging::{PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND},
};

const MANIFEST_PROTECTED_SDDL: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;BU)";

/// Read-only Session 0 driver capability probe report (`--probe-session0`).
/// Never writes to any hardware device; used for Phase 3A Spike verification and automatic
/// Session 0 -> Interactive Worker trampoline fallback (ADR-05).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session0ProbeReport {
    pub session_id: u32,
    pub is_session0: bool,
    pub active_console_session_id: Option<u32>,
    pub nvml_available: bool,
    pub amd_adlx_available: bool,
    pub intel_igcl_available: bool,
    pub detected_gpu_count: usize,
    pub needs_interactive_trampoline: bool,
}

fn can_load_system_dll(name: &str) -> bool {
    let w = peer::wide(name);
    let h = unsafe { LoadLibraryExW(w.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if h.is_null() {
        return false;
    }
    unsafe {
        FreeLibrary(h);
    }
    true
}

/// Performs a strictly read-only Session 0 driver availability probe (zero writes).
pub fn probe_session0_drivers() -> Session0ProbeReport {
    let session_id = peer::current_session_id().unwrap_or(0);
    let is_session0 = session_id == 0;
    let active_raw = unsafe { WTSGetActiveConsoleSessionId() };
    let active_console_session_id = (active_raw != 0xFFFF_FFFF).then_some(active_raw);

    let nvml_available = can_load_system_dll("nvml.dll");
    let amd_adlx_available =
        can_load_system_dll("amdadlx64.dll") || can_load_system_dll("atiadlxx.dll");
    let intel_igcl_available =
        can_load_system_dll("ControlLib.dll") || can_load_system_dll("ControlLib32.dll");
    let detected_gpu_count = gpu::inventory().len();

    let any_vendor_dll = nvml_available || amd_adlx_available || intel_igcl_available;
    let needs_interactive_trampoline = is_session0 && any_vendor_dll && detected_gpu_count == 0;

    Session0ProbeReport {
        session_id,
        is_session0,
        active_console_session_id,
        nvml_available,
        amd_adlx_available,
        intel_igcl_available,
        detected_gpu_count,
        needs_interactive_trampoline,
    }
}

/// Handle for a spawned Session 0 -> Interactive Worker process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnedInteractiveWorker {
    pub pipe_id: uuid::Uuid,
    pub pid: u32,
}

/// Abstraction for ADR-05 Session 0 -> Interactive Desktop zero-UAC trampoline.
pub trait InteractiveTrampoline: Send + Sync {
    fn spawn_interactive_worker(&self, pipe_id: uuid::Uuid) -> io::Result<u32>;
}

/// Native Windows Session 0 trampoline using `WTSGetActiveConsoleSessionId` +
/// `WTSQueryUserToken` / `DuplicateTokenEx` + `SetTokenInformation(TokenSessionId)` +
/// `CreateProcessAsUserW` launching same-binary `mijia-hardware-broker.exe --interactive-worker`.
#[derive(Default)]
pub struct Win32Session0Trampoline {
    // Keep the original process object alive through handshake and cleanup.
    worker: Mutex<Option<OwnedHandle>>,
}

impl InteractiveTrampoline for Win32Session0Trampoline {
    fn spawn_interactive_worker(&self, pipe_id: uuid::Uuid) -> io::Result<u32> {
        let session_id = unsafe { WTSGetActiveConsoleSessionId() };
        if session_id == 0 || session_id == 0xFFFF_FFFF {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "No active interactive desktop console session available",
            ));
        }

        let executable = std::env::current_exe()?;
        let _locked = peer::open_locked(&executable)?;

        let mut user_token: HANDLE = ptr::null_mut();
        let has_user = unsafe { WTSQueryUserToken(session_id, &mut user_token) != 0 };
        if has_user && !user_token.is_null() {
            unsafe {
                CloseHandle(user_token);
            }
        }

        let mut self_token: HANDLE = ptr::null_mut();
        if unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_QUERY,
                &mut self_token,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let self_token = unsafe { OwnedHandle::from_raw_handle(self_token) };

        let mut primary: HANDLE = ptr::null_mut();
        if unsafe {
            DuplicateTokenEx(
                self_token.as_raw_handle(),
                TOKEN_ALL_ACCESS,
                ptr::null(),
                SecurityImpersonation,
                TokenPrimary,
                &mut primary,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let primary = unsafe { OwnedHandle::from_raw_handle(primary) };

        let mut target_session = session_id;
        if unsafe {
            SetTokenInformation(
                primary.as_raw_handle(),
                TokenSessionId,
                (&mut target_session as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }

        let cmd_line = format!(
            "\"{}\" --interactive-worker {} {}",
            executable.display(),
            pipe_id,
            std::process::id()
        );
        let mut cmd_wide = peer::wide(cmd_line);
        let app_wide = peer::wide(&executable);
        let desktop_wide = peer::wide(r"winsta0\default");

        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.lpDesktop = desktop_wide.as_ptr() as *mut u16;
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };

        let created = unsafe {
            CreateProcessAsUserW(
                primary.as_raw_handle(),
                app_wide.as_ptr(),
                cmd_wide.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                CREATE_NO_WINDOW,
                ptr::null(),
                ptr::null(),
                &si,
                &mut pi,
            )
        };
        if created == 0 {
            return Err(io::Error::last_os_error());
        }
        let child_pid = pi.dwProcessId;
        unsafe {
            CloseHandle(pi.hThread);
            *self.worker.lock().unwrap() = Some(OwnedHandle::from_raw_handle(pi.hProcess));
        }
        Ok(child_pid)
    }
}

/// Decides whether Session 0 should run hardware operations in-process or delegate via the
/// zero-UAC interactive trampoline (ADR-05), preserving the `pipe_id` + `pid` for proxying.
pub fn decide_trampoline_fallback(
    report: &Session0ProbeReport,
    trampoline: &dyn InteractiveTrampoline,
) -> io::Result<Option<SpawnedInteractiveWorker>> {
    if !report.needs_interactive_trampoline {
        return Ok(None);
    }
    let pipe_id = peer::random_uuid();
    let pid = trampoline.spawn_interactive_worker(pipe_id)?;
    Ok(Some(SpawnedInteractiveWorker { pipe_id, pid }))
}

async fn shutdown_worker<W: AsyncRead + AsyncWrite + Unpin>(
    wire: &mut W,
    last_sequence: u32,
    reason: &str,
) -> io::Result<()> {
    let sequence = last_sequence.saturating_add(1);
    tokio::time::timeout(Duration::from_millis(1500), async {
        protocol::write(
            wire,
            &BrokerCommandV3::Shutdown {
                sequence,
                reason: reason.into(),
            },
        )
        .await?;
        let reply: BrokerReplyV3 = protocol::read(wire).await?;
        if reply.sequence != sequence || !reply.accepted {
            return Err(io::Error::other("worker restoration not confirmed"));
        }
        Ok(())
    })
    .await?
}

/// Transparently forwards authenticated client `BrokerCommandV3` frames to an `--interactive-worker`
/// stream and returns each `BrokerReplyV3` back to the client, honoring `shutdown` & `PowerEvent`.
pub async fn proxy_v3_stream<C, W>(
    mut client_wire: C,
    mut worker_wire: W,
    shutdown: Arc<StopSignal>,
    power_rx: &mut broadcast::Receiver<PowerEvent>,
) -> io::Result<()>
where
    C: AsyncRead + AsyncWrite + Unpin,
    W: AsyncRead + AsyncWrite + Unpin,
{
    let mut last_seq = 0u32;
    loop {
        let cmd_opt = {
            let read_fut = protocol::read::<BrokerCommandV3>(&mut client_wire);
            tokio::pin!(read_fut);
            loop {
                tokio::select! {
                    biased;
                    _ = shutdown.notified() => {
                        return shutdown_worker(&mut worker_wire, last_seq, "serviceStopOrPreshutdown").await;
                    }
                    ev = power_rx.recv() => {
                        if !matches!(ev, Ok(PowerEvent::Resume)) {
                            return shutdown_worker(&mut worker_wire, last_seq, "powerSuspend").await;
                        }
                    }
                    res = &mut read_fut => break res,
                }
            }
        };

        let cmd = match cmd_opt {
            Ok(c) => c,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        last_seq = cmd.sequence();
        let is_shutdown = matches!(cmd, BrokerCommandV3::Shutdown { .. });
        protocol::write(&mut worker_wire, &cmd).await?;
        let reply: BrokerReplyV3 =
            tokio::time::timeout(Duration::from_secs(6), protocol::read(&mut worker_wire))
                .await??;
        if reply.sequence != last_seq {
            return Err(io::ErrorKind::InvalidData.into());
        }
        protocol::write(&mut client_wire, &reply).await?;
        if is_shutdown {
            return if reply.accepted {
                Ok(())
            } else {
                Err(io::Error::other("worker restoration not confirmed"))
            };
        }
    }
}

/// Builds a self-authenticated `BrokerHandshakeV3` for the Windows Service connecting to its
/// own `--interactive-worker` child process (using the service's own PID, session ID, and
/// locked executable SHA-256 rather than forwarding the desktop client's handshake).
pub fn build_self_trampoline_handshake(plugin_id: &str) -> io::Result<BrokerHandshakeV3> {
    let exe = std::env::current_exe()?;
    let mut locked = peer::open_locked(&exe)?;
    let sha256 = peer::sha256_locked_file(locked.last_mut().unwrap())?;
    let session_id = peer::current_session_id()
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "unknown session id"))?;
    let hs = BrokerHandshakeV3 {
        protocol_version: PROTOCOL_VERSION_V3,
        mode: BrokerMode::InteractiveWorker,
        client_pid: std::process::id(),
        client_session_id: session_id,
        client_sha256: sha256,
        plugin_id: plugin_id.to_owned(),
    };
    hs.validate()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid self handshake"))?;
    Ok(hs)
}

async fn connect_trampoline_worker(
    worker: &SpawnedInteractiveWorker,
    plugin_id: &str,
) -> io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    let pipe_name = protocol::pipe_name(worker.pipe_id);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut client = loop {
        match ClientOptions::new()
            .security_qos_flags(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT)
            .open(&pipe_name)
        {
            Ok(c) => break c,
            Err(_) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) => return Err(e),
        }
    };
    let pid = peer::verify_server_pipe_owner(client.as_raw_handle(), None)
        .map_err(|_| io::Error::from(io::ErrorKind::PermissionDenied))?;
    if pid != worker.pid {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let worker_hs = build_self_trampoline_handshake(plugin_id)?;
    protocol::write(&mut client, &worker_hs).await?;
    let reply: BrokerReplyV3 =
        tokio::time::timeout(Duration::from_secs(5), protocol::read(&mut client)).await??;
    if reply.sequence != 0 || !reply.accepted {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    Ok(client)
}

fn wait_for_worker(process: OwnedHandle, timeout_ms: u32) -> io::Result<()> {
    let handle = process.as_raw_handle();
    let wait = unsafe { WaitForSingleObject(handle, timeout_ms) };
    if wait != WAIT_OBJECT_0 {
        unsafe {
            let _ = TerminateProcess(handle, 1);
            let _ = WaitForSingleObject(handle, 1000);
        }
        return Err(io::ErrorKind::TimedOut.into());
    }
    let mut status = 0;
    if unsafe { GetExitCodeProcess(handle, &mut status) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if status != 0 {
        return Err(io::Error::other("worker cleanup failed"));
    }
    Ok(())
}

// ============================================================================
// Service Registration, Protected Manifest Pinning, and Clean Stop/Uninstall
// ============================================================================

struct ScHandle(windows_sys::Win32::System::Services::SC_HANDLE);
impl Drop for ScHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
}

fn apply_protected_manifest_acl(path: &Path) -> io::Result<()> {
    let sddl = peer::wide(MANIFEST_PROTECTED_SDDL);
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
    let mut present = 0i32;
    let mut defaulted = 0i32;
    let mut dacl = ptr::null_mut();
    let got = unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) };
    let res = if got != 0 && present != 0 {
        let mut wide_path = peer::wide(path);
        let status = unsafe {
            SetNamedSecurityInfoW(
                wide_path.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                dacl,
                ptr::null_mut(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    } else {
        Err(io::Error::last_os_error())
    };
    unsafe {
        LocalFree(sd);
    }
    res
}

/// Writes SHA-256 pinned `hardware-broker.manifest.json` next to the broker executable and
/// installs/updates/starts the optional `MijiaDesktopHardwareControl` Windows service.
pub fn install_service(client_exe_path: &Path) -> io::Result<()> {
    let broker_exe = std::env::current_exe()?;
    let _locked_broker = peer::open_locked(&broker_exe)?;
    let mut locked_client = peer::open_locked(client_exe_path)?;
    let client_sha256 = peer::sha256_locked_file(locked_client.last_mut().unwrap())?;
    let client_name = client_exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid client executable"))?
        .to_owned();

    stop_service()?;
    let manifest = peer::BrokerManifestV3 {
        schema_version: 1,
        client_executable: client_name,
        client_sha256,
    };
    let manifest_path = broker_exe.with_file_name(peer::BROKER_MANIFEST_FILE);
    let tmp = manifest_path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(&manifest).map_err(io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &manifest_path)?;
    apply_protected_manifest_acl(&manifest_path)?;

    let scm_raw = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_ALL_ACCESS) };
    if scm_raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let scm = ScHandle(scm_raw);
    let svc_name = peer::wide(peer::SERVICE_NAME);
    let display_name = peer::wide("Mijia Desktop Hardware Control");
    let bin_path = peer::wide(format!("\"{}\" --service", broker_exe.display()));

    let existing = unsafe { OpenServiceW(scm.0, svc_name.as_ptr(), SERVICE_ALL_ACCESS) };
    let svc = if !existing.is_null() {
        let handle = ScHandle(existing);
        // Always update lpBinaryPathName so relocating/reinstalling the app never points at an old exe!
        let changed = unsafe {
            ChangeServiceConfigW(
                handle.0,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_DEMAND_START,
                SERVICE_ERROR_NORMAL,
                bin_path.as_ptr(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                display_name.as_ptr(),
            )
        };
        if changed == 0 {
            let changed = unsafe {
                ChangeServiceConfigW(
                    handle.0,
                    SERVICE_NO_CHANGE,
                    SERVICE_NO_CHANGE,
                    SERVICE_NO_CHANGE,
                    bin_path.as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                )
            };
            if changed == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        handle
    } else {
        let created = unsafe {
            CreateServiceW(
                scm.0,
                svc_name.as_ptr(),
                display_name.as_ptr(),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_DEMAND_START,
                SERVICE_ERROR_NORMAL,
                bin_path.as_ptr(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
            )
        };
        if created.is_null() {
            return Err(io::Error::last_os_error());
        }
        ScHandle(created)
    };

    let mut desc_text =
        peer::wide("Optional local hardware control broker for Mijia Desktop Plugin API v3.");
    let desc = SERVICE_DESCRIPTIONW {
        lpDescription: desc_text.as_mut_ptr(),
    };
    unsafe {
        ChangeServiceConfig2W(
            svc.0,
            SERVICE_CONFIG_DESCRIPTION,
            (&desc as *const SERVICE_DESCRIPTIONW).cast(),
        );
    }

    let started = unsafe { StartServiceW(svc.0, 0, ptr::null()) };
    if started == 0 {
        let err = unsafe { GetLastError() };
        if err != 1056 {
            return Err(io::Error::from_raw_os_error(err as i32));
        }
    }
    Ok(())
}

/// Stops `MijiaDesktopHardwareControl` and waits up to 10s until `SERVICE_STOPPED`.
fn open_control_service(access: u32) -> io::Result<Option<ScHandle>> {
    let raw = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let scm = ScHandle(raw);
    let name = peer::wide(peer::SERVICE_NAME);
    let svc = unsafe { OpenServiceW(scm.0, name.as_ptr(), access) };
    if !svc.is_null() {
        return Ok(Some(ScHandle(svc)));
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error()
        == Some(windows_sys::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST as i32)
    {
        Ok(None)
    } else {
        Err(error)
    }
}

pub fn stop_service() -> io::Result<()> {
    let Some(svc) = open_control_service(SERVICE_STOP | SERVICE_QUERY_STATUS)? else {
        return Ok(());
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut requested = false;
    let mut observed_active = false;
    while Instant::now() < deadline {
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        if unsafe {
            QueryServiceStatusEx(
                svc.0,
                SC_STATUS_PROCESS_INFO,
                (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
                std::mem::size_of_val(&status) as u32,
                &mut needed,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if status.dwCurrentState == SERVICE_STOPPED {
            return if observed_active && status.dwWin32ExitCode != 0 {
                Err(io::Error::from_raw_os_error(status.dwWin32ExitCode as i32))
            } else {
                Ok(())
            };
        }
        observed_active = true;
        if !requested
            && status.dwCurrentState != SERVICE_STOP_PENDING
            && status.dwCurrentState != SERVICE_START_PENDING
        {
            let mut reply = SERVICE_STATUS::default();
            if unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut reply) } == 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error()
                    != Some(windows_sys::Win32::Foundation::ERROR_SERVICE_NOT_ACTIVE as i32)
                {
                    return Err(e);
                }
            }
            requested = true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(io::ErrorKind::TimedOut.into())
}

pub fn remove_service() -> io::Result<()> {
    stop_service()?;
    if let Some(svc) = open_control_service(SERVICE_ALL_ACCESS)? {
        if unsafe { DeleteService(svc.0) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let path = std::env::current_exe()?.with_file_name(peer::BROKER_MANIFEST_FILE);
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

// ============================================================================
// Hardware driver abstraction
// ============================================================================

/// Pluggable synchronous hardware driver invoked ONLY inside `spawn_blocking`.
/// `NativeHardwareDriverV3` acquires the PC global bus mutex inside each synchronous call and
/// releases it before returning, so a Win32 mutex handle NEVER crosses an `.await` boundary.
pub trait HardwareDriverV3: Send + Sync + 'static {
    fn write_gpu_power(
        &self,
        device: &GpuDevice,
        control: Control,
        watts: i32,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3>;

    fn write_gpu_temp_limit(
        &self,
        device: &GpuDevice,
        celsius: i32,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3>;

    fn write_gpu_fan(
        &self,
        device: &GpuDevice,
        fan: u8,
        control: GpuFanControl,
        val: i32,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3>;

    fn restore_gpu_fan(&self, device: &GpuDevice, fan: u8) -> bool;

    fn sample_gpu_thermal(&self, device: &GpuDevice) -> ThermalTelemetrySample;

    fn write_motherboard_pwm(
        &self,
        chip_id: &str,
        channel: u8,
        percent: i32,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3>;

    fn write_wmi_channel(
        &self,
        namespace: &str,
        channel: &str,
        value: &Value,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3>;
}

#[derive(Default)]
pub struct NativeHardwareDriverV3;

fn with_bus_lock<T>(
    bus: HardwareBusKind,
    op: impl FnOnce() -> Result<T, BrokerErrorCodeV3>,
) -> Result<T, BrokerErrorCodeV3> {
    let _guard =
        bus_win32::acquire_ordered_global(required_mutexes_for_bus(bus), BUS_MUTEX_TIMEOUT_MS)
            .map_err(|e: BusLockError| e.broker_error_code())?;
    op()
}

impl HardwareDriverV3 for NativeHardwareDriverV3 {
    fn write_gpu_power(
        &self,
        device: &GpuDevice,
        control: Control,
        watts: i32,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3> {
        with_bus_lock(HardwareBusKind::Gpu, || {
            let bounds =
                gpu::power(control, device, None).ok_or(BrokerErrorCodeV3::DriverUnavailable)?;
            validate_write_bounds(watts, bounds.min, bounds.max, bounds.step, power_suspended)?;
            gpu::power(control, device, Some(watts)).ok_or(BrokerErrorCodeV3::DriverUnavailable)?;
            Ok(Some(Value::from(watts)))
        })
    }

    fn write_gpu_temp_limit(
        &self,
        _device: &GpuDevice,
        _celsius: i32,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3> {
        if power_suspended {
            return Err(BrokerErrorCodeV3::PowerSuspended);
        }
        Err(BrokerErrorCodeV3::DriverUnavailable)
    }

    fn write_gpu_fan(
        &self,
        device: &GpuDevice,
        fan: u8,
        control: GpuFanControl,
        val: i32,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3> {
        with_bus_lock(HardwareBusKind::Gpu, || {
            if power_suspended {
                return Err(BrokerErrorCodeV3::PowerSuspended);
            }
            match control {
                GpuFanControl::FanMode if val == 1 => {
                    gpu::fan_write(device, fan, None)
                        .ok_or(BrokerErrorCodeV3::DriverUnavailable)?;
                    Ok(Some(serde_json::json!({ "mode": "manual" })))
                }
                GpuFanControl::FanTargetPercent => {
                    validate_write_bounds(val, 1, 100, 1, power_suspended)?;
                    gpu::fan_write(device, fan, Some(val))
                        .ok_or(BrokerErrorCodeV3::DriverUnavailable)?;
                    Ok(Some(
                        serde_json::json!({ "mode": "manual", "percent": val }),
                    ))
                }
                _ => Err(BrokerErrorCodeV3::InvalidTarget),
            }
        })
    }

    fn restore_gpu_fan(&self, device: &GpuDevice, fan: u8) -> bool {
        with_bus_lock(HardwareBusKind::Gpu, || Ok(gpu::fan_restore(device, fan))).unwrap_or(false)
    }

    fn sample_gpu_thermal(&self, device: &GpuDevice) -> ThermalTelemetrySample {
        // Strictly read-only temperature polling under global PCI mutex.
        let temp = with_bus_lock(HardwareBusKind::Gpu, || {
            Ok(gpu::read(device, GpuMetric::Temperature, 0))
        })
        .ok()
        .flatten();
        ThermalTelemetrySample {
            gpu_core_c: temp,
            gpu_hotspot_c: None,
            cpu_c: None,
        }
    }

    fn write_motherboard_pwm(
        &self,
        _chip_id: &str,
        _channel: u8,
        _percent: i32,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3> {
        if power_suspended {
            return Err(BrokerErrorCodeV3::PowerSuspended);
        }
        Err(BrokerErrorCodeV3::DriverUnavailable)
    }

    fn write_wmi_channel(
        &self,
        _namespace: &str,
        _channel: &str,
        _value: &Value,
        power_suspended: bool,
    ) -> Result<Option<Value>, BrokerErrorCodeV3> {
        if power_suspended {
            return Err(BrokerErrorCodeV3::PowerSuspended);
        }
        Err(BrokerErrorCodeV3::DriverUnavailable)
    }
}

/// Async Watchdog command transport implemented both by real `WatchdogV3` child process and
/// by in-memory `tokio::io::duplex` streams feeding `run_watchdog_v3_loop` in offline tests.
pub trait WatchdogClientV3: Send {
    fn send_watchdog_command<'a>(
        &'a mut self,
        cmd: WatchdogCommandV3,
    ) -> Pin<Box<dyn Future<Output = io::Result<bool>> + Send + 'a>>;
}

impl WatchdogClientV3 for WatchdogV3 {
    fn send_watchdog_command<'a>(
        &'a mut self,
        cmd: WatchdogCommandV3,
    ) -> Pin<Box<dyn Future<Output = io::Result<bool>> + Send + 'a>> {
        Box::pin(async move { self.send_command(cmd).await })
    }
}

/// In-memory duplex Watchdog client used by offline end-to-end tests against `run_watchdog_v3_loop`.
pub struct DuplexWatchdogClient<R, W> {
    pub input: W,
    pub output: R,
}

impl<R, W> WatchdogClientV3 for DuplexWatchdogClient<R, W>
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send,
{
    fn send_watchdog_command<'a>(
        &'a mut self,
        cmd: WatchdogCommandV3,
    ) -> Pin<Box<dyn Future<Output = io::Result<bool>> + Send + 'a>> {
        Box::pin(async move {
            tokio::time::timeout(Duration::from_secs(4), async {
                protocol::write(&mut self.input, &cmd).await?;
                tokio::io::AsyncWriteExt::flush(&mut self.input).await?;
                protocol::read::<bool>(&mut self.output).await
            })
            .await?
        })
    }
}

// ============================================================================
// Unified v3 Request Server (`--service`, `--v3-session`, `--interactive-worker`)
// ============================================================================

#[derive(Default)]
pub struct StopSignal {
    stopping: AtomicBool,
    wake: Notify,
}
impl StopSignal {
    fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.wake.notify_waiters();
    }
    async fn notified(&self) {
        let wait = self.wake.notified();
        if !self.stopping.load(Ordering::Acquire) {
            wait.await;
        }
    }
}

struct ServiceControlState {
    status_handle: Mutex<isize>,
    shutdown: Arc<StopSignal>,
    power_tx: broadcast::Sender<PowerEvent>,
}

static SERVICE_STATE: OnceLock<ServiceControlState> = OnceLock::new();

fn report_scm_status(
    handle: SERVICE_STATUS_HANDLE,
    state: u32,
    checkpoint: u32,
    wait_hint_ms: u32,
) {
    report_scm_result(handle, state, checkpoint, wait_hint_ms, 0)
}

fn report_scm_result(
    handle: SERVICE_STATUS_HANDLE,
    state: u32,
    checkpoint: u32,
    wait_hint_ms: u32,
    exit_code: u32,
) {
    if handle.is_null() {
        return;
    }
    let controls_accepted = if state == SERVICE_RUNNING {
        SERVICE_ACCEPT_PRESHUTDOWN | SERVICE_ACCEPT_POWEREVENT | SERVICE_ACCEPT_STOP
    } else {
        0
    };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: controls_accepted,
        dwWin32ExitCode: exit_code,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: checkpoint,
        dwWaitHint: wait_hint_ms,
    };
    unsafe {
        SetServiceStatus(handle, &status);
    }
}

unsafe extern "system" fn service_ctrl_handler(
    control: u32,
    event_type: u32,
    _event_data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    let Some(state) = SERVICE_STATE.get() else {
        return 0;
    };
    let handle = *state.status_handle.lock().unwrap() as SERVICE_STATUS_HANDLE;
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_PRESHUTDOWN => {
            report_scm_status(handle, SERVICE_STOP_PENDING, 1, 5_000);
            state.shutdown.stop();
            0
        }
        SERVICE_CONTROL_POWEREVENT => {
            match event_type {
                PBT_APMSUSPEND => {
                    let _ = state.power_tx.send(PowerEvent::Suspend);
                }
                PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC => {
                    let _ = state.power_tx.send(PowerEvent::Resume);
                }
                _ => {}
            }
            0
        }
        SERVICE_CONTROL_INTERROGATE => 0,
        _ => 120,
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let name = peer::wide(peer::SERVICE_NAME);
    let handle =
        RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(service_ctrl_handler), ptr::null_mut());
    if handle.is_null() {
        return;
    }
    if let Some(state) = SERVICE_STATE.get() {
        *state.status_handle.lock().unwrap() = handle as isize;
    }
    report_scm_status(handle, SERVICE_START_PENDING, 1, 5_000);

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(_) => {
            report_scm_result(
                handle,
                SERVICE_STOPPED,
                0,
                0,
                windows_sys::Win32::Foundation::ERROR_GEN_FAILURE,
            );
            return;
        }
    };
    report_scm_status(handle, SERVICE_RUNNING, 0, 0);
    let result = rt.block_on(run_v3_service_loop());
    report_scm_result(
        handle,
        SERVICE_STOPPED,
        0,
        0,
        if result.is_ok() {
            0
        } else {
            windows_sys::Win32::Foundation::ERROR_GEN_FAILURE
        },
    );
}

pub fn run_windows_service() -> io::Result<()> {
    let (power_tx, _) = broadcast::channel(16);
    let _ = SERVICE_STATE.set(ServiceControlState {
        status_handle: Mutex::new(0),
        shutdown: Arc::new(StopSignal::default()),
        power_tx,
    });
    let mut svc_name = peer::wide(peer::SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: svc_name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: ptr::null_mut(),
            lpServiceProc: None,
        },
    ];
    let ok = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

async fn run_v3_service_loop() -> io::Result<()> {
    let state = SERVICE_STATE.get().expect("service state initialized");
    let broker_exe = std::env::current_exe()?;
    let manifest_path = broker_exe.with_file_name(peer::BROKER_MANIFEST_FILE);
    let manifest = peer::read_verified_manifest(&manifest_path, true)
        .map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "invalid broker manifest"))?;
    let expected_client = broker_exe.with_file_name(&manifest.client_executable);

    // ADR-05: Probe Session 0 drivers; if interactive desktop is required, spawn a fresh
    // zero-UAC interactive trampoline worker per connection (so disconnect & S0ix resume rebuild cleanly).
    let probe = probe_session0_drivers();

    let power_signals = BrokerPowerSignals::register().ok();
    let power_epoch = Arc::new(AtomicU64::new(0));
    let power_suspended = Arc::new(AtomicBool::new(false));
    let mut watchdog = WatchdogV3::start().ok();

    // One receiver survives handshakes and connection teardown. Never reprocess a
    // resume buffered by a second subscriber, or combine duplicate SCM/OS events.
    let mut outer_power_rx = power_signals
        .as_ref()
        .map(BrokerPowerSignals::subscribe)
        .unwrap_or_else(|| state.power_tx.subscribe());
    let shutdown = state.shutdown.clone();
    let mut stop_result = Ok(());
    let driver: Arc<dyn HardwareDriverV3> = Arc::new(NativeHardwareDriverV3);

    loop {
        let server = peer::create_secured_pipe_server(SERVICE_PIPE_NAME_V3, BrokerMode::Service)?;
        tokio::select! {
            biased;
            _ = shutdown.notified() => break,
            ev = outer_power_rx.recv() => {
                apply_power_event(Some(ev.unwrap_or(PowerEvent::Suspend)), &power_epoch, &power_suspended);
            }
            accepted = server.connect() => {
                if accepted.is_ok() {
                    if probe.needs_interactive_trampoline {
                        let trampoline = Win32Session0Trampoline::default();
                        if let Ok(Some(worker)) = decide_trampoline_fallback(&probe, &trampoline) {
                            let result = handle_trampoline_proxy_connection(
                                server,
                                &expected_client,
                                &manifest.client_sha256,
                                &worker,
                                shutdown.clone(),
                                &mut outer_power_rx,
                            ).await;
                            let cleanup = trampoline.worker.into_inner().unwrap()
                                .ok_or_else(|| io::Error::other("missing worker handle"))
                                .and_then(|process| wait_for_worker(process, WATCHDOG_GRACEFUL_EXIT_TIMEOUT_MS as u32));
                            if shutdown.stopping.load(Ordering::Acquire) {
                                stop_result = result.and(cleanup);
                            }
                        }
                    } else {
                        let _ = handle_v3_pipe_connection(
                            server,
                            BrokerMode::Service,
                            &expected_client,
                            Some(&manifest.client_sha256),
                            &power_epoch,
                            &power_suspended,
                            shutdown.clone(),
                            &mut outer_power_rx,
                            watchdog.as_mut().map(|w| w as &mut (dyn WatchdogClientV3 + 'static)),
                            driver.clone(),
                            Duration::from_secs(2),
                        ).await;
                    }
                }
            }
        }
    }

    if let Some(wd) = watchdog.take() {
        wd.graceful_shutdown("serviceStopOrPreshutdown").await?;
    }
    stop_result
}

async fn handle_trampoline_proxy_connection(
    mut client_wire: tokio::net::windows::named_pipe::NamedPipeServer,
    expected_client_exe: &Path,
    expected_sha256: &str,
    worker: &SpawnedInteractiveWorker,
    shutdown: Arc<StopSignal>,
    power_rx: &mut broadcast::Receiver<PowerEvent>,
) -> io::Result<()> {
    let verified = peer::verify_pipe_client(
        client_wire.as_raw_handle(),
        BrokerMode::Service,
        expected_client_exe,
        Some(expected_sha256),
    )
    .map_err(|_| io::Error::from(io::ErrorKind::PermissionDenied))?;

    let handshake: BrokerHandshakeV3 = tokio::select! {
        _ = shutdown.notified() => return Ok(()),
        result = tokio::time::timeout(Duration::from_secs(5), protocol::read(&mut client_wire)) => result??,
    };
    if handshake.protocol_version != PROTOCOL_VERSION_V3
        || handshake.mode != BrokerMode::Service
        || handshake.client_pid != verified.pid
        || handshake.client_session_id != verified.session_id
        || !handshake
            .client_sha256
            .eq_ignore_ascii_case(&verified.sha256)
        || handshake.validate().is_err()
    {
        let _ = protocol::write(
            &mut client_wire,
            &BrokerReplyV3 {
                sequence: 0,
                accepted: false,
                value: None,
                error_code: Some(BrokerErrorCodeV3::DigestMismatch),
            },
        )
        .await;
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }

    let worker_wire = connect_trampoline_worker(worker, &handshake.plugin_id).await?;
    protocol::write(
        &mut client_wire,
        &BrokerReplyV3 {
            sequence: 0,
            accepted: true,
            value: Some(serde_json::json!({ "powerEpoch": 0, "trampoline": true })),
            error_code: None,
        },
    )
    .await?;

    proxy_v3_stream(client_wire, worker_wire, shutdown, power_rx).await
}

/// Runs a portable/dev session or interactive worker v3 Named Pipe server.
pub async fn serve_v3_session(id: uuid::Uuid, parent_pid: u32, mode: BrokerMode) -> io::Result<()> {
    let expected_parent_name = match mode {
        BrokerMode::InteractiveWorker => "mijia-hardware-broker.exe",
        BrokerMode::Session | BrokerMode::Service => "mijia-desktop.exe",
    };
    let (_parent, _files) = peer::verified_parent_with_sync(
        parent_pid,
        expected_parent_name,
        mode == BrokerMode::InteractiveWorker,
    )?;
    let broker_exe = std::env::current_exe()?;
    let expected_client = broker_exe.with_file_name(expected_parent_name);
    let pipe_name = protocol::pipe_name(id);
    let server = peer::create_secured_pipe_server(&pipe_name, mode)?;

    let power_epoch = Arc::new(AtomicU64::new(0));
    let power_suspended = Arc::new(AtomicBool::new(false));
    let power_signals = BrokerPowerSignals::register()?;
    let mut power_rx = power_signals.subscribe();
    let shutdown = Arc::new(StopSignal::default());
    let mut watchdog = WatchdogV3::start().ok();
    let driver: Arc<dyn HardwareDriverV3> = Arc::new(NativeHardwareDriverV3);

    tokio::time::timeout(Duration::from_secs(10), server.connect()).await??;
    let res = handle_v3_pipe_connection(
        server,
        mode,
        &expected_client,
        None,
        &power_epoch,
        &power_suspended,
        shutdown,
        &mut power_rx,
        watchdog
            .as_mut()
            .map(|w| w as &mut (dyn WatchdogClientV3 + 'static)),
        driver,
        Duration::from_secs(2),
    )
    .await;

    if let Some(wd) = watchdog.take() {
        wd.graceful_shutdown("sessionClosed").await?;
    }
    res
}

fn apply_power_event(
    ev: Option<PowerEvent>,
    power_epoch: &Arc<AtomicU64>,
    power_suspended: &Arc<AtomicBool>,
) {
    match ev {
        Some(PowerEvent::Suspend) => {
            power_suspended.store(true, Ordering::Release);
        }
        Some(PowerEvent::Resume) => {
            crate::recovery_v3::resume_once(power_suspended, power_epoch);
        }
        None => {}
    }
}

/// Authenticates a real Named Pipe connection via 5-layer LPE verification, then enters
/// `serve_authenticated_v3_stream`. Exposed publicly for offline end-to-end Named Pipe tests.
#[allow(clippy::too_many_arguments)]
pub async fn handle_v3_pipe_connection(
    mut wire: tokio::net::windows::named_pipe::NamedPipeServer,
    mode: BrokerMode,
    expected_client_exe: &Path,
    expected_sha256: Option<&str>,
    power_epoch: &Arc<AtomicU64>,
    power_suspended: &Arc<AtomicBool>,
    shutdown: Arc<StopSignal>,
    power_rx: &mut broadcast::Receiver<PowerEvent>,
    watchdog: Option<&mut (dyn WatchdogClientV3 + 'static)>,
    driver: Arc<dyn HardwareDriverV3>,
    monitor_interval: Duration,
) -> io::Result<()> {
    let verified = peer::verify_pipe_client(
        wire.as_raw_handle(),
        mode,
        expected_client_exe,
        expected_sha256,
    )
    .map_err(|_| io::Error::from(io::ErrorKind::PermissionDenied))?;

    let handshake: BrokerHandshakeV3 = tokio::select! {
        _ = shutdown.notified() => return Ok(()),
        result = tokio::time::timeout(Duration::from_secs(5), protocol::read(&mut wire)) => result??,
    };
    if handshake.protocol_version != PROTOCOL_VERSION_V3
        || handshake.mode != mode
        || handshake.client_pid != verified.pid
        || handshake.client_session_id != verified.session_id
        || !handshake
            .client_sha256
            .eq_ignore_ascii_case(&verified.sha256)
        || handshake.validate().is_err()
    {
        let _ = protocol::write(
            &mut wire,
            &BrokerReplyV3 {
                sequence: 0,
                accepted: false,
                value: None,
                error_code: Some(BrokerErrorCodeV3::DigestMismatch),
            },
        )
        .await;
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    protocol::write(
        &mut wire,
        &BrokerReplyV3 {
            sequence: 0,
            accepted: true,
            value: Some(serde_json::json!({
                "powerEpoch": power_epoch.load(Ordering::Acquire),
            })),
            error_code: None,
        },
    )
    .await?;

    serve_authenticated_v3_stream(
        wire,
        power_epoch,
        power_suspended,
        shutdown,
        power_rx,
        watchdog,
        driver,
        monitor_interval,
    )
    .await
}

#[derive(Clone)]
struct ArmedFans {
    device: GpuDevice,
    indices: std::collections::BTreeSet<u8>,
    restoring: bool,
}
type FanPlans = BTreeMap<HardwareLeaseKey, ArmedFans>;

/// Core post-handshake v3 connection loop (shared by real Named Pipes and offline tests).
/// Handles `Write`, `Heartbeat`, `ReleaseLease`, `ReleasePlugin`, `Shutdown`,
/// `shutdown.notified()` (SCM stop/preshutdown), S0ix `PowerEvent`, and 2s thermal monitoring.
#[allow(clippy::too_many_arguments)]
pub async fn serve_authenticated_v3_stream<S>(
    mut wire: S,
    power_epoch: &Arc<AtomicU64>,
    power_suspended: &Arc<AtomicBool>,
    shutdown: Arc<StopSignal>,
    power_rx: &mut broadcast::Receiver<PowerEvent>,
    mut watchdog: Option<&mut (dyn WatchdogClientV3 + 'static)>,
    driver: Arc<dyn HardwareDriverV3>,
    monitor_interval: Duration,
) -> io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut leases = HardwareLeaseTable::default();
    let mut contention = BusContentionTracker::default();
    let mut armed_fans: FanPlans = BTreeMap::new();
    let mut thermal_guard = ThermalAndSensorGuard::default();
    let mut expected_seq = 0u32;

    let mut monitor = tokio::time::interval(monitor_interval);
    monitor.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    monitor.tick().await;

    let mut clean_shutdown_requested = false;
    let result: io::Result<()> = async {

    loop {
        let next_cmd = {
            let read_fut = protocol::read::<BrokerCommandV3>(&mut wire);
            tokio::pin!(read_fut);
            loop {
                tokio::select! {
                    biased;
                    // Respond immediately to SERVICE_CONTROL_STOP / SERVICE_CONTROL_PRESHUTDOWN!
                    _ = shutdown.notified() => {
                        clean_shutdown_requested = true;
                        break None;
                    }
                    // Respond immediately to Win11 S0ix Suspend / Resume during active connection!
                    ev = power_rx.recv() => {
                        match ev {
                            Ok(PowerEvent::Suspend) => {
                                power_suspended.store(true, Ordering::Release);
                                restore_all_armed(
                                    &mut leases,
                                    &mut armed_fans,
                                    &mut thermal_guard,
                                    watchdog.as_deref_mut(),
                                    &driver,
                                    RestoreTriggerReason::PowerSuspendOrShutdown,
                                )
                                .await;
                            }
                            Ok(PowerEvent::Resume) => {
                                if !crate::recovery_v3::resume_once(power_suspended, power_epoch) {
                                    continue;
                                }
                                restore_all_armed(
                                    &mut leases,
                                    &mut armed_fans,
                                    &mut thermal_guard,
                                    watchdog.as_deref_mut(),
                                    &driver,
                                    RestoreTriggerReason::PowerSuspendOrShutdown,
                                )
                                .await;
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => {
                                power_suspended.store(true, Ordering::Release);
                                restore_all_armed(
                                    &mut leases,
                                    &mut armed_fans,
                                    &mut thermal_guard,
                                    watchdog.as_deref_mut(),
                                    &driver,
                                    RestoreTriggerReason::PowerSuspendOrShutdown,
                                )
                                .await;
                            }
                            Err(broadcast::error::RecvError::Closed) => break None,
                        }
                    }
                    // Periodic 2s read-only thermal & sensor watchdog poll for active manual fans.
                    _ = monitor.tick(), if !armed_fans.is_empty() => {
                        for (lease_key, plan) in armed_fans.clone() {
                            let device = plan.device;
                            let drv = driver.clone();
                            let dev_for_sample = device.clone();
                            let sample = tokio::task::spawn_blocking(move || {
                                drv.sample_gpu_thermal(&dev_for_sample)
                            })
                            .await
                            .unwrap_or_default();
                            let reason = if plan.restoring {
                                Some(RestoreTriggerReason::PluginUnloaded)
                            } else { thermal_guard.evaluate(&lease_key.physical_id, sample) };
                            if let Some(reason) = reason {
                                if restore_single_lease(&lease_key, &mut armed_fans, watchdog.as_deref_mut(), &driver, reason).await {
                                    thermal_guard.reset(&lease_key.physical_id);
                                    leases.release_key(&lease_key);
                                }
                            }
                        }
                    }
                    res = &mut read_fut => {
                        match res {
                            Ok(cmd) => break Some(cmd),
                            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break None,
                            Err(e) => {
                                restore_all_armed(
                                    &mut leases,
                                    &mut armed_fans,
                                    &mut thermal_guard,
                                    watchdog.as_deref_mut(),
                                    &driver,
                                    RestoreTriggerReason::PluginUnloaded,
                                )
                                .await;
                                return Err(e);
                            }
                        }
                    }
                }
            }
        };

        let Some(cmd) = next_cmd else {
            break;
        };

        expected_seq = expected_seq.saturating_add(1);
        let seq = cmd.sequence();
        if seq != expected_seq {
            let _ = protocol::write(
                &mut wire,
                &BrokerReplyV3 {
                    sequence: seq,
                    accepted: false,
                    value: None,
                    error_code: Some(BrokerErrorCodeV3::InvalidTarget),
                },
            )
            .await;
            continue;
        }

        let cur_epoch = power_epoch.load(Ordering::Acquire);
        let suspended = power_suspended.load(Ordering::Acquire);

        match cmd {
            BrokerCommandV3::Write { request } => {
                let reply = handle_v3_write(
                    request,
                    cur_epoch,
                    suspended,
                    &mut leases,
                    &mut contention,
                    &mut armed_fans,
                    &mut thermal_guard,
                    watchdog.as_deref_mut(),
                    &driver,
                )
                .await;
                protocol::write(&mut wire, &reply).await?;
            }
            BrokerCommandV3::Heartbeat {
                sequence,
                lease,
                power_epoch: req_epoch,
            } => {
                let reply = if suspended || req_epoch != cur_epoch {
                    BrokerReplyV3 {
                        sequence,
                        accepted: false,
                        value: None,
                        error_code: Some(BrokerErrorCodeV3::PowerSuspended),
                    }
                } else {
                    let lease_id = format!("hb-{}", sequence);
                    let lease_ok = leases
                        .acquire(lease_id, lease.clone(), cur_epoch, Instant::now())
                        .is_ok();
                    let wd_ok = if lease_ok {
                        if let Some(wd) = watchdog.as_deref_mut() {
                            if armed_fans.contains_key(&lease) {
                                wd.send_watchdog_command(WatchdogCommandV3::Heartbeat {
                                    lease: lease.clone(),
                                    power_epoch: cur_epoch,
                                })
                                .await
                                .unwrap_or(false)
                            } else {
                                true
                            }
                        } else {
                            true
                        }
                    } else {
                        false
                    };
                    if lease_ok && !wd_ok {
                        restore_single_lease(&lease, &mut armed_fans, watchdog.as_deref_mut(), &driver, RestoreTriggerReason::LeaseHeartbeatTimeout).await;
                        leases.release_key(&lease);
                    }
                    BrokerReplyV3 {
                        sequence,
                        accepted: lease_ok && wd_ok,
                        value: Some(serde_json::json!({ "powerEpoch": cur_epoch })),
                        error_code: (!(lease_ok && wd_ok))
                            .then_some(BrokerErrorCodeV3::LeaseConflict),
                    }
                };
                protocol::write(&mut wire, &reply).await?;
            }
            BrokerCommandV3::ReleaseLease { sequence, lease } => {
                let ok = restore_single_lease(&lease, &mut armed_fans, watchdog.as_deref_mut(), &driver, RestoreTriggerReason::PluginUnloaded).await;
                if ok {
                    thermal_guard.reset(&lease.physical_id);
                    leases.release_key(&lease);
                }
                protocol::write(
                    &mut wire,
                    &BrokerReplyV3 {
                        sequence,
                        accepted: ok,
                        value: None,
                        error_code: (!ok).then_some(BrokerErrorCodeV3::DriverUnavailable),
                    },
                )
                .await?;
            }
            BrokerCommandV3::ReleasePlugin {
                sequence,
                plugin_id,
            } => {
                let mut all_ok = true;
                let keys: Vec<_> = armed_fans.keys().filter(|k| k.plugin_id == plugin_id).cloned().collect();
                for key in keys {
                    all_ok &= restore_single_lease(&key, &mut armed_fans, watchdog.as_deref_mut(), &driver, RestoreTriggerReason::PluginUnloaded).await;
                    thermal_guard.reset(&key.physical_id);
                }
                leases.release_all_for_plugin(&plugin_id);
                protocol::write(
                    &mut wire,
                    &BrokerReplyV3 {
                        sequence,
                        accepted: all_ok,
                        value: None,
                        error_code: (!all_ok).then_some(BrokerErrorCodeV3::DriverUnavailable),
                    },
                )
                .await?;
            }
            BrokerCommandV3::Shutdown { sequence, .. } => {
                restore_all_armed(
                    &mut leases,
                    &mut armed_fans,
                    &mut thermal_guard,
                    watchdog.as_deref_mut(),
                    &driver,
                    RestoreTriggerReason::GracefulShutdown,
                )
                .await;
                let _ = protocol::write(
                    &mut wire,
                    &BrokerReplyV3 {
                        sequence,
                        accepted: armed_fans.is_empty(),
                        value: None,
                        error_code: (!armed_fans.is_empty()).then_some(BrokerErrorCodeV3::DriverUnavailable),
                    },
                )
                .await;
                clean_shutdown_requested = true;
                break;
            }
        }
    }

    Ok(())
    }.await;
    let reason = if clean_shutdown_requested {
        RestoreTriggerReason::GracefulShutdown
    } else {
        RestoreTriggerReason::PluginUnloaded
    };
    restore_all_armed(
        &mut leases,
        &mut armed_fans,
        &mut thermal_guard,
        watchdog,
        &driver,
        reason,
    )
    .await;
    result?;
    if !armed_fans.is_empty() {
        return Err(io::Error::other("pending hardware restore"));
    }
    Ok(())
}

async fn restore_single_lease(
    lease: &HardwareLeaseKey,
    plans: &mut FanPlans,
    watchdog: Option<&mut (dyn WatchdogClientV3 + 'static)>,
    driver: &Arc<dyn HardwareDriverV3>,
    reason: RestoreTriggerReason,
) -> bool {
    let Some(plan) = plans.get_mut(lease) else {
        return true;
    };
    plan.restoring = true;
    let ok = if let Some(wd) = watchdog {
        wd.send_watchdog_command(WatchdogCommandV3::RestoreNow {
            lease: lease.clone(),
            reason,
        })
        .await
        .unwrap_or(false)
    } else {
        let drv = driver.clone();
        let plan = plan.clone();
        tokio::task::spawn_blocking(move || {
            let mut ok = true;
            for fan in plan.indices {
                ok &= drv.restore_gpu_fan(&plan.device, fan);
            }
            ok
        })
        .await
        .unwrap_or(false)
    };
    if ok {
        plans.remove(lease);
    }
    ok
}

async fn restore_all_armed(
    leases: &mut HardwareLeaseTable,
    armed_fans: &mut FanPlans,
    thermal_guard: &mut ThermalAndSensorGuard,
    mut watchdog: Option<&mut (dyn WatchdogClientV3 + 'static)>,
    driver: &Arc<dyn HardwareDriverV3>,
    reason: RestoreTriggerReason,
) {
    leases.release_all();
    for key in armed_fans.keys().cloned().collect::<Vec<_>>() {
        if restore_single_lease(&key, armed_fans, watchdog.as_deref_mut(), driver, reason).await {
            thermal_guard.reset(&key.physical_id);
        }
    }
}

fn lease_matches_target(lease: &HardwareLeaseKey, target: &HardwareTargetV3) -> bool {
    let pid = lease.physical_id.trim();
    match target {
        HardwareTargetV3::GpuPower { device, .. }
        | HardwareTargetV3::GpuTempLimit { device }
        | HardwareTargetV3::GpuFan { device, .. } => {
            if lease.bus != HardwareBusKind::Gpu {
                return false;
            }
            let pci_prefix = format!(
                "pci:{:04x}:{:02x}:{:02x}.{}",
                device.pci.domain, device.pci.bus, device.pci.device, device.pci.function
            );
            let pid_l = pid.to_ascii_lowercase();
            let prefix_l = pci_prefix.to_ascii_lowercase();
            let Some(rest) = pid_l.strip_prefix(&prefix_l) else {
                return false;
            };
            if rest.is_empty() {
                return device.instance.is_empty();
            }
            let Some(suffix) = rest.strip_prefix(':') else {
                return false;
            };
            if let HardwareTargetV3::GpuFan { fan, .. } = target {
                if suffix == format!("fan:{fan}") {
                    return true;
                }
            }
            !device.instance.is_empty() && suffix == device.instance.to_ascii_lowercase()
        }
        HardwareTargetV3::MotherboardPwm { chip_id, channel } => {
            lease.bus == HardwareBusKind::MotherboardPwm
                && (pid.eq_ignore_ascii_case(chip_id)
                    || pid.eq_ignore_ascii_case(&format!("{chip_id}:{channel}"))
                    || pid.eq_ignore_ascii_case(&format!("pwm:{chip_id}"))
                    || pid.eq_ignore_ascii_case(&format!("pwm:{chip_id}:{channel}"))
                    || pid.eq_ignore_ascii_case(&format!("pwm:{chip_id}:ch{channel}")))
        }
        HardwareTargetV3::WmiChannel { namespace, channel } => {
            let norm_ns = namespace.replace('\\', "/");
            let norm_pid = pid.replace('\\', "/");
            matches!(
                lease.bus,
                HardwareBusKind::Wmi | HardwareBusKind::Ec | HardwareBusKind::Smbus
            ) && (norm_pid.eq_ignore_ascii_case(&norm_ns)
                || norm_pid.eq_ignore_ascii_case(&format!("{norm_ns}/{channel}"))
                || norm_pid.eq_ignore_ascii_case(&format!("wmi:{norm_ns}"))
                || norm_pid.eq_ignore_ascii_case(&format!("wmi:{norm_ns}/{channel}"))
                || norm_pid.eq_ignore_ascii_case(&format!("wmi:{norm_ns}:{channel}")))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_v3_write(
    req: BrokerRequestV3,
    cur_epoch: u64,
    suspended: bool,
    leases: &mut HardwareLeaseTable,
    contention: &mut BusContentionTracker,
    armed_fans: &mut FanPlans,
    thermal_guard: &mut ThermalAndSensorGuard,
    mut watchdog: Option<&mut (dyn WatchdogClientV3 + 'static)>,
    driver: &Arc<dyn HardwareDriverV3>,
) -> BrokerReplyV3 {
    let seq = req.sequence;
    if !req.target.valid() || !req.lease.valid() || !lease_matches_target(&req.lease, &req.target) {
        return BrokerReplyV3 {
            sequence: seq,
            accepted: false,
            value: None,
            error_code: Some(BrokerErrorCodeV3::InvalidTarget),
        };
    }
    if suspended || req.power_epoch != cur_epoch {
        return BrokerReplyV3 {
            sequence: seq,
            accepted: false,
            value: None,
            error_code: Some(BrokerErrorCodeV3::PowerSuspended),
        };
    }

    let now = Instant::now();
    let channel_key = format!("{:?}:{}", req.lease.bus, req.lease.physical_id);
    if let Err((code, _)) = contention.check_backoff(&channel_key, now) {
        return BrokerReplyV3 {
            sequence: seq,
            accepted: false,
            value: None,
            error_code: Some(code),
        };
    }
    if leases
        .acquire(format!("lease-{seq}"), req.lease.clone(), cur_epoch, now)
        .is_err()
    {
        return BrokerReplyV3 {
            sequence: seq,
            accepted: false,
            value: None,
            error_code: Some(BrokerErrorCodeV3::LeaseConflict),
        };
    }

    let numeric = req.value.as_i64().and_then(|v| i32::try_from(v).ok());
    let result: Result<Option<Value>, BrokerErrorCodeV3> = match req.target {
        HardwareTargetV3::GpuPower { device, control } => match numeric {
            Some(watts) => {
                let drv = driver.clone();
                tokio::task::spawn_blocking(move || {
                    drv.write_gpu_power(&device, control, watts, suspended)
                })
                .await
                .unwrap_or(Err(BrokerErrorCodeV3::DriverUnavailable))
            }
            None => Err(BrokerErrorCodeV3::InvalidTarget),
        },
        HardwareTargetV3::GpuTempLimit { device } => match numeric {
            Some(celsius) => {
                let drv = driver.clone();
                tokio::task::spawn_blocking(move || {
                    drv.write_gpu_temp_limit(&device, celsius, suspended)
                })
                .await
                .unwrap_or(Err(BrokerErrorCodeV3::DriverUnavailable))
            }
            None => Err(BrokerErrorCodeV3::InvalidTarget),
        },
        HardwareTargetV3::GpuFan {
            device,
            fan,
            control,
        } => match (control, numeric) {
            (GpuFanControl::FanMode, Some(0)) => {
                let ok = if armed_fans
                    .get(&req.lease)
                    .is_some_and(|p| p.indices.contains(&fan))
                {
                    let restored = if let Some(wd) = watchdog.as_deref_mut() {
                        wd.send_watchdog_command(WatchdogCommandV3::RestoreFan {
                            lease: req.lease.clone(),
                            fan,
                        })
                        .await
                        .unwrap_or(false)
                    } else {
                        false
                    };
                    if let Some(plan) = armed_fans.get_mut(&req.lease) {
                        if restored {
                            plan.indices.remove(&fan);
                            if plan.indices.is_empty() {
                                armed_fans.remove(&req.lease);
                                thermal_guard.reset(&req.lease.physical_id);
                            }
                        } else {
                            plan.restoring = true;
                        }
                    }
                    restored
                } else {
                    let drv = driver.clone();
                    tokio::task::spawn_blocking(move || drv.restore_gpu_fan(&device, fan))
                        .await
                        .unwrap_or(false)
                };
                if ok {
                    Ok(Some(serde_json::json!({ "mode": "auto" })))
                } else {
                    Err(BrokerErrorCodeV3::DriverUnavailable)
                }
            }
            (GpuFanControl::FanMode, Some(1)) | (GpuFanControl::FanTargetPercent, Some(_)) => {
                let val = numeric.unwrap();
                if control == GpuFanControl::FanTargetPercent {
                    if let Err(code) = validate_write_bounds(val, 1, 100, 1, suspended) {
                        return BrokerReplyV3 {
                            sequence: seq,
                            accepted: false,
                            value: None,
                            error_code: Some(code),
                        };
                    }
                }
                // HARD SAFETY GATE: Watchdog MUST be present and armed FIRST (even for direct
                // FanTargetPercent) BEFORE touching the GPU driver or acquiring any Win32 bus mutex!
                // Fail-closed: if `watchdog` is unavailable (`None`), NEVER allow manual fan override.
                let rejected = |code| BrokerReplyV3 {
                    sequence: seq,
                    accepted: false,
                    value: None,
                    error_code: Some(code),
                };
                let Some(wd) = watchdog.as_deref_mut() else {
                    return rejected(BrokerErrorCodeV3::DriverUnavailable);
                };
                let previous = armed_fans.get(&req.lease);
                let mut tracking = previous.cloned().unwrap_or_else(|| ArmedFans {
                    device: device.clone(),
                    indices: Default::default(),
                    restoring: false,
                });
                if tracking.restoring || tracking.device != device {
                    return rejected(BrokerErrorCodeV3::LeaseConflict);
                }
                tracking.indices.insert(fan);
                let plan = HardwareRestorePlan {
                    lease: req.lease.clone(),
                    power_epoch: cur_epoch,
                    actions: tracking
                        .indices
                        .iter()
                        .map(|&fan| HardwareRestoreAction::RestoreGpuFanAuto {
                            device: device.clone(),
                            fan,
                        })
                        .collect(),
                };
                let cmd = if previous.is_some() {
                    WatchdogCommandV3::UpdatePlan { plan }
                } else {
                    WatchdogCommandV3::Arm { plan }
                };
                if !wd.send_watchdog_command(cmd).await.unwrap_or(false) {
                    restore_single_lease(
                        &req.lease,
                        armed_fans,
                        watchdog.as_deref_mut(),
                        driver,
                        RestoreTriggerReason::LeaseHeartbeatTimeout,
                    )
                    .await;
                    leases.release_key(&req.lease);
                    return rejected(BrokerErrorCodeV3::LeaseConflict);
                }
                armed_fans.insert(req.lease.clone(), tracking);

                // Bus mutex acquisition happens strictly inside spawn_blocking (zero cross-await!).
                let drv = driver.clone();
                let dev_write = device.clone();
                let write_res = tokio::task::spawn_blocking(move || {
                    drv.write_gpu_fan(&dev_write, fan, control, val, suspended)
                })
                .await
                .unwrap_or(Err(BrokerErrorCodeV3::DriverUnavailable));

                if write_res.is_err() {
                    restore_single_lease(
                        &req.lease,
                        armed_fans,
                        watchdog.as_deref_mut(),
                        driver,
                        RestoreTriggerReason::PluginUnloaded,
                    )
                    .await;
                }
                write_res
            }
            _ => Err(BrokerErrorCodeV3::InvalidTarget),
        },
        HardwareTargetV3::MotherboardPwm { chip_id, channel } => match numeric {
            Some(percent) => {
                let drv = driver.clone();
                tokio::task::spawn_blocking(move || {
                    drv.write_motherboard_pwm(&chip_id, channel, percent, suspended)
                })
                .await
                .unwrap_or(Err(BrokerErrorCodeV3::DriverUnavailable))
            }
            None => Err(BrokerErrorCodeV3::InvalidTarget),
        },
        HardwareTargetV3::WmiChannel { namespace, channel } => {
            let drv = driver.clone();
            let val = req.value.clone();
            tokio::task::spawn_blocking(move || {
                drv.write_wmi_channel(&namespace, &channel, &val, suspended)
            })
            .await
            .unwrap_or(Err(BrokerErrorCodeV3::DriverUnavailable))
        }
    };

    match result {
        Ok(value) => {
            contention.record_success(&channel_key);
            BrokerReplyV3 {
                sequence: seq,
                accepted: true,
                value,
                error_code: None,
            }
        }
        Err(code) => {
            if code == BrokerErrorCodeV3::BusContention {
                let first_mutex = required_mutexes_for_bus(req.lease.bus)[0];
                let _ = contention.record_contention(&channel_key, first_mutex, now);
            }
            BrokerReplyV3 {
                sequence: seq,
                accepted: false,
                value: None,
                error_code: Some(code),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gpu::{GpuVendor, Pci},
        recovery_v3::{run_watchdog_v3_loop, RestoreExecutor},
    };
    use std::sync::atomic::AtomicI32;
    use tokio::sync::oneshot;

    struct MockTrampoline {
        spawned: Mutex<Vec<uuid::Uuid>>,
    }

    impl InteractiveTrampoline for MockTrampoline {
        fn spawn_interactive_worker(&self, pipe_id: uuid::Uuid) -> io::Result<u32> {
            self.spawned.lock().unwrap().push(pipe_id);
            Ok(9999)
        }
    }

    #[derive(Default)]
    struct MockDriver {
        writes: Mutex<Vec<String>>,
        temp_c: AtomicI32,
        return_missing_temp: AtomicBool,
    }

    impl HardwareDriverV3 for MockDriver {
        fn write_gpu_power(
            &self,
            _device: &GpuDevice,
            _control: Control,
            watts: i32,
            power_suspended: bool,
        ) -> Result<Option<Value>, BrokerErrorCodeV3> {
            validate_write_bounds(watts, 100, 350, 5, power_suspended)?;
            self.writes.lock().unwrap().push(format!("power:{watts}"));
            Ok(Some(Value::from(watts)))
        }

        fn write_gpu_temp_limit(
            &self,
            _device: &GpuDevice,
            celsius: i32,
            power_suspended: bool,
        ) -> Result<Option<Value>, BrokerErrorCodeV3> {
            validate_write_bounds(celsius, 65, 90, 1, power_suspended)?;
            self.writes.lock().unwrap().push(format!("temp:{celsius}"));
            Ok(Some(Value::from(celsius)))
        }

        fn write_gpu_fan(
            &self,
            _device: &GpuDevice,
            fan: u8,
            control: GpuFanControl,
            val: i32,
            power_suspended: bool,
        ) -> Result<Option<Value>, BrokerErrorCodeV3> {
            if power_suspended {
                return Err(BrokerErrorCodeV3::PowerSuspended);
            }
            self.writes
                .lock()
                .unwrap()
                .push(format!("fan:{fan}:{control:?}:{val}"));
            Ok(Some(serde_json::json!({ "percent": val })))
        }

        fn restore_gpu_fan(&self, _device: &GpuDevice, fan: u8) -> bool {
            self.writes.lock().unwrap().push(format!("restore:{fan}"));
            true
        }

        fn sample_gpu_thermal(&self, _device: &GpuDevice) -> ThermalTelemetrySample {
            if self.return_missing_temp.load(Ordering::Acquire) {
                return ThermalTelemetrySample::default();
            }
            ThermalTelemetrySample {
                gpu_core_c: Some(self.temp_c.load(Ordering::Acquire)),
                gpu_hotspot_c: None,
                cpu_c: None,
            }
        }

        fn write_motherboard_pwm(
            &self,
            chip_id: &str,
            channel: u8,
            percent: i32,
            power_suspended: bool,
        ) -> Result<Option<Value>, BrokerErrorCodeV3> {
            validate_write_bounds(percent, 0, 100, 1, power_suspended)?;
            self.writes
                .lock()
                .unwrap()
                .push(format!("pwm:{chip_id}:{channel}:{percent}"));
            Ok(Some(Value::from(percent)))
        }

        fn write_wmi_channel(
            &self,
            namespace: &str,
            channel: &str,
            value: &Value,
            power_suspended: bool,
        ) -> Result<Option<Value>, BrokerErrorCodeV3> {
            if power_suspended {
                return Err(BrokerErrorCodeV3::PowerSuspended);
            }
            self.writes
                .lock()
                .unwrap()
                .push(format!("wmi:{namespace}/{channel}:{value}"));
            Ok(Some(value.clone()))
        }
    }

    #[derive(Default)]
    struct MockWatchdogRestore {
        fan_indices: Mutex<Vec<Vec<u8>>>,
        restored: Mutex<Vec<(HardwareLeaseKey, RestoreTriggerReason)>>,
    }

    impl RestoreExecutor for MockWatchdogRestore {
        fn execute_plan(&self, plan: &HardwareRestorePlan, reason: RestoreTriggerReason) -> bool {
            self.fan_indices.lock().unwrap().push(
                plan.actions
                    .iter()
                    .filter_map(|action| {
                        if let HardwareRestoreAction::RestoreGpuFanAuto { fan, .. } = action {
                            Some(*fan)
                        } else {
                            None
                        }
                    })
                    .collect(),
            );
            self.restored
                .lock()
                .unwrap()
                .push((plan.lease.clone(), reason));
            true
        }
    }

    fn sample_gpu() -> GpuDevice {
        GpuDevice {
            vendor: GpuVendor::Nvidia,
            pci: Pci {
                domain: 0,
                bus: 1,
                device: 0,
                function: 0,
            },
            instance: "GPU-MOCK-0001".into(),
        }
    }

    fn sample_lease() -> HardwareLeaseKey {
        HardwareLeaseKey {
            plugin_id: "mijia.pc-hardware-control".into(),
            bus: HardwareBusKind::Gpu,
            physical_id: "pci:0000:01:00.0:GPU-MOCK-0001".into(),
        }
    }

    #[tokio::test]
    async fn stop_is_sticky_and_duplicate_resume_does_not_change_generation() {
        let signal = StopSignal::default();
        signal.stop();
        for _ in 0..2 {
            tokio::time::timeout(Duration::from_millis(50), signal.notified())
                .await
                .unwrap();
        }
        let epoch = Arc::new(AtomicU64::new(0));
        let suspended = Arc::new(AtomicBool::new(false));
        for event in [PowerEvent::Suspend, PowerEvent::Resume, PowerEvent::Resume] {
            apply_power_event(Some(event), &epoch, &suspended);
        }
        assert_eq!(epoch.load(Ordering::Acquire), 1);
        assert!(!suspended.load(Ordering::Acquire));
    }

    #[test]
    fn session0_trampoline_activates_only_when_session0_driver_probe_fails() {
        let mock = MockTrampoline {
            spawned: Mutex::new(Vec::new()),
        };

        let ok_report = Session0ProbeReport {
            session_id: 0,
            is_session0: true,
            active_console_session_id: Some(1),
            nvml_available: true,
            amd_adlx_available: false,
            intel_igcl_available: false,
            detected_gpu_count: 1,
            needs_interactive_trampoline: false,
        };
        assert_eq!(decide_trampoline_fallback(&ok_report, &mock).unwrap(), None);
        assert!(mock.spawned.lock().unwrap().is_empty());

        let fallback_report = Session0ProbeReport {
            detected_gpu_count: 0,
            needs_interactive_trampoline: true,
            ..ok_report
        };
        let spawned = decide_trampoline_fallback(&fallback_report, &mock)
            .unwrap()
            .expect("must return spawned worker with retained pipe_id");
        assert_eq!(spawned.pid, 9999);
        assert_eq!(*mock.spawned.lock().unwrap(), vec![spawned.pipe_id]);
    }

    #[test]
    fn probe_session0_is_purely_read_only_and_returns_valid_report() {
        let report = probe_session0_drivers();
        assert_eq!(report.is_session0, report.session_id == 0);
        let json = serde_json::to_value(&report).unwrap();
        assert!(json.get("sessionId").is_some());
        assert!(json.get("needsInteractiveTrampoline").is_some());
    }

    #[tokio::test]
    async fn fan_target_percent_arms_watchdog_first_and_forwards_heartbeat_and_thermal_restore() {
        // Wire a real `run_watchdog_v3_loop` to `serve_authenticated_v3_stream` over duplex pipes!
        let (wd_cmd_tx, wd_cmd_rx) = tokio::io::duplex(4096);
        let (wd_rep_tx, wd_rep_rx) = tokio::io::duplex(4096);
        let (_exit_tx, exit_rx) = oneshot::channel();
        let (_wd_ptx, wd_prx) = broadcast::channel(8);
        let (_topo_tx, topo_rx) = oneshot::channel();
        let restore_log = Arc::new(MockWatchdogRestore::default());

        let wd_task = tokio::spawn({
            let log = restore_log.clone();
            async move {
                run_watchdog_v3_loop(
                    wd_cmd_rx,
                    wd_rep_tx,
                    exit_rx,
                    wd_prx,
                    topo_rx,
                    log,
                    Duration::from_secs(5),
                    Duration::from_millis(200),
                )
                .await
                .unwrap()
            }
        });

        let (mut client_tx_rx, server_wire) = tokio::io::duplex(8192);
        let driver = Arc::new(MockDriver {
            writes: Mutex::new(Vec::new()),
            temp_c: AtomicI32::new(62),
            return_missing_temp: AtomicBool::new(false),
        });
        let power_epoch = Arc::new(AtomicU64::new(0));
        let power_suspended = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(StopSignal::default());
        let (_srv_ptx, mut srv_prx) = broadcast::channel(8);

        let srv_driver = driver.clone();
        let srv_epoch = power_epoch.clone();
        let srv_susp = power_suspended.clone();
        let srv_shutdown = shutdown.clone();
        let mut wd_client = DuplexWatchdogClient {
            input: wd_cmd_tx,
            output: wd_rep_rx,
        };

        let srv_task = tokio::spawn(async move {
            serve_authenticated_v3_stream(
                server_wire,
                &srv_epoch,
                &srv_susp,
                srv_shutdown,
                &mut srv_prx,
                Some(&mut wd_client),
                srv_driver,
                Duration::from_millis(40),
            )
            .await
            .unwrap();
            let _ = wd_client
                .send_watchdog_command(WatchdogCommandV3::DisarmAndExit {
                    reason: "testDone".into(),
                })
                .await;
        });

        // 1. Direct FanTargetPercent WITHOUT prior FanMode=1 MUST auto-arm Watchdog first!
        let lease = sample_lease();
        protocol::write(
            &mut client_tx_rx,
            &BrokerCommandV3::Write {
                request: BrokerRequestV3 {
                    sequence: 1,
                    lease: lease.clone(),
                    power_epoch: 0,
                    target: HardwareTargetV3::GpuFan {
                        device: sample_gpu(),
                        fan: 0,
                        control: GpuFanControl::FanTargetPercent,
                    },
                    value: Value::from(65),
                },
            },
        )
        .await
        .unwrap();
        let rep1: BrokerReplyV3 = protocol::read(&mut client_tx_rx).await.unwrap();
        assert!(rep1.accepted);

        // 2. Heartbeat forwards cleanly to Watchdog and succeeds ONLY because Watchdog was armed!
        protocol::write(
            &mut client_tx_rx,
            &BrokerCommandV3::Heartbeat {
                sequence: 2,
                lease: lease.clone(),
                power_epoch: 0,
            },
        )
        .await
        .unwrap();
        let rep2: BrokerReplyV3 = protocol::read(&mut client_tx_rx).await.unwrap();
        assert!(
            rep2.accepted,
            "Heartbeat must be accepted by armed Watchdog"
        );

        for (sequence, fan, auto) in [(3, 1, false), (4, 2, false), (5, 1, true)] {
            protocol::write(
                &mut client_tx_rx,
                &BrokerCommandV3::Write {
                    request: BrokerRequestV3 {
                        sequence,
                        lease: lease.clone(),
                        power_epoch: 0,
                        target: HardwareTargetV3::GpuFan {
                            device: sample_gpu(),
                            fan,
                            control: if auto {
                                GpuFanControl::FanMode
                            } else {
                                GpuFanControl::FanTargetPercent
                            },
                        },
                        value: Value::from(if auto { 0 } else { 65 }),
                    },
                },
            )
            .await
            .unwrap();
            assert!(
                protocol::read::<BrokerReplyV3>(&mut client_tx_rx)
                    .await
                    .unwrap()
                    .accepted
            );
        }
        // 3. Spike GPU core temperature to 95°C -> 40ms thermal guard triggers EmergencyThermal RestoreNow!
        driver.temp_c.store(95, Ordering::Release);
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(
            restore_log
                .restored
                .lock()
                .unwrap()
                .iter()
                .any(|(k, r)| *k == lease && *r == RestoreTriggerReason::EmergencyThermal),
            "ThermalAndSensorGuard must trigger Watchdog RestoreNow at 95C"
        );
        assert_eq!(
            *restore_log.fan_indices.lock().unwrap(),
            vec![vec![1], vec![0, 2]]
        );

        // 4. Clean Shutdown finishes both server and Watchdog cleanly.
        protocol::write(
            &mut client_tx_rx,
            &BrokerCommandV3::Shutdown {
                sequence: 6,
                reason: "done".into(),
            },
        )
        .await
        .unwrap();
        let rep3: BrokerReplyV3 = protocol::read(&mut client_tx_rx).await.unwrap();
        assert!(rep3.accepted);

        srv_task.await.unwrap();
        let wd_summary = wd_task.await.unwrap();
        assert!(wd_summary.graceful_disarm);
    }

    #[tokio::test]
    async fn active_connection_responds_to_s0ix_suspend_and_service_shutdown_without_hanging() {
        let (wd_cmd_tx, wd_cmd_rx) = tokio::io::duplex(4096);
        let (wd_rep_tx, wd_rep_rx) = tokio::io::duplex(4096);
        let (_exit_tx, exit_rx) = oneshot::channel();
        let (_wd_ptx, wd_prx) = broadcast::channel(8);
        let (_topo_tx, topo_rx) = oneshot::channel();
        let restore_log = Arc::new(MockWatchdogRestore::default());

        let wd_task = tokio::spawn({
            let log = restore_log.clone();
            async move {
                run_watchdog_v3_loop(
                    wd_cmd_rx,
                    wd_rep_tx,
                    exit_rx,
                    wd_prx,
                    topo_rx,
                    log,
                    Duration::from_secs(5),
                    Duration::from_millis(200),
                )
                .await
                .unwrap()
            }
        });

        let (mut client_wire, server_wire) = tokio::io::duplex(8192);
        let driver = Arc::new(MockDriver {
            writes: Mutex::new(Vec::new()),
            temp_c: AtomicI32::new(55),
            return_missing_temp: AtomicBool::new(false),
        });
        let power_epoch = Arc::new(AtomicU64::new(0));
        let power_suspended = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(StopSignal::default());
        let (srv_ptx, mut srv_prx) = broadcast::channel(8);

        let srv_epoch = power_epoch.clone();
        let srv_susp = power_suspended.clone();
        let srv_shutdown = shutdown.clone();
        let mut wd_client = DuplexWatchdogClient {
            input: wd_cmd_tx,
            output: wd_rep_rx,
        };

        let srv_task = tokio::spawn(async move {
            serve_authenticated_v3_stream(
                server_wire,
                &srv_epoch,
                &srv_susp,
                srv_shutdown,
                &mut srv_prx,
                Some(&mut wd_client),
                driver,
                Duration::from_secs(2),
            )
            .await
            .unwrap();
            let _ = wd_client
                .send_watchdog_command(WatchdogCommandV3::DisarmAndExit {
                    reason: "serviceStop".into(),
                })
                .await;
        });

        // Arm a fan while client stays connected (idle on wire).
        let lease = sample_lease();
        protocol::write(
            &mut client_wire,
            &BrokerCommandV3::Write {
                request: BrokerRequestV3 {
                    sequence: 1,
                    lease: lease.clone(),
                    power_epoch: 0,
                    target: HardwareTargetV3::GpuFan {
                        device: sample_gpu(),
                        fan: 0,
                        control: GpuFanControl::FanTargetPercent,
                    },
                    value: Value::from(70),
                },
            },
        )
        .await
        .unwrap();
        assert!(
            protocol::read::<BrokerReplyV3>(&mut client_wire)
                .await
                .unwrap()
                .accepted
        );

        // 1. Trigger S0ix Suspend while client is idle -> immediately restores & rejects writes!
        srv_ptx.send(PowerEvent::Suspend).unwrap();
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert!(power_suspended.load(Ordering::Acquire));
        assert!(restore_log
            .restored
            .lock()
            .unwrap()
            .iter()
            .any(|(k, r)| *k == lease && *r == RestoreTriggerReason::PowerSuspendOrShutdown));

        // 2. Subsequent write during suspend MUST be rejected with POWER_SUSPENDED!
        protocol::write(
            &mut client_wire,
            &BrokerCommandV3::Write {
                request: BrokerRequestV3 {
                    sequence: 2,
                    lease: lease.clone(),
                    power_epoch: 0,
                    target: HardwareTargetV3::GpuPower {
                        device: sample_gpu(),
                        control: Control::PowerLimitWatts,
                    },
                    value: Value::from(250),
                },
            },
        )
        .await
        .unwrap();
        let rep2: BrokerReplyV3 = protocol::read(&mut client_wire).await.unwrap();
        assert!(!rep2.accepted);
        assert_eq!(rep2.error_code, Some(BrokerErrorCodeV3::PowerSuspended));

        // 3. Trigger SERVICE_CONTROL_STOP while client_wire is still open -> must exit immediately!
        shutdown.stop();
        tokio::time::timeout(Duration::from_millis(500), srv_task)
            .await
            .expect("connection loop must exit immediately on shutdown without hanging on read")
            .unwrap();
        let wd_summary = wd_task.await.unwrap();
        assert!(wd_summary.graceful_disarm);
    }

    #[tokio::test]
    async fn lost_power_observer_requires_a_matching_positive_worker_ack() {
        for (sequence, accepted) in [(1, false), (2, true), (1, true)] {
            let (_client, proxy) = tokio::io::duplex(1024);
            let (worker, mut peer) = tokio::io::duplex(1024);
            let (events, mut power) = broadcast::channel(1);
            drop(events);
            let stop = Arc::new(StopSignal::default());
            let task = tokio::spawn(async move {
                proxy_v3_stream(proxy, worker, stop, &mut power).await
            });
            let command: BrokerCommandV3 = protocol::read(&mut peer).await.unwrap();
            assert!(matches!(command, BrokerCommandV3::Shutdown { sequence: 1, .. }));
            protocol::write(
                &mut peer,
                &BrokerReplyV3 {
                    sequence,
                    accepted,
                    value: None,
                    error_code: None,
                },
            )
            .await
            .unwrap();
            assert_eq!(task.await.unwrap().is_ok(), accepted && sequence == 1);
        }
    }

    #[tokio::test]
    async fn trampoline_proxy_forwards_commands_and_shuts_down_worker_on_service_stop() {
        let (mut client_wire, proxy_client_side) = tokio::io::duplex(8192);
        let (proxy_worker_side, worker_wire) = tokio::io::duplex(8192);
        let proxy_shutdown = Arc::new(StopSignal::default());
        let (_ptx, mut prx) = broadcast::channel(4);

        let driver = Arc::new(MockDriver {
            writes: Mutex::new(Vec::new()),
            temp_c: AtomicI32::new(60),
            return_missing_temp: AtomicBool::new(false),
        });
        let worker_epoch = Arc::new(AtomicU64::new(0));
        let worker_susp = Arc::new(AtomicBool::new(false));
        let worker_shutdown = Arc::new(StopSignal::default());
        let (_wptx, mut wprx) = broadcast::channel(4);

        let drv_clone = driver.clone();
        let worker_task = tokio::spawn(async move {
            serve_authenticated_v3_stream(
                worker_wire,
                &worker_epoch,
                &worker_susp,
                worker_shutdown,
                &mut wprx,
                None,
                drv_clone,
                Duration::from_secs(2),
            )
            .await
            .unwrap();
        });

        let ps = proxy_shutdown.clone();
        let proxy_task = tokio::spawn(async move {
            proxy_v3_stream(proxy_client_side, proxy_worker_side, ps, &mut prx)
                .await
                .unwrap();
        });

        protocol::write(
            &mut client_wire,
            &BrokerCommandV3::Write {
                request: BrokerRequestV3 {
                    sequence: 1,
                    lease: sample_lease(),
                    power_epoch: 0,
                    target: HardwareTargetV3::GpuPower {
                        device: sample_gpu(),
                        control: Control::PowerLimitWatts,
                    },
                    value: Value::from(280),
                },
            },
        )
        .await
        .unwrap();
        let rep: BrokerReplyV3 = protocol::read(&mut client_wire).await.unwrap();
        assert!(rep.accepted);
        assert_eq!(rep.value, Some(Value::from(280)));
        assert_eq!(driver.writes.lock().unwrap().as_slice(), ["power:280"]);

        // Service stop cleanly shuts down both proxy AND interactive worker!
        proxy_shutdown.stop();
        tokio::time::timeout(Duration::from_millis(500), proxy_task)
            .await
            .expect("proxy exits cleanly on shutdown")
            .unwrap();
        tokio::time::timeout(Duration::from_millis(500), worker_task)
            .await
            .expect("worker exits cleanly after forwarded Shutdown")
            .unwrap();
    }

    #[tokio::test]
    async fn self_trampoline_handshake_uses_own_identity_and_passes_interactive_worker_verification(
    ) {
        let exe = std::env::current_exe().unwrap();
        let hs = build_self_trampoline_handshake("mijia.pc-hardware-control")
            .expect("self trampoline handshake must build");
        assert_eq!(hs.mode, BrokerMode::InteractiveWorker);
        assert_eq!(hs.client_pid, std::process::id());
        assert_eq!(hs.client_session_id, peer::current_session_id().unwrap());
        assert!(hs.validate().is_ok());

        // Session 0 handshake from Windows service must ALSO pass BrokerHandshakeV3::validate()!
        let session0_hs = BrokerHandshakeV3 {
            client_session_id: 0,
            ..hs.clone()
        };
        assert!(session0_hs.validate().is_ok());

        // Verify live InteractiveWorker Named Pipe verification succeeds with self-signed handshake.
        let pipe_name = format!(r"\\.\pipe\mijia-trampoline-test-{}", peer::random_uuid());
        let server =
            peer::create_secured_pipe_server(&pipe_name, BrokerMode::InteractiveWorker).unwrap();
        let client_pipe = pipe_name.clone();
        let client_hs = hs.clone();
        let client_task = tokio::spawn(async move {
            let mut client = ClientOptions::new().open(&client_pipe).unwrap();
            protocol::write(&mut client, &client_hs).await.unwrap();
            protocol::read::<BrokerReplyV3>(&mut client).await.unwrap()
        });
        server.connect().await.unwrap();
        let power_epoch = Arc::new(AtomicU64::new(0));
        let power_suspended = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(StopSignal::default());
        let (_ptx, mut prx) = broadcast::channel(4);
        let driver: Arc<dyn HardwareDriverV3> = Arc::new(MockDriver::default());
        let srv_task = tokio::spawn({
            let shutdown = shutdown.clone();
            let exe = exe.clone();
            async move {
                handle_v3_pipe_connection(
                    server,
                    BrokerMode::InteractiveWorker,
                    &exe,
                    None,
                    &power_epoch,
                    &power_suspended,
                    shutdown,
                    &mut prx,
                    None,
                    driver,
                    Duration::from_secs(2),
                )
                .await
            }
        });
        let reply = client_task.await.unwrap();
        assert!(
            reply.accepted,
            "InteractiveWorker must accept self-signed service handshake"
        );
        shutdown.stop();
        let _ = tokio::time::timeout(Duration::from_millis(500), srv_task).await;
    }

    #[tokio::test]
    async fn manual_fan_write_is_hard_rejected_when_watchdog_is_missing() {
        let (mut client_wire, server_wire) = tokio::io::duplex(4096);
        let driver = Arc::new(MockDriver::default());
        let power_epoch = Arc::new(AtomicU64::new(0));
        let power_suspended = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(StopSignal::default());
        let (_ptx, mut prx) = broadcast::channel(4);

        let srv_driver = driver.clone();
        let srv_task = tokio::spawn({
            let power_epoch = power_epoch.clone();
            let power_suspended = power_suspended.clone();
            let shutdown = shutdown.clone();
            async move {
                serve_authenticated_v3_stream(
                    server_wire,
                    &power_epoch,
                    &power_suspended,
                    shutdown,
                    &mut prx,
                    None, // Watchdog missing!
                    srv_driver,
                    Duration::from_secs(2),
                )
                .await
                .unwrap();
            }
        });

        for (seq, control, val) in [
            (1, GpuFanControl::FanMode, 1),
            (2, GpuFanControl::FanTargetPercent, 75),
        ] {
            protocol::write(
                &mut client_wire,
                &BrokerCommandV3::Write {
                    request: BrokerRequestV3 {
                        sequence: seq,
                        lease: sample_lease(),
                        power_epoch: 0,
                        target: HardwareTargetV3::GpuFan {
                            device: sample_gpu(),
                            fan: 0,
                            control,
                        },
                        value: Value::from(val),
                    },
                },
            )
            .await
            .unwrap();
            let rep: BrokerReplyV3 = protocol::read(&mut client_wire).await.unwrap();
            assert!(!rep.accepted);
            assert_eq!(rep.error_code, Some(BrokerErrorCodeV3::DriverUnavailable));
        }
        assert!(
            driver.writes.lock().unwrap().is_empty(),
            "driver must NEVER be touched for manual fan override without Watchdog"
        );
        drop(client_wire);
        srv_task.await.unwrap();
    }

    #[tokio::test]
    async fn handle_v3_write_rejects_mismatched_lease_bus_or_physical_id() {
        let (mut client_wire, server_wire) = tokio::io::duplex(4096);
        let driver = Arc::new(MockDriver::default());
        let power_epoch = Arc::new(AtomicU64::new(0));
        let power_suspended = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(StopSignal::default());
        let (_ptx, mut prx) = broadcast::channel(4);

        let srv_driver = driver.clone();
        let srv_task = tokio::spawn({
            let power_epoch = power_epoch.clone();
            let power_suspended = power_suspended.clone();
            let shutdown = shutdown.clone();
            async move {
                serve_authenticated_v3_stream(
                    server_wire,
                    &power_epoch,
                    &power_suspended,
                    shutdown,
                    &mut prx,
                    None,
                    srv_driver,
                    Duration::from_secs(2),
                )
                .await
                .unwrap();
            }
        });

        // 1. Lease bound to different PCI bus/instance cannot write to sample_gpu()!
        let wrong_gpu_lease = HardwareLeaseKey {
            plugin_id: "mijia.pc-hardware-control".into(),
            bus: HardwareBusKind::Gpu,
            physical_id: "pci:0000:02:00.0:GPU-OTHER-9999".into(),
        };
        protocol::write(
            &mut client_wire,
            &BrokerCommandV3::Write {
                request: BrokerRequestV3 {
                    sequence: 1,
                    lease: wrong_gpu_lease,
                    power_epoch: 0,
                    target: HardwareTargetV3::GpuPower {
                        device: sample_gpu(),
                        control: Control::PowerLimitWatts,
                    },
                    value: Value::from(250),
                },
            },
        )
        .await
        .unwrap();
        let rep1: BrokerReplyV3 = protocol::read(&mut client_wire).await.unwrap();
        assert!(!rep1.accepted);
        assert_eq!(rep1.error_code, Some(BrokerErrorCodeV3::InvalidTarget));

        // 2. Lease bound to MotherboardPwm cannot write to GpuPower!
        let wrong_bus_lease = HardwareLeaseKey {
            plugin_id: "mijia.pc-hardware-control".into(),
            bus: HardwareBusKind::MotherboardPwm,
            physical_id: "pci:0000:01:00.0:GPU-MOCK-0001".into(),
        };
        protocol::write(
            &mut client_wire,
            &BrokerCommandV3::Write {
                request: BrokerRequestV3 {
                    sequence: 2,
                    lease: wrong_bus_lease,
                    power_epoch: 0,
                    target: HardwareTargetV3::GpuPower {
                        device: sample_gpu(),
                        control: Control::PowerLimitWatts,
                    },
                    value: Value::from(250),
                },
            },
        )
        .await
        .unwrap();
        let rep2: BrokerReplyV3 = protocol::read(&mut client_wire).await.unwrap();
        assert!(!rep2.accepted);
        assert_eq!(rep2.error_code, Some(BrokerErrorCodeV3::InvalidTarget));
        assert!(driver.writes.lock().unwrap().is_empty());

        drop(client_wire);
        srv_task.await.unwrap();
    }
}
