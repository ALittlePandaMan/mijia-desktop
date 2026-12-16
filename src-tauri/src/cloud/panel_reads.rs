use crate::{
    error::{AppError, Result},
    models::{id, DevicePanel, Property},
    spec,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    time::Duration,
};

// Core groups of three to five recovered the live controls of the affected
// panels. Keep firmware-dependent settings and device information out of them.
const CORE_BATCH: usize = 5;
const EXTRA_BATCH: usize = 10;
const CORE_BUDGET: Duration = Duration::from_secs(8);
const EXTRA_BUDGET: Duration = Duration::from_secs(4);
const SINGLE_READ_BUDGET: Duration = Duration::from_secs(4);
const CARD_READ_BUDGET: Duration = Duration::from_secs(2);
const ONE_READ_BUDGET: Duration = Duration::from_millis(1250);
const CORE_SINGLE_READS: usize = 12;
// The climate detail binds at most fourteen unique live fields. They share the
// same four-second deadline and per-request timeout as the ordinary core reads.
const CLIMATE_SINGLE_READS: usize = 14;
const CARD_RETRY_BATCHES: usize = 24;
const CARD_RETRY_BATCH: usize = 4;

fn rank(service: &str, name: &str) -> Option<u8> {
    match (service, name) {
        ("air-conditioner" | "washer" | "water-heater" | "light" | "fan" | "ceiling-fan", "on")
        | ("washer", "status" | "fault" | "door-state" | "child-protected-enabled" | "child-protected-status")
        | ("air-fryer", "status" | "fault" | "pan-status" | "lid-status" | "door-state")
        | ("custom", "authorized-switch" | "pot-switch")
        | ("switch", "mode")
        | ("physical-controls-locked", "physical-controls-locked" | "current-physical-control-lock")
        | ("bed" | "mattress", "fault")
        | ("bed-ctrl", "physical-lock")
        | ("func", "child-lock")
        | (_, "remote-controllable")
        | ("airer", "status" | "target-position") => Some(0),
        (
            "air-conditioner",
            "mode" | "target-temperature" | "horizontal-swing" | "vertical-swing",
        )
        | (
            "humidifier" | "dehumidifier" | "air-purifier" | "fresh-air" | "air-fresh"
            | "ventilator" | "thermostat" | "heater" | "ceiling-fan",
            "mode" | "target-humidity" | "target-temperature" | "fan-level" | "speed-level"
            | "fan-speed" | "wind-speed" | "stepless-fan-level",
        )
        | ("fan-control", "horizontal-swing" | "vertical-swing") => Some(1),
        (
            "air-conditioner",
            "fan-level" | "speed-level" | "fan-speed" | "wind-speed" | "eco" | "heater" | "dryer"
            | "sleep-mode" | "soft-wind" | "list-soft-wind" | "target-humidity" | "off-delay-time",
        )
        | (
            "fan-control",
            "fan-level" | "speed-level" | "fan-speed" | "wind-speed" | "stepless-fan-level"
            | "soft-wind",
        )
        | ("environment", "temperature" | "relative-humidity")
        | (
            "fan",
            "mode" | "fan-level" | "speed-level" | "fan-speed" | "wind-speed"
            | "stepless-fan-level" | "horizontal-swing" | "vertical-swing",
        )
        | ("light" | "night-light", "brightness" | "color-temperature" | "color")
        | ("air-fryer", "mode" | "cook-mode" | "target-time" | "target-temperature" | "auto-keep-warm")
        | ("airer" | "set-night-light" | "user-defined" | "function", "current-position")
        | ("water-heater", "status" | "mode" | "target-temperature")
        | ("water-purifier", "status" | "mode" | "tds-out")
        | ("tds-sensor", "tds-out")
        | ("water-dispenser", "target-temperature")
        | ("filter", "filter-life-level")
        | ("curtain", "target-position" | "current-position" | "status")
        | ("door", "door-state")
        | ("router", "upload-speed" | "download-speed" | "connected-device-number" | "status")
        | ("washer", "mode" | "target-temperature" | "spin-speed" | "reservation-wash-status" | "reservation-left-time"
            | "left-time" | "washing-strength" | "rinse-times" | "rinsh-times" | "soak-time" | "drying-level")
        | ("bed" | "mattress", "mode" | "lumbar-angle" | "leg-rest-angle" | "backrest-angle")
        | ("backrest-control", "backrest-angle" | "mode")
        | ("leg-rest-control", "leg-rest-angle" | "mode") => Some(1),
        (
            _,
            "on"
            | "status"
            | "fault"
            | "child-lock"
            | "physical-controls-locked"
            | "run-status"
            | "battery-level",
        ) => Some(2),
        _ => None,
    }
}

/// Known layouts use a small published surface. Keep other panels on their
/// existing schema so dedicated or generic settings keep their read bindings.
pub(crate) fn display_params(panel: &DevicePanel) -> Vec<Value> {
    let params = crate::router::display_read_params(panel, spec::read_params(panel));
    if crate::bed::bed(panel) {
        // Keep position updates independent of firmware info, lamps and sensors.
        return params.into_iter().filter(|row| {
            key(row).and_then(|address| binding(panel, address)).is_some_and(|(service, p)| {
                crate::bed::guard(service, &p.name) || p.access.iter().any(|a| a == "write")
                    && (p.value_list.is_some() || crate::capabilities::valid_range(p))
                    && !matches!(p.name.as_str(), "brightness" | "sensing-time")
            })
        }).collect();
    }
    if crate::cooking::steam_fryer(panel) {
        // Recipe arguments come from the editor. Query only the live interlocks
        // and task fields, keeping self-check and recipe payloads off the device.
        return params.into_iter().filter(|row| {
            key(row).and_then(|address| binding(panel,address)).is_some_and(|(name,p)| {
                let owner=panel.services.iter().find(|s|s.siid==p.siid);
                owner.is_some_and(|s|crate::cooking::fryer_guard(panel,s,p))
                    || name=="air-fryer" && p.siid==2 && matches!(p.name.as_str(),
                        "mode"|"target-time"|"target-temperature"|"left-time"|"temperature"|"reservation-left-time")
            })
        }).collect();
    }
    // 1X firmware can reject a whole request containing the second (continuous)
    // fan-level or the indicator. Read only the four exposed controls here.
    let fields = match (
        panel.model.as_str(),
        panel.spec_type.as_deref().unwrap_or(""),
    ) {
        ("dmaker.fan.p5", "urn:miot-spec-v2:device:fan:0000A005:dmaker-p5:1") => &[
            (2, 1, "fan", "on"),
            (2, 2, "fan", "horizontal-swing"),
            (2, 3, "fan", "mode"),
            (2, 4, "fan", "fan-level"),
        ][..],
        (
            "dmaker.fan.p5c",
            "urn:miot-spec-v2:device:fan:0000A005:dmaker-p5c:1"
            | "urn:miot-spec-v2:device:fan:0000A005:dmaker-p5c:2",
        ) => &[
            (2, 1, "fan", "on"),
            (2, 2, "fan", "fan-level"),
            (2, 3, "fan", "mode"),
            (2, 4, "fan", "horizontal-swing"),
        ][..],
        (
            "xiaomi.light.ceil03",
            "urn:miot-spec-v2:device:light:0000A001:xiaomi-ceil03:1:0000C802",
        )
        | (
            "xiaomi.light.ceil04",
            "urn:miot-spec-v2:device:light:0000A001:xiaomi-ceil04:1:0000C802",
        )
        | ("philips.light.pceil", "urn:miot-spec-v2:device:light:0000A001:philips-pceil:1") => {
            return detail_fields(panel, params, false);
        }
        (
            "xiaomi.airc.1r04r1",
            "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-1r04r1:2",
        )
        | (
            "xiaomi.airc.h21h00",
            "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h21h00:4",
        )
        | (
            "xiaomi.airc.rr1r00",
            "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3",
        )
        | (
            "xiaomi.airc.h39h00",
            "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h39h00:2",
        )
        | (
            "xiaomi.airc.h46h00",
            "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h46h00:3",
        ) => return detail_fields(panel, params, true),
        ("xiaomi.lock.s20pro", "urn:miot-spec-v2:device:lock:0000A038:xiaomi-s20pro:2") => &[
            (3, 1021, "door", "door-state"),
            (4, 1003, "battery", "battery-level"),
        ][..],
        _ => return params,
    };
    params.into_iter().filter(|row| {
        key(row).is_some_and(|address| fields.iter().any(|&(siid, piid, service, name)| {
            address == (siid, piid) && binding(panel, address).is_some_and(|(owner, property)| {
                owner == service && property.name == name
            })
        }))
    }).collect()
}

