//! Shared low-level native I/O and read-only telemetry primitives used by Plugin API v3
//! and upcoming Phase 3A hardware control/watchdog components.
//!
//! Automated tests MUST use offline mock implementations and never send writes to real hardware.
pub mod bluetooth;
pub mod display;
pub mod hid;
pub mod power;
pub mod serial;
pub mod telemetry;

use crate::error::Result;
use crate::plugin_v3::transports::{
    BlePeripheralInfo, HidDeviceSummary, SerialPortSummary, TelemetryReading,
};
use std::collections::{BTreeMap, BTreeSet};
use tokio_util::sync::CancellationToken;

pub use display::{
    get_brightness as get_display_brightness, get_input_source as get_display_input_source,
    list_monitors as list_display_monitors, read_display_rates,
    set_brightness as set_display_brightness, set_display_rate,
    set_input_source as set_display_input_source,
};
pub use telemetry::{HostInfo, Metric};

pub async fn ble_enumerate(
    cancel: &CancellationToken,
    discover_unpaired: bool,
) -> Vec<BlePeripheralInfo> {
    bluetooth::enumerate(cancel, discover_unpaired)
        .await
        .into_iter()
        .map(|p| BlePeripheralInfo {
            id: p.id,
            name: p.name,
            connected: p.connected,
            battery: p.battery,
            low_energy: p.low_energy,
            paired: p.paired,
        })
        .collect()
}

pub fn hid_enumerate() -> Result<Vec<HidDeviceSummary>> {
    hid::enumerate()
}

pub async fn serial_enumerate(
    pairs: Option<BTreeSet<(u16, u16)>>,
    cancel: &CancellationToken,
) -> Vec<SerialPortSummary> {
    serial::enumerate(pairs, cancel).await
}

pub fn telemetry_snapshot(metrics: &[&str]) -> BTreeMap<String, TelemetryReading> {
    let parsed: Vec<(String, Metric)> = metrics
        .iter()
        .filter_map(|name| {
            let metric: Metric =
                serde_json::from_value(serde_json::Value::String((*name).to_owned())).ok()?;
            Some(((*name).to_owned(), metric))
        })
        .collect();
    if parsed.is_empty() {
        return BTreeMap::new();
    }
    let metric_keys: Vec<Metric> = parsed.iter().map(|(_, m)| *m).collect();
    let samples = telemetry::snapshot(&metric_keys);
    let mut out = BTreeMap::new();
    for (name, metric) in parsed {
        if let Some(sample) = samples.get(&metric) {
            out.insert(
                name.clone(),
                TelemetryReading {
                    metric: name,
                    value: sample.value,
                    source: sample.source.to_owned(),
                },
            );
        }
    }
    out
}

pub fn telemetry_host_info(key: &str) -> Option<String> {
    let info: HostInfo =
        serde_json::from_value(serde_json::Value::String(key.to_owned())).ok()?;
    telemetry::host_info(info)
}
