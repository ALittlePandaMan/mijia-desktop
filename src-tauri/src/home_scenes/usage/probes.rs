//! A readable live counter is not proof of daily history. Extended bindings
//! become eligible only after a valid stat_day_v3 bucket for the same key.
use super::*;

pub(super) fn candidate(d: &Device) -> bool {
    match category(d) {
        Some(
            "air-condition-outlet"
            | "air-conditioner"
            | "card-switch"
            | "electronic-valve"
            | "switch"
            | "relay"
            | "power-strip"
            | "socket"
            | "power-socket"
            | "fridge"
            | "water-heater"
            | "water-purifier"
            | "water-dispenser",
        ) => true,
        Some("washer") => washer(&d.model).is_some(),
        Some("light" | "thermostat" | "control-panel") => matches!(
            d.model.as_str(),
            "ptx.light.dd23" | "yj1226.airrtc.jswkq" | "xiaomi.controller.oh4w"
        ),
        None => {
            matches!(
                d.model.split('.').nth(1),
                Some(
                    "airc"
                        | "aircondition"
                        | "acpartner"
                        | "cs"
                        | "switch"
                        | "relay"
                        | "powerstrip"
                        | "socket"
                        | "fridge"
                        | "valve"
                        | "controller"
                        | "airrtc"
                        | "light"
                        | "waterheater"
                        | "waterpuri"
                        | "waterpurifier"
                        | "ysj"
                )
            ) || washer(&d.model).is_some()
        }
        _ => false,
    }
}

pub(super) fn wants_water(d: &Device) -> bool {
    match category(d) {
        Some("water-heater" | "water-purifier" | "water-dispenser") => true,
        Some("washer") => washer(&d.model).is_some_and(|w| w.water.is_some()),
        None => {
            matches!(
                d.model.split('.').nth(1),
                Some("waterheater" | "waterpuri" | "waterpurifier" | "ysj")
            ) || washer(&d.model).is_some_and(|w| w.water.is_some())
        }
        _ => false,
    }
}

// The washer plugin uses the individual drum SIID.PIID, not the master's
// counter. An unverified unit on even one drum excludes that entire metric.
struct Washer {
    drums: &'static [(u32, &'static str)],
    energy: u32,
    water: Option<u32>,
}

fn washer(model: &str) -> Option<Washer> {
    let triple = &[(12, "Left Drum"), (13, "Right Drum"), (14, "Lower Drum")];
    Some(match model {
        "mibx5.washer.f95" | "mibx5.washer.fa0" | "mibx5.washer.fa1" => Washer {
            drums: &[(2, "Washer")],
            energy: 39,
            water: None,
        },
        "midjd4.washer.s14" | "midjd4.washer.s21" => Washer {
            drums: &[(9, "Left Drum"), (10, "Right Drum")],
            energy: 35,
            water: None,
        },
        "mibx2.washer.x01es" | "mibx2.washer.x01eu" => Washer {
            drums: triple,
            energy: 37,
            water: None,
        },
        "mibx5.washer.x23d" | "mibx5.washer.x24" => Washer {
            drums: triple,
            energy: 37,
            water: Some(36),
        },
        _ => return None,
    })
}

struct Heater {
    service: &'static str,
    siid: u32,
    piid: u32,
    name: &'static str,
    format: &'static str,
    event: Option<&'static str>,
    metric: Metric,
}

fn heater(model: &str) -> Option<Heater> {
    let usage = Heater {
        service: "statistics",
        siid: 6,
        piid: 1,
        name: "water-consumption",
        format: "float",
        event: Some("usage-record"),
        metric: Metric::Water,
    };
    Some(match model {
        "viomi.waterheater.u67"
        | "viomi.waterheater.u68"
        | "viomi.waterheater.u69"
        | "viomi.waterheater.u70"
        | "viomi.waterheater.u72"
        | "viomi.waterheater.u73" => usage,
        "viomi.waterheater.u17" | "viomi.waterheater.u18" | "viomi.waterheater.u19" => Heater {
            siid: 3,
            piid: 2,
            name: "used-water",
            format: "uint16",
            event: Some("wash-record"),
            ..usage
        },
        "xiaomi.waterheater.yms2" | "zimi.waterheater.h01" => Heater {
            service: "usage-report",
            siid: 7,
            name: "single-water",
            event: Some("set-usage-record"),
            format: if model == "zimi.waterheater.h01" {
                "uint32"
            } else {
                "float"
            },
            ..usage
        },
        "xiaomi.waterheater.ym02"
        | "xiaomi.waterheater.ym03"
        | "xiaomi.waterheater.ym11"
        | "xiaomi.waterheater.ym12"
        | "xiaomi.waterheater.ym13"
        | "xiaomi.waterheater.ym14" => Heater {
            service: "water-heater",
            siid: 2,
            piid: 10,
            name: "power-consumption",
            format: "float",
            event: None,
            metric: Metric::Electricity,
        },
        _ => return None,
    })
}

