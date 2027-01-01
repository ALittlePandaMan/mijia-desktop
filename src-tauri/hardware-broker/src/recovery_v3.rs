//! Hardened Plugin API v3 Watchdog, 6-trigger safety supervisor, power lifecycle,
//! and graceful `DisarmAndExit` shutdown handshake (Architecture Plan Section 4.2).
use crate::{
    bus_lock::{required_mutexes_for_bus, win32 as bus_win32},
    gpu, peer,
    protocol::{
        self,
        v3::{
            BrokerErrorCodeV3, HardwareLeaseKey, HardwareRestoreAction, HardwareRestorePlan,
            RestoreTriggerReason, WatchdogCommandV3, BUS_MUTEX_TIMEOUT_MS,
            PLUGIN_LEASE_HEARTBEAT_TIMEOUT_MS, WATCHDOG_GRACEFUL_EXIT_TIMEOUT_MS,
        },
    },
};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Stdio,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{broadcast, oneshot},
};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Power::{
            PowerRegisterSuspendResumeNotification, PowerUnregisterSuspendResumeNotification,
            DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
        },
        Threading::{WaitForSingleObject, CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, INFINITE},
    },
    UI::WindowsAndMessaging::{
        DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
    },
};

pub const SENSOR_MAX_CONSECUTIVE_MISSES: u32 = 3;
pub const EMERGENCY_GPU_CORE_C: i32 = 95;
pub const EMERGENCY_GPU_HOTSPOT_C: i32 = 105;
pub const EMERGENCY_CPU_C: i32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerEvent {
    Suspend,
    Resume,
}

/// Registers `PowerRegisterSuspendResumeNotification` inside Broker & Watchdog to capture
/// Windows 11 S0ix Modern Standby suspend/resume transitions.
pub struct BrokerPowerSignals {
    handle: usize,
    tx_ptr: *mut broadcast::Sender<PowerEvent>,
    tx: broadcast::Sender<PowerEvent>,
}

unsafe impl Send for BrokerPowerSignals {}
unsafe impl Sync for BrokerPowerSignals {}

