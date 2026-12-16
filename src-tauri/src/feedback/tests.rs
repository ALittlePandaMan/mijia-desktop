use super::*;
use crate::state::tests::inner;
use snapshot::{snapshot, Context};

fn device(model: &str, typ: &str) -> Device {
    let mut d: Device = serde_json::from_value(json!({
        "did":"CANARY-DID","name":"CANARY-家庭","roomId":"CANARY","roomName":"CANARY-房间",
        "specType":typ,"model":model,"online":true,"icon":"https://example.invalid/CANARY"
    }))
    .unwrap();
    d.firmware_version = Some("4.0.9_0010.0012".into());
    d.owner_id = Some("CANARY-UID".into());
    d.partner_id = Some("CANARY-partner".into());
    d
}
fn member(kind: &str, name: &str, id: u32) -> Value {
    let code = match (kind, name) {
        ("service", "curtain") => "00007816",
        ("service", "battery") => "00007805",
        ("service", "power-consumption") => "0000780E",
        ("property", "current-position") => "00000039",
        ("property", "target-position") => "0000003A",
        ("property", "status") => "00000007",
        ("property", "fault") => "00000009",
        ("property", "battery-level") => "00000014",
        ("property", "charging-state") => "00000015",
        ("property", "electric-power") => "00000066",
        ("property", "temperature") => "00000020",
        _ => "00000001",
    };
    json!({"iid":id,"type":format!("urn:miot-spec-v2:{kind}:{name}:{code}:fixture:1"),"description":"CANARY"})
}
fn prop(id: u32, name: &str, unit: &str, choices: bool) -> Value {
    let mut p = member("property", name, id);
    p["format"] = json!(if name == "electric-power" {
        "uint32"
    } else {
        "uint8"
    });
    p["access"] = if name == "target-position" {
        json!(["read", "write"])
    } else {
        json!(["read"])
    };
    p["unit"] = json!(unit);
    if choices {
        p["value-list"] =
            json!([{"value":0,"description":"Idle"},{"value":1,"description":"CANARY"}]);
    } else if name != "electric-power" {
        p["value-range"] = json!([0, 100, 1]);
    }
    p
}
fn service(id: u32, name: &str, properties: Vec<Value>) -> Value {
    let mut s = member("service", name, id);
    s["properties"] = json!(properties);
    s
}
fn curtain() -> (Device, Value) {
    let d = device(
        "lumi.curtain.acn006",
        "urn:miot-spec-v2:device:curtain:0000A00C:lumi-acn006:1",
    );
    let raw = json!({"type":d.spec_type,"services":[service(2,"curtain",vec![
        prop(2,"target-position","percentage",false),prop(6,"current-position","percentage",false),
        prop(3,"status","none",true),prop(4,"fault","none",true)]),
        service(5,"battery",vec![prop(1,"battery-level","percentage",false),prop(2,"charging-state","none",true)])]});
    (d, raw)
}
fn row(s: u32, p: u32, value: Value) -> Value {
    json!({"did":"CANARY-DID","siid":s,"piid":p,"code":0,"value":value})
}
async fn collect(
    d: &Device,
    raw: &Value,
    mut rows: Vec<Value>,
    template: &str,
) -> (DevicePanel, Context) {
    let mut panel = spec::parse_panel(d, raw).unwrap();
    let mut state = inner();
    state.devices.push(d.clone());
    observations::track_reads(async {
        let requests: Vec<_> = spec::read_params(&panel)
            .into_iter()
            .filter(|r| r["piid"] != 99)
            .collect();
        observations::note_batch(&requests);
        observations::note_result(&requests, &json!(rows));
        for p in panel
            .services
            .iter()
            .flat_map(|s| &s.properties)
            .filter(|p| p.access.iter().any(|a| a == "write"))
        {
            if let Some(v) = rows
                .iter_mut()
                .find(|v| v["siid"] == p.siid && v["piid"] == p.piid && v["code"] == 0)
            {
                if spec::validate_value(p, &v["value"]).is_err() {
                    observations::note_invalid(p, &v["value"]);
                    v["value"] = Value::Null;
                }
            }
        }
        spec::apply_reads(&mut panel, &rows);
        observations::capture_reads(&mut state, &panel, &rows, None, 0);
    })
    .await;
    let mut cx = Context::from_inner(&state, d, "a", true);
    cx.sample.template = Some(template.into());
    cx.age = Some(34);
    cx.region = Some("cn".into());
    cx.shared = Some(false);
    cx.virtual_shared = Some(false);
    (panel, cx)
}
fn property(v: &Value, s: u32, p: u32) -> &Value {
    v["services"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == s)
        .unwrap()["properties"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == p)
        .unwrap()
}
fn golden(name: &str, mut output: Value) {
    output["build"] = json!(22621);
    output["os"] = json!("windows");
    output["arch"] = json!("x86_64");
    output["version"] = json!("0.1.6");
    let text = serde_json::to_string_pretty(&output).unwrap();
    assert!(!text.contains("CANARY"));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../website/feedback/fixtures")
        .join(format!("{name}.json"));
    let expected: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(output, expected);
}
#[tokio::test]
async fn shared_v2_snapshots() {
    let (d, raw) = curtain();
    let (panel, mut cx) = collect(
        &d,
        &raw,
        vec![
            row(2, 2, json!(60)),
            row(2, 6, json!(0)),
            row(2, 3, json!(1)),
            row(2, 4, json!(0)),
            row(5, 1, json!(87)),
            row(5, 2, json!(0)),
        ],
        "curtain",
    )
    .await;
    cx.sample.layout = Some("compact".into());
    let v = snapshot(&d, Some(&panel), Some(&raw), cx);
    golden("curtain", v.clone());
    for (s, p, expected) in [
        (2, 2, 60),
        (2, 6, 0),
        (2, 3, 1),
        (2, 4, 0),
        (5, 1, 87),
        (5, 2, 0),
    ] {
        assert_eq!(property(&v, s, p)["cachedValue"], expected, "{s}/{p}");
    }
    let d = device(
        "chuangmi.plug.212a01",
        "urn:miot-spec-v2:device:outlet:0000A002:chuangmi-212a01:1",
    );
    let raw = json!({"type":d.spec_type,"services":[service(5,"power-consumption",vec![prop(6,"electric-power","watt",false)])]});
    let (panel, cx) = collect(&d, &raw, vec![row(5, 6, json!(1625))], "outlet").await;
    let v = snapshot(&d, Some(&panel), Some(&raw), cx);
    golden("outlet", v.clone());
    assert_eq!(property(&v, 5, 6)["cachedValue"], 1625);
    assert_eq!(property(&v, 5, 6)["meter"]["divisor"], 100.0);
    let d = device(
        "mijia.camera.v3",
        "urn:miot-spec-v2:device:camera:0000A01C:mijia-v3:1",
    );
    let mut cx = Context {
        region: Some("cn".into()),
        shared: Some(false),
        virtual_shared: Some(false),
        ..Default::default()
    };
    cx.sample.template = Some("camera".into());
    cx.sample.camera = json!({"protocol":1,"branch":"miss","stage":"cloudPlaylist","route":"cloud","transport":"https",
        "businessCode":403,"kind":"videoCloudLiveDenied","videoOnly":true,
        "priorError":{"stage":"transport","protocol":1,"route":"punch","networkPath":"crossSubnet","phase":"directory","ip":"192.0.2.33"},
        "cloudRead":{"phase":"http","attempts":1,"httpStatus":403,"elapsedMs":320,"url":"CANARY"},
        "timeline":[{"stage":"requested","ms":0},{"stage":"cloudReceipt","ms":420}],
        "networkPackets":0,"identities":{"device":"CANARY"},"summary":"CANARY"});
    golden("camera", snapshot(&d, None, None, cx));
}
#[tokio::test]
async fn missing_refused_null_malformed_and_unrequested_are_distinct() {
    let (d, mut raw) = curtain();
    raw["services"][0]["properties"]
        .as_array_mut()
        .unwrap()
        .push(prop(99, "temperature", "celsius", false));
    let mut refused = row(5, 1, Value::Null);
    refused["code"] = json!(-1);
    let mut fallback = row(5, 2, json!(1));
    fallback["code"] = json!(-704010000);
    let (mut panel, cx) = collect(
        &d,
        &raw,
        vec![
            row(2, 2, json!(255)),
            row(2, 6, json!("CANARY")),
            row(2, 3, Value::Null),
            refused,
            fallback,
        ],
        "curtain",
    )
    .await;
    panel.services[1].properties[1].last_reported = Some(crate::models::ReportedValue {
        value: json!("CANARY-reported"),
        updated_at: None,
        retrieved_at: 0,
    });
    let v = snapshot(&d, Some(&panel), Some(&raw), cx);
    assert_eq!(property(&v, 2, 2)["valueState"], "outOfRange");
    assert_eq!(property(&v, 2, 6)["valueState"], "typeMismatch");
    assert_eq!(property(&v, 2, 3)["valueState"], "null");
    assert_eq!(property(&v, 2, 4)["readStatus"], "error");
    assert!(property(&v, 2, 4).get("code").is_none());
    assert_eq!(property(&v, 2, 99)["readStatus"], "unread");
    assert_eq!(property(&v, 5, 1)["code"], -1);
    assert_eq!(property(&v, 5, 2)["readStatus"], "reportedFallback");
    assert_eq!(property(&v, 5, 2)["code"], -704010000);
    assert!(!v.to_string().contains("cachedValue") && !v.to_string().contains("CANARY"));
}
#[tokio::test]
async fn no_projection_or_unverified_reading_and_no_receipt_from_cache() {
    let (d, raw) = curtain();
    let (mut panel, mut cx) = collect(
        &d,
        &raw,
        vec![row(2, 2, json!(12)), row(2, 6, json!(35))],
        "curtain",
    )
    .await;
    panel.services[0].properties[0].value = Some(json!(40));
    let v = snapshot(&d, Some(&panel), Some(&raw), cx);
    assert!(property(&v, 2, 2).get("cachedValue").is_none());
    cx = Context::default();
    let v = snapshot(&d, Some(&panel), Some(&raw), cx);
    assert_eq!(v["panelSource"], "specCache");
    assert!(v["uiTemplate"].is_null());
    assert!(v.get("homeShared").is_none() && v.get("virtualShared").is_none());
    assert!(!v.to_string().contains("cachedValue"));
    assert_eq!(property(&v, 2, 6)["readStatus"], "unread");
    let v = snapshot(
        &d,
        Some(&panel),
        None,
        Context {
            live: true,
            ..Default::default()
        },
    );
    assert_eq!(property(&v, 2, 2)["vendorExtension"], true);
}
#[test]
fn embedded_addresses_are_never_sent_in_models_or_spec_types() {
    for address in [
        "AaBbCcDdEeFf",
        "aa-bb-cc-dd-ee-ff",
        "AA_BB_CC_DD_EE_FF",
        "aa-bb_cc-dd_ee-ff",
        "aabb-ccdd-eeff",
    ] {
        let model = format!("test.camera.cam_{address}_pro");
        let urn = format!("urn:miot-spec-v2:device:camera:0000A01C:cam-{address}:1");
        let d = device(&model, &urn);
        let result = snapshot(&d, None, None, Context::default());
        assert_eq!(result["model"], "unknown");
        assert!(result["specType"].is_null());
        assert!(!result.to_string().contains(address));
    }
    assert!(!snapshot::public_model("test.camera.camaabbccddeeffpro"));
    assert!(!snapshot::public_model("aabb.ccdd.eeff"));
}

