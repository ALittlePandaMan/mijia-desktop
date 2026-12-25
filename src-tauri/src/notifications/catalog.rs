//! Compile only explicit notify properties and verified MIoT events. The audit
//! invokes this exact compiler. Display names never grant capabilities.
mod alerts;
mod camera;
mod classified;
mod extra_profiles;
mod faults;
mod labels;
mod profiles;
mod vendor;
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
    #[serde(skip)]
    pub readable: bool,
    /// Paired instantaneous event or equivalent event in the same service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_iid: Option<u32>,
    /// Verified event routes, rebuilt from the spec, never from IPC.
    #[serde(skip)]
    pub event_routes: Vec<camera::Route>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Event,
    Camera,
    Completion,
    Router,
    Routed(BTreeMap<u32, String>),
    /// Only a validated event argument may select the user-facing text.
    Classified(u32, BTreeMap<i64, String>),
    /// Newly grouped property faults keep the actual code as their baseline.
    Issues {
        known: Vec<i64>,
        details: BTreeMap<i64, String>,
        bits: bool,
    },
    Lock(u32, Vec<i64>),
    Fault(u32, Vec<i64>),
    Gas(GasCodes),
    State(Vec<Value>, Vec<Value>),
    Threshold(f64),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GasCodes {
    pub normal: Vec<Value>,
    pub alarm: Vec<Value>,
    pub co: Vec<Value>,
    pub natural: Vec<Value>,
}
impl Signal {
    pub fn event(&self) -> bool {
        matches!(
            self.kind,
            Kind::Event
                | Kind::Camera
                | Kind::Completion
                | Kind::Router
                | Kind::Routed(_)
                | Kind::Classified(..)
                | Kind::Lock(..)
                | Kind::Fault(..)
        )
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
fn standard_code(v: &Value, code: &str) -> bool {
    v["type"].as_str().and_then(|u| u.split(':').nth(4)) == Some(code)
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
// "fault" may instead be an opaque numeric range. Only known fault choices
// from this service's event argument can generate a notification.
fn vacuum_fault(service: &Value, event: &Value) -> Option<Kind> {
    let [arg] = list(event, "arguments") else {
        return None;
    };
    let mut props = list(service, "properties")
        .iter()
        .filter(|p| p["iid"] == *arg);
    let p = props.next()?;
    if props.next().is_some()
        || urn(p, "property") != Some("fault")
        || !standard_code(p, "00000009")
    {
        return None;
    }
    let values = codes(
        p,
        &[
            "low battery find charge",
            "low bat need poweroff",
            "wheel trap",
            "collision error",
            "lidar point err",
            "front wall err",
            "along wall err",
            "mid brush err",
            "side brush err",
            "fan err",
            "garbage full",
            "trapped",
            "cannot arrive",
            "start from forbid",
            "find charge failed",
            "no mop clean",
            "low battery cant clean",
            "water box empty",
            "left wheel dangle",
            "right wheel dang",
            "left wheel trap",
            "right wheel trap",
            "main brush struck",
            "side brush struck",
            "charge error",
            "cliff error",
            "bump error",
            "vacuum motor error",
            "no dust box",
            "no water tank",
            "robot pick up",
            "robot trapped",
            "laser bump error",
            "laser data error",
            "tof data error",
            "virtual wall error",
            "target unreachable",
            "laser stuck",
            "no find cradle",
            "water pump open circuit",
            "robot tilt",
        ],
    );
    let known: Vec<_> = values
        .iter()
        .filter(|v| {
            list(p, "value-list")
                .iter()
                .filter(|r| r["value"] == **v)
                .count()
                == 1
        })
        .filter_map(Value::as_i64)
        .filter(|code| *code > 0)
        .collect();
    if known.is_empty() {
        return None;
    }
    Some(Kind::Fault(iid(p)?, known))
}

fn occupancy(model: &str, p: &Value) -> (Vec<Value>, Vec<Value>) {
    // Vendor annotations may invalidate a standard option, never grant a new one.
    if matches!(model, "ainice.sensor_occupy.bt" | "xiaomi.light.ceil60") {
        return Default::default();
    }
    let (mut present, mut absent) = (Vec::new(), Vec::new());
    for row in list(p, "value-list") {
        let note = row["comment"].as_str().unwrap_or("");
        if row["value"].as_i64().is_none()
            || ["作废", "勿用", "不启用", "确认中", "快检中"]
                .iter()
                .any(|x| note.contains(x))
        {
            continue;
        }
        // Some metadata caches omit the original comment on obsolete code 1.
        if matches!(model, "rhj.sensor_occupy.l730" | "rhj.sensor_occupy.l730a")
            && row["value"] == 1
        {
            continue;
        }
        let value = row["value"].clone();
        match row["description"]
            .as_str()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "no one" | "no one exists" | "unoccupied" | "absence" => absent.push(value),
            "has someone" | "has one" | "someone exists" | "someone" | "occupied" | "presence"
            | "presence detected" | "moveless" | "in movement" | "minor motion" | "moving"
            | "moving away" | "approaching" | "static motion" | "enter in" | "static"
            | "smallmove" | "micromove" | "moveaway" | "move away" | "inching" | "far from"
            | "near" | "move" | "enter" | "one" => present.push(value),
            "two" | "three" | "four" | "five" if model == "ainice.sensor_occupy.3b" => {
                present.push(value)
            }
            _ => {}
        }
    }
    (present, absent)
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
        ("ai-detection", "someone-appeared") => "检测到人形",
        ("ai-detection", "pet-appeared") => "检测到宠物",
        ("ai-detection", "object-motion") => "画面移动",
        ("ai-detection", "car-detected") => "检测到车辆",
        ("ai-detection", "detected-babycry-event") => "检测到宝宝哭声",
        ("ai-detection", "abnormal-sound") => "检测到异常声音",
        ("ai-detection", "louder-sound") => "检测到较大声响",
        ("smoke-sensor", "high-concentration-of-smoke-detected") => "烟雾报警",
        ("gas-sensor", "high-concentration-of-gas-detected") => "燃气报警",
        ("submersion-sensor", "submersion-detected") => "水浸报警",
        ("submersion-sensor", "no-submersion") => "水浸报警解除",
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
        _ => return None,
    })
}
pub(super) fn health_device(category: &str) -> bool {
    matches!(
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
            | "walking-pad"
            | "walking-machine"
            | "fitness-bike"
    )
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
    let health = health_device(category);
    let mut signals = BTreeMap::new();
    let mut extra = vec![];
    let mut dupe = false;
    let mut services = BTreeMap::new();
    for service in list(raw, "services") {
        let Some(siid) = iid(service) else {
            continue;
        };
        let standard = urn(service, "service");
        if services.insert(siid, service).is_some() {
            return vec![];
        }
        let Some(s) = standard else { continue };
        // Some published test products embed unrelated services. Validate
        // both property and event sources, preserving combination appliances.
        let relevant = match s {
            "ai-detection" => {
                matches!(
                    category,
                    "camera" | "door" | "video-doorbell" | "lock" | "intercom"
                ) || matches!(
                    (category, model),
                    ("pet-feeder", "xiaomi.feeder.iv2002" | "xiaovv.feeder.fj14")
                        | ("speaker", "xiaomi.wifispeaker.oh8")
                )
            }
            "doorbell" | "video-doorbell" => matches!(
                category,
                "camera" | "door" | "doorbell" | "video-doorbell" | "lock" | "intercom"
            ),
            "washer" | "dryer" => matches!(category, "washer" | "dryer"),
            "dishwasher" => matches!(category, "dishwasher" | "fruit-vegetable-purifier"),
            "vacuum" => category == "vacuum",
            "smoke-sensor" => category != "pet-toy",
            "submersion-sensor" => !matches!(model, "miot.switch.gbkg4" | "miot.switch.xwx"),
            _ => true,
        };
        if !relevant
            || health && !matches!(s, "battery" | "single-use-battery")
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
                Kind::Event
                | Kind::Completion
                | Kind::Router
                | Kind::Routed(_)
                | Kind::Classified(..)
                | Kind::Lock(..)
                | Kind::Fault(..) => "miot-event",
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
                        readable: false,
                        event_iid: None,
                        event_routes: vec![],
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
            if n == "fault" && vendor::unique(service, "properties", i).is_some() {
                for (key, label, kind) in faults::states(category, service, s, p) {
                    add(i, &format!("fault.{key}"), label, kind, "", None, None);
                }
                continue;
            }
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
                ("mop", "mop-life-level")
                    if standard_code(service, "000078C2") && standard_code(p, "00000175") =>
                {
                    Some(("拖布余量", "percentage", "%", 2., Some(15.)))
                }
                ("dust-bag", "dust-bag-life-level")
                    if standard_code(service, "000078F9") && standard_code(p, "00000384") =>
                {
                    Some(("尘袋余量", "percentage", "%", 2., Some(15.)))
                }
                ("environment", "hcho-density") if standard_code(p, "000000B0") => {
                    Some(("甲醛", "mg/m3", "mg/m³", 0.01, None))
                }
                ("environment", "pm10-density") if standard_code(p, "00000035") => {
                    Some(("PM10", "μg/m3", "μg/m³", 3., None))
                }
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
                _ => None,
            };
            if let Some((label, u, unit, h, default)) = number {
                let Some([a, b, step]) = p["value-range"].as_array().map(Vec::as_slice) else {
                    continue;
                };
                let (Some(a), Some(b), Some(step)) = (a.as_f64(), b.as_f64(), step.as_f64()) else {
                    continue;
                };
                // Some filter specs advertise 101. It is not a usable percentage.
                let b = if (s, n) == ("filter", "filter-life-level")
                    && standard_code(service, "0000780B")
                    && standard_code(p, "0000001E")
                    && format == "uint8"
                    && p["unit"] == "percentage"
                    && [a, b, step] == [0., 101., 1.]
                {
                    100.
                } else {
                    b
                };
                let h = if n == "hcho-density" { step.max(h) } else { h };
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
            if (s, n) == ("gas-sensor", "status") {
                let gas = GasCodes {
                    normal: codes(
                        p,
                        &[
                            "normal",
                            "normal monitoring",
                            "monitoring",
                            "in monitoring",
                            "normal status",
                        ],
                    ),
                    alarm: codes(
                        p,
                        &[
                            "alarm",
                            "alarming",
                            "gas alarm",
                            "gas leakage alarm",
                            "in gas alarm",
                            "in gas leakage alarm",
                        ],
                    ),
                    co: codes(p, &["co leak alarm"]),
                    natural: codes(p, &["natural gas leak alarm"]),
                };
                let alarms = [
                    gas.alarm.as_slice(),
                    gas.co.as_slice(),
                    gas.natural.as_slice(),
                ]
                .concat();
                if !gas.normal.is_empty()
                    && !alarms.is_empty()
                    && alarms.iter().chain(&gas.normal).all(|v| {
                        list(p, "value-list")
                            .iter()
                            .filter(|row| row["value"] == *v)
                            .count()
                            == 1
                    })
                {
                    add(
                        i,
                        "no",
                        "燃气报警解除",
                        Kind::State(gas.normal.clone(), alarms),
                        "",
                        None,
                        None,
                    );
                    add(i, "yes", "燃气报警", Kind::Gas(gas), "", None, None);
                }
                continue;
            }
            // A notifiable control is not necessarily an alert. Only expose sensor transitions.
            let pair = match (s, n) {
                ("magnet-sensor", "contact-state") if boolean => Some(("门窗已关闭", "门窗已打开")),
                ("motion-sensor", "motion-state") if boolean => {
                    Some(("检测到移动", "未检测到移动"))
                }
                ("submersion-sensor", "submersion-state") if boolean => {
                    Some(("水浸报警", "水浸报警解除"))
                }
                ("smoke-sensor", "fire-alarm") if boolean => Some(("烟雾报警", "烟雾报警解除")),
                ("occupancy-sensor", "occupancy-status") => Some(("检测到有人", "检测到无人")),
                ("smoke-sensor", "status") => Some(("烟雾报警", "烟雾报警解除")),
                ("fridge", "door-not-close-remind") => Some(("冰箱门未关", "冰箱门已关")),
                _ => None,
            };
            if let Some((yes, no)) = pair {
                let (y, z) = match (s, n) {
                    ("occupancy-sensor", _) if !boolean => occupancy(model, p),
                    ("smoke-sensor", "status") => (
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
            if !alerts::supported(model, typ, s, siid, i, e)
                || vendor::unique(service, "events", i).is_none()
            {
                continue;
            }
            if (model == "ainice.motion.bt" && n == "no-motion")
                || (model == "midr.camera.bw400p" && (siid, i) == (10, 3))
            {
                continue;
            }
            if let Some(signals) = classified::events(model, typ, category, service, e) {
                extra.extend(signals);
                continue;
            }
            if (s, n) == ("ai-detection", "event-detected") && category == "camera" {
                extra.extend(alerts::detections(service, e));
                continue;
            }
            if let Some((label, kind)) = alerts::standard(category, service, s, e, n) {
                add(i, "event", label, kind, "", None, None);
                continue;
            }
            if s == "ai-detection"
                && matches!(n, "louder-sound" | "abnormal-sound")
                && (!standard_code(service, "000078C8")
                    || !standard_code(
                        e,
                        if n == "louder-sound" {
                            "0000506D"
                        } else {
                            "000050E2"
                        },
                    ))
            {
                continue;
            }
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
            let water = matches!(category, "water-dispenser" | "water-purifier");
            let oven = matches!(category, "oven" | "integrated-stove" | "hood");
            let label = match (s, n) {
                ("water-dispenser", "low-water-level") if water && standard_code(e, "0000500A") => {
                    Some("缺水")
                }
                ("water-use-details", "water-production-completed")
                    if water && standard_code(e, "00005066") && model != "xiaomi.ysj.v2" =>
                {
                    Some(if model == "xiaomi.ysj.2zx" {
                        "出水完成"
                    } else {
                        "制水完成"
                    })
                }
                ("water-dispenser", "sterilization-complete-remind")
                    if water
                        && standard_code(e, "0000506E")
                        && matches!(
                            model,
                            "xiaomi.ysj.gxj" | "xiaomi.ysj.ymmax" | "xiaomi.ysj.zbgxj"
                        ) =>
                {
                    Some("杀菌完成")
                }
                ("self-check", "self-check-complete") if water && standard_code(e, "00005079") => {
                    Some("自检完成")
                }
                ("oven", "low-water-level") if oven && standard_code(e, "0000500A") => Some("缺水"),
                ("oven", "preheat-complete") if oven && standard_code(e, "0000507A") => {
                    Some("预热完成")
                }
                ("lock", "lock-opened")
                    if matches!(category, "door" | "lock") && standard_code(e, "0000500E") =>
                {
                    Some("门已解锁")
                }
                ("lock", "lock-locked")
                    if matches!(category, "door" | "lock") && standard_code(e, "0000500F") =>
                {
                    Some("门已锁定")
                }
                ("vacuum", "exception-occurred")
                    if category == "vacuum" && standard_code(e, "00005011") =>
                {
                    if let Some(kind) = vacuum_fault(service, e) {
                        add(i, "event", "扫地机异常", kind, "", None, None);
                    }
                    continue;
                }
                _ => event(s, n),
            };
            if let Some(label) = label {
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
    // Q1000 v2 reports the same completion with two argument layouts.
    if typ == "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-q1000:2"
        && model == "xiaomi.waterpuri.q1000"
        && ["8.1.event", "8.2.event"]
            .iter()
            .all(|id| signals.get(*id).is_some_and(|s| s.label == "制水完成"))
    {
        signals.remove("8.2.event");
        signals.get_mut("8.1.event").unwrap().event_iid = Some(2);
    }
    if dupe {
        return vec![];
    }
    let mut values: Vec<_> = signals.into_values().collect();
    values.extend(extra);
    // These two feeders publish the same completion on the old and new
    // event paths with identical arguments. Keep one choice and both topics.
    if matches!(model, "xiaomi.feeder.iv2001" | "xiaomi.feeder.pi2001")
        && category == "pet-feeder"
        && values
            .iter()
            .filter(|s| s.siid == 2 && matches!(s.iid, 3 | 5) && s.label == "出粮完成")
            .count()
            == 2
    {
        values.retain(|s| s.id != "2.5.event");
        if let Some(first) = values.iter_mut().find(|s| s.id == "2.3.event") {
            first.kind = Kind::Completion;
            first.event_routes = [3, 5]
                .map(|eiid| camera::Route {
                    siid: 2,
                    eiid,
                    filter: None,
                })
                .into();
        }
    }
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
            matches!(v.kind, Kind::State(..) | Kind::Gas(_))
                && v.siid == event.siid
                && v.label == event.label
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
    // S2 previously exposed only the event. Retain its persisted selection
    // while subscribing to both the new property and its paired event.
    if model == "bkxh.sensor_gas.s2"
        && typ == "urn:miot-spec-v2:device:gas-sensor:0000A022:bkxh-s2:1"
    {
        if let Some(gas) = values.iter_mut().find(|s| {
            s.id == "2.1001.yes" && s.event_iid == Some(1016) && matches!(s.kind, Kind::Gas(_))
        }) {
            gas.id = "2.1016.event".into();
        }
    }
    if !health {
        classified::extend(model, typ, &services, channel, &mut values);
    }
    for s in values.iter_mut().filter(|s| !s.event()) {
        let mut properties = list(services[&s.siid], "properties")
            .iter()
            .filter(|p| iid(p) == Some(s.iid));
        if let (Some(p), None) = (properties.next(), properties.next()) {
            s.readable = list(p, "access").iter().any(|v| v == "read");
        }
    }
    if category == "camera" {
        camera::extend(model, typ, &services, channel, &mut values);
    }
    if !health {
        vendor::extend(model, typ, &services, channel, &mut values);
    }
    // A private group may describe the very same fault as one standard
    // property. Keep the explicit event group and avoid indistinguishable
    // new switches. Legacy property switches are never folded away here.
    if values.iter().any(|v| matches!(v.kind, Kind::Routed(_))) {
        let routed: Vec<_> = values
            .iter()
            .filter_map(|v| match &v.kind {
                Kind::Routed(details) => Some((v.label.clone(), details.clone())),
                _ => None,
            })
            .collect();
        values.retain_mut(|v| {
            if let Kind::Issues { details, .. } = &v.kind {
                if let Some((_, other)) = routed.iter().find(|(label, _)| label == &v.label) {
                    if details
                        .values()
                        .all(|d| other.values().any(|text| text == d))
                    {
                        return false;
                    }
                    if details.len() == 1 {
                        v.label = details.values().next().unwrap().clone();
                    }
                }
            }
            true
        });
    }
    labels::apply(model, typ, &services, &mut values);
    values
}
