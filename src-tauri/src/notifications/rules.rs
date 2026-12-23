use super::{
    catalog::{Kind, Signal},
    Selection,
};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Default)]
pub struct Report {
    pub index: u8,
    pub instant: bool,
    pub v3: bool,
    pub seconds: bool,
    pub time: u64,
    pub value: Value,
    pub retained: bool,
    pub duplicate: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Gas {
    Normal,
    Alarm,
    CarbonMonoxide,
    Natural,
}
#[derive(Default)]
struct Memory {
    stamp: u64,
    state: Option<bool>,
    gas: Option<Gas>,
    low: Option<bool>,
    high: Option<bool>,
    last_detection: Option<u64>,
    state_alert: Option<u64>,
    property_alert: Option<u64>,
    coarse_event: Option<(u64, bool, String)>,
}

impl Report {
    fn arguments_key(&self) -> String {
        // Empty arguments can be absent on one topic and [] on its counterpart.
        if self.value.is_null() || self.value.as_array().is_some_and(Vec::is_empty) {
            String::new()
        } else {
            super::hash(&self.value)
        }
    }
}

impl Memory {
    fn paired_copy(&mut self, msg: &Report) -> bool {
        // The reverse order is already rejected by the time watermark.
        // Pair one coarse event with at most one precise counterpart. Do
        // not apply a time-based cooldown to subsequent presses or alarms.
        if !msg.instant || msg.seconds {
            return false;
        }
        if self.coarse_event.as_ref().is_some_and(|(sec, v3, args)| {
            msg.time / 1000 == *sec && msg.v3 != *v3 && msg.arguments_key() == *args
        }) {
            self.coarse_event = None;
            self.stamp = msg.time;
            return true;
        }
        false
    }
}
#[derive(Default)]
pub struct Engine {
    state: HashMap<(String, u8), Memory>,
}
impl Engine {
    // Only the unindexed channel can use a cache row without an index.
    // Seed a fresh memory in isolation: no cache record can emit an alert,
    // mask a newer MQTT reading, or advance the live ordering watermark.
    pub(super) fn seed(
        &mut self,
        key: String,
        s: &Signal,
        rule: &Selection,
        value: Value,
        time: u64,
    ) {
        if s.event() || !s.readable || time == 0 {
            return;
        }
        let m = self.state.entry((key, 0)).or_default();
        if m.stamp > time
            || m.state.is_some()
            || m.gas.is_some()
            || m.low.is_some()
            || m.high.is_some()
        {
            return;
        }
        match &s.kind {
            Kind::State(on, off) => {
                m.state = if on.contains(&value) {
                    Some(true)
                } else if off.contains(&value) {
                    Some(false)
                } else {
                    None
                };
            }
            Kind::Gas(codes) => m.gas = codes.classify(&value),
            Kind::Threshold(_) => {
                if let (Some(v), Some([min, max])) = (value.as_f64(), s.range) {
                    if (min..=max).contains(&v) {
                        m.low = rule.low.map(|l| v <= l);
                        m.high = rule.high.map(|h| v >= h);
                    }
                }
            }
            _ => {}
        }
    }

