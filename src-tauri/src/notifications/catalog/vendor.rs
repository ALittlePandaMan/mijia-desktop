//! Private event layouts are revision-specific, including argument references.
//! Never promote a setting, a translated label or a recording to an event.
use super::{camera::Route, iid, list, profiles, Kind, Signal};
use serde_json::Value;
use std::collections::BTreeMap;

type Field = (u32, &'static str, &'static str, u32);
type Event = (Field, &'static [(Field, &'static str)], &'static str);
pub(super) type Profile = (&'static str, &'static str, Field, &'static [Event]);

pub(super) fn unique<'a>(s: &'a Value, key: &str, id: u32) -> Option<&'a Value> {
    let mut items = list(s, key).iter().filter(|p| iid(p) == Some(id));
    let item = items.next()?;
    items.next().is_none().then_some(item)
}

pub(super) fn signal(siid: u32, i: u32, key: &str, label: &str, kind: Kind) -> Signal {
    let mut s = Signal {
        id: format!("{siid}.{i}.{key}"),
        label: label.into(),
        source: String::new(),
        unit: String::new(),
        range: None,
        low: None,
        high: None,
        siid,
        iid: i,
        kind,
        readable: false,
        event_iid: None,
        event_routes: vec![],
    };
    s.source = if s.kind == Kind::Camera {
        "miot-camera-event"
    } else if s.event() {
        "miot-event"
    } else {
        "miot-property"
    }
    .into();
    s
}

fn match_field(
    item: &Value,
    namespace: &str,
    tag: &str,
    kind: &str,
    (id, name, code, rev): Field,
) -> bool {
    iid(item) == Some(id)
        && item["type"] == format!("urn:{namespace}:{kind}:{name}:{code}:{tag}:{rev}")
}

pub(super) fn extend(
    model: &str,
    typ: &str,
    services: &BTreeMap<u32, &Value>,
    channel: Option<u32>,
    out: &mut Vec<Signal>,
) {
    let Some((brand, sku)) = model
        .split_once('.')
        .and_then(|(b, r)| r.split_once('.').map(|(_, sku)| (b, sku)))
    else {
        return;
    };
    let tag = format!("{brand}-{sku}");
    let Some((device, version)) = typ
        .strip_prefix("urn:miot-spec-v2:device:")
        .and_then(|r| r.split_once(&format!(":{tag}:")))
    else {
        return;
    };
    for (&siid, &svc) in services {
        if channel.is_some_and(|c| c != siid) {
            continue;
        }
        match (model, typ, siid) {
            ("adp.robot.ad", "urn:miot-spec-v2:device:robot:0000A05D:adp-ad:1", 2) => {
                fingerbot(svc, out)
            }
            ("qmi.plug.psv3", "urn:miot-spec-v2:device:outlet:0000A002:qmi-psv3:1:0000C816", 6) => {
                power_guard(svc, out)
            }
            _ => {}
        }
        for (extra, (family, ns, service, events)) in profiles::lookup(model, version, siid)
            .into_iter()
            .map(|v| (false, v))
            .chain(super::extra_profiles::lookup(model, version, siid).map(|v| (true, v)))
        {
            if device != family || !match_field(svc, ns, &tag, "service", service) {
                continue;
            }
            for &(event, args, label) in events {
                let i = event.0;
                let Some(e) = unique(svc, "events", i) else {
                    continue;
                };
                let Some(refs) = e["arguments"].as_array() else {
                    continue;
                };
                if !match_field(e, ns, &tag, "event", event)
                    || refs.len() != args.len()
                    || !args.iter().zip(refs).all(|(&(field, fmt), r)| {
                        *r == field.0
                            && unique(svc, "properties", field.0).is_some_and(|p| {
                                p["format"] == fmt && match_field(p, ns, &tag, "property", field)
                            })
                    })
                {
                    continue;
                }
                if extra
                    && matches!(
                        (family, service.1),
                        ("washer:0000A01F", "push")
                            | ("cooker:0000A00B", "custom")
                            | ("juicer:0000A04D", "customize")
                            | ("induction-cooker:0000A033", "custom")
                    )
                {
                    let safety = matches!(
                        event.1,
                        "fe" | "e-five-two"
                            | "e-five-seven"
                            | "dce"
                            | "high-voltage"
                            | "low-voltage"
                            | "hvprotection"
                            | "lvprotection"
                            | "b-sensor-high"
                            | "t-sensor-high"
                            | "igbt-sensor-high"
                            | "igbtsensorhigh"
                            | "botsensorhigh"
                            | "motor-error"
                    );
                    let (group, title) = if safety {
                        ("safety", "安全异常")
                    } else {
                        ("work", "工作异常")
                    };
                    let id = format!("{siid}.alert.{group}");
                    let index = out.iter().position(|v| v.id == id).unwrap_or_else(|| {
                        let mut item =
                            signal(siid, i, "alert", title, Kind::Routed(BTreeMap::new()));
                        item.id = id;
                        out.push(item);
                        out.len() - 1
                    });
                    if let Kind::Routed(details) = &mut out[index].kind {
                        details.insert(i, label.to_string());
                        out[index].event_routes.push(Route {
                            siid,
                            eiid: i,
                            filter: None,
                        });
                    }
                    continue;
                }
                let completion = matches!(
                    label,
                    "清扫完成"
                        | "烹饪完成"
                        | "烤箱烹饪完成"
                        | "预热完成"
                        | "清洁完成"
                        | "杀菌完成"
                        | "洗涤完成"
                        | "保温结束"
                );
                let detection = family.starts_with("camera:")
                    && event.1 != "key-call-wx"
                    && !matches!(
                        service.1,
                        "sd-status"
                            | "one-key-call"
                            | "voip-call"
                            | "maix-battery"
                            | "maix-sdcard"
                            | "camera-control-sub"
                            | "motion-detection-sub"
                    );
                // Group verified duplicate reports, never distinct lenses or generic
                // alarm sources on separate channels. Prefer an existing rule id.
                if let Some(first) = out.iter_mut().find(|a| {
                    a.label == label
                        && a.event()
                        && (completion
                            || matches!(model, "chuangmi.camera.066a01" | "chuangmi.camera.066a02")
                            || matches!(
                                label,
                                "建图完成"
                                    | "自动清洁提醒"
                                    | "门长时间未关"
                                    | "电池耗尽"
                                    | "设备报告低电量"
                                    | "门前有人"
                                    | "有人按响门铃"
                                    | "检测到拆动"
                                    | "漏水报警"
                                    | "新风滤芯脏堵"
                                    | "有人经过"
                                    | "有人离开"
                                    | "缺水"
                                    | "包裹被移动"
                                    | "检测到包裹"
                            ))
                }) {
                    if first.siid == siid && first.iid == i {
                        continue;
                    }
                    if completion {
                        first.kind = Kind::Completion;
                    }
                    if first.event_routes.is_empty() {
                        first.event_routes.push(Route {
                            siid: first.siid,
                            eiid: first.iid,
                            filter: None,
                        });
                    }
                    first.event_routes.push(Route {
                        siid,
                        eiid: i,
                        filter: None,
                    });
                    continue;
                }
                let kind = if completion {
                    Kind::Completion
                } else if detection {
                    Kind::Camera
                } else {
                    Kind::Event
                };
                // The spelling in private event URNs is part of the protocol, not the persisted key.
                let mut item = signal(siid, i, "alert", label, kind);
                if service.1 == "maix-battery" {
                    item.label = format!("电池{label}");
                }
                out.push(item);
            }
        }
    }
}

