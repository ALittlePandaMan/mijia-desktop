use super::*;
use mijia_plugin_contract::automation::{Tick, TickRequest};
use std::sync::atomic::{AtomicU64, Ordering};

static POWER_EPOCH: AtomicU64 = AtomicU64::new(0);

#[cfg(windows)]
pub(super) fn power_epoch() -> u64 {
    POWER_EPOCH.load(Ordering::Acquire)
}

#[cfg(windows)]
pub(super) struct PowerSignals(usize);

#[cfg(windows)]
impl PowerSignals {
    pub fn register() -> Option<Self> {
        use std::{ffi::c_void, ptr::null_mut};
        use windows_sys::Win32::{
            System::Power::{
                PowerRegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
            },
            UI::WindowsAndMessaging::{
                DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND,
                PBT_APMSUSPEND,
            },
        };
        unsafe extern "system" fn transition(
            _: *const c_void,
            event: u32,
            _: *const c_void,
        ) -> u32 {
            if matches!(
                event,
                PBT_APMSUSPEND | PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC
            ) {
                POWER_EPOCH.fetch_add(1, Ordering::AcqRel);
            }
            0
        }
        let mut callback = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(transition),
            Context: null_mut(),
        };
        let mut handle = null_mut();
        (unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                (&mut callback as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast(),
                &mut handle,
            )
        } == 0)
            .then_some(Self(handle as usize))
    }
}

#[cfg(windows)]
impl Drop for PowerSignals {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::System::Power::PowerUnregisterSuspendResumeNotification(
                self.0 as _,
            );
        }
    }
}

impl PluginHost {
    pub(super) fn automation_active(&self, session: Uuid, id: Uuid, task_id: &str) -> Result<bool> {
        let mut inner = self.state()?;
        let (page, _) = scoped(&mut inner, session)?;
        Ok(page
            .endpoints
            .get(&id)
            .and_then(|endpoint| endpoint.automation.get(task_id))
            .is_some_and(|task| !task.is_cancelled()))
    }

