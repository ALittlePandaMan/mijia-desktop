use super::*;
use crate::{
    auth::Credentials,
    metadata_cache::{Key, MetadataCache},
    models::SHARED_DEVICES_ROOM_ID,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

pub(in crate::home_scenes) fn home() -> Home {
    serde_json::from_value(
        json!({"id":"42","name":"home","rooms":[],"shared":false,"ownerId":"123"}),
    )
    .unwrap()
}
pub(in crate::home_scenes) fn mock(
    f: impl Fn(&str, Value) -> Result<Value> + Send + Sync + 'static,
) -> Cloud {
    Cloud::new(Credentials {
        user_id: "0".into(),
        security: "AAAAAAAAAAAAAAAAAAAAAA==".into(),
        service_token: "fixture".into(),
        region: "cn".into(),
        device_id: "fixture".into(),
        service_id: "mijia".into(),
        c_user_id: "fixture".into(),
    })
    .unwrap()
    .with_test_request(move |path, data| f(path, data.unwrap()))
}
fn modules() -> Value {
    json!({"scenes_status":[{"module":"energy_scene","switch":1}],"modules":[{"name":"energy","status":true}]})
}
pub(in crate::home_scenes) fn device(model: &str, urn: &str) -> Device {
    serde_json::from_value(json!({"did":"secret-device","model":model,"name":"private-name","roomId":"room","roomName":"test","online":false,"specType":urn})).unwrap()
}
pub(in crate::home_scenes) async fn specs(raw: Value) -> SpecRepository {
    let key = Key::Instance(raw["type"].as_str().unwrap().into());
    SpecRepository::from_test_metadata(MetadataCache::fixture(key, raw).await)
}
async fn outlet_fixture() -> (Device, SpecRepository) {
    let data: Value =
        serde_json::from_str(include_str!("../../fixtures/outlet-power-models.json")).unwrap();
    let raw = &data
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["model"] == "xiaomi.plug.04")
        .unwrap()["instance"];
    (
        device("xiaomi.plug.04", raw["type"].as_str().unwrap()),
        specs(raw.clone()).await,
    )
}
pub(in crate::home_scenes) fn current() -> std::future::Ready<Result<()>> {
    std::future::ready(Ok(()))
}

#[tokio::test]
async fn household_precedes_devices_and_never_exposes_identifiers() {
    let (d, repo) = outlet_fixture().await;
    let cloud = mock(|path, body| match path {
        MODULES_PATH => {
            assert_eq!(
                body,
                json!({"home_id":42,"owner_id":123,"modules":["energy"],"version":"11.6"})
            );
            Ok(modules())
        }
        ENERGY_PATH => {
            assert_eq!(body, json!({"home_id":42,"owner_uid":123}));
            let today = Local::now().date_naive();
            let rows:Vec<_>=(0..8).map(|i|json!({"date":(today-Days::new(i)).to_string(),
                "total_consumption":if i==0{0}else{3},"device_consumption":2,"charging_pile_consumption":1})).collect();
            Ok(json!({"daily_data":rows,"summary":{"change_rate":-33.2,"daily_avg":3}}))
        }
        _ => panic!("no per-device reads for household data"),
    });
    let report = load(&cloud, &home(), 9, &[d], &repo, current)
        .await
        .unwrap();
    let output = serde_json::to_value(report).unwrap();
    assert!(!output.to_string().contains("secret-device"));
    assert_eq!(
        output["energy"],
        json!({"source":"household","values":[3.,3.,3.,3.,3.,3.,3.,0.],"average":3.,"changeRate":-33.2})
    );
    assert!(output["water"].is_null());
}

#[tokio::test]
async fn device_fallback_deduplicates_and_keeps_reporting_devices() {
    let (d, repo) = outlet_fixture().await;
    let mut second = d.clone();
    second.did = "second".into();
    let mut shared = d.clone();
    shared.did = "shared".into();
    shared.room_id = SHARED_DEVICES_ROOM_ID.into();
    let mut group = d.clone();
    group.did = "group".into();
    group.group_members = Some(vec![d.did.clone()]);
    let mut split = d.clone();
    split.did = "split".into();
    split.control_service_id = Some(2);
    let counter = Arc::new(AtomicUsize::new(0));
    let n = counter.clone();
    let cloud = mock(move |path, body| match path {
        MODULES_PATH => Ok(modules()),
        ENERGY_PATH => Ok(json!({"daily_data":[]})),
        "/v2/user/statistics" => {
            assert_eq!(body["key"], "11.1");
            assert_eq!(body["data_type"], "stat_day_v3");
            assert_eq!(body["limit"], 15);
            n.fetch_add(1, Ordering::SeqCst);
            let today = Local::now().date_naive();
            let t = |i| {
                Local
                    .from_local_datetime(&(today - Days::new(i)).and_hms_opt(0, 0, 0).unwrap())
                    .earliest()
                    .unwrap()
                    .timestamp()
            };
            let value = if body["did"] == "second" {
                "[2]"
            } else {
                "[1]"
            };
            let mut rows = vec![
                json!({"time":t(0),"value":"[0]"}),
                json!({"time":t(2),"value":value}),
            ];
            if body["did"] == "second" {
                rows.push(json!({"time":t(1),"value":"[10]"}));
            }
            Ok(Value::Array(rows))
        }
        _ => panic!("unexpected API"),
    });
    let devices = [d.clone(), d, second, shared, group, split];
    let report = load(&cloud, &home(), 1, &devices, &repo, current)
        .await
        .unwrap();
    assert_eq!(counter.load(Ordering::SeqCst), 2);
    let energy = report.energy.unwrap();
    assert!(matches!(energy.source, Source::Devices));
    assert_eq!(energy.values[7], Some(0.));
    assert_eq!(energy.values[4], None);
    let divisor = energy::daily_binding(&devices[0], &repo.panel(&devices[0]).await.unwrap())
        .unwrap()
        .1;
    assert_eq!(energy.values[6], Some(10. / divisor));
    assert_eq!(energy.values[5], Some(3. / divisor));
    assert!(energy.average.is_none() && energy.change_rate.is_none());
}

