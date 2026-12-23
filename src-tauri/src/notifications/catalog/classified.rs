//! Validate the discriminator before exposing a multiplexed event. Only local
//! labels leave this module. Device-provided text and identities are not alerts.
use super::{
    camera::Route,
    iid, list, standard_code, urn,
    vendor::{signal, unique},
    Kind, Signal,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn security(desc: &str) -> Option<&'static str> {
    Some(match desc {
        "fire alarm" | "fire waring" => "火警",
        "vibration alarm" => "检测到震动",
        "battery high temperature alarm" | "battery hight temperature alarm" => "高温报警",
        "cover abnormal" | "key cover err" => "钥匙盖异常",
        "frequent wrong finger vein"
        | "frequent wrong key"
        | "multiple unlock fail"
        | "frequent unlock failed by multiply method"
        | "frequent unlocking fail by mulitiple method"
        | "frequent unlocking failed"
        | "frequent unlocking failed by palm vein"
        | "too many door opening failures"
        | "too many fingerprint recognition failures"
        | "too many nfc card recognition failures"
        | "duozhong-kaisuoshibai" => "多次验证失败",
        "overstay alarm" | "door stay alarm" => "检测到异常逗留",
        "leave home unlock" | "no one at home hasbeen opened" => "离家模式下门被打开",
        "key not pulled out" => "钥匙未拔出",
        "door open error" => "开锁异常",
        "door close error" | "door coverfalse" => "门未关好",
        "over time unlock" => "门长时间未关",
        "batter less 15" => "电量低于 15%",
        "batter less 25" => "电量低于 25%",
        "coerec" | "corecion fingerprint unlock" | "forced unlocking" => "安全异常",
        "lithium battery overcharge" => "锂电池过充",
        "battery less 15" => "电量低于 15%",
        "battery less 25" => "电量低于 25%",
        "all battery low battery" => "所有电池电量不足",
        "second battery low battery" => "副电池电量不足",
        "small batteries are nearly depleted" => "小电池电量即将耗尽",
        "large batteries are nearly depleted" => "大电池电量即将耗尽",
        "battery low the cat eye function and the door screen are suspended" => {
            "电量不足，猫眼和门屏已暂停"
        }
        "low battery alarm" => "电量不足",
        "open door not closed timeout alarm" => "门长时间未关",
        "the door is ajar" => "门未关好",
        "hijack password alarm"
        | "hijack fingerprint alarm"
        | "hijacking alarm"
        | "hijack pwd"
        | "hijack finger"
        | "hijack fingerprint"
        | "coercion fingerprint unloc"
        | "threatening password unlocking"
        | "threatening fingerprintunlocking"
        | "illegal operate" => "安全异常",
        "frequent wrong face"
        | "frequent unlock failed palmvein"
        | "frequent unlocking failures"
        | "frequent unlocking failures with facial recognition"
        | "frequent unlocking failures through multiple methods"
        | "frequent password unlocking failures"
        | "frequent fingerprint unlocking failures"
        | "frequent nfc unlocking failures" => "多次验证失败",
        "anti pry alarm"
        | "door lock was damaged"
        | "lockpicking"
        | "anti-pry"
        | "pry the lock" => "检测到撬锁或破坏",
        "door was opened forcefully" | "break door" => "门被强行打开",
        "door was ajar" | "the door is not closed well" => "门未关好",
        "leaving the door open timed out" | "open over time" => "门长时间未关",
        "door stuck" => "门卡住",
        "locked unsuccessfully" => "上锁失败",
        "timeout not locked" => "超时未上锁",
        "unlock from inside after leaving home" | "arming state unlocked indoor" => {
            "布防期间从室内开锁"
        }
        "door lock was reset" | "lock reset" => "门锁已重置",
        "foreign object detected in the keyhole" => "锁孔检测到异物",
        "key was not removed" => "钥匙未拔出",
        "door lock batteries are low" | "low battery" => "电池电量不足",
        "door lock batteries are nearly depleted" => "电池电量即将耗尽",
        "door lock camera batteries are low" => "门锁摄像机电量不足",
        "door lock camera batteries are nearly depleted" => "门锁摄像机电量即将耗尽",
        "accessories low battery" => "配件电量不足",
        "the lithium battery temperature is too high" => "锂电池温度过高",
        "door lock fingerprint sensor error" | "abnormal fingerprint sensor" => "验证传感器异常",
        "door lock main part failure" => "门锁主机故障",
        "door lock mechanical failure" => "门锁机械故障",
        "coercion password unlock"
        | "coercion fingerprint unlock"
        | "coerce"
        | "abduct"
        | "stress alarm"
        | "illegal operation alarm" => "安全异常",
        "frequent unlocking failed by multiple methods"
        | "frequent unlocking failed by password"
        | "frequent unlocking failed by fingerprint"
        | "frequent unlocking failed by nfc"
        | "frequent unlocking failed by face"
        | "frequent unlocking failed by palmprint"
        | "frequent unlocking failed by key"
        | "frequent unlocking failed by finger vein"
        | "frequent wrong unlock"
        | "frequent wrong nfc"
        | "frequent wrong password"
        | "frequent wrong fingerprint" => "多次验证失败",
        "system lock" => "系统已锁定",
        "stay alarm" => "检测到异常逗留",
        "unlock exception" => "开锁异常",
        "door opening abnormal" => "开门异常",
        "door closing abnormal" => "关门异常",
        _ => return None,
    })
}

