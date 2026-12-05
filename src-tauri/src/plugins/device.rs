use super::{
    package::{Control, Direction, Guest, Kind, Model, Operation, Probe, Selector, Step},
    AppError, Result,
};
use serde::Serialize;
use serde_json::Value;
use std::{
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
    fn hid_product_id(&self) -> Option<u16> {
        None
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
    if !control.accepts(&value)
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
    run_until(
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
    };
    let mut sent_write = false;
    let mut received_data = false;
    for iteration in 0..=64 {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        if Instant::now() >= deadline {
            return Err(AppError::new("timeout", "外设请求已超时。", true));
        }
        match guest.step(&request)? {
            Step::Exchange { .. } if iteration == 64 => return Err(offline()),
            Step::Exchange {
                direction,
                id,
                length,
                data,
            } => {
                if direction.sends() && !send_allowed {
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
            Step::ScopedValue {
                value,
                options,
                scope,
            } if operation == Operation::Read && received_data => {
                return observation(control, value, options, Some(scope)).map(Some);
            }
            Step::ScopedSubmitted { scope }
                if operation == Operation::Write && sent_write && qualified_scope(&scope) =>
            {
                return Ok(Some(ControlResult::Submitted { scope }));
            }
            Step::Submitted if operation == Operation::Write && sent_write => return Ok(None),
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