// Select only the existing detail slots. Resolve their published addresses on
// this panel, including alternate service layouts, without pulling in settings.
fn detail_fields(panel: &DevicePanel, params: Vec<Value>, climate: bool) -> Vec<Value> {
    let climate_bindings = climate.then(|| {
        climate_fields(panel)
            .into_iter()
            .collect::<std::collections::HashSet<_>>()
    });
    params
        .into_iter()
        .filter(|row| {
            let Some(key) = key(row) else { return false };
            let Some((service, p)) = binding(panel, key) else {
                return false;
            };
            if !climate {
                return service == "light"
                    && matches!(
                        p.name.as_str(),
                        "on" | "brightness" | "color-temperature" | "color"
                    );
            }
            if service == "power-consumption" {
                return matches!(
                    p.name.as_str(),
                    "power-consumption" | "electric-power" | "voltage" | "electric-current"
                );
            }
            climate_bindings
                .as_ref()
                .is_some_and(|bindings| bindings.contains(&key))
        })
        .collect()
}

pub(super) fn core_batch_size(panel: &DevicePanel) -> usize {
    if crate::cooking::steam_fryer(panel) {
        // Keep fault/status separate from the custom authorization service.
        return 2;
    }
    if crate::capabilities::category(panel.spec_type.as_deref()).as_deref() == Some("air-fryer")
        || matches!(
            panel.model.as_str(),
            "xiaomi.airc.1r04r1"
                | "xiaomi.airer.pro3"
                | "xiaomi.airc.h21h00"
                | "xiaomi.airc.h39h00"
                | "xiaomi.airc.h46h00"
                | "xiaomi.airc.rr1r00"
        )
    {
        4
    } else {
        CORE_BATCH
    }
}

type Key = (u64, u64);

fn key(row: &Value) -> Option<Key> {
    Some((row["siid"].as_u64()?, row["piid"].as_u64()?))
}

fn binding(panel: &DevicePanel, (siid, piid): Key) -> Option<(&str, &Property)> {
    let mut services = panel.services.iter().filter(|s| u64::from(s.siid) == siid);
    let service = services.next()?;
    if services.next().is_some() {
        return None;
    }
    let mut properties = service.properties.iter().filter(|p| u64::from(p.piid) == piid);
    let property = properties.next()?;
    (properties.next().is_none() && property.siid == service.siid
        && property.unsupported_reason.is_none() && property.access.iter().any(|a| a == "read"))
        .then_some((&service.name, property))
}

pub(super) fn partition(panel: &DevicePanel, mut params: Vec<Value>) -> (Vec<Value>, Vec<Value>) {
    let fryer = crate::capabilities::category(panel.spec_type.as_deref()).as_deref() == Some("air-fryer");
    let bed = crate::bed::bed(panel);
    let ranks: HashMap<Key, u8> = panel
        .services
        .iter()
        .flat_map(|service| {
            service.properties.iter().filter_map(|property| {
                if property.siid != service.siid || property.unsupported_reason.is_some() {
                    return None;
                }
                let priority = if bed {
                    // Read the axes together, even when they span multiple services.
                    u8::from(!crate::capabilities::valid_range(property))
                } else if fryer && crate::cooking::fryer_guard(panel, service, property) {
                    0
                } else {
                    rank(&service.name, &property.name)?
                };
                Some(((property.siid.into(), property.piid.into()), priority))
            })
        })
        .collect();
    let priority = |row: &Value| {
        key(row)
            .and_then(|key| ranks.get(&key))
            .copied()
            .unwrap_or(3)
    };
    params.sort_by_key(priority);
    let first_extra = params
        .iter()
        .position(|row| priority(row) == 3)
        .unwrap_or(params.len());
    let extra = params.split_off(if first_extra == 0 {
        params.len().min(CORE_BATCH)
    } else {
        first_extra
    });
    (params, extra)
}

#[cfg(test)]
pub(super) fn partition_for_test(
    panel: &DevicePanel,
    params: Vec<Value>,
) -> (Vec<Value>, Vec<Value>) {
    partition(panel, params)
}

pub(crate) fn display_cache_params(panel: &DevicePanel) -> Vec<Value> {
    if crate::cooking::steam_fryer(panel) || crate::bed::bed(panel) {return Vec::new();}
    let allowed = display_params(panel).iter().filter_map(key).collect::<std::collections::HashSet<_>>();
    spec::missing_read_params(panel).into_iter().filter(|row| key(row).is_some_and(|address| {
        allowed.contains(&address) && binding(panel, address).is_some_and(|(_, property)| property.code != Some(-704010000))
    })).collect()
}

fn needs_single_read(row: Option<&Value>) -> bool {
    row.is_none_or(|row| match row["code"].as_i64() {
        Some(0) => row["value"].is_null(),
        Some(-704083036 | -704220043 | -704002000) => true,
        _ => false,
    })
}

pub(super) fn valid_reading(property: &Property, value: &Value) -> bool {
    if property.name != "temperature" || property.unit.as_deref() != Some("celsius") {
        return false;
    }
    let number = match property.format.as_str() {
        "float" | "double" => value.as_f64().filter(|v| v.is_finite()),
        "uint8" | "uint16" | "uint32" | "uint64" => value.as_u64().map(|v| v as f64),
        "int8" | "int16" | "int32" | "int64" => value.as_i64().map(|v| v as f64),
        _ => return false,
    };
    number.is_some_and(|number| property.value_range.as_ref().is_none_or(|range|
        range.len() == 3 && range.iter().all(|bound| bound.is_finite()) && range[0] <= range[1]
            && number >= range[0] - 1e-8 && number <= range[1] + 1e-8))
}

