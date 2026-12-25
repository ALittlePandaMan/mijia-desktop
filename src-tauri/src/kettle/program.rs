//! MEK01 accepts the current program as eight ordered MIoT arguments.
//! No recipe lookup or synthesis: every input must match a fresh read.
use super::{allowed, guards, Operation};
use crate::{
    cloud::Cloud,
    error::{AppError, Result},
    models::{DevicePanel, Property},
    spec,
};
use serde_json::{json, Value};

const INPUTS: [u32; 8] = [17, 5, 7, 8, 10, 12, 13, 14];
const FIELDS: [(u32, &str, &str); 12] = [
    (17, "mode-id", "string"),
    (5, "target-temperature", "uint16"),
    (7, "auto-keep-warm", "bool"),
    (8, "keep-warm-temperature", "uint16"),
    (10, "dechlorination", "bool"),
    (12, "rapid-cooling", "bool"),
    (13, "keep-warm-temperature", "uint16"),
    (14, "keep-warm-temperature", "uint16"),
    (3, "mode", "uint8"),
    (1, "status", "uint8"),
    (4, "fault", "uint8"),
    (6, "temperature", "uint16"),
];

fn fields(panel: &DevicePanel) -> Option<Vec<&Property>> {
    if panel.model != "xiaomi.kettle.mek01"
        || panel.route_did.is_some()
        || panel.unsupported_reason.is_some()
        || !matches!(
            panel
                .spec_type
                .as_deref()?
                .strip_prefix("urn:miot-spec-v2:device:kettle:0000A009:xiaomi-mek01:"),
            Some("1" | "2")
        )
    {
        return None;
    }
    let service = |siid, name: &str| {
        let mut candidates = panel
            .services
            .iter()
            .filter(|s| s.siid == siid || s.name == name);
        let s = candidates.next()?;
        (s.siid == siid && s.name == name && candidates.next().is_none()).then_some(s)
    };
    let kettle = service(2, "kettle")?;
    let mut actions = kettle
        .actions
        .iter()
        .filter(|a| a.aiid == 1 || a.name == "start-cook");
    let a = actions.next()?;
    if actions.next().is_some()
        || a.name != "start-cook"
        || (a.siid, a.aiid) != (2, 1)
        || a.inputs != INPUTS
        || !a.out.is_empty()
        || a.unsupported_reason.is_some()
    {
        return None;
    }
    let lock = service(4, "physical-controls-locked")?;
    let mut props = vec![];
    for (siid, owner, piid, name, format) in FIELDS
        .iter()
        .map(|&(i, n, f)| (2, kettle, i, n, f))
        .chain([(4, lock, 2, "current-physical-control-lock", "bool")])
    {
        let mut matches = owner.properties.iter().filter(|p| p.piid == piid);
        let p = matches.next()?;
        if matches.next().is_some()
            || p.siid != siid
            || p.name != name
            || p.format != format
            || p.unsupported_reason.is_some()
            || !p.access.iter().any(|a| a == "read")
        {
            return None;
        }
        let range = match piid {
            5 => Some([1., 100., 1.]),
            6 => Some([0., 100., 1.]),
            8 => Some([40., 95., 1.]),
            13 | 14 => Some([40., 90., 1.]),
            _ => None,
        };
        if let Some(expected) = range {
            if p.unit.as_deref() != Some("celsius")
                || p.value_range.as_deref() != Some(&expected[..])
            {
                return None;
            }
        }
        props.push(p);
    }
    for guard in guards(panel) {
        if !props.iter().any(|p| std::ptr::eq(*p, guard)) {
            props.push(guard);
        }
    }
    Some(props)
}

pub(crate) fn can_start(panel: &DevicePanel, siid: u32, aiid: u32) -> bool {
    (siid, aiid) == (2, 1) && fields(panel).is_some()
}