#[test]
fn draft_previews_are_isolated_and_released_on_identity_or_home_change() {
    let (mut state, _, a) = crate::state::tests::light_modes_context();
    let mut b = a.clone();
    b.did = "second-device".into();
    state.devices.push(b.clone());
    let reserve = |state: &mut Inner, d: &Device, id: &str| {
        reserve_preview(state, d, id).unwrap();
        let entry = state.feedback.get_mut(id).unwrap();
        entry.snapshot = json!({"online": d.online});
        entry.cancel.clone()
    };
    let old = reserve(&mut state, &a, "first");
    let other = reserve(&mut state, &b, "other");
    assert!(!old.is_cancelled());
    assert!(reserve_preview(&mut state, &b, "first").is_err());
    assert_eq!(state.feedback.len(), 2);
    let mut offline = a.clone();
    offline.online = false;
    inventory_state::retain_matching_panels(&mut state, &[offline, b.clone()]);
    assert_eq!(state.feedback["first"].snapshot["online"], a.online);
    let new = reserve(&mut state, &a, "next");
    assert!(old.is_cancelled());
    assert!(!other.is_cancelled());
    let mut replaced = a.clone();
    replaced.owner_id = Some("different-owner".into());
    inventory_state::retain_matching_panels(&mut state, &[replaced, b.clone()]);
    assert!(new.is_cancelled());
    assert!(!other.is_cancelled());
    let mut shared = b.clone();
    shared.room_id = crate::models::SHARED_DEVICES_ROOM_ID.into();
    inventory_state::retain_matching_panels(&mut state, &[a, shared]);
    assert!(other.is_cancelled());
    let last = reserve(&mut state, &b, "last");
    state.clear_home();
    assert!(state.feedback.is_empty() && last.is_cancelled());
}