fn needs_panel_recovery(panel: &DevicePanel, (address, row): (Key, Option<&Value>)) -> bool {
    if needs_single_read(row) {
        return true;
    }
    row.is_some_and(|row| {
        row["code"] == 0
            && binding(panel, address).is_some_and(|(_, property)| {
                // Environment temperature is a reading, not a write candidate. Its
                // fractional precision need not land on the descriptor's write step.
                if property.access.iter().any(|a| a == "write") {
                    spec::validate_value(property, &row["value"]).is_err()
                } else {
                    row["value"].is_null()
                        || property.name == "temperature" && property.unit.as_deref() == Some("celsius")
                            && !valid_reading(property, &row["value"])
                }
            })
    })
}

/// Resolve the same uniquely validated fields exposed by the climate detail.
/// Aliases use the frontend's priority order. Never promote an outlet relay to
/// the air conditioner's own power control.
fn climate_fields(panel: &DevicePanel) -> Vec<Key> {
    let caps = crate::capabilities::resolve_device_capabilities(panel);
    if !matches!(caps.category.as_deref(), Some("air-conditioner" | "air-condition-outlet"))
        || panel.services.iter().filter(|service| service.name == "air-conditioner").count() != 1 {
        return Vec::new();
    }
    let resolve = |roles: &[&str], kinds: &[&str], unit: Option<&str>| {
        roles.iter().find_map(|role| {
            let mut bindings = caps.properties.iter().filter(|candidate| {
                candidate.role == *role
                    && kinds.contains(&candidate.kind.as_str())
                    && unit.is_none_or(|unit| candidate.unit.as_deref() == Some(unit))
            });
            let first = bindings.next()?;
            if bindings.next().is_some() {
                return None;
            }
            let address = (first.siid.into(), first.piid.into());
            binding(panel, address).map(|_| address)
        })
    };
    let Some(on) = resolve(&["air-conditioner.on"], &["power"], None) else {
        return Vec::new();
    };
    let mut fields = vec![on];
    if panel.spec_type.as_deref()
        == Some("urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-ma2:3")
    {
        // The MA2 publishes its Auto enum and stepless slider under the same role.
        for (piid, kind) in [(1, "enum"), (3, "range")] {
            let address = (3, piid);
            if caps.properties.iter().any(|candidate| {
                candidate.role == "fan-control.fan-level"
                    && candidate.kind == kind
                    && (u64::from(candidate.siid), u64::from(candidate.piid)) == address
            }) && binding(panel, address).is_some()
            {
                fields.push(address);
            }
        }
    }
    let slots: [(&[&str], &[&str], Option<&str>); 11] = [
        (
            &["air-conditioner.target-temperature"],
            &["range", "enum"],
            Some("celsius"),
        ),
        (&["air-conditioner.mode"], &["enum"], None),
        (&["fan-control.fan-level", "fan-control.speed-level", "fan-control.fan-speed", "fan-control.wind-speed",
            "air-conditioner.fan-level", "air-conditioner.speed-level", "air-conditioner.fan-speed", "air-conditioner.wind-speed"], &["enum", "range"], None),
        (&["environment.temperature"], &["reading"], Some("celsius")),
        (&["air-conditioner.eco"], &["toggle"], None),
        (&["air-conditioner.heater"], &["toggle"], None),
        (&["air-conditioner.dryer"], &["toggle"], None),
        (&["air-conditioner.sleep-mode"], &["toggle"], None),
        (
            &[
                "air-conditioner.soft-wind",
                "air-conditioner.list-soft-wind",
                "fan-control.soft-wind",
            ],
            &["enum"],
            None,
        ),
        (
            &["air-conditioner.target-humidity"],
            &["range", "enum"],
            Some("percentage"),
        ),
        (
            &["air-conditioner.off-delay-time"],
            &["range", "enum"],
            Some("minutes"),
        ),
    ];
    for (roles, kinds, unit) in slots {
        if let Some(address) = resolve(roles, kinds, unit) {
            if !fields.contains(&address) {
                fields.push(address);
            }
        }
    }
    for axis in ["horizontal", "vertical"] {
        let (fan_role, ac_role, piid) = match axis {
            "horizontal" => (
                "fan-control.horizontal-swing",
                "air-conditioner.horizontal-swing",
                3,
            ),
            _ => (
                "fan-control.vertical-swing",
                "air-conditioner.vertical-swing",
                4,
            ),
        };
        let documented_main_fan = (panel.model == "xiaomi.airc.rr1r00"
            && panel.spec_type.as_deref()
                == Some("urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3"))
            || (panel.model == "xiaomi.airc.1r04r1"
                && panel.spec_type.as_deref()
                    == Some("urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-1r04r1:2"));
        let swing = if documented_main_fan {
            let expected = (3, piid);
            let mut bindings = caps.properties.iter().filter(|candidate| {
                candidate.role == fan_role
                    && candidate.kind == "toggle"
                    && (candidate.siid, candidate.piid) == expected
            });
            let first = bindings.next();
            if bindings.next().is_some() {
                None
            } else {
                first.and_then(|candidate| {
                    let address = (candidate.siid.into(), candidate.piid.into());
                    binding(panel, address).map(|_| address)
                })
            }
        } else {
            resolve(&[fan_role, ac_role], &["toggle"], None)
        };
        if let Some(address) = swing {
            fields.push(address);
        }
    }
    fields
}

#[cfg(test)]
pub(super) fn climate_fields_for_test(panel: &DevicePanel) -> Vec<Key> {
    climate_fields(panel)
}

pub(super) fn is_climate(panel: &DevicePanel) -> bool {
    !climate_fields(panel).is_empty()
}

fn collect_batch(
    did: &str,
    batch: &[Value],
    response: Result<Vec<Value>>,
    rows: &mut HashMap<Key, Value>,
    error: &mut Option<AppError>,
) -> Result<()> {
    let response = match response {
        Ok(response) => response,
        Err(error) if matches!(error.kind.as_str(), "authExpired" | "permissionDenied" | "staleContext") => {
            return Err(error)
        }
        Err(failure) => {
            error.get_or_insert(failure);
            return Ok(());
        }
    };
    for target in batch {
        let Some(key) = key(target) else {
            continue;
        };
        let mut matches = response
            .iter()
            .filter(|row| id(&row["did"]) == did && row["siid"] == key.0 && row["piid"] == key.1);
        if let Some(row) = matches
            .next()
            .filter(|row| row["code"].is_i64() && matches.next().is_none())
        {
            rows.insert(key, row.clone());
        }
    }
    Ok(())
}