fn matches_program(
    panel: &DevicePanel,
    fields: &[&Property],
    rows: &[Value],
    inputs: &[Value],
    mode: &Value,
) -> bool {
    if inputs.len() != INPUTS.len()
        || rows.len() != fields.len()
        || !inputs[0].as_str().is_some_and(|id| {
            (1..=64).contains(&id.len())
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        })
        || !matches!(mode.as_u64(), Some(1..=3))
        || !allowed(panel, rows, Operation::Start)
    {
        return false;
    }
    fields.iter().enumerate().all(|(i, p)| {
        let mut matching = rows.iter().filter(|r| {
            crate::models::id(&r["did"]) == panel.control_did()
                && r["siid"] == p.siid
                && r["piid"] == p.piid
        });
        let Some(row) = matching.next() else {
            return false;
        };
        let v = &row["value"];
        if matching.next().is_some() || row["code"] != 0 || spec::validate_value(p, v).is_err() {
            return false;
        }
        match i {
            0..=7 => v == &inputs[i],
            8 => {
                v == mode
                    && p.value_list.as_ref().is_some_and(|list| {
                        list.iter().any(|c| {
                            c.value == *v
                                && c.description.eq_ignore_ascii_case(match v.as_u64() {
                                    Some(1) => "Tap Water",
                                    Some(2) => "Purified Water",
                                    _ => "Cooled Boiled Water",
                                })
                        })
                    })
            }
            _ => true,
        }
    })
}

pub(crate) async fn preflight_start(
    cloud: &Cloud,
    panel: &DevicePanel,
    inputs: &[Value],
    mode: Option<&Value>,
) -> Result<()> {
    let denied = || AppError::new("unavailable", "无法确认当前加热程序。", false);
    let mode = mode.ok_or_else(denied)?;
    let fields = fields(panel).ok_or_else(denied)?;
    let params = fields
        .iter()
        .map(|p| json!({"did":panel.control_did(),"siid":p.siid,"piid":p.piid}))
        .collect();
    let rows = Box::pin(cloud.read(params)).await?;
    if !matches_program(panel, &fields, &rows, inputs, mode) {
        return Err(denied());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn heat_requires_the_exact_current_program_and_all_guards() {
        let mut panel: DevicePanel =
            serde_json::from_str(include_str!("../../../src/fixtures/kettle-mek01.json")).unwrap();
        for version in [1, 2] {
            panel.spec_type = Some(format!(
                "urn:miot-spec-v2:device:kettle:0000A009:xiaomi-mek01:{version}"
            ));
            assert!(can_start(&panel, 2, 1));
            assert!(crate::capabilities::action_write_allowed(&panel, 2, 1));
            let props = fields(&panel).unwrap();
            let rows:Vec<_>=props.iter().map(|p|json!({"did":"fixture","siid":p.siid,"piid":p.piid,"value":p.value,"code":0})).collect();
            let inputs: Vec<_> = props
                .iter()
                .take(8)
                .map(|p| p.value.clone().unwrap())
                .collect();
            let accepted = |rows: &[Value], params: &[Value]| {
                matches_program(&panel, &props, rows, params, &json!(2))
            };
            assert!(accepted(&rows, &inputs));
            assert!(!matches_program(&panel, &props, &rows, &inputs, &json!(1)));
            for (index, bad) in [
                (0, json!("other")),
                (1, json!(86)),
                (9, json!(2)),
                (10, json!(1)),
                (12, json!(true)),
            ] {
                let mut altered = rows.clone();
                altered[index]["value"] = bad;
                assert!(!accepted(&altered, &inputs));
            }
            for i in 0..props.len() {
                let mut stale = rows.clone();
                stale[i]["code"] = json!(-1);
                assert!(!accepted(&stale, &inputs));
            }
            assert!(!accepted(&rows[..12], &inputs));
            let mut invalid = inputs.clone();
            invalid[1] = json!(101);
            let mut wrong = rows.clone();
            wrong[1]["value"] = json!(101);
            assert!(!accepted(&wrong, &invalid));
            let mut duplicate = rows.clone();
            duplicate[4] = duplicate[5].clone();
            assert!(!accepted(&duplicate, &inputs));
        }
        panel.services[0].actions[0].inputs.swap(6, 7);
        assert!(!can_start(&panel, 2, 1));
        panel.services[0].actions[0].inputs.swap(6, 7);
        panel.model = "xiaomi.kettle.mek02".into();
        assert!(!can_start(&panel, 2, 1));
    }
}
