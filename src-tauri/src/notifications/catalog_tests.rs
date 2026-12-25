use super::*;
use serde_json::Value;

#[test]
fn lock_exceptions_keep_the_legacy_switch_but_reject_unknown_and_clear_codes() {
    let typ = "urn:miot-spec-v2:device:lock:0000A038:ynsur-m1:1";
    let mut raw = json!({"type":typ,"services":[{
        "iid":2,"type":"urn:miot-spec-v2:service:lock:00007855:ynsur-m1:1",
        "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:abnormal-condition:00000095:ynsur-m1:1","format":"uint8",
            "value-list":[{"value":2,"description":"2"},{"value":10,"description":"10"},{"value":20,"description":"20"}]},
            {"iid":4,"type":"urn:miot-spec-v2:property:current-time:00000098:ynsur-m1:1","format":"uint32"}],
        "events":[{"iid":1007,"type":"urn:miot-spec-v2:event:exception-occurred:00005011:ynsur-m1:1","arguments":[1,4]}]
    }]});
    let events = compile("ynsur.lock.m1", typ, &raw, None);
    let s = signal(&events, "2.1007.event");
    assert_eq!(
        s.kind,
        Kind::Classified(1, [(2, "检测到撬锁或破坏".into())].into())
    );
    assert!(compile("ynsur.lock.other", typ, &raw, None).is_empty());
    let mut newer = raw.clone();
    let next = typ.replace("m1:1", "m1:2");
    newer["type"] = json!(next);
    assert!(compile("ynsur.lock.m1", &next, &newer, None).is_empty());
    raw["services"][0]["events"][0]["arguments"] = json!([99]);
    assert!(compile("ynsur.lock.m1", typ, &raw, None).is_empty());
    raw["services"][0]["events"][0]["arguments"] = json!([]);
    let bare = compile("ynsur.lock.m1", typ, &raw, None);
    assert_eq!(signal(&bare, "2.1007.event").kind, Kind::Event);
}

#[test]
fn y2_private_alerts_require_the_exact_device_service_and_event() {
    let model = "chuangmi.camera.046b02";
    let typ = "urn:miot-spec-v2:device:camera:0000A01C:chuangmi-046b02:1";
    let raw = json!({"type":typ,"services":[{
    "iid":7,"type":"urn:chuangmi-spec:service:ai-scene:00007801:chuangmi-046b02:1",
    "events":[
        {"iid":1,"type":"urn:chuangmi-spec:event:object-motion:00005001:chuangmi-046b02:1","arguments":[]},
        {"iid":2,"type":"urn:chuangmi-spec:event:people-motion:00005002:chuangmi-046b02:1","arguments":[]},
        {"iid":3,"type":"urn:chuangmi-spec:event:ir-on:00005003:chuangmi-046b02:1","arguments":[]},
        {"iid":5,"type":"urn:chuangmi-spec:event:loud-voice:00005005:chuangmi-046b02:1","arguments":[]}
    ]}]});
    let events = compile(model, typ, &raw, Some(7));
    assert_eq!(events.len(), 2);
    assert_eq!(signal(&events, "7.1.event").label, "画面移动");
    assert_eq!(signal(&events, "7.2.event").label, "检测到人形");
    assert!(events.iter().all(|e| e.kind == Kind::Camera && !e.readable));
    assert!(compile(model, typ, &raw, Some(6)).is_empty());
    assert!(compile("chuangmi.camera.046d02", typ, &raw, None).is_empty());
    let mut bad = raw.clone();
    let future = typ.replace("046b02:1", "046b02:2");
    bad["type"] = json!(future);
    assert!(compile(model, &future, &bad, None).is_empty());
    for (ptr, value) in [
        (
            "/services/0/type",
            json!("urn:other-spec:service:ai-scene:00007801:chuangmi-046b02:1"),
        ),
        ("/services/0/iid", json!(8)),
    ] {
        let mut bad = raw.clone();
        *bad.pointer_mut(ptr).unwrap() = value;
        assert!(compile(model, typ, &bad, None).is_empty());
    }
    for (ptr, value) in [
        ("/services/0/events/0/arguments", json!([1])),
        (
            "/services/0/events/0/type",
            json!("urn:chuangmi-spec:event:object-motion:00005009:chuangmi-046b02:1"),
        ),
        ("/services/0/events/2/iid", json!(1)),
    ] {
        let mut bad = raw.clone();
        *bad.pointer_mut(ptr).unwrap() = value;
        assert_eq!(compile(model, typ, &bad, None), [events[1].clone()]);
    }
}

