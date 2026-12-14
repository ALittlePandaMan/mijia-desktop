use crate::{
    error::{AppError, Result},
    models::{Device, DevicePanel, Property, Service},
    spec,
    washer_programs::{ProgramDraft, ProgramPlan, ProgramWrite, PublishedWasher},
    washer_runtime,
};
use serde_json::{json, Value};

pub(crate) fn device_kind(device: &Device) -> bool {
    matches!(
        device.model.as_str(),
        "mibx2.washer.v10"
            | "mibx2.washer.v10d"
            | "mibx2.washer.x11"
            | "mibx2.washer.x17"
            | "mibx2.washer.x20"
            | "mibx2.washer.x26"
            | "mibx2.washer.x01es"
            | "mibx2.washer.x01eu"
            | "mibx5.washer.s15"
            | "mibx5.washer.s19"
            | "mibx5.washer.v05"
            | "mibx5.washer.x06"
            | "mibx5.washer.x061"
            | "mibx5.washer.x13"
            | "mibx5.washer.x15"
            | "mibx5.washer.x15d"
            | "mibx5.washer.x23d"
            | "mibx5.washer.x24"
            | "mibx5.washer.x31j"
            | "midjd4.washer.s14"
            | "midjd4.washer.s21"
    )
}

fn label(service: &Service) -> Option<&'static str> {
    match service.description.trim().to_ascii_lowercase().as_str() {
        "upper drum" => Some("upper"),
        "lower drum" => Some("lower"),
        "left drum" => Some("left"),
        "right drum" => Some("right"),
        _ => None,
    }
}

pub(crate) fn drums(panel: &DevicePanel) -> Vec<&Service> {
    if !washer_runtime::is_washer(panel)
        || panel.unsupported_reason.is_some()
        || panel.route_did.is_some()
    {
        return vec![];
    }
    let drums: Vec<_> = panel
        .services
        .iter()
        .filter(|service| service.name == "washer" && label(service).is_some())
        .collect();
    let mut labels: Vec<_> = drums.iter().filter_map(|s| label(s)).collect();
    labels.sort_unstable();
    if !matches!(
        labels.as_slice(),
        ["lower", "upper"] | ["left", "right"] | ["left", "lower", "right"]
    ) || drums.iter().any(|s| {
        s.siid == 0
            || panel.services.iter().filter(|o| o.siid == s.siid).count() != 1
            || property(s, "status")
                .is_none_or(|p| !p.access.iter().any(|a| a == "read") || p.value_list.is_none())
    }) {
        return vec![];
    }
    drums
}

fn property<'a>(service: &'a Service, name: &str) -> Option<&'a Property> {
    crate::dryer::property(service, name)
}

fn live(p: &Property) -> Option<&Value> {
    washer_runtime::live_value(p)
}

pub(crate) fn published(draft: &ProgramDraft) -> Option<PublishedWasher> {
    match draft.program.split_once('-')?.0 {
        "published" => Some(PublishedWasher::Single),
        "drum" => Some(PublishedWasher::Drum),
        _ => None,
    }
}

fn single_drum(panel: &DevicePanel) -> Option<&Service> {
    if !washer_runtime::is_washer(panel) || panel.unsupported_reason.is_some() || panel.route_did.is_some() {
        return None;
    }
    if !drums(panel).is_empty() { return None; }
    let mut services = panel.services.iter().filter(|s| s.name == "washer" && property(s, "on").is_some()
        && property(s, "mode").is_some() && crate::dryer::action(s, "start-wash").is_some());
    let s = services.next()?;
    let status = property(s, "status")?;
    let on = property(s, "on")?;
    (services.next().is_none() && s.siid > 0
        && panel.services.iter().filter(|item| item.siid == s.siid).count() == 1
        && on.format == "bool" && on.access.iter().any(|a| a == "write")
        && status.value_list.is_some()
        && crate::dryer::action(s, "start-wash").is_some())
        .then_some(s)
}

