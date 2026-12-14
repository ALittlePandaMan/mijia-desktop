use super::{
    package::{Control, Direction, Guest, Kind, Model, Operation, Probe, Selector, Step},
    AppError, Result,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU8, Ordering},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(super) struct Device {
    pub path: String,
    pub selector: Selector,
}

pub(super) trait Transport {
    fn is_gatt(&self) -> bool {
        false
    }
    fn is_serial(&self) -> bool {
        false
    }
    fn serial(
        &mut self,
        _: &mijia_plugin_contract::serial::Channel,
        _: &[u8],
        _: Instant,
        _: &CancellationToken,
    ) -> Result<Vec<u8>> {
        Err(denied())
    }

    fn is_local_http(&self) -> bool {
        false
    }
    fn local_http(
        &mut self,
        _: &mijia_plugin_contract::local_http::Channel,
        _: &[u8],
        _: Instant,
        _: &CancellationToken,
    ) -> Result<Vec<u8>> {
        Err(denied())
    }

    fn is_system(&self) -> bool {
        false
    }

    fn system(
        &mut self,
        _: &str,
        _: &mijia_plugin_contract::system::Channel,
        _: &Value,
        _: Instant,
        _: &CancellationToken,
    ) -> Result<Value> {
        Err(denied())
    }

    fn hid_product_id(&self) -> Option<u16> {
        None
    }

    fn gatt(
        &mut self,
        _: &mijia_plugin_contract::gatt::Channel,
        _: &[u8],
        _: bool,
        _: Instant,
        _: &CancellationToken,
    ) -> Result<Vec<u8>> {
        Err(denied())
    }

