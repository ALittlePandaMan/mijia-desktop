use crate::cloud::Cloud;
use crate::error::{AppError, Result};
use crate::models::{DevicePanel, Property};
use crate::spec;
use serde_json::Value;

pub(crate) fn bed(panel: &DevicePanel) -> bool {
    matches!(
        crate::capabilities::category(panel.spec_type.as_deref()).as_deref(),
        Some("bed" | "mattress")
    )
}

pub(crate) fn guard(service: &str, name: &str) -> bool {
    matches!(
        name,
        "physical-controls-locked"
            | "current-physical-control-lock"
            | "physical-lock"
            | "child-lock"
            | "lock"
            | "remote-controllable"
    ) || name == "fault" && matches!(service, "bed" | "mattress")
}

fn healthy(p: &Property, value: &Value) -> bool {
    if spec::validate_value(p, value).is_err() {
        return false;
    }
    let remote = p.name == "remote-controllable";
    if p.format == "bool" {
        return value.as_bool() == Some(remote);
    }
    if remote {
        return false;
    }
    let fault = p.name == "fault";
    if let Some(range) = &p.value_range {
        return fault && p.value_list.is_none() && range[0] == 0. && value.as_u64() == Some(0);
    }
    let mut choices = p
        .value_list
        .iter()
        .flatten()
        .filter(|item| spec::values_equal(&item.value, value));
    let Some(choice) = choices.next() else {
        return false;
    };
    if choices.next().is_some() {
        return false;
    }
    let key = choice
        .description
        .to_ascii_lowercase()
        .replace([' ', '-', '_'], "");
    if fault {
        matches!(key.as_str(), "nofaults" | "nofault" | "normal" | "false")
    } else {
        matches!(
            key.as_str(),
            "unlock" | "unlocked" | "lockoff" | "childlockoff" | "off"
        )
    }
}

fn guards(panel: &DevicePanel) -> impl Iterator<Item = &Property> {
    panel
        .services
        .iter()
        .flat_map(|s| s.properties.iter().filter(move |p| guard(&s.name, &p.name)))
}

fn validate(panel: &DevicePanel, rows: &[Value]) -> Result<()> {
    for p in guards(panel) {
        let mut matching = rows.iter().filter(|r| {
            crate::models::id(&r["did"]) == panel.control_did()
                && r["siid"] == p.siid
                && r["piid"] == p.piid
        });
        if !p.access.iter().any(|a| a == "read")
            || p.unsupported_reason.is_some()
            || !matching
                .next()
                .is_some_and(|row| row["code"] == 0 && healthy(p, &row["value"]))
            || matching.next().is_some()
        {
            return Err(AppError::new(
                "unavailable",
                "智能床当前无法确认控制条件。",
                true,
            ));
        }
    }
    Ok(())
}

// Only direct readings may authorize motion. Never reuse a projected or cached unlock.
pub(crate) async fn preflight(cloud: &Cloud, panel: &DevicePanel) -> Result<()> {
    let params: Vec<_> = guards(panel)
        .filter(|p| p.access.iter().any(|a| a == "read"))
        .map(|p| serde_json::json!({"did":panel.control_did(),"siid":p.siid,"piid":p.piid}))
        .collect();
    let rows = if params.is_empty() {
        Vec::new()
    } else {
        Box::pin(cloud.read(params)).await?
    };
    validate(panel, &rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn steady_bed_needs_each_live_guard_with_the_correct_identity() {
        let device=serde_json::from_value(json!({"did":"mock","model":"qushui.bed.okin1","name":"mock","roomId":"r","roomName":"r","online":true})).unwrap();
        let fixtures: Value =
            serde_json::from_str(include_str!("../../src/fixtures/bed-specs.json")).unwrap();
        let panel = spec::parse_panel(&device, &fixtures["qushui.bed.okin1"]).unwrap();
        assert!(bed(&panel));
        let rows = vec![
            json!({"did":"mock","siid":2,"piid":1,"code":0,"value":0}),
            json!({"did":"mock","siid":5,"piid":1,"code":0,"value":false}),
            json!({"did":"mock","siid":8,"piid":1,"code":0,"value":true}),
        ];
        assert_eq!(guards(&panel).count(), rows.len());
        assert!(validate(&panel, &rows).is_ok());
        for index in 0..rows.len() {
            for (field, value) in [
                ("did", json!("other")),
                ("code", json!(-1)),
                ("value", Value::Null),
                (
                    "value",
                    match rows[index]["siid"].as_u64().unwrap() {
                        2 => json!(1),
                        5 => json!(true),
                        8 => json!(false),
                        _ => unreachable!(),
                    },
                ),
            ] {
                let mut bad = rows.clone();
                bad[index][field] = value;
                assert!(validate(&panel, &bad).is_err());
            }
            let mut bad = rows.clone();
            bad.push(rows[index].clone());
            assert!(validate(&panel, &bad).is_err());
            bad.pop();
            bad.remove(index);
            assert!(validate(&panel, &bad).is_err());
        }
        let memory = panel
            .services
            .iter()
            .find(|s| s.siid == 7)
            .unwrap()
            .properties
            .iter()
            .find(|p| p.piid == 2)
            .unwrap();
        assert!(
            memory.unsupported_reason.is_none() && spec::validate_value(memory, &json!(10)).is_ok()
        );
        assert!(spec::validate_value(memory, &json!(1)).is_err());
    }
}