    pub(super) fn set_automation(
        &self,
        app: &AppHandle,
        session: Uuid,
        id: Uuid,
        task_id: &str,
        active: bool,
    ) -> Result<bool> {
        let mut inner = self.state()?;
        let (page, store) = scoped(&mut inner, session)?;
        let endpoint = page.endpoints.get_mut(&id).ok_or_else(cancelled)?;
        if !active {
            if let Some(task) = endpoint.automation.remove(task_id) {
                task.cancel();
            }
            return Ok(false);
        }
        if endpoint
            .automation
            .get(task_id)
            .is_some_and(|task| !task.is_cancelled())
        {
            return Ok(true);
        }
        if page
            .endpoints
            .values()
            .flat_map(|endpoint| endpoint.automation.values())
            .filter(|task| !task.is_cancelled())
            .count()
            >= 8
        {
            return Err(invalid("自动调节任务数量已达上限。"));
        }
        let endpoint = page.endpoints.get_mut(&id).ok_or_else(cancelled)?;
        let model = store
            .manifest(&endpoint.plugin_id)
            .and_then(|manifest| {
                manifest
                    .devices
                    .iter()
                    .find(|model| model.id == endpoint.model_id)
            })
            .ok_or_else(cancelled)?;
        let tick = model.tasks().find(|(id, _)| *id == task_id)
            .map(|(_, tick)| tick).ok_or_else(cancelled)?;
        if endpoint.broker.is_none() && matches!(endpoint.device, ConnectedDevice::System(_))
            && model.system.as_ref().is_some_and(|system| system.channels.iter().any(|(id, channel)| {
                channel.operation == Operation::Write && tick.writes.contains(&channel.control)
                    && system.operations.get(id).is_some_and(mijia_plugin_contract::system::InlineRule::broker_write)
            }))
        {
            return Err(invalid("请先授权硬件控制。"));
        }
        if !endpoint.send
            || !matches!(
                endpoint.device,
                ConnectedDevice::Hid(_) | ConnectedDevice::Gatt(..) | ConnectedDevice::LocalHttp(_) | ConnectedDevice::System(_) | ConnectedDevice::Serial(_)
            )
        {
            return Err(invalid("此连接不支持自动调节。"));
        }
        #[cfg(windows)]
        let fan_session = endpoint.broker.clone().filter(|_| {
            model.system.as_ref().is_some_and(|system| system.channels.iter().any(|(id, channel)| {
                channel.operation == Operation::Write && tick.writes.contains(&channel.control)
                    && matches!(system.operations.get(id), Some(mijia_plugin_contract::system::InlineRule::GpuFan { .. }))
            }))
        });
        let task = endpoint.cancel.child_token();
        endpoint.automation.insert(task_id.into(), task.clone());
        let task_id: Arc<str> = Arc::from(task_id);
        let epoch = POWER_EPOCH.load(Ordering::Acquire);
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let host = app.state::<PluginHost>();
            let _ = Box::pin(host.run_cycles(session, id, task_id, &task, epoch)).await;
            task.cancel();
            #[cfg(windows)]
            if let Some(broker) = fan_session {
                broker.revoke();
                if let Ok(mut inner) = host.state() {
                    if let Ok((page, _)) = scoped(&mut inner, session) {
                        if let Some(endpoint) = page.endpoints.get_mut(&id) {
                            if endpoint.broker.as_ref().is_some_and(|current| current.same_session(&broker)) {
                                endpoint.broker = None;
                            }
                        }
                    }
                }
            }
        });
        Ok(true)
    }

    pub(crate) fn stop_automation(&self) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        let Some(page) = inner.page.as_mut() else {
            return;
        };
        for endpoint in page.endpoints.values_mut() {
            super::system::revoke(endpoint.broker.take());
            for (_, task) in endpoint.automation.drain() {
                task.cancel();
            }
        }
    }

    async fn run_cycles(
        &self,
        session: Uuid,
        id: Uuid,
        task_id: Arc<str>,
        task: &CancellationToken,
        epoch: u64,
    ) -> Result<()> {
        let (connected, gatt, lock, model, source, broker) = {
            let mut inner = self.state()?;
            let (page, store) = scoped(&mut inner, session)?;
            let endpoint = page.endpoints.get(&id).ok_or_else(cancelled)?;
            let slot = store
                .slot(&endpoint.plugin_id)
                .filter(|slot| slot.enabled && slot.current.digest() == endpoint.digest)
                .ok_or_else(cancelled)?;
            let model = store
                .manifest(&endpoint.plugin_id)
                .and_then(|manifest| {
                    manifest
                        .devices
                        .iter()
                        .find(|model| model.id == endpoint.model_id)
                })
                .ok_or_else(cancelled)?
                .clone();
            (
                endpoint.device.clone(),
                endpoint.gatt.clone(),
                endpoint.lock.clone(),
                model,
                slot.current.clone(),
                endpoint.broker.clone(),
            )
        };
        let tick = model
            .tasks()
            .find(|(id, _)| *id == task_id.as_ref())
            .ok_or_else(cancelled)?
            .1
            .clone();
        let period = Duration::from_millis(tick.interval_ms.into());
        let model = Arc::new(model);
        let tick = Arc::new(tick);
        let root = self.root.clone();
        let wasm = Arc::new(blocking(move || package::adapter_at(&root, &source)).await?);
        let mut next = Instant::now();
        let mut state = CycleState::default();
        loop {
            tokio::select! {
                biased;
                _ = task.cancelled() => return Err(cancelled()),
                _ = tokio::time::sleep_until(next.into()) => {}
            }
            if POWER_EPOCH.load(Ordering::Acquire) != epoch {
                return Err(cancelled());
            }
            if next.elapsed() > period {
                next = Instant::now() + period;
                continue;
            }
            next = Instant::now() + period;
            let _serial = tokio::select! { biased; _ = task.cancelled() => return Err(cancelled()), guard = lock.lock() => guard };
            let _worker = tokio::select! { biased; _ = task.cancelled() => return Err(cancelled()), guard = self.workers.acquire() => guard.map_err(|_| cancelled())? };
            if Instant::now() >= next {
                continue;
            }
            let locals = {
                let mut inner = self.state()?;
                let (page, store) = scoped(&mut inner, session)?;
                let endpoint = page.endpoints.get(&id).ok_or_else(cancelled)?;
                model
                    .controls
                    .iter()
                    .filter_map(|control| {
                        store
                            .local_value(&endpoint.plugin_id, &endpoint.card_id, control)
                            .map(|value| (control.id.clone(), value))
                    })
                    .collect::<BTreeMap<_, _>>()
            };
            // A slow exchange skips missed starts without shortening the transport's response budget.
            let deadline = Instant::now() + period.max(Duration::from_secs(2));
            let (connected, gatt, model, tick, wasm, cancel) = (
                connected.clone(),
                gatt.clone(),
                model.clone(),
                tick.clone(),
                wasm.clone(),
                task.clone(),
            );
            let confirming = state.pending.is_some();
            let task_id = task_id.clone();
            let broker = broker.clone();
            state = blocking(move || {
                if cancel.is_cancelled() {
                    return Err(cancelled());
                }
                let samples = telemetry::snapshot(&tick.metrics);
                match connected {
                    ConnectedDevice::Hid(device) => {
                        let mut transport = Native::open(&device, true)?;
                        cycle(
                            &mut transport,
                            &wasm,
                            &model,
                            &tick,
                            &task_id,
                            samples,
                            locals,
                            &cancel,
                            deadline,
                            epoch,
                            state,
                        )
                    }
                    ConnectedDevice::Gatt(device, _) => {
                        let profile = model.ble_gatt.as_ref().ok_or_else(offline)?;
                        gatt.ok_or_else(offline)?
                            .run(&device, profile, &cancel, |transport| {
                                cycle(
                                    transport, &wasm, &model, &tick, &task_id, samples, locals,
                                    &cancel, deadline, epoch, state,
                                )
                            })
                    }
                    ConnectedDevice::Serial(port) => {
                        let profile = model.serial.as_ref().ok_or_else(offline)?;
                        let mut transport = super::serial::Native::open(&port, profile, deadline, &cancel)?;
                        cycle(&mut transport, &wasm, &model, &tick, &task_id, samples, locals, &cancel, deadline, epoch, state)
                    }
                    ConnectedDevice::LocalHttp(target) => cycle(
                        &mut super::local_http::Native(&target),
                        &wasm, &model, &tick, &task_id, samples, locals, &cancel, deadline, epoch, state,
                    ),
                    ConnectedDevice::System(identity) => {
                        let profile = model.system.as_ref().filter(|system| system.matches(&identity)).ok_or_else(offline)?;
                        cycle(&mut super::system::Native(profile.clone(), broker, identity),
                            &wasm, &model, &tick, &task_id, samples, locals, &cancel, deadline, epoch, state)
                    }
                    _ => Err(cancelled()),
                }
            })
            .await?;
            // Release the hardware lane before checking the submitted target.
            if state.pending.is_some() && !confirming {
                next = Instant::now() + Duration::from_millis(250);
            } else if Instant::now() >= next {
                next = Instant::now() + period;
            }
        }
    }
}

