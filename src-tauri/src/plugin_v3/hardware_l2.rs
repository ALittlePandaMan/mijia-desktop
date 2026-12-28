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
    power_suspended: AtomicBool,
    leases_by_actuator: Mutex<BTreeMap<(String, String), HostLeaseEntry>>,
    leases_by_id: Mutex<HashMap<String, (String, String)>>,
    contention: Mutex<HashMap<String, ContentionState>>,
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
            power_suspended: AtomicBool::new(false),
            leases_by_actuator: Mutex::new(BTreeMap::new()),
            leases_by_id: Mutex::new(HashMap::new()),
            contention: Mutex::new(HashMap::new()),
        }
    }

    pub fn mode(&self) -> &'static str {
        resolve_l2_mode(&self.platform, self.is_debug_build)
    }

    pub fn sync_power_state(&self, epoch: u64, suspended: bool) {
        let prev = self.power_epoch.swap(epoch, Ordering::AcqRel);
        self.power_suspended.store(suspended, Ordering::Release);
        if suspended || prev != epoch {
            // Release stale leases whenever system suspends or wakes with a new power epoch.
            self.release_all();
        }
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
        let cur_epoch = self.power_epoch.load(Ordering::Acquire);
        let actuator = self
            .leases_by_id
            .lock()
            .unwrap()
            .get(lease_id)
            .cloned()
            .ok_or_else(|| ("INVALID_PARAMS".to_owned(), "硬件租约不存在或已释放。".to_owned()))?;
        let by_act = self.leases_by_actuator.lock().unwrap();
        let entry = by_act
            .get(&actuator)
            .ok_or_else(|| ("INVALID_PARAMS".to_owned(), "硬件租约已失效。".to_owned()))?;
        if entry.plugin_id != plugin_id {
            return Err(("LEASE_CONFLICT".into(), "无权操作其他插件持有的硬件租约。".into()));
        }
        if entry.power_epoch != cur_epoch {
            return Err(("POWER_SUSPENDED".into(), "电源周期已切换，请重新探测并申请硬件租约。".into()));
        }
        Ok((entry.bus.clone(), entry.physical_id.clone(), entry.power_epoch))
    }

    pub fn release_lease(&self, plugin_id: &str, lease_id: &str) -> Result<(), (String, String)> {
        let actuator = {
            let ids = self.leases_by_id.lock().unwrap();
            match ids.get(lease_id).cloned() {
                Some(a) => a,
                None => return Ok(()),
            }
        };
        let mut by_act = self.leases_by_actuator.lock().unwrap();
        if let Some(entry) = by_act.get(&actuator) {
            if entry.plugin_id != plugin_id {
                return Err(("LEASE_CONFLICT".into(), "无权释放其他插件的硬件租约。".into()));
            }
        }
        by_act.remove(&actuator);
        self.leases_by_id.lock().unwrap().remove(lease_id);
        Ok(())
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

    /// Reads native read-only GPU inventory via `mijia-hardware-broker::gpu` (zero writes!).
    pub fn list_native_gpus(&self) -> Vec<HardwareGpuInfo> {
        #[cfg(all(feature = "desktop", windows))]
        {
            use mijia_hardware_broker::gpu::{self, Control, GpuMetric, GpuVendor};
            gpu::inventory()
                .into_iter()
                .map(|dev| {
                    let pci_str = format!(
                        "{:04x}:{:02x}:{:02x}.{}",
                        dev.pci.domain, dev.pci.bus, dev.pci.device, dev.pci.function
                    );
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
                    let fan_manual = gpu::fan_manual(&dev, 0);
                    HardwareGpuInfo {
                        physical_id: format!("pci:{pci_str}:{}", dev.instance),
                        vendor: vendor.to_owned(),
                        pci: pci_str,
                        uuid: dev.instance.clone(),
                        name: format!("{} GPU", vendor.to_ascii_uppercase()),
                        power_bounds,
                        temp_limit_bounds: None,
                        fan_count: if fan_percent.is_some() { 1 } else { 0 },
                        fan_bounds: fan_percent.map(|cur| HardwareBounds {
                            min: 20,
                            max: 100,
                            step: 1,
                            current: cur,
                        }),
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
        assert!(mgr
            .acquire_lease("plugin.a", "gpu", "pci:0000:01:00.0:GPU-1")
            .is_ok());
    }
}