fn fingerbot(s: &Value, out: &mut Vec<Signal>) {
    let Some(p) = unique(s, "properties", 6) else {
        return;
    };
    if s["type"] == "urn:adp-spec:service:fingerbot:00007801:adp-ad:1"
        && p["type"] == "urn:adp-spec:property:battery-percentage:00000006:adp-ad:1"
        && p["format"] == "uint8"
        && p["unit"] == "percentage"
        && p["value-range"] == serde_json::json!([0, 100, 1])
        && p["access"] == serde_json::json!(["notify"])
    {
        let mut b = signal(2, 6, "limit", "低电量", Kind::Threshold(2.));
        b.unit = "%".into();
        b.range = Some([0., 100.]);
        b.low = Some(10.);
        out.push(b);
    }
}

fn power_guard(s: &Value, out: &mut Vec<Signal>) {
    let (Some(e), Some(p)) = (unique(s, "events", 1), unique(s, "properties", 3)) else {
        return;
    };
    if s["type"] != "urn:qmi-spec:service:system:00007803:qmi-psv3:1"
        || e["type"] != "urn:qmi-spec:event:alarm:00005001:qmi-psv3:1"
        || e["arguments"] != serde_json::json!([3])
        || p["type"] != "urn:qmi-spec:property:status:00000003:qmi-psv3:1"
        || p["format"] != "uint8"
    {
        return;
    }
    let codes = list(p, "value-list");
    if codes.len() != 5
        || ![
            (0, "Normal"),
            (1, "Protected-OverCurrent"),
            (2, "Protected-OverTemperature"),
            (4, "Alarm-OverCurrent"),
            (8, "Alarm-OverTemperature"),
        ]
        .iter()
        .all(|&(v, n)| {
            codes
                .iter()
                .any(|c| c["value"] == v && c["description"] == n)
        })
    {
        return;
    }
    for (mask, key, label) in [
        (5, "overcurrent", "过流保护或报警"),
        (10, "overheat", "过温保护或报警"),
    ] {
        let codes = (1..=15).filter(|i| i & mask != 0).collect();
        out.push(signal(6, 1, key, label, Kind::Fault(3, codes)));
    }
}