fn service_for_draft<'a>(panel: &'a DevicePanel, draft: &ProgramDraft) -> Result<(&'a Service, u32, u32)> {
    let invalid = || AppError::invalid("程序与当前洗衣筒的规格不匹配。");
    let single = published(draft).ok_or_else(invalid)? == PublishedWasher::Single;
    let prefix = if single { "published-" } else { "drum-" };
    let mut parts = draft.program.strip_prefix(prefix).ok_or_else(invalid)?.split('-');
    let mut next = || parts.next().and_then(|v| v.parse::<u32>().ok()).ok_or_else(invalid);
    let (siid, piid, mode) = (next()?, next()?, next()?);
    if parts.next().is_some() { return Err(invalid()); }
    let service = if single { single_drum(panel) } else { drums(panel).into_iter().find(|s| s.siid == siid) };
    Ok((service.filter(|s| s.siid == siid).ok_or_else(invalid)?, piid, mode))
}

pub(crate) fn preflight_params(panel: &DevicePanel, draft: &ProgramDraft) -> Result<Vec<Value>> {
    let (selected, _, _) = service_for_draft(panel, draft)?;
    let master = power(panel).map(|p| p.siid);
    let peers = drums(panel);
    Ok(panel.services.iter().flat_map(|service| {
        let peer = peers.iter().any(|p| p.siid == service.siid);
        service.properties.iter().filter(move |p| p.access.iter().any(|a| a == "read") && (
            service.siid == selected.siid && (matches!(p.name.as_str(), "status" | "mode" | "fault" | "door-state" | "reservation-wash-status" | "reservation-left-time")
                || draft.values.contains_key(&p.name))
            || master == Some(service.siid) && matches!(p.name.as_str(), "on" | "fault")
            || peer && p.name == "status"
            || (service.siid == selected.siid || master == Some(service.siid)
                || matches!(service.name.as_str(), "physical-controls-locked" | "recommended-standard"))
                && safety_property(&p.name)
        ))
    }).map(|p| json!({"did":panel.control_did(),"siid":p.siid,"piid":p.piid})).collect())
}

fn safety_property(name: &str) -> bool {
    matches!(name, "physical-controls-locked" | "current-physical-control-lock" | "child-lock" |
        "remote-controllable" | "child-protected-enabled" | "child-protected-status")
}

pub(crate) fn power(panel: &DevicePanel) -> Option<&Property> {
    let mut matches = panel
        .services
        .iter()
        .filter(|s| s.name == "washer" && label(s).is_none())
        .filter_map(|s| {
            property(s, "on")
                .filter(|p| p.format == "bool" && p.access.iter().any(|a| a == "write"))
        });
    let power = matches.next()?;
    (matches.next().is_none()
        && panel
            .services
            .iter()
            .filter(|s| s.siid == power.siid)
            .count()
            == 1)
        .then_some(power)
}