#[test]
fn models_and_public_versions() {
    for m in [
        "qushui.bed.001",
        "limi.camera.11",
        "090615.switch.ak03",
        "xiaomi.watch.band1A",
        "X-y.1a.2",
    ] {
        assert!(snapshot::public_model(m));
    }
    for m in [
        "a.12.b",
        "192.0.2.1",
        "a.camera.123456789",
        "a.sensor.AA-BB-CC-DD-EE-FF",
        "aa.camera.token",
        "x.y.key",
    ] {
        assert!(!snapshot::public_model(m));
    }
    for f in ["4.0.9", "4.0.9_0010", "5.3.1.0383", "v4.0.9_0010.0012"] {
        assert!(snapshot::firmware(f));
    }
    for f in ["192.0.2.1", "v1.2.3.0001", "4.5.8 prose", "123456789.2.3"] {
        assert!(!snapshot::firmware(f));
    }
    assert!(snapshot::public_urn(
        "urn:miot-spec-v2:device:camera:0000A01C:limi-11:2:00000001",
        "device"
    ));
    for model in ["abc.camera.xy", "abc.cateye.xy"] {
        assert!(snapshot::camera_eligible(&device(model, ""), None));
    }
    for kind in ["video-doorbell", "doorbell"] {
        assert!(snapshot::camera_eligible(
            &device("abc.other.xy", ""),
            Some(&format!("urn:miot-spec-v2:device:{kind}:0000A000:test:1"))
        ));
    }
}

