use super::*;
use crate::home_scenes::usage::tests::{current, device, home, mock, specs};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[test]
fn only_main() {
    require_main("main").unwrap();
    for name in ["widget-host-1", "camera-mini-1", "monitor-1", "main-1", ""] {
        assert!(require_main(name).is_err());
    }
}

fn fixture() -> Value {
    let services=[12,13].map(|i|json!({"iid":i,"description":if i==12 {"RO Filter Service"} else {"PP Filter Service"},
    "comment":if i==12 {"RO滤芯"}else{"复合滤芯"},"type":"urn:miot-spec-v2:service:filter:1",
    "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:filter-life-level:1","format":"uint8","access":["read","notify"],"unit":"percentage","value-range":[0,101,1]}]}));
    json!({"type":"urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-c1200:1:0000D05A",
    "services":services})
}

#[tokio::test]
async fn current_house_only_and_unambiguous_filters() {
    let raw = fixture();
    let repo = specs(raw.clone()).await;
    let d = device("xiaomi.waterpuri.c1200", raw["type"].as_str().unwrap());
    let mut shared = d.clone();
    shared.did = "shared".into();
    shared.room_id = crate::models::SHARED_DEVICES_ROOM_ID.into();
    let mut h = home();
    h.shared = true;
    let cloud = mock(|path, data| match path {
        PATH => {
            assert_eq!(
                data,
                json!({"home_id":42,"owner_id":123,"filter_ignore":true})
            );
            Ok(json!({"items":[{"consumes_data":[
                {"did":"secret-device","model":"xiaomi.waterpuri.c1200","name":"canary","room_id":"wrong","details":[
                    {"id":1,"description":"复合滤芯","value":"0","state":4,"update_time":epoch_secs(),"extra_url":"canary"},
                    {"id":2,"description":"RO滤芯","value":"101","prop":"canary","state":2}]},
                {"did":"shared","model":"xiaomi.waterpuri.c1200","details":[{"id":3,"description":"主刷","value":"42"}]},
                {"did":"other","model":"xiaomi.waterpuri.c1200","details":[{"id":1,"description":"尘袋","value":"42"}]}
            ]}]}))
        }
        "/miotspec/prop/get" => {
            assert_eq!(
                data,
                json!({"datasource":3,"params":[{"did":"secret-device","siid":12,"piid":1}]})
            );
            Ok(
                json!([{"did":"wrong","siid":12,"piid":1,"code":0,"value":82},
        {"did":"secret-device","siid":12,"piid":1,"code":0,"value":15,"updateTime":1700000000000_u64}]),
            )
        }
        _ => panic!("unexpected path"),
    });
    let panels = Panels::new();
    let r = load(
        &cloud,
        &h,
        4,
        &[d.clone(), d, shared.clone()],
        &repo,
        &panels,
        current,
    )
    .await
    .unwrap();
    assert_eq!(r.items.len(), 2);
    assert_eq!(r.items[0].kind, Kind::Ro);
    let cached = r.items[0].reading.unwrap();
    assert_eq!(cached.value, Some(15.));
    assert_eq!(cached.updated_at, Some(1_700_000_000));
    assert_eq!(r.items[1].reading.unwrap().status, Some(Status::Empty));
    assert_eq!(r.items[1].reading.unwrap().value, Some(0.));
    assert!(!serde_json::to_string(&r).unwrap().contains("canary"));
    let never = mock(|_, _| panic!("virtual or individually shared"));
    for household in [Home::shared_devices(), home()] {
        assert!(load(
            &never,
            &household,
            4,
            std::slice::from_ref(&shared),
            &repo,
            &panels,
            current
        )
        .await
        .unwrap()
        .items
        .is_empty());
    }
}

#[tokio::test]
async fn cached_chunks_and_stale_or_denied_batches() {
    let raw = fixture();
    let repo = specs(raw.clone()).await;
    let devices: Vec<_> = (0..47)
        .map(|i| {
            let mut d = device("xiaomi.waterpuri.c1200", raw["type"].as_str().unwrap());
            d.did = i.to_string();
            d
        })
        .collect();
    for error in [
        "",
        "permissionDenied",
        "authExpired",
        "rateLimited",
        "clientWithdrawn",
    ] {
        let requests = Arc::new(AtomicUsize::new(0));
        let n = requests.clone();
        let cloud = mock(move |path, data| {
            if path == PATH {
                return Ok(json!({"items":[]}));
            }
            assert_eq!(path, "/miotspec/prop/get");
            assert_eq!(data["datasource"], 3);
            let index = n.fetch_add(1, Ordering::SeqCst);
            assert_eq!(
                data["params"].as_array().unwrap().len(),
                if index == 0 { 90 } else { 4 }
            );
            if !error.is_empty() {
                return Err(AppError::new(error, "test", false));
            }
            Ok(json!([]))
        });
        let result = load(&cloud, &home(), 2, &devices, &repo, &Panels::new(), current).await;
        if error.is_empty() {
            let r = result.unwrap();
            assert_eq!(r.items.len(), 94);
            assert!(r.items.iter().all(|i| i.reading.is_none()));
            assert_eq!(requests.load(Ordering::SeqCst), 2);
        } else {
            assert_eq!(result.err().unwrap().kind, error);
            assert_eq!(requests.load(Ordering::SeqCst), 1);
        }
    }
    let calls = AtomicUsize::new(0);
    let stale = mock(|path, _| {
        assert_eq!(path, PATH);
        Ok(json!({"items":[]}))
    });
    assert!(
        load(&stale, &home(), 2, &devices, &repo, &Panels::new(), || {
            std::future::ready(if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(())
            } else {
                Err(AppError::stale())
            })
        })
        .await
        .is_err()
    );
    let denied = mock(|path, _| {
        assert_eq!(path, PATH);
        Err(AppError::auth())
    });
    assert_eq!(
        load(
            &denied,
            &home(),
            2,
            &devices,
            &repo,
            &Panels::new(),
            current
        )
        .await
        .err()
        .unwrap()
        .kind,
        "authExpired"
    );
    let never = mock(|_, _| panic!("no virtual home reads"));
    assert!(load(
        &never,
        &Home::shared_devices(),
        2,
        &devices,
        &repo,
        &Panels::new(),
        current
    )
    .await
    .unwrap()
    .items
    .is_empty());
}

