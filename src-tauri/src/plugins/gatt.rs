use super::{
    bluetooth::Peripheral,
    device::{cancelled, offline, Transport},
    package::Direction,
    Result,
};
use mijia_plugin_contract::gatt::{Channel, Gatt};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const SESSION_IDLE: Duration = Duration::from_secs(12);

#[derive(Default)]
pub(super) struct Connection {
    session: Mutex<Option<(Instant, Native)>>,
    expiring: AtomicBool,
}

impl Connection {
    pub fn run<T>(
        self: &Arc<Self>,
        device: &Peripheral,
        profile: &Gatt,
        cancel: &CancellationToken,
        task: impl FnOnce(&mut Native) -> Result<T>,
    ) -> Result<T> {
        let mut slot = self.session.lock().map_err(|_| offline())?;
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        if slot
            .as_ref()
            .is_some_and(|(used, _)| used.elapsed() >= SESSION_IDLE)
        {
            *slot = None;
        }
        if slot.is_none() {
            let native = Native::open(device, profile, cancel)?;
            *slot = Some((Instant::now(), native));
            self.expire();
        }
        let (used, native) = slot.as_mut().ok_or_else(offline)?;
        *used = Instant::now();
        #[cfg(windows)]
        native.reset_exchange();
        let result = task(native);
        #[cfg(windows)]
        let drop_session = result.is_err() && !native.waiting_for_live_notification();
        #[cfg(not(windows))]
        let drop_session = result.is_err();
        if drop_session || cancel.is_cancelled() {
            *slot = None;
        } else if let Some((used, _)) = slot.as_mut() {
            *used = Instant::now();
        }
        result
    }

    fn expire(self: &Arc<Self>) {
        if self.expiring.swap(true, Ordering::AcqRel) {
            return;
        }
        let connection = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut pause = SESSION_IDLE;
            loop {
                tokio::time::sleep(pause).await;
                let Some(connection) = connection.upgrade() else {
                    return;
                };
                if let Ok(mut slot) = connection.session.try_lock() {
                    let Some((used, _)) = slot.as_ref() else {
                        connection.expiring.store(false, Ordering::Release);
                        return;
                    };
                    pause = SESSION_IDLE.saturating_sub(used.elapsed());
                    if pause.is_zero() {
                        *slot = None;
                        connection.expiring.store(false, Ordering::Release);
                        return;
                    }
                } else {
                    pause = Duration::from_secs(1);
                };
            }
        });
    }
}

#[cfg(not(windows))]
pub(super) struct Native;

#[cfg(not(windows))]
impl Native {
    pub fn open(_: &Peripheral, _: &Gatt, _: &CancellationToken) -> Result<Self> {
        Err(offline())
    }

    pub async fn supports(_: &Peripheral, _: &Gatt, _: &CancellationToken) -> bool {
        false
    }
}