pub(super) async fn read_display<F, Fut>(
    panel: &DevicePanel,
    params: Vec<Value>,
    read: F,
) -> Result<Vec<Value>>
where
    F: Fn(Vec<Value>) -> Fut,
    Fut: Future<Output = Result<Vec<Value>>>,
{
    let outlet = crate::capabilities::category(panel.spec_type.as_deref()).as_deref() == Some("outlet");
    let (core, extra) = if outlet {
        params.into_iter().partition(|row| key(row).and_then(|k| binding(panel, k))
            .is_some_and(|(service, p)| matches!(service, "switch" | "outlet") && p.name == "on" && p.format == "bool"))
    } else { partition(panel, params) };
    let mut rows = HashMap::new();
    let mut error = None;
    let did = panel.control_did();
    let core_deadline = tokio::time::Instant::now() + CORE_BUDGET;
    let size = if outlet { 1 } else { core_batch_size(panel) };
    let mut attempted = Vec::new();
    // Match the independent shortcut read. Optional settings must not mask
    // the live power gate, even when their entire request fails.
    let independent = core.iter().take_while(|row| {
        key(row).and_then(|k| binding(panel, k)).is_some_and(|(service, p)| {
            matches!(service, "fan" | "ceiling-fan") && p.name == "on" && p.format == "bool"
        })
    }).count();
    let (power, controls) = core.split_at(independent);
    for batch in power.chunks(1).chain(controls.chunks(size)) {
        if tokio::time::Instant::now() >= core_deadline {
            error.get_or_insert_with(|| AppError::new("network", "读取设备状态超时。", true));
            break;
        }
        let response = tokio::time::timeout_at(core_deadline, read(batch.to_vec())).await;
        if batch.len() == 1 {
            attempted.push(key(&batch[0]));
        }
        match response {
            Ok(response) => collect_batch(did, batch, response, &mut rows, &mut error)?,
            Err(_) => {
                error.get_or_insert_with(|| AppError::new("network", "读取设备状态超时。", true));
                break;
            }
        }
    }

    // Only initial display reads may fetch missing core fields independently.
    // A confirmation read never uses this recovery path. Prioritize the same
    // unique climate bindings as the detail so incidental schema fields cannot
    // consume their bounded single-read allowance.
    let climate = climate_fields(panel);
    let mut missing = core
        .iter()
        .filter(|row| {
            key(row).is_some_and(|address| {
                !attempted.contains(&Some(address))
                    && needs_panel_recovery(panel, (address, rows.get(&address)))
            })
        })
        .cloned()
        .collect::<Vec<_>>();
    if !climate.is_empty() {
        missing.sort_by_key(|row| !key(row).is_some_and(|address| climate.contains(&address)));
    }
    missing.truncate(if climate.is_empty() {
        CORE_SINGLE_READS
    } else {
        CLIMATE_SINGLE_READS
    });
    let single_deadline = tokio::time::Instant::now() + SINGLE_READ_BUDGET;
    for param in missing {
        let now = tokio::time::Instant::now();
        if now >= single_deadline {
            break;
        }
        let batch = vec![param];
        if let Ok(response) = tokio::time::timeout_at(single_deadline.min(now + ONE_READ_BUDGET), read(batch.clone())).await {
            collect_batch(did, &batch, response, &mut rows, &mut error)?;
        }
    }

    let extra_deadline = tokio::time::Instant::now() + EXTRA_BUDGET;
    let extra_size = if outlet { 8 } else { EXTRA_BATCH };
    for batch in extra.chunks(extra_size) {
        let Ok(response) = tokio::time::timeout_at(extra_deadline, read(batch.to_vec())).await
        else {
            break;
        };
        collect_batch(did, batch, response, &mut rows, &mut error)?;
    }
    // A successful transport response with an invalid control value must not
    // seed a control after the recovery budget has been spent.
    for (&address, row) in &mut rows {
        if row["code"] == 0 && needs_panel_recovery(panel, (address, Some(row))) {
            row["value"] = Value::Null;
        }
    }
    // A missing response normally has no row on which to perform a live
    // alternate read. Carry its failed identity, never a previous reading.
    if crate::cooking::steam_fryer(panel) && (!rows.is_empty() || error.is_none()) {
        for param in core {
            let Some(address) = key(&param) else { continue };
            if panel.services.iter().any(|s| s.properties.iter().any(|p|
                (u64::from(p.siid), u64::from(p.piid)) == address && crate::cooking::fryer_guard(panel, s, p)))
            {
                rows.entry(address).or_insert_with(|| {
                    let mut missing = param;
                    missing["code"] = Value::from(-1);
                    missing
                });
            }
        }
    }
    match error {
        Some(error) if rows.is_empty() => Err(error),
        _ => Ok(rows.into_values().collect()),
    }
}

/// Cross-device dashboard reads can hit the same firmware limits as a detail
/// read. Recover only failed/missing rows using bounded, per-device requests.
pub(super) async fn recover_card_reads<F, Fut>(
    params: Vec<Value>,
    rows: &mut Vec<Value>,
    read: F,
) -> Result<()>
where
    F: Fn(Vec<Value>) -> Fut,
    Fut: Future<Output = Result<Vec<Value>>>,
{
    let mut positions = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        if let Some(key) = key(row) {
            positions
                .entry((id(&row["did"]), key))
                .and_modify(|old| *old = None)
                .or_insert(Some(index));
        }
    }
    let mut by_device = BTreeMap::<_, Vec<_>>::new();
    for param in params {
        let Some(key) = key(&param) else {
            continue;
        };
        let did = id(&param["did"]);
        let index = match positions.get(&(did.clone(), key)) {
            Some(None) => continue,
            Some(&Some(index)) => Some(index),
            None => None,
        };
        if needs_single_read(index.map(|index| &rows[index])) {
            by_device.entry(did).or_default().push((param, index));
        }
    }
    let deadline = tokio::time::Instant::now() + CARD_READ_BUDGET;
    let work = by_device.into_iter().flat_map(|(did, fields)| {
        fields.chunks(CARD_RETRY_BATCH).map(|batch| (did.clone(), batch.to_vec())).collect::<Vec<_>>()
    }).collect::<Vec<_>>();
    let mut singles = Vec::new();
    let mut remaining = CARD_RETRY_BATCHES;
    for (did, batch) in work {
        if remaining == 0 || tokio::time::Instant::now() >= deadline {
            break;
        }
        remaining -= 1;
        let retry = read_card_batch(&did, batch, rows, &read, deadline).await?;
        singles.extend(retry.into_iter().map(|target| (did.clone(), target)));
    }
    for (did, target) in singles.into_iter().take(remaining) {
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        read_card_batch(&did, vec![target], rows, &read, deadline).await?;
    }
    Ok(())
}

