#[cfg(not(windows))]
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(super) struct Peripheral {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
    pub low_energy: bool,
}

#[cfg(not(windows))]
pub(super) async fn enumerate(_: &CancellationToken) -> Vec<Peripheral> {
    Vec::new()
}

#[cfg(not(windows))]
pub(super) async fn battery(device: &Peripheral, _: &CancellationToken) -> Option<u8> {
    device.battery
}

#[cfg(windows)]
pub(super) use winrt::{battery, enumerate};

#[cfg(windows)]
mod winrt {
    use super::Peripheral;
    use std::{future::Future, time::Duration};
    use tokio_util::sync::CancellationToken;
    use windows::{
        core::{Interface, HSTRING},
        Devices::{
            Bluetooth::{
                BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice,
                GenericAttributeProfile::{
                    GattCharacteristicUuids, GattCommunicationStatus, GattServiceUuids,
                },
            },
            Enumeration::{DeviceInformation, DeviceInformationKind},
        },
        Foundation::IPropertyValue,
        Storage::Streams::DataReader,
    };

    const CONNECTED: &str = "System.Devices.Aep.IsConnected";
    const BATTERY: &str = "System.Devices.BatteryLife";
    const AEP_BATTERY: &str = "System.Devices.Aep.Battery.Level";

    async fn bounded<T>(
        future: impl Future<Output = Option<T>>,
        cancel: &CancellationToken,
    ) -> Option<T> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            result = tokio::time::timeout(Duration::from_secs(2), future) => result.ok().flatten(),
        }
    }

    pub(in crate::plugins) async fn enumerate(cancel: &CancellationToken) -> Vec<Peripheral> {
        let (classic, le) = tokio::join!(
            bounded(paired(false), cancel),
            bounded(paired(true), cancel),
        );
        classic.into_iter().chain(le).flatten().collect()
    }

    async fn paired(low_energy: bool) -> Option<Vec<Peripheral>> {
        let query = if low_energy {
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)
        } else {
            BluetoothDevice::GetDeviceSelectorFromPairingState(true)
        }
        .ok()?;
        let operation = {
            let keys = windows_collections::IIterable::<HSTRING>::from(vec![
                HSTRING::from(CONNECTED),
                HSTRING::from(BATTERY),
                HSTRING::from(AEP_BATTERY),
            ]);
            DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
                &query,
                &keys,
                DeviceInformationKind::AssociationEndpoint,
            )
            .ok()?
        };
        let values = operation.await.ok()?;
        Some(
            values
                .into_iter()
                .filter_map(|item| {
                    let props = item.Properties().ok()?;
                    let lookup = |key| {
                        props
                            .Lookup(&HSTRING::from(key))
                            .ok()?
                            .cast::<IPropertyValue>()
                            .ok()
                    };
                    let connected = lookup(CONNECTED)?.GetBoolean().ok()?;
                    let battery = [BATTERY, AEP_BATTERY].into_iter().find_map(|key| {
                        let value = lookup(key)?;
                        value
                            .GetUInt8()
                            .ok()
                            .or_else(|| {
                                value
                                    .GetUInt32()
                                    .ok()
                                    .and_then(|level| u8::try_from(level).ok())
                            })
                            .filter(|&level| level <= 100)
                    });
                    Some(Peripheral {
                        id: item.Id().ok()?.to_string_lossy(),
                        name: item.Name().ok()?.to_string_lossy(),
                        connected,
                        battery,
                        low_energy,
                    })
                })
                .collect(),
        )
    }

    pub(in crate::plugins) async fn battery(
        device: &Peripheral,
        cancel: &CancellationToken,
    ) -> Option<u8> {
        if device.battery.is_some() || !device.low_energy {
            return device.battery;
        }
        bounded(read_standard_battery(&device.id), cancel).await
    }

    async fn read_standard_battery(id: &str) -> Option<u8> {
        let device = BluetoothLEDevice::FromIdAsync(&HSTRING::from(id))
            .ok()?
            .await
            .ok()?;
        if device.ConnectionStatus().ok()? != BluetoothConnectionStatus::Connected {
            return None;
        }
        let result = device
            .GetGattServicesForUuidWithCacheModeAsync(
                GattServiceUuids::Battery().ok()?,
                BluetoothCacheMode::Cached,
            )
            .ok()?
            .await
            .ok()?;
        if result.Status().ok()? != GattCommunicationStatus::Success {
            return None;
        }
        let service = {
            let services = result.Services().ok()?;
            if services.Size().ok()? != 1 {
                return None;
            }
            services.GetAt(0).ok()?
        };
        let chars = service
            .GetCharacteristicsForUuidWithCacheModeAsync(
                GattCharacteristicUuids::BatteryLevel().ok()?,
                BluetoothCacheMode::Cached,
            )
            .ok()?
            .await
            .ok()?;
        if chars.Status().ok()? != GattCommunicationStatus::Success {
            return None;
        }
        let characteristic = {
            let values = chars.Characteristics().ok()?;
            if values.Size().ok()? != 1 {
                return None;
            }
            values.GetAt(0).ok()?
        };
        let value = characteristic
            .ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)
            .ok()?
            .await
            .ok()?;
        if value.Status().ok()? != GattCommunicationStatus::Success {
            return None;
        }
        let buffer = value.Value().ok()?;
        if buffer.Length().ok()? != 1 {
            return None;
        }
        DataReader::FromBuffer(&buffer)
            .ok()?
            .ReadByte()
            .ok()
            .filter(|&level| level <= 100)
    }
}