#[tokio::test]
async fn acpartner_daily_history_matches_its_legacy_request_and_converts_wh_once() {
    let raw: Value = serde_json::from_str(include_str!(
        "../../fixtures/gallery/air-conditioner--lumi.acpartner.mcn02.json"
    ))
    .unwrap();
    let d = device("lumi.acpartner.mcn02", raw["type"].as_str().unwrap());
    let repo = specs(raw).await;
    for kind in ["stat_day", "stat_day_v3", "stat_month"] {
        let cloud = mock(move |path, body| match path {
            MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
            "/v2/user/statistics" => {
                assert_eq!(body["key"], "powerCost");
                assert_eq!(body["data_type"], "stat_day");
                Ok(json!([{
                    "did":body["did"], "key":"powerCost", "data_type":kind,
                    "time":crate::models::epoch_secs(), "value":"[3600]"
                }]))
            }
            _ => panic!("unexpected read"),
        });
        let report = load(&cloud, &home(), 1, std::slice::from_ref(&d), &repo, current)
            .await
            .unwrap();
        assert_eq!(
            report.energy.unwrap().values[7],
            (kind == "stat_day").then_some(3.6)
        );
    }
}

#[tokio::test]
async fn embedded_meter_requires_unambiguous_energy_units_and_real_daily_rows() {
    let urn = "urn:miot-spec-v2:device:power-strip:0000A002:test-strip:1";
    let d = device("test.powerstrip.meter", urn);
    let repo=specs(json!({"type":urn,"services":[{"iid":6,"type":"urn:miot-spec-v2:service:power-consumption:1",
        "properties":[{"iid":4,"type":"urn:miot-spec-v2:property:power-consumption:1","format":"float","access":["read"],"unit":"Wh"}]}]})).await;
    for valid in [true, false] {
        let cloud = mock(move |path, body| match path {
            MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
            "/v2/user/statistics" => {
                assert_eq!(body["key"], "6.4");
                assert_eq!(body["data_type"], "stat_day_v3");
                if valid {
                    Ok(json!([{"time":body["time_end"],"value":"[1750]"}]))
                } else {
                    Ok(json!([]))
                }
            }
            _ => panic!("unexpected read"),
        });
        let report = load(&cloud, &home(), 1, std::slice::from_ref(&d), &repo, current)
            .await
            .unwrap();
        if valid {
            assert_eq!(report.energy.unwrap().values[7], Some(1.75));
        } else {
            assert!(report.energy.is_none());
        }
    }
    let mut panel = repo.panel(&d).await.unwrap();
    panel.services[0].properties[0].unit = Some("W".into());
    assert!(energy::standard_daily_binding(&d, &panel).is_none());
    panel.services[0].properties[0].unit = Some("kWh".into());
    panel.services[0].properties[0].access.push("write".into());
    assert!(energy::standard_daily_binding(&d, &panel).is_none());
}

#[tokio::test]
async fn verified_inlet_only_and_no_energy_from_unrelated_devices() {
    let typ = "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-c1200:1:0000D05A";
    let d = device("xiaomi.waterpuri.c1200", typ);
    let repo=specs(json!({"type":typ,"services":[{"iid":8,"type":"urn:miot-spec-v2:service:water-use-details:1",
        "properties":[{"iid":3,"type":"urn:miot-spec-v2:property:tap-water-usage:1","format":"uint32","access":["read","notify"],"unit":"mL"}]}]})).await;
    let cloud = mock(|path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => {
            assert_eq!(body["key"], "8.3");
            Ok(json!([{"time":body["time_end"],"value":"[1250]"}]))
        }
        _ => panic!("unexpected API"),
    });
    let report = load(&cloud, &home(), 1, std::slice::from_ref(&d), &repo, current)
        .await
        .unwrap();
    assert_eq!(report.water.unwrap().values[7], Some(1.25));
    assert!(report.energy.is_none());
    let mut panel = repo.panel(&d).await.unwrap();
    let inlet = appliance(&d.model).unwrap();
    panel.services[0].properties[0].unit = None;
    assert!(inlet.binding(&d, &panel, Metric::Water).is_none());
    panel.services[0].properties[0].unit = Some("mL".into());
    panel.services[0].properties[0].name = "pure-water-output".into();
    assert!(inlet.binding(&d, &panel, Metric::Water).is_none());
}