fn property(iid: u32, name: &str, unit: &str) -> Value {
    json!({"iid":iid,"format":"uint8","type":format!("urn:miot-spec-v2:property:{name}:1"),"access":["read"],"unit":unit,"value-range":[0,100,1]})
}
fn service(iid: u32, name: &str, description: &str, properties: Vec<Value>) -> Value {
    json!({"iid":iid,"type":format!("urn:miot-spec-v2:service:{name}:1"),"description":description,"properties":properties})
}
#[test]
fn physical_slots_enums_and_previous_readings() {
    let typ = "urn:miot-spec-v2:device:vacuum:0000A006:xiaomi-d102gl:1";
    let d = device("xiaomi.vacuum.d102gl", typ);
    let raw = json!({"type":typ,"services":[
       service(3,"battery","Battery",vec![property(1,"battery-level","percentage")]),
       service(12,"brush-cleaner","Main Cleaning Brush",vec![property(1,"brush-life-level","percentage"),property(2,"brush-left-time","hours")]),
       service(13,"brush-cleaner","Side Cleaning Brush",vec![property(1,"brush-life-level","percentage")]),
       service(14,"filter","Filter",vec![property(1,"filter-left-time","days")])
    ]});
    let mut panel = spec::parse_panel(&d, &raw).unwrap();
    spec::apply_reads(
        &mut panel,
        &[
            json!({"did":d.did,"siid":12,"piid":1,"code":0,"value":8}),
            json!({"did":d.did,"siid":13,"piid":1,"code":0,"value":101}),
            json!({"did":d.did,"siid":14,"piid":1,"code":0,"value":0}),
        ],
    );
    let slots = compile(&d, &panel, Some(&raw), Some(1700000000));
    assert_eq!(
        slots.iter().map(|s| s.kind).collect::<Vec<_>>(),
        [Kind::MainBrush, Kind::SideBrush, Kind::Filter]
    );
    assert_eq!(slots[0].reading.unwrap().source, Source::Previous);
    assert_eq!(slots[0].fields.len(), 2);
    assert!(slots[1].reading.is_none());
    assert_eq!(slots[2].reading.unwrap().unit, Unit::Days);
    assert_eq!(slots[2].reading.unwrap().value, Some(0.));
    let mut other = d.clone();
    other.model = "roborock.vacuum.fixture".into();
    panel.model = other.model.clone();
    assert!(compile(&other, &panel, Some(&raw), None).is_empty());

    for low in [0, 1] {
        let typ = "urn:miot-spec-v2:device:smoke-sensor:0000A023:xiaomi-yg2:1:0000D020";
        let d = device("xiaomi.sensor_smoke.yg2", typ);
        let state = json!({"iid":1132,"type":"urn:miot-spec-v2:property:battery-state:1","format":"uint8","access":["read"],
      "value-list":[{"value":low,"description":"Low"},{"value":1-low,"description":"Fully"}]});
        let mut service = service(6, "single-use-battery", "", vec![state]);
        service["comment"] = json!("干电池/纽扣电池");
        let raw = json!({"type":typ,"services":[service]});
        let mut panel = spec::parse_panel(&d, &raw).unwrap();
        spec::apply_reads(
            &mut panel,
            &[json!({"did":d.did,"siid":6,"piid":1132,"code":0,"value":low})],
        );
        let r = compile(&d, &panel, Some(&raw), None)[0].reading.unwrap();
        assert_eq!(r.status, Some(Status::Low));
        assert!(r.value.is_none());
    }
}

#[test]
fn battery_conflicts_and_mirrored_cleaner_services() {
    let t = "urn:miot-spec-v2:device:remote-control:0000A021:test-switch:1";
    let d = device("test.remote.switch", t);
    let mut raw = json!({"type":t,"services":[service(4,"single-use-battery","Single Use Battery",vec![property(1003,"battery-level","percentage")])]});
    let panel = spec::parse_panel(&d, &raw).unwrap();
    raw["services"][0]["comment"] = json!("充电电池");
    assert!(compile(&d, &panel, Some(&raw), None).is_empty());
    raw["services"][0]["comment"] = json!("干电池/纽扣电池");
    assert_eq!(compile(&d, &panel, Some(&raw), None)[0].kind, Kind::Battery);
    let t = "urn:miot-spec-v2:device:vacuum:0000A006:test-cleaner:1";
    let d = device("test.vacuum.cleaner", t);
    let mut vendor = property(10, "main-brush-life", "percentage");
    vendor["comment"] = json!("主刷剩余寿命百分比");
    let mut raw = json!({"type":t,"services":[service(7,"sweep","Sweep",vec![vendor]),service(16,"brush-cleaner","Main Brush",vec![property(2,"brush-life-level","percentage")])]});
    for _ in 0..2 {
        let panel = spec::parse_panel(&d, &raw).unwrap();
        let slots = compile(&d, &panel, Some(&raw), None);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].fields[0].0.siid, 16);
        raw["services"].as_array_mut().unwrap().reverse();
    }
}

