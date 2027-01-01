//! L2 Host Hardware Control Bridge (`ctx.hardware`, Architecture Plan Sections 4.1–4.4 & ADR-05).
//!
//! Enforces:
//! - Portable (`PackageKind::Portable`) & Debug (`cfg!(debug_assertions)`) builds ALWAYS use
//!   on-demand session broker mode (`BrokerMode::Session`) and NEVER connect to an installed
//!   SHA-256 pinned system service.
//! - Release Installer builds connect to optional `MijiaDesktopHardwareControl` service
//!   (`\\.\pipe\io.mijiadesktop.hardware.v3`) with client-side reverse `verify_server_pipe_owner`,
//!   and expose an on-demand UAC registration trigger (`install_hardware_service_via_uac`).
//! - Cross-plugin exclusive `HardwareLease` arbitration, 5-strike 2,000ms `BUS_CONTENTION` backoff,
//!   and deterministic restore of all active leases on plugin disable/unload/fault/app shutdown.
use super::manifest::{HostPlatform, PackageKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(all(feature = "desktop", windows))]
use std::sync::{Arc, OnceLock};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

pub const CONTENTION_STRIKE_THRESHOLD: u32 = 5;
pub const CONTENTION_BACKOFF_MS: u64 = 2_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareBounds {
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub current: i32,
}

impl HardwareBounds {
    pub fn accepts(&self, value: i32) -> bool {
        self.step > 0
            && value >= self.min
            && value <= self.max
            && (i64::from(value) - i64::from(self.min)) % i64::from(self.step) == 0
    }
}

