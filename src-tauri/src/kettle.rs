//! Only the public settings are writable. Program commands require a separately
//! verified argument contract, including the distinction between water profiles.
use crate::{
    cloud::Cloud,
    error::{AppError, Result},
    models::{DevicePanel, Property},
};
use serde_json::{json, Value};

pub(crate) fn writable(panel: &DevicePanel, siid: u32, piid: u32) -> bool {
    let mut services = panel.services.iter().filter(|s| s.name == "kettle");
    let Some(s) = services.next() else {
        return false;
    };
    if services.next().is_some()
        || s.siid != siid
        || panel.route_did.is_some()
        || panel.unsupported_reason.is_some()
        || panel.services.iter().filter(|v| v.siid == siid).count() != 1
        || s.properties.iter().filter(|v| v.piid == piid).count() != 1
    {
        return false;
    }
    let Some(p) = s
        .properties
        .iter()
        .find(|p| p.piid == piid && p.siid == siid)
    else {
        return false;
    };
    if p.unsupported_reason.is_some()
        || !["read", "write"]
            .iter()
            .all(|v| p.access.iter().any(|a| a == v))
    {
        return false;
    }
    let unique = s.properties.iter().filter(|v| v.name == p.name).count() == 1;
    let spec = panel.spec_type.as_deref().unwrap_or("");
    let known = |model: &str, versions: &[&str]| {
        panel.model == format!("xiaomi.kettle.{model}")
            && versions.iter().any(|v| {
                spec == format!("urn:miot-spec-v2:device:kettle:0000A009:xiaomi-{model}:{v}")
            })
    };
    let setting = match p.name.as_str() {
        "keep-warm-temperature" | "target-temperature" => {
            let regular = unique
                || p.name == "keep-warm-temperature"
                    && siid == 2
                    && (piid == 8 && (known("mek01", &["1", "2"]) || known("mek02", &["1"]))
                        || piid == 29 && known("mek21", &["1", "2", "3"]));
            regular
                && p.unit.as_deref() == Some("celsius")
                && (crate::capabilities::valid_range(p) || crate::capabilities::valid_choices(p))
        }
        "mode" => unique && crate::capabilities::valid_choices(p),
        "on" | "auto-keep-warm" => unique && p.format == "bool",
        _ => false,
    };
    setting && !(known("mek21", &["4"]) && matches!(piid, 27 | 29 | 33 | 38))
}

fn guards(panel: &DevicePanel) -> impl Iterator<Item = &Property> {
    panel.services.iter().flat_map(|s| {
        s.properties.iter().filter(move |p| {
            s.name == "kettle" && matches!(p.name.as_str(), "fault" | "status")
                || p.name == "remote-controllable"
                || s.name == "physical-controls-locked"
                    && matches!(p.name.as_str(), "current-physical-control-lock" | "physical-controls-locked")
        })
    })
}

// The zero-input stop action has a separate state guard.
// The mek101 specification marks that action as assistant-only.
pub(crate) fn cancellation(panel: &DevicePanel, siid: u32, aiid: u32) -> bool {
    let spec = panel.spec_type.as_deref().unwrap_or_default();
    let known = |suffix: &str, versions: &[&str]| {
        panel.model == format!("xiaomi.kettle.{suffix}")
            && versions.iter().any(|v| {
                spec == format!("urn:miot-spec-v2:device:kettle:0000A009:xiaomi-{suffix}:{v}")
            })
    };
    if siid != 2
        || panel.route_did.is_some()
        || panel.unsupported_reason.is_some()
        || !(aiid == 2 && (known("mek01", &["1", "2"]) || known("mek02", &["1"]))
            || aiid == 1 && known("mek21", &["1", "2", "3", "4"]))
    {
        return false;
    }
    let mut services = panel
        .services
        .iter()
        .filter(|s| s.siid == siid || s.name == "kettle");
    let Some(s) = services.next() else {
        return false;
    };
    if services.next().is_some() || s.name != "kettle" || s.siid != siid {
        return false;
    }
    let mut actions = s
        .actions
        .iter()
        .filter(|a| a.aiid == aiid || a.name == "cancel-cooking");
    actions.next().is_some_and(|a| {
        a.name == "cancel-cooking"
            && a.aiid == aiid
            && a.siid == siid
            && a.inputs.is_empty()
            && a.out.is_empty()
            && a.unsupported_reason.is_none()
    }) && actions.next().is_none()
}

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Set { siid: u32, piid: u32, turn_on: bool },
    Cancel,
    Start,
}