// Only the exact read-only numeric property in the published service.
// Repeated washer services are allowed here only for distinct physical drums.
fn channel<'a>(
    p: &'a DevicePanel,
    siid: u32,
    piid: u32,
    service: &str,
    name: &str,
    format: &str,
    unit: &str,
) -> Option<&'a crate::models::Service> {
    let mut services = p.services.iter().filter(|s| s.siid == siid);
    let s = services.next()?;
    if s.name != service || services.next().is_some() {
        return None;
    }
    let mut props = s
        .properties
        .iter()
        .filter(|v| v.piid == piid || v.name == name);
    let v = props.next()?;
    (props.next().is_none()
        && v.siid == siid
        && v.piid == piid
        && v.name == name
        && v.format == format
        && v.unit.as_deref() == Some(unit)
        && v.value_list.is_none()
        && v.unsupported_reason.is_none()
        && v.access.iter().any(|a| a == "read")
        && !v.access.iter().any(|a| a == "write")
        && matches!(v.value_range.as_deref(),Some([lo,hi,step]) if *lo==0. && *hi>0. && *step>0.))
    .then_some(s)
}

fn raw_comment<'a>(raw: Option<&'a Value>, siid: u32, piid: u32) -> Option<&'a str> {
    raw?["services"]
        .as_array()?
        .iter()
        .find(|s| s["iid"] == siid)?["properties"]
        .as_array()?
        .iter()
        .find(|p| p["iid"] == piid)?["comment"]
        .as_str()
}

// Standard Xiaomi/Yunmi gas water heaters (e.g. xiaomi.waterheater.ymm6, m10..m13,
// ym20, yunmi.waterheater.u74..u81) publish the same usage-report / usage-record
// litres schema as yunmi.waterheater.u82, except their spec omits `"unit": "L"`.
fn gas_heater_water_channel(panel: &DevicePanel, raw: Option<&Value>) -> Option<(String, f64)> {
    let mut matches = panel
        .services
        .iter()
        .filter(|s| matches!(s.name.as_str(), "usage-report" | "usege-report"));
    let s = matches.next()?;
    if matches.next().is_some() || s.siid == 0 {
        return None;
    }
    if !s.events.iter().any(|e| {
        e.siid == s.siid
            && e.eiid == 1
            && e.name == "usage-record"
            && e.arguments == [1, 2, 3, 4]
    }) {
        return None;
    }
    let mut props = s
        .properties
        .iter()
        .filter(|p| p.piid == 1 || p.name == "water-consumption");
    let p = props.next()?;
    if props.next().is_some()
        || p.siid != s.siid
        || p.piid != 1
        || p.name != "water-consumption"
        || p.format != "float"
        || p.value_list.is_some()
        || p.unsupported_reason.is_some()
        || !p.access.iter().any(|a| a == "read")
        || p.access.iter().any(|a| a == "write")
    {
        return None;
    }
    let valid_range = matches!(
        p.value_range.as_deref(),
        Some([lo, hi, step]) if *lo == 0. && *hi >= 99999. && (*step - 0.1).abs() < 1e-6
    );
    if !valid_range {
        return None;
    }
    let verified_litres = match p.unit.as_deref() {
        Some("L") => true,
        None => raw_comment(raw, s.siid, p.piid).is_some_and(|c| c.trim() == "耗水量"),
        _ => false,
    };
    verified_litres.then(|| (format!("prop.{}.1", s.siid), 1.))
}

