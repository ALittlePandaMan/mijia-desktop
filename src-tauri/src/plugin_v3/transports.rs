//! Shared low-level transport primitives for Plugin API v3.
//!
//! All automated tests MUST use offline mock implementations and never write to real hardware.
#[cfg(any(feature = "desktop", test))]
use crate::error::AppError;
use crate::error::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlePeripheralInfo {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
    pub low_energy: bool,
    pub paired: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HidDeviceSummary {
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub product_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialPortSummary {
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayRefreshSnapshot {
    pub current_hz: u32,
    pub rates_hz: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayBrightnessInfo {
    pub current: u32,
    pub min: u32,
    pub max: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayInputSourceInfo {
    pub current: u32,
    pub supported: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayMonitorInfo {
    pub id: String,
    pub name: String,
    pub primary: bool,
    pub supports_brightness: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<DisplayBrightnessInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_source: Option<DisplayInputSourceInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryReading {
    pub metric: String,
    pub value: i32,
    pub source: String,
}

pub trait BleTransport: Send + Sync {
    fn enumerate(
        &self,
        cancel: &CancellationToken,
        discover_unpaired: bool,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<BlePeripheralInfo>> + Send + '_>>;
}

pub trait HidTransport: Send + Sync {
    fn enumerate(&self) -> Result<Vec<HidDeviceSummary>>;
}

pub trait SerialTransport: Send + Sync {
    fn enumerate(
        &self,
        pairs: Option<BTreeSet<(u16, u16)>>,
        cancel: &CancellationToken,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<SerialPortSummary>> + Send + '_>>;
}

/// L1 main-process user-mode display refresh-rate transport (ADR-05: never L2 broker / Session 0).
pub trait DisplayTransport: Send + Sync {
    fn read_refresh_rates(&self) -> Result<DisplayRefreshSnapshot>;
    fn set_refresh_rate(&self, hz: u32) -> Result<()>;
}

pub trait TelemetryTransport: Send + Sync {
    fn snapshot(&self, metrics: &[&str]) -> BTreeMap<String, TelemetryReading>;
    fn host_info(&self, key: &str) -> Option<String>;
}

/// Native transport facade delegating to the shared low-level primitives in `crate::plugin_v3::native_io`.
#[cfg(feature = "desktop")]
#[derive(Default)]
pub struct NativeTransports;

#[cfg(feature = "desktop")]
impl BleTransport for NativeTransports {
    fn enumerate(
        &self,
        cancel: &CancellationToken,
        discover_unpaired: bool,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<BlePeripheralInfo>> + Send + '_>>
    {
        let cancel = cancel.clone();
        Box::pin(async move {
            crate::plugin_v3::native_io::ble_enumerate(&cancel, discover_unpaired).await
        })
    }
}

#[cfg(feature = "desktop")]
impl HidTransport for NativeTransports {
    fn enumerate(&self) -> Result<Vec<HidDeviceSummary>> {
        crate::plugin_v3::native_io::hid_enumerate()
    }
}

#[cfg(feature = "desktop")]
impl SerialTransport for NativeTransports {
    fn enumerate(
        &self,
        pairs: Option<BTreeSet<(u16, u16)>>,
        cancel: &CancellationToken,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<SerialPortSummary>> + Send + '_>>
    {
        let cancel = cancel.clone();
        Box::pin(async move {
            crate::plugin_v3::native_io::serial_enumerate(pairs, &cancel).await
        })
    }
}

#[cfg(feature = "desktop")]
impl DisplayTransport for NativeTransports {
    fn read_refresh_rates(&self) -> Result<DisplayRefreshSnapshot> {
        let value = crate::plugin_v3::native_io::read_display_rates()?;
        let current_hz = value["current"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| AppError::invalid("无效的显示器刷新率响应。"))?;
        let rates_hz = value["rates"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                    .collect()
            })
            .unwrap_or_default();
        Ok(DisplayRefreshSnapshot {
            current_hz,
            rates_hz,
        })
    }

    fn set_refresh_rate(&self, hz: u32) -> Result<()> {
        let snapshot = self.read_refresh_rates()?;
        if !snapshot.rates_hz.contains(&hz) {
            return Err(AppError::new(
                "pluginSystemDenied",
                "目标显示器刷新率不在支持列表中。",
                false,
            ));
        }
        let rate = i32::try_from(hz).map_err(|_| AppError::invalid("无效的刷新率值。"))?;
        crate::plugin_v3::native_io::set_display_rate(rate).map(|_| ())
    }
}

#[cfg(feature = "desktop")]
impl TelemetryTransport for NativeTransports {
    fn snapshot(&self, metrics: &[&str]) -> BTreeMap<String, TelemetryReading> {
        crate::plugin_v3::native_io::telemetry_snapshot(metrics)
    }

    fn host_info(&self, key: &str) -> Option<String> {
        crate::plugin_v3::native_io::telemetry_host_info(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct MockTransports {
        ble_devices: Vec<BlePeripheralInfo>,
        hid_devices: Vec<HidDeviceSummary>,
        serial_ports: Vec<SerialPortSummary>,
        display: Mutex<DisplayRefreshSnapshot>,
        telemetry: BTreeMap<String, TelemetryReading>,
        host_info: BTreeMap<String, String>,
    }

    impl BleTransport for MockTransports {
        fn enumerate(
            &self,
            cancel: &CancellationToken,
            discover_unpaired: bool,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Vec<BlePeripheralInfo>> + Send + '_>,
        > {
            let cancelled = cancel.is_cancelled();
            let list = if cancelled {
                Vec::new()
            } else {
                self.ble_devices
                    .iter()
                    .filter(|d| d.paired || discover_unpaired)
                    .cloned()
                    .collect()
            };
            Box::pin(async move { list })
        }
    }

    impl HidTransport for MockTransports {
        fn enumerate(&self) -> Result<Vec<HidDeviceSummary>> {
            Ok(self.hid_devices.clone())
        }
    }

    impl SerialTransport for MockTransports {
        fn enumerate(
            &self,
            pairs: Option<BTreeSet<(u16, u16)>>,
            cancel: &CancellationToken,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Vec<SerialPortSummary>> + Send + '_>,
        > {
            let list = if cancel.is_cancelled() {
                Vec::new()
            } else {
                self.serial_ports
                    .iter()
                    .filter(|p| {
                        pairs
                            .as_ref()
                            .is_none_or(|set| set.contains(&(p.vendor_id, p.product_id)))
                    })
                    .cloned()
                    .collect()
            };
            Box::pin(async move { list })
        }
    }

    impl DisplayTransport for MockTransports {
        fn read_refresh_rates(&self) -> Result<DisplayRefreshSnapshot> {
            Ok(self.display.lock().unwrap().clone())
        }

        fn set_refresh_rate(&self, hz: u32) -> Result<()> {
            let mut guard = self.display.lock().unwrap();
            if !guard.rates_hz.contains(&hz) {
                return Err(AppError::new(
                    "pluginSystemDenied",
                    "目标显示器刷新率不在支持列表中。",
                    false,
                ));
            }
            guard.current_hz = hz;
            Ok(())
        }
    }

    impl TelemetryTransport for MockTransports {
        fn snapshot(&self, metrics: &[&str]) -> BTreeMap<String, TelemetryReading> {
            metrics
                .iter()
                .filter_map(|key| {
                    self.telemetry
                        .get(*key)
                        .map(|reading| ((*key).to_owned(), reading.clone()))
                })
                .collect()
        }

        fn host_info(&self, key: &str) -> Option<String> {
            self.host_info.get(key).cloned()
        }
    }

    #[tokio::test]
    async fn offline_mock_transports_cover_all_five_shared_primitives() {
        let mut telemetry = BTreeMap::new();
        telemetry.insert(
            "cpuTemperature".into(),
            TelemetryReading {
                metric: "cpuTemperature".into(),
                value: 58,
                source: "mockSensor".into(),
            },
        );
        let mut host_info = BTreeMap::new();
        host_info.insert("cpuName".into(), "Mock CPU".into());

        let mock = MockTransports {
            ble_devices: vec![
                BlePeripheralInfo {
                    id: "ble-1".into(),
                    name: "BS2 Pro".into(),
                    connected: true,
                    battery: Some(92),
                    low_energy: true,
                    paired: true,
                },
                BlePeripheralInfo {
                    id: "ble-2".into(),
                    name: "Unpaired".into(),
                    connected: false,
                    battery: None,
                    low_energy: true,
                    paired: false,
                },
            ],
            hid_devices: vec![HidDeviceSummary {
                path: "mock://hid/0".into(),
                vendor_id: 0x0483,
                product_id: 0x5750,
                usage_page: 0xFF00,
                usage: 0x0001,
                product_name: Some("Mock HID".into()),
            }],
            serial_ports: vec![SerialPortSummary {
                id: "mock://com/1".into(),
                vendor_id: 0x1A86,
                product_id: 0x7523,
            }],
            display: Mutex::new(DisplayRefreshSnapshot {
                current_hz: 60,
                rates_hz: vec![60, 120, 144],
            }),
            telemetry,
            host_info,
        };

        let cancel = CancellationToken::new();
        assert_eq!(BleTransport::enumerate(&mock, &cancel, false).await.len(), 1);
        assert_eq!(BleTransport::enumerate(&mock, &cancel, true).await.len(), 2);
        assert_eq!(HidTransport::enumerate(&mock).unwrap().len(), 1);

        let mut pairs = BTreeSet::new();
        pairs.insert((0x1A86, 0x7523));
        assert_eq!(SerialTransport::enumerate(&mock, Some(pairs), &cancel).await.len(), 1);
        assert_eq!(SerialTransport::enumerate(&mock, None, &cancel).await.len(), 1);

        assert_eq!(mock.read_refresh_rates().unwrap().current_hz, 60);
        mock.set_refresh_rate(144).unwrap();
        assert_eq!(mock.read_refresh_rates().unwrap().current_hz, 144);
        assert!(mock.set_refresh_rate(999).is_err());

        let snap = mock.snapshot(&["cpuTemperature", "unknownMetric"]);
        assert_eq!(snap.len(), 1);
        assert_eq!(snap["cpuTemperature"].value, 58);
        assert_eq!(mock.host_info("cpuName").as_deref(), Some("Mock CPU"));
    }
}
