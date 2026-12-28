//! Windows Service (`MijiaDesktopHardwareControl`), Session 0 driver probe & zero-UAC
//! interactive trampoline (ADR-05), and unified v3 broker request server.
use crate::{
    bus_lock::{required_mutexes_for_bus, win32 as bus_win32, BusContentionTracker, HardwareLeaseTable},
    gpu, peer,
    protocol::{
        self,
        v3::{
            BrokerErrorCodeV3, BrokerHandshakeV3, BrokerMode, BrokerReplyV3, BrokerRequestV3,
            HardwareRestoreAction, HardwareRestorePlan, HardwareTargetV3, RestoreTriggerReason,
            WatchdogCommandV3, BUS_MUTEX_TIMEOUT_MS, PROTOCOL_VERSION_V3, SERVICE_PIPE_NAME_V3,
        },
    },
    recovery_v3::{validate_write_bounds, BrokerPowerSignals, PowerEvent, WatchdogV3},
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::c_void,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::sync::{broadcast, Notify};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FreeLibrary, GetLastError, LocalFree, HANDLE},
    Security::{
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW,
            SE_FILE_OBJECT, SDDL_REVISION_1,
        },
        DuplicateTokenEx, SecurityImpersonation, SetTokenInformation, TokenPrimary,
        TokenSessionId, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
        TOKEN_ALL_ACCESS, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY,
    },
    System::{
        LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
        RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken},
        Services::{
            ChangeServiceConfig2W, CloseServiceHandle, ControlService, CreateServiceW,
            DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
            RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW,
            StartServiceW, SC_MANAGER_ALL_ACCESS, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
            SERVICE_ACCEPT_POWEREVENT, SERVICE_ACCEPT_PRESHUTDOWN, SERVICE_ACCEPT_STOP,
            SERVICE_ALL_ACCESS, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONTROL_INTERROGATE,
            SERVICE_CONTROL_POWEREVENT, SERVICE_CONTROL_PRESHUTDOWN, SERVICE_CONTROL_STOP,
            SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL,
            SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING,
            SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STATUS_PROCESS, SERVICE_STOP,
            SERVICE_STOPPED, SERVICE_STOP_PENDING, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
        },
        Threading::{
            CreateProcessAsUserW, GetCurrentProcess, OpenProcessToken, CREATE_NO_WINDOW,
            PROCESS_INFORMATION, STARTUPINFOW,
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

    // When running in Session 0, if any vendor DLL exists but inventory enumeration returns 0
    // (typical ADLX / NVAPI interactive desktop dependency), automatically trigger the
    // zero-UAC interactive trampoline.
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

/// Abstraction for ADR-05 Session 0 -> Interactive Desktop zero-UAC trampoline.
/// Allows deterministic offline testing without requiring `LocalSystem` / `SE_TCB_NAME`.
pub trait InteractiveTrampoline: Send + Sync {
    fn spawn_interactive_worker(&self, pipe_id: uuid::Uuid) -> io::Result<u32>;
}

/// Native Windows Session 0 trampoline using `WTSGetActiveConsoleSessionId` +
/// `WTSQueryUserToken` (or `DuplicateTokenEx` + `SetTokenInformation(TokenSessionId)` fallback) +
/// `CreateProcessAsUserW` launching same-binary `mijia-hardware-broker.exe --interactive-worker`.
#[derive(Default)]
pub struct Win32Session0Trampoline;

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

        // Obtain primary token for the target interactive session (prefer LocalSystem duplicate
        // switched into target SessionId so elevated privileges are retained with zero UAC prompt;
        // also validate WTSQueryUserToken availability on the target session).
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
            CloseHandle(pi.hProcess);
        }
        Ok(child_pid)
    }
}