#[test]
fn dual_camera_detections_keep_separate_cooldowns_per_lens() {
    let typ = "urn:miot-spec-v2:device:camera:0000A01C:isa-500dh:1";
    let raw = json!({"type":typ,"services":[{"iid":6,"type":"urn:isa-spec:service:other-functions:00007801:isa-500dh:1",
    "events":[
        {"iid":1,"type":"urn:isa-spec:event:event-motion-dome:00005001:isa-500dh:1","arguments":[]},
        {"iid":2,"type":"urn:isa-spec:event:event-motion-box:00005002:isa-500dh:1","arguments":[]}
    ]}]});
    let events = compile("isa.camera.500dh", typ, &raw, None);
    assert_eq!(events.len(), 2);
    let mut engine = Engine::default();
    for (s, label) in events.iter().zip(["球机画面移动", "枪机画面移动"]) {
        assert_eq!(
            check(&mut engine, s, 10, json!([]), true).as_deref(),
            Some(label)
        );
        assert!(check(&mut engine, s, 500, json!([]), true).is_none());
    }
}

fn spec(model: &str, category: &str, services: Value) -> Vec<Signal> {
    let typ = format!("urn:miot-spec-v2:device:{category}:0000A000:test:1");
    compile(model, &typ, &json!({"type":typ,"services":services}), None)
}
fn signal(events: &[Signal], key: &str) -> Signal {
    events.iter().find(|s| s.id == key).unwrap().clone()
}
fn check(e: &mut Engine, s: &Signal, time: u64, value: Value, instant: bool) -> Option<String> {
    let r = Selection {
        event: s.id.clone(),
        low: s.low,
        ..Default::default()
    };
    let msg = Report {
        time,
        value,
        instant,
        ..Default::default()
    };
    e.check(s.id.clone(), s, &r, &msg, time, 1)
}
fn metric(siid: u32, service: &str, name: &str, piid: u32, property: &str) -> Value {
    let temperature = property.starts_with("temperature:");
    json!({"iid":siid,"type":format!("urn:miot-spec-v2:service:{service}:t:1"),"description":name,
        "properties":[{"iid":piid,"type":format!("urn:miot-spec-v2:property:{property}:t:1"),
        "unit":if temperature{"celsius"}else{"percentage"},"format":"int16",
        "access":["notify"],"value-range":[if temperature{-50}else{0},100,1]}]})
}
#[test]
fn chamber_names_follow_the_spec_and_do_not_rebind_saved_thresholds() {
    let chamber = |id, name| {
        metric(
            id,
            "fridge-chamber:0000781A",
            name,
            1,
            "temperature:00000020",
        )
    };
    let services = json!([
        chamber(3, "Freezing Chamber"),
        chamber(4, "Refrigerating Chamber"),
        chamber(6, "Maternal-infant Chamber"),
        chamber(7, "Change Chamber")
    ]);
    let alerts = spec("test", "fridge", services);
    for (id, label) in [
        ("3.1.limit", "冷冻室温度"),
        ("4.1.limit", "冷藏室温度"),
        ("6.1.limit", "母婴室温度"),
        ("7.1.limit", "变温室温度"),
    ] {
        let s = signal(&alerts, id);
        assert_eq!(s.label, label);
        assert!(Selection {
            event: id.into(),
            high: Some(-15.),
            ..Default::default()
        }
        .validate(&s));
    }
    let typ = "urn:miot-spec-v2:device:fridge:0000A00F:midjd-f01:1";
    let fixture = json!({"type":typ,"services":[chamber(3,""),chamber(4,""),chamber(6,"")]});
    let alerts = compile("midjd.fridge.f01", typ, &fixture, None);
    assert_eq!(signal(&alerts, "3.1.limit").label, "冷藏室温度");
    assert_eq!(signal(&alerts, "4.1.limit").label, "冷冻室温度");
    assert_eq!(signal(&alerts, "6.1.limit").label, "母婴室温度");
    assert!(compile("other", typ, &fixture, None)
        .iter()
        .all(|s| s.label.starts_with("冰箱温区温度")));
}
#[test]
fn consumable_names_reach_both_settings_and_alerts_without_exposing_wire_ids() {
    let brush = |id, name| {
        metric(
            id,
            "brush-cleaner:0000784C",
            name,
            2,
            "brush-life-level:00000085",
        )
    };
    let filter = |id| {
        metric(
            id,
            "filter:0000780B",
            "Filter",
            1,
            "filter-life-level:0000001E",
        )
    };
    let services = json!([
        brush(9, "Main Cleaning Brush"),
        brush(10, "Side Cleaning Brush"),
        filter(11)
    ]);
    let alerts = spec("test", "vacuum", services);
    for (id, label) in [
        ("9.2.limit", "主刷余量"),
        ("10.2.limit", "边刷余量"),
        ("11.1.limit", "滤芯余量"),
    ] {
        let s = signal(&alerts, id);
        assert_eq!(s.label, label);
        let mut e = Engine::default();
        assert_eq!(check(&mut e, &s, 1, json!(40), false), None);
        assert_eq!(
            check(&mut e, &s, 2, json!(15), false),
            Some(format!("{label}低至15%"))
        );
    }
    let mut filters = json!([filter(3), filter(5)]);
    filters[0]["comment"] = json!("复合滤芯");
    filters[1]["comment"] = json!("RO滤芯");
    let alerts = spec("test", "water-purifier", filters);
    assert_eq!(signal(&alerts, "3.1.limit").label, "复合滤芯余量");
    assert_eq!(signal(&alerts, "5.1.limit").label, "RO滤芯余量");
    let mut unknown = json!([filter(10), filter(2)]);
    unknown[0]["comment"] = json!("调试文本 · 10.1");
    let alerts = spec("test", "water-purifier", unknown);
    assert_eq!(signal(&alerts, "2.1.limit").label, "滤芯余量（第 1 项）");
    assert_eq!(signal(&alerts, "10.1.limit").label, "滤芯余量（第 2 项）");
}
#[test]
fn name_duplicate_channels_by_their_actual_location() {
    let zone = |piid, comment| {
        let mut service = metric(
            3,
            "fridge-chamber:0000781A",
            "Change Chamber",
            piid,
            "temperature:00000020",
        );
        service["comment"] = json!("微冰鲜");
        service["properties"][0]["comment"] = json!(comment);
        service
    };
    let mut chamber = zone(1, "微冰室底部温度");
    chamber["properties"]
        .as_array_mut()
        .unwrap()
        .push(zone(2, "微冰室顶部温度")["properties"][0].clone());
    let alerts = spec("test", "fridge", json!([chamber]));
    assert_eq!(signal(&alerts, "3.1.limit").label, "微冰鲜室底部温度");
    assert_eq!(signal(&alerts, "3.2.limit").label, "微冰鲜室顶部温度");

    let camera = |id, note| {
        let mut s = event_service(id, "ai-detection:00007801", &["someone-appeared:00005001"]);
        s["comment"] = json!(note);
        s
    };
    let alerts = spec(
        "test",
        "camera",
        json!([camera(6, "球机-仅双摄适用"), camera(7, "枪机-仅双摄适用")]),
    );
    assert_eq!(signal(&alerts, "6.1.event").label, "球机检测到人形");
    assert_eq!(signal(&alerts, "7.1.event").label, "枪机检测到人形");
}
#[test]
fn quantities_reject_bad_units_and_only_normalize_standard_filter() {
    for (service, prop, unit, expected) in [
        ("mop:000078C2", "mop-life-level:00000175", "percentage", 2.),
        (
            "dust-bag:000078F9",
            "dust-bag-life-level:00000384",
            "percentage",
            2.,
        ),
        (
            "filter:0000780B",
            "filter-life-level:0000001E",
            "percentage",
            2.,
        ),
        (
            "environment:0000780A",
            "hcho-density:000000B0",
            "mg/m3",
            0.01,
        ),
        ("environment:0000780A", "pm10-density:00000035", "μg/m3", 3.),
        ("environment:0000780A", "pm10-density:00000035", "μg/m³", 3.),
        (
            "battery:00007805",
            "battery-level:00000014",
            "percentage",
            2.,
        ),
    ] {
        let filter = service.starts_with("filter:");
        let percent = unit == "percentage";
        let mut fixture = json!([{"iid":18,"type":format!("urn:miot-spec-v2:service:{service}:t:1"),
            "properties":[{"iid":1,"type":format!("urn:miot-spec-v2:property:{prop}:t:1"),
            "unit":unit,"format":if percent{"uint8"}else{"float"},"access":["notify"],
            "value-range":[0, if filter{101}else{100},if percent{1.}else{0.001}]}]}]);
        let run = |f: &Value| spec("test", "vacuum", f.clone());
        let s = signal(&run(&fixture), "18.1.limit");
        assert_eq!(s.range, Some([0., 100.]));
        assert_eq!(s.kind, Kind::Threshold(expected));
        if percent {
            let battery = service.starts_with("battery:");
            assert_eq!(s.low, Some(if battery { 10. } else { 15. }));
            assert!(!Selection {
                event: s.id.clone(),
                low: Some(101.),
                ..Default::default()
            }
            .validate(&s));
            let mut e = Engine::default();
            assert!(check(&mut e, &s, 1, json!(30), false).is_none());
            let alert = check(&mut e, &s, 2, json!(10), false).unwrap();
            if battery {
                assert_eq!(alert, "电量低至10%");
            }
            assert!(check(&mut e, &s, 3, json!(101), false).is_none());
            assert!(check(&mut e, &s, 4, json!(9), false).is_none());
            fixture[0]["properties"][0]["value-range"][1] = json!(101);
            fixture[0]["properties"][0]["format"] = json!(if filter { "uint16" } else { "uint8" });
            assert!(run(&fixture).is_empty());
            fixture[0]["properties"][0]["value-range"][1] = json!(100);
        }
        fixture[0]["properties"][0]["access"] = json!(["read"]);
        assert!(run(&fixture).is_empty());
        fixture[0]["properties"][0]["access"] = json!(["notify"]);
        fixture[0]["properties"][0]["unit"] = Value::Null;
        assert!(run(&fixture).is_empty());
    }
}
fn event_service(iid: u32, svc: &str, events: &[&str]) -> Value {
    let events=events.iter().enumerate().map(|(j,e)|json!({"iid":j+1,"type":format!("urn:miot-spec-v2:event:{e}:t:1"),"arguments":[]})).collect::<Vec<_>>();
    json!({"iid":iid,"type":format!("urn:miot-spec-v2:service:{svc}:t:1"),"events":events})
}
#[test]
fn completion_events_are_scoped_to_the_actual_category() {
    let water = json!([
        event_service(
            2,
            "water-dispenser:00007891",
            &[
                "sterilization-complete-remind:0000506E",
                "low-water-level:0000500A",
                "drink-notify:00005001"
            ]
        ),
        event_service(
            6,
            "water-use-details:000078D8",
            &["water-production-completed:00005066"]
        ),
        event_service(7, "self-check:000078D7", &["self-check-complete:00005079"])
    ]);
    let labels = |model, cat, services| {
        spec(model, cat, services)
            .into_iter()
            .map(|s| s.label)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels("xiaomi.ysj.gxj", "water-dispenser", water.clone()),
        ["杀菌完成", "缺水", "制水完成", "自检完成"]
    );
    assert!(!labels("xiaomi.ysj.cmzb", "water-dispenser", water.clone())
        .contains(&"杀菌完成".to_owned()));
    assert!(spec("test", "camera", water).is_empty());
    let oven = json!([event_service(
        2,
        "oven:00007862",
        &["low-water-level:0000500A", "preheat-complete:0000507A"]
    )]);
    assert_eq!(labels("test", "oven", oven.clone()), ["缺水", "预热完成"]);
    assert!(spec("test", "insect-killer", oven).is_empty());
    let lock = json!([event_service(
        2,
        "lock:00007855",
        &[
            "lock-opened:0000500E",
            "lock-locked:0000500F",
            "back-locking:00005001"
        ]
    )]);
    assert_eq!(labels("test", "lock", lock), ["门已解锁", "门已锁定"]);
    let typ = "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-q1000:2";
    let service = event_service(
        8,
        "water-use-details:000078D8",
        &["water-production-completed:00005066"; 2],
    );
    let q = compile(
        "xiaomi.waterpuri.q1000",
        typ,
        &json!({"type":typ,"services":[service]}),
        None,
    );
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].event_iid, Some(2));
    let mut engine = Engine::default();
    assert!(check(&mut engine, &q[0], 2, Value::Null, true).is_some());
    assert!(check(&mut engine, &q[0], 2, Value::Null, true).is_none());
}
#[test]
fn vacuum_requires_a_verified_fault_argument() {
    let mut v = event_service(2, "vacuum:00007810", &["exception-occurred:00005011"]);
    v["events"][0]["arguments"] = json!([2]);
    v["properties"] = json!([{"iid":2,"type":"urn:miot-spec-v2:property:fault:00000009:t:1",
        "value-list":[{"value":0,"description":"No Error"},{"value":3,"description":"Wheel Trap"},{"value":4,"description":"Unknown"}]}]);
    let s = signal(&spec("test", "vacuum", json!([v])), "2.1.event");
    assert!(s.event());
    let mut e = Engine::default();
    for value in [
        json!([]),
        Value::Null,
        json!([{"piid":1,"value":3}]),
        json!([{"piid":2,"value":0}]),
        json!([{"piid":2,"value":4}]),
        json!([{"piid":2,"value":999}]),
    ] {
        assert!(check(&mut e, &s, 1, value, true).is_none());
    }
    for time in [2, 3] {
        assert_eq!(
            check(&mut e, &s, time, json!([{"piid":2,"value":3}]), true).as_deref(),
            Some("扫地机异常")
        );
    }
    v["properties"][0]["value-list"] = Value::Null;
    v["properties"][0]["value-range"] = json!([0, 3000, 1]);
    assert!(spec("test", "vacuum", json!([v])).is_empty());
}
#[test]
fn occupancy_only_uses_confirmed_states() {
    let names = [
        "No One",
        "Presence Detected",
        "In Movement",
        "Quick Check",
        "Unknown",
        "Disable",
        "Slave Device",
        "Confirm Has One",
        "Minor Motion",
        "Moving",
        "Moving Away",
        "Approaching",
        "Static Motion",
        "Enter In",
        "One",
    ];
    let mut rows = names
        .iter()
        .enumerate()
        .map(|(i, name)| json!({"value":i,"description":name}))
        .collect::<Vec<_>>();
    rows[1]["comment"] = json!("勿用，作废参数");
    rows[2]["comment"] = json!("不启用");
    let fixture = json!([{"iid":2,"type":"urn:miot-spec-v2:service:occupancy-sensor:000078C0:t:1",
        "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:occupancy-status:00000166:t:1","access":["notify"],"format":"uint8","value-list":rows}]}]);
    let s = signal(&spec("test", "occupancy-sensor", fixture), "2.1.yes");
    assert_eq!(
        s.kind,
        Kind::State((8..15).map(|i| json!(i)).collect(), vec![json!(0)])
    );
}
#[test]
fn gas_type_changes_and_reconnect_do_not_inherit_a_baseline() {
    let signals = spec(
        "yuemee.sensor_gas.0605",
        "gas-sensor",
        json!([{"iid":2,"type":"urn:miot-spec-v2:service:gas-sensor:00007837:t:1",
        "properties":[{"iid":3,"type":"urn:miot-spec-v2:property:status:00000007:t:1","access":["notify"],"format":"uint8","value-list":[
          {"value":1,"description":"Device Fault"},{"value":2,"description":"Co Leak Alarm"},{"value":3,"description":"Sensor End Of Life"},
          {"value":4,"description":"Natural Gas Leak Alarm"},{"value":5,"description":"Normal Status"},{"value":6,"description":"Busy"},{"value":7,"description":"Idle"}]}]}]),
    );
    assert_eq!(signals.len(), 2);
    let yes = signal(&signals, "2.3.yes");
    let no = signal(&signals, "2.3.no");
    let mut e = Engine::default();
    for (t, value) in [5, 2, 1, 3, 6, 7, 2, 4, 5, 2, 4, 2].into_iter().enumerate() {
        if t == 10 {
            e.reconnect();
        }
        let a = check(&mut e, &yes, t as u64 + 1, json!(value), false);
        assert_eq!(
            a.as_deref(),
            match t {
                1 | 9 | 11 => Some("一氧化碳泄漏报警"),
                7 => Some("天然气泄漏报警"),
                _ => None,
            }
        );
        assert_eq!(
            check(&mut e, &no, t as u64 + 1, json!(value), false).is_some(),
            t == 8
        );
    }
}

