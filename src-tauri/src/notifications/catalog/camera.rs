//! Explicit vendor event signatures from published camera specs. Do not infer
//! alarms from similarly named controls, recordings, night mode or comments.
use super::{iid, list, Kind, Signal};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Route {
    pub siid: u32,
    pub eiid: u32,
    pub filter: Option<(u32, u32)>,
}

const MOTION: &str = "画面移动";
const PERSON: &str = "检测到人形";
const CRY: &str = "检测到宝宝哭声";
const PET: &str = "检测到宠物";
const CAR: &str = "检测到车辆";
const LOUD: &str = "检测到较大声响";

// Service name, service type code suffix, and (event IID, URN name, notification).
type Profile = (
    &'static str,
    u32,
    &'static [(u32, &'static str, &'static str)],
);
fn profile(model: &str, version: u32, siid: u32) -> Option<Profile> {
    const BASIC: &[(u32, &str, &str)] =
        &[(1, "event-motion", MOTION), (2, "people-motion", PERSON)];
    const OBJECT: &[(u32, &str, &str)] =
        &[(1, "object-motion", MOTION), (2, "people-motion", PERSON)];
    const VEHICLE: &[(u32, &str, &str)] = &[
        (1, "event-motion", MOTION),
        (2, "people-motion", PERSON),
        (3, "detected-car", CAR),
    ];
    Some(match (model, version, siid) {
        ("chuangmi.camera.021e02", 1..=2, 8) | ("chuangmi.camera.ipc022", 1, 8) => {
            ("imi-common", 2, &[(1, "event-motion", MOTION)])
        }
        ("chuangmi.camera.021e02", 3, 8) => ("imi-common", 2, BASIC),
        ("chuangmi.camera.038a02", 1, 7) => ("imi-common", 1, &[(1, "event-motion", MOTION)]),
        ("chuangmi.camera.042a02", 1..=2, 8) => (
            "imi-common",
            2,
            &[(1, "event-motion", MOTION), (2, "people-detect", PERSON)],
        ),
        ("chuangmi.camera.ipc022", 1, 9) => (
            "ai-scene",
            3,
            &[
                (1, "object-motion", MOTION),
                (2, "people-motion", PERSON),
                (3, "baby-cry", CRY),
                (7, "pet-motion", PET),
            ],
        ),
        ("chuangmi.camera.026c05", 1, 9) => ("ai-scene", 1, &[(1, "object-motion", MOTION)]),
        ("chuangmi.camera.046a01" | "chuangmi.camera.046c04", 1, 9)
        | ("chuangmi.camera.046b02", 1, 7) => ("ai-scene", 1, OBJECT),
        ("chuangmi.camera.046d02", 1, 7) | ("chuangmi.camera.46e01", 1..=2, 7) => (
            "ai-scene",
            1,
            &[
                (1, "object-motion", MOTION),
                (2, "people-motion", PERSON),
                (5, "loud-voice", LOUD),
            ],
        ),
        ("chuangmi.camera.040a02", 1, 7) | ("chuangmi.camera.069a01", 1..=4, 15) => {
            ("ai-scene", 1, BASIC)
        }
        ("chuangmi.camera.055a02" | "chuangmi.camera.055c02", 1..=2, 8) => ("ai-scene", 2, BASIC),
        (
            "chuangmi.camera.039a01"
            | "chuangmi.camera.049a01"
            | "xiaomi.camera.c01a01"
            | "xiaomi.camera.c01a02",
            1..=2,
            8,
        )
        | ("chuangmi.camera.039a04", 1, 8) => (
            "ai-scene",
            2,
            &[
                (1, "event-motion", MOTION),
                (2, "people-motion", PERSON),
                (5, "baby-cry", CRY),
            ],
        ),
        ("chuangmi.camera.051a01", 1, 8) => (
            "ai-scene",
            2,
            &[
                (1, "object-motion", MOTION),
                (2, "people-motion", PERSON),
                (5, "babycry-event", CRY),
                (6, "pet-event", PET),
            ],
        ),
        ("chuangmi.camera.066a01", 1..=4, 22) => (
            "notification-manager",
            6,
            &[
                (1, "people-motion-event", PERSON),
                (8, "baby-cry-event", CRY),
                (10, "loud-sound-event", LOUD),
                (11, "object-motion-event", MOTION),
            ],
        ),
        ("isa.camera.500dh", 1, 6) | ("isa.camera.hlmax", 1..=2, 6) => (
            "other-functions",
            1,
            &[
                (1, "event-motion-dome", "球机画面移动"),
                (2, "event-motion-box", "枪机画面移动"),
                (3, "people-motion-dome", "球机检测到人形"),
                (4, "people-motion-box", "枪机检测到人形"),
                (5, "detected-car-dome", "球机检测到车辆"),
                (6, "detected-car-box", "枪机检测到车辆"),
            ],
        ),
        ("isa.camera.700sa", 1, 6) | ("isa.camera.cw500", 1..=2, 6) => {
            ("other-functions", 1, VEHICLE)
        }
        ("isa.camera.hlc7", 1..=2, 6) | ("isa.camera.hlc9a" | "isa.camera.hlv3c", 1, 6) => (
            "other-functions",
            1,
            &[
                (4, "hl-event-motion", MOTION),
                (5, "hl-people-motion", PERSON),
                (6, "hl-baby-cry", CRY),
            ],
        ),
        ("isa.camera.hlc8", 1..=2, 6) | ("isa.camera.hlc8a" | "isa.camera.panjd1", 1, 6) => {
            ("other-functions", 1, &[(4, "hl-event-motion", MOTION)])
        }
        ("isa.camera.hlc8", 1..=2, 8) | ("isa.camera.hlc8a", 1, 8) => {
            ("intelligent-scene", 2, &[(2, "people-motion", PERSON)])
        }
        ("isa.camera.hlc9a", 1, 13) => ("intelligent-scene", 2, &[(1, "people-motion", PERSON)]),
        ("isa.camera.hlv3c" | "isa.camera.panjd1", 1, 8) => (
            "intelligent-scene",
            2,
            &[(1, "baby-cry", CRY), (2, "people-motion", PERSON)],
        ),
        ("isa.camera.hlzoom", 1, 8) => ("intelligent-scene", 2, VEHICLE),
        ("mxiang.camera.mod11" | "mxiang.camera.mod13", 1..=2, 4) => (
            "camera-control-sub",
            1,
            &[
                (1, "event-motion", MOTION),
                (2, "event-people-motion", PERSON),
            ],
        ),
        ("mxiang.camera.mwc11", 1..=4, 4) => (
            "motion-detection-sub",
            2,
            &[(1, "detection", "红外感应到移动")],
        ),
        ("qcy.camera.c1s", 1, 6) => ("more-set", 1, &[(1, "motion-detected", MOTION)]),
        ("xiaovv.camera.xvcb2", 1, 5) => ("extend", 1, &[(1, "motion-detection", MOTION)]),
        (
            "xiaovv.camera.c1"
            | "xiaovv.camera.p1"
            | "xiaovv.camera.q1"
            | "xiaovv.camera.q2"
            | "xiaovv.camera.xvcb3",
            1..=2,
            7,
        )
        | (
            "xiaovv.camera.c12k"
            | "xiaovv.camera.p12l"
            | "xiaovv.camera.p94mp"
            | "xiaovv.camera.q12"
            | "xiaovv.camera.q24mp"
            | "xiaovv.camera.q2lite"
            | "xiaovv.camera.q8"
            | "xiaovv.camera.svp940",
            1,
            7,
        ) => (
            "hs-extend",
            1,
            &[
                (1, "motion-detection", MOTION),
                (2, "babycry-detection", CRY),
            ],
        ),
        _ => return None,
    })
}

