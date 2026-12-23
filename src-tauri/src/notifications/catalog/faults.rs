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
        ("switch", "switch") => "0000780C",
        ("air-fryer", "air-fryer") => "00007897",
        ("oven", "oven") => "00007862",
        ("air-purifier", "air-purifier") => "00007811",
        ("dehumidifier", "dehumidifier") => "00007841",
        ("fan", "fan") => "00007808",
        ("heater", "heater") => "0000782E",
        ("electric-blanket", "electric-blanket") => "00007844",
        ("hood", "hood") => "0000782B",
        ("cooker", "cooker") => "00007815",
        ("water-dispenser", "water-dispenser") => "00007891",
        ("pet-feeder", "pet-feeder") => "00007847",
        ("curtain", "curtain") => "00007816",
        ("vacuum", "vacuum") => "00007810",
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
    let mut additions = BTreeMap::<_, BTreeMap<i64, String>>::new();
    for r in list(p, "value-list") {
        let Some(value) = r["value"].as_u64().filter(|v| *v <= max && seen.insert(*v)) else {
            return vec![];
        };
        let desc = r["description"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if matches!(
            desc.as_str(),
            "no fault" | "no faults" | "nofaults" | "normal"
        ) {
            if value != 0 {
                return vec![];
            }
            normal = true;
        } else if value > 0 {
            if let Some(key) = meaning(category, &desc) {
                groups.entry(key).or_default().push(value.into());
            } else if let Some((group, text)) = detail(category, &desc) {
                additions
                    .entry(group)
                    .or_default()
                    .insert(value as i64, text.into());
            }
        }
    }
    if !normal {
        return vec![];
    }
    let mut known = vec![Value::from(0)];
    known.extend(groups.values().flatten().cloned());
    known.extend(
        additions
            .values()
            .flat_map(|map| map.keys().copied().map(Value::from)),
    );
    let valid: Vec<_> = known.iter().filter_map(Value::as_i64).collect();
    groups
        .into_iter()
        .map(|((key, label), on)| {
            let off = known.iter().filter(|v| !on.contains(v)).cloned().collect();
            (key, label, Kind::State(on, off))
        })
        .chain(additions.into_iter().map(|((key, label), details)| {
            (
                key,
                label,
                Kind::Issues {
                    known: valid.clone(),
                    details,
                    bits: false,
                },
            )
        }))
        .collect()
}

type Group = (&'static str, &'static str);
const SAFETY: Group = ("safety", "安全异常");
const WATER: Group = ("shortage", "缺水提醒");
const SUPPLY: Group = ("supply", "耗材提醒");
const WORK: Group = ("work", "工作异常");