impl Transport for Native {
    fn is_gatt(&self) -> bool {
        true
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

    #[cfg(windows)]
    fn gatt(
        &mut self,
        channel: &Channel,
        data: &[u8],
        after_write: bool,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>> {
        self.run_exchange(channel, data, after_write, deadline, cancel)
    }
}

#[cfg(windows)]
pub(super) use winrt::Native;

#[cfg(windows)]
mod winrt {
    use super::*;
    use mijia_plugin_contract::gatt::{GattDirection, MAX_FRAME};
    use std::{
        collections::{HashMap, VecDeque},
        future::Future,
        sync::{Arc, Mutex},
        time::Duration,
    };
    use tokio::sync::Notify;
    use windows::{
        core::{Ref, GUID, HSTRING},
        Devices::Bluetooth::{
            BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice,
            GenericAttributeProfile::{
                GattCharacteristic, GattCharacteristicProperties,
                GattClientCharacteristicConfigurationDescriptorValue, GattCommunicationStatus,
                GattDeviceService, GattOpenStatus, GattSession, GattSharingMode,
                GattValueChangedEventArgs, GattWriteOption,
            },
        },
        Foundation::TypedEventHandler,
        Storage::Streams::{DataReader, DataWriter, IBuffer},
    };

    pub(super) async fn bounded<T>(
        deadline: Instant,
        cancel: &CancellationToken,
        task: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(cancelled()),
            result = tokio::time::timeout_at(deadline.into(), task) => result.map_err(|_| {
                super::super::AppError::new("timeout", "蓝牙外设响应超时。", true)
            })?,
        }
    }

    fn checked<T>(result: windows::core::Result<T>) -> Result<T> {
        result.map_err(|_| offline())
    }

    fn status(result: windows::core::Result<GattCommunicationStatus>) -> Result<()> {
        if checked(result)? == GattCommunicationStatus::Success {
            Ok(())
        } else {
            Err(offline())
        }
    }

    fn uuid(text: &str) -> Result<GUID> {
        let digits = text.replace('-', "");
        u128::from_str_radix(&digits, 16)
            .map(GUID::from_u128)
            .map_err(|_| offline())
    }

    fn bytes(buffer: &IBuffer) -> Result<Vec<u8>> {
        let length = checked(buffer.Length())? as usize;
        if !(1..=MAX_FRAME).contains(&length) {
            return Err(offline());
        }
        let mut bytes = vec![0; length];
        checked(checked(DataReader::FromBuffer(buffer))?.ReadBytes(&mut bytes))?;
        Ok(bytes)
    }

    #[derive(Default)]
    struct FrameBuffer {
        values: VecDeque<(Instant, Vec<u8>)>,
        cutoff: Option<Instant>,
    }

    #[derive(Default)]
    struct Frames {
        buffer: Mutex<FrameBuffer>,
        changed: Notify,
    }

    impl Frames {
        fn push(&self, received: Instant, packet: Vec<u8>) {
            if let Ok(mut buffer) = self.buffer.lock() {
                if buffer.cutoff.is_some_and(|floor| received < floor) {
                    return;
                }
                if buffer.values.len() >= 16 {
                    buffer.values.pop_front();
                }
                buffer.values.push_back((received, packet));
                self.changed.notify_one();
            }
        }

        fn discard_before(&self, cutoff: Instant) {
            if let Ok(mut buffer) = self.buffer.lock() {
                buffer.cutoff = Some(cutoff);
                buffer.values.retain(|(time, _)| *time >= cutoff);
            }
        }

        async fn take(&self, after: Option<Instant>, prefix: &[u8], max: usize) -> Result<Vec<u8>> {
            loop {
                let ready = self.changed.notified();
                {
                    let mut buffer = self.buffer.lock().map_err(|_| offline())?;
                    let values = &mut buffer.values;
                    values.retain(|(time, _)| time.elapsed() <= Duration::from_secs(3));
                    let matches = |(_, frame): &(Instant, Vec<u8>)| {
                        frame.len() <= max && frame.starts_with(prefix)
                    };
                    if let Some(floor) = after {
                        if let Some((index, _)) = values
                            .iter()
                            .enumerate()
                            .filter(|(_, entry)| entry.0 >= floor && matches(entry))
                            .min_by_key(|(_, entry)| entry.0)
                        {
                            return values
                                .remove(index)
                                .map(|(_, frame)| frame)
                                .ok_or_else(offline);
                        }
                    } else if let Some((_, frame)) = values
                        .iter()
                        .filter(|entry| matches(entry))
                        .max_by_key(|entry| entry.0)
                    {
                        return Ok(frame.clone());
                    }
                }
                ready.await;
            }
        }
    }

    #[cfg(test)]
    #[tokio::test]
    async fn notifications_reuse_latest_pulse_but_consume_fresh_replies() {
        let frames = Frames::default();
        frames.push(Instant::now() - Duration::from_secs(4), vec![3, 0]);
        let arrival = Instant::now();
        frames.push(arrival, vec![3, 2]);
        frames.push(arrival - Duration::from_millis(1), vec![3, 1]);
        assert_eq!(frames.take(None, &[3], 2).await.unwrap(), [3, 2]);
        assert_eq!(frames.take(None, &[3], 2).await.unwrap(), [3, 2]);

        let sent = Instant::now();
        frames.push(sent + Duration::from_micros(1), vec![4, 6]);
        frames.push(sent, vec![4, 5]);
        assert_eq!(frames.take(Some(sent), &[4], 2).await.unwrap(), [4, 5]);
        assert_eq!(frames.take(Some(sent), &[4], 2).await.unwrap(), [4, 6]);
        assert!(
            tokio::time::timeout(Duration::from_millis(5), frames.take(Some(sent), &[3], 2))
                .await
                .is_err()
        );
        assert_eq!(frames.take(None, &[3], 2).await.unwrap(), [3, 2]);

        let write = Instant::now();
        frames.discard_before(write);
        frames.push(arrival, vec![3, 4]);
        assert!(
            tokio::time::timeout(Duration::from_millis(5), frames.take(None, &[3], 2))
                .await
                .is_err()
        );
        frames.push(Instant::now(), vec![3, 5]);
        assert_eq!(frames.take(None, &[3], 2).await.unwrap(), [3, 5]);
    }

    struct Subscription {
        characteristic: GattCharacteristic,
        token: i64,
        frames: Arc<Frames>,
    }

    impl Drop for Subscription {
        fn drop(&mut self) {
            let _ = self.characteristic.RemoveValueChanged(self.token);
        }
    }

    // Owned by one endpoint. Partial initialization also releases every OS object.
    pub(in crate::plugins) struct Native {
        subscriptions: HashMap<(String, String), Subscription>,
        characteristics: HashMap<String, GattCharacteristic>,
        session: GattSession,
        services: HashMap<String, GattDeviceService>,
        default_service: String,
        device: BluetoothLEDevice,
        last_write: Option<Instant>,
        passive_timeout: bool,
    }

    impl Drop for Native {
        fn drop(&mut self) {
            self.subscriptions.clear();
            self.characteristics.clear();
            let _ = self.session.SetMaintainConnection(false);
            for service in self.services.values() {
                let _ = service.Close();
            }
            let _ = self.session.Close();
            let _ = self.device.Close();
        }
    }

    impl Native {
        async fn device_service(
            device: &BluetoothLEDevice,
            service_uuid: &str,
            cache: BluetoothCacheMode,
        ) -> Result<GattDeviceService> {
            let services = checked(
                checked(
                    device
                        .GetGattServicesForUuidWithCacheModeAsync(uuid(service_uuid)?, cache),
                )?
                .await,
            )?;
            status(services.Status())?;
            let services = checked(services.Services())?;
            if checked(services.Size())? != 1 {
                return Err(offline());
            }
            checked(services.GetAt(0))
        }

        async fn open_service(
            device: &BluetoothLEDevice,
            service_uuid: &str,
            paired_named_device: bool,
        ) -> Result<GattDeviceService> {
            // Windows can reject uncached discovery for a paired peripheral even
            // when its cached service can receive fresh notifications. Only use
            // the cache for discovery. Reads and replies keep their live checks.
            let cached = if paired_named_device {
                Self::device_service(device, service_uuid, BluetoothCacheMode::Cached).await.ok()
            } else { None };
            let service = match cached {
                Some(service) => service,
                None => Self::device_service(device, service_uuid, BluetoothCacheMode::Uncached).await?,
            };
            let access = checked(checked(service.OpenAsync(GattSharingMode::SharedReadAndWrite))?.await)?;
            if !matches!(access, GattOpenStatus::Success | GattOpenStatus::AlreadyOpened) {
                let _ = service.Close();
                return Err(offline());
            }
            Ok(service)
        }

        pub async fn supports(
            device: &Peripheral,
            gatt: &Gatt,
            cancel: &CancellationToken,
        ) -> bool {
            bounded(Instant::now() + Duration::from_secs(2), cancel, async {
                let device = checked(
                    checked(BluetoothLEDevice::FromIdAsync(&HSTRING::from(&device.id)))?.await,
                )?;
                let result = match Self::device_service(&device, &gatt.service_uuid, BluetoothCacheMode::Cached)
                    .await
                {
                    Ok(service) => Ok(service),
                    Err(_)
                        if !device.Name().unwrap_or_default().is_empty() && gatt.name.is_some() =>
                    {
                        Self::device_service(&device, &gatt.service_uuid, BluetoothCacheMode::Uncached).await
                    }
                    Err(error) => Err(error),
                };
                if let Ok(service) = &result {
                    let _ = service.Close();
                }
                let _ = device.Close();
                result.map(|_| ())
            })
            .await
            .is_ok()
        }

        pub fn open(device: &Peripheral, gatt: &Gatt, cancel: &CancellationToken) -> Result<Self> {
            let runtime = tokio::runtime::Handle::try_current().map_err(|_| offline())?;
            runtime.block_on(Box::pin(bounded(Instant::now() + Duration::from_secs(6), cancel, async {
                let connected = checked(checked(BluetoothLEDevice::FromIdAsync(&HSTRING::from(&device.id)))?.await)?;
                let current_name = checked(connected.Name())?.to_string_lossy();
                let paired = checked(checked(connected.DeviceInformation())?.Pairing())?.IsPaired().unwrap_or(false);
                if !gatt.matches(&current_name, paired) { return Err(offline()); }
                let paired_named_device = paired && gatt.name.is_some();
                let session = checked(checked(GattSession::FromDeviceIdAsync(&checked(connected.BluetoothDeviceId())?))?.await)?;
                let mut native = Self {
                    subscriptions: HashMap::new(), characteristics: HashMap::new(),
                    session, services: HashMap::new(), default_service: gatt.service_uuid.clone(),
                    device: connected, last_write: None, passive_timeout: false,
                };
                if checked(native.session.CanMaintainConnection())? {
                    checked(native.session.SetMaintainConnection(true))?;
                }
                let mut resolved = HashMap::<(&str, &str), GattCharacteristic>::new();
                for channel in &gatt.channels {
                    let service_id = channel.service_uuid.as_deref().unwrap_or(&gatt.service_uuid);
                    if !native.services.contains_key(service_id) {
                        let service = Self::open_service(&native.device, service_id, paired_named_device).await?;
                        native.services.insert(service_id.to_owned(), service);
                    }
                    let key = (service_id, channel.characteristic_uuid.as_str());
                    let characteristic = if let Some(characteristic) = resolved.get(&key) {
                        characteristic.clone()
                    } else {
                        let result = checked(checked(native.services[service_id].GetCharacteristicsForUuidWithCacheModeAsync(
                            uuid(key.1)?, BluetoothCacheMode::Cached))?.await)?;
                        status(result.Status())?;
                        let list = checked(result.Characteristics())?;
                        if checked(list.Size())? != 1 { return Err(offline()); }
                        let characteristic = checked(list.GetAt(0))?;
                        resolved.insert(key, characteristic.clone());
                        characteristic
                    };
                    let properties = checked(characteristic.CharacteristicProperties())?;
                    let expected = match channel.direction {
                        GattDirection::Read => GattCharacteristicProperties::Read,
                        GattDirection::WriteWithResponse => GattCharacteristicProperties::Write,
                        GattDirection::WriteWithoutResponse => GattCharacteristicProperties::WriteWithoutResponse,
                        GattDirection::Notify => GattCharacteristicProperties::Notify,
                    };
                    if properties & expected != expected { return Err(offline()); }
                    if channel.direction == GattDirection::Notify {
                        let key = (service_id.to_owned(), channel.characteristic_uuid.clone());
                        if let std::collections::hash_map::Entry::Vacant(entry) = native.subscriptions.entry(key) {
                            let frames = Arc::new(Frames::default());
                            let captured = frames.clone();
                            let token = checked(characteristic.ValueChanged(&TypedEventHandler::new(
                                move |_, event: Ref<GattValueChangedEventArgs>| {
                                    let received = Instant::now();
                                    if let Some(frame) = event.as_ref().and_then(|event| {
                                        event.CharacteristicValue().ok().and_then(|buffer| bytes(&buffer).ok())
                                    }) {
                                        captured.push(received, frame);
                                    }
                                    Ok(())
                                })))?;
                            let subscription = Subscription { characteristic: characteristic.clone(), token, frames };
                            status(checked(characteristic.WriteClientCharacteristicConfigurationDescriptorAsync(
                                GattClientCharacteristicConfigurationDescriptorValue::Notify))?.await)?;
                            entry.insert(subscription);
                        }
                    }
                    native.characteristics.insert(channel.id.clone(), characteristic);
                }
                Ok(native)
            })))
        }

        pub(in crate::plugins) fn reset_exchange(&mut self) {
            self.last_write = None;
            self.passive_timeout = false;
        }

        pub(super) fn waiting_for_live_notification(&self) -> bool {
            self.passive_timeout
                && self.device.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected)
        }

        pub(super) fn run_exchange(
            &mut self,
            channel: &Channel,
            data: &[u8],
            after_write: bool,
            deadline: Instant,
            cancel: &CancellationToken,
        ) -> Result<Vec<u8>> {
            let runtime = tokio::runtime::Handle::try_current().map_err(|_| offline())?;
            let result = runtime.block_on(Box::pin(bounded(
                deadline, cancel, self.exchange_gatt(channel, data, after_write),
            )));
            // Keep a live subscription through a missed passive frame. Never
            // preserve a timed-out transaction that expected a write reply.
            self.passive_timeout = channel.direction == GattDirection::Notify
                && !after_write && self.last_write.is_none()
                && result.as_ref().is_err_and(|error| error.kind == "timeout");
            result
        }

        async fn exchange_gatt(
            &mut self,
            channel: &Channel,
            data: &[u8],
            after_write: bool,
        ) -> Result<Vec<u8>> {
            let characteristic = self.characteristics.get(&channel.id).ok_or_else(offline)?;
            match channel.direction {
                GattDirection::Read => {
                    let result = checked(
                        checked(
                            characteristic
                                .ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached),
                        )?
                        .await,
                    )?;
                    status(result.Status())?;
                    bytes(&checked(result.Value())?)
                }
                GattDirection::Notify => {
                    let after = if after_write {
                        Some(self.last_write.ok_or_else(offline)?)
                    } else {
                        None
                    };
                    let service = channel.service_uuid.as_ref().unwrap_or(&self.default_service);
                    self.subscriptions
                        .get(&(service.clone(), channel.characteristic_uuid.clone()))
                        .ok_or_else(offline)?
                        .frames
                        .take(after, &channel.prefix, channel.max_length)
                        .await
                }
                direction => {
                    let option = if direction == GattDirection::WriteWithResponse {
                        GattWriteOption::WriteWithResponse
                    } else {
                        GattWriteOption::WriteWithoutResponse
                    };
                    let writer = checked(DataWriter::new())?;
                    checked(writer.WriteBytes(data))?;
                    let sent = Instant::now();
                    self.last_write = Some(sent);
                    if channel.operations == [crate::plugins::Operation::Write] {
                        for subscription in self.subscriptions.values() {
                            subscription.frames.discard_before(sent);
                        }
                    }
                    let result = checked(
                        characteristic
                            .WriteValueWithOptionAsync(&checked(writer.DetachBuffer())?, option),
                    )?
                    .await;
                    status(result)?;
                    Ok(Vec::new())
                }
            }
        }
    }
}