// A reported power-off state permits exactly one transition on verified layouts.
// Never use "off" as a generic idle state for temperature or mode writes.
fn power_target(panel: &DevicePanel, operation: Operation) -> Option<&Property> {
    let Operation::Set {
        siid: 2,
        piid,
        turn_on: true,
    } = operation
    else {
        return None;
    };
    let spec = panel.spec_type.as_deref()?;
    match (panel.model.as_str(), spec, piid) {
        ("xiaomi.kettle.mek02", "urn:miot-spec-v2:device:kettle:0000A009:xiaomi-mek02:1", 19) => (),
        ("xiaomi.kettle.mek21", _, 23)
            if matches!(
                spec.strip_prefix("urn:miot-spec-v2:device:kettle:0000A009:xiaomi-mek21:"),
                Some("1" | "2" | "3" | "4")
            ) =>
        {
            ()
        }
        _ => return None,
    }
    if !writable(panel, 2, piid) {
        return None;
    }
    panel
        .services
        .iter()
        .find(|s| s.siid == 2)?
        .properties
        .iter()
        .find(|p| {
            p.piid == piid
                && p.name == "on"
                && p.format == "bool"
                && p.value_list.is_none()
                && p.value_range.is_none()
        })
}

fn allowed(panel: &DevicePanel, rows: &[Value], operation: Operation) -> bool {
    let remote_id = match panel.model.as_str() {
        "xiaomi.kettle.mek101" => Some(9),
        "xiaomi.kettle.mek21"
            if panel
                .spec_type
                .as_deref()
                .is_some_and(|v| v.ends_with(":3") || v.ends_with(":4")) =>
        {
            Some(8)
        }
        _ => None,
    };
    if let Some(id) = remote_id {
        let mut services = panel.services.iter().filter(|s| s.siid == id);
        let Some(s) = services.next() else {
            return false;
        };
        let mut fields = s.properties.iter().filter(|p| p.piid == 1);
        if services.next().is_some()
            || s.name != "recommended-standard"
            || !fields.next().is_some_and(|p| {
                p.name == "remote-controllable" && p.siid == id && p.format == "bool"
            })
            || fields.next().is_some()
        {
            return false;
        }
    }
    let mut seen = std::collections::HashSet::new();
    for p in guards(panel) {
        let mut matches = rows.iter().filter(|r| {
            crate::models::id(&r["did"]) == panel.control_did()
                && r["siid"] == p.siid
                && r["piid"] == p.piid
        });
        let Some(row) = matches.next() else {
            return false;
        };
        let v = &row["value"];
        if !p.access.iter().any(|a| a == "read")
            || !seen.insert(&p.name)
            || matches.next().is_some()
            || p.unsupported_reason.is_some()
            || row["code"] != 0
            || crate::spec::validate_value(p, v).is_err()
        {
            return false;
        }
        match p.name.as_str() {
            "remote-controllable" if v == true => (),
            "current-physical-control-lock" | "physical-controls-locked"
                if p.format == "bool" && (v == false || matches!(operation, Operation::Cancel)) => (),
            "fault" if v == 0 || v == false => (),
            "status"
                if p.value_list.as_ref().is_some_and(|list| {
                    list.iter().any(|o| {
                        if matches!(operation, Operation::Start) {
                            return o.value == *v && v == 1 && o.description.eq_ignore_ascii_case("standby");
                        }
                        if matches!(operation, Operation::Cancel) {
                            return o.value == *v
                                && v == 2
                                && o.description.eq_ignore_ascii_case("heating");
                        }
                        if o.value != *v {
                            return false;
                        }
                        if matches!(
                            o.description.to_ascii_lowercase().as_str(),
                            "off" | "power off"
                        ) {
                            let Some(on) = power_target(panel, operation) else {
                                return false;
                            };
                            if (p.siid, p.piid) != (2, 1)
                                || v != (if on.piid == 19 { 0 } else { 10 })
                            {
                                return false;
                            }
                            let mut live = rows.iter().filter(|row| {
                                crate::models::id(&row["did"]) == panel.control_did()
                                    && row["siid"] == on.siid
                                    && row["piid"] == on.piid
                            });
                            return live
                                .next()
                                .is_some_and(|r| r["code"] == 0 && r["value"] == false)
                                && live.next().is_none();
                        }
                        matches!(
                            o.description.to_ascii_lowercase().as_str(),
                            "standby"
                                | "heat finished"
                                | "idle"
                                | "keep warm"
                                | "keeping warm"
                                | "ready"
                        )
                    })
                }) =>
            {
                ()
            }
            _ => return false,
        }
    }
    !panel.model.starts_with("xiaomi.kettle.mek")
        || (seen.iter().any(|n| n.as_str() == "fault")
            && seen.iter().any(|n| n.as_str() == "status"))
}

mod program;
pub(crate) use program::{can_start, preflight_start};

