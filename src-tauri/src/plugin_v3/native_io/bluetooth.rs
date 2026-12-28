//! Platform Bluetooth / BLE peripheral enumeration primitive.
#[cfg(not(windows))]
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug)]
pub struct Peripheral {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
    pub low_energy: bool,
    pub paired: bool,
}

#[cfg(not(windows))]
pub async fn enumerate(_: &CancellationToken, _: bool) -> Vec<Peripheral> {
    Vec::new()
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub async fn battery(device: &Peripheral, _: &CancellationToken) -> Option<u8> {
    device.battery
}

#[cfg(windows)]
pub use winrt::enumerate;
#[cfg(windows)]
#[allow(unused_imports)]
pub use winrt::battery;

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

    pub async fn enumerate(cancel: &CancellationToken, discover_unpaired: bool) -> Vec<Peripheral> {
        let unpaired = async {
            if discover_unpaired {
                bounded(discover(true, false), cancel).await
            } else {
                None
            }
        };
        let (classic, le, unpaired) = tokio::join!(
            bounded(discover(false, true), cancel),
            bounded(discover(true, true), cancel),
            unpaired,
        );
        classic
            .into_iter()
            .chain(le)
            .chain(unpaired)
            .flatten()
            .collect()
    }

    async fn discover(low_energy: bool, paired: bool) -> Option<Vec<Peripheral>> {
        let query = if low_energy {
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(paired)
        } else {
            BluetoothDevice::GetDeviceSelectorFromPairingState(paired)
        }
        .ok()?;
        let find = |properties: &[&str]| {
            let keys = windows_collections::IIterable::<HSTRING>::from(
                properties
                    .iter()
                    .map(|&key| HSTRING::from(key))
                    .collect::<Vec<_>>(),
            );
            DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
                &query,
                &keys,
                DeviceInformationKind::AssociationEndpoint,
            )
        };
        // Windows rejects the whole query if its property catalog lacks this optional key.
        let operation = find(&[CONNECTED, BATTERY, AEP_BATTERY])
            .or_else(|_| find(&[CONNECTED, BATTERY]))
            .ok()?;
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
                    let connected = lookup(CONNECTED)
                        .and_then(|value| value.GetBoolean().ok())
                        .unwrap_or(false);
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
                        paired,
                    })
                })
                .collect(),
        )
    }

    #[allow(dead_code)]
    pub async fn battery(device: &Peripheral, cancel: &CancellationToken) -> Option<u8> {
        if device.battery.is_some() || !device.low_energy {
            return device.battery;
        }
        bounded(read_standard_battery(&device.id), cancel).await
    }

    #[allow(dead_code)]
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