#[cfg(all(feature = "desktop", windows))]
fn fan_capabilities(
    controls: Option<(u8, mijia_hardware_broker::gpu::Bounds, bool)>,
    observed_percent: Option<i32>,
) -> (u8, Option<HardwareBounds>, Option<bool>) {
    match controls {
        Some((count, bounds, manual)) => (
            count,
            Some(HardwareBounds {
                min: bounds.min,
                max: bounds.max,
                step: bounds.step,
                current: bounds.current,
            }),
            Some(manual),
        ),
        // A tachometer reading alone does not establish a writable range.
        None => (u8::from(observed_percent.is_some()), None, None),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareGpuInfo {
    pub physical_id: String,
    pub vendor: String,
    pub pci: String,
    pub uuid: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_bounds: Option<HardwareBounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_limit_bounds: Option<HardwareBounds>,
    pub fan_count: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan_bounds: Option<HardwareBounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature_c: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotspot_c: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_watts: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan_percent: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan_manual: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareServiceStatus {
    /// `"service"` (release installer), `"session"` (portable / dev), or `"unsupported"`.
    pub mode: String,
    pub service_installed: bool,
    pub service_running: bool,
    pub can_install_service: bool,
    pub power_epoch: u64,
    pub power_suspended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation_banner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contention_banner: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareLeaseReceipt {
    pub lease_id: String,
    pub bus: String,
    pub physical_id: String,
    pub power_epoch: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareWriteOutcome {
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contention_banner: Option<String>,
}

pub fn validate_physical_id(physical_id: &str) -> bool {
    physical_id.len() >= 4
        && physical_id.len() <= 160
        && !physical_id.bytes().all(|b| b.is_ascii_digit())
        && physical_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'-' | b'_' | b'/'))
}

pub fn normalize_bus_name(bus: &str) -> Option<&'static str> {
    match bus.trim().to_ascii_lowercase().as_str() {
        "gpu" => Some("gpu"),
        "motherboard-pwm" | "motherboardpwm" | "fans" => Some("motherboard-pwm"),
        "wmi" => Some("wmi"),
        "ec" => Some("ec"),
        "smbus" => Some("smbus"),
        _ => None,
    }
}

/// Decides L2 broker execution mode from host platform & build profile (ADR-05).
pub fn resolve_l2_mode(platform: &HostPlatform, is_debug_build: bool) -> &'static str {
    if !matches!(platform.os, super::manifest::HostOs::Windows) {
        return "unsupported";
    }
    if is_debug_build || platform.package_kind != PackageKind::Installer {
        "session"
    } else {
        "service"
    }
}

#[derive(Clone, Debug)]
struct HostLeaseEntry {
    lease_id: String,
    plugin_id: String,
    bus: String,
    physical_id: String,
    power_epoch: u64,
}

#[derive(Default)]
struct ContentionState {
    consecutive: u32,
    backoff_until: Option<Instant>,
    banner: Option<String>,
}

/// Host-side L2 lease arbitration, contention backoff tracker, and broker bridge.
pub struct L2HardwareManager {
    platform: HostPlatform,
    is_debug_build: bool,
    next_lease_id: AtomicU64,
    power_epoch: AtomicU64,
    last_host_power_epoch: AtomicU64,
    power_suspended: AtomicBool,
    leases_by_actuator: Mutex<BTreeMap<(String, String), HostLeaseEntry>>,
    leases_by_id: Mutex<HashMap<String, (String, String)>>,
    contention: Mutex<HashMap<String, ContentionState>>,
    #[cfg(all(feature = "desktop", windows))]
    gpu_devices: Mutex<HashMap<String, mijia_hardware_broker::gpu::GpuDevice>>,
}

impl L2HardwareManager {
    pub fn new(platform: HostPlatform) -> Self {
        Self::with_debug_flag(platform, cfg!(debug_assertions))
    }

    pub fn with_debug_flag(platform: HostPlatform, is_debug_build: bool) -> Self {
        Self {
            platform,
            is_debug_build,
            next_lease_id: AtomicU64::new(1),
            power_epoch: AtomicU64::new(0),
            last_host_power_epoch: AtomicU64::new(0),
            power_suspended: AtomicBool::new(false),
            leases_by_actuator: Mutex::new(BTreeMap::new()),
            leases_by_id: Mutex::new(HashMap::new()),
            contention: Mutex::new(HashMap::new()),
            #[cfg(all(feature = "desktop", windows))]
            gpu_devices: Mutex::new(HashMap::new()),
        }
    }

    pub fn mode(&self) -> &'static str {
        resolve_l2_mode(&self.platform, self.is_debug_build)
    }

    pub fn sync_power_state(&self, host_epoch: u64, suspended: bool) {
        let prev_host = self
            .last_host_power_epoch
            .swap(host_epoch, Ordering::AcqRel);
        let prev_susp = self.power_suspended.swap(suspended, Ordering::AcqRel);
        if suspended || host_epoch != prev_host || (prev_susp && !suspended) {
            if host_epoch != prev_host || (prev_susp && !suspended) {
                self.power_epoch.fetch_add(1, Ordering::AcqRel);
            }
            // Release stale leases whenever system suspends or wakes with a new power epoch.
            self.release_all();
        }
    }

    pub fn invalidate_leases_on_power_change(&self) {
        self.power_epoch.fetch_add(1, Ordering::AcqRel);
        self.release_all();
    }

    pub fn status(&self) -> HardwareServiceStatus {
        let mode = self.mode();
        #[cfg(all(feature = "desktop", windows))]
        let (service_installed, service_running) = if mode == "service" {
            let pid = mijia_hardware_broker::peer::query_service_pid(
                mijia_hardware_broker::peer::SERVICE_NAME,
            );
            let installed = pid.is_some() || service_is_registered();
            (installed, pid.is_some())
        } else {
            (false, false)
        };
        #[cfg(not(all(feature = "desktop", windows)))]
        let (service_installed, service_running) = (false, false);

        let can_install_service = mode == "service" && !service_installed;
        let elevation_banner = match mode {
            "session" => Some(
                "便携/开发模式使用一次性会话硬件代理：本次提权授权仅在当前运行周期有效，重启后需重新确认。"
                    .to_owned(),
            ),
            "service" if !service_installed => Some(
                "硬件控制后台服务（MijiaDesktopHardwareControl）尚未安装，启用 L2 硬件控制插件前请先完成一次性服务注册。"
                    .to_owned(),
            ),
            _ => None,
        };

        let now = Instant::now();
        let contention_banner = self
            .contention
            .lock()
            .unwrap()
            .values()
            .find_map(|s| s.backoff_until.filter(|u| now < *u).and(s.banner.clone()));

        HardwareServiceStatus {
            mode: mode.to_owned(),
            service_installed,
            service_running,
            can_install_service,
            power_epoch: self.power_epoch.load(Ordering::Acquire),
            power_suspended: self.power_suspended.load(Ordering::Acquire),
            elevation_banner,
            contention_banner,
        }
    }

    pub fn acquire_lease(
        &self,
        plugin_id: &str,
        bus: &str,
        physical_id: &str,
    ) -> Result<HardwareLeaseReceipt, (String, String)> {
        if self.power_suspended.load(Ordering::Acquire) {
            return Err(("POWER_SUSPENDED".into(), "系统正处于休眠/挂起状态，已拒绝硬件控制租约。".into()));
        }
        let Some(norm_bus) = normalize_bus_name(bus) else {
            return Err(("INVALID_PARAMS".into(), "未知的硬件总线类型。".into()));
        };
        if !validate_physical_id(physical_id) {
            return Err((
                "INVALID_PARAMS".into(),
                "硬件执行器必须使用不可变物理标识（禁止逻辑索引）。".into(),
            ));
        }

        let epoch = self.power_epoch.load(Ordering::Acquire);
        let actuator = (norm_bus.to_owned(), physical_id.to_owned());
        let mut by_act = self.leases_by_actuator.lock().unwrap();
        if let Some(existing) = by_act.get(&actuator) {
            if existing.plugin_id == plugin_id {
                return Ok(HardwareLeaseReceipt {
                    lease_id: existing.lease_id.clone(),
                    bus: existing.bus.clone(),
                    physical_id: existing.physical_id.clone(),
                    power_epoch: existing.power_epoch,
                });
            }
            return Err((
                "LEASE_CONFLICT".into(),
                format!("目标硬件执行器正由插件 {} 独占控制。", existing.plugin_id),
            ));
        }

        let lease_id = format!(
            "hw-lease-{}",
            self.next_lease_id.fetch_add(1, Ordering::Relaxed)
        );
        by_act.insert(
            actuator.clone(),
            HostLeaseEntry {
                lease_id: lease_id.clone(),
                plugin_id: plugin_id.to_owned(),
                bus: norm_bus.to_owned(),
                physical_id: physical_id.to_owned(),
                power_epoch: epoch,
            },
        );
        self.leases_by_id
            .lock()
            .unwrap()
            .insert(lease_id.clone(), actuator);
        Ok(HardwareLeaseReceipt {
            lease_id,
            bus: norm_bus.to_owned(),
            physical_id: physical_id.to_owned(),
            power_epoch: epoch,
        })
    }

    pub fn verify_lease(
        &self,
        plugin_id: &str,
        lease_id: &str,
    ) -> Result<(String, String, u64), (String, String)> {
        if self.power_suspended.load(Ordering::Acquire) {
            return Err(("POWER_SUSPENDED".into(), "系统已挂起，拒绝硬件写入。".into()));
        }
        let by_act = self.leases_by_actuator.lock().unwrap();
        let cur_epoch = self.power_epoch.load(Ordering::Acquire);
        let actuator = self
            .leases_by_id
            .lock()
            .unwrap()
            .get(lease_id)
            .cloned()
            .ok_or_else(|| ("INVALID_PARAMS".to_owned(), "硬件租约不存在或已释放。".to_owned()))?;
        let entry = by_act
            .get(&actuator)
            .filter(|entry| entry.lease_id == lease_id)
            .ok_or_else(|| ("INVALID_PARAMS".to_owned(), "硬件租约已失效。".to_owned()))?;
        if entry.plugin_id != plugin_id {
            return Err(("LEASE_CONFLICT".into(), "无权操作其他插件持有的硬件租约。".into()));
        }
        if entry.power_epoch != cur_epoch {
            return Err(("POWER_SUSPENDED".into(), "电源周期已切换，请重新探测并申请硬件租约。".into()));
        }
        Ok((entry.bus.clone(), entry.physical_id.clone(), entry.power_epoch))
    }

    // Keep the same lock order as acquisition and bulk release. Resolve and
    // remove one exact lease atomically, even if its actuator is reused.
    fn take_lease(
        &self,
        plugin_id: &str,
        lease_id: &str,
    ) -> Result<Option<(String, String)>, (String, String)> {
        let mut by_act = self.leases_by_actuator.lock().unwrap();
        let mut ids = self.leases_by_id.lock().unwrap();
        let Some(actuator) = ids.get(lease_id).cloned() else {
            return Ok(None);
        };
        let Some(entry) = by_act.get(&actuator).filter(|entry| entry.lease_id == lease_id) else {
            ids.remove(lease_id);
            return Ok(None);
        };
        if entry.plugin_id != plugin_id {
            return Err(("LEASE_CONFLICT".into(), "无权释放其他插件的硬件租约。".into()));
        }
        by_act.remove(&actuator);
        ids.remove(lease_id);
        Ok(Some(actuator))
    }

    pub fn release_lease(&self, plugin_id: &str, lease_id: &str) -> Result<(), (String, String)> {
        self.take_lease(plugin_id, lease_id).map(|_| ())
    }

    pub fn release_all_for_plugin(&self, plugin_id: &str) -> usize {
        let mut by_act = self.leases_by_actuator.lock().unwrap();
        let mut by_id = self.leases_by_id.lock().unwrap();
        let keys: Vec<(String, String)> = by_act
            .iter()
            .filter(|(_, e)| e.plugin_id == plugin_id)
            .map(|(k, _)| k.clone())
            .collect();
        let count = keys.len();
        for k in keys {
            if let Some(removed) = by_act.remove(&k) {
                by_id.remove(&removed.lease_id);
            }
        }
        count
    }

    pub fn release_all(&self) -> usize {
        let mut by_act = self.leases_by_actuator.lock().unwrap();
        let mut by_id = self.leases_by_id.lock().unwrap();
        let count = by_act.len();
        by_act.clear();
        by_id.clear();
        count
    }

    pub fn active_lease_count_for_plugin(&self, plugin_id: &str) -> usize {
        self.leases_by_actuator
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.plugin_id == plugin_id)
            .count()
    }

    pub fn check_contention_backoff(&self, channel: &str) -> Result<(), (String, String)> {
        let now = Instant::now();
        let mut map = self.contention.lock().unwrap();
        if let Some(state) = map.get_mut(channel) {
            if let Some(until) = state.backoff_until {
                if now < until {
                    return Err((
                        "BUS_CONTENTION".into(),
                        state
                            .banner
                            .clone()
                            .unwrap_or_else(|| "硬件总线冲突退避中，请稍后重试。".into()),
                    ));
                }
                state.backoff_until = None;
                state.consecutive = 0;
            }
        }
        Ok(())
    }

    pub fn record_bus_contention(&self, channel: &str) -> Option<String> {
        let now = Instant::now();
        let mut map = self.contention.lock().unwrap();
        let state = map.entry(channel.to_owned()).or_default();
        state.consecutive = state.consecutive.saturating_add(1);
        if state.consecutive >= CONTENTION_STRIKE_THRESHOLD {
            state.backoff_until = Some(now + Duration::from_millis(CONTENTION_BACKOFF_MS));
            let banner = format!(
                "硬件通道（{channel}）连续 {} 次触发总线互斥冲突（BUS_CONTENTION），已自动退避 2 秒。",
                state.consecutive
            );
            state.banner = Some(banner.clone());
            return Some(banner);
        }
        None
    }

    pub fn record_bus_success(&self, channel: &str) {
        self.contention.lock().unwrap().remove(channel);
    }

    /// Registers a `GpuDevice` descriptor by `physical_id` (populated from read-only inventory
    /// and usable by offline tests without probing real GPUs).
    #[cfg(all(feature = "desktop", windows))]
    pub fn register_gpu_device(
        &self,
        physical_id: String,
        device: mijia_hardware_broker::gpu::GpuDevice,
    ) {
        self.gpu_devices.lock().unwrap().insert(physical_id, device);
    }

    #[cfg(all(feature = "desktop", windows))]
    pub fn resolve_gpu_device(&self, physical_id: &str) -> Option<mijia_hardware_broker::gpu::GpuDevice> {
        if let Some(dev) = self.gpu_devices.lock().unwrap().get(physical_id).cloned() {
            return Some(dev);
        }
        let _ = self.list_native_gpus();
        self.gpu_devices.lock().unwrap().get(physical_id).cloned()
    }

    /// Reads native read-only GPU inventory via `mijia-hardware-broker::gpu` (zero writes!).
    pub fn list_native_gpus(&self) -> Vec<HardwareGpuInfo> {
        #[cfg(all(feature = "desktop", windows))]
        {
            use mijia_hardware_broker::gpu::{self, Control, GpuMetric, GpuVendor};
            let mut cache = self.gpu_devices.lock().unwrap();
            gpu::inventory()
                .into_iter()
                .map(|dev| {
                    let pci_str = format!(
                        "{:04x}:{:02x}:{:02x}.{}",
                        dev.pci.domain, dev.pci.bus, dev.pci.device, dev.pci.function
                    );
                    let physical_id = format!("pci:{pci_str}:{}", dev.instance);
                    cache.insert(physical_id.clone(), dev.clone());
                    let vendor = match dev.vendor {
                        GpuVendor::Nvidia => "nvidia",
                        GpuVendor::Amd => "amd",
                        GpuVendor::Any => "unknown",
                    };
                    let power_ctrl = match dev.vendor {
                        GpuVendor::Amd => Control::PowerOffsetPercent,
                        _ => Control::PowerLimitWatts,
                    };
                    let power_bounds = gpu::power(power_ctrl, &dev, None).map(|b| HardwareBounds {
                        min: b.min,
                        max: b.max,
                        step: b.step,
                        current: b.current,
                    });
                    let temperature_c = gpu::read(&dev, GpuMetric::Temperature, 0);
                    let power_watts = gpu::read(&dev, GpuMetric::PowerWatts, 0);
                    let fan_percent = gpu::read(&dev, GpuMetric::FanPercent, 0);
                    let controls = gpu::fan_inventory(&dev);
                    let (fan_count, fan_bounds, fan_manual) = fan_capabilities(controls, fan_percent);
                    HardwareGpuInfo {
                        physical_id,
                        vendor: vendor.to_owned(),
                        pci: pci_str,
                        uuid: dev.instance.clone(),
                        name: format!("{} GPU", vendor.to_ascii_uppercase()),
                        power_bounds,
                        temp_limit_bounds: None,
                        fan_count,
                        fan_bounds,
                        temperature_c,
                        hotspot_c: None,
                        power_watts,
                        fan_percent,
                        fan_manual,
                    }
                })
                .collect()
        }
        #[cfg(not(all(feature = "desktop", windows)))]
        {
            Vec::new()
        }
    }
}