#[test]
fn ordinary_controls_are_not_alerts_even_when_the_device_can_report_them() {
    let mut services = Vec::new();
    for (service, prop) in [
        ("switch", "on"),
        ("light", "on"),
        ("camera-control", "on"),
        ("outlet", "on"),
        ("speaker", "mute"),
        ("television", "sleep-mode"),
        ("ptc-bath-heater", "heating"),
        ("ptc-bath-heater", "ventilation"),
        ("play-control", "playing-state"),
        ("curtain", "current-position"),
    ] {
        let format = if matches!(prop, "playing-state" | "current-position") {
            "uint8"
        } else {
            "bool"
        };
        services.push(json!({"iid":services.len()+1,"type":format!("urn:miot-spec-v2:service:{service}:00007801:t:1"),
            "properties":[{"iid":1,"type":format!("urn:miot-spec-v2:property:{prop}:00000006:t:1"),
            "access":["notify"],"format":format,"value-list":[{"value":1,"description":"Playing"},{"value":2,"description":"Paused"}],
            "unit":"percentage","value-range":[0,100,1]}]}));
    }
    services.extend([
        event_service(
            11,
            "switch-sensor:00007828",
            &[
                "click:00005001",
                "double-click:00005002",
                "long-press:00005003",
            ],
        ),
        event_service(
            12,
            "curtain:00007816",
            &[
                "curtain-manually-opened:00005001",
                "curtain-manually-closed:00005002",
            ],
        ),
        event_service(
            13,
            "router:00007801",
            &["device-connect:00005001", "device-disconnect:00005002"],
        ),
    ]);
    assert!(spec("test", "switch", json!(services)).is_empty());
    services[3]["properties"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "iid":2,"type":"urn:miot-spec-v2:property:electric-power:00000034:t:1",
            "access":["notify"],"format":"float","unit":"watt","value-range":[0,3000,1]
        }));
    services.push(event_service(
        14,
        "ai-detection:00007801",
        &["someone-appeared:00005001"],
    ));
    let alerts = spec("test", "camera", json!(services));
    assert_eq!(alerts.len(), 2);
    assert_eq!(signal(&alerts, "4.2.limit").label, "功率");
    assert_eq!(signal(&alerts, "14.1.event").label, "检测到人形");
}