fn available(panel: &DevicePanel, service: &Service, starting: bool, single: bool) -> bool {
    let master = power(panel).and_then(|p| panel.services.iter().find(|s| s.siid == p.siid));
    let no_fault = |p: &Property| live(p).and_then(Value::as_u64) == Some(0);
    let safe_fault_state = match property(service, "fault") {
        Some(fault) => no_fault(fault),
        None => single && !service.properties.iter().any(|p| p.name == "fault")
            && property(service, "status").and_then(|p| p.value_list.as_ref())
                .is_some_and(|l| l.iter().any(|c| matches!(c.description.trim().to_ascii_lowercase().as_str(), "fault" | "error" | "error stop"))),
    };
    if !safe_fault_state
        || master
            .and_then(|s| property(s, "fault"))
            .is_some_and(|p| !no_fault(p))
    {
        return false;
    }
    let settings = panel.services.iter().filter(|s| {
        s.siid == service.siid
            || master.is_some_and(|m| m.siid == s.siid)
            || matches!(
                s.name.as_str(),
                "physical-controls-locked" | "recommended-standard"
            )
    });
    settings
        .clone()
        .flat_map(|s| &s.properties)
        .filter(|p| p.access.iter().any(|a| a == "read"))
        .all(|p| match p.name.as_str() {
            "physical-controls-locked" | "current-physical-control-lock" | "child-lock" => {
                live(p).and_then(Value::as_bool) == Some(false)
            }
            "remote-controllable" => live(p).and_then(Value::as_bool) == Some(true),
            _ => true,
        })
        && settings.clone().all(|s| {
            property(s, "child-protected-enabled").is_none_or(|p| {
                match live(p).and_then(Value::as_bool) {
                    Some(false) => true,
                    Some(true) => {
                        property(s, "child-protected-status")
                            .or_else(|| property(service, "child-protected-status"))
                            .and_then(live)
                            .and_then(Value::as_bool)
                            == Some(true)
                    }
                    None => false,
                }
            })
        })
        && (!starting
            || single && !service.properties.iter().any(|p| p.name == "door-state")
            || property(service, "door-state")
                .and_then(washer_runtime::choice)
                .is_some_and(|meaning| {
                    matches!(
                        meaning.to_ascii_lowercase().as_str(),
                        "closed" | "closed and can be opened" | "closed and can not be opened"
                    )
                }))
}

pub(crate) fn runtime_allowed(panel: &DevicePanel, service: &Service, key: &str) -> bool {
    available(panel, service, key == "resume", false)
}

pub(crate) fn ready(device: &Device, panel: &DevicePanel, siid: u32, single: bool) -> Result<bool> {
    let unavailable = || AppError::new("stateUnavailable", "洗衣筒当前状态无法确认。", true);
    if (!device_kind(device) && !single && !crate::washer::supports_metadata(device))
        || device.unsupported_reason.is_some()
        || device.spec_type.as_ref().is_some_and(|typ| panel.spec_type.as_ref() != Some(typ))
        || device.did != panel.did
        || device.model != panel.model
        || !device.online
        || device.shared_read_only
        || device.split_route.is_some()
    {
        return Err(AppError::stale());
    }
    let drums = if single { single_drum(panel).into_iter().collect() } else { drums(panel) };
    let service = drums
        .iter()
        .find(|s| s.siid == siid)
        .ok_or_else(unavailable)?;
    let state = |s: &Service| property(s, "status").and_then(washer_runtime::live_state);
    let on = power(panel)
        .and_then(live)
        .and_then(Value::as_bool)
        .ok_or_else(unavailable)?;
    if !matches!(state(service), Some("idle" | "off" | "completed"))
        || !available(panel, service, true, single)
        || (!on
            && drums
                .iter()
                .any(|s| !matches!(state(s), Some("idle" | "off" | "completed"))))
    {
        return Err(unavailable());
    }
    Ok(on)
}

fn unique_choice<'a>(p: &'a Property, labels: &[&str]) -> Option<&'a Value> {
    let list = p.value_list.as_ref()?;
    let mut found = list.iter().filter(|item| {
        labels.iter().any(|label| item.description.trim().eq_ignore_ascii_case(label))
    });
    let value = &found.next()?.value;
    (found.next().is_none() && value.is_i64()
        && list.iter().filter(|other| spec::values_equal(value, &other.value)).count() == 1)
        .then_some(value)
}