#[tokio::test]
async fn independent_daily_readings_use_one_verified_channel_per_dishwasher() {
    let typ = "urn:miot-spec-v2:device:dishwasher:0000A00C:xiaomi-20bi:1";
    let d = device("xiaomi.dishwasher.20bi", typ);
    let repo = specs(json!({"type":typ,"services":[
        {"iid":2,"type":"urn:miot-spec-v2:service:dishwasher:1","properties":[
            {"iid":36,"type":"urn:miot-spec-v2:property:water-consumption:1","format":"float","access":["read"],"unit":"L"},
            {"iid":37,"type":"urn:miot-spec-v2:property:power-consumption:1","format":"float","access":["read"],"unit":"kWh"}
        ]},
        {"iid":17,"type":"urn:miot-spec-v2:service:report:1","properties":[
            {"iid":2,"type":"urn:miot-spec-v2:property:water-consumption:1","format":"float","access":["read"],"unit":"L"}
        ]}
    ]})).await;
    let mut second = d.clone();
    second.did = "another".into();
    let cloud = mock(|path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => {
            let value = match body["key"].as_str().unwrap() {
                "2.36" => "[8.25]",
                "2.37" if body["did"] == "another" => return Ok(json!([])),
                "2.37" => "[0.5]",
                _ => panic!("unverified key"),
            };
            Ok(json!([{"time":body["time_end"],"value":value}]))
        }
        _ => panic!("unexpected API"),
    });
    let r = load(&cloud, &home(), 1, &[d.clone(), d, second], &repo, current)
        .await
        .unwrap();
    assert_eq!(r.water.unwrap().values[7], Some(16.5));
    assert_eq!(r.energy.unwrap().values[7], Some(0.5));
}

#[tokio::test]
async fn heater_requires_the_verified_prefixed_key_and_litres() {
    let typ = "urn:miot-spec-v2:device:water-heater:0000A00C:yunmi-u82:1";
    let d = device("yunmi.waterheater.u82", typ);
    let repo = specs(json!({"type":typ,"services":[
        {"iid":6,"type":"urn:miot-spec-v2:service:usage-report:1","properties":[
            {"iid":1,"type":"urn:miot-spec-v2:property:water-consumption:1","format":"float","access":["read"],"unit":"L"}
        ]}
    ]})).await;
    let mut panel = repo.panel(&d).await.unwrap();
    let heater = appliance(&d.model).unwrap();
    assert_eq!(
        heater.binding(&d, &panel, Metric::Water),
        Some(("prop.6.1".into(), 1.))
    );
    panel.services[0].properties[0].unit = Some("mL".into());
    assert!(heater.binding(&d, &panel, Metric::Water).is_none());
}

#[tokio::test]
async fn refusals_stop_reads_and_keep_verified_empty_card() {
    let (d, repo) = outlet_fixture().await;
    for error in [
        "rateLimited",
        "permissionDenied",
        "authExpired",
        "clientWithdrawn",
    ] {
        let cloud = mock(move |path, _| {
            assert_eq!(path, MODULES_PATH);
            Err(AppError::new(error, "test", false))
        });
        let result = load(&cloud, &home(), 1, std::slice::from_ref(&d), &repo, current).await;
        if error == "authExpired" {
            assert_eq!(result.err().unwrap().kind, error);
            continue;
        }
        let r = result.unwrap();
        assert!(r.incomplete);
        assert_eq!(r.energy.unwrap().values, vec![None; 8]);
    }
    let cloud = mock(|_, _| panic!("no calls for stale scope or virtual homes"));
    let r = load(
        &cloud,
        &Home::shared_devices(),
        1,
        std::slice::from_ref(&d),
        &repo,
        current,
    )
    .await
    .unwrap();
    assert!(r.energy.is_none() && r.water.is_none());
    assert!(load(&cloud, &home(), 1, &[d], &repo, || async {
        Err(AppError::stale())
    })
    .await
    .is_err());
}

#[test]
fn inventory_scope_allows_reordering_but_not_reassignment() {
    let a = device("xiaomi.plug.04", "outlet");
    let mut b = a.clone();
    b.did = "second".into();
    let before = vec![a.clone(), b.clone()];
    let mut after = vec![b, a];
    after[0].online = true;
    assert!(same_inventory(&before, &after));
    after[0].firmware_version = Some("new".into());
    assert!(!same_inventory(&before, &after));
    after[0].firmware_version = None;
    after[0].owner_id = Some("changed".into());
    assert!(!same_inventory(&before, &after));
}