#[test]
fn only_use_verified_duration_corrections() {
    let typ = "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-s1200g:1:0000D05A";
    let d = device("xiaomi.waterpuri.s1200g", typ);
    let mut duration = property(2, "filter-left-time", "hours");
    duration["format"] = json!("uint16");
    let mut missing = duration.clone();
    missing.as_object_mut().unwrap().remove("unit");
    let raw = json!({"type":typ,"services":[
        service(3,"filter","Filter",vec![missing.clone()]),
        service(5,"filter","Filter",vec![duration]),
        service(8,"filter","Filter",vec![missing])
    ]});
    let panel = spec::parse_panel(&d, &raw).unwrap();
    let slots = compile(&d, &panel, Some(&raw), None);
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].fields[0].0.siid, 3);
    assert_eq!(slots[0].fields[0].1, Unit::Days);
}

#[test]
fn household_status_does_not_assign_ambiguous_values_or_create_battery_support() {
    let mut slots: Vec<_> = [Kind::Ro, Kind::Composite]
        .into_iter()
        .map(|kind| Slot {
            kind,
            fields: vec![],
            reading: None,
            percent_gate: None,
            hide_unread: false,
        })
        .collect();
    let reported = Reading {
        value: Some(5.),
        unit: Unit::Percent,
        status: Some(Status::Enough),
        source: Source::Reported,
        updated_at: Some(1700000000),
    };
    apply_household(
        &mut slots,
        &[
            (Kind::Filter, Some(reported)),
            (Kind::Battery, Some(reported)),
        ],
        false,
    );
    assert_eq!(slots.len(), 2);
    assert!(slots.iter().all(|s| s.reading.is_none()));
    apply_household(&mut slots, &[(Kind::Ro, Some(reported))], false);
    assert_eq!(slots[0].reading.unwrap().status, Some(Status::Enough));
    assert!(slots[1].reading.is_none());
}

#[test]
fn level_codes_are_model_specific_and_contradictions_are_skipped() {
    let typ = "urn:miot-spec-v2:device:dishwasher:0000A034:test-wash:1";
    let d = device("test.dishwasher.wash", typ);
    for (low, normal) in [(0, 1), (1, 0), (1, 2)] {
        let mut raw = json!({"type":typ,"services":[service(7,"rinse-management","Rinse Management",vec![
            json!({"iid":1,"format":"uint8","access":["read"],"type":"urn:miot-spec-v2:property:rinse-left-level:1",
            "value-list":[{"value":normal,"description":"Normal"},{"value":low,"description":"Lack"}]})
        ])]});
        let panel = spec::parse_panel(&d, &raw).unwrap();
        let slots = compile(&d, &panel, Some(&raw), None);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].kind, Kind::Rinse);
        let (p, u) = &slots[0].fields[0];
        assert_eq!(*u, Unit::State);
        for (v, status) in [(low, Status::Low), (normal, Status::Enough)] {
            let r = bindings::reading(p, *u, &json!(v), Source::Reported, None).unwrap();
            assert_eq!(r.value, None);
            assert_eq!(r.status, Some(status));
        }
        assert!(bindings::reading(p, *u, &json!(99), Source::Reported, None).is_none());
        raw["services"][0]["properties"][0]["value-list"][0]["comment"] = json!("不足");
        assert!(compile(&d, &panel, Some(&raw), None).is_empty());
    }
}

#[test]
fn new_slots_do_not_fake_percentages_or_count_rechargeable_devices() {
    let typ = "urn:miot-spec-v2:device:temperature-humidity-sensor:0000A00A:cgllc-dk2:1";
    let d = device("cgllc.sensor_ht.dk2", typ);
    let raw = json!({"type":typ,"services":[service(2,"temperature-humidity-sensor","Sensor",vec![property(3,"battery-level","percentage")])]});
    let panel = spec::parse_panel(&d, &raw).unwrap();
    assert_eq!(compile(&d, &panel, Some(&raw), None)[0].kind, Kind::Battery);
    let other = device("other.sensor_ht.dk2", typ);
    let panel = spec::parse_panel(&other, &raw).unwrap();
    assert!(compile(&other, &panel, Some(&raw), None).is_empty());
    let typ = "urn:miot-spec-v2:device:vacuum:0000A006:test-vac:1";
    let d = device("test.vacuum.vac", typ);
    let raw = json!({"type":typ,"services":[
        service(5,"silver-ion","Silver Ion",vec![property(1,"silverion-life-level","percentage"),property(2,"silverion-life-time","days")]),
        service(6,"sterilizer-module","Sterilizer",vec![property(1,"sterilizer-module-left-time","hours")])
    ]});
    let panel = spec::parse_panel(&d, &raw).unwrap();
    let slots = compile(&d, &panel, Some(&raw), None);
    assert_eq!(slots.len(), 2);
    assert_eq!(slots[0].fields[1].1, Unit::Days);
    assert_eq!(slots[1].fields[0].1, Unit::Hours);
}

#[tokio::test]
async fn stale_household_reading_gets_cache_only_refresh() {
    let raw = fixture();
    let d = device("xiaomi.waterpuri.c1200", raw["type"].as_str().unwrap());
    let repo = specs(raw).await;
    let cloud = mock(|path, body| match path {
        PATH => Ok(
            json!({"items":[{"consumes_data":[{"model":"xiaomi.waterpuri.c1200","did":"secret-device","details":[
                {"id":1,"description":"复合滤芯","value":"80","state":1,"update_time":1600000000}
            ]}]}]}),
        ),
        "/miotspec/prop/get" => {
            assert_eq!(body["datasource"], 3);
            assert_eq!(body["params"].as_array().unwrap().len(), 2);
            Ok(
                json!([{"did":"secret-device","siid":13,"piid":1,"code":0,"value":0,"updateTime":1700000000000_u64}]),
            )
        }
        _ => panic!("unexpected call"),
    });
    let report = load(&cloud, &home(), 1, &[d], &repo, &Panels::new(), current)
        .await
        .unwrap();
    let r = report.items[1].reading.unwrap();
    assert_eq!(r.value, Some(0.));
    assert_eq!(r.status, None);
}

