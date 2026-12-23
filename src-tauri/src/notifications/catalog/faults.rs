//! Read-only fault enums, never writable alarm configuration or numeric ranges.
//! Multiple codes for the same problem form one transition. Unknown codes
//! neither alert nor re-arm the rule.
use super::{list, standard_code, Kind};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn meaning(category: &str, name: &str) -> Option<(&'static str, &'static str)> {
    Some(match (category, name) {
        ("outlet", "overload") => ("overload", "插座过载"),
        ("outlet", "overload and overheat") => ("overloadheat", "插座过载并过热"),
        ("outlet", "over temperature")
        | ("bath-heater", "over-temperature")
        | ("fridge", "overheat")
        | ("airer", "overheated") => ("hot", "温度过高"),
        ("airer", "encounter obstacles" | "obstruction" | "blockedfault") => {
            ("blocked", "晾衣架遇阻")
        }
        ("airer", "overweight" | "overweightfault") => ("weight", "晾衣架超重"),
        (
            "airer" | "washer" | "dryer" | "humidifier",
            "motor fault" | "moto fault" | "motor driver board communication malfunction",
        ) => ("motor", "电机或驱动板异常"),
        ("washer", "door lock malfunction") => ("door", "洗衣机门锁异常"),
        ("washer", "water intake malfunction") => ("intake", "进水异常"),
        ("washer" | "dishwasher", "water draining malfunction") => ("drain", "排水异常"),
        ("washer", "water level sensor malfunction" | "overflow malfunction") => {
            ("water", "水位异常")
        }
        ("washer", "unbalanced alarm") => ("balance", "脱水不平衡"),
        ("washer", "water temperature sensor malfunction") => ("temp", "水温传感器异常"),
        ("dryer", "lintfilter") => ("filter", "绒毛滤网异常"),
        ("dryer", "containerfull" | "waterbox overflow") => ("tank", "集水盒已满"),
        ("dryer", "door not closed") => ("door", "烘干机门未关好"),
        ("dishwasher", "aquastopoccured") => ("leak", "防漏水保护触发"),
        ("dishwasher", "abnormal voltage") => ("voltage", "电压异常"),
        ("bath-heater", "fan-error") => ("fan", "风机异常"),
        ("bath-heater", "temperature module fault") => ("temp", "测温模块异常"),
        ("humidifier", "pump fault" | "pump fail") => ("pump", "水泵异常"),
        ("humidifier", "lack of water" | "insufficient water")
        | ("water-purifier", "water short") => ("dry", "缺水"),
        ("water-purifier", "water leakage protection") => ("leak", "漏水保护触发"),
        ("water-purifier", "dryburning") => ("heat", "干烧报警"),
        ("water-purifier", "water tank overflow") => ("overflow", "水箱溢水"),
        _ => return None,
    })
}

pub(super) fn states(
    category: &str,
    svc: &Value,
    s: &str,
    p: &Value,
) -> Vec<(&'static str, &'static str, Kind)> {
    let code = match (category, s) {
        ("outlet", "switch") => "0000780C",
        ("airer", "airer") => "00007817",
        ("washer", "washer") => "00007834",
        ("dryer", "dryer") => "00007895",
        ("dishwasher", "dishwasher") => "0000784D",
        ("bath-heater", "ptc-bath-heater") => "0000783B",
        ("humidifier", "humidifier") => "00007818",
        ("water-purifier", "water-purifier") => "00007821",
        ("fridge", "fridge") => "00007819",
        _ => return vec![],
    };
    if !standard_code(svc, code)
        || !standard_code(p, "00000009")
        || list(p, "access").iter().any(|a| a == "write")
    {
        return vec![];
    }
    let max = match p["format"].as_str() {
        Some("uint8") => u8::MAX as u64,
        Some("uint16") => u16::MAX as u64,
        Some("uint32") => u32::MAX as u64,
        _ => return vec![],
    };
    let mut seen = BTreeSet::new();
    let mut groups = BTreeMap::<_, Vec<Value>>::new();
    let mut normal = false;
    for r in list(p, "value-list") {
        let Some(value) = r["value"].as_u64().filter(|v| *v <= max && seen.insert(*v)) else {
            return vec![];
        };
        let desc = r["description"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if matches!(desc.as_str(), "no fault" | "no faults") {
            if value != 0 {
                return vec![];
            }
            normal = true;
        } else if value > 0 {
            if let Some(key) = meaning(category, &desc) {
                groups.entry(key).or_default().push(value.into());
            }
        }
    }
    if !normal {
        return vec![];
    }
    let mut known = vec![Value::from(0)];
    known.extend(groups.values().flatten().cloned());
    groups
        .into_iter()
        .map(|((key, label), on)| {
            let off = known.iter().filter(|v| !on.contains(v)).cloned().collect();
            (key, label, Kind::State(on, off))
        })
        .collect()
}