/// Decides whether Session 0 should run hardware operations in-process or delegate via the
/// zero-UAC interactive trampoline (ADR-05).
pub fn decide_trampoline_fallback(
    report: &Session0ProbeReport,
    trampoline: &dyn InteractiveTrampoline,
) -> io::Result<Option<u32>> {
    if !report.needs_interactive_trampoline {
        return Ok(None);
    }
    let pipe_id = peer::random_uuid();
    let pid = trampoline.spawn_interactive_worker(pipe_id)?;
    Ok(Some(pid))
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
    // Extract DACL from security descriptor and apply as protected DACL.
    use windows_sys::Win32::Security::GetSecurityDescriptorDacl;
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
/// installs/starts the optional `MijiaDesktopHardwareControl` Windows service.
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

    let manifest = peer::BrokerManifestV3 {
        schema_version: 1,
        client_executable: client_name,
        client_sha256,
    };
    let manifest_path = broker_exe.with_file_name(peer::BROKER_MANIFEST_FILE);
    let tmp = manifest_path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&manifest).map_err(io::Error::other)?)?;
    std::fs::rename(&tmp, &manifest_path)?;
    let _ = apply_protected_manifest_acl(&manifest_path);

    // Stop any previous instance cleanly before updating service binary config.
    let _ = stop_service();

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
        ScHandle(existing)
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
        // ERROR_SERVICE_ALREADY_RUNNING (1056) is fine.
        if err != 1056 {
            return Err(io::Error::from_raw_os_error(err as i32));
        }
    }
    Ok(())
}

/// Stops `MijiaDesktopHardwareControl` and waits up to 10s until `SERVICE_STOPPED`
/// (ensuring Watchdog received `DisarmAndExit` and released `mijia-hardware-broker.exe`).
pub fn stop_service() -> io::Result<()> {
    let scm_raw = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if scm_raw.is_null() {
        return Ok(());
    }
    let scm = ScHandle(scm_raw);
    let svc_name = peer::wide(peer::SERVICE_NAME);
    let svc_raw = unsafe {
        OpenServiceW(
            scm.0,
            svc_name.as_ptr(),
            SERVICE_STOP | SERVICE_QUERY_STATUS,
        )
    };
    if svc_raw.is_null() {
        return Ok(());
    }
    let svc = ScHandle(svc_raw);
    let mut status = SERVICE_STATUS::default();
    let _ = unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status) };

    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let mut proc_status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0u32;
        if unsafe {
            QueryServiceStatusEx(
                svc.0,
                SC_STATUS_PROCESS_INFO,
                (&mut proc_status as *mut SERVICE_STATUS_PROCESS).cast(),
                std::mem::size_of_val(&proc_status) as u32,
                &mut needed,
            )
        } != 0
            && proc_status.dwCurrentState == SERVICE_STOPPED
        {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Stops and removes `MijiaDesktopHardwareControl` and deletes `hardware-broker.manifest.json`.
pub fn remove_service() -> io::Result<()> {
    let _ = stop_service();
    let scm_raw = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if !scm_raw.is_null() {
        let scm = ScHandle(scm_raw);
        let svc_name = peer::wide(peer::SERVICE_NAME);
        let svc_raw = unsafe { OpenServiceW(scm.0, svc_name.as_ptr(), SERVICE_ALL_ACCESS) };
        if !svc_raw.is_null() {
            let svc = ScHandle(svc_raw);
            let _ = unsafe { DeleteService(svc.0) };
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_file_name(peer::BROKER_MANIFEST_FILE));
    }
    Ok(())
}

// ============================================================================
// Unified v3 Request Server (`--service`, `--v3-session`, `--interactive-worker`)
// ============================================================================

struct ServiceControlState {
    status_handle: Mutex<isize>,
    shutdown: Arc<Notify>,
    power_tx: broadcast::Sender<PowerEvent>,
}

static SERVICE_STATE: OnceLock<ServiceControlState> = OnceLock::new();

fn report_scm_status(handle: SERVICE_STATUS_HANDLE, state: u32, checkpoint: u32, wait_hint_ms: u32) {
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
        dwWin32ExitCode: 0,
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
            // Report SERVICE_STOP_PENDING first; synchronous restore + Watchdog DisarmAndExit
            // completes inside the main service loop before SERVICE_STOPPED is reported!
            report_scm_status(handle, SERVICE_STOP_PENDING, 1, 5_000);
            state.shutdown.notify_waiters();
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
        _ => 120, // ERROR_CALL_NOT_IMPLEMENTED
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let name = peer::wide(peer::SERVICE_NAME);
    let handle = RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(service_ctrl_handler), ptr::null_mut());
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
            report_scm_status(handle, SERVICE_STOPPED, 0, 0);
            return;
        }
    };
    report_scm_status(handle, SERVICE_RUNNING, 0, 0);
    let _ = rt.block_on(run_v3_service_loop());
    report_scm_status(handle, SERVICE_STOPPED, 0, 0);
}