#[test]
fn pairs_multi_filter_hours_by_name_and_skips_ambiguous_fallbacks() {
    let typ = "urn:miot-spec-v2:device:air-purifier:0000A007:test-air:1";
    let d = device("test.airp.air", typ);
    let fields = [
        (1, "自洁滤芯剩余寿命"),
        (2, "耐久滤芯剩余寿命"),
        (3, "耐久滤芯剩余时间"),
        (4, "自洁滤芯剩余时间"),
    ]
    .map(|(id, label)| {
        let mut p = if id < 3 {
            property(id, "filter-life-level", "percentage")
        } else {
            property(id, "filter-left-time", "hour")
        };
        p["comment"] = json!(label);
        p
    });
    let mut raw = json!({"type":typ,"services":[service(3,"filter","Filter",fields.to_vec())]});
    let panel = spec::parse_panel(&d, &raw).unwrap();
    let slots = compile(&d, &panel, Some(&raw), None);
    assert_eq!(slots.len(), 2);
    assert_eq!(slots[0].fields[1].0.piid, 4);
    assert_eq!(slots[1].fields[1].0.piid, 3);
    raw["services"][0]["properties"][3]["comment"] = json!("耐久滤芯剩余时间");
    assert!(compile(&d, &panel, Some(&raw), None)
        .iter()
        .all(|s| s.fields.len() == 1));
}

#[test]
fn dishwasher_salt_and_special_detergent_report_state_without_percentages() {
    for (cat, service_name, name, kind) in [
        (
            "dishwasher",
            "water-softener-management",
            "water-softener-left-level",
            Kind::DishSalt,
        ),
        (
            "washer",
            "specialized-detergent-management",
            "specialized-detergent-left-level",
            Kind::SpecialDetergent,
        ),
    ] {
        let typ = format!("urn:miot-spec-v2:device:{cat}:0000A034:test-wash:1");
        let d = device("test.appliance.wash", &typ);
        let raw = json!({"type":typ,"services":[service(5,service_name,"",vec![
            json!({"iid":1,"format":"uint8","access":["read"],"type":format!("urn:miot-spec-v2:property:{name}:1"),
            "value-list":[{"value":1,"description":"Low","comment":"不足"},{"value":0,"description":"Normal","comment":"充足"}]})
        ])]});
        let panel = spec::parse_panel(&d, &raw).unwrap();
        let mut slots = compile(&d, &panel, Some(&raw), None);
        assert_eq!(slots[0].kind, kind);
        assert_eq!(slots[0].fields[0].1, Unit::State);
        let r = Reading {
            value: Some(1.),
            unit: Unit::Percent,
            status: Some(Status::Low),
            source: Source::Reported,
            updated_at: None,
        };
        apply_household(&mut slots, &[(kind, Some(r))], false);
        let result = slots[0].reading.unwrap();
        assert_eq!(result.status, Some(Status::Low));
        assert_eq!(result.value, None);
        assert_eq!(result.unit, Unit::State);
    }
}