fn unique<'a>(service: &'a Value, field: &str, id: u32) -> Option<&'a Value> {
    let mut matches = list(service, field).iter().filter(|e| iid(e) == Some(id));
    let entry = matches.next()?;
    matches.next().is_none().then_some(entry)
}

// Only explicit same-lens aliases share a selection and cooldown. The first
// route is deterministic (services ordered by IID), with existing IDs preferred.
fn add(
    signals: &mut Vec<Signal>,
    label: &str,
    route: Route,
    suffix: &str,
    alias: Option<(u32, u32)>,
) {
    if let Some((siid, eiid)) = alias {
        if let Some(s) = signals
            .iter_mut()
            .find(|s| s.kind == Kind::Camera && s.siid == siid && s.iid == eiid && s.label == label)
        {
            if s.event_routes.is_empty() {
                s.event_routes.push(Route {
                    siid,
                    eiid,
                    filter: None,
                });
            }
            s.event_routes.push(route);
            return;
        }
    }
    signals.push(Signal {
        id: format!("{}.{}.event{suffix}", route.siid, route.eiid),
        label: label.into(),
        source: "miot-camera-private-event".into(),
        unit: String::new(),
        range: None,
        low: None,
        high: None,
        siid: route.siid,
        iid: route.eiid,
        kind: Kind::Camera,
        readable: false,
        event_iid: None,
        event_routes: vec![route],
    });
}