// Never change a legacy key into a catch-all. The additional families below
// are opt-in and only known, explicitly classified numeric codes can fire.
fn detail(c: &str, d: &str) -> Option<(Group, &'static str)> {
    Some(match (c, d) {
        ("washer", "doornotlock") => (SAFETY, "洗衣机门未锁好"),
        ("washer" | "dishwasher", "aquastop") => (SAFETY, "防漏水保护触发"),
        ("washer", "water weating tube malfunction" | "water heating tube malfunction") => {
            (WORK, "水加热管故障")
        }
        ("washer", "dehydration fault") => (WORK, "脱水故障"),
        ("washer" | "dryer", "drying heating tube malfunction") => (WORK, "烘干加热管故障"),
        ("washer" | "dryer", "drying air inlet ntc malfunction") => (WORK, "烘干进风口传感器故障"),
        ("washer" | "dryer", "drying air outlet ntc malfunction") => (WORK, "烘干出风口传感器故障"),
        ("washer" | "dryer", "drying fan malfunction") => (WORK, "烘干风机故障"),
        ("washer" | "dryer", "compressor fault") => (WORK, "压缩机故障"),
        ("dishwasher", "the pump is short circuited or disconnected") => (WORK, "水泵短路或断路"),
        ("switch" | "outlet", "leakage alarm") => (SAFETY, "漏电报警"),
        ("switch" | "outlet", "overcurrent alarm") => (SAFETY, "过流报警"),
        ("switch" | "outlet", "overheat and overload" | "overload and overheat") => {
            (SAFETY, "过热并过载")
        }
        ("switch" | "outlet", "phase deficiency alarm") => (SAFETY, "缺相报警"),
        (
            "switch" | "dehumidifier" | "outlet",
            "overload" | "overload protect" | "overload protection",
        ) => (SAFETY, "过载报警"),
        (
            _,
            "over temperature"
            | "overtemperature alarm"
            | "overheat"
            | "over temp"
            | "high tempreature",
        ) => (SAFETY, "温度过高"),
        (_, "high voltage" | "overvoltage alarm") => (SAFETY, "电压过高"),
        (_, "low voltage" | "low volage" | "undervol" | "undervoltage alarm") => {
            (SAFETY, "电压过低")
        }
        ("heater", "plug temp is too high") => (SAFETY, "插头温度过高"),
        ("heater", "env temp is too high") => (SAFETY, "环境温度过高"),
        ("dehumidifier", "exhaust temperature too high") => (SAFETY, "排气温度过高"),
        ("dehumidifier", "water full") => (WORK, "水箱已满"),
        ("dehumidifier", "lack of refrigerant") => (WORK, "制冷剂不足"),
        ("dehumidifier", "fan motor") => (WORK, "风机电机故障"),
        ("dehumidifier", "filter clean") => (SUPPLY, "滤网需要清洁"),
        ("oven", "bottom heater sensor disconnected") => (WORK, "底部加热器传感器断路"),
        ("oven", "magnetron error") => (WORK, "磁控管故障"),
        ("oven", "inverter error") => (WORK, "变频器故障"),
        ("oven", "ntc oven break") => (WORK, "炉腔温度传感器断路"),
        ("oven", "ntc water break") => (WORK, "水温传感器断路"),
        ("oven", "ntc down break") => (WORK, "下部温度传感器断路"),
        (_, "ntc failure" | "ntcerror" | "temp error") => (WORK, "温度传感器故障"),
        (_, "ntc disconnect" | "ntc open") => (WORK, "温度传感器断路"),
        (_, "ntc short circuit" | "ntc short") => (WORK, "温度传感器短路"),
        (_, "temp-hum error") => (WORK, "温湿度传感器故障"),
        (_, "sensor malfunction" | "sensor failure" | "fault sensor") => (WORK, "传感器故障"),
        (_, "motor stuck") => (WORK, "电机堵转"),
        (_, "motor fault" | "motorfailure") => (WORK, "电机故障"),
        (
            _,
            "communication malfunction"
            | "communication failure"
            | "communicateerror"
            | "control panel and display pane communication error",
        ) => (WORK, "通信故障"),
        ("air-purifier", "pm error" | "sensor pm error") => (WORK, "颗粒物传感器故障"),
        ("air-purifier", "hcho error") => (WORK, "甲醛传感器故障"),
        ("air-purifier", "hum error") => (WORK, "湿度传感器故障"),
        ("air-purifier", "no filter") => (SUPPLY, "未安装滤芯"),
        ("water-purifier", "hot water shortage") => (WATER, "热水不足"),
        ("water-purifier", "waterproabn") => (WORK, "制水异常"),
        ("water-purifier", "heatingerror") => (WORK, "加热异常"),
        ("water-purifier", "flow meter malfunction") => (WORK, "流量计故障"),
        ("water-purifier", "mainboardabn") => (WORK, "主板故障"),
        (
            "water-dispenser" | "heater" | "electric-blanket",
            "low water" | "water shortage" | "water shortage alarm",
        ) => (WATER, "缺水"),
        ("electric-blanket", "fault pump") => (WORK, "水泵故障"),
        ("vacuum", "water box empty") => (WATER, "水箱缺水"),
        ("vacuum", "no water box do task") => (WORK, "未安装水箱"),
        ("vacuum", "kit water pump") => (WORK, "水泵异常"),
        ("pet-feeder", "nofood" | "food lack") => (SUPPLY, "缺粮"),
        ("pet-feeder", "foodblock" | "stuck grain") => (WORK, "出粮卡住"),
        ("hood", "cleanneeded" | "cleanremind") => (SUPPLY, "需要清洁"),
        ("hood", "motor start fault") => (WORK, "电机启动异常"),
        ("hood", "motor running fault") => (WORK, "电机运行异常"),
        ("cooker", "top-sensor-bad") => (WORK, "顶部传感器故障"),
        ("cooker", "bottom sensor break") => (WORK, "底部传感器断路"),
        ("curtain", "limit fault") => (WORK, "行程限位故障"),
        _ => return None,
    })
}