#[tokio::test]
async fn budget_prioritizes_a_late_control_over_extension_choices() {
    let (d, mut raw) = curtain();
    let choices: Vec<_> = (0..128)
        .map(|n| json!({"value":n,"description":"CANARY"}))
        .collect();
    let bulky = (1..=350)
        .map(|id| {
            let mut item = prop(id, "CANARY", "none", true);
            item["value-list"] = json!(choices);
            item
        })
        .collect();
    raw["services"]
        .as_array_mut()
        .unwrap()
        .insert(0, service(6, "CANARY", bulky));
    let (panel, cx) = collect(&d, &raw, vec![row(2, 2, json!(60))], "curtain").await;
    let v = snapshot(&d, Some(&panel), Some(&raw), cx);
    assert_eq!(v["truncated"], true);
    assert!(v.to_string().len() <= 512000);
    assert!(!v.to_string().contains("CANARY"));
    assert_eq!(property(&v, 2, 2)["cachedValue"], 60);
}

#[tokio::test]
async fn failed_batch_conflicting_units_and_duplicate_meter_channels_do_not_reuse_values() {
    let (d, mut raw) = curtain();
    raw["services"][0]["properties"][0]["unit"] = json!("watt");
    let (panel, mut cx) = collect(
        &d,
        &raw,
        vec![row(2, 2, json!(60)), row(2, 6, json!(12))],
        "curtain",
    )
    .await;
    cx.sample.reads.get_mut(&(2, 6)).unwrap().failed = true;
    let v = snapshot(&d, Some(&panel), Some(&raw), cx);
    assert_eq!(property(&v, 2, 6)["readStatus"], "error");
    assert!(!v.to_string().contains("cachedValue"));
    let d = device(
        "fixture.plug.multi",
        "urn:miot-spec-v2:device:outlet:0000A002:fixture-multi:1",
    );
    let raw = json!({"type":d.spec_type,"services":[
        service(3,"power-consumption",vec![prop(2,"electric-power","watt",false)]),
        service(4,"power-consumption",vec![prop(2,"electric-power","watt",false)])]});
    let (panel, cx) = collect(
        &d,
        &raw,
        vec![row(3, 2, json!(32)), row(4, 2, json!(47))],
        "outlet",
    )
    .await;
    let v = snapshot(&d, Some(&panel), Some(&raw), cx);
    for s in [3, 4] {
        assert!(property(&v, s, 2).get("meter").is_none());
        assert!(property(&v, s, 2).get("cachedValue").is_none());
    }
}

