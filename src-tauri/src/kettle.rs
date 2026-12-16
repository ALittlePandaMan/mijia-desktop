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
        })
    })
}

// Only the zero-input stop action is a standalone desktop operation.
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

fn allowed(panel: &DevicePanel, rows: &[Value], cancel: bool) -> bool {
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
        if !seen.insert(&p.name)
            || matches.next().is_some()
            || p.unsupported_reason.is_some()
            || row["code"] != 0
            || crate::spec::validate_value(p, v).is_err()
        {
            return false;
        }
        match p.name.as_str() {
            "remote-controllable" if v == true => (),
            "fault" if v == 0 || v == false => (),
            "status"
                if p.value_list.as_ref().is_some_and(|list| {
                    list.iter().any(|o| {
                        if cancel {
                            return o.value == *v
                                && v == 2
                                && o.description.eq_ignore_ascii_case("heating");
                        }
                        o.value == *v
                            && matches!(
                                o.description.to_ascii_lowercase().as_str(),
                                "standby"
                                    | "heat finished"
                                    | "idle"
                                    | "off"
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
    let required = panel.model.starts_with("xiaomi.kettle.mek");
    !required
        || (seen.iter().any(|n| n.as_str() == "fault")
            && seen.iter().any(|n| n.as_str() == "status")
            && (!(panel.model == "xiaomi.kettle.mek101"
                || panel.model == "xiaomi.kettle.mek21"
                    && panel
                        .spec_type
                        .as_deref()
                        .is_some_and(|v| v.ends_with(":3") || v.ends_with(":4")))
                || seen.iter().any(|n| n.as_str() == "remote-controllable")))
}

pub(crate) async fn preflight(cloud: &Cloud, panel: &DevicePanel, cancel: bool) -> Result<()> {
    let params: Vec<_> = guards(panel)
        .filter(|p| p.access.iter().any(|a| a == "read"))
        .map(|p| json!({"did":panel.control_did(),"siid":p.siid,"piid":p.piid}))
        .collect();
    let rows = if params.is_empty() {
        vec![]
    } else {
        Box::pin(cloud.read(params)).await?
    };
    if !allowed(panel, &rows, cancel) {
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
        assert!(cancellation(&p, 2, 2) && allowed(&p, &rows, true));
        assert!(!allowed(&p, &rows, false));
        rows[0]["value"] = json!(1);
        assert!(!allowed(&p, &rows, true));
        assert!(!cancellation(&p, 2, 1));
        p.services[0].actions[0].inputs.push(1);
        assert!(!cancellation(&p, 2, 2));
    }
    #[test]
    fn require_direct_status_fault_and_remote_permission() {
        let prop = |piid, name, format| json!({"name":name,"format":format,"piid":piid,"siid":2,"description":name,"access":["read"]});
        let mut status = prop(1, "status", "uint8");
        status["valueList"] = json!([{"value":1,"description":"Standby"}]);
        let panel:DevicePanel=serde_json::from_value(json!({"model":"xiaomi.kettle.mek101","did":"fixture","services":[{
            "name":"kettle","siid":2,"description":"kettle","actions":[],"properties":[status,prop(4,"fault","uint8"),prop(6,"remote-controllable","bool")]}]})).unwrap();
        let row = |piid, value: Value| json!({"did":"fixture","siid":2,"piid":piid,"value":value,"code":0});
        let mut rows = vec![row(1, json!(1)), row(4, json!(0)), row(6, json!(true))];
        assert!(allowed(&panel, &rows, false));
        for (index, v) in [(0, json!(2)), (1, json!(3)), (2, json!(false))] {
            let mut bad = rows.clone();
            bad[index]["value"] = v;
            assert!(!allowed(&panel, &bad, false));
        }
        rows.pop();
        assert!(!allowed(&panel, &rows, false));
    }
}