// These revisions use numeric or repeated English descriptions. Their
// published Chinese enum tables distinguish the alarms from clear codes.
// Never apply the numeric mapping to another product or revision.
fn legacy_lock_code(
    model: &str,
    typ: &str,
    s: &Value,
    e: &Value,
    p: &Value,
    code: i64,
    desc: &str,
) -> Option<&'static str> {
    let tag = match model {
        "ynsur.lock.m1" => "ynsur-m1",
        "ynsur.lock.q16v1" => "ynsur-q16v1",
        "ynsur.lock.s11m" => "ynsur-s11m",
        "ynsur.lock.s12m" => "ynsur-s12m",
        "kkd.lock.ss1" => "kkd-ss1",
        "ynsur.lock.t13" => "ynsur-t13",
        _ => return None,
    };
    let t13 = tag == "ynsur-t13";
    let (si, pi, time) = if t13 { (3, 5, 6) } else { (2, 1, 4) };
    if typ != format!("urn:miot-spec-v2:device:lock:0000A038:{tag}:1")
        || iid(s)? != si
        || iid(e)? != 1007
        || iid(p)? != pi
        || s["type"] != format!("urn:miot-spec-v2:service:lock:00007855:{tag}:1")
        || e["type"] != format!("urn:miot-spec-v2:event:exception-occurred:00005011:{tag}:1")
        || p["type"] != format!("urn:miot-spec-v2:property:abnormal-condition:00000095:{tag}:1")
        || e["arguments"] != json!([pi, time])
        || unique(s, "properties", time)?["type"]
            != format!("urn:miot-spec-v2:property:current-time:00000098:{tag}:1")
    {
        return None;
    }
    if t13 {
        // Code 1 contradicts its Normal label. 24 is a recovery.
        return Some(match (code, desc) {
            (2..=4, "frequesnt") => "多次验证失败",
            (9, "frequesnt") => "检测到撬锁或破坏",
            (12, "door") => "门锁已重置",
            (19, "door") => "电池电量不足",
            (20, "door") => "电池电量即将耗尽",
            (23, "door") => "门未关好",
            (25, "unlock") => "布防期间从室内开锁",
            _ => return None,
        });
    }
    if desc != code.to_string() {
        return None;
    }
    Some(match code {
        1 => "多次验证失败",
        2 if matches!(tag, "ynsur-m1" | "ynsur-s11m" | "ynsur-s12m") => "检测到撬锁或破坏",
        3 => "门锁已重置",
        7 | 11 => "门未关好",
        9 => "门长时间未关",
        12 => "开锁异常",
        14 => "锂电池电量不足",
        15 => "锂电池电量即将耗尽",
        _ => return None,
    })
}