#[test]
fn calendar_gaps_conflicts_and_week_comparison() {
    let cal = Calendar::new(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap();
    let days = cal.read(
        &[
            json!({"date":"2026-01-01","total_consumption":0}),
            json!({"date":"2025-12-31","total_consumption":2}),
            json!({"date":"2025-12-31","total_consumption":3}),
            json!({"date":"2025-12-30","total_consumption":-1}),
            json!({"date":"2025-12-29","total_consumption":1}),
            json!({"date":"2025-12-29","total_consumption":1}),
            json!({"date":"2025-12-28","total_consumption":"1"}),
            json!({"date":"2025-12-27","total_consumption":null}),
        ],
        true,
        1.,
    );
    assert_eq!(&days[9..], &[None, None, Some(1.), None, None, Some(0.)]);
    let mut days = [Some(1.); 15];
    days[..7].fill(Some(2.));
    days[14] = None;
    let series = Series::new(days, Source::Devices);
    assert_eq!(series.change_rate, Some(-50.));
    assert_eq!(series.average, Some(1.));
    days[..7].fill(Some(0.));
    assert_eq!(Series::new(days, Source::Devices).change_rate, None);
    assert!(!enabled(
        &json!({"modules":[{"name":"energy","status":false}],"scenes_status":[{"module":"energy_scene","switch":1}]})
    ));
}

#[test]
fn only_nine_unitless_inlet_variants() {
    for (model, base, versions, siid) in [
        ("chunmi.waterpuri.600f4", "chunmi-600f4", vec!["1", "2"], 10),
        ("xiaomi.waterpuri.400f4", "xiaomi-400f4", vec!["1", "2"], 10),
        ("xiaomi.waterpuri.800f4", "xiaomi-800f4", vec!["1", "2"], 10),
        (
            "xiaomi.waterpuri.cmfk1",
            "xiaomi-cmfk1",
            vec!["1:0000D05A"],
            16,
        ),
        ("xiaomi.waterpuri.q1000", "xiaomi-q1000", vec!["1", "2"], 8),
    ] {
        for version in versions {
            let typ = format!("urn:miot-spec-v2:device:water-purifier:0000A013:{base}:{version}");
            let mut d = device(model, &typ);
            let raw = json!({"type":typ,"services":[{"iid":siid,"type":"urn:miot-spec-v2:service:water-use-details:1",
            "properties":[{"iid":3,"type":"urn:miot-spec-v2:property:tap-water-usage:1","format":"uint32","access":["read","notify"]}]}]});
            let mut panel = crate::spec::parse_panel(&d, &raw).unwrap();
            let profile = appliance(model).unwrap();
            assert_eq!(
                profile.binding(&d, &panel, Metric::Water),
                Some((format!("{siid}.3"), 1000.))
            );
            assert!(!verified_unitless_inlet(&d, siid, 4));
            assert!(!verified_unitless_inlet(&d, siid + 1, 3));
            for unit in ["", "none", "L"] {
                panel.services[0].properties[0].unit = Some(unit.into());
                assert!(profile.binding(&d, &panel, Metric::Water).is_none());
            }
            panel.services[0].properties[0].unit = None;
            d.spec_type = Some(format!("{typ}:unknown"));
            panel.spec_type = d.spec_type.clone();
            assert!(profile.binding(&d, &panel, Metric::Water).is_none());
            d.spec_type = Some(typ);
            d.model = "other.waterpuri.test".into();
            assert!(!verified_unitless_inlet(&d, siid, 3));
        }
    }
}

#[test]
fn home_summary_is_independent_of_daily_buckets() {
    let cal = Calendar::new(Local::now().date_naive()).unwrap();
    let data = json!({"summary":{"daily_avg":0,"change_rate":-100},"daily_data":[
        {"date":"","time":crate::models::epoch_secs(),"is_today":true,"total_consumption":3.5},
        {"date":(cal.today-Days::new(1)).to_string(),"is_today":true,"total_consumption":8}
    ]});
    let s = cal.household(&data).unwrap();
    assert_eq!(s.average, Some(0.));
    assert_eq!(s.change_rate, Some(-100.));
    assert_eq!(s.values[7], Some(3.5));
    assert_eq!(s.values[6], None);
    let s = cal
        .household(&json!({"summary":{"daily_avg":1.25,"change_rate":"-18.5%"}}))
        .unwrap();
    assert!(s.values.iter().all(Option::is_none));
    assert_eq!(s.average, Some(1.25));
    assert_eq!(s.change_rate, Some(-18.5));
    assert!(cal
        .household(&json!({"summary":{"daily_avg":-1}}))
        .is_none());
}

#[tokio::test]
async fn three_drums_require_complete_readings_and_keep_proven_support() {
    let typ = "urn:miot-spec-v2:device:washer:0000A00C:mibx5-x24:1";
    let d = device("mibx5.washer.x24", typ);
    let services=[(12,"Left Drum"),(13,"Right Drum"),(14,"Lower Drum")].map(|(i,name)|json!({
        "iid":i,"description":name,"type":"urn:miot-spec-v2:service:washer:1","properties":[
        {"iid":36,"type":"urn:miot-spec-v2:property:water-consumption:1","format":"uint16","unit":"L","access":["read"],"value-range":[0,500,1]},
        {"iid":37,"type":"urn:miot-spec-v2:property:power-consumption:1","format":"float","unit":"kWh","access":["read"],"value-range":[0,500,0.1]}]}));
    let repo = specs(json!({"type":typ,"services":services})).await;
    let mut support = Support::default();
    for stage in 0..3 {
        let cloud = mock(move |path, body| match path {
            MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
            "/v2/user/statistics" => {
                assert_eq!(body["data_type"], "stat_day_v3");
                let value = match body["key"].as_str().unwrap() {
                    "12.36" => "[0]",
                    "13.36" => "[6]",
                    "14.36" if stage == 1 => "[4]",
                    "14.36" => return Ok(json!([])),
                    "12.37" | "13.37" | "14.37" => "[0]",
                    _ => panic!("unknown key"),
                };
                Ok(json!([{"time":body["time_end"],"value":value}]))
            }
            _ => panic!("unexpected read"),
        });
        let r = load_scoped(
            &cloud,
            &home(),
            1,
            std::slice::from_ref(&d),
            &repo,
            &mut support,
            current,
        )
        .await
        .unwrap();
        assert_eq!(r.energy.unwrap().values[7], Some(0.));
        match stage {
            0 => assert!(r.water.is_none()),
            1 => assert_eq!(r.water.unwrap().values[7], Some(10.)),
            _ => assert_eq!(r.water.unwrap().values[7], None),
        }
    }
    let mut panel = repo.panel(&d).await.unwrap();
    panel.services[1].properties[0].unit = None;
    assert!(probes::channels(&d, &panel, None, Metric::Water).is_none());
    support.forget(&HashSet::from([d.did.clone()]));
    assert!(!support.contains(&d, Metric::Water));
}

#[tokio::test]
async fn additional_heater_uses_only_verified_day_keys_and_rejects_other_devices() {
    let typ = "urn:miot-spec-v2:device:water-heater:0000A028:xiaomi-ym11:1";
    let d = device("xiaomi.waterheater.ym11", typ);
    let repo=specs(json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:water-heater:1",
        "properties":[{"iid":17,"type":"urn:miot-spec-v2:property:water-consumption:1","format":"uint8","unit":"L","access":["read"],"value-range":[0,200,1]}]}]})).await;
    for did in ["secret-device", "other"] {
        let cloud = mock(move |path, body| match path {
            MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
            "/v2/user/statistics" => {
                assert_eq!(body["key"], "prop.2.17");
                Ok(json!([{"did":did,"time":body["time_end"],"value":"[18]"}]))
            }
            _ => panic!("unexpected read"),
        });
        let r = load(&cloud, &home(), 1, std::slice::from_ref(&d), &repo, current)
            .await
            .unwrap();
        assert_eq!(
            r.water.map(|s| s.values[7]),
            (did == d.did).then_some(Some(18.))
        );
    }
    let lx32 = device(
        crate::purifier::MODEL,
        "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-lx32:1",
    );
    let cloud = mock(|path, _| {
        assert_eq!(path, MODULES_PATH);
        Ok(json!({"modules":[],"scenes_status":[]}))
    });
    assert!(load(&cloud, &home(), 1, &[lx32], &repo, current)
        .await
        .unwrap()
        .water
        .is_none());
}