// Water purifiers and pipeline dispensers without a tap-water-usage inlet counter
// report single-output volume in millilitres via the standard water-use-details
// service (e.g. xiaomi.waterpuri.lx32, xiaomi.ysj.gxj, s1200g, n1000g).
fn pure_output_water_channel(panel: &DevicePanel, raw: Option<&Value>) -> Option<(String, f64)> {
    let mut matches = panel
        .services
        .iter()
        .filter(|s| s.name == "water-use-details");
    let s = matches.next()?;
    if matches.next().is_some() || s.siid == 0 {
        return None;
    }
    // Never overlap with tap-water-usage or split hot-water-output channels.
    if s.properties
        .iter()
        .any(|p| matches!(p.name.as_str(), "tap-water-usage" | "hot-water-output"))
    {
        return None;
    }
    let mut props = s
        .properties
        .iter()
        .filter(|p| p.name == "pure-water-output");
    let p = props.next()?;
    if props.next().is_some()
        || p.siid != s.siid
        || p.piid == 0
        || p.format != "uint32"
        || p.value_list.is_some()
        || p.unsupported_reason.is_some()
        || !p.access.iter().any(|a| a == "read")
        || p.access.iter().any(|a| a == "write")
        || !matches!(p.value_range.as_deref(), Some([lo, hi, step]) if *lo == 0. && *hi > 0. && *step > 0.)
    {
        return None;
    }
    let verified_ml = match p.unit.as_deref() {
        Some("mL") => true,
        None => raw_comment(raw, s.siid, p.piid)
            .is_some_and(|c| c.contains("毫升") || c.to_ascii_lowercase().contains("ml")),
        _ => false,
    };
    verified_ml.then(|| (format!("{}.{}", s.siid, p.piid), 1000.))
}

pub(super) fn channels(
    d: &Device,
    panel: &DevicePanel,
    raw: Option<&Value>,
    metric: Metric,
) -> Option<Vec<(String, f64)>> {
    if !eligible(d)
        || d.did != panel.did
        || d.model != panel.model
        || d.spec_type.is_none()
        || d.spec_type != panel.spec_type
        || panel.unsupported_reason.is_some()
        || panel.route_did.is_some()
        || !candidate(d)
    {
        return None;
    }
    let raw = raw.filter(|r| r["type"].as_str() == panel.spec_type.as_deref());
    let electricity = metric == Metric::Electricity;
    let unit = if electricity { "kWh" } else { "L" };
    match category(d)? {
        "washer" => {
            let w = washer(&d.model)?;
            let (id, name, fmt) = if electricity {
                (w.energy, "power-consumption", "float")
            } else {
                (w.water?, "water-consumption", "uint16")
            };
            if panel
                .services
                .iter()
                .filter(|s| s.name == "washer" && s.properties.iter().any(|p| p.name == name))
                .count()
                != w.drums.len()
            {
                return None;
            }
            w.drums
                .iter()
                .map(|&(siid, desc)| {
                    let s = channel(panel, siid, id, "washer", name, fmt, unit)?;
                    (s.description == desc).then(|| (format!("{siid}.{id}"), 1.))
                })
                .collect()
        }
        "water-heater" => {
            if let Some(mut h) = heater(&d.model) {
                if d.model == "xiaomi.waterheater.ym11" && !electricity {
                    h = Heater {
                        piid: 17,
                        name: "water-consumption",
                        format: "uint8",
                        metric,
                        ..h
                    }
                }
                if h.metric != metric {
                    return None;
                }
                let s = channel(panel, h.siid, h.piid, h.service, h.name, h.format, unit)?;
                if let Some(event) = h.event {
                    if !s.events.iter().any(|e| {
                        e.siid == h.siid
                            && e.eiid == 1
                            && e.name == event
                            && e.arguments == [1, 2, 3, 4]
                    }) {
                        return None;
                    }
                }
                // The heater history adapter prefixes the usage report property.
                return Some(vec![(format!("prop.{}.{}", h.siid, h.piid), 1.)]);
            }
            if !electricity {
                return gas_heater_water_channel(panel, raw).map(|key| vec![key]);
            }
            None
        }
        "water-purifier" | "water-dispenser" if !electricity => {
            pure_output_water_channel(panel, raw).map(|key| vec![key])
        }
        _ if electricity => energy::standard_daily_binding(d, panel).map(|key| vec![key]),
        _ => None,
    }
}