fn options(
    p: &Value,
    label: impl Fn(i64, &str) -> Option<&'static str>,
) -> Option<BTreeMap<i64, String>> {
    let max = match p["format"].as_str()? {
        "uint8" => 255,
        "uint16" => 65535,
        _ => return None,
    };
    let mut seen = BTreeSet::new();
    let mut values = BTreeMap::new();
    for row in list(p, "value-list") {
        let code = row["value"].as_i64()?;
        if !(0..=max).contains(&code) || !seen.insert(code) {
            return None;
        }
        if let Some(text) = label(
            code,
            &row["description"].as_str()?.trim().to_ascii_lowercase(),
        ) {
            values.insert(code, text.to_string());
        }
    }
    (!values.is_empty()).then_some(values)
}

fn arg<'a>(s: &'a Value, e: &Value, key: &str, code: &str) -> Option<&'a Value> {
    let mut props = list(e, "arguments")
        .iter()
        .filter_map(|v| unique(s, "properties", u32::try_from(v.as_u64()?).ok()?))
        .filter(|p| {
            urn(p, "property") == Some(key) && standard_code(p, code) && p["format"] == "uint8"
        });
    let p = props.next()?;
    props.next().is_none().then_some(p)
}

pub(super) fn events(model: &str, typ: &str, c: &str, s: &Value, e: &Value) -> Option<Vec<Signal>> {
    let (si, i) = (iid(s)?, iid(e)?);
    let (svc, event) = (urn(s, "service")?, urn(e, "event")?);
    if model == "bkxh.sensor_smoke.s1" && svc == "smoke-sensor" && matches!(i, 1017 | 1106) {
        // This model multiplexes clear, refresh and fault codes on the alarm topic.
        return Some(vec![]);
    }
    if event == "exception-occurred" && standard_code(e, "00005011") {
        let (sc, label, map): (_, _, fn(&str) -> Option<&'static str>) = match (c, svc) {
            ("lock" | "door" | "safe-box", "lock") => ("00007855", "门锁异常", security),
            ("lock" | "door" | "safe-box", "door") => ("00007856", "门状态异常", security),
            ("safe-box", "safe-box") => ("0000785B", "保险箱异常", security),
            ("camera", "battery")
                if model == "xiaomi.camera.bw701a"
                    && (si, i) == (18, 5)
                    && matches!(
                        typ,
                        "urn:miot-spec-v2:device:camera:0000A01C:xiaomi-bw701a:1:0000D070"
                            | "urn:miot-spec-v2:device:camera:0000A01C:xiaomi-bw701a:2:0000D070"
                            | "urn:miot-spec-v2:device:camera:0000A01C:xiaomi-bw701a:3:0000D070"
                    )
                    && e["arguments"] == json!([7, 8]) =>
            {
                ("00007805", "电池异常", |v| match v {
                    "fast battery drain alert" => Some("电池耗电过快"),
                    "temperature abnormal" => Some("电池温度异常"),
                    "temperature too low" => Some("电池温度过低"),
                    _ => None,
                })
            }
            _ => return None,
        };
        if !standard_code(s, sc) {
            return None;
        }
        // An explicitly argument-free lock exception carries only the alarm.
        // Never fall back to this for a malformed or unknown discriminator.
        if c == "lock" && svc == "lock" && e["arguments"] == json!([]) {
            return Some(vec![signal(si, i, "event", label, Kind::Event)]);
        }
        let p = arg(s, e, "abnormal-condition", "00000095")?;
        return Some(vec![signal(
            si,
            i,
            "event",
            label,
            Kind::Classified(
                iid(p)?,
                options(p, |code, desc| {
                    map(desc).or_else(|| legacy_lock_code(model, typ, s, e, p, code, desc))
                })?,
            ),
        )]);
    }
    if c == svc && svc == "pet-feeder" && event == "food-out-complete" {
        let has_status = list(s, "properties").iter().any(|p| {
            urn(p, "property") == Some("status") && list(e, "arguments").contains(&p["iid"])
        });
        if !has_status && !matches!(model, "xiaomi.feeder.iv2002" | "xiaovv.feeder.fj14") {
            return None;
        }
        let mut out = vec![];
        if standard_code(s, "00007847") && standard_code(e, "00005082") {
            if let Some(p) = arg(s, e, "status", "00000007") {
                for (key, label, success) in
                    [("event", "出粮完成", true), ("trouble", "出粮异常", false)]
                {
                    if let Some(details) = options(p, |_, v| match (success, v) {
                        (true, "success" | "normal") => Some("出粮完成"),
                        (false, "stuck" | "stuck food") => Some("出粮卡住"),
                        (false, "block") => Some("出粮口堵塞"),
                        (false, "left low") => Some("余粮不足"),
                        (false, "heap") => Some("食盆积粮"),
                        _ => None,
                    }) {
                        out.push(signal(
                            si,
                            i,
                            key,
                            label,
                            Kind::Classified(iid(p)?, details),
                        ));
                    }
                }
            }
        }
        return Some(out);
    }
    None
}