#[test]
fn private_face_events_need_matching_firmware_and_argument_layout() {
    let model = "chuangmi.camera.051a01";
    let typ = "urn:miot-spec-v2:device:camera:0000A01C:chuangmi-051a01:1";
    let mut raw = json!({"type":typ,"services":[{"iid":8,"type":"urn:chuangmi-spec:service:ai-scene:00007802:chuangmi-051a01:1",
        "properties":[{"iid":1,"format":"string","type":"urn:chuangmi-spec:property:figureid:00000001:chuangmi-051a01:1"}],
        "events":[
            {"iid":7,"type":"urn:chuangmi-spec:event:unkonw-face:00005007:chuangmi-051a01:1","arguments":[]},
            {"iid":8,"type":"urn:chuangmi-spec:event:known-face:00005008:chuangmi-051a01:1","arguments":[1]}]}]});
    let events = compile(model, typ, &raw, None);
    assert_eq!(events.len(), 2);
    assert_eq!(signal(&events, "8.7.alert").label, "检测到陌生人脸");
    assert_eq!(signal(&events, "8.8.alert").label, "识别到熟人");
    assert!(compile(model, typ, &raw, Some(7)).is_empty());
    assert!(compile("chuangmi.camera.046b02", typ, &raw, None).is_empty());
    raw["services"][0]["properties"][0]["format"] = json!("uint32");
    assert_eq!(compile(model, typ, &raw, None).len(), 1);
    let future = typ.replace(":1", ":2");
    raw["type"] = json!(future);
    assert!(compile(model, &future, &raw, None).is_empty());
}