async fn read_card_batch<F, Fut>(
    did: &str,
    batch: Vec<(Value, Option<usize>)>,
    rows: &mut Vec<Value>,
    read: &F,
    deadline: tokio::time::Instant,
) -> Result<Vec<(Value, Option<usize>)>>
where
    F: Fn(Vec<Value>) -> Fut,
    Fut: Future<Output = Result<Vec<Value>>>,
{
    let request = batch.iter().map(|(param, _)| param.clone()).collect::<Vec<_>>();
    let mut recovered = HashMap::new();
    let until = deadline.min(tokio::time::Instant::now() + ONE_READ_BUDGET);
    if let Ok(response) = tokio::time::timeout_at(until, read(request.clone())).await {
        collect_batch(did, &request, response, &mut recovered, &mut None)?;
    }
    let allow_single = batch.len() > 1;
    let mut retry = Vec::new();
    for (param, index) in batch {
        let matched = key(&param).and_then(|address| recovered.remove(&address));
        let index = if let Some(row) = matched {
            match index {
                Some(index) => { rows[index] = row; Some(index) }
                None => { rows.push(row); Some(rows.len() - 1) }
            }
        } else {
            index
        };
        if allow_single && needs_single_read(index.map(|index| &rows[index])) {
            retry.push((param, index));
        }
    }
    Ok(retry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    fn h21h00_test_panel() -> DevicePanel {
        let rw = &["read", "write"][..];
        let property = |siid,
                        piid,
                        name: &str,
                        format: &str,
                        access: &[&str],
                        unit: Option<&str>,
                        range: Value,
                        list: Value| {
            json!({"siid":siid,"piid":piid,"name":name,"description":name,"format":format,
                "access":access,"unit":unit,"valueRange":range,"valueList":list})
        };
        let modes = json!([
            {"value":2,"description":"Cool"},{"value":3,"description":"Dry"},
            {"value":4,"description":"Fan"},{"value":5,"description":"Heat"}
        ]);
        let speeds = json!([
            {"value":0,"description":"Auto"},{"value":1,"description":"Level1"},
            {"value":2,"description":"Level2"},{"value":3,"description":"Level3"},
            {"value":4,"description":"Level4"},{"value":5,"description":"Level5"},
            {"value":6,"description":"Level6"},{"value":7,"description":"Level7"},
            {"value":8,"description":"Level8"}
        ]);
        serde_json::from_value(json!({
            "did":"fixture","model":"xiaomi.airc.h21h00",
            "specType":"urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h21h00:4",
            "services":[
                {"siid":2,"name":"air-conditioner","description":"AC","actions":[],"properties":[
                    property(2,1,"on","bool",rw,None,Value::Null,Value::Null),
                    property(2,2,"mode","uint8",rw,None,Value::Null,modes),
                    property(2,4,"target-temperature","float",rw,Some("celsius"),json!([16,31,0.5]),Value::Null),
                    property(2,7,"eco","bool",rw,None,Value::Null,Value::Null),
                    property(2,9,"heater","bool",rw,None,Value::Null,Value::Null),
                    property(2,10,"dryer","bool",rw,None,Value::Null,Value::Null),
                    property(2,11,"sleep-mode","bool",rw,None,Value::Null,Value::Null),
                    property(2,14,"target-humidity","uint8",rw,Some("percentage"),json!([0,100,1]),Value::Null),
                    property(2,18,"list-soft-wind","uint8",rw,None,Value::Null,
                        json!([{"value":0,"description":"Off"},{"value":1,"description":"All Soft"}]))]},
                {"siid":3,"name":"fan-control","description":"Fan","actions":[],"properties":[
                    property(3,2,"fan-level","uint8",rw,None,Value::Null,speeds),
                    property(3,3,"horizontal-swing","bool",rw,None,Value::Null,Value::Null),
                    property(3,4,"vertical-swing","bool",rw,None,Value::Null,Value::Null)]},
                {"siid":4,"name":"environment","description":"Indoor","actions":[],"properties":[
                    property(4,7,"temperature","float",&["read"],Some("celsius"),json!([-50,150,0.1]),Value::Null)]},
                {"siid":6,"name":"indicator-light","description":"LED","actions":[],"properties":[
                    property(6,1,"on","bool",rw,None,Value::Null,Value::Null)]}
            ]
        })).unwrap()
    }

    #[test]
    fn ma2_reads_both_same_named_fan_properties() {
        let mut panel = h21h00_test_panel();
        panel.model = "xiaomi.aircondition.ma2".into();
        panel.spec_type = Some("urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-ma2:3".into());
        let fan = panel.services.iter_mut().find(|service| service.siid == 3).unwrap();
        let mut speed = fan.properties[0].clone();
        speed.piid = 3;
        speed.value_list = None;
        speed.value_range = Some(vec![1.0, 101.0, 1.0]);
        fan.properties[0].piid = 1;
        fan.properties[1].piid = 2;
        fan.properties.push(speed);
        let fields = climate_fields(&panel);
        assert!(fields.contains(&(3, 1)) && fields.contains(&(3, 3)), "{fields:?}");
        let (core, _) = partition(&panel, display_params(&panel));
        assert!(core.iter().any(|row| key(row) == Some((3, 1))));
        assert!(core.iter().any(|row| key(row) == Some((3, 3))));
        panel.spec_type = Some("urn:miot-spec-v2:device:air-conditioner:0000A004:other:3".into());
        let fields = climate_fields(&panel);
        assert!(!fields.contains(&(3, 1)) && !fields.contains(&(3, 3)));
    }

    fn h21h00_test_value(row: &Value) -> Value {
        match key(row).unwrap() {
            (2, 1) | (2, 7) | (2, 9) | (2, 10) | (2, 11) | (3, 3) | (3, 4) => json!(false),
            (2, 4) => json!(24.5),
            (2, 2) | (3, 2) => json!(2),
            (2, 14) => json!(45),
            (2, 18) => json!(1),
            (2, 19) => json!(30),
            (4, 7) => json!(20.05),
            address => panic!("unexpected climate test binding: {address:?}"),
        }
    }

    #[tokio::test]
    async fn fan_1x_power_survives_a_failed_settings_batch_and_modes_recover_by_iid() {
        let specs: Vec<Value> = serde_json::from_str(include_str!("../../../src/fixtures/fan-1x-specs.json")).unwrap();
        for raw in specs {
            let model = if raw["type"].as_str().unwrap().contains("-p5c:") { "dmaker.fan.p5c" } else { "dmaker.fan.p5" };
            let device = serde_json::from_value(json!({"did":"fan","model":model,
                "name":"mock","roomId":"r","roomName":"r","online":true})).unwrap();
            let mut panel = spec::parse_panel(&device, &raw).unwrap();
            let calls = RefCell::new(Vec::new());
            let rows = read_display(&panel, display_params(&panel), |batch| {
                calls.borrow_mut().push(batch.iter().filter_map(key).collect::<Vec<_>>());
                async move {
                    if batch.len() != 1 { return Err(AppError::protocol()); }
                    let mut row = batch[0].clone();
                    let (_, piid) = key(&row).unwrap();
                    row["value"] = if piid == 1 || piid == (if model.ends_with('c') {4} else {2}) {
                        json!(true)
                    } else { json!(1) };
                    row["code"] = json!(0);
                    Ok(vec![row])
                }
            }).await.unwrap();
            assert_eq!(calls.borrow()[0], [(2, 1)]);
            assert_eq!(calls.borrow().len(), 5);
            assert_eq!(rows.len(), 4);
            spec::apply_reads(&mut panel, &rows);
            assert_eq!(binding(&panel, (2,1)).unwrap().1.value, Some(json!(true)));
            assert!(binding(&panel, (4,1)).unwrap().1.value.is_none());
        }
    }

    #[tokio::test]
    async fn failing_outlet_optional_reads_keep_only_the_live_power_and_propagate_denial() {
        let panel: DevicePanel = serde_json::from_value(json!({"did":"test","model":"fixture.outlet",
            "specType":"urn:miot-spec-v2:device:outlet:0000A002:fixture:1",
            "services":[{"siid":2,"name":"switch","description":"switch","actions":[],"properties":[
                {"siid":2,"piid":1,"name":"on","format":"bool","description":"on","access":["read","write"]},
                {"siid":2,"piid":2,"name":"temperature","format":"float","description":"temp","access":["read"]}]}]})).unwrap();
        for denial in [true,false] {
            let rows = read_display(&panel,display_params(&panel),|batch| async move {
                assert_eq!(batch.len(),1);
                if batch[0]["piid"]==1 {
                    Ok(vec![json!({"did":"test","siid":2,"piid":1,"code":0,"value":true})])
                } else if denial { Err(AppError::new("permissionDenied","",false)) }
                else { Err(AppError::protocol()) }
            }).await;
            if denial { assert_eq!(rows.unwrap_err().kind,"permissionDenied"); }
            else {
                let rows = rows.unwrap();
                assert_eq!(rows.len(),1);
                assert_eq!(rows[0]["value"],true);
            }
        }
    }

    #[test]
    fn steady_bed_reads_the_three_positions_together_and_skips_hidden_settings() {
        let fixtures: Value=serde_json::from_str(include_str!("../../../src/fixtures/bed-specs.json")).unwrap();
        let device=serde_json::from_value(json!({"did":"bed","model":"qushui.bed.okin1",
            "name":"mock","roomId":"r","roomName":"r","online":true})).unwrap();
        let panel=spec::parse_panel(&device,&fixtures["qushui.bed.okin1"]).unwrap();
        let (core,extra)=partition(&panel,display_params(&panel));
        let addresses=core.iter().filter_map(key).collect::<Vec<_>>();
        assert_eq!(addresses,[(2,6),(3,1),(4,1),(2,1),(2,4),(5,1),(8,1)]);
        assert!(extra.is_empty() && display_cache_params(&panel).is_empty());
    }

    #[test]
    fn detail_queries_use_verified_1r04r1_controls_and_main_swing_iids() {
        let rw = &["read", "write"][..];
        let property = |siid,
                        piid,
                        name: &str,
                        format: &str,
                        access: &[&str],
                        unit: Option<&str>,
                        range: Value,
                        list: Value| {
            json!({"siid":siid,"piid":piid,"name":name,"description":name,"format":format,
                "access":access,"unit":unit,"valueRange":range,"valueList":list})
        };
        let panel: DevicePanel = serde_json::from_value(json!({
            "did":"fixture","model":"xiaomi.airc.1r04r1",
            "specType":"urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-1r04r1:2",
            "services":[
                {"siid":2,"name":"air-conditioner","description":"AC","actions":[],"properties":[
                    property(2,1,"on","bool",rw,None,Value::Null,Value::Null),
                    property(2,2,"mode","uint8",rw,None,Value::Null,json!([
                        {"value":2,"description":"Cool"},{"value":3,"description":"Dry"},
                        {"value":4,"description":"Fan"},{"value":5,"description":"Heat"},{"value":6,"description":"Off"}])),
                    property(2,4,"target-temperature","float",rw,Some("celsius"),json!([16,31,0.5]),Value::Null),
                    property(2,7,"eco","bool",rw,None,Value::Null,Value::Null),
                    property(2,9,"heater","bool",rw,None,Value::Null,Value::Null),
                    property(2,10,"dryer","bool",rw,None,Value::Null,Value::Null),
                    property(2,11,"sleep-mode","bool",rw,None,Value::Null,Value::Null),
                    property(2,18,"list-soft-wind","uint8",rw,None,Value::Null,
                        json!([{"value":0,"description":"Off"},{"value":1,"description":"All Soft"}]))]},
                {"siid":3,"name":"fan-control","description":"Main fan","actions":[],"properties":[
                    property(3,2,"fan-level","uint8",rw,None,Value::Null,json!([
                        {"value":0,"description":"Auto"},{"value":1,"description":"Level1"}])),
                    property(3,3,"horizontal-swing","bool",rw,None,Value::Null,Value::Null),
                    property(3,4,"vertical-swing","bool",rw,None,Value::Null,Value::Null)]},
                {"siid":4,"name":"environment","description":"Indoor","actions":[],"properties":[
                    property(4,7,"temperature","float",&["read"],Some("celsius"),json!([-40,150,0.1]),Value::Null)]},
                {"siid":9,"name":"maintenance","description":"Maintenance","actions":[],"properties":[
                    property(9,1,"clean","string",rw,None,Value::Null,Value::Null)]},
                {"siid":10,"name":"enhance","description":"Enhanced settings","actions":[],"properties":[
                    property(10,3,"timer","string",rw,None,Value::Null,Value::Null)]},
                {"siid":14,"name":"air-fresh","description":"Air fresh","actions":[],"properties":[
                    property(14,1,"on","bool",rw,None,Value::Null,Value::Null)]},
                {"siid":42,"name":"fan-control","description":"Auxiliary fan","actions":[],"properties":[
                    property(42,1,"vertical-swing","bool",rw,None,Value::Null,Value::Null),
                    property(42,2,"horizontal-swing","bool",rw,None,Value::Null,Value::Null),
                    property(42,5,"soft-wind","uint8",rw,None,Value::Null,
                        json!([{"value":0,"description":"Off"},{"value":1,"description":"On"}]))]}
            ]
        })).unwrap();
        let mut addresses = display_params(&panel)
            .iter()
            .filter_map(key)
            .collect::<Vec<_>>();
        addresses.sort_unstable();
        assert_eq!(
            addresses,
            [
                (2, 1),
                (2, 2),
                (2, 4),
                (2, 7),
                (2, 9),
                (2, 10),
                (2, 11),
                (2, 18),
                (3, 2),
                (3, 3),
                (3, 4),
                (4, 7),
            ]
        );
        assert_eq!(core_batch_size(&panel), 4);
        assert!(is_climate(&panel));
    }

    #[test]
    fn detail_queries_use_exact_h21_bindings_and_leave_hidden_settings_out() {
        let panel = h21h00_test_panel();
        let addresses = |panel: &DevicePanel| {
            let mut addresses = display_params(panel)
                .iter()
                .filter_map(key)
                .collect::<Vec<_>>();
            addresses.sort_unstable();
            addresses
        };
        assert_eq!(
            addresses(&panel),
            [
                (2, 1),
                (2, 2),
                (2, 4),
                (2, 7),
                (2, 9),
                (2, 10),
                (2, 11),
                (2, 14),
                (2, 18),
                (3, 2),
                (3, 3),
                (3, 4),
                (4, 7),
            ]
        );

        let mut duplicate_service = panel.clone();
        duplicate_service
            .services
            .push(duplicate_service.services[1].clone());
        assert!(
            addresses(&duplicate_service)
                .iter()
                .all(|(siid, _)| *siid != 3)
        );

        let mut wrong_model = panel.clone();
        wrong_model.model = "xiaomi.airc.h21h00.variant".into();
        assert!(addresses(&wrong_model).contains(&(6, 1)));
        let mut wrong_spec = panel.clone();
        wrong_spec.spec_type =
            Some("urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h21h00:5".into());
        assert!(addresses(&wrong_spec).contains(&(6, 1)));

        let mut light = panel;
        light.model = "philips.light.pceil".into();
        light.spec_type = Some("urn:miot-spec-v2:device:light:0000A001:philips-pceil:1".into());
        light.services[0].name = "light".into();
        assert_eq!(addresses(&light), [(2, 1)]);
    }

    #[tokio::test]
    async fn climate_single_recovery_covers_fourteen_fields_with_one_budget() {
        let mut panel = h21h00_test_panel();
        panel.services[0].properties.push(
            serde_json::from_value(json!({
                "siid":2,"piid":19,"name":"off-delay-time","description":"off-delay-time",
                "format":"uint16","unit":"minutes","access":["read","write"],
                "valueRange":[0,720,1]
            }))
            .unwrap(),
        );
        let requests = RefCell::new(Vec::new());
        let started = tokio::time::Instant::now();
        let rows = read_display(&panel, display_params(&panel), |batch| {
            requests
                .borrow_mut()
                .push(batch.iter().filter_map(key).collect::<Vec<_>>());
            async move {
                let rejected = batch.len() > 1;
                Ok(batch
                    .into_iter()
                    .map(|mut row| {
                        row["code"] = json!(if rejected { -704083036 } else { 0 });
                        if !rejected {
                            row["value"] = h21h00_test_value(&row);
                        }
                        row
                    })
                    .collect())
            }
        })
        .await
        .unwrap();
        assert!(started.elapsed() < SINGLE_READ_BUDGET);
        let requests = requests.into_inner();
        assert_eq!(
            requests[..4].iter().map(Vec::len).collect::<Vec<_>>(),
            [4, 4, 4, 2]
        );
        assert_eq!(requests[4..].len(), 14);
        assert!(requests[4..].iter().all(|batch| batch.len() == 1));
        let mut recovered = requests[4..].iter().flatten().copied().collect::<Vec<_>>();
        recovered.sort_unstable();
        let mut expected = climate_fields(&panel);
        expected.sort_unstable();
        assert_eq!(recovered, expected);
        assert_eq!(rows.len(), 14);
        assert!(rows.iter().all(|row| row["code"] == 0));
    }

    #[tokio::test]
    async fn display_preserves_temperature_readings_in_other_units() {
        for unit in [Some("fahrenheit"), None] {
            let mut panel = h21h00_test_panel();
            panel.services[2].properties[0].unit = unit.map(str::to_owned);
            let rows = read_display(&panel, vec![json!({"did":"fixture","siid":4,"piid":7})], |batch| async move {
                Ok(batch.into_iter().map(|mut row| {
                    row["code"] = json!(0);
                    row["value"] = json!(68.5);
                    row
                }).collect())
            }).await.unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["value"], json!(68.5));
        }
    }

    #[tokio::test]
    async fn healthy_fractional_room_temperature_is_kept_and_invalid_reading_is_cleared() {
        for batched in [false, true] {
            let mut panel = h21h00_test_panel();
            if batched { panel.services.swap(1, 2); }
            for invalid in [false, true] {
                let requests = RefCell::new(Vec::new());
                let rows = read_display(&panel, display_params(&panel), |batch| {
                    requests.borrow_mut().push(batch.iter().filter_map(key).collect::<Vec<_>>());
                    async move {
                        Ok(batch.into_iter().map(|mut row| {
                            row["code"] = json!(0);
                            row["value"] = if invalid && key(&row) == Some((4, 7)) {
                                json!(160.0)
                            } else { h21h00_test_value(&row) };
                            row
                        }).collect())
                    }
                }).await.unwrap();
                let reads = requests.borrow().iter().flatten()
                    .filter(|&&address| address == (4, 7)).count();
                assert_eq!(reads, if invalid && batched { 2 } else { 1 }, "batched={batched}, invalid={invalid}");
                let indoor = rows.iter().find(|row| key(row) == Some((4, 7))).unwrap();
                assert_eq!(indoor["code"], 0);
                assert_eq!(indoor["value"], if invalid { Value::Null } else { json!(20.05) });
            }
        }
    }

    #[test]
    fn rr1r00_recovery_selects_the_documented_main_swing_iids_only() {
        let panel: DevicePanel = serde_json::from_value(json!({
            "did":"fixture","model":"xiaomi.airc.rr1r00",
            "specType":"urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3",
            "services":[
                {"siid":2,"name":"air-conditioner","description":"AC","actions":[],"properties":[
                    {"siid":2,"piid":1,"name":"on","description":"on","format":"bool","access":["read","write"]}]},
                {"siid":3,"name":"fan-control","description":"Fan","actions":[],"properties":[
                    {"siid":3,"piid":3,"name":"horizontal-swing","description":"horizontal-swing","format":"bool","access":["read","write"]},
                    {"siid":3,"piid":22,"name":"horizontal-swing","description":"horizontal-swing","format":"bool","access":["read","write"]},
                    {"siid":3,"piid":4,"name":"vertical-swing","description":"vertical-swing","format":"bool","access":["read","write"]},
                    {"siid":3,"piid":14,"name":"vertical-swing","description":"vertical-swing","format":"bool","access":["read","write"]}]}
            ]
        })).unwrap();
        let expected = [(2, 1), (3, 3), (3, 4)];
        let mut climate = climate_fields(&panel);
        climate.sort_unstable();
        assert_eq!(climate, expected);
        let mut displayed = display_params(&panel)
            .iter()
            .filter_map(key)
            .collect::<Vec<_>>();
        displayed.sort_unstable();
        assert_eq!(displayed, expected);
    }

    #[test]
    fn duplicate_rows_and_upstream_errors_never_replace_an_existing_live_value() {
        let target = json!({"did":"fixture","siid":42,"piid":3});
        let mut rows = HashMap::from([(
            (42, 3),
            json!({"did":"fixture","siid":42,"piid":3,"code":0,"value":20.05}),
        )]);
        let mut error = None;
        collect_batch(
            "fixture",
            std::slice::from_ref(&target),
            Ok(vec![
                json!({"did":"fixture","siid":42,"piid":3,"code":0,"value":19.0}),
                json!({"did":"fixture","siid":42,"piid":3,"code":0,"value":18.0}),
            ]),
            &mut rows,
            &mut error,
        )
        .unwrap();
        collect_batch(
            "fixture",
            std::slice::from_ref(&target),
            Ok(vec![
                json!({"did":"foreign","siid":42,"piid":3,"code":0,"value":17.0}),
                json!({"did":"fixture","siid":41,"piid":3,"code":0,"value":16.0}),
                json!({"did":"fixture","siid":42,"piid":4,"code":0,"value":15.0}),
            ]),
            &mut rows,
            &mut error,
        )
        .unwrap();
        collect_batch(
            "fixture",
            std::slice::from_ref(&target),
            Err(AppError::protocol()),
            &mut rows,
            &mut error,
        )
        .unwrap();
        assert_eq!(rows[&(42, 3)]["value"], json!(20.05));
        assert_eq!(error.as_ref().unwrap().kind, "protocol");
        for kind in ["authExpired", "permissionDenied", "staleContext"] {
            let failure = collect_batch(
                "fixture",
                std::slice::from_ref(&target),
                Err(AppError::new(kind, "mock denial", false)),
                &mut rows,
                &mut error,
            )
            .unwrap_err();
            assert_eq!(failure.kind, kind);
            assert_eq!(rows[&(42, 3)]["value"], json!(20.05));
        }
    }

    #[tokio::test]
    async fn climate_single_recovery_stops_at_the_shared_four_second_deadline() {
        let mut panel = h21h00_test_panel();
        panel.services[0].properties.push(
            serde_json::from_value(json!({
                "siid":2,"piid":19,"name":"off-delay-time","description":"off-delay-time",
                "format":"uint16","unit":"minutes","access":["read","write"],
                "valueRange":[0,720,1]
            }))
            .unwrap(),
        );
        let singles = RefCell::new(0usize);
        let started = tokio::time::Instant::now();
        let rows = read_display(&panel, display_params(&panel), |batch| {
            let rejected = batch.len() > 1;
            if !rejected {
                *singles.borrow_mut() += 1;
            }
            async move {
                if !rejected {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
                Ok(batch
                    .into_iter()
                    .map(|mut row| {
                        row["code"] = json!(-704083036);
                        row
                    })
                    .collect())
            }
        })
        .await
        .unwrap();
        let singles = singles.into_inner();
        assert!((1..=4).contains(&singles));
        assert!(started.elapsed() < Duration::from_secs(6));
        assert_eq!(rows.len(), 14);
        assert!(rows.iter().all(|row| row["code"] == -704083036));
    }

    #[tokio::test]
    async fn card_retry_recovers_one_devices_failed_batch_and_keeps_other_rows() {
        let params = vec![
            json!({"did":"online","siid":2,"piid":1}),
            json!({"did":"healthy","siid":2,"piid":1}),
            json!({"did":"shared","siid":2,"piid":1}),
        ];
        let mut rows = vec![
            json!({"did":"online","siid":2,"piid":1,"code":-704083036}),
            json!({"did":"healthy","siid":2,"piid":1,"code":0,"value":false}),
            json!({"did":"shared","siid":2,"piid":1,"code":-704010000}),
        ];
        recover_card_reads(params, &mut rows, |params| async move {
            assert_eq!(params, vec![json!({"did":"online","siid":2,"piid":1})]);
            Ok(vec![
                json!({"did":"online","siid":2,"piid":1,"code":0,"value":true}),
                json!({"did":"healthy","siid":2,"piid":1,"code":0,"value":true}),
            ])
        })
        .await
        .unwrap();
        assert_eq!(rows[0]["value"], true);
        assert_eq!(rows[1]["value"], false);
        assert_eq!(rows[2]["code"], -704010000);
    }

    #[tokio::test]
    async fn card_recovery_isolates_a_control_after_its_small_batch_fails() {
        let param = |piid| json!({"did":"fixture","siid":2,"piid":piid});
        let mut rows = vec![
            json!({"did":"fixture","siid":2,"piid":1,"code":-704083036}),
            json!({"did":"fixture","siid":2,"piid":2,"code":-704220043}),
            json!({"did":"fixture","siid":2,"piid":4,"code":-704010000}),
        ];
        let requests = RefCell::new(Vec::new());
        recover_card_reads((1..=4).map(param).collect(), &mut rows, |params| {
            let ids = params.iter().map(|row| row["piid"].as_u64().unwrap()).collect::<Vec<_>>();
            requests.borrow_mut().push(ids.clone());
            async move {
                Ok(match ids.as_slice() {
                    [1, 2, 3] => vec![json!({"did":"fixture","siid":2,"piid":3,"code":0,"value":50})],
                    [1] => vec![json!({"did":"fixture","siid":2,"piid":1,"code":0,"value":true})],
                    [2] => vec![json!({"did":"fixture","siid":2,"piid":2,"code":-704220043})],
                    _ => panic!("unexpected retry"),
                })
            }
        }).await.unwrap();
        assert_eq!(requests.into_inner(), vec![vec![1, 2, 3], vec![1], vec![2]]);
        assert_eq!(rows[0]["value"], true);
        assert_eq!(rows[1]["code"], -704220043);
        assert_eq!(rows[2]["code"], -704010000);
        assert_eq!(rows[3]["value"], 50);
    }

    #[tokio::test]
    async fn display_recovers_later_controls_and_rejects_wrong_enum_and_duplicate_values() {
        let fields = [
            ("on", "bool"), ("mode", "uint8"), ("target-temperature", "uint8"),
            ("fan-level", "uint8"), ("status", "uint8"), ("child-lock", "bool"),
            ("run-status", "uint8"), ("fault", "uint8"),
        ];
        let panel: DevicePanel = serde_json::from_value(json!({
            "did":"fixture","model":"fixture.airc", "services":[{
                "siid":2,"name":"air-conditioner","description":"AC","actions":[],"properties":
                fields.iter().enumerate().map(|(index, (name, format))| json!({
                    "siid":2,"piid":index+1,"name":name,"format":format,"description":name,
                    "access":["read","write"],"valueList":if *name == "mode" {
                        json!([{"value":2,"description":"Cool"},{"value":5,"description":"Heat"}])
                    } else { Value::Null }
                })).collect::<Vec<_>>()
            }]
        })).unwrap();
        let requests = RefCell::new(Vec::new());
        let result = read_display(&panel, spec::read_params(&panel), |params| {
            let ids = params.iter().map(|row| row["piid"].as_u64().unwrap()).collect::<Vec<_>>();
            let single = ids.len() == 1;
            requests.borrow_mut().push(ids.clone());
            async move {
                let mut rows = Vec::new();
                for piid in ids {
                    let (code, value) = match (single, piid) {
                        (_, 7) => (-704010000, Value::Null),
                        (_, 2) => (0, json!(7)),
                        (false, _) => (-704083036, Value::Null),
                        (_, 1 | 6) => (0, json!(false)),
                        (_, _) => (0, json!(20)),
                    };
                    let row = json!({"did":"fixture","siid":2,"piid":piid,"code":code,"value":value});
                    if single && piid == 8 { rows.push(row.clone()); }
                    rows.push(row);
                }
                Ok(rows)
            }
        }).await.unwrap();
        let requests = requests.into_inner();
        assert!(requests.contains(&vec![6]));
        assert!(!requests.contains(&vec![7]));
        assert_eq!(requests.iter().filter(|r| r.as_slice() == [2]).count(), 1);
        let get = |id| result.iter().find(|r| r["piid"] == id).unwrap();
        assert_eq!(get(6)["value"], false);
        assert!(get(2)["value"].is_null());
        assert_ne!(get(8)["code"], 0);
    }
}