fn camera_aliases(values: &mut Vec<Signal>) {
    // Keep existing selections: quilt had a direct rule, fence events used
    // the multiplexed one. A new direct alias must not create another toggle.
    let mut removed = BTreeSet::new();
    for idx in 0..values.len() {
        let s = &values[idx];
        if s.kind != Kind::Camera || s.event_routes.len() != 1 || s.event_routes[0].filter.is_none()
        {
            continue;
        }
        let Some(other) = values.iter().position(|v| {
            v.kind == Kind::Camera
                && v.siid == s.siid
                && v.label == s.label
                && v.event_routes.is_empty()
        }) else {
            continue;
        };
        let route = Route {
            siid: s.siid,
            eiid: values[other].iid,
            filter: None,
        };
        if s.label == "被子未盖好" {
            values[other].event_routes = vec![route, s.event_routes[0].clone()];
            removed.insert(idx);
        } else {
            values[idx].event_routes.push(route);
            removed.insert(other);
        }
    }
    let mut idx = 0;
    values.retain(|_| {
        idx += 1;
        !removed.contains(&(idx - 1))
    });
}

fn smoke(s: &Value, out: &mut Vec<Signal>) {
    let Some(p) = unique(s, "properties", 2) else {
        return;
    };
    if urn(s, "service") != Some("smoke-sensor")
        || !standard_code(s, "00007838")
        || urn(p, "property") != Some("event-type")
        || !standard_code(p, "000004B3")
        || p["format"] != "uint8"
    {
        return;
    }
    let choices = list(p, "value-list");
    for (code, name, label) in [
        (0, "Smoke Alarm", "烟雾报警"),
        (1, "Smoke And High Temperature Alarm", "烟雾报警"),
        (2, "Smoke And Differential Temperature Alarm", "烟雾报警"),
        (3, "Smoke Alarm Cleared", "烟雾报警解除"),
        (4, "No Smoke And High Temperature Alarm", "高温报警"),
        (5, "Fault Occurred", "烟感故障"),
        (7, "Smoke Chamber Dust Alarm", "烟室积尘报警"),
        (13, "Tamper Displacement Alarm", "检测到拆动"),
    ] {
        let mut rows = choices.iter().filter(|v| v["value"] == code);
        if !rows.next().is_some_and(|r| r["description"] == name) || rows.next().is_some() {
            continue;
        }
        for (i, n, ec) in [
            (1017, "high-concentration-of-smoke-detected", "00005027"),
            (1106, "notification", "00005110"),
        ] {
            let Some(e) = unique(s, "events", i) else {
                continue;
            };
            if urn(e, "event") != Some(n)
                || !standard_code(e, ec)
                || e["arguments"] != json!([2, 1004])
            {
                continue;
            }
            let pos = out
                .iter()
                .position(|v| v.siid == 2 && v.label == label)
                .unwrap_or_else(|| {
                    out.push(signal(2, 1017, &format!("code.{code}"), label, Kind::Event));
                    out.len() - 1
                });
            if !out[pos].event() {
                out[pos].source = "miot-property+event".into();
            }
            out[pos].event_routes.push(Route {
                siid: 2,
                eiid: i,
                filter: Some((2, code)),
            });
        }
    }
}