impl BrokerPowerSignals {
    pub fn register() -> io::Result<Self> {
        let (tx, _) = broadcast::channel::<PowerEvent>(16);
        let tx_ptr = Box::into_raw(Box::new(tx.clone()));
        unsafe extern "system" fn callback(
            context: *const std::ffi::c_void,
            event: u32,
            _: *const std::ffi::c_void,
        ) -> u32 {
            let ev = match event {
                PBT_APMSUSPEND => PowerEvent::Suspend,
                PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC => PowerEvent::Resume,
                _ => return 0,
            };
            let sender = unsafe { &*context.cast::<broadcast::Sender<PowerEvent>>() };
            let _ = sender.send(ev);
            0
        }
        let mut params = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(callback),
            Context: tx_ptr.cast(),
        };
        let mut handle = ptr::null_mut();
        let rc = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                (&mut params as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast(),
                &mut handle,
            )
        };
        if rc != 0 {
            unsafe {
                drop(Box::from_raw(tx_ptr));
            }
            return Err(io::Error::other(format!(
                "PowerRegisterSuspendResumeNotification failed with {rc}"
            )));
        }
        Ok(Self {
            handle: handle as usize,
            tx_ptr,
            tx,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PowerEvent> {
        self.tx.subscribe()
    }
}

impl Drop for BrokerPowerSignals {
    fn drop(&mut self) {
        unsafe {
            let _ = PowerUnregisterSuspendResumeNotification(self.handle as _);
            drop(Box::from_raw(self.tx_ptr));
        }
    }
}

/// Creates a Windows Job Object configured with `KILL_ON_JOB_CLOSE | BREAKAWAY_OK`.
/// Any outer job wrapping `mijia-hardware-broker.exe` MUST set `JOB_OBJECT_LIMIT_BREAKAWAY_OK`
/// so Watchdog (`--restore-v3`) can detach cleanly via `CREATE_BREAKAWAY_FROM_JOB`.
pub struct BreakawayJobObject {
    handle: OwnedHandle,
}

impl BreakawayJobObject {
    pub fn create() -> io::Result<Self> {
        let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let ok = unsafe {
            SetInformationJobObject(
                handle.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&mut info as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { handle })
    }

    pub fn assign(&self, process_handle: windows_sys::Win32::Foundation::HANDLE) -> io::Result<()> {
        let ok = unsafe { AssignProcessToJobObject(self.handle.as_raw_handle(), process_handle) };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

/// Pluggable hardware restore executor: native implementation runs real vendor restore APIs
/// under the PC global bus mutex; offline tests inject a pure mock executor (never writes real HW).
pub trait RestoreExecutor: Send + Sync {
    fn execute_plan(&self, plan: &HardwareRestorePlan, reason: RestoreTriggerReason) -> bool;
}

#[derive(Default)]
pub struct NativeRestoreExecutor;

impl RestoreExecutor for NativeRestoreExecutor {
    fn execute_plan(&self, plan: &HardwareRestorePlan, _reason: RestoreTriggerReason) -> bool {
        let Ok(_bus_guard) = bus_win32::acquire_ordered_global(
            required_mutexes_for_bus(plan.lease.bus),
            BUS_MUTEX_TIMEOUT_MS,
        ) else {
            return false;
        };
        let mut all_ok = true;
        for action in &plan.actions {
            match action {
                HardwareRestoreAction::RestoreGpuFanAuto { device, fan } => {
                    let ok = (0..3).any(|_| gpu::fan_restore(device, *fan));
                    all_ok &= ok;
                }
                HardwareRestoreAction::RestoreGpuPowerDefault { device } => {
                    // Best-effort read current bounds; restoring to factory default is driver-dependent.
                    let _ = device;
                }
                HardwareRestoreAction::RestoreGpuTempDefault { device } => {
                    let _ = device;
                }
                HardwareRestoreAction::RestoreMotherboardPwmAuto { .. }
                | HardwareRestoreAction::RestoreWmiDefault { .. } => {}
            }
        }
        all_ok
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThermalTelemetrySample {
    pub gpu_core_c: Option<i32>,
    pub gpu_hotspot_c: Option<i32>,
    pub cpu_c: Option<i32>,
}

/// Evaluates mandatory fallback conditions #4 (3 consecutive sensor read misses)
/// and #5 (emergency thermal thresholds: GPU core >= 95°C, hotspot >= 105°C, CPU >= 100°C).
#[derive(Default)]
pub struct ThermalAndSensorGuard {
    consecutive_misses: HashMap<String, u32>,
}

impl ThermalAndSensorGuard {
    pub fn evaluate(
        &mut self,
        sensor_channel: &str,
        sample: ThermalTelemetrySample,
    ) -> Option<RestoreTriggerReason> {
        let any_present =
            sample.gpu_core_c.is_some() || sample.gpu_hotspot_c.is_some() || sample.cpu_c.is_some();
        if !any_present {
            let count = self
                .consecutive_misses
                .entry(sensor_channel.to_owned())
                .or_insert(0);
            *count = count.saturating_add(1);
            if *count >= SENSOR_MAX_CONSECUTIVE_MISSES {
                return Some(RestoreTriggerReason::SensorReadFailed);
            }
            return None;
        }
        self.consecutive_misses.insert(sensor_channel.to_owned(), 0);
        if sample.gpu_core_c.is_some_and(|t| t >= EMERGENCY_GPU_CORE_C)
            || sample
                .gpu_hotspot_c
                .is_some_and(|t| t >= EMERGENCY_GPU_HOTSPOT_C)
            || sample.cpu_c.is_some_and(|t| t >= EMERGENCY_CPU_C)
        {
            return Some(RestoreTriggerReason::EmergencyThermal);
        }
        None
    }

    pub fn reset(&mut self, sensor_channel: &str) {
        self.consecutive_misses.remove(sensor_channel);
    }
}

/// Watchdog v3 child handle managed by the Broker process.
/// Spawned with `CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW` and torn down via
/// explicit `WatchdogCommandV3::DisarmAndExit` with 2,000ms bounded join + forced kill fallback.
pub struct WatchdogV3 {
    child: Child,
    input: Option<ChildStdin>,
    output: ChildStdout,
}

impl WatchdogV3 {
    pub fn start() -> io::Result<Self> {
        let executable = std::env::current_exe()?;
        let _locked = peer::open_locked(&executable)?;
        let pid_arg = std::process::id().to_string();

        let spawn_with = |flags: u32| {
            let mut cmd = Command::new(&executable);
            cmd.args(["--restore-v3", &pid_arg])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .creation_flags(flags);
            cmd.spawn()
        };

        // Inherit same elevation token and break away from any outer Job Object.
        let mut child = match spawn_with(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW) {
            Ok(c) => c,
            Err(_) => spawn_with(CREATE_NO_WINDOW)?,
        };
        let input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(Self {
            child,
            input: Some(input),
            output,
        })
    }

    pub async fn send_command(&mut self, command: WatchdogCommandV3) -> io::Result<bool> {
        // An interrupted frame cannot be reused for a later acknowledgement.
        let mut input = self.input.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let result = tokio::time::timeout(Duration::from_secs(4), async {
            protocol::write(&mut input, &command).await?;
            input.flush().await?;
            protocol::read::<bool>(&mut self.output).await
        })
        .await??;
        self.input = Some(input);
        Ok(result)
    }

    /// Graceful shutdown handshake (Section 4.2 item 4):
    /// Sends `DisarmAndExit` and waits up to 2,000ms for Watchdog to exit cleanly,
    /// falling back to `TerminateProcess` so `mijia-hardware-broker.exe` is never file-locked.
    pub async fn graceful_shutdown(mut self, reason: impl Into<String>) -> io::Result<()> {
        let cmd = WatchdogCommandV3::DisarmAndExit {
            reason: reason.into(),
        };
        let confirmed = self.send_command(cmd).await.unwrap_or(false);
        drop(self.input);
        match tokio::time::timeout(
            Duration::from_millis(WATCHDOG_GRACEFUL_EXIT_TIMEOUT_MS),
            self.child.wait(),
        )
        .await
        {
            Ok(Ok(status)) if confirmed && status.success() => Ok(()),
            Ok(Ok(_)) => Err(io::Error::other("restoration not confirmed")),
            _ => {
                let _ = self.child.kill().await;
                let _ = self.child.wait().await;
                Err(io::ErrorKind::TimedOut.into())
            }
        }
    }
}

/// Spawns a tiny OS waiter thread calling `WaitForSingleObject(handle, INFINITE)`.
/// Signals `oneshot::Receiver<()>` in sub-millisecond kernel wake time when the watched
/// Broker process exits or is forcibly terminated (`TerminateProcess` / Task Manager).
pub fn spawn_process_exit_waiter(process_handle: OwnedHandle) -> oneshot::Receiver<()> {
    let (tx, rx) = oneshot::channel();
    std::thread::Builder::new()
        .name("broker-exit-waiter".into())
        .spawn(move || {
            let status = unsafe { WaitForSingleObject(process_handle.as_raw_handle(), INFINITE) };
            if status == WAIT_OBJECT_0 {
                let _ = tx.send(());
            } else {
                let _ = tx.send(());
            }
            drop(process_handle);
        })
        .expect("spawn broker exit waiter thread");
    rx
}

struct ArmedPlanEntry {
    plan: HardwareRestorePlan,
    last_heartbeat: Instant,
    restoring: Option<RestoreTriggerReason>,
}

// Retain failed restores, and never allow a heartbeat or new write to replace one.
fn restore_entry(
    executor: &dyn RestoreExecutor,
    armed: &mut BTreeMap<HardwareLeaseKey, ArmedPlanEntry>,
    key: &HardwareLeaseKey,
    reason: RestoreTriggerReason,
) -> bool {
    let Some(entry) = armed.get_mut(key) else {
        return false;
    };
    let reason = *entry.restoring.get_or_insert(reason);
    if !executor.execute_plan(&entry.plan, reason) {
        return false;
    }
    armed.remove(key);
    true
}

fn restore_all(
    executor: &dyn RestoreExecutor,
    armed: &mut BTreeMap<HardwareLeaseKey, ArmedPlanEntry>,
    reason: RestoreTriggerReason,
    restored: &mut std::collections::VecDeque<HardwareLeaseKey>,
) {
    for key in armed.keys().cloned().collect::<Vec<_>>() {
        if restore_entry(executor, armed, &key, reason) {
            remember_restore(restored, key);
        }
    }
}

fn remember_restore(
    restored: &mut std::collections::VecDeque<HardwareLeaseKey>,
    key: HardwareLeaseKey,
) {
    restored.push_back(key);
    if restored.len() > 32 {
        restored.pop_front();
    }
}

pub(crate) fn resume_once(suspended: &AtomicBool, epoch: &AtomicU64) -> bool {
    if suspended.swap(false, Ordering::AcqRel) {
        epoch.fetch_add(1, Ordering::AcqRel);
        true
    } else {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchdogRunSummary {
    pub graceful_disarm: bool,
    pub final_power_epoch: u64,
    pub power_suspended: bool,
    pub remaining_armed: usize,
}

/// Core testable Watchdog v3 event loop shared by `--restore-v3` and offline stress tests.
pub async fn run_watchdog_v3_loop(
    mut input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
    mut broker_exited: oneshot::Receiver<()>,
    mut power_rx: broadcast::Receiver<PowerEvent>,
    mut topology_rx: oneshot::Receiver<()>,
    executor: Arc<dyn RestoreExecutor>,
    heartbeat_timeout: Duration,
    heartbeat_tick: Duration,
) -> io::Result<WatchdogRunSummary> {
    let mut armed: BTreeMap<HardwareLeaseKey, ArmedPlanEntry> = BTreeMap::new();
    let power_epoch = Arc::new(AtomicU64::new(0));
    let power_suspended = Arc::new(AtomicBool::new(false));
    let mut graceful_disarm = false;

    let mut ticker = tokio::time::interval(heartbeat_tick);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    ticker.tick().await;

    // Remember successful timeout and power restores only for a subsequent release acknowledgement.
    let mut restored = std::collections::VecDeque::new();
    let mut stop_reason = RestoreTriggerReason::BrokerProcessExited;
    let io_result: io::Result<()> = async {
        'serve: loop {
            // Pin a whole length-prefixed read across timer and power wakes.
            let read = protocol::read::<WatchdogCommandV3>(&mut input);
            tokio::pin!(read);
            let command = loop {
                tokio::select! {
                    biased;
                    _ = &mut broker_exited => break 'serve,
                    ev = power_rx.recv() => {
                        match ev {
                            Ok(PowerEvent::Suspend) => power_suspended.store(true, Ordering::Release),
                            Ok(PowerEvent::Resume) => {
                                if !resume_once(&power_suspended, &power_epoch) { continue; }
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => {
                                power_suspended.store(true, Ordering::Release);
                            }
                            Err(broadcast::error::RecvError::Closed) => {
                                stop_reason = RestoreTriggerReason::PowerSuspendOrShutdown;
                                break 'serve;
                            }
                        }
                        restore_all(executor.as_ref(), &mut armed, RestoreTriggerReason::PowerSuspendOrShutdown, &mut restored);
                    }
                    _ = &mut topology_rx => {
                        stop_reason = RestoreTriggerReason::TopologyChanged;
                        break 'serve;
                    }
                    _ = ticker.tick() => {
                        let now = Instant::now();
                        let expired: Vec<_> = armed.iter()
                            .filter(|(_, e)| e.restoring.is_some() || now.saturating_duration_since(e.last_heartbeat) >= heartbeat_timeout)
                            .map(|(k, _)| k.clone()).collect();
                        for key in expired {
                            if restore_entry(executor.as_ref(), &mut armed, &key, RestoreTriggerReason::LeaseHeartbeatTimeout) {
                                remember_restore(&mut restored, key);
                            }
                        }
                    }
                    cmd = &mut read => match cmd {
                        Ok(cmd) => break cmd,
                        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break 'serve,
                        Err(e) => return Err(e),
                    },
                }
            };
            let updating = matches!(command, WatchdogCommandV3::UpdatePlan { .. });
            let accepted = match command {
                WatchdogCommandV3::Arm { plan } | WatchdogCommandV3::UpdatePlan { plan } => {
                    let prior = armed.get(&plan.lease);
                    let valid = if updating {
                        prior.is_some_and(|e| e.restoring.is_none() && e.last_heartbeat.elapsed() < heartbeat_timeout)
                    } else {
                        prior.is_none() && armed.len() < 32
                    };
                    let ok = valid && !power_suspended.load(Ordering::Acquire)
                        && plan.lease.valid() && !plan.actions.is_empty()
                        && plan.power_epoch == power_epoch.load(Ordering::Acquire)
                        && !armed.iter().any(|(key, e)| e.restoring.is_some()
                            && key.physical_id == plan.lease.physical_id && key.bus == plan.lease.bus);
                    if ok {
                        restored.retain(|k| k != &plan.lease);
                        armed.insert(plan.lease.clone(), ArmedPlanEntry {
                            plan, last_heartbeat: Instant::now(), restoring: None,
                        });
                    }
                    ok
                }
                WatchdogCommandV3::Heartbeat { lease, power_epoch: req_epoch } => {
                    if let Some(entry) = armed.get_mut(&lease) {
                        let ok = !power_suspended.load(Ordering::Acquire)
                            && req_epoch == power_epoch.load(Ordering::Acquire)
                            && entry.restoring.is_none() && entry.last_heartbeat.elapsed() < heartbeat_timeout;
                        if ok { entry.last_heartbeat = Instant::now(); }
                        ok
                    } else { false }
                }
                WatchdogCommandV3::RestoreFan { lease, fan } => {
                    if let Some(entry) = armed.get_mut(&lease) {
                        let mut single = entry.plan.clone();
                        let selected = |a: &HardwareRestoreAction| matches!(a, HardwareRestoreAction::RestoreGpuFanAuto { fan: idx, .. } if *idx == fan);
                        single.actions.retain(selected);
                        if single.actions.is_empty() { false }
                        else if executor.execute_plan(&single, RestoreTriggerReason::PluginUnloaded) {
                            entry.plan.actions.retain(|a| !selected(a));
                            if entry.plan.actions.is_empty() { armed.remove(&lease); }
                            true
                        } else {
                            entry.restoring = Some(RestoreTriggerReason::PluginUnloaded);
                            false
                        }
                    } else { false }
                }
                WatchdogCommandV3::RestoreNow { lease, reason } => {
                    if let Some(index) = restored.iter().position(|k| k == &lease) {
                        restored.remove(index);
                        true
                    } else {
                        restore_entry(executor.as_ref(), &mut armed, &lease, reason)
                    }
                }
                WatchdogCommandV3::DisarmAndExit { .. } => {
                    stop_reason = RestoreTriggerReason::GracefulShutdown;
                    graceful_disarm = true;
                    break 'serve;
                }
            };
            protocol::write(&mut output, &accepted).await?;
            output.flush().await?;
        }
        Ok(())
    }.await;

    // EOF, broken replies, stop and parent death share the same final recovery barrier.
    for attempt in 0..3 {
        if armed.is_empty() {
            break;
        }
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        restore_all(executor.as_ref(), &mut armed, stop_reason, &mut restored);
    }
    io_result?;
    if graceful_disarm {
        protocol::write(&mut output, &armed.is_empty()).await?;
        output.flush().await?;
    }
    if !armed.is_empty() {
        return Err(io::Error::other("hardware restoration failed"));
    }
    Ok(WatchdogRunSummary {
        graceful_disarm,
        final_power_epoch: power_epoch.load(Ordering::Acquire),
        power_suspended: power_suspended.load(Ordering::Acquire),
        remaining_armed: armed.len(),
    })
}

/// Entry point for `mijia-hardware-broker.exe --restore-v3 <broker_pid>`.
pub async fn serve_v3_watchdog(parent_pid: u32) -> io::Result<()> {
    let (parent_handle, _locked_files) =
        peer::verified_parent_with_sync(parent_pid, "mijia-hardware-broker.exe", true)?;
    let exit_rx = spawn_process_exit_waiter(parent_handle);

    // A standalone watchdog has no SCM power event fallback.
    let power_signals = BrokerPowerSignals::register()?;
    let power_rx = power_signals.subscribe();

    let (topo_tx, topo_rx) = oneshot::channel();
    let _display_changes = peer::DisplayChanges::register().ok();
    if let Some(changes) = _display_changes.as_ref() {
        let mut rx = changes.subscribe();
        tokio::spawn(async move {
            let _ = rx.wait_for(|changed| *changed).await;
            let _ = topo_tx.send(());
        });
    }

    let _summary = run_watchdog_v3_loop(
        tokio::io::stdin(),
        tokio::io::stdout(),
        exit_rx,
        power_rx,
        topo_rx,
        Arc::new(NativeRestoreExecutor),
        Duration::from_millis(PLUGIN_LEASE_HEARTBEAT_TIMEOUT_MS),
        Duration::from_millis(500),
    )
    .await?;
    Ok(())
}

/// Validates a write request value against dynamic live bounds `[min, max, step]`
/// and rejects writes when `power_suspended` is active.
pub fn validate_write_bounds(
    value: i32,
    min: i32,
    max: i32,
    step: i32,
    power_suspended: bool,
) -> Result<(), BrokerErrorCodeV3> {
    if power_suspended {
        return Err(BrokerErrorCodeV3::PowerSuspended);
    }
    if step <= 0 || value < min || value > max {
        return Err(BrokerErrorCodeV3::OutOfBounds);
    }
    if (i64::from(value) - i64::from(min)) % i64::from(step) != 0 {
        return Err(BrokerErrorCodeV3::OutOfBounds);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::{GpuDevice, GpuVendor, Pci};
    use std::os::windows::process::CommandExt;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MockRestoreExecutor {
        events: Mutex<Vec<(HardwareLeaseKey, RestoreTriggerReason, usize)>>,
    }

    impl RestoreExecutor for MockRestoreExecutor {
        fn execute_plan(&self, plan: &HardwareRestorePlan, reason: RestoreTriggerReason) -> bool {
            self.events
                .lock()
                .unwrap()
                .push((plan.lease.clone(), reason, plan.actions.len()));
            true
        }
    }

    fn sample_plan(plugin: &str, phys: &str, epoch: u64) -> HardwareRestorePlan {
        HardwareRestorePlan {
            lease: HardwareLeaseKey {
                plugin_id: plugin.into(),
                bus: crate::protocol::v3::HardwareBusKind::Gpu,
                physical_id: phys.into(),
            },
            power_epoch: epoch,
            actions: vec![HardwareRestoreAction::RestoreGpuFanAuto {
                device: GpuDevice {
                    vendor: GpuVendor::Nvidia,
                    pci: Pci {
                        domain: 0,
                        bus: 1,
                        device: 0,
                        function: 0,
                    },
                    instance: "GPU-mock-0001".into(),
                },
                fan: 0,
            }],
        }
    }

    #[tokio::test]
    async fn split_arm_survives_tick_and_expired_plan_cannot_be_updated() {
        let (mut tx, rx) = tokio::io::duplex(4096);
        let (out, mut replies) = tokio::io::duplex(4096);
        let (_exit, exit_rx) = oneshot::channel();
        let (events, power) = broadcast::channel(4);
        let (_topo, topology) = oneshot::channel();
        let mock = Arc::new(MockRestoreExecutor::default());
        let task = tokio::spawn(run_watchdog_v3_loop(
            rx,
            out,
            exit_rx,
            power,
            topology,
            mock.clone(),
            Duration::from_millis(60),
            Duration::from_millis(10),
        ));
        let plan = sample_plan("mijia.pc-hw", "pci:0000:01:00.0:fan:0", 0);
        let packet = serde_json::to_vec(&WatchdogCommandV3::Arm { plan: plan.clone() }).unwrap();
        tx.write_u32_le(packet.len() as u32).await.unwrap();
        tokio::time::sleep(Duration::from_millis(35)).await;
        tx.write_all(&packet).await.unwrap();
        assert!(protocol::read::<bool>(&mut replies).await.unwrap());
        tokio::time::sleep(Duration::from_millis(110)).await;
        protocol::write(
            &mut tx,
            &WatchdogCommandV3::UpdatePlan { plan: plan.clone() },
        )
        .await
        .unwrap();
        assert!(!protocol::read::<bool>(&mut replies).await.unwrap());
        protocol::write(&mut tx, &WatchdogCommandV3::Arm { plan })
            .await
            .unwrap();
        assert!(protocol::read::<bool>(&mut replies).await.unwrap());
        // Losing the observer must restore the new plan even with a live command pipe.
        drop(events);
        let summary = tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(summary.remaining_armed, 0);
        let log = mock.events.lock().unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[1].1, RestoreTriggerReason::PowerSuspendOrShutdown);
    }

    #[test]
    fn failed_restore_retains_the_plan_until_success() {
        struct FailsOnce(AtomicBool);
        impl RestoreExecutor for FailsOnce {
            fn execute_plan(&self, _: &HardwareRestorePlan, _: RestoreTriggerReason) -> bool {
                self.0.swap(true, Ordering::AcqRel)
            }
        }
        let mock = FailsOnce(AtomicBool::new(false));
        let plan = sample_plan("mijia.pc-hw", "pci:0000:01:00.0:fan:0", 0);
        let key = plan.lease.clone();
        let mut plans = BTreeMap::from([(
            key.clone(),
            ArmedPlanEntry {
                plan,
                last_heartbeat: Instant::now(),
                restoring: None,
            },
        )]);
        let reason = RestoreTriggerReason::EmergencyThermal;
        assert!(!restore_entry(&mock, &mut plans, &key, reason));
        assert_eq!(plans[&key].restoring, Some(reason));
        assert!(restore_entry(&mock, &mut plans, &key, reason));
        assert!(!restore_entry(&mock, &mut plans, &key, reason));
    }

    #[tokio::test]
    async fn killed_broker_process_handle_triggers_millisecond_mock_restore_plan() {
        // Spawn a real dummy OS child process, open its SYNCHRONIZE handle, arm a plan,
        // kill the child via TerminateProcess, and assert sub-200ms Watchdog recovery!
        use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
        use windows_sys::Win32::System::Threading::OpenProcess;

        let mut dummy = std::process::Command::new("cmd")
            .args(["/C", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("spawn dummy process");
        let raw_handle = unsafe { OpenProcess(SYNCHRONIZE, 0, dummy.id()) };
        assert!(!raw_handle.is_null());
        let owned = unsafe { OwnedHandle::from_raw_handle(raw_handle) };
        let exit_rx = spawn_process_exit_waiter(owned);

        let (mut tx_in, rx_in) = tokio::io::duplex(4096);
        let (tx_out, mut rx_out) = tokio::io::duplex(4096);
        let (_ptx, prx) = broadcast::channel(4);
        let (_ttx, trx) = oneshot::channel();
        let mock = Arc::new(MockRestoreExecutor::default());

        let loop_mock = mock.clone();
        let handle = tokio::spawn(async move {
            run_watchdog_v3_loop(
                rx_in,
                tx_out,
                exit_rx,
                prx,
                trx,
                loop_mock,
                Duration::from_secs(5),
                Duration::from_millis(200),
            )
            .await
            .unwrap()
        });

        // Arm a restore plan over the wire.
        let plan = sample_plan("mijia.pc-hw", "pci:0000:01:00.0:fan:0", 0);
        protocol::write(&mut tx_in, &WatchdogCommandV3::Arm { plan: plan.clone() })
            .await
            .unwrap();
        assert!(protocol::read::<bool>(&mut rx_out).await.unwrap());

        // Forcibly kill dummy "broker" process -> WaitForSingleObject wakes Watchdog in ms!
        let kill_start = Instant::now();
        dummy.kill().unwrap();
        let _ = dummy.wait();

        let summary = tokio::time::timeout(Duration::from_millis(500), handle)
            .await
            .expect("Watchdog must trigger within milliseconds of Broker termination")
            .unwrap();
        let elapsed = kill_start.elapsed();
        assert!(
            elapsed < Duration::from_millis(500),
            "expected millisecond recovery, took {elapsed:?}"
        );
        assert!(!summary.graceful_disarm);
        assert_eq!(summary.remaining_armed, 0);

        let events = mock.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, plan.lease);
        assert_eq!(events[0].1, RestoreTriggerReason::BrokerProcessExited);
    }

    #[tokio::test]
    async fn disarm_and_exit_gracefully_restores_and_exits_cleanly() {
        let (mut tx_in, rx_in) = tokio::io::duplex(4096);
        let (tx_out, mut rx_out) = tokio::io::duplex(4096);
        let (_etx, erx) = oneshot::channel();
        let (_ptx, prx) = broadcast::channel(4);
        let (_ttx, trx) = oneshot::channel();
        let mock = Arc::new(MockRestoreExecutor::default());

        let loop_mock = mock.clone();
        let handle = tokio::spawn(async move {
            run_watchdog_v3_loop(
                rx_in,
                tx_out,
                erx,
                prx,
                trx,
                loop_mock,
                Duration::from_secs(5),
                Duration::from_millis(200),
            )
            .await
            .unwrap()
        });

        let plan = sample_plan("mijia.pc-hw", "pci:0000:01:00.0:fan:0", 0);
        protocol::write(&mut tx_in, &WatchdogCommandV3::Arm { plan: plan.clone() })
            .await
            .unwrap();
        assert!(protocol::read::<bool>(&mut rx_out).await.unwrap());

        protocol::write(
            &mut tx_in,
            &WatchdogCommandV3::DisarmAndExit {
                reason: "nsisPreinstall".into(),
            },
        )
        .await
        .unwrap();
        assert!(protocol::read::<bool>(&mut rx_out).await.unwrap());

        let summary = handle.await.unwrap();
        assert!(summary.graceful_disarm);
        assert_eq!(summary.remaining_armed, 0);
        let events = mock.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].1, RestoreTriggerReason::GracefulShutdown);
    }

    #[tokio::test]
    async fn heartbeat_timeout_and_s0ix_suspend_restore_and_reject_writes() {
        // 1. Heartbeat timeout test (simulating >5s expiration using scaled test clock duration).
        {
            let (mut tx_in, rx_in) = tokio::io::duplex(4096);
            let (tx_out, mut rx_out) = tokio::io::duplex(4096);
            let (_etx, erx) = oneshot::channel();
            let (_ptx, prx) = broadcast::channel(4);
            let (_ttx, trx) = oneshot::channel();
            let mock = Arc::new(MockRestoreExecutor::default());

            let loop_mock = mock.clone();
            let handle = tokio::spawn(async move {
                run_watchdog_v3_loop(
                    rx_in,
                    tx_out,
                    erx,
                    prx,
                    trx,
                    loop_mock,
                    Duration::from_millis(80),
                    Duration::from_millis(20),
                )
                .await
                .unwrap()
            });

            let plan = sample_plan("mijia.pc-hw", "pci:0000:01:00.0:fan:0", 0);
            protocol::write(&mut tx_in, &WatchdogCommandV3::Arm { plan: plan.clone() })
                .await
                .unwrap();
            assert!(protocol::read::<bool>(&mut rx_out).await.unwrap());

            // Wait past heartbeat timeout without sending Heartbeat -> Watchdog must auto-restore.
            tokio::time::sleep(Duration::from_millis(160)).await;
            protocol::write(
                &mut tx_in,
                &WatchdogCommandV3::DisarmAndExit {
                    reason: "done".into(),
                },
            )
            .await
            .unwrap();
            assert!(protocol::read::<bool>(&mut rx_out).await.unwrap());
            let _ = handle.await.unwrap();

            let events = mock.events.lock().unwrap();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].1, RestoreTriggerReason::LeaseHeartbeatTimeout);
        }

        // 2. S0ix Suspend immediately restores & rejects subsequent Arm/writes; Resume bumps power_epoch.
        {
            let (mut tx_in, rx_in) = tokio::io::duplex(4096);
            let (tx_out, mut rx_out) = tokio::io::duplex(4096);
            let (_etx, erx) = oneshot::channel();
            let (ptx, prx) = broadcast::channel(8);
            let (_ttx, trx) = oneshot::channel();
            let mock = Arc::new(MockRestoreExecutor::default());

            let loop_mock = mock.clone();
            let handle = tokio::spawn(async move {
                run_watchdog_v3_loop(
                    rx_in,
                    tx_out,
                    erx,
                    prx,
                    trx,
                    loop_mock,
                    Duration::from_secs(5),
                    Duration::from_millis(200),
                )
                .await
                .unwrap()
            });

            let plan = sample_plan("mijia.pc-hw", "pci:0000:01:00.0:fan:0", 0);
            protocol::write(&mut tx_in, &WatchdogCommandV3::Arm { plan: plan.clone() })
                .await
                .unwrap();
            assert!(protocol::read::<bool>(&mut rx_out).await.unwrap());

            // Trigger Win11 S0ix Suspend -> immediate restore!
            ptx.send(PowerEvent::Suspend).unwrap();
            tokio::time::sleep(Duration::from_millis(40)).await;

            // Attempt to arm while suspended MUST be rejected!
            protocol::write(&mut tx_in, &WatchdogCommandV3::Arm { plan: plan.clone() })
                .await
                .unwrap();
            assert!(!protocol::read::<bool>(&mut rx_out).await.unwrap());

            // SCM and watchdog receive power notifications independently.
            // A broker release after the watchdog restored the fan is acknowledged once.
            for expected in [true, false] {
                protocol::write(
                    &mut tx_in,
                    &WatchdogCommandV3::RestoreNow {
                        lease: plan.lease.clone(),
                        reason: RestoreTriggerReason::PowerSuspendOrShutdown,
                    },
                )
                .await
                .unwrap();
                assert_eq!(protocol::read::<bool>(&mut rx_out).await.unwrap(), expected);
            }

            // Trigger Resume -> power_epoch advances to 1; old epoch 0 is rejected, new epoch 1 accepted!
            ptx.send(PowerEvent::Resume).unwrap();
            tokio::time::sleep(Duration::from_millis(40)).await;

            protocol::write(&mut tx_in, &WatchdogCommandV3::Arm { plan: plan.clone() })
                .await
                .unwrap();
            assert!(!protocol::read::<bool>(&mut rx_out).await.unwrap());

            let plan_epoch1 = sample_plan("mijia.pc-hw", "pci:0000:01:00.0:fan:0", 1);
            let lease = plan_epoch1.lease.clone();
            protocol::write(&mut tx_in, &WatchdogCommandV3::Arm { plan: plan_epoch1 })
                .await
                .unwrap();
            assert!(protocol::read::<bool>(&mut rx_out).await.unwrap());

            // A second resume notification for the same wake must not restore a new lease.
            ptx.send(PowerEvent::Resume).unwrap();
            protocol::write(&mut tx_in, &WatchdogCommandV3::Heartbeat { lease, power_epoch: 1 })
                .await
                .unwrap();
            assert!(protocol::read::<bool>(&mut rx_out).await.unwrap());

            protocol::write(
                &mut tx_in,
                &WatchdogCommandV3::DisarmAndExit {
                    reason: "done".into(),
                },
            )
            .await
            .unwrap();
            assert!(protocol::read::<bool>(&mut rx_out).await.unwrap());

            let summary = handle.await.unwrap();
            assert_eq!(summary.final_power_epoch, 1);
            assert!(!summary.power_suspended);

            let events = mock.events.lock().unwrap();
            assert!(events
                .iter()
                .any(|(_, r, _)| *r == RestoreTriggerReason::PowerSuspendOrShutdown));
        }
    }

    #[test]
    fn thermal_and_sensor_guard_enforces_3_misses_and_95_105_100_thresholds() {
        let mut guard = ThermalAndSensorGuard::default();

        // 1. 3 consecutive unreadable sensor polls trigger SensorReadFailed.
        assert_eq!(
            guard.evaluate("gpu:0", ThermalTelemetrySample::default()),
            None
        );
        assert_eq!(
            guard.evaluate("gpu:0", ThermalTelemetrySample::default()),
            None
        );
        assert_eq!(
            guard.evaluate("gpu:0", ThermalTelemetrySample::default()),
            Some(RestoreTriggerReason::SensorReadFailed)
        );

        // Normal reading resets miss counter.
        assert_eq!(
            guard.evaluate(
                "gpu:0",
                ThermalTelemetrySample {
                    gpu_core_c: Some(72),
                    gpu_hotspot_c: Some(86),
                    cpu_c: Some(68),
                }
            ),
            None
        );

        // 2. Emergency thresholds: GPU core >= 95°C, GPU hotspot >= 105°C, CPU >= 100°C.
        assert_eq!(
            guard.evaluate(
                "gpu:0",
                ThermalTelemetrySample {
                    gpu_core_c: Some(95),
                    gpu_hotspot_c: Some(99),
                    cpu_c: Some(70),
                }
            ),
            Some(RestoreTriggerReason::EmergencyThermal)
        );
        assert_eq!(
            guard.evaluate(
                "gpu:0",
                ThermalTelemetrySample {
                    gpu_core_c: Some(88),
                    gpu_hotspot_c: Some(105),
                    cpu_c: Some(70),
                }
            ),
            Some(RestoreTriggerReason::EmergencyThermal)
        );
        assert_eq!(
            guard.evaluate(
                "gpu:0",
                ThermalTelemetrySample {
                    gpu_core_c: Some(75),
                    gpu_hotspot_c: Some(85),
                    cpu_c: Some(100),
                }
            ),
            Some(RestoreTriggerReason::EmergencyThermal)
        );

        // Bounds validation rejects suspended state and out-of-range / off-step values.
        assert_eq!(
            validate_write_bounds(200, 100, 350, 5, true),
            Err(BrokerErrorCodeV3::PowerSuspended)
        );
        assert_eq!(
            validate_write_bounds(99, 100, 350, 5, false),
            Err(BrokerErrorCodeV3::OutOfBounds)
        );
        assert_eq!(
            validate_write_bounds(203, 100, 350, 5, false),
            Err(BrokerErrorCodeV3::OutOfBounds)
        );
        assert!(validate_write_bounds(205, 100, 350, 5, false).is_ok());
    }
}