pub(crate) fn prepare(panel: &DevicePanel, draft: &ProgramDraft, now_ms: u64) -> Result<ProgramPlan> {
    let invalid = || AppError::invalid("程序与当前洗衣筒的规格不匹配。");
    let (s, piid, program) = service_for_draft(panel, draft)?;
    let siid = s.siid;
    let writable = |p: &Property| {
        p.access.iter().any(|a| a == "write") && p.access.iter().any(|a| a == "read")
    };
    let mode = property(s, "mode")
        .filter(|p| p.piid == piid && writable(p))
        .ok_or_else(invalid)?;
    let value = json!(program);
    let choices: Vec<_> = mode
        .value_list
        .iter()
        .flatten()
        .filter(|c| c.value == value)
        .collect();
    if choices.len() != 1
        || choices[0].description.trim().is_empty()
        || matches!(
            choices[0].description.trim().to_ascii_lowercase().as_str(),
            "invalid" | "illegal" | "none" | "off" | "unselected" | "standby" | "idle"
                | "busy" | "running" | "pause" | "paused" | "wash paused" | "eoc"
                | "error" | "fault" | "appointment" | "delay" | "预约" | "关机" | "待机" | "故障"
        )
    {
        return Err(invalid());
    }
    spec::validate_value(mode, &value)?;
    let start = crate::dryer::action(s, "start-wash").ok_or_else(invalid)?;
    let mut writes = vec![ProgramWrite {
        siid,
        piid,
        value: value.clone(),
    }];
    let fields = [
        "target-temperature",
        "rinsh-times",
        "spin-speed",
        "soak-time",
    ];
    if draft
        .values
        .keys()
        .any(|key| !fields.contains(&key.as_str()))
    {
        return Err(invalid());
    }
    for name in fields {
        if let Some(target) = draft.values.get(name) {
            let p = property(s, name)
                .filter(|p| writable(p) && live(p).is_some())
                .ok_or_else(invalid)?;
            spec::validate_value(p, target)?;
            writes.push(ProgramWrite {
                siid,
                piid: p.piid,
                value: target.clone(),
            });
        }
    }
    let selector = property(s, "reservation-wash-status").filter(|p| writable(p));
    let reservation_minutes = if let Some(at) = draft.reservation_at {
        let remaining = at.checked_sub(now_ms).ok_or_else(invalid)?.div_ceil(60_000);
        let selector = selector.ok_or_else(invalid)?;
        let time = property(s, "reservation-left-time").filter(|p| writable(p)).ok_or_else(invalid)?;
        let status = property(s, "status").ok_or_else(invalid)?;
        if !(6..=1440).contains(&remaining)
            || !matches!(time.format.as_str(), "uint16" | "uint32" | "int16" | "int32")
            || time.unit.as_deref() != Some("minutes")
            || time.value_list.as_ref().is_some_and(|v| !v.is_empty())
            || !time.value_range.as_deref().is_some_and(|range| range.len() == 3
                && range.iter().all(|n| n.fract() == 0.0) && range[0] >= 0.0)
            || unique_choice(status, &["delay", "scheduled", "预约中"]).is_none()
            || unique_choice(selector, &["none"]).is_none()
        {
            return Err(invalid());
        }
        // These programs have no verified duration. Prefer start-time scheduling
        // if offered, matching the picker for this exact service.
        let kind = if selector.value_list.iter().flatten()
            .any(|v| v.description.trim().eq_ignore_ascii_case("start wash"))
        { "start wash" } else { "finish wash" };
        let choice = unique_choice(selector, &[kind]).ok_or_else(invalid)?;
        spec::validate_value(selector, choice)?;
        spec::validate_value(time, &json!(remaining))?;
        writes.push(ProgramWrite { siid, piid: selector.piid, value: choice.clone() });
        writes.push(ProgramWrite { siid, piid: time.piid, value: json!(remaining) });
        Some(remaining as u32)
    } else {
        if let Some(p) = selector {
            let none = unique_choice(p, &["none"]).ok_or_else(invalid)?;
            spec::validate_value(p, none)?;
            writes.push(ProgramWrite { siid, piid: p.piid, value: none.clone() });
        }
        None
    };
    Ok(ProgramPlan {
        did: panel.did.clone(),
        mode: value,
        writes,
        estimated_minutes: 0,
        reservation_minutes,
        start_siid: siid,
        start_aiid: start.aiid,
        published: published(draft),
    })
}