fn gas(s: &Value, out: &mut Vec<Signal>) {
    let Some(p) = unique(s, "properties", 1) else {
        return;
    };
    if s["type"] != "urn:mingpu-spec:service:detector:00007801:mingpu-det1:1"
        || p["type"] != "urn:mingpu-spec:property:detector-statue:00000001:mingpu-det1:1"
        || p["format"] != "uint8"
        || !list(p, "access").contains(&json!("notify"))
        || list(p, "access").contains(&json!("write"))
    {
        return;
    }
    for (on, off, key, label) in [
        (3, 2, "yes", "燃气报警"),
        (2, 3, "no", "燃气报警解除"),
        (4, 2, "fault", "报警器故障"),
    ] {
        let mut item = signal(
            3,
            1,
            key,
            label,
            Kind::State(vec![json!(on)], vec![json!(off)]),
        );
        if on == 3
            && unique(s, "events", 1).is_some_and(|e| {
                e["type"] == "urn:mingpu-spec:event:gas-alarm:00005001:mingpu-det1:1"
                    && e["arguments"] == json!([1])
            })
        {
            item.event_routes.push(Route {
                siid: 3,
                eiid: 1,
                filter: Some((1, 3)),
            });
        }
        if on == 4
            && unique(s, "events", 2).is_some_and(|e| {
                e["type"] == "urn:mingpu-spec:event:sensor-err:00005002:mingpu-det1:1"
                    && e["arguments"] == json!([])
            })
        {
            item.event_iid = Some(2);
        }
        if item.event_iid.is_some() || !item.event_routes.is_empty() {
            item.source = "miot-property+event".into();
        }
        out.push(item);
    }
}

fn refrigerator(s: &Value, out: &mut Vec<Signal>) {
    let Some(p) = unique(s, "properties", 1) else {
        return;
    };
    if urn(s, "service") != Some("fridge")
        || !standard_code(s, "00007819")
        || urn(p, "property") != Some("fault")
        || !standard_code(p, "00000009")
        || p["format"] != "uint16"
        || p["value-range"] != json!([0, 65535, 1])
        || !list(p, "access").contains(&json!("notify"))
        || list(p, "access").contains(&json!("write"))
    {
        return;
    }
    let details: BTreeMap<_, _> = [
        "通信故障",
        "冷藏室传感器故障",
        "冷冻室传感器故障",
        "环境温度传感器故障",
        "冷冻化霜传感器故障",
        "冷冻风扇故障",
        "化霜故障",
        "变温舱传感器故障",
        "变温室传感器故障",
        "冷凝风扇故障",
        "母婴室传感器故障",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, v)| (1i64 << i, v.to_string()))
    .collect();
    out.push(signal(
        2,
        1,
        "fault.work",
        "工作异常",
        Kind::Issues {
            known: details.keys().copied().collect(),
            details,
            bits: true,
        },
    ));
}