#[tokio::test]
async fn circuit_meters_must_not_be_added_together() {
    let urn = "urn:miot-spec-v2:device:electronic-valve:0000A0A7:chint1-1p:1";
    let repo=specs(json!({"type":urn,"services":[{"iid":3,"type":"urn:miot-spec-v2:service:power-consumption:1",
        "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:power-consumption:1","format":"float","access":["read"],"unit":"kWh"}]}]})).await;
    let d = device("chint1.valve.1p", urn);
    let mut b = d.clone();
    b.did = "second".into();
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let cloud = mock(move |path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(json!([{"time":body["time_end"],"value":"[4]"}]))
        }
        _ => panic!("unexpected path"),
    });
    let r = load(&cloud, &home(), 1, std::slice::from_ref(&d), &repo, current)
        .await
        .unwrap();
    assert_eq!(r.energy.unwrap().values[7], Some(4.));
    let r = load(&cloud, &home(), 1, &[d, b], &repo, current)
        .await
        .unwrap();
    assert!(r.energy.is_none());
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn daily_spike_stays_on_its_reported_date_without_carrying_or_double_counting() {
    let cal = Calendar::new(NaiveDate::from_ymd_opt(2026, 12, 21).unwrap()).unwrap();
    let at = |day, hour| {
        Local
            .with_ymd_and_hms(2026, 12, day, hour, 0, 0)
            .single()
            .unwrap()
            .timestamp()
    };
    let mut meters = Electricity::default();
    let base: Vec<_> = (14..=20)
        .map(|day| json!({"time":at(day, 0),"value":"[0.51]"}))
        .collect();
    meters.add(cal.read(&base, false, 1.));
    // A second meter only has readings for three days, in Wh.
    let rows = [
        json!({"time":at(21, 0),"value":"[3330]"}),
        json!({"time":at(20, 0),"value":"[6500]"}),
        json!({"time":at(18, 23),"value":"[35500]"}),
        json!({"time":at(18, 23),"value":"[35500]"}),
    ];
    meters.add(cal.read(&rows, false, 1000.));
    let series = meters.series().unwrap();
    let expected = [0.51, 0.51, 0.51, 0.51, 36.01, 0.51, 7.01, 3.33];
    assert_eq!(series.values.len(), expected.len());
    for (value, expected) in series.values.iter().zip(expected) {
        assert!((value.unwrap() - expected).abs() < 1e-9);
    }
    assert!((series.average.unwrap() - 6.51).abs() < 1e-9);
    assert_eq!(series.change_rate, None);
}

#[test]
fn five_of_eight_meters_keep_the_average_and_week_over_week_comparison() {
    let mut meters = Electricity::default();
    for i in 0..8 {
        let mut days = [Some(1.); 15];
        if i >= 5 {
            days[13] = None;
        }
        days[14] = None;
        meters.add(days);
    }
    meters.add([None; 15]); // unresolved meter specification
    let result = meters.series().unwrap();
    assert_eq!(result.values[6], Some(5.));
    assert_eq!(result.values[7], None);
    assert_eq!(result.average, Some(53. / 7.));
    let expected_rate = ((53. / 7.) / 8. - 1.) * 100.;
    assert!((result.change_rate.unwrap() - expected_rate).abs() < 1e-9);
    let mut drums = Sum::default();
    drums.add([Some(2.); 15]);
    drums.add([None; 15]);
    assert_eq!(drums.series().unwrap().values[7], None);
}