#[test]
fn distinguishes_disposable_and_rechargeable_battery_devices() {
    // 1. Standard disposable sensors & safe-box using ordinary `battery` service
    for (model, cat) in [
        ("lumi.sensor_smoke.mcn02", "smoke-sensor"),
        ("xiaomi.sensor_occupy.03", "occupancy-sensor"),
        ("isa.magnet.dw2hl", "magnet-sensor"),
        ("xiaomi.sensor_ht.mini", "temperature-humidity-sensor"),
        ("lcrmcr.safe.46mn", "safe-box"),
        ("lumi.remote.mcn001", "remote-control"),
    ] {
        let typ = format!("urn:miot-spec-v2:device:{cat}:0000A001:test-dev:1");
        let d = device(model, &typ);
        let mut bat = service(3, "battery", "Battery", vec![property(1003, "battery-level", "percentage")]);
        bat["comment"] = json!("电池");
        let raw = json!({"type":typ,"services":[bat]});
        let panel = spec::parse_panel(&d, &raw).unwrap();
        let slots = compile(&d, &panel, Some(&raw), None);
        assert_eq!(slots.len(), 1, "{model} should be admitted as disposable battery");
        assert_eq!(slots[0].kind, Kind::Battery);
        // Without the raw spec, comment verification cannot run so it must stay conservative.
        assert!(compile(&d, &panel, None, None).is_empty(), "{model} requires raw spec");
    }

    // 2. Rechargeable variants inside disposable categories must be rejected
    let charging = json!({"iid":2,"format":"uint8","type":"urn:miot-spec-v2:property:charging-state:1","access":["read"],"value-list":[{"value":1,"description":"Charging"}]});
    let motion_typ = "urn:miot-spec-v2:device:motion-sensor:0000A014:yeelink-ymt02:1";
    let motion = device("yeelink.motion.ymt02", motion_typ);
    let motion_raw = json!({"type":motion_typ,"services":[service(3,"battery","Battery",vec![property(1,"battery-level","percentage"),charging.clone()])]});
    let motion_panel = spec::parse_panel(&motion, &motion_raw).unwrap();
    assert!(compile(&motion, &motion_panel, Some(&motion_raw), None).is_empty());
    assert!(!bindings::allows_cloud_battery(&motion, &motion_panel, Some(&motion_raw)));

    let occ_typ = "urn:miot-spec-v2:device:occupancy-sensor:0000A0BF:hly-m04lb:1";
    let occ = device("hly.sensor_occupy.m04lb", occ_typ);
    let mut occ_svc = service(4, "battery", "Battery", vec![property(1, "battery-level", "percentage")]);
    occ_svc["comment"] = json!("充电电池");
    let occ_raw = json!({"type":occ_typ,"services":[occ_svc]});
    let occ_panel = spec::parse_panel(&occ, &occ_raw).unwrap();
    assert!(compile(&occ, &occ_panel, Some(&occ_raw), None).is_empty());
    assert!(!bindings::allows_cloud_battery(&occ, &occ_panel, Some(&occ_raw)));

    let solar_typ = "urn:miot-spec-v2:device:temperature-humidity-sensor:0000A00A:trony-lvws01:1";
    let solar = device("trony.sensor_ht.lvws01", solar_typ);
    let solar_raw = json!({"type":solar_typ,"services":[service(3,"battery","Battery",vec![property(1,"battery-level","percentage")])]});
    let solar_panel = spec::parse_panel(&solar, &solar_raw).unwrap();
    assert!(compile(&solar, &solar_panel, Some(&solar_raw), None).is_empty());
    assert!(!bindings::allows_cloud_battery(&solar, &solar_panel, Some(&solar_raw)));

    // 3. Rechargeable categories (video doorbell, curtain) rejected even without charging-state
    for (model, cat) in [
        ("madv.cateye.mi3iot", "video-doorbell"),
        ("lumi.curtain.hagl04", "curtain"),
    ] {
        let typ = format!("urn:miot-spec-v2:device:{cat}:0000A001:test-dev:1");
        let d = device(model, &typ);
        let raw = json!({"type":typ,"services":[service(3,"battery","Battery",vec![property(1,"battery-level","percentage")])]});
        let panel = spec::parse_panel(&d, &raw).unwrap();
        assert!(compile(&d, &panel, Some(&raw), None).is_empty(), "{model} must be rejected");
        assert!(!bindings::allows_cloud_battery(&d, &panel, Some(&raw)));
    }

    // 4. Smart locks: keep only verified dry-battery banks, exclude lithium/camera/ambiguous video locks
    let dual_typ = "urn:miot-spec-v2:device:lock:0000A038:xiaomi-s20pro:2";
    let dual = device("xiaomi.lock.s20pro", dual_typ);
    let mut dry_bank = service(4, "battery", "Battery", vec![property(1003, "battery-level", "percentage")]);
    dry_bank["comment"] = json!("电池");
    let mut li_bank = service(9, "battery", "Lithium Battery", vec![property(1, "battery-level", "percentage")]);
    li_bank["comment"] = json!("锂电池");
    let dual_raw = json!({"type":dual_typ,"services":[dry_bank.clone(), li_bank.clone(), service(6, "video-doorbell", "Video Doorbell", vec![])]});
    let dual_panel = spec::parse_panel(&dual, &dual_raw).unwrap();
    let dual_slots = compile(&dual, &dual_panel, Some(&dual_raw), None);
    assert_eq!(dual_slots.len(), 1);
    assert_eq!(dual_slots[0].fields[0].0.siid, 4);

    let single_vid_typ = "urn:miot-spec-v2:device:lock:0000A038:zjhdgm-m2:1";
    let single_vid = device("zjhdgm.lock.m2", single_vid_typ);
    let single_vid_raw = json!({"type":single_vid_typ,"services":[dry_bank.clone(), service(12, "video-doorbell", "Video Doorbell", vec![])]});
    let single_vid_panel = spec::parse_panel(&single_vid, &single_vid_raw).unwrap();
    assert!(compile(&single_vid, &single_vid_panel, Some(&single_vid_raw), None).is_empty());
    assert!(!bindings::allows_cloud_battery(&single_vid, &single_vid_panel, Some(&single_vid_raw)));

    let dry_only_typ = "urn:miot-spec-v2:device:lock:0000A038:lumi-mcn002:1";
    let dry_only = device("lumi.lock.mcn002", dry_only_typ);
    let dry_only_raw = json!({"type":dry_only_typ,"services":[dry_bank]});
    let dry_only_panel = spec::parse_panel(&dry_only, &dry_only_raw).unwrap();
    assert_eq!(compile(&dry_only, &dry_only_panel, Some(&dry_only_raw), None).len(), 1);
}

