use super::*;
use crate::models::Service;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) enum Kind {
    Battery,
    Filter,
    Composite,
    Ro,
    Hepa,
    MainBrush,
    SideBrush,
    Brush,
    Roller,
    Mop,
    DustBag,
    Detergent,
}
impl Kind {
    pub(super) fn filter(self) -> bool {
        matches!(self, Self::Filter | Self::Composite | Self::Ro | Self::Hepa)
    }
    pub(super) fn label(self) -> &'static str {
        use Kind::*;
        match self {
            Battery => "电池",
            Filter => "滤芯",
            Composite => "复合滤芯",
            Ro => "RO 滤芯",
            Hepa => "HEPA 滤网",
            MainBrush => "主刷",
            SideBrush => "边刷",
            Brush => "清洁刷",
            Roller => "滚刷",
            Mop => "拖布",
            DustBag => "尘袋",
            Detergent => "清洁液",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub(super) enum Unit {
    Percent,
    Days,
    Hours,
    Minutes,
    Liters,
    State,
}
pub(super) struct Slot {
    pub kind: Kind,
    pub reading: Option<Reading>,
    pub fields: Vec<(Property, Unit)>,
}

fn battery_state(label: &str) -> Option<Status> {
    match label.to_ascii_lowercase().as_str() {
        "fully" | "full" | "normal" | "normal-power" | "high" => Some(Status::Enough),
        "low" | "low-power" | "low battery" => Some(Status::Low),
        "exhausted" | "empty" => Some(Status::Empty),
        _ => None,
    }
}

pub(super) fn reading(
    p: &Property,
    unit: Unit,
    v: &Value,
    source: Source,
    updated_at: Option<u64>,
) -> Option<Reading> {
    spec::validate_value(p, v).ok()?;
    let (value, status) = if unit == Unit::State {
        let label = p
            .value_list
            .as_ref()?
            .iter()
            .find(|row| spec::values_equal(&row.value, v))?;
        (None, Some(battery_state(&label.description)?))
    } else {
        let n = v.as_f64()?;
        if n < 0. || !n.is_finite() || unit == Unit::Percent && n > 100. {
            return None;
        }
        (Some(n), None)
    };
    Some(Reading {
        value,
        status,
        unit,
        source,
        updated_at,
    })
}

fn battery(d: &Device, s: &Service, comment: &str) -> bool {
    if s.properties.iter().any(|p| {
        matches!(
            p.name.as_str(),
            "charging-state" | "charge-progress" | "charging-status"
        )
    }) {
        return false;
    }
    // Some published BLE remotes declare single-use-battery but label the
    // service as rechargeable. Don't admit those when the raw spec is absent.
    if comment.contains("充电") {
        return false;
    }
    if (s.name == "single-use-battery" && !comment.is_empty()) || s.description == "Dry Battery" {
        return true;
    }
    // A battery service or a BLE transport alone does not imply replaceability.
    matches!(
        d.model.as_str(),
        "xiaomi.magnet.03"
            | "xiaomi.motion.pir1"
            | "lumi.motion.bmgl01"
            | "xiaomi.flood.oh83w"
            | "miaomiaoce.sensor_ht.t2"
            | "lumi.sen_ill.agl01"
            | "lumi.sen_ill.mgl01"
            | "lumi.vibration.agl01"
    )
}

fn binding(
    d: &Device,
    panel: &DevicePanel,
    s: &Service,
    p: &Property,
    comment: &str,
    service_comment: &str,
    cleaner: bool,
) -> Option<(Kind, Unit)> {
    use Kind::*;
    use Unit::*;
    if p.unsupported_reason.is_some()
        || !p.access.iter().any(|v| v == "read")
        || p.access.iter().any(|v| v == "write")
        || !matches!(
            p.format.as_str(),
            "int8" | "int16" | "int32" | "uint8" | "uint16" | "uint32" | "float" | "double"
        )
        || comment.contains("耗时")
        || comment.contains("是否")
        || comment.contains("已用")
    {
        return None;
    }
    let mut remaining = false;
    let kind = match (s.name.as_str(), p.name.as_str()) {
        ("battery" | "single-use-battery", "battery-level" | "battery-state")
        | ("ble-battery", "ble-battery-level")
            if battery(d, s, service_comment) =>
        {
            Battery
        }
        ("filter", "filter-life-level" | "filter-left-time" | "filter-left-flow") => {
            remaining = p.name != "filter-life-level";
            match (s.description.as_str(), service_comment) {
                ("RO Filter Service", _) | (_, "RO滤芯" | "RO反渗透滤芯") => Ro,
                (_, "复合滤芯" | "PPC复合滤芯") => Composite,
                (_, "HEPA滤芯" | "HEPA滤网") => Hepa,
                _ => Filter,
            }
        }
        _ if !cleaner => return None,
        ("brush-cleaner" | "side-brush-cleaner", "brush-life-level" | "brush-left-time") => {
            remaining = p.name.ends_with("-time");
            match (s.name.as_str(), s.description.as_str(), service_comment) {
                ("side-brush-cleaner", _, _)
                | (_, "Side Cleaning Brush" | "Side Brush", _)
                | (_, _, "边刷") => SideBrush,
                (_, "Main Cleaning Brush" | "Main Brush", _) | (_, _, "主刷") => MainBrush,
                (_, _, "滚刷") => Roller,
                (_, _, t) if t.contains("传感器") || t.contains("海绵") || t.contains("刮条") => {
                    return None
                }
                _ => Brush,
            }
        }
        ("mop", "mop-life-level" | "mop-left-time") if !comment.contains("滤芯") => Mop,
        ("dust-bag", "dust-bag-life-level" | "dust-bag-left-time") => DustBag,
        ("roller", "roller-life-level" | "roller-left-time") => Roller,
        ("detergent-management", "detergent-left-level" | "detergent-left-time") => Detergent,
        ("sweep", _) if s.siid == 7 => vendor(p, comment)?,
        ("viomi-vacuum", _) if s.siid == 4 => vendor(p, comment)?,
        _ => return None,
    };
    if let Some(labels) = &p.value_list {
        return (kind == Battery
            && labels
                .iter()
                .any(|v| battery_state(&v.description) == Some(Status::Low))
            && labels
                .iter()
                .all(|v| battery_state(&v.description).is_some()))
        .then_some((kind, State));
    }
    let range = p.value_range.as_deref()?;
    let [lo, hi, step] = range else { return None };
    if *lo > *hi || *step <= 0. {
        return None;
    }
    let unit = if let Some(rule) = crate::reading_units::correction(panel, p) {
        // The same exact-address correction or quarantine as the detail page.
        if p.name != "filter-left-time" || rule.symbol != "天" || rule.factor != 1. {
            return None;
        }
        Days
    } else if remaining || p.name.ends_with("-left-time") {
        match p.unit.as_deref()? {
            "hours" => Hours,
            "days" => Days,
            "minutes" => Minutes,
            "L" if p.name == "filter-left-flow" => Liters,
            _ => return None,
        }
    } else {
        if !matches!(p.unit.as_deref(), Some("percentage" | "percent" | "%"))
            || *lo > 0.
            || !(100.0..=101.0).contains(hi)
        {
            return None;
        }
        Percent
    };
    Some((kind, unit))
}

fn vendor(p: &Property, comment: &str) -> Option<Kind> {
    match (p.piid, p.name.as_str(), comment.trim()) {
        (8, "side-brush-life", "边刷剩余寿命百分比") => Some(Kind::SideBrush),
        (10, "main-brush-life", "主刷剩余寿命百分比") => Some(Kind::MainBrush),
        (12, "hypa-life", "海帕剩余寿命百分比") => Some(Kind::Hepa),
        (14, "mop-life", "拖布剩余寿命百分比") => Some(Kind::Mop),
        _ => None,
    }
}

pub(super) fn compile(
    d: &Device,
    panel: &DevicePanel,
    raw: Option<&Value>,
    at: Option<u64>,
) -> Vec<Slot> {
    let mut slots = vec![];
    let mut vendor_slots = vec![];
    if !eligible(d)
        || panel.route_did.is_some()
        || panel.did != d.did
        || panel.model != d.model
        || panel.unsupported_reason.is_some()
        || d.spec_type.is_some() && d.spec_type != panel.spec_type
        || d.model.starts_with("roborock.vacuum.")
    {
        return slots;
    }
    let Some(spec_type) = panel
        .spec_type
        .as_deref()
        .and_then(|t| t.strip_prefix("urn:miot-spec-v2:device:"))
    else {
        return slots;
    };
    let cleaner = matches!(
        spec_type.split(':').next(),
        Some("vacuum" | "vacuum-cleaner" | "mopping-machine")
    );
    let raw = raw.filter(|r| r["type"].as_str() == panel.spec_type.as_deref());
    for s in &panel.services {
        if s.siid == 0 || panel.services.iter().filter(|x| x.siid == s.siid).count() != 1 {
            continue;
        }
        let service = raw.and_then(|r| {
            r["services"]
                .as_array()?
                .iter()
                .find(|v| v["iid"] == s.siid)
        });
        let service_label = service
            .and_then(|v| v["comment"].as_str())
            .unwrap_or_default();
        let mut fields = vec![];
        for p in &s.properties {
            if p.siid != s.siid
                || p.piid == 0
                || s.properties.iter().filter(|x| x.piid == p.piid).count() != 1
            {
                continue;
            }
            let comment = service
                .and_then(|v| {
                    v["properties"]
                        .as_array()?
                        .iter()
                        .find(|x| x["iid"] == p.piid)
                })
                .and_then(|v| v["comment"].as_str())
                .unwrap_or_default();
            if let Some((kind, unit)) = binding(d, panel, s, p, comment, service_label, cleaner) {
                // Respect purifier::refresh's trust check, including a missing anti-fake flag.
                if d.model == crate::purifier::MODEL
                    && kind.filter()
                    && unit == Unit::Percent
                    && !s.properties.iter().any(|x| {
                        x.name == "anti-fake"
                            && x.code == Some(0)
                            && x.value == Some(Value::Bool(false))
                    })
                {
                    continue;
                }
                fields.push((kind, unit, p))
            }
        }
        let slots = if matches!(s.name.as_str(), "sweep" | "viomi-vacuum") {
            &mut vendor_slots
        } else {
            &mut slots
        };
        // Secondary units describe the same slot only when unambiguous.
        fields.sort_by_key(|(kind, unit, p)| (kind.label(), *unit, p.piid));
        let mut previous: Option<Kind> = None;
        for &(kind, unit, p) in &fields {
            let primary = fields.iter().find(|(k, _, _)| *k == kind).unwrap().1;
            if unit == primary || previous != Some(kind) {
                slots.push(Slot {
                    kind,
                    fields: vec![],
                    reading: None,
                });
            } else if fields
                .iter()
                .filter(|(k, u, _)| *k == kind && (*u == primary || *u == unit))
                .count()
                != 2
            {
                continue;
            }
            previous = Some(kind);
            let slot = slots.last_mut().unwrap();
            slot.fields.push((p.clone(), unit));
            if let Some(r) = p
                .value
                .as_ref()
                .filter(|_| p.code == Some(0))
                .and_then(|v| reading(p, unit, v, Source::Previous, at))
            {
                slot.merge(r);
            }
            if let Some(v) = &p.last_reported {
                if let Some(r) = reading(p, unit, &v.value, Source::Reported, v.updated_at) {
                    slot.merge(r)
                }
            }
        }
    }
    // Some cleaners publish both MIoT services and the vendor sweep
    // mirror. Prefer the standard slot regardless of service order.
    for slot in vendor_slots {
        if !slots
            .iter()
            .any(|s| s.kind == slot.kind || s.kind.filter() && slot.kind.filter())
        {
            slots.push(slot);
        }
    }
    slots
}