pub fn run_windows_service() -> io::Result<()> {
    let (power_tx, _) = broadcast::channel(16);
    let _ = SERVICE_STATE.set(ServiceControlState {
        status_handle: Mutex::new(0),
        shutdown: Arc::new(Notify::new()),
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

    // ADR-05: Check whether Session 0 drivers need the zero-UAC interactive trampoline.
    let probe = probe_session0_drivers();
    let _trampoline_pid = decide_trampoline_fallback(&probe, &Win32Session0Trampoline).ok();

    let power_signals = BrokerPowerSignals::register().ok();
    let power_epoch = Arc::new(AtomicU64::new(0));
    let power_suspended = Arc::new(AtomicBool::new(false));
    let mut watchdog = WatchdogV3::start().ok();

    let mut scm_power_rx = state.power_tx.subscribe();
    let mut sig_power_rx = power_signals.as_ref().map(BrokerPowerSignals::subscribe);
    let shutdown = state.shutdown.clone();

    loop {
        let server = peer::create_secured_pipe_server(SERVICE_PIPE_NAME_V3, BrokerMode::Service)?;
        tokio::select! {
            biased;
            _ = shutdown.notified() => break,
            ev = scm_power_rx.recv() => {
                apply_power_event(ev.ok(), &power_epoch, &power_suspended);
            }
            ev = async {
                match sig_power_rx.as_mut() {
                    Some(rx) => rx.recv().await.ok(),
                    None => std::future::pending().await,
                }
            } => {
                apply_power_event(ev, &power_epoch, &power_suspended);
            }
            accepted = server.connect() => {
                if accepted.is_ok() {
                    let _ = handle_v3_connection(
                        server,
                        BrokerMode::Service,
                        &expected_client,
                        Some(&manifest.client_sha256),
                        &power_epoch,
                        &power_suspended,
                        &mut watchdog,
                    ).await;
                }
            }
        }
    }

    // Synchronous restore & graceful Watchdog shutdown before reporting SERVICE_STOPPED.
    if let Some(wd) = watchdog.take() {
        let _ = wd.graceful_shutdown("serviceStopOrPreshutdown").await;
    }
    Ok(())
}

/// Runs a portable/dev session or interactive worker v3 Named Pipe server.
pub async fn serve_v3_session(
    id: uuid::Uuid,
    parent_pid: u32,
    mode: BrokerMode,
) -> io::Result<()> {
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
    let expected_client = broker_exe.with_file_name("mijia-desktop.exe");
    let pipe_name = protocol::pipe_name(id);
    let server = peer::create_secured_pipe_server(&pipe_name, mode)?;

    let power_epoch = Arc::new(AtomicU64::new(0));
    let power_suspended = Arc::new(AtomicBool::new(false));
    let _power_signals = BrokerPowerSignals::register().ok();
    let mut watchdog = WatchdogV3::start().ok();

    tokio::time::timeout(Duration::from_secs(10), server.connect()).await??;
    let res = handle_v3_connection(
        server,
        mode,
        &expected_client,
        None,
        &power_epoch,
        &power_suspended,
        &mut watchdog,
    )
    .await;

    if let Some(wd) = watchdog.take() {
        let _ = wd.graceful_shutdown("sessionClosed").await;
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
            power_epoch.fetch_add(1, Ordering::AcqRel);
            power_suspended.store(false, Ordering::Release);
        }
        None => {}
    }
}

async fn handle_v3_connection(
    mut wire: tokio::net::windows::named_pipe::NamedPipeServer,
    mode: BrokerMode,
    expected_client_exe: &Path,
    expected_sha256: Option<&str>,
    power_epoch: &Arc<AtomicU64>,
    power_suspended: &Arc<AtomicBool>,
    watchdog: &mut Option<WatchdogV3>,
) -> io::Result<()> {
    let verified = peer::verify_pipe_client(
        wire.as_raw_handle(),
        mode,
        expected_client_exe,
        expected_sha256,
    )
    .map_err(|_| io::Error::from(io::ErrorKind::PermissionDenied))?;

    let handshake: BrokerHandshakeV3 =
        tokio::time::timeout(Duration::from_secs(5), protocol::read(&mut wire)).await??;
    if handshake.protocol_version != PROTOCOL_VERSION_V3
        || handshake.client_pid != verified.pid
        || handshake.client_session_id != verified.session_id
        || !handshake.client_sha256.eq_ignore_ascii_case(&verified.sha256)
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

    let mut leases = HardwareLeaseTable::default();
    let mut contention = BusContentionTracker::default();
    let mut expected_seq = 0u32;

    loop {
        let req: BrokerRequestV3 = match protocol::read(&mut wire).await {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        };
        expected_seq = expected_seq.saturating_add(1);
        let cur_epoch = power_epoch.load(Ordering::Acquire);
        let suspended = power_suspended.load(Ordering::Acquire);

        let reply = if req.sequence != expected_seq || !req.target.valid() || !req.lease.valid() {
            BrokerReplyV3 {
                sequence: req.sequence,
                accepted: false,
                value: None,
                error_code: Some(BrokerErrorCodeV3::InvalidTarget),
            }
        } else if suspended || req.power_epoch != cur_epoch {
            BrokerReplyV3 {
                sequence: req.sequence,
                accepted: false,
                value: None,
                error_code: Some(BrokerErrorCodeV3::PowerSuspended),
            }
        } else {
            let now = Instant::now();
            let channel_key = format!("{:?}:{}", req.lease.bus, req.lease.physical_id);
            if let Err((code, _)) = contention.check_backoff(&channel_key, now) {
                BrokerReplyV3 {
                    sequence: req.sequence,
                    accepted: false,
                    value: None,
                    error_code: Some(code),
                }
            } else if leases
                .acquire(
                    format!("lease-{}", req.sequence),
                    req.lease.clone(),
                    cur_epoch,
                    now,
                )
                .is_err()
            {
                BrokerReplyV3 {
                    sequence: req.sequence,
                    accepted: false,
                    value: None,
                    error_code: Some(BrokerErrorCodeV3::LeaseConflict),
                }
            } else {
                // Acquire PC ecosystem global bus locks in strict 1->4 order (250ms timeout, NEVER bypass!).
                let bus_locks = required_mutexes_for_bus(req.lease.bus);
                match bus_win32::acquire_ordered_global(bus_locks, BUS_MUTEX_TIMEOUT_MS) {
                    Err(err) => {
                        if let crate::bus_lock::BusLockError::BusContention { mutex, .. } = err {
                            let _ = contention.record_contention(&channel_key, mutex, now);
                        }
                        BrokerReplyV3 {
                            sequence: req.sequence,
                            accepted: false,
                            value: None,
                            error_code: Some(err.broker_error_code()),
                        }
                    }
                    Ok(_bus_guard) => {
                        contention.record_success(&channel_key);
                        execute_v3_target(req, cur_epoch, suspended, watchdog).await
                    }
                }
            }
        };

        protocol::write(&mut wire, &reply).await?;
    }

    // Release all leases held by this disconnected client cleanly via Watchdog.
    for rec in leases.release_all() {
        if let Some(wd) = watchdog.as_mut() {
            let _ = wd
                .send_command(WatchdogCommandV3::RestoreNow {
                    lease: rec.key,
                    reason: RestoreTriggerReason::PluginUnloaded,
                })
                .await;
        }
    }
    Ok(())
}

async fn execute_v3_target(
    req: BrokerRequestV3,
    power_epoch: u64,
    power_suspended: bool,
    watchdog: &mut Option<WatchdogV3>,
) -> BrokerReplyV3 {
    let seq = req.sequence;
    let numeric = req.value.as_i64().and_then(|v| i32::try_from(v).ok());
    match req.target {
        HardwareTargetV3::GpuPower { device, control } => {
            let Some(val) = numeric else {
                return BrokerReplyV3 {
                    sequence: seq,
                    accepted: false,
                    value: None,
                    error_code: Some(BrokerErrorCodeV3::InvalidTarget),
                };
            };
            let Some(bounds) = gpu::power(control, &device, None) else {
                return BrokerReplyV3 {
                    sequence: seq,
                    accepted: false,
                    value: None,
                    error_code: Some(BrokerErrorCodeV3::DriverUnavailable),
                };
            };
            if let Err(code) =
                validate_write_bounds(val, bounds.min, bounds.max, bounds.step, power_suspended)
            {
                return BrokerReplyV3 {
                    sequence: seq,
                    accepted: false,
                    value: None,
                    error_code: Some(code),
                };
            }
            let ok = gpu::power(control, &device, Some(val)).is_some();
            BrokerReplyV3 {
                sequence: seq,
                accepted: ok,
                value: None,
                error_code: (!ok).then_some(BrokerErrorCodeV3::DriverUnavailable),
            }
        }
        HardwareTargetV3::GpuFan {
            device,
            fan,
            control,
        } => {
            use gpu::GpuFanControl::*;
            let Some(val) = numeric else {
                return BrokerReplyV3 {
                    sequence: seq,
                    accepted: false,
                    value: None,
                    error_code: Some(BrokerErrorCodeV3::InvalidTarget),
                };
            };
            match control {
                FanMode if val == 0 => {
                    let ok = if let Some(wd) = watchdog.as_mut() {
                        wd.send_command(WatchdogCommandV3::RestoreNow {
                            lease: req.lease,
                            reason: RestoreTriggerReason::PluginUnloaded,
                        })
                        .await
                        .unwrap_or(false)
                    } else {
                        gpu::fan_restore(&device, fan)
                    };
                    BrokerReplyV3 {
                        sequence: seq,
                        accepted: ok,
                        value: None,
                        error_code: (!ok).then_some(BrokerErrorCodeV3::DriverUnavailable),
                    }
                }
                FanMode if val == 1 => {
                    if let Some(wd) = watchdog.as_mut() {
                        let plan = HardwareRestorePlan {
                            lease: req.lease,
                            power_epoch,
                            actions: vec![HardwareRestoreAction::RestoreGpuFanAuto {
                                device: device.clone(),
                                fan,
                            }],
                        };
                        let _ = wd.send_command(WatchdogCommandV3::Arm { plan }).await;
                    }
                    let ok = gpu::fan_write(&device, fan, None).is_some();
                    BrokerReplyV3 {
                        sequence: seq,
                        accepted: ok,
                        value: None,
                        error_code: (!ok).then_some(BrokerErrorCodeV3::DriverUnavailable),
                    }
                }
                FanTargetPercent => {
                    if let Err(code) = validate_write_bounds(val, 1, 100, 1, power_suspended) {
                        return BrokerReplyV3 {
                            sequence: seq,
                            accepted: false,
                            value: None,
                            error_code: Some(code),
                        };
                    }
                    let ok = gpu::fan_write(&device, fan, Some(val)).is_some();
                    BrokerReplyV3 {
                        sequence: seq,
                        accepted: ok,
                        value: None,
                        error_code: (!ok).then_some(BrokerErrorCodeV3::DriverUnavailable),
                    }
                }
                _ => BrokerReplyV3 {
                    sequence: seq,
                    accepted: false,
                    value: None,
                    error_code: Some(BrokerErrorCodeV3::InvalidTarget),
                },
            }
        }
        HardwareTargetV3::GpuTempLimit { .. }
        | HardwareTargetV3::MotherboardPwm { .. }
        | HardwareTargetV3::WmiChannel { .. } => BrokerReplyV3 {
            sequence: seq,
            accepted: false,
            value: None,
            error_code: Some(BrokerErrorCodeV3::DriverUnavailable),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct MockTrampoline {
        spawned: Mutex<Vec<uuid::Uuid>>,
    }

    impl InteractiveTrampoline for MockTrampoline {
        fn spawn_interactive_worker(&self, pipe_id: uuid::Uuid) -> io::Result<u32> {
            self.spawned.lock().unwrap().push(pipe_id);
            Ok(9999)
        }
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
        assert_eq!(
            decide_trampoline_fallback(&fallback_report, &mock).unwrap(),
            Some(9999)
        );
        assert_eq!(mock.spawned.lock().unwrap().len(), 1);
    }

    #[test]
    fn probe_session0_is_purely_read_only_and_returns_valid_report() {
        let report = probe_session0_drivers();
        assert_eq!(report.is_session0, report.session_id == 0);
        // Serialize cleanly for `--probe-session0` CLI output.
        let json = serde_json::to_value(&report).unwrap();
        assert!(json.get("sessionId").is_some());
        assert!(json.get("needsInteractiveTrampoline").is_some());
    }
}
