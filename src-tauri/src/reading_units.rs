//! Only affects presentation. Raw property values remain unchanged for device control.
use crate::models::{DevicePanel, Property};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashMap, sync::OnceLock};

#[derive(Deserialize)]
struct Units {
    overrides: Vec<Correction>,
    symbols: HashMap<String, String>,
    allowed: HashMap<String, Vec<String>>,
}

// Xiaomi Home spec_modify.yaml, matched only to the original published
// address and raw format. Empty output units quarantine contradictory data.
#[derive(Deserialize)]
pub(crate) struct Correction {
    model: String,
    specs: Vec<String>,
    service: String,
    name: String,
    format: String,
    unit: String,
    siid: u32,
    piid: u32,
    pub symbol: String,
    pub factor: f64,
}

pub(crate) fn correction(panel: &DevicePanel, p: &Property) -> Option<&'static Correction> {
    if p.value_list.is_some()
        || p.unsupported_reason.is_some()
        || !p.access.iter().any(|a| a == "read")
        || p.access.iter().any(|a| a == "write")
    {
        return None;
    }
    let spec = panel.spec_type.as_ref()?;
    let rule = units().overrides.iter().find(|r| {
        r.model == panel.model
            && r.specs.contains(spec)
            && r.siid == p.siid
            && r.piid == p.piid
            && r.name == p.name
            && r.format == p.format
            && r.unit == p.unit.as_deref().unwrap_or_default()
    })?;
    let mut services = panel.services.iter().filter(|s| s.siid == p.siid);
    let service = services.next()?;
    (services.next().is_none()
        && service.name == rule.service
        && service
            .properties
            .iter()
            .filter(|v| v.piid == p.piid || v.name == p.name)
            .count()
            == 1)
        .then_some(rule)
}

impl Correction {
    pub fn convert(&self, p: &Property, v: &Value) -> Option<f64> {
        if !scalar(p, v) || self.symbol.is_empty() {
            return None;
        }
        let raw = v.as_f64()?;
        let n = raw * self.factor;
        if !n.is_finite() || n < 0. || (self.symbol == "ppm" && n >= 10000.) {
            return None;
        }
        if self.symbol == "%" {
            return (n.round() <= 100.).then(|| n.round());
        }
        Some(n)
    }
}

fn units() -> &'static Units {
    static TABLE: OnceLock<Units> = OnceLock::new();
    TABLE.get_or_init(|| {
        serde_json::from_str(include_str!("../../src/reading-units.json"))
            .expect("checked reading dimensions")
    })
}

pub(crate) fn symbol(unit: &str) -> &str {
    let unit = unit.trim();
    units().symbols.get(unit).map_or(unit, String::as_str)
}

pub(crate) fn expected(p: &Property) -> bool {
    units().allowed.contains_key(&p.name) && p.value_list.is_none()
}

fn scalar(p: &Property, value: &Value) -> bool {
    if p.unsupported_reason.is_some() || !crate::spec::valid_scalar(&p.format, value) {
        return false;
    }
    if let Some(options) = &p.value_list {
        return options.iter().any(|o| o.value == *value);
    }
    let Some(n) = value.as_f64() else {
        return false;
    };
    if p.value_range.as_deref().is_some_and(|r| {
        !matches!(r, [min, max, step] if *min <= n && n <= *max && *step >= 0.0 && r.iter().all(|x| x.is_finite()))
    }) {
        return false;
    }
    true
}

pub(crate) fn valid(p: &Property, value: &Value) -> bool {
    if !scalar(p, value) {
        return false;
    }
    if p.value_list.is_some() {
        return true;
    }
    let Some(n) = value.as_f64() else {
        return false;
    };
    let Some(allowed) = units().allowed.get(&p.name) else {
        return true;
    };
    let unit = symbol(p.unit.as_deref().unwrap_or_default());
    if !allowed.iter().any(|u| u == unit) {
        return false;
    }
    match unit {
        "℃" | "℉" => true,
        "%" => (0.0..=100.0).contains(&n),
        _ if matches!(p.name.as_str(), "tds-in" | "tds-out") => (0.0..10000.0).contains(&n),
        _ => n >= 0.0,
    }
}

/// Use only for display. Control operands keep their original MIoT unit.
pub(crate) fn minutes(p: &Property, raw: &Value) -> Option<u32> {
    if p.value_list.is_some() || !valid(p, raw) {
        return None;
    }
    let value = raw.as_f64()?;
    let minutes = match symbol(p.unit.as_deref()?) {
        "毫秒" => value / 60_000.,
        "秒" => value / 60.,
        "分钟" => value,
        "小时" => value * 60.,
        "天" => value * 1440.,
        _ => return None,
    };
    (0.0..=f64::from(u32::MAX))
        .contains(&minutes)
        .then(|| minutes.ceil() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn check_corrections_in_their_exact_read_only_scope() {
        for rule in &units().overrides {
            for spec in &rule.specs {
                let mut panel:DevicePanel=serde_json::from_value(json!({"did":"fixture","model":rule.model,
                    "specType":spec,"services":[{"siid":rule.siid,"name":rule.service,"description":"",
                    "actions":[],"properties":[{"siid":rule.siid,"piid":rule.piid,"name":rule.name,"format":rule.format,
                    "unit":rule.unit,"access":["read"],"description":""}]}]})).unwrap();
                let p = panel.services[0].properties[0].clone();
                let matched = correction(&panel, &p).unwrap();
                assert_eq!(
                    matched.convert(&p, &json!(0)),
                    (!rule.symbol.is_empty()).then_some(0.)
                );
                if rule.symbol == "%" {
                    assert_eq!(matched.convert(&p, &json!(100)), Some(83.));
                    assert_eq!(matched.convert(&p, &json!(128)), None);
                }
                panel.spec_type = None;
                assert!(correction(&panel, &p).is_none());
            }
        }
    }

    #[test]
    fn scalar_units_and_duration_rounding_match_the_ui() {
        let cases: Value =
            serde_json::from_str(include_str!("fixtures/regression/reading-cases.json")).unwrap();
        for row in cases.as_array().unwrap() {
            let p: Property = serde_json::from_value(json!({"siid":2,"piid":1,"name":row[0],
              "unit":row[1],"format":row[2],"description":"","access":["read"]}))
            .unwrap();
            assert_eq!(
                symbol(row[1].as_str().unwrap()),
                row[4].as_str().unwrap(),
                "{row}"
            );
            assert_eq!(valid(&p, &row[3]), row[5].as_bool().unwrap(), "{row}");
            if let Some(expected) = row[6].as_u64() {
                assert_eq!(minutes(&p, &row[3]), Some(expected as u32), "{row}");
            }
        }
    }
}