    // Preserve ordering and camera cooldown across a connection break.
    pub fn reconnect(&mut self) {
        for m in self.state.values_mut() {
            m.state = None;
            m.gas = None;
            m.property_alert = None;
            m.coarse_event = None;
            m.low = None;
            m.high = None
        }
    }
    pub fn check(
        &mut self,
        key: String,
        s: &Signal,
        rule: &Selection,
        msg: &Report,
        now: u64,
        start: u64,
    ) -> Option<String> {
        // Reconnect starts a new baseline. Explicit device time wins over receipt time.
        if msg.retained
            || msg.duplicate
            || msg.time == 0
            || msg.time < start
            || msg.time > now.saturating_add(5000)
            || now.saturating_sub(msg.time) > 60_000
        {
            return None;
        }
        let m = self.state.entry((key, msg.index)).or_default();
        // A property may establish the initial baseline at exactly the
        // instant of a fresh alarm. It must not mask the explicit event.
        let paired = msg.instant && s.event_iid.is_some() && !s.event();
        if msg.time < m.stamp {
            return None;
        }
        if m.paired_copy(msg) {
            if paired {
                m.state_alert = Some(msg.time);
            }
            return None;
        }
        if msg.time == m.stamp && !paired {
            return None;
        }
        let mut label = s.label.as_str();
        let extra = match &s.kind {
            Kind::State(..) | Kind::Gas(_) if paired => {
                m.stamp = msg.time;
                if matches!(s.kind, Kind::Gas(_)) {
                    if matches!(m.gas, None | Some(Gas::Normal)) {
                        m.gas = Some(Gas::Alarm);
                    }
                } else {
                    m.state = Some(true);
                }
                // A seconds-resolution property and a millisecond event may
                // describe the same edge. Never cool down distinct events.
                // Consume the matching property even on an exact timestamp
                // match, so a second explicit alert is not swallowed.
                let same_edge = m.property_alert.take().is_some_and(|t| msg.time - t < 1000);
                if same_edge || m.state_alert == Some(msg.time) {
                    if same_edge && msg.seconds {
                        m.coarse_event = Some((msg.time / 1000, msg.v3, msg.arguments_key()));
                    }
                    m.state_alert = Some(msg.time);
                    return None;
                }
                String::new()
            }
            Kind::Gas(codes) => {
                let new = codes.classify(&msg.value)?;
                m.stamp = msg.time;
                if new == Gas::Normal {
                    m.property_alert = None;
                    m.gas = Some(new);
                    return None;
                }
                // A generic alarm cannot replace a known gas, and an event-first
                // alarm gains its specific gas silently on the paired property.
                if new == Gas::Alarm && matches!(m.gas, Some(Gas::Natural | Gas::CarbonMonoxide)) {
                    return None;
                }
                let previous = m.gas.replace(new)?;
                if previous == new || previous == Gas::Alarm {
                    return None;
                }
                label = match new {
                    Gas::CarbonMonoxide => "一氧化碳泄漏报警",
                    Gas::Natural => "天然气泄漏报警",
                    _ => label,
                };
                m.property_alert = Some(msg.time);
                String::new()
            }
            Kind::State(on, off) => {
                let new = if on.contains(&msg.value) {
                    true
                } else if off.contains(&msg.value) {
                    false
                } else {
                    return None;
                };
                m.stamp = msg.time;
                if !new {
                    m.property_alert = None;
                }
                if m.state.replace(new) != Some(false) || !new {
                    return None;
                }
                m.property_alert = Some(msg.time);
                String::new()
            }
            Kind::Threshold(h) => {
                let v = msg.value.as_f64()?;
                let [a, b] = s.range?;
                if !(a..=b).contains(&v) {
                    return None;
                }
                m.stamp = msg.time;
                let mut crossing = None;
                if let Some(l) = rule.low {
                    if v <= l {
                        if m.low == Some(false) {
                            crossing = Some("低至")
                        }
                        m.low = Some(true)
                    } else if m.low.is_none() || v >= (l + h).min(b) {
                        m.low = Some(false)
                    }
                }
                if let Some(r) = rule.high {
                    if v >= r {
                        if m.high == Some(false) {
                            crossing = Some("升至")
                        }
                        m.high = Some(true)
                    } else if m.high.is_none() || v <= (r - h).max(a) {
                        m.high = Some(false)
                    }
                }
                if s.low.is_some() && label.starts_with("低电量") {
                    label = label.trim_start_matches('低');
                }
                format!("{}{}{}", crossing?, v, s.unit)
            }
            Kind::Lock(pi, options) | Kind::Fault(pi, options) => {
                let mut args = msg.value.as_array()?.iter().filter(|v| v["piid"] == *pi);
                let code = args.next()?["value"].as_i64()?;
                if args.next().is_some() {
                    return None;
                }
                if !options.contains(&code) {
                    return None;
                }
                String::new()
            }
            Kind::Camera | Kind::Completion => {
                // Several vacuum firmwares publish completion, sweep and mop
                // as separate events in one burst, without a common task id.
                let interval = if s.kind == Kind::Completion {
                    5000
                } else {
                    60_000
                };
                m.stamp = msg.time;
                if m.last_detection
                    .is_some_and(|v| now.saturating_sub(v) < interval)
                {
                    return None;
                }
                String::new()
            }
            Kind::Event => String::new(),
        };
        m.stamp = msg.time;
        if msg.instant && msg.seconds {
            m.coarse_event = Some((msg.time / 1000, msg.v3, msg.arguments_key()));
        }
        if matches!(s.kind, Kind::State(..) | Kind::Gas(_)) {
            m.state_alert = Some(msg.time);
        } else if matches!(s.kind, Kind::Camera | Kind::Completion) {
            m.last_detection = Some(now);
        }
        Some(format!("{}{}", label, extra))
    }
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.state.retain(|(k, _), _| keep(k))
    }
}

impl super::catalog::GasCodes {
    fn classify(&self, value: &Value) -> Option<Gas> {
        if self.normal.contains(value) {
            Some(Gas::Normal)
        } else if self.co.contains(value) {
            Some(Gas::CarbonMonoxide)
        } else if self.natural.contains(value) {
            Some(Gas::Natural)
        } else if self.alarm.contains(value) {
            Some(Gas::Alarm)
        } else {
            None
        }
    }
}