#[test]
fn sound_settings_identity_and_night_mode_do_not_establish_alerts() {
    let svc = json!({"iid":8,"type":"urn:miot-spec-v2:service:ai-detection:000078C8:test:1",
        "properties":[
            {"iid":3,"type":"urn:chuangmi-spec:property:abnormal-snd-dectect:00000003:test:1","format":"string","access":["read","notify","write"]},
            {"iid":4,"type":"urn:miot-spec-v2:property:identity-id:0000019D:test:1","format":"string","access":["notify"]}],
        "events":[
            {"iid":1,"type":"urn:miot-spec-v2:event:someone-appeared:0000504A:test:1","arguments":[4]},
            {"iid":2,"type":"urn:miot-spec-v2:event:abnormal-sound:000050E2:test:1","arguments":[]},
            {"iid":3,"type":"urn:miot-spec-v2:event:louder-sound:0000506D:test:1","arguments":[]},
            {"iid":4,"type":"urn:miot-spec-v2:event:abnormal-sound:00005001:test:1","arguments":[]},
            {"iid":5,"type":"urn:miot-spec-v2:event:night-open:00005002:test:1","arguments":[]}]});
    let events = spec("test", "camera", json!([svc]));
    assert_eq!(events.len(), 3);
    let mut engine = Engine::default();
    for (i, label) in [
        (1, "检测到人形"),
        (2, "检测到异常声音"),
        (3, "检测到较大声响"),
    ] {
        let s = signal(&events, &format!("8.{i}.event"));
        assert_eq!(
            check(
                &mut engine,
                &s,
                100,
                json!([{"piid":4,"value":"private"}]),
                true
            )
            .as_deref(),
            Some(label)
        );
        assert!(check(&mut engine, &s, 101, json!([]), true).is_none());
    }
}