struct Pending {
    control: String,
    target: Value,
    scope: Option<String>,
    sent_at: Instant,
}

#[derive(Default)]
struct CycleState {
    pending: Option<Pending>,
    confirmed_write: Option<(String, Instant)>,
    last_reply_target: Option<(String, Value)>,
}

fn cycle(
    transport: &mut impl device::Transport,
    wasm: &[u8],
    model: &package::Model,
    tick: &Tick,
    task_id: &str,
    telemetry: BTreeMap<
        mijia_plugin_contract::automation::Metric,
        mijia_plugin_contract::automation::Sample,
    >,
    local: BTreeMap<String, Value>,
    cancel: &CancellationToken,
    deadline: Instant,
    power_epoch: u64,
    mut state: CycleState,
) -> Result<CycleState> {
    let control = |id: &str| {
        model
            .controls
            .iter()
            .find(|control| control.id == id)
            .ok_or_else(offline)
    };
    if let Some(pending) = state.pending.take() {
        if pending.sent_at.elapsed() >= Duration::from_secs(30) {
            return Err(offline());
        }
        let output = control(&pending.control)?;
        let observed = device::run_with_deadline(
            transport,
            wasm,
            model,
            output,
            Operation::Read,
            None,
            true,
            cancel,
            deadline,
        )?
        .and_then(device::ControlResult::into_observed)
        .ok_or_else(offline)?;
        if pending.scope.is_some() && pending.scope != observed.scope {
            return Err(cancelled());
        }
        if observed.value == pending.target {
            state.confirmed_write = Some((pending.control, pending.sent_at));
        } else {
            state.pending = Some(pending);
        }
        return Ok(state);
    }
    let mut readings = BTreeMap::new();
    for id in &tick.reads {
        let source = control(id)?;
        let value = if let Some(value) = local.get(id) {
            value.clone()
        } else if let Some(metric) = source.metric {
            let Some(sample) = telemetry.get(&metric) else {
                continue;
            };
            Value::from(sample.value)
        } else {
            device::run_with_deadline(
                transport,
                wasm,
                model,
                source,
                Operation::Read,
                None,
                true,
                cancel,
                deadline,
            )?
            .and_then(device::ControlResult::into_observed)
            .ok_or_else(offline)?
            .value
        };
        readings.insert(id.clone(), value);
    }
    if cancel.is_cancelled() || POWER_EPOCH.load(Ordering::Acquire) != power_epoch {
        return Err(cancelled());
    }
    if tick
        .guard
        .as_ref()
        .is_some_and(|guard| readings.get(&guard.control) != Some(&guard.value))
    {
        return Err(cancelled());
    }
    if !tick.reply_only && !tick.metrics.is_empty() && telemetry.is_empty() {
        return Err(offline());
    }
    let mut guest = package::Guest::new(wasm)?;
    let request = TickRequest {
        model_id: &model.id,
        task_id: (task_id != "default").then_some(task_id),
        readings: &readings,
        telemetry,
    };
    let Some(target) = guest.tick(&request)? else {
        return Ok(state);
    };
    if !tick.writes.contains(&target.control_id) {
        return Err(invalid("插件自动调节目标未授权。"));
    }
    let output = control(&target.control_id)?;
    if state
        .last_reply_target
        .as_ref()
        .is_some_and(|(id, value)| id == &target.control_id && value == &target.value)
    {
        return Ok(state);
    }
    let refresh = tick.keep_alive_ms.is_some_and(|interval| {
        state.confirmed_write.as_ref().is_none_or(|(id, last)| {
            id != &target.control_id || last.elapsed() >= Duration::from_millis(interval.into())
        })
    });
    if !refresh && readings.get(&target.control_id) == Some(&target.value) {
        return Ok(state);
    }
    if POWER_EPOCH.load(Ordering::Acquire) != power_epoch {
        return Err(cancelled());
    }
    let receipt = device::run_with_deadline(
        transport,
        wasm,
        model,
        output,
        Operation::Write,
        Some(target.value.clone()),
        true,
        cancel,
        deadline,
    )?;
    let scope = match receipt {
        None => None,
        Some(device::ControlResult::Submitted { scope }) => Some(scope),
        _ => return Err(offline()),
    };
    if tick.reply_only {
        state.last_reply_target = Some((target.control_id, target.value));
        return Ok(state);
    }
    state.pending = Some(Pending {
        control: target.control_id,
        target: target.value,
        scope,
        sent_at: Instant::now(),
    });
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mijia_plugin_contract::automation::{Metric, Sample};

    struct Cooler {
        target: u16,
        writes: u32,
        eva: bool,
    }

    fn frame(command: u8, values: &[u8]) -> Vec<u8> {
        let mut frame = vec![0x5a, 0xa5, command, values.len() as u8 + 2];
        frame.extend_from_slice(values);
        frame.push(frame[2..].iter().copied().fold(0, u8::wrapping_add));
        frame
    }

    impl device::Transport for Cooler {
        fn is_gatt(&self) -> bool {
            true
        }
        fn exchange(
            &mut self,
            _: package::Direction,
            _: u8,
            _: usize,
            _: &[u8],
            _: Instant,
            _: &CancellationToken,
        ) -> Result<Vec<u8>> {
            panic!("fixture is GATT only");
        }
        fn gatt(
            &mut self,
            channel: &mijia_plugin_contract::gatt::Channel,
            data: &[u8],
            _: bool,
            _: Instant,
            cancel: &CancellationToken,
        ) -> Result<Vec<u8>> {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            Ok(match channel.id.as_str() {
                "pulse" => {
                    let [low, high] = self.target.to_le_bytes();
                    frame(0xef, &[0x60, 1, 0, 0x34, 8, low, high])
                }
                "variant-query" => vec![],
                "variant-reply" => frame(9, &[if self.eva { 2 } else { 0xff }]),
                "fan-send" => {
                    self.target = u16::from_le_bytes([data[4], data[5]]);
                    self.writes += 1;
                    vec![]
                }
                "fan-reply" => frame(0x21, &[1]),
                _ => panic!("unexpected channel"),
            })
        }
    }

    #[test]
    #[ignore = "requires the independently built Flydigi ZIP"]
    fn flydigi_tick_writes_only_confirmed_standard_device_then_waits_for_readback() {
        let data = std::fs::read(std::env::var_os("MIJIA_TEST_GATT_PACKAGE").unwrap()).unwrap();
        let package = package::parse(&data).unwrap();
        let model = &package.manifest.devices[0];
        let mut tick = model.tick.clone().unwrap();
        tick.keep_alive_ms = None;
        let epoch = POWER_EPOCH.load(Ordering::Acquire);
        let cancel = CancellationToken::new();
        let locals = BTreeMap::from([
            ("thermal-mode".into(), Value::from(2)),
            (
                "thermal-curve".into(),
                serde_json::json!([1300, 1400, 1600, 1800, 2300, 2600, 3000, 3300]),
            ),
        ]);
        let sensors = BTreeMap::from([(
            Metric::CpuTemperature,
            Sample {
                value: 75,
                source: "mock",
                unit: "°C",
                sampled_at: 0,
            },
        )]);
        let run = |device: &mut Cooler, token: &CancellationToken, telemetry, pending| {
            cycle(
                device,
                &package.adapter,
                model,
                &tick,
                "default",
                telemetry,
                locals.clone(),
                token,
                Instant::now() + Duration::from_secs(3),
                epoch,
                pending,
            )
        };
        let mut device = Cooler {
            target: 2100,
            writes: 0,
            eva: false,
        };

        let first = run(&mut device, &cancel, sensors.clone(), CycleState::default()).unwrap();
        assert_eq!(first.pending.as_ref().unwrap().target, 2300);
        assert_eq!((device.target, device.writes), (2300, 1));
        device.target = 2100;
        let pending = run(&mut device, &cancel, sensors.clone(), first).unwrap();
        assert!(pending.pending.is_some());
        assert_eq!(
            device.writes, 1,
            "a stale live reading must never replay a write"
        );
        device.target = 2300;
        let confirmed = run(&mut device, &cancel, sensors.clone(), pending).unwrap();
        assert!(confirmed.pending.is_none());
        assert!(run(&mut device, &cancel, sensors.clone(), confirmed)
            .unwrap()
            .pending
            .is_none());
        assert!(run(&mut device, &cancel, BTreeMap::new(), CycleState::default()).is_err());
        device.eva = true;
        assert!(run(&mut device, &cancel, sensors.clone(), CycleState::default()).is_err());
        cancel.cancel();
        assert!(run(&mut device, &cancel, sensors, CycleState::default()).is_err());
        assert_eq!(device.writes, 1);
    }
}
