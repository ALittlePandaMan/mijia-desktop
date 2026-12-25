//! Display conversions never change a raw reading or a confirmation baseline.
use crate::models::{DevicePanel, Property, Service};
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

#[derive(Deserialize)]
struct Binding {
    model: String,
    specs: Vec<String>,
    service: String,
    name: String,
    siid: u32,
    piid: u32,
    format: String,
    unit: String,
    kind: String,
    divisor: Option<f64>,
}

#[derive(Deserialize)]
struct Rules {
    units: HashMap<String, HashMap<String, f64>>,
    standard: HashMap<String, HashMap<String, String>>,
    statistics: HashMap<String, f64>,
    bindings: Vec<Binding>,
    #[serde(rename = "conflictingCounters")]
    conflicting_counters: Vec<String>,
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../src/energy-profiles.json"))
            .expect("checked meter profiles")
    })
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Conversion {
    pub divisor: f64,
    pub unit: &'static str,
}

pub(super) fn statistics_divisor(panel: &DevicePanel, p: &Property) -> Option<f64> {
    let rules = rules();
    if rules.conflicting_counters.contains(&panel.model) {
        return None;
    }
    if let Some(divisor) = rules.statistics.get(&panel.model) {
        let service = panel.services.iter().find(|s| s.siid == p.siid)?;
        return exact(panel, service, p)
            .filter(|b| matches!(b.kind.as_str(), "energy" | "statistics"))
            .map(|_| *divisor);
    }
    rules.units.get("energy")?.get(p.unit.as_deref()?).copied()
}

fn exact(panel: &DevicePanel, s: &Service, p: &Property) -> Option<&'static Binding> {
    rules().bindings.iter().find(|b| {
        b.model == panel.model
            && b.siid == p.siid
            && b.piid == p.piid
            && b.service == s.name
            && b.name == p.name
            && b.format == p.format
            && b.unit == p.unit.as_deref().unwrap_or("")
            && panel
                .spec_type
                .as_ref()
                .is_some_and(|urn| b.specs.contains(urn))
    })
}

#[cfg(feature = "desktop")]
pub(crate) fn verified_binding(panel: &DevicePanel, service: &Service, p: &Property) -> bool {
    exact(panel, service, p).is_some()
}

pub(crate) fn valid(panel: &DevicePanel, s: &Service, p: &Property) -> bool {
    s.siid > 0
        && p.siid == s.siid
        && p.piid > 0
        && p.unsupported_reason.is_none()
        && panel
            .services
            .iter()
            .filter(|v| v.siid == s.siid || v.name == s.name)
            .count()
            == 1
        && s.properties
            .iter()
            .filter(|v| v.piid == p.piid || v.name == p.name)
            .count()
            == 1
        && p.access.iter().any(|a| a == "read")
        && !p.access.iter().any(|a| a == "write")
        && p.value_list.is_none()
        && matches!(
            p.format.as_str(),
            "uint8"
                | "uint16"
                | "uint32"
                | "uint64"
                | "int8"
                | "int16"
                | "int32"
                | "int64"
                | "float"
                | "double"
        )
}