#[test]
fn vacuum_completion_aliases_share_one_short_burst_window() {
    let typ = "urn:miot-spec-v2:device:vacuum:0000A006:xiaomi-d103cn:1";
    let raw = json!({"type":typ,"services":[{"iid":4,"type":"urn:xiaomi-spec:service:vacuum-extend:00007801:xiaomi-d103cn:1",
        "events":[
            {"iid":1,"type":"urn:xiaomi-spec:event:cleanup-completed:00005001:xiaomi-d103cn:1","arguments":[]},
            {"iid":2,"type":"urn:xiaomi-spec:event:finish-withwaternox:00005002:xiaomi-d103cn:1","arguments":[]},
            {"iid":3,"type":"urn:xiaomi-spec:event:finish-clean:00005003:xiaomi-d103cn:1","arguments":[]}]}]});
    let events = compile("xiaomi.vacuum.d103cn", typ, &raw, None);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_routes.len(), 3);
    let mut engine = Engine::default();
    for (time, expected) in [(100, true), (101, false), (201, false), (5100, true)] {
        assert_eq!(
            check(&mut engine, &events[0], time, json!([]), true).is_some(),
            expected
        );
    }
}

#[test]
fn appliance_faults_need_a_normal_code_and_never_arm_from_an_unknown_value() {
    let mut services = json!([{"iid":2,"type":"urn:miot-spec-v2:service:washer:00007834:test:1",
        "properties":[{"iid":3,"type":"urn:miot-spec-v2:property:fault:00000009:test:1","format":"uint8","access":["read","notify"],
        "value-list":[{"value":0,"description":"No Faults"},{"value":1,"description":"Water Draining Malfunction"},
        {"value":2,"description":"Motor Fault"},{"value":3,"description":"Motor Fault"},{"value":4,"description":"E4"}]}]}]);
    let events = spec("test", "washer", services.clone());
    assert_eq!(events.len(), 2);
    let mut engine = Engine::default();
    let s = signal(&events, "2.3.fault.motor");
    assert!(s.readable);
    for (i, v) in [2, 4, 3, 0, 4, 2, 3, 1, 2].into_iter().enumerate() {
        assert_eq!(
            check(&mut engine, &s, 100 + i as u64, json!(v), false).is_some(),
            matches!(i, 5 | 8)
        );
    }
    assert!(spec("test", "camera", services.clone()).is_empty());
    let field = &mut services[0]["properties"][0];
    field["access"] = json!(["write", "notify"]);
    assert!(spec("test", "washer", services.clone()).is_empty());
    services[0]["properties"][0]["access"] = json!(["notify"]);
    services[0]["properties"][0]["value-list"][0]["description"] = json!("Unknown");
    assert!(spec("test", "washer", services.clone()).is_empty());
    services[0]["properties"][0]["value-list"][0] = json!({"value":0,"description":"No Faults"});
    services[0]["properties"][0]["value-list"][1]["value"] = json!(2);
    assert!(spec("test", "washer", services).is_empty());
}