    fn exchange(
        &mut self,
        direction: Direction,
        id: u8,
        length: usize,
        data: &[u8],
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>>;
}

pub(super) fn offline() -> AppError {
    AppError::new("offline", "无法读取外设，请检查连接。", true)
}
pub(super) fn cancelled() -> AppError {
    AppError::new("staleContext", "外设连接已结束。", false)
}
fn denied() -> AppError {
    AppError::new("permissionDenied", "此插件未获准发送该类报文。", false)
}

#[derive(Serialize)]
pub(super) struct Observed {
    pub value: Value,
    pub options: Option<Vec<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<mijia_plugin_contract::package::NumericRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum ControlResult {
    Reading(Observed),
    Submitted { scope: String },
}

impl ControlResult {
    pub fn into_observed(self) -> Option<Observed> {
        match self {
            Self::Reading(observed) => Some(observed),
            Self::Submitted { .. } => None,
        }
    }
}

fn qualified_scope(scope: &str) -> bool {
    super::package::identifier(scope)
}

fn observation(
    control: &Control,
    value: Value,
    options: Option<Vec<i32>>,
    scope: Option<String>,
) -> Result<ControlResult> {
    if control.live_range || !control.accepts(&value)
        || scope
            .as_deref()
            .is_some_and(|scope| !qualified_scope(scope))
        || options.as_ref().is_some_and(|options| {
            control.kind != Kind::Enum
                || options.len() > control.options.len()
                || options.iter().enumerate().any(|(index, option)| {
                    options[..index].contains(option) || !control.accepts(&(*option).into())
                })
        })
    {
        return Err(offline());
    }
    Ok(ControlResult::Reading(Observed {
        value,
        options,
        range: None,
        scope,
    }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    model_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    hid_product_id: Option<u16>,
    sequence_seed: u8,
    operation: Operation,
    control_id: &'a str,
    value: &'a Option<Value>,
    replies: Vec<Vec<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    configuration: Option<&'a BTreeMap<String, Value>>,
}

pub(super) fn run(
    transport: &mut impl Transport,
    wasm: &[u8],
    model: &Model,
    control: &Control,
    operation: Operation,
    value: Option<Value>,
    send_allowed: bool,
    cancel: &CancellationToken,
) -> Result<Option<ControlResult>> {
    run_with_deadline(
        transport,
        wasm,
        model,
        control,
        operation,
        value,
        send_allowed,
        cancel,
        Instant::now() + Duration::from_secs(8),
    )
}

pub(super) fn run_with_deadline(
    transport: &mut impl Transport,
    wasm: &[u8],
    model: &Model,
    control: &Control,
    operation: Operation,
    value: Option<Value>,
    send_allowed: bool,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Result<Option<ControlResult>> {
    run_configured(
        transport,
        wasm,
        model,
        control,
        operation,
        value,
        send_allowed,
        cancel,
        deadline,
        None,
    )
}

pub(super) fn run_configured(
    transport: &mut impl Transport,
    wasm: &[u8],
    model: &Model,
    control: &Control,
    operation: Operation,
    value: Option<Value>,
    send_allowed: bool,
    cancel: &CancellationToken,
    deadline: Instant,
    configuration: Option<&BTreeMap<String, Value>>,
) -> Result<Option<ControlResult>> {
    if operation == Operation::Write {
        let target = value
            .as_ref()
            .filter(|value| control.accepts(value))
            .ok_or_else(denied)?;
        if control.live_range {
            let actual = run_until(transport, wasm, model, control, Operation::Read, None,
                send_allowed, cancel, deadline, None)?
                .and_then(ControlResult::into_observed)
                .and_then(|reading| reading.range)
                .ok_or_else(denied)?;
            if !target.as_i64().is_some_and(|value| actual.contains(value)) {
                return Err(denied());
            }
        }
        let (minimum, maximum) = control.bound_controls();
        if minimum.is_some() || maximum.is_some() {
            let mut resolve = |id: Option<&str>, default| -> Result<i64> {
                let Some(id) = id else {
                    return Ok(default);
                };
                let source = model
                    .controls
                    .iter()
                    .find(|c| c.id == id)
                    .ok_or_else(denied)?;
                run_until(
                    transport,
                    wasm,
                    model,
                    source,
                    Operation::Read,
                    None,
                    send_allowed,
                    cancel,
                    deadline,
                    None,
                )?
                .and_then(ControlResult::into_observed)
                .and_then(|reading| reading.value.as_i64())
                .ok_or_else(denied)
            };
            let lower = resolve(minimum, i64::MIN)?;
            let upper = if minimum == maximum {
                lower
            } else {
                resolve(maximum, i64::MAX)?
            };
            let in_bounds = |value: &Value| {
                value
                    .as_i64()
                    .is_some_and(|value| (lower..=upper).contains(&value))
            };
            if !target
                .as_array()
                .map_or_else(|| in_bounds(target), |points| points.iter().all(in_bounds))
            {
                return Err(denied());
            }
        }
    }
    run_until(
        transport,
        wasm,
        model,
        control,
        operation,
        value,
        send_allowed,
        cancel,
        deadline,
        configuration,
    )
}

pub(super) fn identify(
    transport: &mut impl Transport,
    wasm: &[u8],
    probe: &Probe,
    cancel: &CancellationToken,
) -> Result<String> {
    let model = Model {
        id: probe.id.clone(),
        name: String::new(),
        interfaces: Vec::new(),
        ble_gatt: None,
        tick: None,
        ticks: Default::default(),
        system: None,
        local_http: None,
        serial: None,
        reports: probe.reports.clone(),
        report_profile: None,
        controls: Vec::new(),
        probe: None,
        device_type: None,
        connection: None,
        bluetooth_names: Vec::new(),
    };
    let control = Control {
        id: "identify".into(),
        label: String::new(),
        kind: Kind::Reading,
        unit: None,
        ranges: Vec::new(),
        options: Vec::new(),
        curve: None,
        palette: None,
        minimum_control: None,
        maximum_control: None,
        live_range: false,
        metric: None,
        host_info: None,
        local_default: None,
        configuration: Vec::new(),
    };
    run_until(
        transport,
        wasm,
        &model,
        &control,
        Operation::Read,
        None,
        true,
        cancel,
        Instant::now() + Duration::from_millis(1500),
        None,
    )?
    .and_then(ControlResult::into_observed)
    .and_then(|observed| observed.value.as_str().map(str::to_owned))
    .filter(|id| super::package::identifier(id))
    .ok_or_else(offline)
}

fn run_until(
    transport: &mut impl Transport,
    wasm: &[u8],
    model: &Model,
    control: &Control,
    operation: Operation,
    value: Option<Value>,
    send_allowed: bool,
    cancel: &CancellationToken,
    deadline: Instant,
    configuration: Option<&BTreeMap<String, Value>>,
) -> Result<Option<ControlResult>> {
    static NEXT_SEQUENCE: AtomicU8 = AtomicU8::new(0);
    let mut guest = Guest::new(wasm)?;
    let mut request = Request {
        model_id: &model.id,
        hid_product_id: transport.hid_product_id(),
        sequence_seed: NEXT_SEQUENCE.fetch_add(17, Ordering::Relaxed),
        operation,
        control_id: &control.id,
        value: &value,
        replies: Vec::new(),
        configuration,
    };
    let mut sent_write = false;
    let mut got_write_reply = false;
    let mut received_data = false;
    // Configured GATT actions can transfer a bounded multi-frame update.
    let max_exchanges = if configuration.is_some() && transport.is_gatt() {
        80
    } else {
        64
    };
    for iteration in 0..=max_exchanges {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        if Instant::now() >= deadline {
            return Err(AppError::new("timeout", "外设请求已超时。", true));
        }
        match guest.step(&request)? {
            Step::Exchange { .. } | Step::GattExchange { .. } | Step::SystemExchange { .. } | Step::LocalHttpExchange { .. } | Step::SerialExchange { .. }
                if iteration == max_exchanges =>
            {
                return Err(offline())
            }
            Step::SerialExchange { channel, data } => {
                use mijia_plugin_contract::serial::Direction as SerialDirection;
                let channel = model.serial.as_ref().filter(|_| transport.is_serial())
                    .and_then(|serial| serial.channels.get(&channel))
                    .filter(|channel| channel.control == control.id && channel.operation == operation)
                    .ok_or_else(denied)?;
                let sends = channel.direction == SerialDirection::Write;
                if sends && (!send_allowed || data.len() != channel.length || !data.starts_with(&channel.prefix))
                    || !sends && !data.is_empty()
                {
                    return Err(denied());
                }
                let reply = transport.serial(channel, &data, deadline, cancel)?;
                if sends {
                    if !reply.is_empty() { return Err(offline()); }
                    sent_write |= operation == Operation::Write;
                } else {
                    if reply.len() != channel.length || !reply.starts_with(&channel.prefix) { return Err(offline()); }
                    received_data = true;
                }
                request.replies.push(reply);
            }
            Step::LocalHttpExchange { channel, data } => {
                let channel = model.local_http.as_ref().filter(|_| transport.is_local_http())
                    .and_then(|http| http.channels.get(&channel))
                    .filter(|channel| channel.control == control.id && channel.operation == operation)
                    .ok_or_else(denied)?;
                if data.len() > channel.max_request
                    || operation == Operation::Write && (
                        !send_allowed || sent_write
                            || !serde_json::from_slice::<Value>(&data).is_ok_and(|body| body.is_object())
                    )
                {
                    return Err(denied());
                }
                let reply = transport.local_http(channel, &data, deadline, cancel)?;
                if reply.len() > channel.max_response { return Err(offline()); }
                sent_write |= operation == Operation::Write;
                received_data |= operation == Operation::Read && !reply.is_empty();
                request.replies.push(reply);
            }
            Step::SystemExchange { channel, value } => {
                let binding = model
                    .system
                    .as_ref()
                    .filter(|_| transport.is_system())
                    .and_then(|system| system.channels.get(&channel))
                    .filter(|binding| {
                        binding.control == control.id
                            && (binding.operation == operation
                                || (binding.preflight && binding.operation == Operation::Read && !sent_write))
                    })
                    .ok_or_else(denied)?;
                match binding.operation {
                    Operation::Read if !value.is_null() => return Err(denied()),
                    Operation::Write if !send_allowed || request.value.as_ref() != Some(&value) => {
                        return Err(denied())
                    }
                    Operation::Write if sent_write => return Err(denied()),
                    _ => {}
                }
                let reply = match transport.system(&channel, binding, &value, deadline, cancel) {
                    Err(error) if binding.fallback_on_unavailable
                        && binding.operation == Operation::Read
                        && error.kind == "pluginSystemUnavailable"
                        && !cancel.is_cancelled()
                        && Instant::now() < deadline => Value::Null,
                    result => result?,
                };
                let reply = serde_json::to_vec(&reply).map_err(|_| offline())?;
                if reply.len() > 2048 {
                    return Err(offline());
                }
                sent_write |= binding.operation == Operation::Write;
                received_data |= operation == Operation::Read;
                request.replies.push(reply);
            }
            Step::GattExchange {
                channel,
                data,
                after_write,
            } => {
                use mijia_plugin_contract::gatt::GattDirection;
                let channel = model
                    .ble_gatt
                    .as_ref()
                    .filter(|_| transport.is_gatt())
                    .and_then(|gatt| gatt.channels.iter().find(|item| item.id == channel))
                    .filter(|item| item.operations.contains(&operation))
                    .ok_or_else(denied)?;
                let sends = channel.direction.sends();
                if (after_write && channel.direction != GattDirection::Notify)
                    || (sends
                        && (!send_allowed
                            || data.len() > channel.max_length
                            || !data.starts_with(&channel.prefix)))
                    || (!sends && !data.is_empty())
                {
                    return Err(denied());
                }
                let reply = transport.gatt(channel, &data, after_write, deadline, cancel)?;
                if sends {
                    if !reply.is_empty() {
                        return Err(offline());
                    }
                    if !channel.operations.contains(&Operation::Read) {
                        sent_write = true;
                    }
                    got_write_reply = false;
                } else {
                    if reply.is_empty()
                        || reply.len() > channel.max_length
                        || !reply.starts_with(&channel.prefix)
                    {
                        return Err(offline());
                    }
                    received_data = true;
                    got_write_reply |= after_write && sent_write;
                }
                request.replies.push(reply);
            }
            Step::Exchange {
                direction,
                id,
                length,
                data,
            } => {
                if transport.is_system()
                    || transport.is_local_http()
                    || transport.is_serial()
                    || transport.is_gatt()
                    || direction.sends() && !send_allowed
                {
                    return Err(denied());
                }
                let allowed = model.reports.iter().filter(|r| {
                    r.direction == direction
                        && r.id == id
                        && r.length == length
                        && r.operations.contains(&operation)
                        && (!direction.sends()
                            || data.len() == length
                                && data.first() == Some(&id)
                                && data[1..].starts_with(&r.prefix))
                });
                let mut allowed = allowed.peekable();
                if allowed.peek().is_none() || (!direction.sends() && !data.is_empty()) {
                    return Err(denied());
                }
                let reply = transport.exchange(direction, id, length, &data, deadline, cancel)?;
                if direction.sends() {
                    if !reply.is_empty() {
                        return Err(offline());
                    }
                    sent_write |= allowed.any(|r| !r.operations.contains(&Operation::Read));
                } else {
                    if reply.len() != length || reply.first() != Some(&id) {
                        return Err(offline());
                    }
                    received_data = true;
                }
                request.replies.push(reply);
            }
            Step::Value { value, options } if operation == Operation::Read && received_data => {
                return observation(control, value, options, None).map(Some);
            }
            Step::RangeValue { value, min, max, step } if operation == Operation::Read && received_data && control.live_range => {
                let range = mijia_plugin_contract::package::NumericRange { min, max, step };
                let bounds = &control.ranges[0];
                if !range.valid() || !range.contains(i64::from(value))
                    || !bounds.contains(i64::from(min)) || !bounds.contains(i64::from(max))
                    || step % bounds.step != 0 {
                    return Err(offline());
                }
                return Ok(Some(ControlResult::Reading(Observed { value: value.into(),
                    options: None, range: Some(range), scope: None })));
            }
            Step::ScopedValue {
                value,
                options,
                scope,
            } if operation == Operation::Read && received_data => {
                return observation(control, value, options, Some(scope)).map(Some);
            }
            Step::ScopedSubmitted { scope }
                if operation == Operation::Write && sent_write && (!model.reply_only(&control.id) || got_write_reply) && qualified_scope(&scope) =>
            {
                return Ok(Some(ControlResult::Submitted { scope }));
            }
            Step::Submitted if operation == Operation::Write && sent_write
                && (!model.reply_only(&control.id) || got_write_reply) => return Ok(None),
            Step::Unavailable => {
                return Err(AppError::new(
                    "unsupported",
                    "设备或当前模式不支持此功能。",
                    false,
                ))
            }
            _ => return Err(offline()),
        }
    }
    Err(offline())
}

#[cfg(windows)]
pub(super) use super::windows::{enumerate, Native};

#[cfg(not(windows))]
pub(super) fn enumerate() -> Result<Vec<Device>> {
    Ok(Vec::new())
}

#[cfg(not(windows))]
pub(super) struct Native;
#[cfg(not(windows))]
impl Native {
    pub fn open(_: &Device, _: bool) -> Result<Self> {
        Err(AppError::new(
            "unsupported",
            "当前系统暂不支持外设连接。",
            false,
        ))
    }
}
#[cfg(not(windows))]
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