#[tokio::test]
async fn gas_heaters_and_pure_output_purifiers_feed_water_usage_without_double_counting() {
    // 1. Xiaomi gas water heater (unitless float usage-report + usage-record event)
    let heater_typ = "urn:miot-spec-v2:device:water-heater:0000A02A:xiaomi-ymm6:2:0000D06A";
    let heater_dev = device("xiaomi.waterheater.ymm6", heater_typ);
    let heater_raw = json!({"type":heater_typ,"services":[{"iid":4,"type":"urn:miot-spec-v2:service:usage-report:1",
        "events":[{"iid":1,"type":"urn:miot-spec-v2:event:usage-record:1","arguments":[1,2,3,4]}],
        "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:water-consumption:1","format":"float","access":["read","notify"],"value-range":[0,999999,0.1],"comment":"耗水量"}]}]});
    let heater_repo = specs(heater_raw).await;
    let heater_cloud = mock(|path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => {
            assert_eq!(body["key"], "prop.4.1");
            Ok(json!([{"time":body["time_end"],"value":"[42.5]"}]))
        }
        _ => panic!("unexpected path"),
    });
    let r = load(&heater_cloud, &home(), 1, &[heater_dev], &heater_repo, current)
        .await
        .unwrap();
    assert_eq!(r.water.unwrap().values[7], Some(42.5));

    // 2. Pipeline dispenser (water-use-details pure-water-output in mL)
    let gxj_typ = "urn:miot-spec-v2:device:water-dispenser:0000A0A1:xiaomi-gxj:1";
    let gxj_dev = device("xiaomi.ysj.gxj", gxj_typ);
    let gxj_raw = json!({"type":gxj_typ,"services":[{"iid":6,"type":"urn:miot-spec-v2:service:water-use-details:1",
        "properties":[{"iid":2,"type":"urn:miot-spec-v2:property:pure-water-output:1","format":"uint32","access":["read","notify"],"value-range":[0,1000000000,1],"comment":"本次制水纯水出水量(毫升)"}]}]});
    let gxj_repo = specs(gxj_raw).await;
    let gxj_cloud = mock(|path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => {
            assert_eq!(body["key"], "6.2");
            Ok(json!([{"time":body["time_end"],"value":"[2400]"}]))
        }
        _ => panic!("unexpected path"),
    });
    let r = load(&gxj_cloud, &home(), 1, &[gxj_dev], &gxj_repo, current)
        .await
        .unwrap();
    assert_eq!(r.water.unwrap().values[7], Some(2.4));

    // 3. Purifier WITH tap-water-usage (c1200) must never double-count pure-water-output
    let c1200_typ = "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-c1200:1:0000D05A";
    let c1200 = device("xiaomi.waterpuri.c1200", c1200_typ);
    let c1200_raw = json!({"type":c1200_typ,"services":[{"iid":8,"type":"urn:miot-spec-v2:service:water-use-details:1",
        "properties":[
            {"iid":2,"type":"urn:miot-spec-v2:property:pure-water-output:1","format":"uint32","access":["read","notify"],"unit":"mL","value-range":[0,10000,1]},
            {"iid":3,"type":"urn:miot-spec-v2:property:tap-water-usage:1","format":"uint32","access":["read","notify"],"unit":"mL","value-range":[0,10000,1]}
        ]}]});
    let c1200_panel = crate::spec::parse_panel(&c1200, &c1200_raw).unwrap();
    assert!(probes::channels(&c1200, &c1200_panel, Some(&c1200_raw), Metric::Water).is_none());

    // 4. Card switch & general electronic valve with standard kWh power-consumption
    let cs_typ = "urn:miot-spec-v2:device:card-switch:0000A0A4:topwit-rzw47:1";
    let cs = device("topwit.cs.rzw47", cs_typ);
    let cs_raw = json!({"type":cs_typ,"services":[{"iid":3,"type":"urn:miot-spec-v2:service:power-consumption:1",
        "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:power-consumption:1","format":"float","access":["read","notify"],"unit":"kWh","value-range":[0,65535,0.01]}]}]});
    let cs_panel = crate::spec::parse_panel(&cs, &cs_raw).unwrap();
    assert_eq!(
        probes::channels(&cs, &cs_panel, Some(&cs_raw), Metric::Electricity),
        Some(vec![("3.1".into(), 1.)])
    );
}