#[test]
fn camera_calls_omit_authorization_hangups_and_routine_activity() {
    let s = spec(
        "fixture",
        "camera",
        json!([
    {"iid":12,"type":"urn:miot-spec-v2:service:key-call:000078CB:test:1","events":[
        {"iid":1,"type":"urn:miot-spec-v2:event:key-call-start:000050BE:test:1","arguments":[]},
        {"iid":2,"type":"urn:miot-spec-v2:event:phone-call-start:000050BF:test:1","arguments":[]},
        {"iid":3,"type":"urn:miot-spec-v2:event:hang-up:000050C0:test:1","arguments":[]},
        {"iid":4,"type":"urn:miot-spec-v2:event:key-call-start:000050BE:test:1","arguments":[8]}]}]),
    );
    assert_eq!(s.len(), 2);
    assert_eq!(signal(&s, "12.2.event").label, "设备电话呼叫");
    let typ = "urn:miot-spec-v2:device:camera:0000A01C:xiaomi-096ac1:1:0000D070";
    let v = json!({"type":typ,"services":[{"iid":18,"type":"urn:xiaomi-spec:service:voip-call:00007801:xiaomi-096ac1:1","events":[
 {"iid":5,"type":"urn:xiaomi-spec:event:video-message:00005005:xiaomi-096ac1:1","arguments":[]},
 {"iid":1,"type":"urn:xiaomi-spec:event:require-permission:00005001:xiaomi-096ac1:1","arguments":[]}]}]});
    let events = compile("xiaomi.camera.096ac1", typ, &v, None);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].label, "收到视频留言");
    assert!(compile("xiaomi.camera.091ac1", typ, &v, None).is_empty());
    assert!(spec(
        "fixture",
        "curtain",
        json!([{"iid":8,"type":"urn:miot-spec-v2:service:ai-detection:000078C8:test:1","events":[
 {"iid":1,"type":"urn:miot-spec-v2:event:someone-appeared:0000504A:test:1","arguments":[]}]}])
    )
    .is_empty());
}