#[test]
fn cloud_only_battery_slots_open_only_for_verified_disposable_sensors() {
    let reported = Reading {
        value: Some(85.),
        unit: Unit::Percent,
        status: Some(Status::Enough),
        source: Source::Reported,
        updated_at: Some(1700000000),
    };
    // Legacy magnet sensor without a MIoT battery service can use cloud consumable battery
    let mag_typ = "urn:miot-spec-v2:device:magnet-sensor:0000A016:lumi-aq2:1";
    let mag = device("lumi.magnet.aq2", mag_typ);
    let mag_raw = json!({"type":mag_typ,"services":[service(2,"magnet-sensor","Magnet Sensor",vec![])]});
    let mag_panel = spec::parse_panel(&mag, &mag_raw).unwrap();
    let allow = bindings::allows_cloud_battery(&mag, &mag_panel, Some(&mag_raw));
    assert!(allow);
    let mut slots = compile(&mag, &mag_panel, Some(&mag_raw), None);
    assert!(slots.is_empty());
    apply_household(&mut slots, &[(Kind::Battery, Some(reported))], allow);
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].kind, Kind::Battery);
    assert_eq!(slots[0].reading.unwrap().value, Some(85.));

    // Event-only motion sensor (battery service without readable battery-level) also allowed
    let mot_typ = "urn:miot-spec-v2:device:motion-sensor:0000A014:line-tr1:1";
    let mot = device("line.motion.tr1", mot_typ);
    let mot_raw = json!({"type":mot_typ,"services":[service(3,"battery","Battery",vec![])]});
    let mot_panel = spec::parse_panel(&mot, &mot_raw).unwrap();
    assert!(bindings::allows_cloud_battery(&mot, &mot_panel, Some(&mot_raw)));

    // Mains-powered occupancy radar without battery service must NOT accept cloud battery
    let wired_typ = "urn:miot-spec-v2:device:occupancy-sensor:0000A0BF:linp-hb01:1";
    let wired = device("linp.sensor_occupy.hb01", wired_typ);
    let wired_raw = json!({"type":wired_typ,"services":[service(2,"occupancy-sensor","Occupancy Sensor",vec![])]});
    let wired_panel = spec::parse_panel(&wired, &wired_raw).unwrap();
    assert!(!bindings::allows_cloud_battery(&wired, &wired_panel, Some(&wired_raw)));
}

#[tokio::test]
async fn lx32_verifies_antifake_from_cache_and_ac_filters_keep_specific_kinds() {
    // 1. lx32 cold start reads anti-fake via datasource=3: allows false, blocks true
    let typ = "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-lx32:2";
    let d = device(crate::purifier::MODEL, typ);
    let mut s3 = service(3, "filter", "Filter", vec![
        property(1, "filter-life-level", "percentage"),
        json!({"iid":6,"format":"bool","type":"urn:miot-spec-v2:property:anti-fake:1","access":["read","notify"]}),
    ]);
    s3["comment"] = json!("复合滤芯");
    let mut s5 = service(5, "filter", "Filter", vec![
        property(1, "filter-life-level", "percentage"),
        json!({"iid":6,"format":"bool","type":"urn:miot-spec-v2:property:anti-fake:1","access":["read","notify"]}),
    ]);
    s5["comment"] = json!("RO滤芯");
    let raw = json!({"type":typ,"services":[s3, s5]});
    let repo = specs(raw).await;
    let cloud = mock(|path, body| match path {
        PATH => Ok(json!({"items":[]})),
        "/miotspec/prop/get" => {
            assert_eq!(body["datasource"], 3);
            Ok(json!([
                {"did":"secret-device","siid":3,"piid":6,"code":0,"value":false},
                {"did":"secret-device","siid":3,"piid":1,"code":0,"value":76},
                {"did":"secret-device","siid":5,"piid":6,"code":0,"value":true},
                {"did":"secret-device","siid":5,"piid":1,"code":0,"value":55}
            ]))
        }
        _ => panic!("unexpected path"),
    });
    let report = load(&cloud, &home(), 1, &[d], &repo, &Panels::new(), current)
        .await
        .unwrap();
    assert_eq!(report.items.len(), 2);
    assert_eq!(report.items[0].kind, Kind::Composite);
    assert_eq!(report.items[0].reading.unwrap().value, Some(76.));
    assert_eq!(report.items[1].kind, Kind::Ro);
    assert!(report.items[1].reading.is_none());

    // 2. AC specialized filter kinds + filter-screen-status (0=unhandled hidden, 2=low shown)
    let ac_typ = "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h39h00:2";
    let ac = device("xiaomi.airc.h39h00", ac_typ);
    let mut mosq = service(21, "filter", "Filter", vec![property(1, "filter-life-level", "percentage")]);
    mosq["comment"] = json!("驱蚊滤芯");
    let mut ifd = service(22, "filter", "Filter", vec![property(1, "filter-life-level", "percentage")]);
    ifd["comment"] = json!("IFD滤芯");
    let ac_raw = json!({"type":ac_typ,"services":[mosq, ifd]});
    let ac_panel = spec::parse_panel(&ac, &ac_raw).unwrap();
    let ac_slots = compile(&ac, &ac_panel, Some(&ac_raw), None);
    assert_eq!(
        ac_slots.iter().map(|s| s.kind).collect::<Vec<_>>(),
        [Kind::MosquitoFilter, Kind::IfdFilter]
    );

    let ac2_typ = "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h21h00:4";
    let ac2 = device("xiaomi.airc.h21h00", ac2_typ);
    let screen_prop = json!({"iid":21,"format":"uint8","type":"urn:miot-spec-v2:property:filter-screen-status:1","access":["read","notify"],
        "value-list":[{"value":0,"description":"Not Blocked","comment":"不处理"},{"value":1,"description":"Clean","comment":"滤网干净"},
        {"value":2,"description":"Slightly Dirty And Blocked","comment":"滤网轻微脏堵"},{"value":3,"description":"Dirty And Blocked","comment":"滤网脏堵"}]});
    let ac2_raw = json!({"type":ac2_typ,"services":[service(2,"air-conditioner","Air Conditioner",vec![screen_prop])]});
    let ac2_repo = specs(ac2_raw).await;
    for (val, expected) in [(0, None), (2, Some(Status::Low))] {
        let cloud = mock(move |path, _| match path {
            PATH => Ok(json!({"items":[]})),
            "/miotspec/prop/get" => Ok(json!([{"did":"secret-device","siid":2,"piid":21,"code":0,"value":val}])),
            _ => panic!("unexpected path"),
        });
        let r = load(&cloud, &home(), 1, std::slice::from_ref(&ac2), &ac2_repo, &Panels::new(), current)
            .await
            .unwrap();
        if let Some(status) = expected {
            assert_eq!(r.items.len(), 1);
            assert_eq!(r.items[0].reading.unwrap().status, Some(status));
        } else {
            assert!(r.items.is_empty());
        }
    }

    // 3. Mopping machine roller brush identified via property comment
    let mop_typ = "urn:miot-spec-v2:device:mopping-machine:0000A064:xiaomi-wx4m:1";
    let mop = device("xiaomi.mop.wx4m", mop_typ);
    let mut brush_prop = property(1, "brush-life-level", "percentage");
    brush_prop["comment"] = json!("滚刷剩余寿命");
    let mut brush_svc = service(6, "brush-cleaner", "Brush Cleaner", vec![brush_prop]);
    brush_svc["comment"] = json!("清扫刷");
    let mop_raw = json!({"type":mop_typ,"services":[brush_svc]});
    let mop_panel = spec::parse_panel(&mop, &mop_raw).unwrap();
    assert_eq!(compile(&mop, &mop_panel, Some(&mop_raw), None)[0].kind, Kind::Roller);
}

