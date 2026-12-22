//! Compile only explicit notify properties and standard MIoT events. The audit
//! invokes this exact compiler. No private namespaces or translated labels.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signal {
    pub id: String,
    pub label: String,
    pub source: String,
    pub unit: String,
    pub range: Option<[f64; 2]>,
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub siid: u32,
    pub iid: u32,
    pub kind: Kind,
    /// Matching instantaneous event, exposed through the existing property rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_iid: Option<u32>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Event,
    Camera,
    Lock(u32, Vec<i64>),
    State(Vec<Value>, Vec<Value>),
    Threshold(f64),
    Online,
}
impl Signal {
    pub fn event(&self) -> bool {
        matches!(self.kind, Kind::Event | Kind::Camera | Kind::Lock(..))
    }
}
fn urn<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    let mut t = v.get("type")?.as_str()?.split(':');
    if t.next()? != "urn" || t.next()? != "miot-spec-v2" || t.next()? != k {
        return None;
    }
    let name = t.next()?;
    let code = t.next()?;
    if code.len() != 8
        || !code.starts_with("0000")
        || !code.chars().all(|c| c.is_ascii_hexdigit())
        || t.next()?.is_empty()
        || t.next()?.parse::<u32>().ok()? == 0
    {
        return None;
    }
    Some(name)
}
fn iid(v: &Value) -> Option<u32> {
    u32::try_from(v.get("iid")?.as_u64()?)
        .ok()
        .filter(|x| *x > 0)
}
fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn codes(p: &Value, names: &[&str]) -> Vec<Value> {
    list(p, "value-list")
        .iter()
        .filter(|row| {
            row["value"].as_i64().is_some()
                && names.contains(
                    &row["description"]
                        .as_str()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .as_str(),
                )
        })
        .map(|v| v["value"].clone())
        .collect()
}
fn event(s: &str, n: &str) -> Option<&'static str> {
    Some(match (s, n) {
        ("motion-sensor", "motion-detected") => "检测到移动",
        ("motion-sensor", "no-motion") => "未检测到移动",
        ("magnet-sensor" | "fridge" | "fridge-chamber", "door-not-closed") => "门长时间未关",
        ("magnet-sensor", "open") => "门窗已打开",
        ("magnet-sensor", "close") => "门窗已关闭",
        ("doorbell" | "video-doorbell" | "lock", "doorbell-ring") => "有人按响门铃",
        ("video-doorbell" | "ai-detection", "someone-at-the-door") => "门前有人",
        ("video-doorbell", "someone-passed-by") => "有人经过",
        ("video-doorbell", "doorbell-forcibly-removed")
        | ("gas-sensor" | "magnet-sensor" | "lock", "device-forcibly-removed") => "检测到拆动",
        ("lock", "exception-occurred") => "门锁异常",
        ("ai-detection", "someone-appeared") => "检测到人形",
        ("ai-detection", "pet-appeared") => "检测到宠物",
        ("ai-detection", "object-motion") => "画面移动",
        ("ai-detection", "car-detected") => "检测到车辆",
        ("ai-detection", "detected-babycry-event") => "检测到宝宝哭声",
        ("ai-detection", "abnormal-sound" | "louder-sound") => "检测到异常声音",
        ("smoke-sensor", "high-concentration-of-smoke-detected") => "烟雾报警",
        ("gas-sensor", "high-concentration-of-gas-detected") => "燃气报警",
        ("submersion-sensor", "submersion-detected") => "水浸报警",
        ("submersion-sensor", "no-submersion") => "水浸报警解除",
        ("switch-sensor" | "switch-sensor-for-ble", "click") => "按键单击",
        ("switch-sensor" | "switch-sensor-for-ble", "double-click") => "按键双击",
        ("switch-sensor" | "switch-sensor-for-ble", "long-press") => "按键长按",
        ("battery" | "single-use-battery" | "video-doorbell", "low-battery") => "设备报告低电量",
        ("washer" | "dishwasher", "wash-end") => "洗涤完成",
        ("dryer", "dry-complete") => "烘干完成",
        ("detergent-management", "low-detergent-level") => "洗涤剂不足",
        ("rinse-management", "low-rinse-level") => "漂洗剂不足",
        ("water-softener-management", "low-water-softener-level") => "软水盐不足",
        ("vacuum", "dust-arrest-complete") => "集尘完成",
        ("vacuum", "low-water-level") => "清水不足",
        ("vacuum", "sweep-complete") => "清扫完成",
        ("vacuum", "mop-wash-complete") => "拖布清洗完成",
        ("vacuum", "dry-complete") => "拖布烘干完成",
        (
            "cooker"
            | "oven"
            | "air-fryer"
            | "coffee-machine"
            | "cooking-machine"
            | "microwave-oven"
            | "rice-cooker"
            | "multifunction-cooking-pot"
            | "electric-steamer"
            | "teabar"
            | "juicer"
            | "health-pot",
            "cooking-finished",
        ) => "烹饪完成",
        (
            "cooker" | "air-fryer" | "oven" | "rice-cooker" | "electric-steamer" | "juicer",
            "keep-warm-finished",
        ) => "保温结束",
        ("router", "device-connect") => "终端已连接",
        ("router", "device-disconnect") => "终端已断开",
        ("curtain", "curtain-manually-closed") => "手动关闭窗帘",
        ("curtain", "curtain-manually-opened") => "手动打开窗帘",
        _ => return None,
    })
}
pub fn compile(model: &str, typ: &str, raw: &Value, channel: Option<u32>) -> Vec<Signal> {
    if model == "chuangmi.gateway.ipc011" && typ.contains(":camera:")
        || model.is_empty()
        || raw["type"].as_str() != Some(typ)
    {
        return vec![];
    }
    let Some(category) = urn(raw, "device") else {
        return vec![];
    };
    let health = matches!(
        category,
        "sphygmomanometer"
            | "blood-pressure-monitor"
            | "health-pot-monitor"
            | "thermometer"
            | "body-fat-scale"
            | "weighing-scale"
            | "body-scale"
            | "scale"
            | "glucose-meter"
            | "blood-glucose-meter"
            | "sleep-monitor"
            | "oximeter"
            | "ecg"
            | "massage-chair"
            | "massage"
            | "massager"
            | "treadmill"
            | "walking-machine"
            | "fitness-bike"
    );
    let mut signals = BTreeMap::new();
    let mut dupe = false;
    let mut services = std::collections::HashSet::new();
    for service in list(raw, "services") {
        let (Some(s), Some(siid)) = (urn(service, "service"), iid(service)) else {
            continue;
        };
        if !services.insert(siid) {
            return vec![];
        }
        if health && !matches!(s, "battery" | "single-use-battery")
            || channel.is_some_and(|i| i != siid)
        {
            continue;
        }
        let mut add = |i: u32,
                       key: &str,
                       name: &str,
                       kind: Kind,
                       unit: &str,
                       range: Option<[f64; 2]>,
                       low: Option<f64>| {
            let source = match kind {
                Kind::Camera => "miot-camera-event",
                Kind::Event | Kind::Lock(..) => "miot-event",
                _ => "miot-property",
            };
            let id = format!("{siid}.{i}.{key}");
            dupe |= signals
                .insert(
                    id.clone(),
                    Signal {
                        id,
                        label: name.into(),
                        source: source.into(),
                        unit: unit.into(),
                        range,
                        low,
                        high: None,
                        siid,
                        iid: i,
                        kind,
                        event_iid: None,
                    },
                )
                .is_some()
        };
        for p in list(service, "properties") {
            let (Some(n), Some(i)) = (urn(p, "property"), iid(p)) else {
                continue;
            };
            if !list(p, "access").iter().any(|v| v == "notify") {
                continue;
            }
            let format = p["format"].as_str().unwrap_or("");
            let boolean = format == "bool";
            if !boolean
                && !matches!(
                    format,
                    "uint8" | "uint16" | "uint32" | "int8" | "int16" | "int32" | "int" | "float"
                )
            {
                continue;
            }
            let number = match (s, n) {
                (_, "battery-level") => Some(("低电量", "percentage", "%", 2., Some(10.))),
                (
                    "filter" | "brush-cleaner" | "vacuum" | "repellent",
                    "filter-life-level"
                    | "brush-life-level"
                    | "repellent-left-level"
                    | "main-brush-life-level"
                    | "side-brush-life-level"
                    | "mop-life-level",
                ) => Some(("耗材余量", "percentage", "%", 2., Some(15.))),
                (
                    "temperature-humidity-sensor" | "environment" | "fridge-chamber",
                    "temperature",
                ) => Some(("温度", "celsius", "°C", 0.5, None)),
                ("temperature-humidity-sensor" | "environment", "relative-humidity") => {
                    Some(("湿度", "percentage", "%", 2., None))
                }
                ("environment", "pm2.5-density") => Some(("PM2.5", "μg/m3", "μg/m³", 3., None)),
                ("environment", "co2-density") => Some(("二氧化碳", "ppm", "ppm", 30., None)),
                ("illumination-sensor" | "motion-sensor" | "occupancy-sensor", "illumination") => {
                    Some(("光照", "lux", "lx", 5., None))
                }
                ("charging-pile", "electric-power") => Some(("功率", "kW", "kW", 0.1, None)),
                ("power-consumption" | "electricity" | "outlet", "electric-power" | "power") => {
                    Some(("功率", "watt", "W", 1., None))
                }
                ("airer" | "curtain" | "window-opener", "current-position") => {
                    Some(("位置", "percentage", "%", 1., None))
                }
                _ => None,
            };
            if let Some((label, u, unit, h, default)) = number {
                let Some([a, b, step]) = p["value-range"].as_array().map(Vec::as_slice) else {
                    continue;
                };
                let (Some(a), Some(b), Some(step)) = (a.as_f64(), b.as_f64(), step.as_f64()) else {
                    continue;
                };
                if !boolean
                    && (p["unit"] == u || (u == "μg/m3" && p["unit"] == "μg/m³"))
                    && a < b
                    && step > 0.
                    && (u != "percentage" || (a == 0. && b == 100.))
                {
                    add(
                        i,
                        "limit",
                        label,
                        Kind::Threshold(h),
                        unit,
                        Some([a, b]),
                        default,
                    )
                }
                continue;
            }
            let pair = match (s, n) {
                ("magnet-sensor", "contact-state") if boolean => Some(("门窗已关闭", "门窗已打开")),
                ("motion-sensor", "motion-state") if boolean => {
                    Some(("检测到移动", "未检测到移动"))
                }
                ("submersion-sensor", "submersion-state") if boolean => {
                    Some(("水浸报警", "水浸报警解除"))
                }
                ("smoke-sensor", "fire-alarm") if boolean => Some(("烟雾报警", "烟雾报警解除")),
                ("speaker" | "intelligent-speaker", "mute") if boolean => {
                    Some(("已静音", "已取消静音"))
                }
                ("speaker" | "intelligent-speaker" | "television", "sleep-mode") if boolean => {
                    Some(("已休眠", "已结束休眠"))
                }
                ("ptc-bath-heater", "heating") if boolean => Some(("开启暖风", "关闭暖风")),
                ("ptc-bath-heater", "ventilation") if boolean => Some(("开启换气", "关闭换气")),
                (
                    "light"
                    | "switch"
                    | "outlet"
                    | "air-conditioner"
                    | "fan"
                    | "air-purifier"
                    | "heater"
                    | "ceiling-fan"
                    | "humidifier"
                    | "dehumidifier"
                    | "camera-control"
                    | "mosquito-dispeller"
                    | "bath-heater"
                    | "air-condition-outlet",
                    "on",
                ) if boolean => Some(("已开启", "已关闭")),
                ("occupancy-sensor", "occupancy-status") => Some(("检测到有人", "检测到无人")),
                ("gas-sensor", "status") => Some(("燃气报警", "燃气报警解除")),
                ("smoke-sensor", "status") => Some(("烟雾报警", "烟雾报警解除")),
                ("play-control", "playing-state") => Some(("开始播放", "暂停播放")),
                ("fridge", "door-not-close-remind") => Some(("冰箱门未关", "冰箱门已关")),
                _ => None,
            };
            if let Some((yes, no)) = pair {
                let (y, z) = match (s, n) {
                    ("occupancy-sensor", _) if !boolean => (
                        codes(
                            p,
                            &[
                                "has someone",
                                "has one",
                                "someone exists",
                                "someone",
                                "occupied",
                                "presence",
                                "moveless",
                                "in movement",
                            ],
                        ),
                        codes(p, &["no one", "no one exists", "unoccupied", "absence"]),
                    ),
                    ("smoke-sensor" | "gas-sensor", "status") => (
                        codes(
                            p,
                            &[
                                "alarm",
                                "alarming",
                                "in fire alarm",
                                "gas alarm",
                                "gas leakage alarm",
                                "in gas alarm",
                                "smoke alarm",
                            ],
                        ),
                        codes(
                            p,
                            &["normal", "normal monitoring", "monitoring", "in monitoring"],
                        ),
                    ),
                    ("play-control", _) => (codes(p, &["playing"]), codes(p, &["pause", "paused"])),
                    ("fridge", _) => (codes(p, &["some"]), codes(p, &["none"])),
                    _ if boolean => (vec![true.into()], vec![false.into()]),
                    _ => continue,
                };
                if y.is_empty() || z.is_empty() || y.iter().any(|v| z.contains(v)) {
                    continue;
                }
                add(
                    i,
                    "yes",
                    yes,
                    Kind::State(y.clone(), z.clone()),
                    "",
                    None,
                    None,
                );
                add(i, "no", no, Kind::State(z, y), "", None, None);
            }
        }
        for e in list(service, "events") {
            let (Some(n), Some(i)) = (urn(e, "event"), iid(e)) else {
                continue;
            };
            if (s, n) == ("lock", "lock-event") {
                for p in list(service, "properties") {
                    if urn(p, "property") != Some("lock-action")
                        || !list(e, "arguments").contains(&p["iid"])
                    {
                        continue;
                    }
                    for (key, label, names) in [
                        (
                            "lock",
                            "门已锁定",
                            &["lock", "indoor lock", "locked from inside", "lock inside"][..],
                        ),
                        (
                            "unlock",
                            "门已解锁",
                            &[
                                "unlock",
                                "outdoor unlock",
                                "indoor unlock",
                                "unlock outside",
                                "unlock inside",
                            ][..],
                        ),
                    ] {
                        let values: Vec<_> =
                            codes(p, names).iter().filter_map(Value::as_i64).collect();
                        if let Some(pi) = iid(p).filter(|_| !values.is_empty()) {
                            add(i, key, label, Kind::Lock(pi, values), "", None, None)
                        }
                    }
                }
            }
            if let Some(label) = event(s, n) {
                add(
                    i,
                    "event",
                    label,
                    if s == "ai-detection" && n != "someone-at-the-door" {
                        Kind::Camera
                    } else {
                        Kind::Event
                    },
                    "",
                    None,
                    None,
                )
            }
        }
    }
    if dupe {
        return vec![];
    }
    let mut values: Vec<_> = signals.into_values().collect();
    // Preserve the saved property id. Only merge a unique state/event pair
    // in the same service, never across physical channels.
    let mut merged = std::collections::HashSet::new();
    for event in values
        .iter()
        .filter(|v| matches!(v.kind, Kind::Event))
        .cloned()
        .collect::<Vec<_>>()
    {
        let mut matches = values.iter_mut().filter(|v| {
            matches!(v.kind, Kind::State(..)) && v.siid == event.siid && v.label == event.label
        });
        if let (Some(state), None) = (matches.next(), matches.next()) {
            if state.event_iid.is_none() {
                state.event_iid = Some(event.iid);
                state.source = "miot-property+event".into();
                merged.insert(event.id);
            }
        }
    }
    values.retain(|v| !merged.contains(&v.id));
    let labels = values.iter().map(|v| v.label.clone()).collect::<Vec<_>>();
    for s in &mut values {
        if labels.iter().filter(|v| **v == s.label).count() > 1 {
            s.label = format!("{} · {}.{}", s.label, s.siid, s.iid)
        }
    }
    values
}