#[test]
fn grouped_properties_preserve_original_switches_and_rearm_only_on_recognized_codes() {
    let events = spec(
        "test",
        "washer",
        json!([{"iid":2,"type":"urn:miot-spec-v2:service:washer:00007834:test:1",
 "properties":[{"iid":3,"type":"urn:miot-spec-v2:property:fault:00000009:test:1","format":"uint8","access":["notify","read"],
 "value-list":[{"value":0,"description":"No Faults"},{"value":1,"description":"Water Draining Malfunction"},{"value":2,"description":"Drying Fan Malfunction"},{"value":3,"description":"Dehydration Fault"},{"value":4,"description":"E4"},{"value":5,"description":"AquaStop"}]}]}]),
    );
    assert_eq!(events.len(), 3);
    assert_eq!(signal(&events, "2.3.fault.drain").label, "排水异常");
    assert_eq!(signal(&events, "2.3.fault.safety").label, "安全异常");
    let work = signal(&events, "2.3.fault.work");
    let mut engine = Engine::default();
    let messages = [0, 2, 4, 2, 3, 1, 2]
        .into_iter()
        .enumerate()
        .filter_map(|(i, code)| check(&mut engine, &work, 100 + i as u64, json!(code), false))
        .collect::<Vec<_>>();
    assert_eq!(messages, ["烘干风机故障", "脱水故障", "烘干风机故障"]);
    engine.reconnect();
    assert_eq!(check(&mut engine, &work, 110, json!(2), false), None);
}

#[test]
fn refrigerator_allows_only_verified_rising_bits() {
    let typ = "urn:miot-spec-v2:device:fridge:0000A00F:midjd-f01:1";
    let v = json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:fridge:00007819:midjd-f01:1",
 "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:fault:00000009:midjd-f01:1","format":"uint16","access":["read","notify"],"value-range":[0,65535,1]}]}]});
    let events = compile("midjd.fridge.f01", typ, &v, None);
    let mut engine = Engine::default();
    let got = [0, 3, 2, 32768, 2, 6]
        .into_iter()
        .enumerate()
        .filter_map(|(i, code)| check(&mut engine, &events[0], 100 + i as u64, json!(code), false))
        .collect::<Vec<_>>();
    assert_eq!(got, ["通信故障、冷藏室传感器故障", "冷冻室传感器故障"]);
    assert!(compile("other.fridge.f01", typ, &v, None).is_empty());
}

#[test]
fn part_expiry_pairs_a_crossing_but_not_another_stage() {
    let typ = "urn:miot-spec-v2:device:vacuum:0000A006:dreame-r2104:1";
    let v = json!({"type":typ,"services":[{"iid":9,"type":"urn:miot-spec-v2:service:brush-cleaner:0000784C:dreame-r2104:1",
 "events":[{"iid":1,"type":"urn:miot-spec-v2:event:exception-occurred:00005011:dreame-r2104:1","arguments":[]},{"iid":2,"type":"urn:miot-spec-v2:event:exception-occurred:00005011:dreame-r2104:1","arguments":[]}]}]});
    let events = compile("dreame.vacuum.r2104", typ, &v, None);
    let mut engine = Engine::default();
    let mut percent = signal(&events, "9.1.alert");
    percent.id = "9.2.limit".into();
    percent.kind = Kind::Threshold(2.);
    percent.low = Some(15.);
    percent.range = Some([0., 100.]);
    percent.unit = "%".into();
    percent.label = "主刷余量".into();
    assert!(check(&mut engine, &percent, 1, json!(20), false).is_none());
    assert!(check(&mut engine, &percent, 2, json!(15), false).is_some());
    assert!(check(
        &mut engine,
        &signal(&events, "9.1.alert"),
        3,
        json!([]),
        true
    )
    .is_none());
    assert_eq!(
        check(
            &mut engine,
            &signal(&events, "9.2.alert"),
            4,
            json!([]),
            true
        )
        .as_deref(),
        Some("主刷已到期")
    );
}

#[test]
fn food_out_event_does_not_treat_errors_or_updates_as_success() {
    let s = spec(
        "xiaomi.feeder.iv2002",
        "pet-feeder",
        json!([{"iid":2,"type":"urn:miot-spec-v2:service:pet-feeder:00007847:test:1",
 "properties":[{"iid":13,"type":"urn:miot-spec-v2:property:status:00000007:test:1","format":"uint8","value-list":[
 {"value":0,"description":"Success"},{"value":1,"description":"Stuck Food"},{"value":3,"description":"Updating"}]}],
 "events":[{"iid":1,"type":"urn:miot-spec-v2:event:food-out-complete:00005082:test:1","arguments":[13]}]}]),
    );
    let mut engine = Engine::default();
    for (code, text) in [
        (0, Some("出粮完成")),
        (1, Some("出粮卡住")),
        (3, None),
        (99, None),
    ] {
        let got = s
            .iter()
            .filter_map(|a| {
                check(
                    &mut engine,
                    a,
                    100 + code,
                    json!([{"piid":13,"value":code}]),
                    true,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(got, text.into_iter().collect::<Vec<_>>());
    }
    for v in &s {
        assert!(check(&mut engine, v, 210, json!([]), true).is_none());
    }
}