#[tokio::test]
async fn water_event_fallback_aggregates_purifier_dispenser_and_heater_usage() {
    let today = Local::now().date_naive();
    let at = |days_ago: u64, hour: u32| {
        Local
            .from_local_datetime(
                &(today - Days::new(days_ago))
                    .and_hms_opt(hour, 0, 0)
                    .unwrap(),
            )
            .earliest()
            .unwrap()
            .timestamp()
    };

    // 1. lx32: stat_day_v3 empty -> falls back to water-production-completed event 8.1 (piid 2, mL)
    let lx32_typ = "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-lx32:2";
    let lx32 = device("xiaomi.waterpuri.lx32", lx32_typ);
    let lx32_raw = json!({"type":lx32_typ,"services":[{"iid":8,"type":"urn:miot-spec-v2:service:water-use-details:1",
        "events":[{"iid":1,"type":"urn:miot-spec-v2:event:water-production-completed:1","arguments":[1,2,3]}],
        "properties":[
            {"iid":1,"type":"urn:miot-spec-v2:property:water-production-time:1","format":"uint32","access":["read","notify"],"unit":"seconds","value-range":[0,1000000000,1]},
            {"iid":2,"type":"urn:miot-spec-v2:property:pure-water-output:1","format":"uint32","access":["read","notify"],"value-range":[0,1000000000,1],"comment":"本次制水纯水出水量(毫升)"},
            {"iid":3,"type":"urn:miot-spec-v2:property:statistical-tds-out:1","format":"uint16","access":["read","notify"],"value-range":[0,1000,1]}
        ]}]});
    let lx32_repo = specs(lx32_raw).await;
    let t0 = at(0, 0);
    let t2 = at(2, 12);
    let lx32_cloud = mock(move |path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => {
            assert!(matches!(body["key"].as_str(), Some("8.2" | "prop.8.2")));
            Ok(json!([]))
        }
        "/user/get_user_device_data" => {
            assert_eq!(body["type"], "event");
            assert_eq!(body["key"], "8.1");
            assert_eq!(body["uid"], "123");
            Ok(json!([
                // Standard piid objects (stringified JSON)
                {"did":"secret-device","uid":"123","key":"8.1","type":"event","time":t0,"value":"[{\"piid\":1,\"value\":10},{\"piid\":2,\"value\":650},{\"piid\":3,\"value\":12}]"},
                // Positional {value} array without piid
                {"did":"secret-device","uid":"123","key":"8.1","type":"event","time":t0+1,"value":"[{\"value\":8},{\"value\":350},{\"value\":15}]"},
                // Earlier day 2 days ago (plain primitive positional array)
                {"did":"secret-device","uid":"123","key":"8.1","type":"event","time":t2,"value":"[12,2500,11]"},
                // Spoofed did and wrong key must be ignored
                {"did":"other","uid":"123","key":"8.1","type":"event","time":t0,"value":"[{\"piid\":2,\"value\":9999}]"},
                {"did":"secret-device","uid":"123","key":"7.1","type":"event","time":t0,"value":"[{\"piid\":2,\"value\":9999}]"}
            ]))
        }
        _ => panic!("unexpected path {path}"),
    });
    let report = load(&lx32_cloud, &home(), 1, &[lx32], &lx32_repo, current)
        .await
        .unwrap();
    let series = report.water.unwrap();
    assert!((series.values[7].unwrap() - 1.0).abs() < 1e-9);
    // Quiet day between 2 days ago and today is verified 0 L; earlier days remain None
    assert_eq!(series.values[6], Some(0.0));
    assert!((series.values[5].unwrap() - 2.5).abs() < 1e-9);
    assert_eq!(series.values[4], None);

    // 2. ymm6: primary prop.4.1 returns cloud -8 -> alt 4.1 succeeds with stringified float
    let ymm6_typ = "urn:miot-spec-v2:device:water-heater:0000A02A:xiaomi-ymm6:2:0000D06A";
    let ymm6 = device("xiaomi.waterheater.ymm6", ymm6_typ);
    let ymm6_raw = json!({"type":ymm6_typ,"services":[{"iid":4,"type":"urn:miot-spec-v2:service:usage-report:1",
        "events":[{"iid":1,"type":"urn:miot-spec-v2:event:usage-record:1","arguments":[1,2,3,4]}],
        "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:water-consumption:1","format":"float","access":["read","notify"],"value-range":[0,999999,0.1],"comment":"耗水量"}]}]});
    let ymm6_repo = specs(ymm6_raw).await;
    let alt_cloud = mock(move |path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" if body["key"] == "prop.4.1" => Err(AppError::cloud_rejected(-8)),
        "/v2/user/statistics" if body["key"] == "4.1" => {
            Ok(json!([{"did":"secret-device","key":"prop.4.1","data_type":"stat_day_v3","time":t0,"value":"[\"38.5\"]"}]))
        }
        _ => panic!("unexpected call {path} {body}"),
    });
    let r = load(&alt_cloud, &home(), 1, std::slice::from_ref(&ymm6), &ymm6_repo, current)
        .await
        .unwrap();
    assert_eq!(r.water.unwrap().values[7], Some(38.5));

    // 3. ymm6: both stat_day_v3 keys empty -> aggregates usage-record event 4.1 (piid 1, L)
    let event_cloud = mock(move |path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => Ok(json!([])),
        "/user/get_user_device_data" => {
            assert_eq!(body["type"], "event");
            assert_eq!(body["key"], "4.1");
            Ok(json!([
                {"did":"secret-device","uid":"123","key":"4.1","type":"event","time":t0,"value":[{"piid":1,"value":22.4},{"piid":2,"value":0.3},{"piid":3,"value":180},{"piid":4,"value":42}]},
                {"did":"secret-device","uid":"123","key":"4.1","type":"event","time":t0+5,"value":[{"piid":1,"value":"18.6"},{"piid":2,"value":0.2},{"piid":3,"value":120},{"piid":4,"value":42}]}
            ]))
        }
        _ => panic!("unexpected path {path}"),
    });
    let r = load(&event_cloud, &home(), 1, &[ymm6], &ymm6_repo, current)
        .await
        .unwrap();
    assert!((r.water.unwrap().values[7].unwrap() - 41.0).abs() < 1e-9);

    // 4. c1200: stat_day_v3 8.3 empty -> event 8.1 extracts piid 3 (tap-water-usage), never piid 2
    let c1200_typ = "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-c1200:1:0000D05A";
    let c1200 = device("xiaomi.waterpuri.c1200", c1200_typ);
    let c1200_raw = json!({"type":c1200_typ,"services":[{"iid":8,"type":"urn:miot-spec-v2:service:water-use-details:1",
        "events":[{"iid":1,"type":"urn:miot-spec-v2:event:water-production-completed:1","arguments":[1,2,3,10,11]}],
        "properties":[
            {"iid":2,"type":"urn:miot-spec-v2:property:pure-water-output:1","format":"uint32","access":["read","notify"],"unit":"mL","value-range":[0,10000,1]},
            {"iid":3,"type":"urn:miot-spec-v2:property:tap-water-usage:1","format":"uint32","access":["read","notify"],"unit":"mL","value-range":[0,10000,1]}
        ]}]});
    let c1200_repo = specs(c1200_raw).await;
    let c1200_cloud = mock(move |path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => Ok(json!([])),
        "/user/get_user_device_data" => {
            assert_eq!(body["key"], "8.1");
            Ok(json!([
                {"did":"secret-device","uid":"123","key":"8.1","type":"event","time":t0,"value":[{"piid":1,"value":15},{"piid":2,"value":500},{"piid":3,"value":750},{"piid":10,"value":0},{"piid":11,"value":0}]},
                // Out-of-range value on another day invalidates only that day
                {"did":"secret-device","uid":"123","key":"8.1","type":"event","time":t2,"value":[{"piid":3,"value":99999}]}
            ]))
        }
        _ => panic!("unexpected path {path}"),
    });
    let r = load(&c1200_cloud, &home(), 1, &[c1200], &c1200_repo, current)
        .await
        .unwrap();
    let water = r.water.unwrap();
    assert!((water.values[7].unwrap() - 0.75).abs() < 1e-9);
    assert_eq!(water.values[5], None);
}