pub(crate) async fn preflight(
    cloud: &Cloud,
    panel: &DevicePanel,
    operation: Operation,
) -> Result<()> {
    let params: Vec<_> = guards(panel)
        .chain(power_target(panel, operation))
        .filter(|p| p.access.iter().any(|a| a == "read"))
        .map(|p| json!({"did":panel.control_did(),"siid":p.siid,"piid":p.piid}))
        .collect();
    let rows = if params.is_empty() {
        vec![]
    } else {
        Box::pin(cloud.read(params)).await?
    };
    if !allowed(panel, &rows, operation) {
        return Err(AppError::new(
            "unavailable",
            "当前无法确认电热水瓶控制条件。",
            false,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const SETTING: Operation = Operation::Set {
        siid: 2,
        piid: 7,
        turn_on: true,
    };
    #[test]
    fn only_verified_cancel_while_heating() {
        let mut p:DevicePanel=serde_json::from_value(json!({"did":"fixture","model":"xiaomi.kettle.mek01","specType":"urn:miot-spec-v2:device:kettle:0000A009:xiaomi-mek01:1",
           "services":[{"siid":2,"name":"kettle","description":"","actions":[{"name":"cancel-cooking","siid":2,"aiid":2,"description":"","in":[],"out":[]}],
             "properties":[{"name":"status","siid":2,"piid":1,"description":"","access":["read"],"format":"uint8","valueList":[{"value":2,"description":"Heating"},{"value":1,"description":"Standby"}]},
              {"name":"fault","siid":2,"piid":4,"description":"","access":["read"],"format":"uint8"}]}]})).unwrap();
        let mut rows = vec![
            json!({"did":"fixture","siid":2,"piid":1,"value":2,"code":0}),
            json!({"did":"fixture","siid":2,"piid":4,"value":0,"code":0}),
        ];
        assert!(cancellation(&p, 2, 2) && allowed(&p, &rows, Operation::Cancel));
        assert!(!allowed(&p, &rows, SETTING));
        rows[0]["value"] = json!(1);
        assert!(!allowed(&p, &rows, Operation::Cancel));
        assert!(!cancellation(&p, 2, 1));
        p.services[0].actions[0].inputs.push(1);
        assert!(!cancellation(&p, 2, 2));
    }
    #[test]
    fn off_only_allows_verified_power_on_with_a_fresh_switch_read() {
        for (model, version, piid, off, label) in [
            ("mek02", 1, 19, 0, "Power Off"),
            ("mek21", 2, 23, 10, "Off"),
        ] {
            let panel:DevicePanel=serde_json::from_value(json!({"did":"fixture","model":format!("xiaomi.kettle.{model}"),
                "specType":format!("urn:miot-spec-v2:device:kettle:0000A009:xiaomi-{model}:{version}"),
                "services":[{"siid":2,"name":"kettle","description":"","actions":[],"properties":[
                  {"siid":2,"piid":1,"name":"status","format":"uint8","description":"","access":["read"],"valueList":[{"value":off,"description":label}]},
                  {"siid":2,"piid":4,"name":"fault","format":"uint8","description":"","access":["read"]},
                  {"siid":2,"piid":piid,"name":"on","format":"bool","description":"","access":["read","write"]}]}]})).unwrap();
            let op = Operation::Set {
                siid: 2,
                piid,
                turn_on: true,
            };
            let mut rows = vec![
                json!({"did":"fixture","siid":2,"piid":1,"code":0,"value":off}),
                json!({"did":"fixture","siid":2,"piid":4,"code":0,"value":0}),
                json!({"did":"fixture","siid":2,"piid":piid,"code":0,"value":false}),
            ];
            assert!(allowed(&panel, &rows, op));
            for wrong in [
                SETTING,
                Operation::Cancel,
                Operation::Set {
                    siid: 2,
                    piid,
                    turn_on: false,
                },
            ] {
                assert!(!allowed(&panel, &rows, wrong));
            }
            assert!(!allowed(&panel, &rows[..2], op));
            rows[2]["value"] = json!(true);
            assert!(!allowed(&panel, &rows, op));
            rows[2]["value"] = json!(false);
            rows[1]["value"] = json!(1);
            assert!(!allowed(&panel, &rows, op));
        }
    }
    #[test]
    fn require_direct_status_fault_and_remote_permission() {
        let prop = |piid, name, format| json!({"name":name,"format":format,"piid":piid,"siid":2,"description":name,"access":["read"]});
        let mut status = prop(1, "status", "uint8");
        status["valueList"] = json!([{"value":1,"description":"Standby"}]);
        let mut remote = prop(1, "remote-controllable", "bool");
        remote["siid"] = json!(9);
        let panel:DevicePanel=serde_json::from_value(json!({"model":"xiaomi.kettle.mek101","did":"fixture","services":[{
            "name":"kettle","siid":2,"description":"kettle","actions":[],"properties":[status,prop(4,"fault","uint8")]},{"name":"recommended-standard","siid":9,"description":"","actions":[],"properties":[remote]}]})).unwrap();
        let row = |piid, value: Value| json!({"did":"fixture","siid":2,"piid":piid,"value":value,"code":0});
        let mut rows = vec![
            row(1, json!(1)),
            row(4, json!(0)),
            json!({"did":"fixture","siid":9,"piid":1,"code":0,"value":true}),
        ];
        assert!(allowed(&panel, &rows, SETTING));
        for (index, v) in [(0, json!(2)), (1, json!(3)), (2, json!(false))] {
            let mut bad = rows.clone();
            bad[index]["value"] = v;
            assert!(!allowed(&panel, &bad, SETTING));
        }
        rows.pop();
        assert!(!allowed(&panel, &rows, SETTING));
    }
}
