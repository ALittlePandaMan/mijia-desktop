use super::{
    catalog::{Kind, Signal},
    Selection,
};
use serde_json::Value;
use std::collections::HashMap;

pub struct Report {
    pub index: u8,
    pub instant: bool,
    pub time: u64,
    pub value: Value,
    pub retained: bool,
    pub duplicate: bool,
}
#[derive(Default)]
struct Memory {
    stamp: u64,
    state: Option<bool>,
    low: Option<bool>,
    high: Option<bool>,
    last_camera_alert: Option<u64>,
    state_alert: Option<u64>,
    property_alert: Option<u64>,
}
#[derive(Default)]
pub struct Engine {
    state: HashMap<(String, u8), Memory>,
}
impl Engine {
    // Preserve ordering and camera cooldown across a connection break.
    pub fn reconnect(&mut self) {
        for m in self.state.values_mut() {
            m.state = None;
            m.property_alert = None;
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
        let paired = msg.instant && s.event_iid.is_some();
        if msg.time < m.stamp || msg.time == m.stamp && !paired {
            return None;
        }
        let extra = match &s.kind {
            Kind::State(..) if paired => {
                m.stamp = msg.time;
                m.state = Some(true);
                // A seconds-resolution property and a millisecond event may
                // describe the same edge. Never cool down distinct events.
                // Consume the matching property even on an exact timestamp
                // match, so a second explicit alert is not swallowed.
                let same_edge = m.property_alert.take().is_some_and(|t| msg.time - t < 1000);
                if same_edge || m.state_alert == Some(msg.time) {
                    m.state_alert = Some(msg.time);
                    return None;
                }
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
            Kind::Online => {
                let v = msg.value.as_bool()?;
                m.stamp = msg.time;
                if m.state.replace(v)? == v {
                    return None;
                }
                if v {
                    "已上线".into()
                } else {
                    "已离线".into()
                }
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
                format!("{}{}{}", crossing?, v, s.unit)
            }
            Kind::Lock(pi, options) => {
                let args = msg.value.as_array()?;
                let code = args.iter().find(|v| v["piid"] == *pi)?["value"].as_i64()?;
                if !options.contains(&code) {
                    return None;
                }
                String::new()
            }
            Kind::Camera => {
                m.stamp = msg.time;
                if m.last_camera_alert
                    .is_some_and(|v| now.saturating_sub(v) < 60_000)
                {
                    return None;
                }
                String::new()
            }
            Kind::Event => String::new(),
        };
        m.stamp = msg.time;
        if matches!(s.kind, Kind::State(..)) {
            m.state_alert = Some(msg.time);
        } else if matches!(s.kind, Kind::Camera) {
            m.last_camera_alert = Some(now);
        }
        Some(format!("{}{}", s.label, extra))
    }
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.state.retain(|(k, _), _| keep(k))
    }
}
