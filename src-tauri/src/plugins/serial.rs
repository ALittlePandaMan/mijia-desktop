use super::{device::Transport, offline, Result};
use mijia_plugin_contract::{
    package::Direction,
    serial::{Channel, Serial},
};
use std::{collections::BTreeSet, time::Instant};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Port {
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
}

impl Port {
    pub fn matches(&self, profile: &Serial) -> bool {
        (self.vendor_id, self.product_id) == (profile.vendor_id, profile.product_id)
    }
}

pub(super) use platform::{enumerate, Native};

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub(in crate::plugins) async fn enumerate(
        _: BTreeSet<(u16, u16)>,
        _: &CancellationToken,
    ) -> Vec<Port> {
        Vec::new()
    }

    pub(in crate::plugins) struct Native;

    impl Native {
        pub fn open(_: &Port, _: &Serial, _: Instant, _: &CancellationToken) -> Result<Self> {
            Err(offline())
        }
    }

    impl Transport for Native {
        fn exchange(
            &mut self,
            _: Direction,
            _: u8,
            _: usize,
            _: &[u8],
            _: Instant,
            _: &CancellationToken,
        ) -> Result<Vec<u8>> {
            Err(offline())
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use mijia_plugin_contract::serial::Direction as SerialDirection;
    use std::{future::Future, time::Duration};
    use windows::{
        core::HSTRING,
        Devices::{
            Enumeration::DeviceInformation,
            SerialCommunication::{
                SerialDevice, SerialHandshake, SerialParity, SerialStopBitCount,
            },
        },
        Foundation::TimeSpan,
        Storage::Streams::{DataReader, DataWriter},
    };

    fn checked<T>(value: windows::core::Result<T>) -> Result<T> {
        value.map_err(|_| offline())
    }

    async fn bounded<T>(
        cancel: &CancellationToken,
        deadline: Instant,
        future: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(super::super::cancelled()),
            result = tokio::time::timeout_at(deadline.into(), future) => result.map_err(|_| offline())?,
        }
    }

    pub(in crate::plugins) async fn enumerate(
        pairs: BTreeSet<(u16, u16)>,
        cancel: &CancellationToken,
    ) -> Vec<Port> {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut ports = Vec::new();
        for (vendor_id, product_id) in pairs.into_iter().take(64) {
            if cancel.is_cancelled() || Instant::now() >= deadline || ports.len() >= 64 {
                break;
            }
            if let Ok(mut matches) = bounded(cancel, deadline, async {
                let aqs = checked(SerialDevice::GetDeviceSelectorFromUsbVidPid(
                    vendor_id, product_id,
                ))?;
                let devices =
                    checked(checked(DeviceInformation::FindAllAsyncAqsFilter(&aqs))?.await)?;
                let ids = (0..checked(devices.Size())?.min(64 - ports.len() as u32))
                    .filter_map(|i| {
                        let device = devices.GetAt(i).ok()?;
                        Some(Port {
                            id: device.Id().ok()?.to_string_lossy(),
                            vendor_id,
                            product_id,
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(ids)
            })
            .await
            {
                ports.append(&mut matches);
            }
        }
        ports
    }

    pub(in crate::plugins) struct Native(SerialDevice);

    impl Native {
        pub fn open(
            port: &Port,
            profile: &Serial,
            deadline: Instant,
            cancel: &CancellationToken,
        ) -> Result<Self> {
            if !port.matches(profile) {
                return Err(offline());
            }
            let runtime = tokio::runtime::Handle::try_current().map_err(|_| offline())?;
            runtime.block_on(Box::pin(bounded(cancel, deadline, async {
                let device =
                    checked(checked(SerialDevice::FromIdAsync(&HSTRING::from(&port.id)))?.await)?;
                let native = Self(device);
                let device = &native.0;
                if checked(device.UsbVendorId())? != profile.vendor_id
                    || checked(device.UsbProductId())? != profile.product_id
                {
                    return Err(offline());
                }
                checked(device.SetBaudRate(profile.baud_rate))?;
                checked(device.SetDataBits(8))?;
                checked(device.SetParity(SerialParity::None))?;
                checked(device.SetStopBits(SerialStopBitCount::One))?;
                checked(device.SetHandshake(SerialHandshake::None))?;
                checked(device.SetReadTimeout(TimeSpan {
                    Duration: 15_000_000,
                }))?;
                checked(device.SetWriteTimeout(TimeSpan {
                    Duration: 15_000_000,
                }))?;
                Ok(native)
            })))
        }
    }

    impl Drop for Native {
        fn drop(&mut self) {
            let _ = self.0.Close();
        }
    }

    impl Transport for Native {
        fn is_serial(&self) -> bool {
            true
        }

        fn serial(
            &mut self,
            channel: &Channel,
            data: &[u8],
            deadline: Instant,
            cancel: &CancellationToken,
        ) -> Result<Vec<u8>> {
            let runtime = tokio::runtime::Handle::try_current().map_err(|_| offline())?;
            runtime.block_on(Box::pin(bounded(cancel, deadline, async {
                match channel.direction {
                    SerialDirection::Read => {
                        let reader = checked(DataReader::CreateDataReader(&checked(
                            self.0.InputStream(),
                        )?))?;
                        let result = async {
                            let count =
                                checked(checked(reader.LoadAsync(channel.length as u32))?.await)?;
                            if count as usize != channel.length {
                                return Err(offline());
                            }
                            let mut data = vec![0; channel.length];
                            checked(reader.ReadBytes(&mut data))?;
                            Ok(data)
                        }
                        .await;
                        let _ = reader.DetachStream();
                        result
                    }
                    SerialDirection::Write => {
                        let writer = checked(DataWriter::CreateDataWriter(&checked(
                            self.0.OutputStream(),
                        )?))?;
                        let result = async {
                            checked(writer.WriteBytes(data))?;
                            let count = checked(checked(writer.StoreAsync())?.await)?;
                            if count as usize != data.len() {
                                return Err(offline());
                            }
                            Ok(Vec::new())
                        }
                        .await;
                        let _ = writer.DetachStream();
                        result
                    }
                }
            })))
        }

        fn exchange(
            &mut self,
            _: Direction,
            _: u8,
            _: usize,
            _: &[u8],
            _: Instant,
            _: &CancellationToken,
        ) -> Result<Vec<u8>> {
            Err(offline())
        }
    }
}