#[tokio::test]
async fn a_matching_slug_alone_never_grants_a_value() {
    let (d, mut raw) = curtain();
    raw["services"][0]["properties"][0]["type"] =
        json!("urn:miot-spec-v2:property:target-position:00009999:fixture:1");
    raw["services"][0]["properties"][1]["type"] =
        json!("urn:miot-spec-v2:property:temperature:00000020:fixture:1");
    raw["services"][0]["properties"][1]["unit"] = json!("celsius");
    let (panel, cx) = collect(
        &d,
        &raw,
        vec![row(2, 2, json!(10)), row(2, 6, json!(18))],
        "curtain",
    )
    .await;
    let v = snapshot(&d, Some(&panel), Some(&raw), cx);
    assert_eq!(property(&v, 2, 2)["vendorExtension"], true);
    assert_eq!(property(&v, 2, 6)["vendorExtension"], false);
    assert!(!v.to_string().contains("cachedValue"));
}

#[tokio::test]
async fn whole_batch_failure_discards_the_prior_confirmation() {
    let (inner, cloud, d) = crate::state::tests::light_modes_context();
    let state = AppState::with_session(Some(cloud), None).unwrap();
    let generation = inner.generation;
    *state.inner.lock().await = inner;
    let result = observations::track_panel_reads(&state, "a", generation, &d.did, async {
        observations::note_batch(&[json!({"siid":2,"piid":1})]);
        Err(AppError::new("timeout", "CANARY", false))
    })
    .await;
    assert!(result.is_err());
    let summary = state.inner.lock().await.diagnostics.get(&d);
    assert!(summary.reads[&(2, 1)].failed);
    assert!(summary.reads[&(2, 1)].direct.is_none());
}

#[tokio::test]
async fn nested_readback_records_once_and_ignores_replaced_targets() {
    let (inner, cloud, d) = crate::state::tests::light_modes_context();
    let state = AppState::with_session(Some(cloud), None).unwrap();
    let generation = inner.generation;
    *state.inner.lock().await = inner;
    let submit = || {
        state.with_ui_control(
            "a",
            generation,
            &d.did,
            Box::pin(async {
                crate::state::ui_control::record(2, 1, json!(true), vec![]).await;
                Ok(())
            }),
        )
    };
    submit().await.unwrap();
    let confirm = |replace| {
        state.with_ui_readback(
            "a",
            generation,
            &d.did,
            vec!["2:1".into()],
            Box::pin(async move {
                if replace {
                    submit().await?;
                }
                Err::<(), _>(AppError::device(-123))
            }),
        )
    };
    let result = state
        .with_ui_readback(
            "a",
            generation,
            &d.did,
            vec!["2:1".into()],
            Box::pin(confirm(false)),
        )
        .await;
    let err = result.unwrap_err();
    assert_eq!(err.device_business_code, Some(-123));
    assert!(!serde_json::to_string(&err)
        .unwrap()
        .contains("feedbackHandled"));
    submit().await.unwrap();
    assert!(confirm(true).await.is_err());
    let errors = state.inner.lock().await.diagnostics.get(&d).errors();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["businessCode"], -123);
    assert_eq!(errors[0]["piid"], 1);
}