#[tokio::test]
async fn water_event_pagination_deduplicates_boundary_rows() {
    let today = Local::now().date_naive();
    let t_today = Local
        .from_local_datetime(&today.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .timestamp() as u64;
    let t_yest = t_today - 3600;
    let typ = "urn:miot-spec-v2:device:water-dispenser:0000A0A1:xiaomi-gxj:1";
    let gxj = device("xiaomi.ysj.gxj", typ);
    let raw = json!({"type":typ,"services":[{"iid":6,"type":"urn:miot-spec-v2:service:water-use-details:1",
        "events":[{"iid":1,"type":"urn:miot-spec-v2:event:water-production-completed:1","arguments":[1,2,3]}],
        "properties":[{"iid":2,"type":"urn:miot-spec-v2:property:pure-water-output:1","format":"uint32","access":["read","notify"],"value-range":[0,1000000000,1],"comment":"本次制水纯水出水量(毫升)"}]}]});
    let repo = specs(raw).await;
    let pages = Arc::new(AtomicUsize::new(0));
    let p = pages.clone();
    let cloud = mock(move |path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => Ok(json!([])),
        "/user/get_user_device_data" => {
            let call = p.fetch_add(1, Ordering::SeqCst);
            if call == 0 {
                // 999 events of 10 mL today + 1 boundary event of 500 mL yesterday = 1000 rows
                let mut rows: Vec<Value> = (0..999)
                    .map(|_| json!({"did":"secret-device","uid":"123","key":"6.1","type":"event","time":t_today,"value":[{"piid":2,"value":10}]}))
                    .collect();
                rows.push(json!({"did":"secret-device","uid":"123","key":"6.1","type":"event","time":t_yest,"value":[{"piid":2,"value":500}]}));
                Ok(Value::Array(rows))
            } else {
                assert_eq!(body["time_end"], t_yest);
                // Inclusive boundary repeats the 500 mL row plus one earlier 250 mL row
                Ok(json!([
                    {"did":"secret-device","uid":"123","key":"6.1","type":"event","time":t_yest,"value":[{"piid":2,"value":500}]},
                    {"did":"secret-device","uid":"123","key":"6.1","type":"event","time":t_yest - 60,"value":[{"piid":2,"value":250}]}
                ]))
            }
        }
        _ => panic!("unexpected path {path}"),
    });
    let r = load(&cloud, &home(), 1, &[gxj], &repo, current)
        .await
        .unwrap();
    let water = r.water.unwrap();
    assert_eq!(pages.load(Ordering::SeqCst), 2);
    assert!((water.values[7].unwrap() - 9.99).abs() < 1e-9);
    // 500 mL counted once + 250 mL = 0.75 L (not 1.25 L)
    assert!((water.values[6].unwrap() - 0.75).abs() < 1e-9);
}

#[tokio::test]
async fn dishwasher_wash_end_event_fallback_aggregates_daily_water_litres() {
    let now = Local::now();
    let today = now.date_naive();
    let t_today = Local
        .from_local_datetime(&today.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .timestamp() as u64;
    let t_second = (now.timestamp() as u64).min(t_today + 60);
    let typ = "urn:miot-spec-v2:device:dishwasher:0000A034:xiaomi-20bi:1";
    let dw = device("xiaomi.dishwasher.20bi", typ);
    let raw = json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:dishwasher:1",
        "events":[{"iid":1,"type":"urn:miot-spec-v2:event:wash-end:1","arguments":[36,37,4]}],
        "properties":[
            {"iid":36,"type":"urn:miot-spec-v2:property:water-consumption:1","format":"float","access":["read","notify"],"unit":"L","value-range":[0,100,0.05]},
            {"iid":37,"type":"urn:miot-spec-v2:property:power-consumption:1","format":"float","access":["read","notify"],"unit":"kWh","value-range":[0,100,0.01]}
        ]}]});
    let repo = specs(raw).await;
    let cloud = mock(move |path, body| match path {
        MODULES_PATH => Ok(json!({"modules":[],"scenes_status":[]})),
        "/v2/user/statistics" => Ok(json!([])),
        "/user/get_user_device_data" => {
            assert_eq!(body["type"], "event");
            assert_eq!(body["key"], "2.1");
            Ok(json!([
                {"did":"secret-device","uid":"123","key":"2.1","type":"event","time":t_today,"value":[{"piid":36,"value":11.5},{"piid":37,"value":0.9},{"piid":4,"value":1}]},
                {"did":"secret-device","uid":"123","key":"2.1","type":"event","time":t_second,"value":[{"piid":36,"value":9.25},{"piid":37,"value":0.7},{"piid":4,"value":2}]}
            ]))
        }
        _ => panic!("unexpected path {path}"),
    });
    let r = load(&cloud, &home(), 1, &[dw], &repo, current)
        .await
        .unwrap();
    assert!((r.water.unwrap().values[7].unwrap() - 20.75).abs() < 1e-9);
}

#[test]
fn household_does_not_override_undefined_change_rate_when_prior_week_is_zero() {
    let cal = Calendar::new(Local::now().date_naive()).unwrap();
    let rows: Vec<_> = (0..15)
        .map(|i| {
            json!({
                "date": (cal.today - Days::new(i)).to_string(),
                "total_consumption": if i <= 7 { 2.0 } else { 0.0 }
            })
        })
        .collect();
    let s = cal
        .household(&json!({"daily_data": rows, "summary": {"daily_avg": 2.0, "change_rate": 100.0}}))
        .unwrap();
    assert_eq!(s.average, Some(2.0));
    assert_eq!(s.change_rate, None);
}
