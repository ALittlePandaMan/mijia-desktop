//! USB VID/PID serial port enumeration and Windows WinRT `SerialDevice` I/O primitive.
use crate::plugin_v3::transports::SerialPortSummary;
use std::collections::BTreeSet;
use tokio_util::sync::CancellationToken;

#[cfg(not(windows))]
pub async fn enumerate(
    _: Option<BTreeSet<(u16, u16)>>,
    _: &CancellationToken,
) -> Vec<SerialPortSummary> {
    Vec::new()
}

pub(crate) fn parse_usb_vid_pid_from_device_id(device_id: &str) -> (u16, u16) {
    let upper = device_id.to_ascii_uppercase();
    let parse_hex_after = |tag: &str| -> Option<u16> {
        let idx = upper.find(tag)?;
        let hex = upper.get(idx + tag.len()..idx + tag.len() + 4)?;
        u16::from_str_radix(hex, 16).ok()
    };
    let vid = parse_hex_after("VID_").unwrap_or(0);
    let pid = parse_hex_after("PID_").unwrap_or(0);
    (vid, pid)
}

#[cfg(windows)]
pub async fn enumerate(
    pairs: Option<BTreeSet<(u16, u16)>>,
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
    match pairs {
        None => {
            // Unrestricted `permissions.serial: true`: enumerate all available serial ports via general selector.
            if let Some(mut matches) = bounded(cancel, deadline, async {
                let aqs = SerialDevice::GetDeviceSelector().ok()?;
                let devices = DeviceInformation::FindAllAsyncAqsFilter(&aqs).ok()?.await.ok()?;
                let count = devices.Size().ok()?.min(64);
                let ids = (0..count)
                    .filter_map(|i| {
                        let device = devices.GetAt(i).ok()?;
                        let id = device.Id().ok()?.to_string_lossy();
                        let (vendor_id, product_id) = parse_usb_vid_pid_from_device_id(&id);
                        Some(SerialPortSummary {
                            id,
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
        Some(pairs) => {
            for (vendor_id, product_id) in pairs.into_iter().take(64) {
                if cancel.is_cancelled() || Instant::now() >= deadline || ports.len() >= 64 {
                    break;
                }
                if let Some(mut matches) = bounded(cancel, deadline, async {
                    let aqs =
                        SerialDevice::GetDeviceSelectorFromUsbVidPid(vendor_id, product_id).ok()?;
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
        }
    }
    ports
}

/// Owned Windows WinRT `SerialDevice` handle wrapped for `spawn_blocking` I/O and deterministic
/// cleanup on close / plugin teardown.
#[cfg(windows)]
pub struct NativeSerialPort {
    device: windows::Devices::SerialCommunication::SerialDevice,
}

#[cfg(windows)]
impl NativeSerialPort {
    pub fn open_blocking(device_id: &str, baud_rate: u32) -> Result<Self, String> {
        use windows::{
            core::HSTRING,
            Devices::SerialCommunication::{
                SerialDevice, SerialHandshake, SerialParity, SerialStopBitCount,
            },
            Foundation::TimeSpan,
        };
        let op = SerialDevice::FromIdAsync(&HSTRING::from(device_id))
            .map_err(|e| format!("无法打开串口设备：{e}"))?;
        let device = op
            .join()
            .map_err(|e| format!("打开串口设备失败（请确认设备已连接且未被占用）：{e}"))?;
        device
            .SetBaudRate(baud_rate)
            .map_err(|e| format!("设置串口波特率 {baud_rate} 失败：{e}"))?;
        device
            .SetDataBits(8)
            .map_err(|e| format!("设置串口数据位失败：{e}"))?;
        device
            .SetStopBits(SerialStopBitCount::One)
            .map_err(|e| format!("设置串口停止位失败：{e}"))?;
        device
            .SetParity(SerialParity::None)
            .map_err(|e| format!("设置串口校验位失败：{e}"))?;
        device
            .SetHandshake(SerialHandshake::None)
            .map_err(|e| format!("设置串口流控失败：{e}"))?;
        // Default 2-second write timeout (100ns ticks).
        let _ = device.SetWriteTimeout(TimeSpan {
            Duration: 20_000_000,
        });
        Ok(Self { device })
    }

    pub fn read_blocking(&self, length: usize, timeout_ms: u64) -> Result<Vec<u8>, String> {
        use windows::{
            Foundation::TimeSpan,
            Storage::Streams::{DataReader, InputStreamOptions},
        };
        let clamped_len = length.clamp(1, 65_536) as u32;
        let clamped_ms = timeout_ms.clamp(50, 30_000) as i64;
        self.device
            .SetReadTimeout(TimeSpan {
                Duration: clamped_ms * 10_000,
            })
            .map_err(|e| format!("设置串口读取超时失败：{e}"))?;
        let stream = self
            .device
            .InputStream()
            .map_err(|e| format!("获取串口输入流失败：{e}"))?;
        let reader = DataReader::CreateDataReader(&stream)
            .map_err(|e| format!("创建串口读取器失败：{e}"))?;
        let _ = reader.SetInputStreamOptions(InputStreamOptions::Partial);
        let load_res = reader
            .LoadAsync(clamped_len)
            .and_then(|op| op.join());
        let mut buf = Vec::new();
        let outcome = match load_res {
            Ok(loaded) => {
                if loaded > 0 {
                    buf.resize(loaded as usize, 0);
                    reader
                        .ReadBytes(&mut buf)
                        .map_err(|e| format!("读取串口字节失败：{e}"))?;
                }
                Ok(buf)
            }
            Err(e) => Err(format!("串口读取失败：{e}")),
        };
        // Detach stream before dropping DataReader so the underlying SerialDevice stays open!
        let _ = reader.DetachStream();
        outcome
    }

    pub fn write_blocking(&self, data: &[u8]) -> Result<(), String> {
        use windows::Storage::Streams::DataWriter;
        if data.is_empty() {
            return Ok(());
        }
        let stream = self
            .device
            .OutputStream()
            .map_err(|e| format!("获取串口输出流失败：{e}"))?;
        let writer = DataWriter::CreateDataWriter(&stream)
            .map_err(|e| format!("创建串口写入器失败：{e}"))?;
        let outcome = writer
            .WriteBytes(data)
            .and_then(|_| writer.StoreAsync())
            .and_then(|op| op.join())
            .map(|_| ())
            .map_err(|e| format!("串口写入失败：{e}"));
        let _ = writer.DetachStream();
        outcome
    }
}

#[cfg(windows)]
impl Drop for NativeSerialPort {
    fn drop(&mut self) {
        let _ = self.device.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::parse_usb_vid_pid_from_device_id;

    #[test]
    fn parses_vid_and_pid_from_windows_serial_device_id() {
        assert_eq!(
            parse_usb_vid_pid_from_device_id(
                r"\\?\USB#VID_1A86&PID_7523#5&123456&0&1#{86e0d1e0-8089-11d0-9ce4-08003e301f73}"
            ),
            (0x1A86, 0x7523)
        );
        assert_eq!(parse_usb_vid_pid_from_device_id(r"\\?\ACPI#PNP0501#1"), (0, 0));
    }
}