#[tokio::test]
async fn diffuser_repellent_desiccant_cartridge_and_writable_level_quirks_are_covered() {
    // 1. zimi.mosq.v2: battery-level erroneously declares "write" in access + repellent-left-level
    let mosq_typ = "urn:miot-spec-v2:device:mosquito-dispeller:0000A065:zimi-v2:2:0000C81C";
    let mosq = device("zimi.mosq.v2", mosq_typ);
    let mut bat_prop = property(1, "battery-level", "percentage");
    bat_prop["access"] = json!(["notify", "read", "write"]);
    let mut rep_svc = service(4, "repellent", "Repellent", vec![property(1, "repellent-left-level", "percentage")]);
    rep_svc["comment"] = json!("防蚊片");
    let mosq_raw = json!({"type":mosq_typ,"services":[
        service(3, "battery", "battery", vec![bat_prop]),
        rep_svc,
    ]});
    let mosq_panel = spec::parse_panel(&mosq, &mosq_raw).unwrap();
    let mosq_slots = compile(&mosq, &mosq_panel, Some(&mosq_raw), None);
    assert_eq!(
        mosq_slots.iter().map(|s| s.kind).collect::<Vec<_>>(),
        [Kind::Battery, Kind::Repellent]
    );

    // Liquid mosquito dispeller uses RepellentLiquid ("蚊香液")
    let liq_typ = "urn:miot-spec-v2:device:mosquito-dispeller:0000A065:cokit-coq5s:1";
    let liq = device("cokit.mosq.coq5s", liq_typ);
    let mut liq_prop = property(1, "repellent-left-level", "percentage");
    liq_prop["comment"] = json!("蚊香液余量");
    let liq_raw = json!({"type":liq_typ,"services":[service(4,"repellent","Repellent",vec![liq_prop])]});
    let liq_panel = spec::parse_panel(&liq, &liq_raw).unwrap();
    assert_eq!(
        compile(&liq, &liq_panel, Some(&liq_raw), None)[0].kind,
        Kind::RepellentLiquid
    );

    // 2. xiaomi.diffuser.xwczxf: three fragrance channels auto-numbered as 香液 1/2/3
    let diff_typ = "urn:miot-spec-v2:device:diffuser:0000A01E:xiaomi-xwczxf:1";
    let diff = device("xiaomi.diffuser.xwczxf", diff_typ);
    assert!(candidate(&diff));
    let mut frag_prop = property(1070, "fragrance-liquid-left-level", "percentage");
    frag_prop["access"] = json!(["read", "write", "notify"]);
    let diff_raw = json!({"type":diff_typ,"services":[
        service(3,"fragrance-liquid-management","Fragrance Liquid Management",vec![frag_prop.clone()]),
        service(4,"fragrance-liquid-management","Fragrance Liquid Management",vec![frag_prop.clone()]),
        service(5,"fragrance-liquid-management","Fragrance Liquid Management",vec![frag_prop]),
    ]});
    let repo = specs(diff_raw).await;
    let cloud = mock(|path, _| match path {
        PATH => Ok(json!({"items":[]})),
        "/miotspec/prop/get" => Ok(json!([
            {"did":"secret-device","siid":3,"piid":1070,"code":0,"value":80},
            {"did":"secret-device","siid":4,"piid":1070,"code":0,"value":12},
            {"did":"secret-device","siid":5,"piid":1070,"code":0,"value":0}
        ])),
        _ => panic!("unexpected path"),
    });
    let report = load(&cloud, &home(), 1, &[diff], &repo, &Panels::new(), current)
        .await
        .unwrap();
    assert_eq!(
        report.items.iter().map(|i| (i.kind, i.label.as_str(), i.reading.unwrap().value)).collect::<Vec<_>>(),
        vec![
            (Kind::Fragrance, "香液 1", Some(80.)),
            (Kind::Fragrance, "香液 2", Some(12.)),
            (Kind::Fragrance, "香液 3", Some(0.)),
        ]
    );

    // 3. pet-feeder desiccant (% + days), pet-drinking-fountain filter-cotton (days), cat-litter-box deodorant-left-time (days)
    let feeder_typ = "urn:miot-spec-v2:device:pet-feeder:0000A06C:xiaomi-pi2001:1";
    let feeder = device("xiaomi.feeder.pi2001", feeder_typ);
    assert!(candidate(&feeder));
    let feeder_raw = json!({"type":feeder_typ,"services":[service(9,"desiccant","Desiccant",vec![
        property(1,"desiccant-left-level","percentage"),
        json!({"iid":2,"format":"uint16","type":"urn:miot-spec-v2:property:desiccant-left-time:1","access":["read"],"unit":"days","value-range":[0,1000,1]})
    ])]});
    let feeder_panel = spec::parse_panel(&feeder, &feeder_raw).unwrap();
    let feeder_slots = compile(&feeder, &feeder_panel, Some(&feeder_raw), None);
    assert_eq!(feeder_slots.len(), 1);
    assert_eq!(feeder_slots[0].kind, Kind::Desiccant);
    assert_eq!(feeder_slots[0].fields.len(), 2);

    let fount_typ = "urn:miot-spec-v2:device:pet-drinking-fountain:0000A067:mmgg-wi11:1";
    let fount = device("mmgg.pet_waterer.wi11", fount_typ);
    let fount_raw = json!({"type":fount_typ,"services":[service(5,"filter-cotton","Filter Cotton",vec![
        json!({"iid":1,"format":"uint8","type":"urn:miot-spec-v2:property:cotton-left-time:1","access":["read"],"unit":"days","value-range":[0,30,1]})
    ])]});
    let fount_panel = spec::parse_panel(&fount, &fount_raw).unwrap();
    let fount_slots = compile(&fount, &fount_panel, Some(&fount_raw), None);
    assert_eq!(fount_slots[0].kind, Kind::CottonFilter);
    assert_eq!(fount_slots[0].fields[0].1, Unit::Days);

    let litter_typ = "urn:miot-spec-v2:device:cat-litter-box:0000A066:mmgg-lbc1:1";
    let litter = device("mmgg.litter_box.lbc1", litter_typ);
    let litter_raw = json!({"type":litter_typ,"services":[service(6,"deodorant","Deodorant",vec![
        json!({"iid":1,"format":"uint16","type":"urn:miot-spec-v2:property:deodorant-left-time:1","access":["read"],"unit":"days","value-range":[0,60,1]})
    ])]});
    let litter_panel = spec::parse_panel(&litter, &litter_raw).unwrap();
    let litter_slots = compile(&litter, &litter_panel, Some(&litter_raw), None);
    assert_eq!(litter_slots[0].kind, Kind::Deodorant);
    assert_eq!(litter_slots[0].fields[0].1, Unit::Days);

    // 4. printer cartridge rejects -1 unknown sentinel and bool format
    let prn_typ = "urn:miot-spec-v2:device:printer:0000A060:canon-ij2:1";
    let prn = device("canon.printer.ij2", prn_typ);
    assert!(candidate(&prn));
    let prn_raw = json!({"type":prn_typ,"services":[
        service(3,"cartridge","Cartridge",vec![
            json!({"iid":1,"format":"int32","type":"urn:miot-spec-v2:property:cartridge-left-level:1","access":["read"],"unit":"percentage","value-range":[-1,100,1]})
        ]),
        service(4,"cartridge","Cartridge",vec![
            json!({"iid":1,"format":"bool","type":"urn:miot-spec-v2:property:cartridge-left-level:1","access":["read"],"unit":"percentage"})
        ])
    ]});
    let prn_panel = spec::parse_panel(&prn, &prn_raw).unwrap();
    let prn_slots = compile(&prn, &prn_panel, Some(&prn_raw), None);
    assert_eq!(prn_slots.len(), 1);
    assert_eq!(prn_slots[0].kind, Kind::Cartridge);
    let (cp, cu) = &prn_slots[0].fields[0];
    assert!(bindings::reading(cp, *cu, &json!(-1), Source::Reported, None).is_none());
    assert_eq!(bindings::reading(cp, *cu, &json!(45), Source::Reported, None).unwrap().value, Some(45.));

    // 5. vacuum dustbin filter keeps specific DustFilter kind
    let vac_typ = "urn:miot-spec-v2:device:vacuum:0000A006:zhimi-xa1:1";
    let vac = device("zhimi.vacuum.xa1", vac_typ);
    let mut dust = service(8, "filter", "Filter", vec![property(1, "filter-life-level", "percentage")]);
    dust["comment"] = json!("尘盒滤网");
    let vac_raw = json!({"type":vac_typ,"services":[dust]});
    let vac_panel = spec::parse_panel(&vac, &vac_raw).unwrap();
    assert_eq!(compile(&vac, &vac_panel, Some(&vac_raw), None)[0].kind, Kind::DustFilter);

    // 6. fish-tank dual filters keep distinct PhysicalFilter / BiochemicalFilter labels
    let fish_typ = "urn:miot-spec-v2:device:fish-tank:0000A0A2:xiaomi-m300:1";
    let fish = device("xiaomi.fishbowl.m300", fish_typ);
    assert!(candidate(&fish));
    let mut physical = service(6, "filter", "Filter", vec![property(1, "filter-life-level", "percentage")]);
    physical["comment"] = json!("物理滤芯");
    let mut bio = service(20, "filter", "Filter", vec![property(1, "filter-life-level", "percentage")]);
    bio["comment"] = json!("生化滤芯");
    let fish_raw = json!({"type":fish_typ,"services":[physical, bio]});
    let fish_panel = spec::parse_panel(&fish, &fish_raw).unwrap();
    let fish_slots = compile(&fish, &fish_panel, Some(&fish_raw), None);
    assert_eq!(
        fish_slots.iter().map(|s| (s.kind, s.kind.label())).collect::<Vec<_>>(),
        vec![
            (Kind::PhysicalFilter, "物理滤芯"),
            (Kind::BiochemicalFilter, "生化滤芯"),
        ]
    );
}
