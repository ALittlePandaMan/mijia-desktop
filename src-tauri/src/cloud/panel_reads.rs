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
const CARD_RETRY_BATCHES: usize = 24;
const CARD_RETRY_BATCH: usize = 4;

fn rank(service: &str, name: &str) -> Option<u8> {
    match (service, name) {
        ("air-conditioner" | "washer" | "water-heater" | "light" | "fan" | "ceiling-fan", "on")
        | ("vacuum" | "kettle", "status" | "fault")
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
        ("air-conditioner", "mode" | "target-temperature" | "fan-level" | "speed-level" | "fan-speed" | "wind-speed" | "horizontal-swing" | "vertical-swing")
        | ("humidifier" | "dehumidifier" | "air-purifier" | "fresh-air" | "air-fresh" | "ventilator" | "thermostat" | "heater" | "ceiling-fan",
            "mode" | "target-humidity" | "target-temperature" | "fan-level" | "speed-level" | "fan-speed" | "wind-speed" | "stepless-fan-level")
        | ("environment", "temperature" | "relative-humidity")
        | ("fan", "mode" | "fan-level" | "speed-level" | "fan-speed" | "wind-speed" | "stepless-fan-level" | "horizontal-swing" | "vertical-swing")
        | ("fan-control", "fan-level" | "speed-level" | "fan-speed" | "wind-speed" | "stepless-fan-level")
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
        ("kettle","target-temperature"|"keep-warm-temperature"|"auto-keep-warm"|"mode"|"temperature"|"mode-id"|"dechlorination"|"rapid-cooling")
        | ("charger","total-power") => Some(1),
        ("fan-control", "horizontal-swing" | "vertical-swing") => Some(2),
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
    if panel.model=="fiser.valve.bhq2p" {
        if panel.spec_type.as_deref()!=Some("urn:miot-spec-v2:device:electronic-valve:0000A0A7:fiser-bhq2p:1")
            || panel.route_did.is_some() {return vec![];}
        return params.into_iter().filter(|row|key(row).is_some_and(|address|
            binding(panel,address).is_some_and(|(s,p)|matches!((address,s,p.name.as_str(),p.format.as_str(),p.unit.as_deref()),
                ((2,1),"electronic-valve","valve-switch","bool",None)
                | ((3,1),"power-consumption","power-consumption","float",Some("kWh"))
                | ((3,2),"power-consumption","electric-current","float",Some("A"))
                | ((3,3),"power-consumption","electric-power","int32",Some("watt"))
                | ((5,9),"custom","temperature","float",Some("celsius"))
                | ((5,36),"custom","humidity","uint8",Some("percentage"))
                | ((5,47),"custom","alert","uint8",None))))).collect();
    }
    if panel.model==crate::switch_mode::GIOT {
        return params.into_iter().filter(|p|matches!(key(p),Some((2,1|5)|(3,1)|(5,1|2)))).collect();
    }
    if crate::capabilities::auxiliary_heat(panel).is_some() ||
        crate::capabilities::climate_partner(&panel.model,panel.spec_type.as_deref()) {
        return detail_fields(panel,params,true);
    }
    // Object names, tracks and positions belong to the scoped map request.
    if crate::capabilities::category(panel.spec_type.as_deref()).as_deref()==Some("vacuum") {
        return params.into_iter().filter(|r|key(r).and_then(|k|binding(panel,k))
            .is_some_and(|(service,_)|service!="vacuum-map")).collect();
    }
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
    let fields = match (panel.model.as_str(), panel.spec_type.as_deref().unwrap_or("")) {
        ("dmaker.fan.p5", "urn:miot-spec-v2:device:fan:0000A005:dmaker-p5:1") =>
            &[(2, 1, "fan", "on"), (2, 2, "fan", "horizontal-swing"), (2, 3, "fan", "mode"), (2, 4, "fan", "fan-level")][..],
        ("dmaker.fan.p5c", "urn:miot-spec-v2:device:fan:0000A005:dmaker-p5c:1" | "urn:miot-spec-v2:device:fan:0000A005:dmaker-p5c:2") =>
            &[(2, 1, "fan", "on"), (2, 2, "fan", "fan-level"), (2, 3, "fan", "mode"), (2, 4, "fan", "horizontal-swing")][..],
        ("xiaomi.light.ceil03", "urn:miot-spec-v2:device:light:0000A001:xiaomi-ceil03:1:0000C802")
        | ("xiaomi.light.ceil04", "urn:miot-spec-v2:device:light:0000A001:xiaomi-ceil04:1:0000C802")
        | ("philips.light.pceil", "urn:miot-spec-v2:device:light:0000A001:philips-pceil:1") =>
            return detail_fields(panel, params, false),
        ("xiaomi.airc.h21h00", "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h21h00:4")
        | ("xiaomi.airc.rr1r00", "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3")
        | ("xiaomi.airc.h39h00", "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h39h00:2")
        | ("xiaomi.airc.h46h00", "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h46h00:3") =>
            return detail_fields(panel, params, true),
        ("xiaomi.lock.s20pro", "urn:miot-spec-v2:device:lock:0000A038:xiaomi-s20pro:2") =>
            &[(3, 1021, "door", "door-state"), (4, 1003, "battery", "battery-level")][..],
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
    let caps = crate::capabilities::resolve_device_capabilities(panel);
    params.into_iter().filter(|row| {
        let Some(key) = key(row) else { return false };
        let Some((service, p)) = binding(panel, key) else { return false };
        if !climate {
            return service == "light" && matches!(p.name.as_str(), "on" | "brightness" | "color-temperature" | "color");
        }
        if (p.siid,p.piid)==(2,9) && crate::capabilities::auxiliary_heat(panel).is_some() { return true; }
        if service == "power-consumption" {
            return matches!(p.name.as_str(), "power-consumption" | "electric-power" | "voltage" | "electric-current");
        }
        let Some(bound) = caps.properties.iter().find(|b| b.siid == p.siid && b.piid == p.piid) else { return false };
        match (service, p.name.as_str()) {
            ("air-conditioner", "on" | "mode" | "target-temperature")
            | ("environment", "temperature") => true,
            ("air-conditioner" | "fan-control", "horizontal-swing" | "vertical-swing") => {
                if panel.model == "xiaomi.airc.rr1r00" {
                    return service == "fan-control" && matches!((p.siid, p.piid, p.name.as_str()),
                        (3, 3, "horizontal-swing") | (3, 4, "vertical-swing"));
                }
                caps.properties.iter().filter(|b| b.role == bound.role).count() == 1
            }
            ("air-conditioner" | "fan-control", _) => crate::capabilities::is_speed_name(&p.name),
            _ => false,
        }
    }).collect()
}

pub(super) fn core_batch_size(panel: &DevicePanel) -> usize {
    if crate::cooking::steam_fryer(panel) {
        // Keep fault/status separate from the custom authorization service.
        return 2;
    }
    if crate::capabilities::category(panel.spec_type.as_deref()).as_deref() == Some("air-fryer")
        || matches!(panel.model.as_str(),
        "xiaomi.airer.pro3" | "xiaomi.airc.h21h00" | "xiaomi.airc.h39h00"
        | "xiaomi.airc.h46h00" | "xiaomi.airc.rr1r00") {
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

fn is_passive_display_category(spec_type: Option<&str>) -> bool {
    matches!(
        crate::capabilities::category(spec_type).as_deref(),
        Some(
            "temperature-humidity-sensor"
                | "weather-sensor"
                | "occupancy-sensor"
                | "motion-sensor"
                | "gas-sensor"
                | "smoke-sensor"
                | "submersion-sensor"
                | "rain-sensor"
                | "magnet-sensor"
                | "vibration-sensor"
                | "illumination-sensor"
                | "pressure-sensor"
                | "air-monitor"
                | "air-quality-monitor"
                | "lock"
                | "door"
                | "safe-box"
                | "alertor"
                | "intercom"
                | "tracker"
                | "water-faucet"
                | "shower"
        )
    )
}

fn is_numeric_scalar_property(p: &Property) -> bool {
    p.value_list.is_none()
        && matches!(
            p.format.as_str(),
            "uint8" | "uint16" | "uint32" | "uint64" | "int8" | "int16" | "int32" | "int64" | "float" | "double"
        )
}

fn is_battery_display_property(service: &str, p: &Property) -> bool {
    let numeric = is_numeric_scalar_property(p);
    matches!(service, "battery" | "single-use-battery" | "battery-service" | "ble-battery")
        && match p.name.as_str() {
            "battery-level" | "ble-battery-level" => {
                (numeric
                    && (p.unit.as_deref() == Some("percentage")
                        || p.value_range.as_deref().is_some_and(|r| {
                            r.len() == 3 && r[0] == 0.0 && r[1] == 100.0 && r[2] > 0.0
                        })))
                    || p.value_list.is_some()
            }
            "battery-state" => p.value_list.is_some(),
            _ => false,
        }
}

fn passive_display_property(panel: &DevicePanel, category: &str, service: &str, p: &Property) -> bool {
    if p.unsupported_reason.is_some()
        || !p.access.iter().any(|a| a == "read")
        || p.access.iter().any(|a| a == "write")
    {
        return false;
    }
    if panel.model == "xiaomi.lock.s20pro"
        && panel.spec_type.as_deref()
            == Some("urn:miot-spec-v2:device:lock:0000A038:xiaomi-s20pro:2")
    {
        return matches!(
            ((p.siid, p.piid), service, p.name.as_str()),
            ((3, 1021), "door", "door-state") | ((4, 1003), "battery", "battery-level")
        );
    }
    match category {
        "outlet" => {
            return crate::energy::meter::display(panel, p)
                .flatten()
                .is_some_and(|c| c.unit == "W");
        }
        "doorbell" | "video-doorbell" => return is_battery_display_property(service, p),
        "water-faucet" => {
            return is_battery_display_property(service, p)
                || (service == "water-faucet"
                    && p.name == "temperature"
                    && is_numeric_scalar_property(p)
                    && matches!(p.unit.as_deref(), Some("celsius" | "fahrenheit" | "kelvin")));
        }
        "shower" => {
            return is_battery_display_property(service, p)
                || (service == "shower"
                    && p.name == "water-temperature"
                    && is_numeric_scalar_property(p)
                    && matches!(p.unit.as_deref(), Some("celsius" | "fahrenheit" | "kelvin")));
        }
        "lock" | "door" | "safe-box" | "alertor" | "intercom" | "tracker" => {
            if is_battery_display_property(service, p) {
                return true;
            }
            if service == "intercom" && p.name == "battery-level" {
                return is_numeric_scalar_property(p)
                    && (p.unit.as_deref() == Some("percentage")
                        || p.value_range.as_deref().is_some_and(|r| {
                            r.len() == 3 && r[0] == 0.0 && r[1] == 100.0 && r[2] > 0.0
                        }));
            }
            return match (service, p.name.as_str()) {
                ("door", "door-state" | "status") | ("settings", "door-status") => {
                    p.value_list.is_some()
                }
                ("alertor" | "tracker", "status") => p.value_list.is_some(),
                ("custom", "ride-status") if category == "tracker" => p.format == "bool",
                _ => false,
            };
        }
        _ => {}
    }
    if is_battery_display_property(service, p) {
        return true;
    }
    let allowed_service = matches!(
        service,
        "temperature-humidity-sensor"
            | "weather-sensor"
            | "environment"
            | "occupancy-sensor"
            | "motion-sensor"
            | "gas-sensor"
            | "smoke-sensor"
            | "submersion-sensor"
            | "rain-sensor"
            | "magnet-sensor"
            | "vibration-sensor"
            | "illumination-sensor"
            | "illumination"
            | "pressure-sensor"
            | "air-monitor"
            | "air-quality-monitor"
    );
    if !allowed_service {
        return false;
    }
    let numeric = is_numeric_scalar_property(p);
    let enum_or_flag = p.format == "bool" || p.value_list.is_some();
    match p.name.as_str() {
        "temperature" => numeric && matches!(p.unit.as_deref(), Some("celsius" | "fahrenheit")),
        "relative-humidity" | "humidity" => numeric && p.unit.as_deref() == Some("percentage"),
        "illumination" => (numeric && p.unit.as_deref() == Some("lux")) || p.value_list.is_some(),
        "occupancy-status"
        | "contact-state"
        | "motion-state"
        | "motion-detection-state"
        | "submersion-state"
        | "rain-status"
        | "pressure-present-state"
        | "vibration-state"
        | "status" => enum_or_flag,
        "gas-concentration"
        | "smoke-concentration"
        | "pm2.5-density"
        | "pm10-density"
        | "co2-density"
        | "tvoc-density"
        | "hcho-density"
        | "air-quality-index"
        | "uv-index"
        | "air-quality"
        | "atmospheric-pressure" => {
            (numeric && (p.unit.is_some() || p.value_range.is_some())) || p.value_list.is_some()
        }
        _ => false,
    }
}

fn owned_passive_sensor(panel: &DevicePanel, device: &crate::models::Device, owner: &str) -> bool {
    panel.did == device.did
        && device.model == panel.model
        && !device.shared_read_only
        && !device.is_individually_shared()
        && device.split_route.is_none()
        && device.owner_id.as_deref().is_none_or(|v| v == owner)
        && panel.route_did.is_none()
        && device.unsupported_reason.is_none()
        && panel.unsupported_reason.is_none()
        && device
            .spec_type
            .as_ref()
            .is_none_or(|s| Some(s) == panel.spec_type.as_ref())
}

fn collect_passive_sensor_properties(panel: &DevicePanel, category: &str, only_missing: bool) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    let mut params = Vec::new();
    for service in &panel.services {
        for property in &service.properties {
            let address = (u64::from(property.siid), u64::from(property.piid));
            if !seen.insert(address) {
                continue;
            }
            if only_missing && property.code == Some(0) && property.value.is_some() {
                continue;
            }
            let Some((owner_service, bound)) = binding(panel, address) else {
                continue;
            };
            if passive_display_property(panel, category, owner_service, bound) {
                params.push(serde_json::json!({
                    "did": panel.did, "siid": address.0, "piid": address.1
                }));
            }
        }
    }
    params
}

fn valid_passive_value(property: &Property, value: &Value) -> bool {
    if !spec::valid_scalar(&property.format, value) {
        return false;
    }
    if let Some(list) = &property.value_list {
        return list.iter().any(|item| spec::values_equal(&item.value, value));
    }
    if let (Some(range), Some(v)) = (&property.value_range, value.as_f64()) {
        if range.len() != 3
            || !range.iter().all(|bound| bound.is_finite())
            || range[2] < 0.0
            || v < range[0] - 1e-8
            || v > range[1] + 1e-8
        {
            return false;
        }
    }
    true
}

// These BLE records are reported by a gateway. Never address a sleeping
// sensor or use a permission failure as authority to query another route.
pub(crate) fn passive_sensor_params(panel: &DevicePanel, device: &crate::models::Device, owner: &str) -> Vec<Value> {
    if !panel.did.starts_with("blt.") || !owned_passive_sensor(panel, device, owner) {
        return vec![];
    }
    let pinned: Option<&[(Key, &str, &str, &str, Option<&str>)]> = match (panel.model.as_str(), panel.spec_type.as_deref()) {
        ("miaomiaoce.sensor_ht.t9", Some("urn:miot-spec-v2:device:temperature-humidity-sensor:0000A00A:miaomiaoce-t9:1")) => Some(&[
            ((3,1001),"temperature-humidity-sensor","temperature","float",Some("celsius")),
            ((3,1002),"temperature-humidity-sensor","relative-humidity","uint8",Some("percentage")),
            ((2,1003),"battery","battery-level","uint8",Some("percentage"))]),
        ("miaomiaoce.sensor_ht.t2", Some("urn:miot-spec-v2:device:temperature-humidity-sensor:0000A00A:miaomiaoce-t2:1")) => Some(&[
            ((2,1),"temperature-humidity-sensor","temperature","float",Some("celsius")),
            ((2,2),"temperature-humidity-sensor","relative-humidity","float",Some("percentage")),
            ((3,1),"battery","battery-level","uint8",Some("percentage"))]),
        ("linp.flood.rs1bb", Some("urn:miot-spec-v2:device:submersion-sensor:0000A024:linp-rs1bb:1")) => Some(&[
            ((2,1006),"submersion-sensor","submersion-state","bool",None),
            ((3,1003),"battery","battery-level","uint8",Some("percentage"))]),
        _ => None,
    };
    if let Some(bindings) = pinned {
        return bindings.iter().filter_map(|&(address, service, name, format, unit)| {
            let (s,p) = binding(panel, address)?;
            (s == service && p.name == name && p.format == format && p.unit.as_deref() == unit
                && !p.access.iter().any(|a| a == "write")).then(|| serde_json::json!({
                    "did":panel.did, "siid":address.0, "piid":address.1
                }))
        }).collect();
    }
    // For non-pinned BLE devices, only short-circuit live datasource=2 reads
    // when the device is offline. Online BLE / BLE-Mesh devices must attempt
    // live reads first (preserving live values and writable settings) and then
    // fall back to owned_sensor_cache_params for any missing read-only fields.
    if device.online {
        return vec![];
    }
    let Some(category) = crate::capabilities::category(panel.spec_type.as_deref()) else {
        return vec![];
    };
    if !is_passive_display_category(panel.spec_type.as_deref()) {
        return vec![];
    }
    collect_passive_sensor_properties(panel, &category, false)
}

/// Owned non-BLE sleeping devices, locks, doorbells and outlet power meters
/// may reject direct datasource=2 reads with -704010000 on read-only display fields.
pub(crate) fn owned_sensor_cache_params(panel: &DevicePanel, device: &crate::models::Device, owner: &str) -> Vec<Value> {
    if !owned_passive_sensor(panel, device, owner) {
        return vec![];
    }
    let Some(category) = crate::capabilities::category(panel.spec_type.as_deref()) else {
        return vec![];
    };
    let allowed = is_passive_display_category(panel.spec_type.as_deref())
        || matches!(category.as_str(), "doorbell" | "video-doorbell" | "outlet");
    if !allowed {
        return vec![];
    }
    collect_passive_sensor_properties(panel, &category, true)
}

pub(crate) fn passive_records(panel: &DevicePanel, params: &[Value], rows: &[Value]) -> Vec<Value> {
    params.iter().filter_map(|param| {
        let address = key(param)?;
        let (_, property) = binding(panel, address)?;
        let mut matching = rows.iter().filter(|r| id(&r["did"]) == panel.did && key(r) == Some(address));
        let row = matching.next()?;
        (matching.next().is_none() && row["code"] == 0
            && valid_passive_value(property, &row["value"])).then(|| row.clone())
    }).collect()
}

#[test]
fn only_an_owned_exact_ble_binding_can_supply_cache_only_readings() {
    use serde_json::json;
    let mut panel: DevicePanel = serde_json::from_value(json!({
        "did":"blt.fixture","model":"miaomiaoce.sensor_ht.t9","name":"test",
        "specType":"urn:miot-spec-v2:device:temperature-humidity-sensor:0000A00A:miaomiaoce-t9:1",
        "services":[{"siid":2,"name":"battery","description":"","actions":[],"properties":[
            {"siid":2,"piid":1003,"name":"battery-level","format":"uint8","access":["read"],
             "description":"","unit":"percentage","valueRange":[0,100,1],"code":-704010000}]}]
    })).unwrap();
    let mut device: crate::models::Device = serde_json::from_value(json!({
        "did":panel.did,"name":"test","model":panel.model,"online":false,"roomId":"a","roomName":"a"
    })).unwrap();
    let params = passive_sensor_params(&panel,&device,"owner");
    assert_eq!(params.len(),1);
    let mut row = params[0].clone();
    row["code"]=json!(0);row["value"]=json!(0);row["updateTime"]=json!(1600000000);
    let rows = passive_records(&panel,&params,&[row.clone()]);
    spec::apply_reported(&mut panel,&rows,1700000000);
    let p=&panel.services[0].properties[0];
    assert_eq!(p.code,Some(-704010000));
    assert_eq!(p.last_reported.as_ref().unwrap().value,json!(0));
    assert_eq!(p.last_reported.as_ref().unwrap().updated_at,Some(1600000000));
    row["value"]=json!(101);
    assert!(passive_records(&panel,&params,&[row]).is_empty());
    device.shared_read_only=true;
    assert!(passive_sensor_params(&panel,&device,"owner").is_empty());
    device.shared_read_only=false;
    panel.services[0].properties[0].unit=None;
    assert!(passive_sensor_params(&panel,&device,"owner").is_empty());
}

#[test]
fn owned_ble_occupancy_and_smoke_sensors_read_validated_gateway_cache_without_writable_settings() {
    use serde_json::json;
    let mut occupancy: DevicePanel = serde_json::from_value(json!({
        "did":"blt.3.occupy","model":"xiaomi.sensor_occupy.03","name":"主卫人在传感器",
        "specType":"urn:miot-spec-v2:device:occupancy-sensor:0000A0BF:xiaomi-03:3",
        "services":[
            {"siid":2,"name":"occupancy-sensor","description":"","actions":[],"properties":[
                {"siid":2,"piid":1078,"name":"occupancy-status","format":"uint8","access":["read","notify"],
                 "description":"","valueList":[{"value":0,"description":"No One"},{"value":1,"description":"Has One"}]},
                {"siid":2,"piid":1005,"name":"illumination","format":"float","access":["read","notify"],
                 "description":"","unit":"lux","valueRange":[0,1000,1]},
                {"siid":2,"piid":5,"name":"no-one-determine-time","format":"uint16","access":["read","write"],
                 "description":"","unit":"seconds","valueRange":[10,300,1]}
            ]},
            {"siid":3,"name":"battery","description":"","actions":[],"properties":[
                {"siid":3,"piid":1003,"name":"battery-level","format":"uint8","access":["read","notify"],
                 "description":"","unit":"percentage","valueRange":[0,100,1]}
            ]}
        ]
    })).unwrap();
    let mut device: crate::models::Device = serde_json::from_value(json!({
        "did":occupancy.did,"name":"主卫人在传感器","model":occupancy.model,"online":true,"roomId":"a","roomName":"主卫"
    })).unwrap();
    // Online non-pinned BLE devices keep live datasource=2 reads first and use
    // owned_sensor_cache_params as validated fallback for missing display fields.
    assert!(passive_sensor_params(&occupancy, &device, "owner").is_empty());
    let fallback_keys: Vec<_> = owned_sensor_cache_params(&occupancy, &device, "owner")
        .iter()
        .filter_map(key)
        .collect();
    assert_eq!(fallback_keys, vec![(2, 1078), (2, 1005), (3, 1003)]);

    // Offline BLE devices short-circuit straight to validated gateway cache.
    device.online = false;
    let params = passive_sensor_params(&occupancy, &device, "owner");
    let keys: Vec<_> = params.iter().filter_map(key).collect();
    assert_eq!(keys, vec![(2, 1078), (2, 1005), (3, 1003)]);
    let records = passive_records(&occupancy, &params, &[
        json!({"did":"blt.3.occupy","siid":2,"piid":1078,"code":0,"value":1,"updateTime":1700000000}),
        json!({"did":"blt.3.occupy","siid":2,"piid":1005,"code":0,"value":12.5,"updateTime":1700000001}),
        json!({"did":"blt.3.occupy","siid":3,"piid":1003,"code":0,"value":88,"updateTime":1700000002}),
    ]);
    assert_eq!(records.len(), 3);
    spec::apply_reads(&mut occupancy, &[]);
    spec::apply_reported(&mut occupancy, &records, 1700000100);
    assert_eq!(occupancy.services[0].properties[0].code, Some(-1));
    assert_eq!(occupancy.services[0].properties[0].last_reported.as_ref().unwrap().value, json!(1));
    assert_eq!(occupancy.services[0].properties[1].last_reported.as_ref().unwrap().value, json!(12.5));
    assert_eq!(occupancy.services[1].properties[0].last_reported.as_ref().unwrap().value, json!(88));

    // Reject unknown enum and out-of-range readings.
    let bad = passive_records(&occupancy, &params, &[
        json!({"did":"blt.3.occupy","siid":2,"piid":1078,"code":0,"value":9}),
        json!({"did":"blt.3.occupy","siid":2,"piid":1005,"code":0,"value":1500.0}),
        json!({"did":"blt.3.occupy","siid":3,"piid":1003,"code":0,"value":101}),
    ]);
    assert!(bad.is_empty());

    // Foreign owner or shared device must never use gateway cache.
    device.owner_id = Some("someone-else".into());
    assert!(passive_sensor_params(&occupancy, &device, "owner").is_empty());

    // Smoke sensor with single-use-battery battery-state and writable mute excluded.
    let smoke: DevicePanel = serde_json::from_value(json!({
        "did":"blt.4.smoke","model":"bkxh.sensor_smoke.s1","name":"小米烟感卫士",
        "specType":"urn:miot-spec-v2:device:smoke-sensor:0000A023:bkxh-s1:1:0000D020",
        "services":[
            {"siid":2,"name":"smoke-sensor","description":"","actions":[],"properties":[
                {"siid":2,"piid":1004,"name":"status","format":"uint8","access":["read","notify"],
                 "description":"","valueList":[{"value":1,"description":"Normal Monitoring"},{"value":2,"description":"In Fire Alarm"}]},
                {"siid":2,"piid":1059,"name":"mute","format":"bool","access":["read","write","notify"],"description":""}
            ]},
            {"siid":4,"name":"single-use-battery","description":"","actions":[],"properties":[
                {"siid":4,"piid":1132,"name":"battery-state","format":"uint8","access":["read","notify"],
                 "description":"","valueList":[{"value":0,"description":"Fully"},{"value":1,"description":"Low"}]}
            ]}
        ]
    })).unwrap();
    let smoke_device: crate::models::Device = serde_json::from_value(json!({
        "did":smoke.did,"name":"小米烟感卫士","model":smoke.model,"online":false,"roomId":"a","roomName":"厨房"
    })).unwrap();
    let smoke_keys: Vec<_> = passive_sensor_params(&smoke, &smoke_device, "owner").iter().filter_map(key).collect();
    assert_eq!(smoke_keys, vec![(2, 1004), (4, 1132)]);
}

#[test]
fn owned_non_ble_sensor_cache_covers_missing_status_only_and_handles_numeric_did() {
    use serde_json::json;
    let panel: DevicePanel = serde_json::from_value(json!({
        "did":"123456","model":"lumi.sensor_smoke.mcn02","name":"小米烟感卫士",
        "specType":"urn:miot-spec-v2:device:smoke-sensor:0000A023:lumi-mcn02:1",
        "services":[
            {"siid":2,"name":"smoke-sensor","description":"","actions":[],"properties":[
                {"siid":2,"piid":1,"name":"status","format":"uint8","access":["read","notify"],
                 "description":"","code":-704010000,"valueList":[{"value":1,"description":"Busy"},{"value":2,"description":"Fault"}]}
            ]},
            {"siid":3,"name":"battery","description":"","actions":[],"properties":[
                {"siid":3,"piid":1,"name":"battery-level","format":"uint8","access":["read","notify"],
                 "description":"","unit":"percentage","valueRange":[0,100,1],"code":0,"value":95}
            ]}
        ]
    })).unwrap();
    let mut device: crate::models::Device = serde_json::from_value(json!({
        "did":"123456","name":"小米烟感卫士","model":"lumi.sensor_smoke.mcn02","online":true,"roomId":"a","roomName":"厨房"
    })).unwrap();
    assert!(passive_sensor_params(&panel, &device, "owner").is_empty());
    let params = owned_sensor_cache_params(&panel, &device, "owner");
    assert_eq!(params.iter().filter_map(key).collect::<Vec<_>>(), vec![(2, 1)]);
    // Cloud rows may encode numeric DIDs as JSON numbers.
    let validated = passive_records(&panel, &params, &[
        json!({"did":123456,"siid":2,"piid":1,"code":0,"value":1,"updateTime":1700000050}),
    ]);
    assert_eq!(validated.len(), 1);
    device.shared_read_only = true;
    assert!(owned_sensor_cache_params(&panel, &device, "owner").is_empty());

    // Non-sensor switch-only outlet remains excluded from owned_sensor_cache_params,
    // while a validated read-only watt property on an owned outlet is included (never switch.on).
    let outlet: DevicePanel = serde_json::from_value(json!({
        "did":"999","model":"xiaomi.plug.2pro","name":"小米智能插座",
        "specType":"urn:miot-spec-v2:device:outlet:0000A002:xiaomi-2pro:1:0000D032",
        "services":[
            {"siid":2,"name":"switch","description":"","actions":[],"properties":[
                {"siid":2,"piid":1,"name":"on","format":"bool","access":["read","write"],"description":"","code":-704010000}
            ]},
            {"siid":3,"name":"power-consumption","description":"","actions":[],"properties":[
                {"siid":3,"piid":2,"name":"electric-power","format":"uint16","unit":"watt","valueRange":[0,2500,1],"access":["read","notify"],"description":"","code":-704010000}
            ]}
        ]
    })).unwrap();
    let outlet_device: crate::models::Device = serde_json::from_value(json!({
        "did":"999","name":"小米智能插座","model":"xiaomi.plug.2pro","online":true,"roomId":"a","roomName":"客厅"
    })).unwrap();
    let outlet_cache = owned_sensor_cache_params(&outlet, &outlet_device, "owner");
    assert_eq!(outlet_cache.iter().filter_map(key).collect::<Vec<_>>(), vec![(3, 2)]);

    // Owned BLE lock reads door-state and battery-level only; online tries live first,
    // offline short-circuits to gateway cache, and owned_sensor_cache_params fills gaps.
    let lock_raw: Value = serde_json::from_str(include_str!("../fixtures/catalog/lock--lumi.lock.mcn002.json")).unwrap();
    let mut lock_dev: crate::models::Device = serde_json::from_value(json!({
        "did":"blt.4.lock","name":"智能门锁","model":"lumi.lock.mcn002","online":true,"specType":lock_raw["type"],"roomId":"a","roomName":"玄关"
    })).unwrap();
    let lock_panel = spec::parse_panel(&lock_dev, &lock_raw).unwrap();
    assert!(passive_sensor_params(&lock_panel, &lock_dev, "owner").is_empty());
    assert_eq!(
        owned_sensor_cache_params(&lock_panel, &lock_dev, "owner").iter().filter_map(key).collect::<Vec<_>>(),
        vec![(3, 1021), (4, 1003)]
    );
    lock_dev.online = false;
    assert_eq!(
        passive_sensor_params(&lock_panel, &lock_dev, "owner").iter().filter_map(key).collect::<Vec<_>>(),
        vec![(3, 1021), (4, 1003)]
    );

    // Air monitor unitless PM2.5 / PM10 / AQI with valueRange are included; writable fields excluded.
    let air_raw: Value = serde_json::from_str(include_str!("../fixtures/catalog/air-monitor--heiman.airmonitor.hs2ai.json")).unwrap();
    let mut air_dev: crate::models::Device = serde_json::from_value(json!({
        "did":"blt.4.air","name":"空气检测仪","model":"heiman.airmonitor.hs2ai","online":true,"specType":air_raw["type"],"roomId":"a","roomName":"卧室"
    })).unwrap();
    let air_panel = spec::parse_panel(&air_dev, &air_raw).unwrap();
    assert!(passive_sensor_params(&air_panel, &air_dev, "owner").is_empty());
    let air_fallback_keys: Vec<_> = owned_sensor_cache_params(&air_panel, &air_dev, "owner").iter().filter_map(key).collect();
    assert!(air_fallback_keys.contains(&(3, 1))); // air-quality-index
    assert!(air_fallback_keys.contains(&(3, 5))); // pm10-density (no unit)
    assert!(air_fallback_keys.contains(&(3, 6))); // pm2.5-density (no unit)
    assert!(air_fallback_keys.contains(&(3, 9))); // tvoc-density
    assert!(!air_fallback_keys.contains(&(1, 3))); // writable on excluded
    air_dev.online = false;
    let air_keys: Vec<_> = passive_sensor_params(&air_panel, &air_dev, "owner").iter().filter_map(key).collect();
    assert_eq!(air_keys, air_fallback_keys);
}

#[tokio::test]
async fn outlet_reads_switch_and_power_individually_even_when_extra_settings_fail() {
    use serde_json::json;
    let panel: DevicePanel = serde_json::from_value(json!({
        "did":"plug-1","model":"xiaomi.plug.2pro",
        "specType":"urn:miot-spec-v2:device:outlet:0000A002:xiaomi-2pro:1:0000D032",
        "services":[
            {"siid":2,"name":"switch","description":"switch","actions":[],"properties":[
                {"siid":2,"piid":1,"name":"on","format":"bool","description":"on","access":["read","write"]},
                {"siid":2,"piid":2,"name":"default-power-on-state","format":"uint8","description":"def","access":["read","write"]}
            ]},
            {"siid":3,"name":"power-consumption","description":"power","actions":[],"properties":[
                {"siid":3,"piid":2,"name":"electric-power","format":"uint16","unit":"watt","valueRange":[0,2500,1],"description":"power","access":["read","notify"]}
            ]}
        ]
    })).unwrap();
    let calls = std::cell::RefCell::new(Vec::new());
    let rows = read_display(&panel, display_params(&panel), |batch| {
        calls.borrow_mut().push(batch.iter().filter_map(key).collect::<Vec<_>>());
        async move {
            if batch.len() == 1 && batch[0]["siid"] == 2 && batch[0]["piid"] == 1 {
                Ok(vec![json!({"did":"plug-1","siid":2,"piid":1,"code":0,"value":true})])
            } else if batch.len() == 1 && batch[0]["siid"] == 3 && batch[0]["piid"] == 2 {
                Ok(vec![json!({"did":"plug-1","siid":3,"piid":2,"code":0,"value":18})])
            } else {
                Err(AppError::protocol())
            }
        }
    }).await.unwrap();
    assert_eq!(calls.borrow()[0], vec![(2, 1)]);
    assert_eq!(calls.borrow()[1], vec![(3, 2)]);
    assert!(rows.iter().any(|r| r["siid"] == 3 && r["piid"] == 2 && r["value"] == 18));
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

fn needs_panel_recovery(panel: &DevicePanel, (address, row): (Key, Option<&Value>)) -> bool {
    if needs_single_read(row) {
        return true;
    }
    row.is_some_and(|row| row["code"] == 0
        && binding(panel, address).is_some_and(|(_, property)| {
            property.access.iter().any(|a| a == "write")
                && spec::validate_value(property, &row["value"]).is_err()
        }))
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
        let mut power_switches = Vec::new();
        let mut watts = Vec::new();
        let mut rest = Vec::new();
        for row in params {
            match key(&row).and_then(|k| binding(panel, k)) {
                Some((service, p)) if matches!(service, "switch" | "outlet") && p.name == "on" && p.format == "bool" => {
                    power_switches.push(row);
                }
                Some((_, p)) if crate::energy::meter::display(panel, p).flatten().is_some_and(|c| c.unit == "W") => {
                    watts.push(row);
                }
                _ => rest.push(row),
            }
        }
        power_switches.extend(watts);
        (power_switches, rest)
    } else { partition(panel, params) };
    let mut rows = HashMap::new();
    let mut error = None;
    let did = panel.control_did();
    let core_deadline = tokio::time::Instant::now() + CORE_BUDGET;
    // KTBL02LM can reject its power endpoint even while reporting the other four fields.
    let size = if outlet || panel.model=="lumi.acpartner.v2" { 1 } else { core_batch_size(panel) };
    let mut attempted = Vec::new();
    // Match the independent shortcut read. Optional settings must not mask
    // the live power gate, even when their entire request fails.
    let independent = core.iter().take_while(|row| {
        key(row).and_then(|k| binding(panel, k)).is_some_and(|(service, p)| {
            (matches!(service, "fan" | "ceiling-fan") || service=="air-conditioner" &&
                crate::capabilities::climate_partner(&panel.model,panel.spec_type.as_deref())) && p.name == "on" && p.format == "bool"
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
    // A confirmation read never uses this recovery path.
    let missing = core.iter()
        .filter(|row| key(row).is_some_and(|address| {
            (!attempted.contains(&Some(address)) || (crate::capabilities::climate_partner(&panel.model,panel.spec_type.as_deref())
                && binding(panel,address).is_some_and(|(s,p)|s=="air-conditioner" && p.name=="on"))) && needs_panel_recovery(panel, (address, rows.get(&address)))
        }))
        .take(CORE_SINGLE_READS)
        .cloned()
        .collect::<Vec<_>>();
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
    let mut extra_singles = Vec::new();
    for batch in extra.chunks(extra_size) {
        let Ok(response) = tokio::time::timeout_at(extra_deadline, read(batch.to_vec())).await
        else {
            break;
        };
        let before_count = rows.len();
        collect_batch(did, batch, response, &mut rows, &mut error)?;
        // If an extra multi-property batch yielded no rows (e.g. one bad vendor
        // property broke the whole batch), queue bounded individual recovery.
        if batch.len() > 1 && rows.len() == before_count {
            for param in batch {
                if extra_singles.len() >= CORE_SINGLE_READS {
                    break;
                }
                if key(param).is_some_and(|address| !rows.contains_key(&address)) {
                    extra_singles.push(param.clone());
                }
            }
        }
    }
    for param in extra_singles {
        let now = tokio::time::Instant::now();
        if now >= extra_deadline {
            break;
        }
        let batch = vec![param];
        if let Ok(response) =
            tokio::time::timeout_at(extra_deadline.min(now + ONE_READ_BUDGET), read(batch.clone()))
                .await
        {
            collect_batch(did, &batch, response, &mut rows, &mut error)?;
        }
    }
    // A successful transport response with an invalid control value must not
    // seed a control after the recovery budget has been spent.
    for (&address, row) in &mut rows {
        if row["code"] == 0 && needs_panel_recovery(panel, (address, Some(row))) {
            #[cfg(feature = "desktop")]
            if let Some((_,p))=binding(panel,address) {
                crate::state::feedback::note_invalid(p,&row["value"]);
            }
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

    #[test]
    fn breaker_requests_only_verified_readings() {
        let raw:Value=serde_json::from_str(include_str!("../fixtures/fiser.valve.bhq2p.json")).unwrap();
        let d=serde_json::from_value(json!({"did":"fixture","name":"AC","model":"fiser.valve.bhq2p","online":true,"specType":raw["type"],"roomId":"","roomName":""})).unwrap();
        let panel=spec::parse_panel(&d,&raw).unwrap();
        let fields=display_params(&panel);
        assert_eq!(fields.len(),7,"{fields:?}");
        assert!(!fields.iter().any(|p|p["siid"]==4));
    }

    #[tokio::test]
    async fn ktbl02lm_missing_power_does_not_hide_mode_temperature_fan_or_swing() {
        let raw:Value=serde_json::from_str(include_str!("../fixtures/acpartner-v2.json")).unwrap();
        let d=serde_json::from_value(json!({"did":"fixture","name":"AC","model":"lumi.acpartner.v2","online":true,"specType":raw["type"],"roomId":"","roomName":""})).unwrap();
        let panel=spec::parse_panel(&d,&raw).unwrap();
        let rows=read_display(&panel,display_params(&panel),|mut batch|{
            assert_eq!(batch.len(),1);
            for p in &mut batch {
                let addr=(p["siid"].as_u64().unwrap(),p["piid"].as_u64().unwrap());
                p["code"]=json!(if addr==(2,1){-706012014}else{0});
                p["value"]=match addr{(2,1)=>Value::Null,(2,2)=>json!(3),(2,3)=>json!(25),
                    (3,1)=>json!(1),(3,2)=>json!(false),_=>panic!("unexpected property")};
            }
            std::future::ready(Ok(batch))
        }).await.unwrap();
        assert_eq!(rows.iter().filter(|p|p["code"]==0).count(),4);
        assert_eq!(rows.iter().filter(|p|p["code"]==-706012014).count(),1);
    }
    #[tokio::test]
    async fn companion_retries_only_a_transient_ac_read_without_touching_the_relay() {
        let raw:Value=serde_json::from_str(include_str!("../fixtures/catalog/air-condition-outlet--cuco.acpartner.cp6.json")).unwrap();
        let d=serde_json::from_value(json!({"did":"fixture","name":"AC","model":"cuco.acpartner.cp6","online":true,"specType":raw["type"],"roomId":"","roomName":""})).unwrap();
        let panel=spec::parse_panel(&d,&raw).unwrap();
        let params=display_params(&panel);
        assert!(!params.iter().any(|p|p["siid"]==2&&p["piid"]==1));
        for denial in [false,true]{
            let count=std::cell::Cell::new(0);
            let rows=read_display(&panel,params.clone(),|batch|{
                let mut response=vec![];
                for mut param in batch{
                    if param["siid"]==3 && param["piid"]==1{
                        count.set(count.get()+1);
                        if denial{return std::future::ready(Err(AppError::new("permissionDenied","",false)))}
                        if count.get()==1{return std::future::ready(Err(AppError::new("network","",true)))}
                        param["code"]=json!(0);param["value"]=json!(true);
                    }else{param["code"]=json!(-704010000)}
                    response.push(param);
                }
                std::future::ready(Ok(response))
            }).await;
            if denial{assert_eq!(rows.unwrap_err().kind,"permissionDenied");assert_eq!(count.get(),1)}
            else{assert_eq!(count.get(),2);assert!(rows.unwrap().iter().any(|p|p["siid"]==3&&p["piid"]==1&&p["value"]==true));}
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
    fn detail_queries_use_actual_bindings_and_leave_hidden_settings_out() {
        let mut panel: DevicePanel = serde_json::from_value(json!({
            "did":"fixture", "model":"xiaomi.airc.h21h00",
            "specType":"urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h21h00:4",
            "services":[
                {"siid":8,"name":"air-conditioner","description":"AC","actions":[],"properties":[
                    {"siid":8,"piid":9,"name":"on","description":"Power","format":"bool","access":["read","write"]},
                    {"siid":8,"piid":2,"name":"sleep-mode","description":"Night","format":"bool","access":["read","write"]}]},
                {"siid":7,"name":"fan-control","description":"Fan","actions":[],"properties":[
                    {"siid":7,"piid":5,"name":"speed-level","description":"Speed","format":"uint8","access":["read","write"],"valueRange":[1,8,1]}]},
                {"siid":6,"name":"indicator-light","description":"LED","actions":[],"properties":[
                    {"siid":6,"piid":1,"name":"on","description":"LED","format":"bool","access":["read","write"]}]}
            ]
        })).unwrap();
        let addresses = |p: &DevicePanel| display_params(p).iter().filter_map(key).collect::<Vec<_>>();
        assert_eq!(addresses(&panel), [(8,9), (7,5)]);
        panel.services.push(panel.services[1].clone());
        assert_eq!(addresses(&panel), [(8,9)]);
        panel.model = "philips.light.pceil".into();
        panel.spec_type = Some("urn:miot-spec-v2:device:light:0000A001:philips-pceil:1".into());
        panel.services[0].name = "light".into();
        assert_eq!(addresses(&panel), [(8,9)]);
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

    #[tokio::test]
    async fn extra_batch_failure_isolates_bad_vendor_property_and_recovers_siblings() {
        let panel: DevicePanel = serde_json::from_value(json!({
            "did":"extra-iso","model":"vendor.custom.v1",
            "specType":"urn:miot-spec-v2:device:garbage-can:0000A000:vendor-v1:1",
            "services":[{
                "siid":2,"name":"garbage-can","description":"Can","actions":[],
                "properties":(1..=8).map(|piid| json!({
                    "siid":2,"piid":piid,"name":format!("field-{piid}"),"description":format!("Field {piid}"),
                    "format":"uint8","access":["read"]
                })).collect::<Vec<_>>()
            }]
        })).unwrap();
        let rows = read_display(&panel, spec::read_params(&panel), |batch| async move {
            let piids: Vec<u64> = batch.iter().map(|r| r["piid"].as_u64().unwrap()).collect();
            if piids.len() > 1 && piids.contains(&7) {
                return Err(AppError::protocol());
            }
            if piids == vec![7] {
                return Err(AppError::protocol());
            }
            Ok(piids
                .into_iter()
                .map(|piid| json!({"did":"extra-iso","siid":2,"piid":piid,"code":0,"value":piid * 10}))
                .collect())
        })
        .await
        .unwrap();
        let by_piid: HashMap<u64, Value> = rows
            .into_iter()
            .map(|r| (r["piid"].as_u64().unwrap(), r))
            .collect();
        assert_eq!(by_piid[&6]["value"], 60);
        assert_eq!(by_piid[&8]["value"], 80);
        assert!(!by_piid.contains_key(&7));
    }
}