pub(super) fn extend(
    model: &str,
    typ: &str,
    services: &BTreeMap<u32, &Value>,
    channel: Option<u32>,
    signals: &mut Vec<Signal>,
) {
    let Some((vendor, sku)) = model.split_once(".camera.") else {
        return;
    };
    let tag = format!("{vendor}-{sku}");
    let Some(rev) = typ.strip_prefix(&format!("urn:miot-spec-v2:device:camera:0000A01C:{tag}:"))
    else {
        return;
    };
    let Ok(version) = rev.parse::<u32>() else {
        return;
    };
    if rev != version.to_string() {
        return;
    }
    for (&siid, &service) in services {
        if channel.is_some_and(|c| c != siid) {
            continue;
        }
        if model == "loock.camera.c1k" && (1..=2).contains(&version) && siid == 7 {
            loock(service, version, signals);
            continue;
        }
        let Some((name, code, events)) = profile(model, version, siid) else {
            continue;
        };
        if service["type"] != format!("urn:{vendor}-spec:service:{name}:000078{code:02x}:{tag}:1") {
            continue;
        }
        for &(eiid, slug, label) in events {
            let Some(event) = unique(service, "events", eiid) else {
                continue;
            };
            let code = match slug {
                "hl-event-motion" => 1,
                "hl-people-motion" => 4,
                "hl-baby-cry" => 5,
                _ => eiid,
            };
            let rev = if model == "chuangmi.camera.021e02" && eiid == 2 {
                3
            } else {
                1
            };
            if event["type"]
                != format!("urn:{vendor}-spec:event:{slug}:000050{code:02x}:{tag}:{rev}")
            {
                continue;
            }
            if model == "qcy.camera.c1s" {
                let Some(p) = unique(service, "properties", 12) else {
                    continue;
                };
                if event["arguments"] != serde_json::json!([12])
                    || p["type"] != "urn:qcy-spec:property:motion-detect-time:0000000c:qcy-c1s:1"
                    || p["format"] != "string"
                {
                    continue;
                }
            } else if !event["arguments"].as_array().is_some_and(Vec::is_empty) {
                continue;
            }
            let alias = match (model, siid, eiid) {
                ("chuangmi.camera.066a01", 22, 1) => Some((8, 9)),
                ("chuangmi.camera.066a01", 22, 8) => Some((8, 7)),
                ("chuangmi.camera.066a01", 22, 10) => Some((8, 11)),
                ("chuangmi.camera.066a01", 22, 11) => Some((8, 10)),
                ("isa.camera.cw500", 6, 1) => Some((13, 1)),
                ("chuangmi.camera.ipc022", 9, 1) => Some((8, 1)),
                ("isa.camera.hlc9a", 13, 1) | ("isa.camera.hlv3c", 8, 2) => Some((6, 5)),
                ("isa.camera.hlv3c", 8, 1) => Some((6, 6)),
                _ => None,
            };
            add(
                signals,
                label,
                Route {
                    siid,
                    eiid,
                    filter: None,
                },
                "",
                alias,
            );
        }
    }
}

// Both Loock events multiplex unrelated detections. Use the declared enum,
// not the position of the argument or a shared codebook across revisions.
fn loock(service: &Value, version: u32, signals: &mut Vec<Signal>) {
    if service["type"] != "urn:loock-spec:service:home-help:00007802:loock-c1k:1" {
        return;
    }
    for eiid in 2..=version + 1 {
        let Some(e) = unique(service, "events", eiid) else {
            continue;
        };
        let (piid, prop, variants) = if eiid == 2 {
            if e["type"] != "urn:loock-spec:event:ai-event:00005002:loock-c1k:1"
                || e["arguments"] != serde_json::json!([9])
            {
                continue;
            }
            (
                9,
                "urn:loock-spec:property:motion:00000009:loock-c1k:1",
                &[
                    (1, "Motion", MOTION, ".motion"),
                    (9, "Human", PERSON, ".person"),
                    (7, "Pet", PET, ".pet"),
                    (4, "Stranger", "检测到陌生人脸", ".stranger"),
                    (5, "Knowface", "识别到熟人", ".known"),
                    (6, "Fall", "检测到跌倒", ".fall"),
                ][..],
            )
        } else {
            let Some(time) = unique(service, "properties", 10) else {
                continue;
            };
            if e["type"] != "urn:loock-spec:event:ai-push-event:00005003:loock-c1k:2"
                || e["arguments"] != serde_json::json!([10, 11])
                || time["type"] != "urn:loock-spec:property:event-time:0000000a:loock-c1k:2"
                || time["format"] != "uint32"
            {
                continue;
            }
            (
                11,
                "urn:loock-spec:property:event-type:0000000b:loock-c1k:2",
                &[
                    (0, "ObjectMotion", MOTION, ".motion"),
                    (1, "PeopleMotion", PERSON, ".person"),
                    (3, "Pet", PET, ".pet"),
                    (2, "Face", "检测到人脸", ".face"),
                    (7, "KnownFace", "识别到熟人", ".known"),
                    (6, "HumanFall", "检测到跌倒", ".fall"),
                    (5, "Fire", "检测到烟火", ".fire"),
                ][..],
            )
        };
        let Some(p) = unique(service, "properties", piid) else {
            continue;
        };
        if p["type"] != prop || p["format"] != "uint32" {
            continue;
        }
        for &(code, name, label, suffix) in variants {
            let mut options = list(p, "value-list")
                .iter()
                .filter(|v| v["value"] == code || v["description"] == name);
            if let (Some(v), None) = (options.next(), options.next()) {
                if v["value"] == code && v["description"] == name {
                    add(
                        signals,
                        label,
                        Route {
                            siid: 7,
                            eiid,
                            filter: Some((piid, code)),
                        },
                        suffix,
                        (eiid == 3).then_some((7, 2)),
                    );
                }
            }
        }
    }
}