pub(super) fn extend(
    model: &str,
    typ: &str,
    services: &BTreeMap<u32, &Value>,
    channel: Option<u32>,
    out: &mut Vec<Signal>,
) {
    camera_aliases(out);
    if model == "xiaomi.router.rd03v2"
        && out
            .iter()
            .filter(|v| v.siid == 2 && matches!(v.iid, 1 | 4) && v.label == "终端接入")
            .count()
            == 2
    {
        out.retain(|v| v.id != "2.4.event");
        if let Some(v) = out.iter_mut().find(|v| v.id == "2.1.event") {
            v.event_routes = [1, 4]
                .map(|eiid| Route {
                    siid: 2,
                    eiid,
                    filter: None,
                })
                .to_vec();
        }
    }
    for (&si, &s) in services {
        if channel.is_some_and(|i| i != si) {
            continue;
        }
        match (model, typ, si) {
            (
                "mingpu.sensor_gas.det1",
                "urn:miot-spec-v2:device:gas-sensor:0000A022:mingpu-det1:1",
                3,
            ) => gas(s, out),
            (
                "bkxh.sensor_smoke.s1",
                "urn:miot-spec-v2:device:smoke-sensor:0000A023:bkxh-s1:1:0000D020",
                2,
            ) => smoke(s, out),
            ("midjd.fridge.f01", "urn:miot-spec-v2:device:fridge:0000A00F:midjd-f01:1", 2) => {
                refrigerator(s, out)
            }
            _ => {}
        }
        super::extra_profiles::properties(model, typ, si, s, out);
        filters(model, typ, si, s, out);
    }
}

// Only known filter enum values. One switch per cartridge and severity.
fn filters(model: &str, typ: &str, si: u32, s: &Value, out: &mut Vec<Signal>) {
    let Some(sku) = model.strip_prefix("yunmi.waterpuri.") else {
        return;
    };
    let tag = format!("yunmi-{sku}");
    if !typ.starts_with(&format!(
        "urn:miot-spec-v2:device:water-purifier:0000A013:{tag}:"
    )) {
        return;
    }
    let Some(p) = unique(s, "properties", 1) else {
        return;
    };
    let Some(ty) = s["type"].as_str() else {
        return;
    };
    let (field, fmt) = if ["00007802", "00007804"]
        .iter()
        .any(|sc| ty == format!("urn:yunmi-spec:service:filter-custom:{sc}:{tag}:1"))
    {
        ("filter-type", "uint8")
    } else if ["00007804", "00007805", "00007806", "00007807", "00007808"]
        .iter()
        .any(|sc| ty == format!("urn:yunmi-spec:service:filter-notify:{sc}:{tag}:1"))
    {
        ("filter-id", "uint16")
    } else {
        return;
    };
    if p["format"] != fmt
        || p["type"] != format!("urn:yunmi-spec:property:{field}:00000001:{tag}:1")
    {
        return;
    }
    let Some(parts) = options(p, |_, v| {
        Some(match v {
            "composite filter" | "composit" | "composite" => "复合",
            "ro filter" | "ro" => "RO",
            "ppc filter" | "ppc" => "PPC",
            "pcm filter" => "PCM",
            "pcb filter" | "pcb" => "PCB",
            "pac filter" => "PAC",
            "large-flux ro filter" => "大通量 RO",
            "small-flux ro filter" => "小通量 RO",
            "ro-200" => "RO 200",
            "ro-400" | "ro400" => "RO 400",
            "ro-600" => "RO 600",
            "ro-800" | "ro800" => "RO 800",
            "ro-1000" => "RO 1000",
            "ro-1200" => "RO 1200",
            "5in1" | "5 in1" | "fiveinone" => "五合一",
            "sixinone" => "六合一",
            "threeinone" => "三合一",
            "pp" => "PP",
            "cb" => "CB",
            "frontcarbon" => "前置活性炭",
            "rearcarbon" => "后置活性炭",
            _ => return None,
        })
    }) else {
        return;
    };
    for (i, slug, stage) in [
        (1, "filter-life-end", "已到期"),
        (2, "filter-life-low", "即将到期"),
    ] {
        if !unique(s, "events", i).is_some_and(|e| {
            e["type"] == format!("urn:yunmi-spec:event:{slug}:0000500{i}:{tag}:1")
                && e["arguments"] == json!([1])
        }) {
            continue;
        }
        for (&code, part) in &parts {
            let mut v = signal(
                si,
                i,
                &format!("part.{code}"),
                &format!("{part}滤芯{stage}"),
                Kind::Event,
            );
            v.event_routes.push(Route {
                siid: si,
                eiid: i,
                filter: Some((1, code as u32)),
            });
            out.push(v);
        }
    }
}