// ============================================================================
// Real Authenticated Named Pipe Client Bridge (`BrokerV3Client`, Windows Desktop)
// ============================================================================

// Keep the complete ASCII digest in the PE for packaging and older portable updaters.
#[cfg(all(feature = "desktop", windows))]
fn lock_bundled_broker(path: &std::path::Path) -> std::io::Result<Vec<std::fs::File>> {
    static EXPECTED: &str = env!("MIJIA_BROKER_BUILD_SHA256");
    lock_verified_broker(path, std::hint::black_box(EXPECTED))
}

#[cfg(all(feature = "desktop", windows))]
fn lock_verified_broker(
    path: &std::path::Path,
    expected: &str,
) -> std::io::Result<Vec<std::fs::File>> {
    use mijia_hardware_broker::peer;
    use std::io::ErrorKind;
    // Keep all path components locked through ShellExecuteExW.
    let mut locks = peer::open_locked(path)?;
    let binary = locks.last_mut().ok_or(ErrorKind::InvalidData)?;
    if binary.metadata()?.len() > 32 * 1024 * 1024 || peer::sha256_locked_file(binary)? != expected {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(locks)
}

#[cfg(all(feature = "desktop", windows))]
pub use win32_broker_client::BrokerV3Client;

#[cfg(all(feature = "desktop", windows))]
mod win32_broker_client {
    use super::*;
    use crate::plugin_v3::backend::BackendError;
    use mijia_hardware_broker::{
        peer,
        protocol::{
            self,
            v3::{
                BrokerCommandV3, BrokerErrorCodeV3, BrokerHandshakeV3, BrokerMode, BrokerReplyV3,
                BrokerRequestV3, HardwareBusKind, HardwareLeaseKey, HardwareTargetV3,
                PROTOCOL_VERSION_V3, SERVICE_PIPE_NAME_V3, WATCHDOG_GRACEFUL_EXIT_TIMEOUT_MS,
            },
        },
    };
    use std::{
        io,
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
    };
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
    use windows_sys::Win32::{
        Foundation::WAIT_OBJECT_0,
        Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT},
        System::Threading::WaitForSingleObject,
        UI::{
            Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
            WindowsAndMessaging::SW_HIDE,
        },
    };

    const SESSION_PIPE_WAIT_MS: u64 = 8_000;
    const BROKER_IO_TIMEOUT: Duration = Duration::from_secs(6);

    static SELF_EXE_SHA256: OnceLock<String> = OnceLock::new();

    #[derive(Clone, Debug)]
    enum BrokerEndpointConfig {
        Auto,
        #[cfg(test)]
        TestPipe {
            pipe_name: String,
            mode: BrokerMode,
            verify_privileged_owner: bool,
            expected_service_name: Option<String>,
        },
    }

    struct ActiveBrokerConn {
        wire: NamedPipeClient,
        #[allow(dead_code)]
        mode: BrokerMode,
        next_seq: u32,
        broker_power_epoch: u64,
        session_process: Option<OwnedHandle>,
    }

    /// Real authenticated Named Pipe client connecting `NativePluginBackend` to
    /// `mijia-hardware-broker.exe` (`--service` on Release Installer, `--v3-session` on Portable/Dev).
    pub struct BrokerV3Client {
        l2: Arc<L2HardwareManager>,
        endpoint: BrokerEndpointConfig,
        conn: tokio::sync::Mutex<Option<ActiveBrokerConn>>,
    }

    fn to_broker_bus_kind(bus: &str) -> Result<HardwareBusKind, BackendError> {
        match normalize_bus_name(bus) {
            Some("gpu") => Ok(HardwareBusKind::Gpu),
            Some("motherboard-pwm") => Ok(HardwareBusKind::MotherboardPwm),
            Some("wmi") => Ok(HardwareBusKind::Wmi),
            Some("ec") => Ok(HardwareBusKind::Ec),
            Some("smbus") => Ok(HardwareBusKind::Smbus),
            _ => Err(BackendError::new("INVALID_PARAMS", "未知的硬件总线类型。")),
        }
    }

    fn sanitize_handshake_plugin_id(plugin_id: &str) -> String {
        let clean: String = plugin_id
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
            .take(64)
            .collect();
        if clean.len() >= 2 {
            clean
        } else {
            "mijia.host".to_owned()
        }
    }

    fn compute_locked_self_sha256() -> io::Result<String> {
        if let Some(cached) = SELF_EXE_SHA256.get() {
            return Ok(cached.clone());
        }
        let self_exe = std::env::current_exe()?;
        let mut locked = peer::open_locked(&self_exe)?;
        let digest = peer::sha256_locked_file(locked.last_mut().unwrap())?;
        let _ = SELF_EXE_SHA256.set(digest.clone());
        Ok(digest)
    }

    fn spawn_session_broker_via_uac(pipe_id: uuid::Uuid, self_pid: u32) -> Result<OwnedHandle, BackendError> {
        let client_exe = std::env::current_exe()
            .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "无法定位客户端可执行文件。"))?;
        let broker_exe = client_exe.with_file_name("mijia-hardware-broker.exe");
        if !broker_exe.is_file() {
            return Err(BackendError::new(
                "DRIVER_UNAVAILABLE",
                "未找到同目录的 mijia-hardware-broker.exe。",
            ));
        }
        let _locks = lock_bundled_broker(&broker_exe)
            .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "硬件控制组件校验失败。"))?;
        let verb: Vec<u16> = "runas\0".encode_utf16().collect();
        let file: Vec<u16> = broker_exe.as_os_str().encode_wide().chain([0]).collect();
        let params_str = format!("--v3-session {pipe_id} {self_pid}");
        let params: Vec<u16> = params_str.encode_utf16().chain([0]).collect();
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = SW_HIDE;

        let ok = unsafe { ShellExecuteExW(&mut info) };
        if ok == 0 || info.hProcess.is_null() {
            return Err(BackendError::new(
                "DRIVER_UNAVAILABLE",
                "未完成管理员授权，会话级硬件控制代理未启动。",
            ));
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(info.hProcess) })
    }

    impl BrokerV3Client {
        pub fn new(l2: Arc<L2HardwareManager>) -> Self {
            Self {
                l2,
                endpoint: BrokerEndpointConfig::Auto,
                conn: tokio::sync::Mutex::new(None),
            }
        }

        #[cfg(test)]
        pub fn for_test_pipe(
            l2: Arc<L2HardwareManager>,
            pipe_name: String,
            mode: BrokerMode,
            verify_privileged_owner: bool,
            expected_service_name: Option<String>,
        ) -> Self {
            Self {
                l2,
                endpoint: BrokerEndpointConfig::TestPipe {
                    pipe_name,
                    mode,
                    verify_privileged_owner,
                    expected_service_name,
                },
                conn: tokio::sync::Mutex::new(None),
            }
        }

        fn map_broker_error(
            &self,
            code: Option<BrokerErrorCodeV3>,
            channel: Option<&str>,
            conn_guard: &mut Option<ActiveBrokerConn>,
        ) -> BackendError {
            match code {
                Some(BrokerErrorCodeV3::BusContention) => {
                    let banner = channel.and_then(|ch| self.l2.record_bus_contention(ch));
                    BackendError::new(
                        "BUS_CONTENTION",
                        banner.unwrap_or_else(|| "硬件总线互斥锁竞争超时（250ms）。".into()),
                    )
                }
                Some(BrokerErrorCodeV3::PowerSuspended) => {
                    *conn_guard = None;
                    self.l2.invalidate_leases_on_power_change();
                    BackendError::new(
                        "POWER_SUSPENDED",
                        "系统处于休眠挂起或电源周期已切换，已安全回退并拒绝写入。",
                    )
                }
                Some(BrokerErrorCodeV3::OutOfBounds) => {
                    BackendError::new("OUT_OF_BOUNDS", "目标值超出硬件驱动实时允许范围。")
                }
                Some(BrokerErrorCodeV3::LeaseConflict) => {
                    BackendError::new("LEASE_CONFLICT", "目标硬件执行器正由其他插件独占控制。")
                }
                Some(BrokerErrorCodeV3::DigestMismatch) => {
                    self.l2.release_all();
                    *conn_guard = None;
                    BackendError::new("DIGEST_MISMATCH", "硬件代理安全校验或二进制摘要不匹配。")
                }
                Some(BrokerErrorCodeV3::SessionNotInteractive) => {
                    self.l2.release_all();
                    *conn_guard = None;
                    BackendError::new(
                        "SESSION_NOT_INTERACTIVE",
                        "硬件代理仅允许来自活跃交互桌面会话的连接。",
                    )
                }
                Some(BrokerErrorCodeV3::InvalidTarget) => {
                    BackendError::new("INVALID_TARGET", "无效的硬件控制目标或请求参数。")
                }
                Some(BrokerErrorCodeV3::DriverUnavailable) | None => {
                    BackendError::new("DRIVER_UNAVAILABLE", "目标硬件驱动不可用或暂不支持该操作。")
                }
            }
        }

        async fn open_and_handshake(
            &self,
            plugin_id: &str,
        ) -> Result<ActiveBrokerConn, BackendError> {
            let (pipe_name, mode, verify_owner, expected_svc, session_process) =
                match &self.endpoint {
                    BrokerEndpointConfig::Auto => match self.l2.mode() {
                        "service" => {
                            let status = self.l2.status();
                            if !status.service_running {
                                return Err(BackendError::new(
                                    "DRIVER_UNAVAILABLE",
                                    "请先在「设置 → 插件」完成硬件控制后台服务（MijiaDesktopHardwareControl）的一次性安装并启动。",
                                ));
                            }
                            (
                                SERVICE_PIPE_NAME_V3.to_owned(),
                                BrokerMode::Service,
                                true,
                                Some(peer::SERVICE_NAME.to_owned()),
                                None,
                            )
                        }
                        "session" => {
                            let pipe_id = peer::random_uuid();
                            let self_pid = std::process::id();
                            let proc_handle = tokio::task::spawn_blocking(move || {
                                spawn_session_broker_via_uac(pipe_id, self_pid)
                            })
                            .await
                            .map_err(|_| {
                                BackendError::new("DRIVER_UNAVAILABLE", "启动会话硬件代理任务异常。")
                            })??;
                            (
                                protocol::pipe_name(pipe_id),
                                BrokerMode::Session,
                                true,
                                None,
                                Some(proc_handle),
                            )
                        }
                        _ => {
                            return Err(BackendError::new(
                                "DRIVER_UNAVAILABLE",
                                "当前平台不支持 L2 硬件控制代理。",
                            ));
                        }
                    },
                    #[cfg(test)]
                    BrokerEndpointConfig::TestPipe {
                        pipe_name,
                        mode,
                        verify_privileged_owner,
                        expected_service_name,
                    } => (
                        pipe_name.clone(),
                        *mode,
                        *verify_privileged_owner,
                        expected_service_name.clone(),
                        None,
                    ),
                };

            let deadline = Instant::now() + Duration::from_millis(SESSION_PIPE_WAIT_MS);
            let mut wire = loop {
                match ClientOptions::new()
                    .security_qos_flags(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT)
                    .open(&pipe_name)
                {
                    Ok(client) => break client,
                    Err(_) if session_process.is_some() && Instant::now() < deadline => {
                        if let Some(proc_h) = session_process.as_ref() {
                            if unsafe { WaitForSingleObject(proc_h.as_raw_handle(), 0) }
                                == WAIT_OBJECT_0
                            {
                                return Err(BackendError::new(
                                    "DRIVER_UNAVAILABLE",
                                    "会话级硬件控制代理启动后提前退出，请检查权限或安全软件拦截。",
                                ));
                            }
                        }
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    Err(_) => {
                        return Err(BackendError::new(
                            "DRIVER_UNAVAILABLE",
                            "无法连接到硬件控制代理管道，请确认服务已运行或会话代理已授权。",
                        ));
                    }
                }
            };

            // Client-side reverse anti-phishing verification (Architecture Plan Section 4.3 item 3):
            // GetNamedPipeServerProcessId + SYSTEM/Administrators owner + SCM PID cross-check.
            if verify_owner {
                peer::verify_server_pipe_owner(wire.as_raw_handle(), expected_svc.as_deref())
                    .map_err(|_| {
                        BackendError::new(
                            "DIGEST_MISMATCH",
                            "硬件代理服务端安全属主或 SCM PID 校验失败，已拒绝连接。",
                        )
                    })?;
            }

            let client_sha256 = tokio::task::spawn_blocking(compute_locked_self_sha256)
                .await
                .map_err(|_| BackendError::new("DIGEST_MISMATCH", "计算客户端摘要任务异常。"))?
                .map_err(|_| BackendError::new("DIGEST_MISMATCH", "无法锁定并计算客户端 SHA-256 摘要。"))?;
            let client_session_id = peer::current_session_id().ok_or_else(|| {
                BackendError::new("SESSION_NOT_INTERACTIVE", "无法获取当前客户端交互会话 ID。")
            })?;

            let handshake = BrokerHandshakeV3 {
                protocol_version: PROTOCOL_VERSION_V3,
                mode,
                client_pid: std::process::id(),
                client_session_id,
                client_sha256,
                plugin_id: sanitize_handshake_plugin_id(plugin_id),
            };
            tokio::time::timeout(BROKER_IO_TIMEOUT, async {
                protocol::write(&mut wire, &handshake).await?;
                protocol::read::<BrokerReplyV3>(&mut wire).await
            })
            .await
            .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "硬件代理握手超时。"))?
            .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "硬件代理握手通信失败。"))
            .and_then(|reply| {
                if reply.sequence != 0 {
                    return Err(BackendError::new("DRIVER_UNAVAILABLE", "硬件代理握手序号无效。"));
                }
                if !reply.accepted {
                    let mut dummy = None;
                    return Err(self.map_broker_error(reply.error_code, None, &mut dummy));
                }
                let broker_power_epoch = reply
                    .value
                    .as_ref()
                    .and_then(|v| v.get("powerEpoch"))
                    .and_then(Value::as_u64)
                    .ok_or_else(|| BackendError::new("DRIVER_UNAVAILABLE", "硬件代理电源周期无效。"))?;
                Ok(ActiveBrokerConn {
                    wire,
                    mode,
                    next_seq: 0,
                    broker_power_epoch,
                    session_process,
                })
            })
        }

        async fn send_command_raw(
            conn: &mut ActiveBrokerConn,
            build: impl FnOnce(u32, u64) -> BrokerCommandV3,
        ) -> io::Result<BrokerReplyV3> {
            conn.next_seq = conn.next_seq.saturating_add(1);
            let cmd = build(conn.next_seq, conn.broker_power_epoch);
            tokio::time::timeout(BROKER_IO_TIMEOUT, async {
                protocol::write(&mut conn.wire, &cmd).await?;
                let reply = protocol::read::<BrokerReplyV3>(&mut conn.wire).await?;
                if reply.sequence != conn.next_seq {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "wrong broker reply sequence",
                    ));
                }
                Ok(reply)
            })
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "broker reply timeout"))?
        }

        pub async fn write(
            &self,
            plugin_id: &str,
            lease_id: &str,
            target: HardwareTargetV3,
            value: Value,
        ) -> Result<HardwareWriteOutcome, BackendError> {
            if matches!(self.endpoint, BrokerEndpointConfig::Auto) {
                let ps = crate::plugin_v3::native_io::power::power_state();
                self.l2.sync_power_state(ps.epoch, ps.suspended);
            }
            let (bus_str, phys, _host_epoch) = self
                .l2
                .verify_lease(plugin_id, lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            self.l2
                .check_contention_backoff(&phys)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            let bus = to_broker_bus_kind(&bus_str)?;

            let mut conn_guard = self.conn.lock().await;
            if conn_guard.is_none() {
                *conn_guard = Some(self.open_and_handshake(plugin_id).await?);
            }
            // The lease may have been invalidated while waiting for the pipe.
            self.l2.verify_lease(plugin_id, lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            let lease_key = HardwareLeaseKey {
                plugin_id: plugin_id.to_owned(),
                bus,
                physical_id: phys.clone(),
            };
            let reply = {
                let conn = conn_guard.as_mut().unwrap();
                Self::send_command_raw(conn, |sequence, power_epoch| BrokerCommandV3::Write {
                    request: BrokerRequestV3 {
                        sequence,
                        lease: lease_key,
                        power_epoch,
                        target,
                        value,
                    },
                })
                .await
            };
            let reply = match reply {
                Ok(r) => r,
                Err(_) => {
                    self.l2.release_all();
                    *conn_guard = None;
                    return Err(BackendError::new(
                        "DRIVER_UNAVAILABLE",
                        "与硬件控制代理的管道通信已中断。",
                    ));
                }
            };
            if reply.accepted {
                self.l2.record_bus_success(&phys);
                Ok(HardwareWriteOutcome {
                    accepted: true,
                    value: reply.value,
                    error_code: None,
                    contention_banner: None,
                })
            } else {
                if matches!(reply.error_code, Some(BrokerErrorCodeV3::LeaseConflict)) {
                    let _ = self.l2.release_lease(plugin_id, lease_id);
                }
                Err(self.map_broker_error(reply.error_code, Some(&phys), &mut conn_guard))
            }
        }

        pub async fn heartbeat(
            &self,
            plugin_id: &str,
            lease_id: &str,
        ) -> Result<u64, BackendError> {
            let (bus_str, phys, host_epoch) = self
                .l2
                .verify_lease(plugin_id, lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            let bus = to_broker_bus_kind(&bus_str)?;

            let mut conn_guard = self.conn.lock().await;
            self.l2.verify_lease(plugin_id, lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            let Some(conn) = conn_guard.as_mut() else {
                // No elevated broker session opened yet (nothing armed on Watchdog); avoid spawning
                // UAC on idle startup heartbeats before the user triggers an actual hardware write.
                return Ok(host_epoch);
            };
            let lease_key = HardwareLeaseKey {
                plugin_id: plugin_id.to_owned(),
                bus,
                physical_id: phys.clone(),
            };
            let reply = Self::send_command_raw(conn, |sequence, power_epoch| {
                BrokerCommandV3::Heartbeat {
                    sequence,
                    lease: lease_key,
                    power_epoch,
                }
            })
            .await;
            match reply {
                Ok(r) if r.accepted => {
                    if let Some(ep) = r
                        .value
                        .as_ref()
                        .and_then(|v| v.get("powerEpoch"))
                        .and_then(Value::as_u64)
                    {
                        conn.broker_power_epoch = ep;
                    }
                    Ok(host_epoch)
                }
                Ok(r) => {
                    let _ = self.l2.release_lease(plugin_id, lease_id);
                    Err(self.map_broker_error(r.error_code, Some(&phys), &mut conn_guard))
                }
                Err(_) => {
                    self.l2.release_all();
                    *conn_guard = None;
                    Err(BackendError::new(
                        "DRIVER_UNAVAILABLE",
                        "硬件代理租约心跳通信已中断。",
                    ))
                }
            }
        }

        pub async fn release_lease(
            &self,
            plugin_id: &str,
            lease_id: &str,
        ) -> Result<(), BackendError> {
            let mut conn_guard = self.conn.lock().await;
            let target_info = self
                .l2
                .take_lease(plugin_id, lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;

            let Some((bus_str, phys)) = target_info else {
                return Ok(());
            };
            let Ok(bus) = to_broker_bus_kind(&bus_str) else {
                return Ok(());
            };
            let Some(conn) = conn_guard.as_mut() else {
                return Ok(());
            };
            let lease_key = HardwareLeaseKey {
                plugin_id: plugin_id.to_owned(),
                bus,
                physical_id: phys,
            };
            match Self::send_command_raw(conn, |sequence, _| BrokerCommandV3::ReleaseLease {
                sequence,
                lease: lease_key,
            }).await {
                Ok(r) if r.accepted => Ok(()),
                Ok(r) => {
                    let error = self.map_broker_error(r.error_code, None, &mut conn_guard);
                    self.l2.release_all();
                    *conn_guard = None;
                    Err(error)
                }
                Err(_) => {
                    self.l2.release_all();
                    *conn_guard = None;
                    Err(BackendError::new("DRIVER_UNAVAILABLE", "硬件恢复未确认。"))
                }
            }
        }

        pub async fn release_all_for_plugin(&self, plugin_id: &str) {
            let _ = self.l2.release_all_for_plugin(plugin_id);
            let mut conn_guard = self.conn.lock().await;
            let Some(conn) = conn_guard.as_mut() else {
                return;
            };
            if Self::send_command_raw(conn, |sequence, _| BrokerCommandV3::ReleasePlugin {
                sequence,
                plugin_id: plugin_id.to_owned(),
            })
            .await
            .is_ok_and(|reply| reply.accepted) {
                return;
            }
            // A lost or refused release must end the session so its watchdog can recover.
            self.l2.release_all();
            *conn_guard = None;
        }

        /// Gracefully releases all leases, sends `BrokerCommandV3::Shutdown` over the pipe,
        /// closes the pipe handle, and waits up to 2,000ms for any session broker process to exit.
        pub async fn shutdown(&self) {
            let _ = self.l2.release_all();
            let active = self.conn.lock().await.take();
            let Some(mut conn) = active else {
                return;
            };
            let _ = tokio::time::timeout(
                Duration::from_millis(1_500),
                Self::send_command_raw(&mut conn, |sequence, _| BrokerCommandV3::Shutdown {
                    sequence,
                    reason: "hostShutdown".into(),
                }),
            )
            .await;
            drop(conn.wire);
            if let Some(proc_handle) = conn.session_process {
                let _ = tokio::task::spawn_blocking(move || {
                    unsafe {
                        let _ = WaitForSingleObject(
                            proc_handle.as_raw_handle(),
                            WATCHDOG_GRACEFUL_EXIT_TIMEOUT_MS as u32,
                        );
                    }
                    drop(proc_handle);
                })
                .await;
            }
        }
    }
}

#[cfg(all(feature = "desktop", windows))]
fn service_is_registered() -> bool {
    use std::ptr;
    use windows_sys::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS,
    };
    let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return false;
    }
    let name: Vec<u16> = mijia_hardware_broker::peer::SERVICE_NAME
        .encode_utf16()
        .chain([0])
        .collect();
    let svc = unsafe { OpenServiceW(scm, name.as_ptr(), SERVICE_QUERY_STATUS) };
    let exists = !svc.is_null();
    if exists {
        unsafe {
            CloseServiceHandle(svc);
        }
    }
    unsafe {
        CloseServiceHandle(scm);
    }
    exists
}

/// On-demand UAC registration entry for release Windows installer builds (ADR-05).
#[cfg(all(feature = "desktop", windows))]
pub fn install_hardware_service_via_uac(platform: &HostPlatform) -> crate::error::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
        UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
        UI::WindowsAndMessaging::SW_HIDE,
    };

    if resolve_l2_mode(platform, cfg!(debug_assertions)) != "service" {
        return Err(crate::error::AppError::new(
            "hardwareServiceUnsupported",
            "仅正式安装版支持注册硬件控制后台服务；便携版与开发态使用一次性会话代理。",
            false,
        ));
    }
    let client_exe = std::env::current_exe()
        .map_err(|_| crate::error::AppError::invalid("无法定位客户端可执行文件。"))?;
    let broker_exe = client_exe.with_file_name("mijia-hardware-broker.exe");
    if !broker_exe.is_file() {
        return Err(crate::error::AppError::invalid(
            "未找到同目录的 mijia-hardware-broker.exe。",
        ));
    }
    let _locks = lock_bundled_broker(&broker_exe).map_err(|_| {
        crate::error::AppError::new("pluginBrokerIntegrity", "硬件控制组件校验失败。", false)
    })?;
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let file: Vec<u16> = broker_exe.as_os_str().encode_wide().chain([0]).collect();
    let params_str = format!("--install-service \"{}\"", client_exe.display());
    let params: Vec<u16> = params_str.encode_utf16().chain([0]).collect();
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_HIDE;

    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 || info.hProcess.is_null() {
        return Err(crate::error::AppError::new(
            "uacCancelled",
            "未完成管理员授权，硬件控制后台服务未安装。",
            false,
        ));
    }
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
    }
    let mut exit_code = 1u32;
    unsafe {
        GetExitCodeProcess(info.hProcess, &mut exit_code);
        CloseHandle(info.hProcess);
    }
    if exit_code != 0 {
        return Err(crate::error::AppError::new(
            "hardwareServiceInstallFailed",
            "注册硬件控制后台服务失败，请检查系统权限或安全软件拦截记录。",
            true,
        ));
    }
    Ok(())
}