pub(super) fn property<'a>(panel: &'a DevicePanel, name: &str) -> Option<&'a Property> {
    let mut matches = panel.services.iter().flat_map(|s| {
        s.properties.iter().filter(move |p| {
            p.name == name
                && (s.name == "power-consumption"
                    || name == "power-consumption"
                        && exact(panel, s, p).is_some_and(|b| {
                            b.kind == "statistics"
                                || b.kind == "energy"
                                    && rules().statistics.contains_key(&panel.model)
                        }))
                && valid(panel, s, p)
        })
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

// Outer None means this is unrelated to metering. Inner None means the
// configured field is ambiguous, unverified, or for cloud statistics only.
pub(crate) fn display(panel: &DevicePanel, p: &Property) -> Option<Option<Conversion>> {
    let s = panel.services.iter().find(|s| s.siid == p.siid)?;
    let rules = rules();
    let bound = exact(panel, s, p);
    let standard = rules
        .standard
        .get(&s.name)
        .and_then(|names| names.get(&p.name));
    if bound.is_none() && standard.is_none() {
        return matches!(
            p.name.as_str(),
            "power-consumption" | "electric-power" | "total-power"
        )
        .then_some(None);
    }
    if !valid(panel, s, p) || panel.unsupported_reason.is_some() {
        return Some(None);
    }
    let kind = bound
        .map(|b| b.kind.as_str())
        .or_else(|| standard.map(String::as_str))?;
    if kind == "energy" && rules.conflicting_counters.contains(&panel.model) {
        return Some(None);
    }
    let candidates = panel
        .services
        .iter()
        .flat_map(|service| service.properties.iter().map(move |prop| (service, prop)))
        .filter(|(service, prop)| {
            prop.access.iter().any(|a| a == "read")
                && !prop.access.iter().any(|a| a == "write")
                && prop.unsupported_reason.is_none()
                && prop.value_list.is_none()
                && exact(panel, service, prop)
                    .map(|b| b.kind.as_str())
                    .or_else(|| {
                        rules
                            .standard
                            .get(&service.name)?
                            .get(&prop.name)
                            .map(String::as_str)
                    })
                    == Some(kind)
        });
    if candidates.take(2).count() != 1 {
        return Some(None);
    }
    let (kind, divisor) = if let Some(b) = bound {
        (b.kind.as_str(), b.divisor)
    } else {
        let kind = standard?.as_str();
        if rules.bindings.iter().any(|b| {
            b.model == panel.model && (b.kind == kind || kind == "energy" && b.kind == "statistics")
        }) {
            return Some(None);
        }
        (
            kind,
            rules
                .units
                .get(kind)?
                .get(p.unit.as_deref().unwrap_or(""))
                .copied(),
        )
    };
    let unit = match kind {
        "power" => "W",
        "voltage" => "V",
        "current" => "A",
        "energy" => "kWh",
        _ => return Some(None),
    };
    Some(divisor.map(|divisor| Conversion { divisor, unit }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn scaled_meter_fields_never_use_an_unknown_firmware_scale() {
        for binding in &rules().bindings {
            let Some(divisor) = binding.divisor else {
                continue;
            };
            for spec in &binding.specs {
                let mut panel:DevicePanel=serde_json::from_value(json!({"did":"fixture","model":binding.model,
                 "specType":spec,"services":[{"siid":binding.siid,"name":binding.service,"description":"",
                  "actions":[],"properties":[{"siid":binding.siid,"piid":binding.piid,"name":binding.name,
                    "description":"","format":binding.format,"unit":binding.unit,"access":["read"]}]}]})).unwrap();
                let p = panel.services[0].properties[0].clone();
                assert_eq!(
                    display(&panel, &p).flatten().map(|c| c.divisor),
                    Some(divisor),
                    "{spec}"
                );
                panel.spec_type = None;
                assert!(display(&panel, &p).flatten().is_none(), "{spec}");
            }
        }
    }

    #[test]
    fn exact_current_address_and_conflicting_meter_channels() {
        let mut panel: DevicePanel =
            serde_json::from_value(json!({"did":"fixture","model":"qmi.plug.psv3",
            "specType":"urn:miot-spec-v2:device:outlet:0000A002:qmi-psv3:1:0000C816","services":[{
                "siid":3,"name":"power-consumption","description":"","actions":[],
                "properties":[{"siid":3,"piid":4,"name":"electric-current","description":"",
                    "format":"uint32","access":["read","notify"]}]
            }]}))
            .unwrap();
        let field = panel.services[0].properties[0].clone();
        let verified = display(&panel, &field).unwrap().unwrap();
        assert_eq!(verified.unit, "A");
        assert_eq!(verified.divisor, 1000.);
        panel.spec_type = None;
        assert!(display(&panel, &field).unwrap().is_none());
        panel.model = "fixture".into();
        let mut other = panel.services[0].clone();
        panel.services[0].properties[0].unit = Some("A".into());
        other.siid = 7;
        other.name = "charging-pile".into();
        other.properties[0].siid = 7;
        other.properties[0].unit = Some("mA".into());
        panel.services.push(other);
        for service in &panel.services {
            assert!(display(&panel, &service.properties[0]).unwrap().is_none());
        }
    }
}
