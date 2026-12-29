//! Frozen Plugin API v3 manifest, platform capability matrix, and compatibility gates.
//!
//! Phase 0 contract source of truth paired 1:1 with `packages/plugin-sdk/plugin.schema.json`.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const PLUGIN_API_VERSION: u32 = 3;
pub const MAX_JS_FILES: usize = 16;
pub const MAX_JS_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_JS_ZIP_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_SIDECAR_ZIP_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_ASSET_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostOs {
    Windows,
    Macos,
    Linux,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostArch {
    X64,
    Arm64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TargetPlatform {
    #[serde(rename = "windows-x64")]
    WindowsX64,
    #[serde(rename = "windows-arm64")]
    WindowsArm64,
    #[serde(rename = "macos-x64")]
    MacosX64,
    #[serde(rename = "macos-arm64")]
    MacosArm64,
    #[serde(rename = "linux-x64")]
    LinuxX64,
    #[serde(rename = "linux-arm64")]
    LinuxArm64,
}

impl TargetPlatform {
    pub const ALL: [Self; 6] = [
        Self::WindowsX64,
        Self::WindowsArm64,
        Self::MacosX64,
        Self::MacosArm64,
        Self::LinuxX64,
        Self::LinuxArm64,
    ];

    pub const fn os(self) -> HostOs {
        match self {
            Self::WindowsX64 | Self::WindowsArm64 => HostOs::Windows,
            Self::MacosX64 | Self::MacosArm64 => HostOs::Macos,
            Self::LinuxX64 | Self::LinuxArm64 => HostOs::Linux,
        }
    }

    pub const fn arch(self) -> HostArch {
        match self {
            Self::WindowsX64 | Self::MacosX64 | Self::LinuxX64 => HostArch::X64,
            Self::WindowsArm64 | Self::MacosArm64 | Self::LinuxArm64 => HostArch::Arm64,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WindowsX64 => "windows-x64",
            Self::WindowsArm64 => "windows-arm64",
            Self::MacosX64 => "macos-x64",
            Self::MacosArm64 => "macos-arm64",
            Self::LinuxX64 => "linux-x64",
            Self::LinuxArm64 => "linux-arm64",
        }
    }

    pub const fn default_package_kind(self) -> PackageKind {
        match self {
            Self::WindowsX64 | Self::WindowsArm64 => PackageKind::Installer,
            Self::MacosX64 | Self::MacosArm64 => PackageKind::App,
            Self::LinuxX64 | Self::LinuxArm64 => PackageKind::Deb,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PlatformSelector {
    #[serde(rename = "windows")]
    Windows,
    #[serde(rename = "macos")]
    Macos,
    #[serde(rename = "linux")]
    Linux,
    #[serde(rename = "windows-x64")]
    WindowsX64,
    #[serde(rename = "windows-arm64")]
    WindowsArm64,
    #[serde(rename = "macos-x64")]
    MacosX64,
    #[serde(rename = "macos-arm64")]
    MacosArm64,
    #[serde(rename = "linux-x64")]
    LinuxX64,
    #[serde(rename = "linux-arm64")]
    LinuxArm64,
}

impl PlatformSelector {
    pub const fn expand_targets(self) -> &'static [TargetPlatform] {
        match self {
            Self::Windows => &[TargetPlatform::WindowsX64, TargetPlatform::WindowsArm64],
            Self::Macos => &[TargetPlatform::MacosX64, TargetPlatform::MacosArm64],
            Self::Linux => &[TargetPlatform::LinuxX64, TargetPlatform::LinuxArm64],
            Self::WindowsX64 => &[TargetPlatform::WindowsX64],
            Self::WindowsArm64 => &[TargetPlatform::WindowsArm64],
            Self::MacosX64 => &[TargetPlatform::MacosX64],
            Self::MacosArm64 => &[TargetPlatform::MacosArm64],
            Self::LinuxX64 => &[TargetPlatform::LinuxX64],
            Self::LinuxArm64 => &[TargetPlatform::LinuxArm64],
        }
    }

    pub const fn matches(self, target: TargetPlatform) -> bool {
        match self {
            Self::Windows => matches!(target.os(), HostOs::Windows),
            Self::Macos => matches!(target.os(), HostOs::Macos),
            Self::Linux => matches!(target.os(), HostOs::Linux),
            Self::WindowsX64 => matches!(target, TargetPlatform::WindowsX64),
            Self::WindowsArm64 => matches!(target, TargetPlatform::WindowsArm64),
            Self::MacosX64 => matches!(target, TargetPlatform::MacosX64),
            Self::MacosArm64 => matches!(target, TargetPlatform::MacosArm64),
            Self::LinuxX64 => matches!(target, TargetPlatform::LinuxX64),
            Self::LinuxArm64 => matches!(target, TargetPlatform::LinuxArm64),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PackageKind {
    Installer,
    Portable,
    App,
    Deb,
    Rpm,
    Unknown,
}

impl PackageKind {
    pub fn from_host_label(label: &str) -> Self {
        match label {
            "installer" => Self::Installer,
            "portable" => Self::Portable,
            "app" => Self::App,
            "deb" => Self::Deb,
            "rpm" => Self::Rpm,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostPlatform {
    pub os: HostOs,
    pub arch: HostArch,
    pub target: TargetPlatform,
    pub package_kind: PackageKind,
    pub host_version: String,
}

impl HostPlatform {
    pub fn new(target: TargetPlatform, package_kind: PackageKind, host_version: impl Into<String>) -> Self {
        Self {
            os: target.os(),
            arch: target.arch(),
            target,
            package_kind,
            host_version: host_version.into(),
        }
    }

    pub fn current() -> Self {
        let target = current_target_platform();
        #[cfg(feature = "desktop")]
        let package_kind = PackageKind::from_host_label(crate::app_update::package_kind());
        #[cfg(not(feature = "desktop"))]
        let package_kind = PackageKind::Unknown;
        Self::new(target, package_kind, env!("CARGO_PKG_VERSION"))
    }
}

pub const fn current_target_platform() -> TargetPlatform {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        TargetPlatform::WindowsX64
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        TargetPlatform::WindowsArm64
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        TargetPlatform::MacosX64
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        TargetPlatform::MacosArm64
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        TargetPlatform::LinuxX64
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        TargetPlatform::LinuxArm64
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64")
    )))]
    {
        TargetPlatform::LinuxX64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CapabilityKey {
    #[serde(rename = "runtime.js")]
    RuntimeJs,
    #[serde(rename = "runtime.sidecar")]
    RuntimeSidecar,
    #[serde(rename = "net.public")]
    NetPublic,
    #[serde(rename = "net.lan")]
    NetLan,
    #[serde(rename = "net.loopback")]
    NetLoopback,
    #[serde(rename = "crypto")]
    Crypto,
    #[serde(rename = "mijia")]
    Mijia,
    #[serde(rename = "notify")]
    Notify,
    #[serde(rename = "storage")]
    Storage,
    #[serde(rename = "files")]
    Files,
    #[serde(rename = "services")]
    Services,
    #[serde(rename = "ble")]
    Ble,
    #[serde(rename = "hid")]
    Hid,
    #[serde(rename = "serial")]
    Serial,
    #[serde(rename = "hardware.display")]
    HardwareDisplay,
    #[serde(rename = "telemetry")]
    Telemetry,
    #[serde(rename = "telemetry.service")]
    TelemetryService,
    #[serde(rename = "hardware.gpu")]
    HardwareGpu,
    #[serde(rename = "hardware.fans")]
    HardwareFans,
    #[serde(rename = "hardware.wmi")]
    HardwareWmi,
    #[serde(rename = "desktopWidgets")]
    DesktopWidgets,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CapabilityDomain {
    Builtin,
    Standard,
    L1UserMode,
    L2HardwareBroker,
    L3Sidecar,
    SystemService,
}

impl CapabilityKey {
    pub const ALL: [Self; 21] = [
        Self::RuntimeJs,
        Self::RuntimeSidecar,
        Self::NetPublic,
        Self::NetLan,
        Self::NetLoopback,
        Self::Crypto,
        Self::Mijia,
        Self::Notify,
        Self::Storage,
        Self::Files,
        Self::Services,
        Self::Ble,
        Self::Hid,
        Self::Serial,
        Self::HardwareDisplay,
        Self::Telemetry,
        Self::TelemetryService,
        Self::HardwareGpu,
        Self::HardwareFans,
        Self::HardwareWmi,
        Self::DesktopWidgets,
    ];

    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::RuntimeJs => "QuickJS 运行时",
            Self::RuntimeSidecar => "原生 Sidecar 运行时",
            Self::NetPublic => "公网访问",
            Self::NetLan => "局域网访问",
            Self::NetLoopback => "本机回环通信",
            Self::Crypto => "加密原语",
            Self::Mijia => "米家生态联动",
            Self::Notify => "系统通知",
            Self::Storage => "本地存储",
            Self::Files => "作用域文件读取",
            Self::Services => "跨插件服务",
            Self::Ble => "蓝牙 BLE",
            Self::Hid => "USB HID",
            Self::Serial => "串口设备",
            Self::HardwareDisplay => "显示器 DDC/CI",
            Self::Telemetry => "基础主机遥测",
            Self::TelemetryService => "深度硬件遥测服务 (telemetry.service)",
            Self::HardwareGpu => "GPU 硬件控制",
            Self::HardwareFans => "主板风扇控制",
            Self::HardwareWmi => "WMI 硬件控制",
            Self::DesktopWidgets => "桌面卡片",
        }
    }

    /// Contract domain ownership. `hardware.display` is permanently assigned to L1 main-process
    /// user-mode (never L2 hardware-broker / Session 0).
    pub const fn domain(self) -> CapabilityDomain {
        match self {
            Self::RuntimeJs => CapabilityDomain::Builtin,
            Self::RuntimeSidecar => CapabilityDomain::L3Sidecar,
            Self::NetPublic
            | Self::NetLan
            | Self::NetLoopback
            | Self::Crypto
            | Self::Mijia
            | Self::Notify
            | Self::Storage
            | Self::Files
            | Self::Services
            | Self::DesktopWidgets => CapabilityDomain::Standard,
            Self::Ble | Self::Hid | Self::Serial | Self::HardwareDisplay | Self::Telemetry => {
                CapabilityDomain::L1UserMode
            }
            Self::TelemetryService => CapabilityDomain::SystemService,
            Self::HardwareGpu | Self::HardwareFans | Self::HardwareWmi => {
                CapabilityDomain::L2HardwareBroker
            }
        }
    }
}

/// Static 6-target platform capability matrix (Architecture Plan Section 5.3).
///
/// Key distinction on Windows portable builds:
/// - `telemetry` IS supported via basic user-mode host sensors.
/// - `telemetry.service` (deep LHM / PawnIO service) is ONLY supported on `windows-x64` installer builds.
pub fn platform_supports_capability(host: &HostPlatform, capability: CapabilityKey) -> bool {
    match capability {
        CapabilityKey::RuntimeJs
        | CapabilityKey::RuntimeSidecar
        | CapabilityKey::NetPublic
        | CapabilityKey::NetLan
        | CapabilityKey::NetLoopback
        | CapabilityKey::Crypto
        | CapabilityKey::Mijia
        | CapabilityKey::Notify
        | CapabilityKey::Storage
        | CapabilityKey::Files
        | CapabilityKey::Services => true,
        CapabilityKey::Ble
        | CapabilityKey::Hid
        | CapabilityKey::Serial
        | CapabilityKey::HardwareDisplay
        | CapabilityKey::Telemetry
        | CapabilityKey::HardwareGpu
        | CapabilityKey::HardwareFans
        | CapabilityKey::HardwareWmi
        | CapabilityKey::DesktopWidgets => matches!(host.os, HostOs::Windows),
        CapabilityKey::TelemetryService => {
            host.target == TargetPlatform::WindowsX64 && host.package_kind == PackageKind::Installer
        }
    }
}

/// Returns whether a capability is supportable on at least one valid package kind of `target`.
/// Used by static CLI cross-platform checks (Gate 4).
pub fn target_can_support_capability(target: TargetPlatform, capability: CapabilityKey) -> bool {
    let probe = HostPlatform::new(target, target.default_package_kind(), "0.0.0");
    platform_supports_capability(&probe, capability)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CapabilityHintSeverity {
    Info,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilityCompatibilityHint {
    pub capability: CapabilityKey,
    pub severity: CapabilityHintSeverity,
    pub code: String,
    pub message: String,
}

/// Produces explicit, semantically separated guidance for `telemetry` vs `telemetry.service`
/// (especially on Windows portable builds) and Windows-only capabilities.
pub fn capability_hint(
    host: &HostPlatform,
    capability: CapabilityKey,
) -> Option<CapabilityCompatibilityHint> {
    match capability {
        CapabilityKey::Telemetry
            if host.os == HostOs::Windows && host.package_kind == PackageKind::Portable =>
        {
            Some(CapabilityCompatibilityHint {
                capability,
                severity: CapabilityHintSeverity::Info,
                code: "windowsPortableBasicTelemetry".into(),
                message: "便携版下基础遥测（telemetry）仅提供用户态基础指标，不包含安装版深度硬件遥测服务（telemetry.service）。".into(),
            })
        }
        CapabilityKey::Telemetry if host.os != HostOs::Windows => Some(CapabilityCompatibilityHint {
            capability,
            severity: CapabilityHintSeverity::Error,
            code: "telemetryWindowsOnly".into(),
            message: "当前操作系统暂不提供主机遥测能力（telemetry，目前仅支持 Windows）。".into(),
        }),
        CapabilityKey::TelemetryService
            if host.target == TargetPlatform::WindowsX64
                && host.package_kind != PackageKind::Installer =>
        {
            Some(CapabilityCompatibilityHint {
                capability,
                severity: CapabilityHintSeverity::Error,
                code: "telemetryServiceRequiresWindowsInstaller".into(),
                message: "当前为 Windows 便携版或非安装版，不包含深度硬件遥测服务（telemetry.service）；请使用 Windows x64 安装版，或改由插件回退至基础遥测（telemetry）。".into(),
            })
        }
        CapabilityKey::TelemetryService if host.target == TargetPlatform::WindowsArm64 => {
            Some(CapabilityCompatibilityHint {
                capability,
                severity: CapabilityHintSeverity::Error,
                code: "telemetryServiceUnsupportedOnArm64".into(),
                message: "Windows ARM64 暂不提供深度硬件遥测服务（telemetry.service），仅支持用户态基础遥测（telemetry）。".into(),
            })
        }
        CapabilityKey::TelemetryService if host.os != HostOs::Windows => {
            Some(CapabilityCompatibilityHint {
                capability,
                severity: CapabilityHintSeverity::Error,
                code: "telemetryServiceWindowsOnly".into(),
                message: "当前操作系统不提供 Windows 深度硬件遥测服务（telemetry.service）。".into(),
            })
        }
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetPublicPermission {
    pub domains: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NetLanPermission {
    Enabled(bool),
    Scoped { cidrs: Vec<String> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetLoopbackPermission {
    pub ports: Vec<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetPermissions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<NetPublicPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan: Option<NetLanPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loopback: Option<NetLoopbackPermission>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BlePermission {
    Enabled(bool),
    Scoped {
        #[serde(default, rename = "serviceUuids", skip_serializing_if = "Vec::is_empty")]
        service_uuids: Vec<String>,
        #[serde(default, rename = "namePrefixes", skip_serializing_if = "Vec::is_empty")]
        name_prefixes: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HidDeviceFilter {
    pub vendor_id: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_id: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_page: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HidPermission {
    Enabled(bool),
    Scoped { devices: Vec<HidDeviceFilter> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsbVidPidFilter {
    pub vendor_id: u16,
    pub product_id: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SerialPermission {
    Enabled(bool),
    Scoped { devices: Vec<UsbVidPidFilter> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HardwarePermissions {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub display: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gpu: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fans: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wmi: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MijiaPermission {
    Enabled(bool),
    Scoped {
        #[serde(default)]
        read: bool,
        #[serde(default)]
        write: bool,
        #[serde(default)]
        scenes: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FilesPermission {
    Enabled(bool),
    Scoped {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        accept: Vec<String>,
        #[serde(default, rename = "maxBytes", skip_serializing_if = "Option::is_none")]
        max_bytes: Option<u64>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServicesPermission {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provide: Vec<String>,
    #[serde(default, rename = "use", skip_serializing_if = "Vec::is_empty")]
    pub consume: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionsSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<NetPermissions>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub crypto: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ble: Option<BlePermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hid: Option<HidPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<SerialPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<HardwarePermissions>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub telemetry: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub telemetry_service: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mijia: Option<MijiaPermission>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub storage: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<FilesPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<ServicesPermission>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub desktop_widgets: bool,
}

impl PermissionsSpec {
    pub fn capabilities(&self) -> Vec<CapabilityKey> {
        let mut caps = BTreeSet::new();
        if let Some(net) = &self.net {
            if net.public.as_ref().is_some_and(|p| !p.domains.is_empty()) {
                caps.insert(CapabilityKey::NetPublic);
            }
            if matches!(
                net.lan,
                Some(NetLanPermission::Enabled(true)) | Some(NetLanPermission::Scoped { .. })
            ) {
                caps.insert(CapabilityKey::NetLan);
            }
            if net.loopback.as_ref().is_some_and(|l| !l.ports.is_empty()) {
                caps.insert(CapabilityKey::NetLoopback);
            }
        }
        if self.crypto {
            caps.insert(CapabilityKey::Crypto);
        }
        if matches!(
            self.ble,
            Some(BlePermission::Enabled(true)) | Some(BlePermission::Scoped { .. })
        ) {
            caps.insert(CapabilityKey::Ble);
        }
        if matches!(
            self.hid,
            Some(HidPermission::Enabled(true)) | Some(HidPermission::Scoped { .. })
        ) {
            caps.insert(CapabilityKey::Hid);
        }
        if matches!(
            self.serial,
            Some(SerialPermission::Enabled(true)) | Some(SerialPermission::Scoped { .. })
        ) {
            caps.insert(CapabilityKey::Serial);
        }
        if let Some(hw) = &self.hardware {
            if hw.display {
                caps.insert(CapabilityKey::HardwareDisplay);
            }
            if hw.gpu {
                caps.insert(CapabilityKey::HardwareGpu);
            }
            if hw.fans {
                caps.insert(CapabilityKey::HardwareFans);
            }
            if hw.wmi {
                caps.insert(CapabilityKey::HardwareWmi);
            }
        }
        if self.telemetry {
            caps.insert(CapabilityKey::Telemetry);
        }
        if self.telemetry_service {
            caps.insert(CapabilityKey::TelemetryService);
        }
        if matches!(
            self.mijia,
            Some(MijiaPermission::Enabled(true))
                | Some(MijiaPermission::Scoped {
                    read: true,
                    ..
                })
                | Some(MijiaPermission::Scoped {
                    write: true,
                    ..
                })
                | Some(MijiaPermission::Scoped {
                    scenes: true,
                    ..
                })
        ) {
            caps.insert(CapabilityKey::Mijia);
        }
        if self.notify {
            caps.insert(CapabilityKey::Notify);
        }
        if self.storage {
            caps.insert(CapabilityKey::Storage);
        }
        if matches!(
            self.files,
            Some(FilesPermission::Enabled(true)) | Some(FilesPermission::Scoped { .. })
        ) {
            caps.insert(CapabilityKey::Files);
        }
        if self
            .services
            .as_ref()
            .is_some_and(|s| !s.provide.is_empty() || !s.consume.is_empty())
        {
            caps.insert(CapabilityKey::Services);
        }
        if self.desktop_widgets {
            caps.insert(CapabilityKey::DesktopWidgets);
        }
        caps.into_iter().collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SidecarElevation {
    #[default]
    User,
    Admin,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SidecarLibrary {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SidecarBinary {
    pub path: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub libraries: Vec<SidecarLibrary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum RuntimeSpec {
    Js {
        entry: String,
    },
    Sidecar {
        executable: BTreeMap<TargetPlatform, SidecarBinary>,
        #[serde(default)]
        elevation: SidecarElevation,
        #[serde(default, rename = "hardwareRecoveryHook")]
        hardware_recovery_hook: bool,
    },
}

impl RuntimeSpec {
    pub const fn capability(&self) -> CapabilityKey {
        match self {
            Self::Js { .. } => CapabilityKey::RuntimeJs,
            Self::Sidecar { .. } => CapabilityKey::RuntimeSidecar,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginManifestV3 {
    pub api_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub min_host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub platforms: Vec<PlatformSelector>,
    pub runtime: RuntimeSpec,
    #[serde(default)]
    pub permissions: PermissionsSpec,
    #[serde(default)]
    pub optional_permissions: PermissionsSpec,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedFilesPolicy {
    /// Empty means unrestricted extension list (`permissions.files: true` or wildcard).
    pub accept: Vec<String>,
    pub max_bytes: u64,
}

fn normalize_file_ext_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "*" || trimmed == "*.*" {
        return None;
    }
    let stripped = trimmed.trim_start_matches('*').trim_start_matches('.');
    if stripped.is_empty()
        || !stripped
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(stripped.to_owned())
}

/// Resolves the effective `permissions.files` / `optionalPermissions.files` policy from a manifest.
/// Returns `None` when the plugin did not declare `files` permission at all.
pub fn resolve_files_policy(
    manifest: &PluginManifestV3,
    hard_ceiling: u64,
) -> Option<ResolvedFilesPolicy> {
    let mut granted = false;
    let mut unrestricted_accept = false;
    let mut accept: Vec<String> = Vec::new();
    let mut max_bytes: Option<u64> = None;

    for spec in [
        manifest.permissions.files.as_ref(),
        manifest.optional_permissions.files.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        match spec {
            FilesPermission::Enabled(false) => {}
            FilesPermission::Enabled(true) => {
                granted = true;
                unrestricted_accept = true;
                max_bytes = Some(hard_ceiling);
            }
            FilesPermission::Scoped {
                accept: list,
                max_bytes: mb,
            } => {
                granted = true;
                let has_wildcard = list.is_empty()
                    || list
                        .iter()
                        .any(|item| matches!(item.trim(), "*" | "*.*"));
                if has_wildcard {
                    unrestricted_accept = true;
                } else {
                    for item in list {
                        if let Some(ext) = normalize_file_ext_token(item) {
                            if !accept.contains(&ext) {
                                accept.push(ext);
                            }
                        }
                    }
                }
                let eff = mb.filter(|&n| n > 0).unwrap_or(hard_ceiling).min(hard_ceiling);
                max_bytes = Some(match max_bytes {
                    Some(prev) => prev.max(eff),
                    None => eff,
                });
            }
        }
    }

    if !granted {
        return None;
    }
    Some(ResolvedFilesPolicy {
        accept: if unrestricted_accept {
            Vec::new()
        } else {
            accept
        },
        max_bytes: max_bytes.unwrap_or(hard_ceiling).min(hard_ceiling),
    })
}

/// Clamps a caller's `(accept, max_bytes)` file-picker request strictly inside the manifest's
/// `ResolvedFilesPolicy`. Rejects requests whose requested extensions have zero overlap with
/// the manifest's declared `accept` allowlist.
pub fn clamp_files_request(
    policy: &ResolvedFilesPolicy,
    req_accept: &[String],
    req_max_bytes: u64,
) -> Result<(Vec<String>, u64), &'static str> {
    let effective_max = if req_max_bytes == 0 {
        policy.max_bytes
    } else {
        req_max_bytes.min(policy.max_bytes)
    };
    if policy.accept.is_empty() {
        return Ok((req_accept.to_vec(), effective_max));
    }
    let req_is_wildcard = req_accept.is_empty()
        || req_accept
            .iter()
            .any(|item| matches!(item.trim(), "*" | "*.*"));
    if req_is_wildcard {
        let exts = policy.accept.iter().map(|e| format!(".{e}")).collect();
        return Ok((exts, effective_max));
    }
    let intersected: Vec<String> = req_accept
        .iter()
        .filter_map(|item| normalize_file_ext_token(item))
        .filter(|ext| policy.accept.iter().any(|allowed| allowed == ext))
        .map(|ext| format!(".{ext}"))
        .collect();
    if intersected.is_empty() {
        return Err("请求的文件扩展名不在插件 manifest.permissions.files.accept 白名单内。");
    }
    Ok((intersected, effective_max))
}

impl PluginManifestV3 {
    pub fn expanded_targets(&self) -> BTreeSet<TargetPlatform> {
        let mut set = BTreeSet::new();
        for selector in &self.platforms {
            for target in selector.expand_targets() {
                set.insert(*target);
            }
        }
        set
    }

    pub fn required_capabilities(&self) -> Vec<CapabilityKey> {
        let mut caps: BTreeSet<CapabilityKey> = self.permissions.capabilities().into_iter().collect();
        caps.insert(self.runtime.capability());
        caps.into_iter().collect()
    }

    pub fn optional_capabilities(&self) -> Vec<CapabilityKey> {
        self.optional_permissions.capabilities()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManifestValidationError {
    pub code: String,
    pub field: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlatformCompatibilityReport {
    pub current_platform: TargetPlatform,
    pub current_package_kind: PackageKind,
    pub active_capabilities: Vec<CapabilityKey>,
    pub unavailable_optional_capabilities: Vec<CapabilityKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<CapabilityCompatibilityHint>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlatformCompatibilityError {
    pub code: String,
    pub current_platform: TargetPlatform,
    pub current_package_kind: PackageKind,
    pub supported_platforms: Vec<PlatformSelector>,
    pub missing_capabilities: Vec<CapabilityKey>,
    pub missing_sidecar_target: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host_too_old: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_host: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<CapabilityCompatibilityHint>,
}

/// Formats a list of platform selectors into natural Chinese text for Gate 1–3 prompts,
/// e.g. `"Windows (x64 / ARM64)"` or `"macOS (Intel / Apple Silicon)"`.
pub fn format_platforms_zh(platforms: &[PlatformSelector]) -> String {
    let mut targets = BTreeSet::new();
    for selector in platforms {
        for target in selector.expand_targets() {
            targets.insert(*target);
        }
    }
    let mut groups = Vec::new();
    let win_x64 = targets.contains(&TargetPlatform::WindowsX64);
    let win_arm = targets.contains(&TargetPlatform::WindowsArm64);
    match (win_x64, win_arm) {
        (true, true) => groups.push("Windows (x64 / ARM64)"),
        (true, false) => groups.push("Windows (x64)"),
        (false, true) => groups.push("Windows (ARM64)"),
        (false, false) => {}
    }
    let mac_x64 = targets.contains(&TargetPlatform::MacosX64);
    let mac_arm = targets.contains(&TargetPlatform::MacosArm64);
    match (mac_x64, mac_arm) {
        (true, true) => groups.push("macOS (Intel / Apple Silicon)"),
        (true, false) => groups.push("macOS (Intel)"),
        (false, true) => groups.push("macOS (Apple Silicon)"),
        (false, false) => {}
    }
    let lin_x64 = targets.contains(&TargetPlatform::LinuxX64);
    let lin_arm = targets.contains(&TargetPlatform::LinuxArm64);
    match (lin_x64, lin_arm) {
        (true, true) => groups.push("Linux (x64 / ARM64)"),
        (true, false) => groups.push("Linux (x64)"),
        (false, true) => groups.push("Linux (ARM64)"),
        (false, false) => {}
    }
    if groups.is_empty() {
        "未声明兼容平台".into()
    } else {
        groups.join(" / ")
    }
}

impl PlatformCompatibilityError {
    /// Human-readable Chinese reason shared by Store (Gate 1), Import/Update (Gate 2), and Migration (Gate 3).
    pub fn explain_zh(&self) -> String {
        if let Some(hint) = self
            .hints
            .iter()
            .find(|h| h.severity == CapabilityHintSeverity::Error)
        {
            return hint.message.clone();
        }
        let platform_hit = self
            .supported_platforms
            .iter()
            .any(|p| p.matches(self.current_platform));
        if !platform_hit {
            return format!("仅支持 {}", format_platforms_zh(&self.supported_platforms));
        }
        if !self.missing_capabilities.is_empty() {
            let names: Vec<&'static str> = self
                .missing_capabilities
                .iter()
                .map(|cap| cap.label_zh())
                .collect();
            return format!("当前系统暂不支持该插件必需的能力：{}", names.join("、"));
        }
        if self.missing_sidecar_target {
            return format!(
                "当前平台（{}）缺少对应的原生可执行程序",
                self.current_platform.as_str()
            );
        }
        if self.host_too_old {
            return format!(
                "当前客户端版本过低，该插件要求宿主版本 >= {}",
                self.min_host.as_deref().unwrap_or("未知")
            );
        }
        format!(
            "当前平台（{}）暂不支持该插件",
            self.current_platform.as_str()
        )
    }
}

pub fn is_valid_plugin_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (2..=64).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

pub fn parse_semver(version: &str) -> Option<SemVer> {
    let core = version.split('+').next()?;
    let (main, pre) = match core.split_once('-') {
        Some((m, p)) => (m, Some(p)),
        None => (core, None),
    };
    let mut parts = main.split('.');
    let major_s = parts.next()?;
    let minor_s = parts.next()?;
    let patch_s = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let valid_num = |s: &str| {
        !s.is_empty()
            && s.bytes().all(|b| b.is_ascii_digit())
            && (s.len() == 1 || !s.starts_with('0'))
    };
    if !valid_num(major_s) || !valid_num(minor_s) || !valid_num(patch_s) {
        return None;
    }
    if let Some(pre) = pre {
        if pre.is_empty()
            || !pre.split('.').all(|id| {
                !id.is_empty()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return None;
        }
    }
    Some(SemVer {
        major: major_s.parse().ok()?,
        minor: minor_s.parse().ok()?,
        patch: patch_s.parse().ok()?,
        pre: pre.map(str::to_owned),
    })
}

pub fn compare_semver(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    let a = parse_semver(a)?;
    let b = parse_semver(b)?;
    let core = (a.major, a.minor, a.patch).cmp(&(b.major, b.minor, b.patch));
    if core != Ordering::Equal {
        return Some(core);
    }
    match (a.pre.as_deref(), b.pre.as_deref()) {
        (None, None) => Some(Ordering::Equal),
        (None, Some(_)) => Some(Ordering::Greater),
        (Some(_), None) => Some(Ordering::Less),
        (Some(ap), Some(bp)) => {
            let mut ai = ap.split('.');
            let mut bi = bp.split('.');
            loop {
                match (ai.next(), bi.next()) {
                    (None, None) => return Some(Ordering::Equal),
                    (None, Some(_)) => return Some(Ordering::Less),
                    (Some(_), None) => return Some(Ordering::Greater),
                    (Some(x), Some(y)) if x == y => continue,
                    (Some(x), Some(y)) => {
                        return Some(match (x.parse::<u64>(), y.parse::<u64>()) {
                            (Ok(xn), Ok(yn)) => xn.cmp(&yn),
                            (Ok(_), Err(_)) => Ordering::Less,
                            (Err(_), Ok(_)) => Ordering::Greater,
                            (Err(_), Err(_)) => x.cmp(y),
                        });
                    }
                }
            }
        }
    }
}

pub fn host_satisfies_min_version(host_version: &str, min_host: &str) -> bool {
    compare_semver(host_version, min_host)
        .is_some_and(|ord| ord != std::cmp::Ordering::Less)
}

pub fn is_valid_semver(version: &str) -> bool {
    parse_semver(version).is_some()
}

pub fn is_safe_relative_path(path: &str) -> bool {
    if path.is_empty()
        || path.len() > 240
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains('\\')
        || path.contains(':')
        || path.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return false;
    }
    path.split('/')
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

pub fn is_allowed_bitmap_asset_path(path: &str) -> bool {
    if !is_safe_relative_path(path) || !path.starts_with("assets/") {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    (lower.ends_with(".png") || lower.ends_with(".webp") || lower.ends_with(".jpg") || lower.ends_with(".jpeg"))
        && !lower.ends_with(".svg")
}

pub fn validate_manifest_structure(manifest: &PluginManifestV3) -> Result<(), ManifestValidationError> {
    let err = |code: &str, field: &str, message: &str| ManifestValidationError {
        code: code.into(),
        field: field.into(),
        message: message.into(),
    };
    if manifest.api_version != PLUGIN_API_VERSION {
        return Err(err(
            "pluginLegacyApi",
            "apiVersion",
            "Plugin API v3 requires apiVersion = 3.",
        ));
    }
    if !is_valid_plugin_id(&manifest.id) {
        return Err(err(
            "invalidManifest",
            "id",
            "Plugin id must match ^[a-z0-9][a-z0-9._-]{1,63}$.",
        ));
    }
    let name_len = manifest.name.trim().chars().count();
    if !(1..=80).contains(&name_len) {
        return Err(err(
            "invalidManifest",
            "name",
            "Plugin name must be 1..=80 characters.",
        ));
    }
    if !is_valid_semver(&manifest.version) {
        return Err(err(
            "invalidManifest",
            "version",
            "Plugin version must be valid SemVer.",
        ));
    }
    if !is_valid_semver(&manifest.min_host) {
        return Err(err(
            "invalidManifest",
            "minHost",
            "minHost must be valid SemVer.",
        ));
    }
    if let Some(icon) = &manifest.icon {
        if !is_allowed_bitmap_asset_path(icon) {
            return Err(err(
                "invalidManifest",
                "icon",
                "Plugin icon must be a safe relative .png/.webp/.jpg path under assets/ (SVG is forbidden).",
            ));
        }
    }
    if manifest.platforms.is_empty() {
        return Err(err(
            "invalidManifest",
            "platforms",
            "platforms is required and must contain at least one platform selector.",
        ));
    }
    let mut seen_platforms = BTreeSet::new();
    for p in &manifest.platforms {
        if !seen_platforms.insert(*p) {
            return Err(err(
                "invalidManifest",
                "platforms",
                "platforms must not contain duplicate selectors.",
            ));
        }
    }
    match &manifest.runtime {
        RuntimeSpec::Js { entry } => {
            if !is_safe_relative_path(entry)
                || !(entry.ends_with(".mjs") || entry.ends_with(".js"))
            {
                return Err(err(
                    "invalidManifest",
                    "runtime.entry",
                    "JS runtime entry must be a safe relative .mjs or .js ESM path.",
                ));
            }
        }
        RuntimeSpec::Sidecar { executable, .. } => {
            if executable.is_empty() {
                return Err(err(
                    "invalidManifest",
                    "runtime.executable",
                    "Sidecar runtime must declare at least one target executable.",
                ));
            }
            for (target, bin) in executable {
                if !is_safe_relative_path(&bin.path) {
                    return Err(err(
                        "invalidManifest",
                        &format!("runtime.executable.{}.path", target.as_str()),
                        "Sidecar executable path must be a safe relative path.",
                    ));
                }
                if !is_valid_sha256_hex(&bin.sha256) {
                    return Err(err(
                        "invalidManifest",
                        &format!("runtime.executable.{}.sha256", target.as_str()),
                        "Sidecar executable sha256 must be 64 lowercase hex characters.",
                    ));
                }
                for (idx, lib) in bin.libraries.iter().enumerate() {
                    if !is_safe_relative_path(&lib.path) || !is_valid_sha256_hex(&lib.sha256) {
                        return Err(err(
                            "invalidManifest",
                            &format!("runtime.executable.{}.libraries[{idx}]", target.as_str()),
                            "Sidecar library must specify a safe relative path and 64-hex sha256.",
                        ));
                    }
                }
            }
        }
    }
    validate_permissions_spec(&manifest.id, "permissions", &manifest.permissions)?;
    validate_permissions_spec(
        &manifest.id,
        "optionalPermissions",
        &manifest.optional_permissions,
    )?;
    Ok(())
}

fn validate_permissions_spec(
    plugin_id: &str,
    field_prefix: &str,
    spec: &PermissionsSpec,
) -> Result<(), ManifestValidationError> {
    if let Some(net) = &spec.net {
        if let Some(loopback) = &net.loopback {
            if loopback.ports.contains(&0) {
                return Err(ManifestValidationError {
                    code: "invalidManifest".into(),
                    field: format!("{field_prefix}.net.loopback.ports"),
                    message: "Loopback ports must be in 1..=65535.".into(),
                });
            }
        }
    }
    if let Some(services) = &spec.services {
        for name in &services.provide {
            if crate::plugin_v3::protocol::validate_service_name(plugin_id, name).is_err() {
                return Err(ManifestValidationError {
                    code: "INVALID_SERVICE_NAMESPACE".into(),
                    field: format!("{field_prefix}.services.provide"),
                    message: "Provided service name must start with '<pluginId>.' or 'standard.'."
                        .into(),
                });
            }
        }
    }
    Ok(())
}

/// Gate 4 static cross-platform consistency check (for `mijia-plugin-cli check` and package import).
/// Rejects manifests that claim support for platforms unable to satisfy their required `permissions`
/// or sidecar manifests missing any binary covered by `platforms`.
pub fn validate_manifest_cross_platform(
    manifest: &PluginManifestV3,
) -> Result<(), ManifestValidationError> {
    validate_manifest_structure(manifest)?;
    let required = manifest.required_capabilities();
    let targets = manifest.expanded_targets();
    for target in &targets {
        for &cap in &required {
            if !target_can_support_capability(*target, cap) {
                return Err(ManifestValidationError {
                    code: "pluginCrossPlatformConflict".into(),
                    field: "permissions".into(),
                    message: format!(
                        "Manifest declares platform '{}' but required capability '{:?}' is unsupported on that target; narrow `platforms` or move it to `optionalPermissions`.",
                        target.as_str(),
                        cap
                    ),
                });
            }
        }
        if let RuntimeSpec::Sidecar { executable, .. } = &manifest.runtime {
            if !executable.contains_key(target) {
                return Err(ManifestValidationError {
                    code: "missingSidecarTarget".into(),
                    field: "runtime.executable".into(),
                    message: format!(
                        "Sidecar manifest declares target '{}' in `platforms` without a matching entry in `runtime.executable`.",
                        target.as_str()
                    ),
                });
            }
        }
    }
    Ok(())
}

/// Shared install / import / link / update / migration gate (Gates 2 & 3).
pub fn check_platform_compatibility(
    manifest: &PluginManifestV3,
    host: &HostPlatform,
) -> Result<PlatformCompatibilityReport, PlatformCompatibilityError> {
    let platform_hit = manifest.platforms.iter().any(|s| s.matches(host.target));
    let required = manifest.required_capabilities();
    let mut missing_capabilities = Vec::new();
    let mut hints = Vec::new();
    let mut active_capabilities = Vec::new();

    for cap in required {
        if platform_supports_capability(host, cap) {
            active_capabilities.push(cap);
            if let Some(hint) = capability_hint(host, cap) {
                hints.push(hint);
            }
        } else {
            missing_capabilities.push(cap);
            if let Some(hint) = capability_hint(host, cap) {
                hints.push(hint);
            }
        }
    }

    let missing_sidecar_target = match &manifest.runtime {
        RuntimeSpec::Js { .. } => false,
        RuntimeSpec::Sidecar { executable, .. } => executable
            .get(&host.target)
            .is_none_or(|bin| !is_valid_sha256_hex(&bin.sha256) || !is_safe_relative_path(&bin.path)),
    };

    let host_too_old = !host_satisfies_min_version(&host.host_version, &manifest.min_host);

    if !platform_hit || !missing_capabilities.is_empty() || missing_sidecar_target || host_too_old {
        let code = if !platform_hit || !missing_capabilities.is_empty() || missing_sidecar_target {
            "pluginUnsupportedPlatform"
        } else {
            "pluginHostTooOld"
        };
        return Err(PlatformCompatibilityError {
            code: code.into(),
            current_platform: host.target,
            current_package_kind: host.package_kind,
            supported_platforms: manifest.platforms.clone(),
            missing_capabilities,
            missing_sidecar_target,
            host_too_old,
            min_host: host_too_old.then(|| manifest.min_host.clone()),
            hints,
        });
    }

    let mut unavailable_optional_capabilities = Vec::new();
    for cap in manifest.optional_capabilities() {
        if platform_supports_capability(host, cap) {
            if !active_capabilities.contains(&cap) {
                active_capabilities.push(cap);
            }
            if let Some(hint) = capability_hint(host, cap) {
                if !hints.iter().any(|h| h.code == hint.code) {
                    hints.push(hint);
                }
            }
        } else {
            unavailable_optional_capabilities.push(cap);
            if let Some(hint) = capability_hint(host, cap) {
                if !hints.iter().any(|h| h.code == hint.code) {
                    hints.push(hint);
                }
            }
        }
    }

    Ok(PlatformCompatibilityReport {
        current_platform: host.target,
        current_package_kind: host.package_kind,
        active_capabilities,
        unavailable_optional_capabilities,
        hints,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_js_manifest() -> PluginManifestV3 {
        PluginManifestV3 {
            api_version: 3,
            id: "demo.cooler".into(),
            name: "Demo Cooler".into(),
            version: "1.0.0".into(),
            description: None,
            author: None,
            homepage: None,
            license: Some("MIT".into()),
            min_host: "0.1.10".into(),
            icon: Some("assets/icon.png".into()),
            platforms: vec![PlatformSelector::Windows],
            runtime: RuntimeSpec::Js {
                entry: "dist/index.mjs".into(),
            },
            permissions: PermissionsSpec {
                ble: Some(BlePermission::Enabled(true)),
                telemetry: true,
                ..Default::default()
            },
            optional_permissions: PermissionsSpec {
                telemetry_service: true,
                ..Default::default()
            },
        }
    }

    #[test]
    fn hardware_display_belongs_to_l1_user_mode_never_l2_broker() {
        assert_eq!(
            CapabilityKey::HardwareDisplay.domain(),
            CapabilityDomain::L1UserMode
        );
        assert_eq!(
            CapabilityKey::HardwareGpu.domain(),
            CapabilityDomain::L2HardwareBroker
        );
        assert_eq!(
            CapabilityKey::HardwareFans.domain(),
            CapabilityDomain::L2HardwareBroker
        );
        assert_eq!(
            CapabilityKey::HardwareWmi.domain(),
            CapabilityDomain::L2HardwareBroker
        );
    }

    #[test]
    fn distinguishes_telemetry_vs_telemetry_service_on_windows_portable() {
        let win_portable =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let win_installer =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");
        let win_arm64 =
            HostPlatform::new(TargetPlatform::WindowsArm64, PackageKind::Installer, "0.1.10");

        // Required `telemetry` (basic) + optional `telemetryService`: allowed on Windows portable with info hint!
        let m_basic = sample_js_manifest();
        let ok_portable = check_platform_compatibility(&m_basic, &win_portable)
            .expect("basic telemetry must be allowed on Windows portable");
        assert!(ok_portable
            .active_capabilities
            .contains(&CapabilityKey::Telemetry));
        assert!(ok_portable
            .unavailable_optional_capabilities
            .contains(&CapabilityKey::TelemetryService));
        assert!(ok_portable
            .hints
            .iter()
            .any(|h| h.code == "windowsPortableBasicTelemetry"
                && h.severity == CapabilityHintSeverity::Info));
        assert!(ok_portable
            .hints
            .iter()
            .any(|h| h.code == "telemetryServiceRequiresWindowsInstaller"
                && h.severity == CapabilityHintSeverity::Error));

        // Required `telemetryService`: blocked on Windows portable, allowed on Windows x64 installer, blocked on ARM64.
        let mut m_service = sample_js_manifest();
        m_service.platforms = vec![PlatformSelector::WindowsX64];
        m_service.permissions.telemetry_service = true;
        m_service.optional_permissions.telemetry_service = false;

        let err_portable = check_platform_compatibility(&m_service, &win_portable)
            .expect_err("required telemetry.service must be blocked on Windows portable");
        assert_eq!(err_portable.code, "pluginUnsupportedPlatform");
        assert_eq!(
            err_portable.missing_capabilities,
            vec![CapabilityKey::TelemetryService]
        );
        assert!(err_portable
            .hints
            .iter()
            .any(|h| h.code == "telemetryServiceRequiresWindowsInstaller"));

        assert!(check_platform_compatibility(&m_service, &win_installer).is_ok());

        let mut m_arm = m_service.clone();
        m_arm.platforms = vec![PlatformSelector::Windows];
        let err_arm = check_platform_compatibility(&m_arm, &win_arm64)
            .expect_err("telemetry.service is unsupported on Windows ARM64");
        assert!(err_arm
            .hints
            .iter()
            .any(|h| h.code == "telemetryServiceUnsupportedOnArm64"));
    }

    #[test]
    fn cross_platform_gate_rejects_fake_cross_platform_and_missing_sidecar_targets() {
        let mut fake = sample_js_manifest();
        fake.platforms = vec![PlatformSelector::Windows, PlatformSelector::Macos];
        let err = validate_manifest_cross_platform(&fake)
            .expect_err("macos cannot satisfy required BLE");
        assert_eq!(err.code, "pluginCrossPlatformConflict");

        let mut sidecar = sample_js_manifest();
        sidecar.permissions = PermissionsSpec::default();
        sidecar.optional_permissions = PermissionsSpec::default();
        sidecar.platforms = vec![PlatformSelector::Windows];
        let mut bins = BTreeMap::new();
        bins.insert(
            TargetPlatform::WindowsX64,
            SidecarBinary {
                path: "bin/helper-x64.exe".into(),
                sha256: "a".repeat(64),
                libraries: Vec::new(),
            },
        );
        sidecar.runtime = RuntimeSpec::Sidecar {
            executable: bins,
            elevation: SidecarElevation::User,
            hardware_recovery_hook: true,
        };
        let err = validate_manifest_cross_platform(&sidecar)
            .expect_err("windows selector requires both x64 and arm64 sidecar binaries");
        assert_eq!(err.code, "missingSidecarTarget");
    }

    #[test]
    fn rejects_svg_icon_and_bad_service_namespace() {
        let mut m = sample_js_manifest();
        m.icon = Some("assets/icon.svg".into());
        assert!(validate_manifest_structure(&m).is_err());

        let mut m2 = sample_js_manifest();
        m2.permissions.services = Some(ServicesPermission {
            provide: vec!["other.lighting".into()],
            consume: vec![],
        });
        let err = validate_manifest_structure(&m2).unwrap_err();
        assert_eq!(err.code, "INVALID_SERVICE_NAMESPACE");

        // Optional permissions must enforce symmetric loopback port & service namespace rules.
        let mut m3 = sample_js_manifest();
        m3.optional_permissions.net = Some(NetPermissions {
            loopback: Some(NetLoopbackPermission { ports: vec![0] }),
            ..Default::default()
        });
        assert_eq!(
            validate_manifest_structure(&m3).unwrap_err().field,
            "optionalPermissions.net.loopback.ports"
        );
        let mut m4 = sample_js_manifest();
        m4.optional_permissions.services = Some(ServicesPermission {
            provide: vec!["spoofed.svc".into()],
            consume: vec![],
        });
        assert_eq!(
            validate_manifest_structure(&m4).unwrap_err().code,
            "INVALID_SERVICE_NAMESPACE"
        );

        // Host version < minHost must be rejected with `pluginHostTooOld`.
        let old_host =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.9");
        let err = check_platform_compatibility(&sample_js_manifest(), &old_host).unwrap_err();
        assert_eq!(err.code, "pluginHostTooOld");
        assert!(err.host_too_old);
        assert_eq!(err.min_host.as_deref(), Some("0.1.10"));
    }

    #[test]
    fn telemetry_capability_is_windows_only_and_files_policy_clamps_requests() {
        let mac = HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10");
        let linux = HostPlatform::new(TargetPlatform::LinuxX64, PackageKind::Deb, "0.1.10");
        let win = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");

        assert!(platform_supports_capability(&win, CapabilityKey::Telemetry));
        assert!(!platform_supports_capability(&mac, CapabilityKey::Telemetry));
        assert!(!platform_supports_capability(&linux, CapabilityKey::Telemetry));

        // Fake cross-platform manifest declaring macOS + required telemetry MUST fail Gate 4!
        let mut fake = sample_js_manifest();
        fake.permissions.ble = None;
        fake.permissions.telemetry = true;
        fake.platforms = vec![PlatformSelector::Windows, PlatformSelector::Macos];
        assert_eq!(
            validate_manifest_cross_platform(&fake).unwrap_err().code,
            "pluginCrossPlatformConflict"
        );

        // `resolve_files_policy` returns None when undeclared, and clamps accept/maxBytes when scoped.
        let mut m = sample_js_manifest();
        assert!(resolve_files_policy(&m, 64 * 1024 * 1024).is_none());
        m.permissions.files = Some(FilesPermission::Scoped {
            accept: vec![".png".into(), ".jpg".into()],
            max_bytes: Some(2 * 1024 * 1024),
        });
        let policy = resolve_files_policy(&m, 64 * 1024 * 1024).unwrap();
        assert_eq!(policy.max_bytes, 2 * 1024 * 1024);

        let (exts, max_b) =
            clamp_files_request(&policy, &[".png".into(), ".exe".into()], 10 * 1024 * 1024).unwrap();
        assert_eq!(exts, vec![".png".to_owned()]);
        assert_eq!(max_b, 2 * 1024 * 1024);

        assert!(clamp_files_request(&policy, &[".exe".into()], 1024).is_err());
    }
}
