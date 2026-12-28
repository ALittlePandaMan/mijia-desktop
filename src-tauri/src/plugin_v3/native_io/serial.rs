//! USB VID/PID serial port enumeration primitive.
use crate::plugin_v3::transports::SerialPortSummary;
use std::collections::BTreeSet;
use tokio_util::sync::CancellationToken;

#[cfg(not(windows))]
pub async fn enumerate(
    _: BTreeSet<(u16, u16)>,
    _: &CancellationToken,
) -> Vec<SerialPortSummary> {
    Vec::new()
}

#[cfg(windows)]
pub async fn enumerate(
    pairs: BTreeSet<(u16, u16)>,
    cancel: &CancellationToken,
) -> Vec<SerialPortSummary> {
    use std::{future::Future, time::{Duration, Instant}};
    use windows::Devices::{Enumeration::DeviceInformation, SerialCommunication::SerialDevice};

    async fn bounded<T>(
        cancel: &CancellationToken,
        deadline: Instant,
        future: impl Future<Output = Option<T>>,
    ) -> Option<T> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            result = tokio::time::timeout_at(deadline.into(), future) => result.ok().flatten(),
        }
    }

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut ports = Vec::new();
    for (vendor_id, product_id) in pairs.into_iter().take(64) {
        if cancel.is_cancelled() || Instant::now() >= deadline || ports.len() >= 64 {
            break;
        }
        if let Some(mut matches) = bounded(cancel, deadline, async {
            let aqs = SerialDevice::GetDeviceSelectorFromUsbVidPid(vendor_id, product_id).ok()?;
            let devices = DeviceInformation::FindAllAsyncAqsFilter(&aqs).ok()?.await.ok()?;
            let count = devices.Size().ok()?.min(64 - ports.len() as u32);
            let ids = (0..count)
                .filter_map(|i| {
                    let device = devices.GetAt(i).ok()?;
                    Some(SerialPortSummary {
                        id: device.Id().ok()?.to_string_lossy(),
                        vendor_id,
                        product_id,
                    })
                })
                .collect::<Vec<_>>();
            Some(ids)
        })
        .await
        {
            ports.append(&mut matches);
        }
    }
    ports
}
