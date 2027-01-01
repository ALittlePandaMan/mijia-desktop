use crate::gpu::{Control, GpuDevice, GpuFanControl, Pci};
use serde::{Deserialize, Serialize};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

const MAX_FRAME: usize = 8192;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Target {
    Power {
        device: GpuDevice,
        control: Control,
    },
    Fan {
        device: GpuDevice,
        fan: u8,
        control: GpuFanControl,
    },
    Wmi {
        channel: String,
    },
}

impl Target {
    pub fn device(&self) -> Option<&GpuDevice> {
        match self {
            Self::Power { device, .. } | Self::Fan { device, .. } => Some(device),
            Self::Wmi { .. } => None,
        }
    }

    pub fn valid(&self) -> bool {
        self.device().is_none_or(GpuDevice::valid)
            && match self {
                Self::Power { device, control } => device.vendor == control.vendor(),
                Self::Fan { fan, .. } => *fan <= 15,
                Self::Wmi { channel } => crate::types::identifier(channel),
            }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fan {
    pub device: GpuDevice,
    pub fan: u8,
}

impl Fan {
    pub fn name(&self) -> String {
        use crate::gpu::GpuVendor;
        let Pci {
            domain,
            bus,
            device,
            function,
        } = self.device.pci;
        let vendor = match self.device.vendor {
            GpuVendor::Nvidia => "nvidia",
            GpuVendor::Amd => "amd",
            GpuVendor::Any => "invalid",
        };
        format!(
            r"Local\MijiaGpuFan.{vendor}.{domain}.{bus}.{device}.{function}.{}",
            self.fan
        )
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Recovery {
    Arm { fan: Fan },
    Restore { fan: Fan },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub sequence: u32,
    pub target: Target,
    pub value: serde_json::Value,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Grant {
    pub digest: String,
    pub model: String,
    pub targets: Vec<Target>,
}

pub async fn read_package(wire: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let length = wire.read_u32_le().await? as usize;
    if !(1..=crate::types::MAX_ZIP).contains(&length) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length];
    wire.read_exact(&mut bytes).await?;
    Ok(bytes)
}

pub async fn write_package(wire: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> io::Result<()> {
    if !(1..=crate::types::MAX_ZIP).contains(&bytes.len()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    wire.write_u32_le(bytes.len() as u32).await?;
    wire.write_all(bytes).await
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub sequence: u32,
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

pub fn pipe_name(id: Uuid) -> String {
    format!(r"\\.\pipe\mijia-hardware-{id}")
}

pub async fn read<T: serde::de::DeserializeOwned>(
    wire: &mut (impl AsyncRead + Unpin),
) -> io::Result<T> {
    let length = wire.read_u32_le().await? as usize;
    if !(1..=MAX_FRAME).contains(&length) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut frame = vec![0; length];
    wire.read_exact(&mut frame).await?;
    serde_json::from_slice(&frame).map_err(io::Error::other)
}

pub async fn write<T: Serialize>(
    wire: &mut (impl AsyncWrite + Unpin),
    value: &T,
) -> io::Result<()> {
    let frame = serde_json::to_vec(value).map_err(io::Error::other)?;
    if frame.len() > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    wire.write_u32_le(frame.len() as u32).await?;
    wire.write_all(&frame).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn broker_frame_is_bounded_and_denies_unexpected_command_fields() {
        let (mut outgoing, mut incoming) = tokio::io::duplex(MAX_FRAME);
        outgoing.write_u32_le((MAX_FRAME + 1) as u32).await.unwrap();
        assert_eq!(
            read::<Request>(&mut incoming).await.err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        let arbitrary = json!({"sequence":1,"operation":"ioctl","value":2});
        write(&mut outgoing, &arbitrary).await.unwrap();
        assert!(read::<Request>(&mut incoming).await.is_err());
        let wrong_unit = json!({"sequence":1,"target":{"pci":{"bus":1,"device":0,"function":0},"control":"powerLimitPercent"},"value":2});
        write(&mut outgoing, &wrong_unit).await.unwrap();
        assert!(read::<Request>(&mut incoming).await.is_err());
    }
}

/// Plugin API v3 incremental broker & watchdog contracts.
///
/// Strictly additive: all existing v2 types and wire helpers above remain unchanged
/// until Phase 2.5 v2 retirement.
///
/// Ownership boundary (ADR-05):
/// - L1 `hardware.display` (refresh rate / DDC-CI) stays in the main user-mode process
///   and MUST NEVER be modeled as an L2 broker target here.
pub mod v3 {
    use crate::gpu::{Control, GpuDevice, GpuFanControl};
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    pub const PROTOCOL_VERSION_V3: u32 = 3;
    pub const SERVICE_PIPE_NAME_V3: &str = r"\\.\pipe\io.mijiadesktop.hardware.v3";
    pub const BUS_MUTEX_TIMEOUT_MS: u32 = 250;
    pub const WATCHDOG_GRACEFUL_EXIT_TIMEOUT_MS: u64 = 2000;
    pub const PLUGIN_LEASE_HEARTBEAT_TIMEOUT_MS: u64 = 5000;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum BrokerMode {
        Service,
        Session,
        InteractiveWorker,
    }

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct BrokerHandshakeV3 {
        pub protocol_version: u32,
        pub mode: BrokerMode,
        pub client_pid: u32,
        pub client_session_id: u32,
        pub client_sha256: String,
        pub plugin_id: String,
    }

    impl BrokerHandshakeV3 {
        pub fn validate(&self) -> Result<(), BrokerErrorCodeV3> {
            if self.protocol_version != PROTOCOL_VERSION_V3 || self.client_pid == 0 {
                return Err(BrokerErrorCodeV3::InvalidTarget);
            }
            if self.mode == BrokerMode::Service && self.client_session_id == 0 {
                return Err(BrokerErrorCodeV3::SessionNotInteractive);
            }
            let valid_sha = self.client_sha256.len() == 64
                && self
                    .client_sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            if !valid_sha {
                return Err(BrokerErrorCodeV3::DigestMismatch);
            }
            let valid_plugin = (2..=64).contains(&self.plugin_id.len())
                && self.plugin_id.bytes().all(|b| {
                    b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || matches!(b, b'.' | b'_' | b'-')
                });
            if !valid_plugin {
                return Err(BrokerErrorCodeV3::InvalidTarget);
            }
            Ok(())
        }
    }

    /// Ecosystem-standard PC hardware global bus mutexes (HWiNFO64 / FanControl / LHM / OpenRGB).
    /// Multi-lock acquisitions MUST follow strict ascending `lock_order()` (`1 -> 2 -> 3 -> 4`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum GlobalBusMutex {
        Pci = 1,
        Isa = 2,
        Ec = 3,
        Smbus = 4,
    }

    impl GlobalBusMutex {
        pub const fn win32_name(self) -> &'static str {
            match self {
                Self::Pci => r"Global\Access_PCI",
                Self::Isa => r"Global\Access_ISA",
                Self::Ec => r"Global\Access_EC",
                Self::Smbus => r"Global\Access_SMBUS.HTP.Method",
            }
        }

        pub const fn lock_order(self) -> u8 {
            self as u8
        }

        pub fn validate_lock_order(sequence: &[Self]) -> bool {
            sequence
                .windows(2)
                .all(|pair| pair[0].lock_order() < pair[1].lock_order())
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum HardwareBusKind {
        Gpu,
        MotherboardPwm,
        Wmi,
        Ec,
        Smbus,
    }

    #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct HardwareLeaseKey {
        pub plugin_id: String,
        pub bus: HardwareBusKind,
        /// Immutable physical identifier (e.g., `pci:0000:01:00.0:fan:0`), never a logical index.
        pub physical_id: String,
    }

    impl HardwareLeaseKey {
        pub fn valid(&self) -> bool {
            !self.plugin_id.is_empty()
                && self.plugin_id.len() <= 64
                && self.physical_id.len() >= 4
                && self.physical_id.len() <= 160
                && !self.physical_id.bytes().all(|b| b.is_ascii_digit())
                && self
                    .physical_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'-' | b'_' | b'/'))
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
    pub enum HardwareTargetV3 {
        GpuPower {
            device: GpuDevice,
            control: Control,
        },
        GpuTempLimit {
            device: GpuDevice,
        },
        GpuFan {
            device: GpuDevice,
            fan: u8,
            control: GpuFanControl,
        },
        MotherboardPwm {
            #[serde(rename = "chipId")]
            chip_id: String,
            channel: u8,
        },
        WmiChannel {
            namespace: String,
            channel: String,
        },
    }

    impl HardwareTargetV3 {
        pub fn valid(&self) -> bool {
            match self {
                Self::GpuPower { device, control } => {
                    device.valid() && device.vendor == control.vendor()
                }
                Self::GpuTempLimit { device } => device.valid(),
                Self::GpuFan { device, fan, .. } => device.valid() && *fan <= 15,
                Self::MotherboardPwm { chip_id, channel } => {
                    !chip_id.is_empty() && chip_id.len() <= 64 && *channel <= 31
                }
                Self::WmiChannel { namespace, channel } => {
                    !namespace.is_empty()
                        && namespace.len() <= 128
                        && crate::types::identifier(channel)
                }
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
    pub enum HardwareRestoreAction {
        RestoreGpuFanAuto {
            device: GpuDevice,
            fan: u8,
        },
        RestoreGpuPowerDefault {
            device: GpuDevice,
        },
        RestoreGpuTempDefault {
            device: GpuDevice,
        },
        RestoreMotherboardPwmAuto {
            #[serde(rename = "chipId")]
            chip_id: String,
            channel: u8,
        },
        RestoreWmiDefault {
            namespace: String,
            channel: String,
            #[serde(rename = "defaultValue")]
            default_value: Value,
        },
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct HardwareRestorePlan {
        pub lease: HardwareLeaseKey,
        pub power_epoch: u64,
        pub actions: Vec<HardwareRestoreAction>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum RestoreTriggerReason {
        PluginUnloaded,
        LeaseHeartbeatTimeout,
        BrokerProcessExited,
        SensorReadFailed,
        EmergencyThermal,
        PowerSuspendOrShutdown,
        TopologyChanged,
        GracefulShutdown,
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
    pub enum WatchdogCommandV3 {
        Arm {
            plan: HardwareRestorePlan,
        },
        UpdatePlan {
            plan: HardwareRestorePlan,
        },
        Heartbeat {
            lease: HardwareLeaseKey,
            #[serde(rename = "powerEpoch")]
            power_epoch: u64,
        },
        RestoreFan {
            lease: HardwareLeaseKey,
            fan: u8,
        },
        RestoreNow {
            lease: HardwareLeaseKey,
            reason: RestoreTriggerReason,
        },
        /// Explicit graceful-shutdown handshake so Watchdog exits cleanly and releases
        /// `mijia-hardware-broker.exe` file handles before NSIS upgrades.
        DisarmAndExit {
            reason: String,
        },
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub enum BrokerErrorCodeV3 {
        #[serde(rename = "BUS_CONTENTION")]
        BusContention,
        #[serde(rename = "SESSION_NOT_INTERACTIVE")]
        SessionNotInteractive,
        #[serde(rename = "DIGEST_MISMATCH")]
        DigestMismatch,
        #[serde(rename = "OUT_OF_BOUNDS")]
        OutOfBounds,
        #[serde(rename = "LEASE_CONFLICT")]
        LeaseConflict,
        #[serde(rename = "DRIVER_UNAVAILABLE")]
        DriverUnavailable,
        #[serde(rename = "POWER_SUSPENDED")]
        PowerSuspended,
        #[serde(rename = "INVALID_TARGET")]
        InvalidTarget,
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct BrokerRequestV3 {
        pub sequence: u32,
        pub lease: HardwareLeaseKey,
        pub power_epoch: u64,
        pub target: HardwareTargetV3,
        pub value: Value,
    }

    /// Control-plane and write commands exchanged over the authenticated v3 Named Pipe.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
    pub enum BrokerCommandV3 {
        Write {
            request: BrokerRequestV3,
        },
        Heartbeat {
            sequence: u32,
            lease: HardwareLeaseKey,
            #[serde(rename = "powerEpoch")]
            power_epoch: u64,
        },
        ReleaseLease {
            sequence: u32,
            lease: HardwareLeaseKey,
        },
        ReleasePlugin {
            sequence: u32,
            #[serde(rename = "pluginId")]
            plugin_id: String,
        },
        Shutdown {
            sequence: u32,
            reason: String,
        },
    }

    impl BrokerCommandV3 {
        pub fn sequence(&self) -> u32 {
            match self {
                Self::Write { request } => request.sequence,
                Self::Heartbeat { sequence, .. }
                | Self::ReleaseLease { sequence, .. }
                | Self::ReleasePlugin { sequence, .. }
                | Self::Shutdown { sequence, .. } => *sequence,
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct BrokerReplyV3 {
        pub sequence: u32,
        pub accepted: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub value: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub error_code: Option<BrokerErrorCodeV3>,
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::gpu::{GpuVendor, Pci};
        use crate::protocol::{read, write, MAX_FRAME};
        use serde_json::json;

        fn sample_gpu() -> GpuDevice {
            GpuDevice {
                vendor: GpuVendor::Nvidia,
                pci: Pci {
                    domain: 0,
                    bus: 1,
                    device: 0,
                    function: 0,
                },
                instance: "GPU-mock-0000".into(),
            }
        }

        #[test]
        fn handshake_rejects_session_zero_and_bad_digest() {
            let valid = BrokerHandshakeV3 {
                protocol_version: 3,
                mode: BrokerMode::Service,
                client_pid: 4242,
                client_session_id: 1,
                client_sha256: "a".repeat(64),
                plugin_id: "pc.gpu-control".into(),
            };
            assert!(valid.validate().is_ok());

            let session0 = BrokerHandshakeV3 {
                client_session_id: 0,
                ..valid.clone()
            };
            assert_eq!(
                session0.validate(),
                Err(BrokerErrorCodeV3::SessionNotInteractive)
            );

            let bad_sha = BrokerHandshakeV3 {
                client_sha256: "not-hex".into(),
                ..valid
            };
            assert_eq!(bad_sha.validate(), Err(BrokerErrorCodeV3::DigestMismatch));
        }

        #[test]
        fn global_bus_mutex_names_and_strict_lock_order() {
            assert_eq!(GlobalBusMutex::Pci.win32_name(), r"Global\Access_PCI");
            assert_eq!(GlobalBusMutex::Isa.win32_name(), r"Global\Access_ISA");
            assert_eq!(GlobalBusMutex::Ec.win32_name(), r"Global\Access_EC");
            assert_eq!(
                GlobalBusMutex::Smbus.win32_name(),
                r"Global\Access_SMBUS.HTP.Method"
            );
            assert!(GlobalBusMutex::validate_lock_order(&[
                GlobalBusMutex::Pci,
                GlobalBusMutex::Isa,
                GlobalBusMutex::Ec,
                GlobalBusMutex::Smbus,
            ]));
            assert!(!GlobalBusMutex::validate_lock_order(&[
                GlobalBusMutex::Smbus,
                GlobalBusMutex::Pci,
            ]));
            assert!(!GlobalBusMutex::validate_lock_order(&[
                GlobalBusMutex::Ec,
                GlobalBusMutex::Ec,
            ]));
        }

        #[tokio::test]
        async fn watchdog_v3_wire_supports_disarm_and_exit_and_rejects_display_target() {
            let lease = HardwareLeaseKey {
                plugin_id: "pc.gpu-control".into(),
                bus: HardwareBusKind::Gpu,
                physical_id: "pci:0000:01:00.0:fan:0".into(),
            };
            assert!(lease.valid());
            assert!(!HardwareLeaseKey {
                physical_id: "0".into(),
                ..lease.clone()
            }
            .valid());

            let plan = HardwareRestorePlan {
                lease: lease.clone(),
                power_epoch: 1,
                actions: vec![HardwareRestoreAction::RestoreGpuFanAuto {
                    device: sample_gpu(),
                    fan: 0,
                }],
            };
            let arm = WatchdogCommandV3::Arm { plan };
            let disarm = WatchdogCommandV3::DisarmAndExit {
                reason: "nsisPreinstall".into(),
            };

            let (mut tx, mut rx) = tokio::io::duplex(MAX_FRAME);
            write(&mut tx, &arm).await.unwrap();
            let got_arm: WatchdogCommandV3 = read(&mut rx).await.unwrap();
            assert_eq!(got_arm, arm);

            write(&mut tx, &disarm).await.unwrap();
            let got_disarm: WatchdogCommandV3 = read(&mut rx).await.unwrap();
            assert_eq!(got_disarm, disarm);

            // L1 display must NOT be accepted as an L2 HardwareTargetV3.
            let display_target = json!({ "kind": "display", "rate": 144 });
            assert!(serde_json::from_value::<HardwareTargetV3>(display_target).is_err());

            // BUS_CONTENTION wire representation matches protocol.rs.
            let reply = BrokerReplyV3 {
                sequence: 9,
                accepted: false,
                value: None,
                error_code: Some(BrokerErrorCodeV3::BusContention),
            };
            let encoded = serde_json::to_value(&reply).unwrap();
            assert_eq!(encoded["errorCode"], json!("BUS_CONTENTION"));

            // BrokerCommandV3 wire roundtrip for Write, Heartbeat, ReleaseLease, ReleasePlugin, Shutdown.
            let commands = vec![
                BrokerCommandV3::Write {
                    request: BrokerRequestV3 {
                        sequence: 1,
                        lease: lease.clone(),
                        power_epoch: 0,
                        target: HardwareTargetV3::GpuFan {
                            device: sample_gpu(),
                            fan: 0,
                            control: GpuFanControl::FanTargetPercent,
                        },
                        value: json!(65),
                    },
                },
                BrokerCommandV3::Heartbeat {
                    sequence: 2,
                    lease: lease.clone(),
                    power_epoch: 0,
                },
                BrokerCommandV3::ReleaseLease {
                    sequence: 3,
                    lease: lease.clone(),
                },
                BrokerCommandV3::ReleasePlugin {
                    sequence: 4,
                    plugin_id: "pc.gpu-control".into(),
                },
                BrokerCommandV3::Shutdown {
                    sequence: 5,
                    reason: "appExit".into(),
                },
            ];
            for cmd in commands {
                write(&mut tx, &cmd).await.unwrap();
                let decoded: BrokerCommandV3 = read(&mut rx).await.unwrap();
                assert_eq!(decoded, cmd);
            }
        }
    }
}