#[cfg(not(all(feature = "desktop", windows)))]
pub fn install_hardware_service_via_uac(_platform: &HostPlatform) -> crate::error::Result<()> {
    Err(crate::error::AppError::new(
        "hardwareServiceUnsupported",
        "当前平台不支持 Windows 硬件控制后台服务。",
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_v3::manifest::TargetPlatform;

    #[cfg(all(feature = "desktop", windows))]
    #[test]
    fn broker_must_match_and_remain_locked_until_launch() {
        use sha2::{Digest, Sha256};
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("mijia-hardware-broker.exe");
        let fixture = b"offline broker fixture";
        std::fs::write(&exe, fixture).unwrap();
        let expected = format!("{:x}", Sha256::digest(fixture));
        let locks = lock_verified_broker(&exe, &expected).unwrap();
        assert!(std::fs::write(&exe, b"changed").is_err());
        drop(locks);
        std::fs::write(&exe, b"changed").unwrap();
        assert!(lock_verified_broker(&exe, &expected).is_err());
        assert!(lock_bundled_broker(&exe).is_err());
    }

    #[test]
    fn resolves_session_mode_for_portable_and_debug_and_service_for_release_installer() {
        let win_installer =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");
        let win_portable =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let mac = HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10");

        assert_eq!(resolve_l2_mode(&win_installer, false), "service");
        assert_eq!(resolve_l2_mode(&win_installer, true), "session");
        assert_eq!(resolve_l2_mode(&win_portable, false), "session");
        assert_eq!(resolve_l2_mode(&mac, false), "unsupported");
    }

    #[test]
    fn enforces_physical_id_exclusive_leases_and_power_epoch_reset() {
        let win_portable =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let mgr = L2HardwareManager::with_debug_flag(win_portable, false);

        // Reject logical index "0"
        assert_eq!(
            mgr.acquire_lease("plugin.a", "gpu", "0").unwrap_err().0,
            "INVALID_PARAMS"
        );

        let lease = mgr
            .acquire_lease("plugin.a", "gpu", "pci:0000:01:00.0:GPU-1")
            .unwrap();
        assert_eq!(
            mgr.acquire_lease("plugin.b", "gpu", "pci:0000:01:00.0:GPU-1")
                .unwrap_err()
                .0,
            "LEASE_CONFLICT"
        );
        assert!(mgr.verify_lease("plugin.a", &lease.lease_id).is_ok());

        // Power suspend clears leases and blocks new leases until resumed.
        mgr.sync_power_state(1, true);
        assert_eq!(mgr.active_lease_count_for_plugin("plugin.a"), 0);
        assert_eq!(
            mgr.acquire_lease("plugin.a", "gpu", "pci:0000:01:00.0:GPU-1")
                .unwrap_err()
                .0,
            "POWER_SUSPENDED"
        );
        mgr.sync_power_state(2, false);
        let replacement = mgr
            .acquire_lease("plugin.a", "gpu", "pci:0000:01:00.0:GPU-1")
            .unwrap();
        assert_ne!(replacement.lease_id, lease.lease_id);
        mgr.release_lease("plugin.a", &lease.lease_id).unwrap();
        assert!(mgr.release_lease("plugin.b", &replacement.lease_id).is_err());
        assert!(mgr.verify_lease("plugin.a", &replacement.lease_id).is_ok());
    }

    #[cfg(all(feature = "desktop", windows))]
    mod broker_pipe_e2e_tests {
        use super::*;
        use crate::plugin_v3::backend::{NativePluginBackend, PluginBackend};
        use mijia_hardware_broker::{
            gpu::{Control, GpuDevice, GpuFanControl, GpuVendor, Pci},
            peer,
            protocol::v3::{
                BrokerErrorCodeV3, BrokerMode, HardwareLeaseKey, HardwareRestorePlan,
                RestoreTriggerReason, WatchdogCommandV3,
            },
            recovery_v3::{
                run_watchdog_v3_loop, PowerEvent, RestoreExecutor, ThermalTelemetrySample,
            },
            service::{
                handle_v3_pipe_connection, DuplexWatchdogClient, HardwareDriverV3,
                WatchdogClientV3,
            },
        };
        use std::sync::atomic::AtomicU8;
        use tokio::sync::{broadcast, oneshot};
        use mijia_hardware_broker::service::StopSignal;

        #[test]
        fn gpu_inventory_preserves_driver_count_and_bounds_without_guessing_from_rpm() {
            let bounds = mijia_hardware_broker::gpu::Bounds { min: 35, max: 97, step: 1, current: 50 };
            let (count, range, manual) = fan_capabilities(Some((3, bounds, false)), Some(0));
            assert_eq!((count, manual), (3, Some(false)));
            let range = range.unwrap();
            assert_eq!((range.min, range.max, range.current), (35, 97, 50));
            assert_eq!(fan_capabilities(None, Some(0)), (1, None, None));
            assert_eq!(fan_capabilities(None, None), (0, None, None));
        }

        #[derive(Default)]
        struct OfflineMockDriver {
            writes: Mutex<Vec<String>>,
            /// 0 = normal, 1 = return BUS_CONTENTION, 2 = return OUT_OF_BOUNDS
            inject_error: AtomicU8,
        }

        impl HardwareDriverV3 for OfflineMockDriver {
            fn write_gpu_power(
                &self,
                _device: &GpuDevice,
                _control: Control,
                watts: i32,
                power_suspended: bool,
            ) -> Result<Option<Value>, BrokerErrorCodeV3> {
                if power_suspended {
                    return Err(BrokerErrorCodeV3::PowerSuspended);
                }
                match self.inject_error.load(Ordering::Acquire) {
                    1 => return Err(BrokerErrorCodeV3::BusContention),
                    2 => return Err(BrokerErrorCodeV3::OutOfBounds),
                    _ => {}
                }
                self.writes.lock().unwrap().push(format!("power:{watts}"));
                Ok(Some(Value::from(watts)))
            }

            fn write_gpu_temp_limit(
                &self,
                _device: &GpuDevice,
                celsius: i32,
                power_suspended: bool,
            ) -> Result<Option<Value>, BrokerErrorCodeV3> {
                if power_suspended {
                    return Err(BrokerErrorCodeV3::PowerSuspended);
                }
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
                Ok(Some(serde_json::json!({ "mode": "manual", "percent": val })))
            }

            fn restore_gpu_fan(&self, _device: &GpuDevice, fan: u8) -> bool {
                self.writes.lock().unwrap().push(format!("restore:{fan}"));
                true
            }

            fn sample_gpu_thermal(&self, _device: &GpuDevice) -> ThermalTelemetrySample {
                ThermalTelemetrySample {
                    gpu_core_c: Some(58),
                    gpu_hotspot_c: Some(68),
                    cpu_c: Some(55),
                }
            }

            fn write_motherboard_pwm(
                &self,
                chip_id: &str,
                channel: u8,
                percent: i32,
                power_suspended: bool,
            ) -> Result<Option<Value>, BrokerErrorCodeV3> {
                if power_suspended {
                    return Err(BrokerErrorCodeV3::PowerSuspended);
                }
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
        struct OfflineRestoreLog {
            events: Mutex<Vec<(HardwareLeaseKey, RestoreTriggerReason)>>,
        }

        impl RestoreExecutor for OfflineRestoreLog {
            fn execute_plan(&self, plan: &HardwareRestorePlan, reason: RestoreTriggerReason) -> bool {
                self.events
                    .lock()
                    .unwrap()
                    .push((plan.lease.clone(), reason));
                true
            }
        }

        #[tokio::test]
        async fn native_backend_named_pipe_e2e_handshake_write_heartbeat_backoff_release_shutdown() {
            // Compute our own running test binary's locked SHA-256 to exercise REAL 5-layer LPE auth.
            let self_exe = std::env::current_exe().unwrap();
            let mut locked = peer::open_locked(&self_exe).unwrap();
            let expected_sha = peer::sha256_locked_file(locked.last_mut().unwrap()).unwrap();
            drop(locked);

            let pipe_name = format!(r"\\.\pipe\mijia-l2-e2e-{}", peer::random_uuid());
            let server_pipe =
                peer::create_secured_pipe_server(&pipe_name, BrokerMode::Session).unwrap();

            // Real Watchdog v3 loop wired to real `handle_v3_pipe_connection` over duplex streams.
            let (wd_cmd_tx, wd_cmd_rx) = tokio::io::duplex(4096);
            let (wd_rep_tx, wd_rep_rx) = tokio::io::duplex(4096);
            let (_exit_tx, exit_rx) = oneshot::channel();
            let (_wd_ptx, wd_prx) = broadcast::channel(8);
            let (_topo_tx, topo_rx) = oneshot::channel();
            let restore_log = Arc::new(OfflineRestoreLog::default());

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

            let driver = Arc::new(OfflineMockDriver::default());
            let srv_driver = driver.clone();
            let srv_epoch = Arc::new(AtomicU64::new(0));
            let srv_susp = Arc::new(AtomicBool::new(false));
            let srv_shutdown = Arc::new(StopSignal::default());
            let (_srv_ptx, mut srv_prx) = broadcast::channel::<PowerEvent>(8);

            let srv_task = tokio::spawn(async move {
                server_pipe.connect().await.unwrap();
                let mut wd_client = DuplexWatchdogClient {
                    input: wd_cmd_tx,
                    output: wd_rep_rx,
                };
                handle_v3_pipe_connection(
                    server_pipe,
                    BrokerMode::Session,
                    &self_exe,
                    Some(&expected_sha),
                    &srv_epoch,
                    &srv_susp,
                    srv_shutdown,
                    &mut srv_prx,
                    Some(&mut wd_client),
                    srv_driver,
                    Duration::from_secs(2),
                )
                .await
                .unwrap();
                let _ = wd_client
                    .send_watchdog_command(WatchdogCommandV3::DisarmAndExit {
                        reason: "e2eComplete".into(),
                    })
                    .await;
            });

            // Build real NativePluginBackend pointing at our secured local test Named Pipe.
            let temp_dir = tempfile::tempdir().unwrap();
            let platform =
                HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
            let l2 = Arc::new(L2HardwareManager::with_debug_flag(platform, false));
            let gpu = GpuDevice {
                vendor: GpuVendor::Nvidia,
                pci: Pci {
                    domain: 0,
                    bus: 1,
                    device: 0,
                    function: 0,
                },
                instance: "GPU-E2E-MOCK-0001".into(),
            };
            let phys = "pci:0000:01:00.0:GPU-E2E-MOCK-0001".to_owned();
            l2.register_gpu_device(phys.clone(), gpu);

            let broker = Arc::new(BrokerV3Client::for_test_pipe(
                l2.clone(),
                pipe_name,
                BrokerMode::Session,
                false,
                None,
            ));
            let backend = NativePluginBackend::with_l2_and_broker(
                temp_dir.path().to_path_buf(),
                l2.clone(),
                broker,
            );

            // 1. Acquire lease + Write GPU power limit -> triggers real Handshake + Write!
            let lease = backend
                .hardware_acquire_lease("mijia.pc-hardware-control", "gpu", &phys)
                .await
                .unwrap();
            let power_res = backend
                .hardware_set_gpu_power("mijia.pc-hardware-control", &lease.lease_id, 275)
                .await
                .unwrap();
            assert!(power_res.accepted);
            assert_eq!(power_res.value, Some(Value::from(275)));

            // 2. Write GPU temp limit; cross-bus misuse of GPU lease on PWM is rejected;
            //    proper bus-matched leases for motherboard PWM and WMI succeed over the same pipe.
            assert!(backend
                .hardware_set_gpu_temp_limit("mijia.pc-hardware-control", &lease.lease_id, 82)
                .await
                .unwrap()
                .accepted);
            let wrong_bus_err = backend
                .hardware_set_motherboard_pwm(
                    "mijia.pc-hardware-control",
                    &lease.lease_id,
                    "nct6798d",
                    1,
                    55,
                )
                .await
                .unwrap_err();
            assert_eq!(wrong_bus_err.code, "INVALID_TARGET");

            let pwm_lease = backend
                .hardware_acquire_lease("mijia.pc-hardware-control", "motherboard-pwm", "pwm:nct6798d")
                .await
                .unwrap();
            assert!(backend
                .hardware_set_motherboard_pwm("mijia.pc-hardware-control", &pwm_lease.lease_id, "nct6798d", 1, 55)
                .await
                .unwrap()
                .accepted);
            let wmi_lease = backend
                .hardware_acquire_lease("mijia.pc-hardware-control", "wmi", "wmi:root/wmi")
                .await
                .unwrap();
            assert!(backend
                .hardware_wmi_write(
                    "mijia.pc-hardware-control",
                    &wmi_lease.lease_id,
                    r"root\wmi",
                    "perf-mode",
                    Value::from(2),
                )
                .await
                .unwrap()
                .accepted);

            // 3. Direct manual GPU fan -> auto-arms real Watchdog BEFORE writing driver!
            let fan_res = backend
                .hardware_set_gpu_fan(
                    "mijia.pc-hardware-control",
                    &lease.lease_id,
                    0,
                    "manual",
                    Some(65),
                )
                .await
                .unwrap();
            assert!(fan_res.accepted);

            // 4. Heartbeat travels over Named Pipe -> Broker -> armed Watchdog!
            let hb_epoch = backend
                .hardware_heartbeat_lease("mijia.pc-hardware-control", &lease.lease_id)
                .await
                .unwrap();
            assert_eq!(hb_epoch, 0);

            // 5. OUT_OF_BOUNDS from broker maps cleanly to BackendError("OUT_OF_BOUNDS").
            driver.inject_error.store(2, Ordering::Release);
            let oob = backend
                .hardware_set_gpu_power("mijia.pc-hardware-control", &lease.lease_id, 999)
                .await
                .unwrap_err();
            assert_eq!(oob.code, "OUT_OF_BOUNDS");

            // 6. 5x BUS_CONTENTION maps back into L2HardwareManager backoff & banner!
            driver.inject_error.store(1, Ordering::Release);
            for _ in 0..CONTENTION_STRIKE_THRESHOLD {
                let err = backend
                    .hardware_set_gpu_power("mijia.pc-hardware-control", &lease.lease_id, 260)
                    .await
                    .unwrap_err();
                assert_eq!(err.code, "BUS_CONTENTION");
            }
            assert!(
                l2.status().contention_banner.is_some(),
                "5x BUS_CONTENTION must activate host contention_banner backoff"
            );
            driver.inject_error.store(0, Ordering::Release);

            // 7. ReleaseLease forwards to Broker -> triggers Watchdog RestoreNow!
            backend
                .hardware_release_lease("mijia.pc-hardware-control", &lease.lease_id)
                .await
                .unwrap();
            assert!(
                restore_log
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(k, r)| k.physical_id == phys && *r == RestoreTriggerReason::PluginUnloaded),
                "ReleaseLease must trigger Watchdog RestoreNow"
            );

            // 8. Second plugin lease on a second physical GPU -> manual fan -> ReleasePlugin!
            let gpu2 = GpuDevice {
                vendor: GpuVendor::Nvidia,
                pci: Pci {
                    domain: 0,
                    bus: 2,
                    device: 0,
                    function: 0,
                },
                instance: "GPU-E2E-MOCK-0002".into(),
            };
            let phys2 = "pci:0000:02:00.0:GPU-E2E-MOCK-0002".to_owned();
            l2.register_gpu_device(phys2.clone(), gpu2);
            let lease2 = backend
                .hardware_acquire_lease("plugin.second", "gpu", &phys2)
                .await
                .unwrap();
            assert!(backend
                .hardware_set_gpu_fan("plugin.second", &lease2.lease_id, 0, "manual", Some(72))
                .await
                .unwrap()
                .accepted);
            backend.hardware_release_all_for_plugin("plugin.second").await;
            assert_eq!(l2.active_lease_count_for_plugin("plugin.second"), 0);
            assert!(restore_log
                .events
                .lock()
                .unwrap()
                .iter()
                .any(|(k, _)| k.plugin_id == "plugin.second"));

            // 9. Clean Shutdown sends BrokerCommandV3::Shutdown -> Broker & Watchdog exit cleanly!
            backend.shutdown().await;
            srv_task.await.unwrap();
            let wd_summary = wd_task.await.unwrap();
            assert!(wd_summary.graceful_disarm);
            assert_eq!(wd_summary.remaining_armed, 0);

            let recorded = driver.writes.lock().unwrap().clone();
            assert!(recorded.contains(&"power:275".to_owned()));
            assert!(recorded.contains(&"temp:82".to_owned()));
            assert!(recorded.contains(&"pwm:nct6798d:1:55".to_owned()));
            assert!(recorded.contains(&"wmi:root\\wmi/perf-mode:2".to_owned()));
            assert!(recorded.contains(&"fan:0:FanTargetPercent:65".to_owned()));
            assert!(recorded.contains(&"fan:0:FanTargetPercent:72".to_owned()));
        }

        #[tokio::test]
        async fn refused_or_mismatched_release_ends_the_pipe_and_invalidates_other_leases() {
            use mijia_hardware_broker::protocol::{self, v3::{
                BrokerCommandV3, BrokerHandshakeV3, BrokerReplyV3, HardwareTargetV3,
            }};
            for (sequence, accepted) in [(2, false), (1, true)] {
                let pipe_name = format!(r"\\.\pipe\mijia-release-{}", peer::random_uuid());
                let mut server = peer::create_secured_pipe_server(&pipe_name, BrokerMode::Session).unwrap();
                let mock = tokio::spawn(async move {
                    server.connect().await.unwrap();
                    let _: BrokerHandshakeV3 = protocol::read(&mut server).await.unwrap();
                    let mut reply = BrokerReplyV3 {
                        sequence: 0,
                        accepted: true,
                        value: Some(serde_json::json!({"powerEpoch": 0})),
                        error_code: None,
                    };
                    protocol::write(&mut server, &reply).await.unwrap();
                    let cmd: BrokerCommandV3 = protocol::read(&mut server).await.unwrap();
                    assert!(matches!(cmd, BrokerCommandV3::Write { .. }));
                    reply.sequence = 1;
                    protocol::write(&mut server, &reply).await.unwrap();
                    let cmd: BrokerCommandV3 = protocol::read(&mut server).await.unwrap();
                    assert!(matches!(cmd, BrokerCommandV3::ReleaseLease { sequence: 2, .. }));
                    reply.sequence = sequence;
                    reply.accepted = accepted;
                    protocol::write(&mut server, &reply).await.unwrap();
                    assert!(protocol::read::<BrokerCommandV3>(&mut server).await.is_err());
                });
                let platform = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
                let l2 = Arc::new(L2HardwareManager::with_debug_flag(platform, false));
                let client = BrokerV3Client::for_test_pipe(l2.clone(), pipe_name, BrokerMode::Session, false, None);
                let lease = l2.acquire_lease("demo.one", "gpu", "pci:0000:01:00.0:GPU-1").unwrap();
                let other = l2.acquire_lease("demo.two", "gpu", "pci:0000:02:00.0:GPU-2").unwrap();
                let target = HardwareTargetV3::GpuPower {
                    device: GpuDevice {
                        vendor: GpuVendor::Nvidia,
                        pci: Pci { domain: 0, bus: 1, device: 0, function: 0 },
                        instance: "GPU-1".into(),
                    },
                    control: Control::PowerLimitWatts,
                };
                client.write("demo.one", &lease.lease_id, target, Value::from(250)).await.unwrap();
                assert!(client.release_lease("demo.one", &lease.lease_id).await.is_err());
                assert!(l2.verify_lease("demo.two", &other.lease_id).is_err());
                tokio::time::timeout(Duration::from_secs(2), mock).await.unwrap().unwrap();
            }
        }

        #[tokio::test]
        async fn broker_client_rejects_untrusted_pipe_owner_when_enforced() {
            use std::os::windows::io::AsRawHandle;
            let pipe_name = format!(r"\\.\pipe\mijia-l2-spoof-{}", peer::random_uuid());
            let server_pipe =
                peer::create_secured_pipe_server(&pipe_name, BrokerMode::Session).unwrap();
            // Only assert non-privileged rejection if current test runner is NOT already elevated.
            let pipe_is_privileged = peer::handle_has_trusted_owner(server_pipe.as_raw_handle());
            if pipe_is_privileged {
                return;
            }
            let srv = tokio::spawn(async move {
                let _ = server_pipe.connect().await;
            });

            let platform =
                HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
            let l2 = Arc::new(L2HardwareManager::with_debug_flag(platform, false));
            let gpu = GpuDevice {
                vendor: GpuVendor::Nvidia,
                pci: Pci {
                    domain: 0,
                    bus: 1,
                    device: 0,
                    function: 0,
                },
                instance: "GPU-SPOOF-TEST".into(),
            };
            let phys = "pci:0000:01:00.0:GPU-SPOOF-TEST".to_owned();
            l2.register_gpu_device(phys.clone(), gpu.clone());
            let lease = l2.acquire_lease("plugin.spoof", "gpu", &phys).unwrap();

            let client = BrokerV3Client::for_test_pipe(
                l2,
                pipe_name,
                BrokerMode::Session,
                true, // Production enforcement: require SYSTEM/Administrators server owner!
                None,
            );
            let err = client
                .write(
                    "plugin.spoof",
                    &lease.lease_id,
                    mijia_hardware_broker::protocol::v3::HardwareTargetV3::GpuPower {
                        device: gpu,
                        control: Control::PowerLimitWatts,
                    },
                    Value::from(200),
                )
                .await
                .unwrap_err();
            assert_eq!(err.code, "DIGEST_MISMATCH");
            let _ = srv.await;
        }
    }
}
