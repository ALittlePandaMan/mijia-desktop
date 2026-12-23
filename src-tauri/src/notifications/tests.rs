use super::{catalog::*, rules::*, *};
use serde_json::json;

#[path = "catalog_tests.rs"]
mod catalog_tests;

#[test]
fn offline_public_matrix() {
    let Ok(dir) = std::env::var("MIJIA_NOTIFICATION_AUDIT") else {
        return;
    };
    let path = std::path::Path::new(&dir);
    use std::io::{BufRead, Write};
    let mut out =
        std::io::BufWriter::new(std::fs::File::create(path.join("scan-output.ndjson")).unwrap());
    let mut models = std::collections::HashSet::new();
    let recovered = std::fs::read_to_string(path.join("recovered-models.txt")).unwrap();
    let recovered = recovered
        .split_whitespace()
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(recovered.len(), 44);
    let mut supported = std::collections::HashSet::new();
    let mut eligible = std::collections::HashSet::new();
    let mut cameras = std::collections::HashSet::new();
    let mut camera_specs = 0;
    let mut routers = std::collections::HashSet::new();
    let mut n = 0;
    for line in
        std::io::BufReader::new(std::fs::File::open(path.join("scan-input.ndjson")).unwrap())
            .lines()
    {
        let (m, t, v): (String, String, serde_json::Value) =
            serde_json::from_str(&line.unwrap()).unwrap();
        let mut events = compile(&m, &t, &v, None);
        if t.contains(":camera:") && events.iter().any(|s| s.kind == Kind::Camera) {
            cameras.insert(m.clone());
            camera_specs += 1;
        }
        if events.iter().any(|s| s.kind == Kind::Router) {
            assert!(t.contains(":router:"));
            assert_eq!(
                events.iter().filter(|s| s.kind == Kind::Router).count(),
                2,
                "{m} {t}"
            );
            routers.insert(m.clone());
        }
        for s in &events {
            if let Kind::Routed(details) = &s.kind {
                assert!(
                    details.values().all(|d| !d.ends_with("完成")),
                    "{m} {}",
                    s.id
                );
                assert_eq!(details.len(), s.event_routes.len());
            }
            for r in &s.event_routes {
                assert!(
                    v["services"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|svc| svc["iid"] == r.siid
                            && svc["events"]
                                .as_array()
                                .is_some_and(|es| es.iter().any(|e| e["iid"] == r.eiid))),
                    "{m}: {}",
                    s.id
                );
            }
            assert!(s.iid > 0 && s.siid > 0);
            if health_device(t.split(':').nth(3).unwrap()) {
                let service = v["services"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|svc| svc["iid"] == s.siid)
                    .unwrap();
                assert!(
                    matches!(
                        service["type"].as_str().unwrap().split(':').nth(3),
                        Some("battery" | "single-use-battery")
                    ),
                    "{m}: {}",
                    s.id
                );
            }
            assert!(
                !s.label.is_empty() && !s.label.contains(" · "),
                "{m}: {}",
                s.label
            );
        }
        let labels = events
            .iter()
            .map(|s| &s.label)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(labels.len(), events.len(), "ambiguous labels: {m} {t}");
        match m.as_str() {
            "bkxh.sensor_gas.s2" => assert!(events
                .iter()
                .any(|s| s.id == "2.1016.event" && s.event_iid == Some(1016))),
            "xiaomi.ysj.gxj" => assert_eq!(
                events.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(),
                ["杀菌完成", "缺水", "制水完成", "自检完成"]
            ),
            "xiaomi.vacuum.d103cn" => {
                assert!(events.iter().any(|s| s.id == "18.1.limit"));
                assert!(events.iter().any(|s| s.siid == 4
                    && s.kind == Kind::Completion
                    && s.event_routes.len() == 3));
            }
            "chuangmi.camera.046b02" => assert_eq!(
                events.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(),
                [
                    "画面移动",
                    "检测到人形",
                    "有人进入围栏",
                    "有人离开围栏",
                    "有人穿越围栏",
                    "检测到越界"
                ]
            ),
            "chuangmi.camera.046d02" => assert_eq!(
                events.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(),
                ["画面移动", "检测到人形", "检测到较大声响"]
            ),
            "qazwsx.camera.y0412" | "mijia.camera.v3" => {
                assert!(events.is_empty())
            }
            _ => {}
        }
        events.sort_by_key(|s| s.id.clone());
        assert!(events.windows(2).all(|p| p[0].id != p[1].id));
        writeln!(out, "{}", json!([m, t, events])).unwrap();
        if !events.is_empty() {
            eligible.insert(m.clone());
            if recovered.contains(m.as_str()) {
                supported.insert(m.clone());
            }
        }
        models.insert(m);
        n += 1;
    }
    assert_eq!((models.len(), n), (15332, 16684));
    assert_eq!(
        recovered.iter().filter(|m| models.contains(**m)).count(),
        43
    );
    assert_eq!((cameras.len(), camera_specs), (146, 214));
    assert_eq!(eligible.len(), 4817);
    assert_eq!(routers.len(), 19);
    assert_eq!(supported.len(), 23);
    for model in [
        "yeelink.light.light3",
        "xiaomi.curtain.acn009",
        "xiaomi.tv.mih1",
        "yeelink.switch.ylsw6",
    ] {
        assert!(!supported.contains(model), "{model}");
    }
    for model in [
        "xiaomi.ysj.gxj",
        "qmi.plug.psv3",
        "zimi.mosq.v2",
        "adp.robot.ad",
        "xiaomi.router.rn02",
        "xiaomi.router.rd08",
        "linp.sensor_occupy.hb01",
        "madv.cateye.mi3iot",
        "chuangmi.camera.81ac1",
    ] {
        assert!(supported.contains(model));
    }
}
#[test]
fn transition_filter_and_rearming() {
    let mut e = Engine::default();
    let mut s = Signal {
        id: "a".into(),
        label: "温度".into(),
        source: "".into(),
        unit: "°C".into(),
        range: Some([0., 100.]),
        event_iid: None,
        event_routes: vec![],
        low: None,
        high: None,
        siid: 2,
        iid: 1,
        kind: Kind::Threshold(1.),
        readable: true,
    };
    let rule = Selection {
        event: "a".into(),
        high: Some(30.),
        ..Default::default()
    };
    assert!(rule.validate(&s));
    let report = |time, value| Report {
        index: 0,
        instant: false,
        time,
        value,
        ..Default::default()
    };
    for (idx, v) in [31., 29., 30., 29.5, 30., 28., 31.].into_iter().enumerate() {
        assert_eq!(
            e.check(
                "a".into(),
                &s,
                &rule,
                &report(idx as u64 + 1, json!(v)),
                12,
                1
            )
            .is_some(),
            matches!(idx, 2 | 6)
        );
    }
    s.kind = Kind::State(vec![json!(1)], vec![json!(0)]);
    for (t, v) in [(1, 0), (2, 2), (3, 1), (4, 1), (5, 0), (6, 1), (4, 0)] {
        assert_eq!(
            e.check("b".into(), &s, &rule, &report(t, json!(v)), 10, 1)
                .is_some(),
            matches!(t, 3 | 6)
        );
    }
    s.kind = Kind::Event;
    for i in [100, 101, 102] {
        assert!(e
            .check("ring".into(), &s, &rule, &report(i, json!(null)), i, 1)
            .is_some())
    }
    let mut r = report(103, json!(null));
    r.retained = true;
    assert!(e.check("ring".into(), &s, &rule, &r, 103, 1).is_none());
    s.kind = Kind::Camera;
    for (index, notify) in [(0, true), (1, true), (1, false)] {
        let mut lens = report(100, json!(null));
        lens.index = index;
        assert_eq!(
            e.check("dual".into(), &s, &rule, &lens, 100, 1).is_some(),
            notify
        );
    }
    for (key, t, notify) in [
        ("cam1", 100, true),
        ("cam1", 101, false),
        ("cam2", 101, true),
        ("cam1", 60100, true),
        ("cam1", 60100, false),
    ] {
        assert_eq!(
            e.check(key.into(), &s, &rule, &report(t, json!(null)), t, 1)
                .is_some(),
            notify
        )
    }
}
#[test]
fn independent_settings() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("notifications-v1.json");
    let mut f = File::read(&path).unwrap();
    assert!(f.current().is_none());
    f.active = "scope1".into();
    f.accounts.insert(
        "scope1".into(),
        Preferences {
            enabled: true,
            rules: vec![Selection::default()],
            ..Default::default()
        },
    );
    f.save(&path).unwrap();
    assert!(File::read(&path).unwrap().current().is_some());
    let mut only_online = enabled_file(true);
    only_online.accounts.get_mut("a").unwrap().rules[0].event = "online".into();
    only_online.save(&path).unwrap();
    assert!(!worker::allowed(&File::read(&path).unwrap(), true));
    only_online
        .accounts
        .get_mut("a")
        .unwrap()
        .rules
        .push(fake_rule());
    only_online.save(&path).unwrap();
    assert_eq!(
        File::read(&path).unwrap().current().unwrap().rules,
        [fake_rule()]
    );
    f.active = "scope2".into();
    assert!(f.current().is_none());
    for data in [b"{".to_vec(), vec![0; 2_097_153]] {
        std::fs::write(&path, data).unwrap();
        assert!(File::read(&path).is_err())
    }
}

fn fake_rule() -> Selection {
    Selection {
        home: "house".into(),
        device: "unit".into(),
        event: "2.1.yes".into(),
        ..Default::default()
    }
}
fn enabled_file(background: bool) -> File {
    let mut file = File {
        owner: std::env::current_exe().unwrap(),
        active: "a".into(),
        ..Default::default()
    };
    file.accounts.insert(
        "a".into(),
        Preferences {
            enabled: true,
            background,
            rules: vec![fake_rule()],
            ..Default::default()
        },
    );
    file
}
#[test]
fn disable_with_pending_edits_requires_the_same_account_and_owner() {
    let mut f = enabled_file(false);
    // The first new rule may still be queued when the user disables notifications.
    f.accounts.get_mut("a").unwrap().rules.clear();
    assert!(f.editing("a"));
    assert!(!f.editing("b"));
    f.accounts.get_mut("a").unwrap().enabled = false;
    assert!(!f.editing("a"));
    assert!(!worker::allowed(&f, true));
    f.accounts.get_mut("a").unwrap().enabled = true;
    f.owner = "other.exe".into();
    assert!(!f.editing("a"));
}
#[test]
fn version_channel_vendor_and_health_guards() {
    let typ = "urn:miot-spec-v2:device:magnet-sensor:0000A016:fixture:2";
    let service = |i| {
        json!({"iid":i,"type":"urn:miot-spec-v2:service:magnet-sensor:00007827:fixture:2","properties":[
        {"iid":1,"type":"urn:miot-spec-v2:property:contact-state:0000007C:fixture:2","access":["read","notify"],"format":"bool"},
        {"iid":2,"type":"urn:private-spec:property:contact-state:0000007C:fixture:2","access":["notify"],"format":"bool"},
        {"iid":3,"type":"urn:miot-spec-v2:property:contact-state:0000007C:fixture:2","access":["read"],"format":"bool"}
        ]})
    };
    let mut spec = json!({"type":typ,"services":[service(2),service(3)]});
    assert!(compile("x", &typ.replace(":2", ":1"), &spec, None).is_empty());
    let capabilities = compile("x", typ, &spec, Some(2));
    assert_eq!(capabilities.len(), 2);
    assert_eq!(compile("x", typ, &spec, None).len(), 4);
    let d = directory::Entry {
        artwork: None,
        id: "unit".into(),
        name: "测试".into(),
        signals: capabilities,
        did: "physical".into(),
        room: "".into(),
        room_id: "".into(),
        target: "member".into(),
        home: "1".into(),
    };
    let mut dir = directory::Directory {
        homes: vec![directory::House {
            id: "house".into(),
            name: "共享设备".into(),
            devices: vec![d],
        }],
        incomplete: false,
    };
    let mut pref = enabled_file(true).current().unwrap().clone();
    // The same legacy 2.1.yes ID is valid on a contact sensor, but has
    // no binding on an ordinary light or a device with unrelated alerts.
    let mut retired = dir.clone();
    retired.homes[0].devices[0].signals.clear();
    assert!(retired.bindings(&pref).is_empty());
    assert_eq!(dir.bindings(&pref)[0].signal.label, "门窗已关闭");
    pref.rules.push(fake_rule());
    let mut alias = dir.homes[0].clone();
    alias.id = "shared".into();
    alias.devices[0].home = crate::models::SHARED_DEVICES_HOME_ID.into();
    alias.devices[0].target = "shared-view".into();
    dir.homes.push(alias);
    let mut page = dir.clone();
    let mut shared: crate::models::Device = serde_json::from_value(json!({
        "did":"shared-view","model":"fixture.sensor","name":"测试","online":true,
        "roomId":crate::models::SHARED_DEVICES_ROOM_ID,"roomName":"共享设备",
        "icon":"list.png"
    }))
    .unwrap();
    shared.split_route = Some(crate::models::SplitRoute {
        parent_did: "physical".into(),
        service_iid: 2,
    });
    for home in &mut page.homes {
        home.devices[0].artwork = Some(directory::Artwork::from(&shared));
    }
    shared.custom_icon = Some("selected.png".into());
    shared.product_icon = Some("product.png".into());
    page.apply_inventory(&[shared]);
    assert_eq!(page.homes.len(), 2);
    let row = json!(page.homes[1].devices[0]);
    assert_eq!(row["artwork"]["customIcon"], "selected.png");
    assert_eq!(row["artwork"]["productIcon"], "product.png");
    assert_eq!(row["artwork"]["icon"], "list.png");
    assert!(!row.to_string().contains("physical") && !row.to_string().contains("shared-view"));
    assert!(json!(page.homes[0].devices[0])["artwork"]["customIcon"].is_null());
    page.apply_inventory(&[]);
    assert_eq!(page.homes.len(), 1);
    assert_eq!(page.homes[0].id, "house");
    pref.rules.push(Selection {
        home: "shared".into(),
        ..fake_rule()
    });
    assert_eq!(dir.bindings(&pref).len(), 1);
    dir.homes.remove(0);
    let remaining = dir.bindings(&pref);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].selection.home, "shared");
    assert!(!serde_json::to_string(&dir).unwrap().contains("physical"));
    dir.homes.clear();
    assert!(dir.bindings(&pref).is_empty());
    let health = typ.replace("magnet-sensor", "scale");
    spec["type"] = json!(health);
    spec["services"].as_array_mut().unwrap().push(json!({"iid":4,"type":"urn:miot-spec-v2:service:battery:00007805:fixture:2","properties":[{"iid":1,"type":"urn:miot-spec-v2:property:battery-level:00000014:fixture:2","access":["notify"],"format":"uint8","value-range":[0,100,1],"unit":"percentage"}]}));
    let values = compile("x", &health, &spec, None);
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].low, Some(10.));
}
#[test]
fn baseline_reconnect_and_history() {
    let mut engine = Engine::default();
    let s = Signal {
        id: "a".into(),
        siid: 2,
        iid: 3,
        kind: Kind::State(vec![json!(true)], vec![json!(false)]),
        readable: true,
        label: "有人".into(),
        unit: "".into(),
        source: "miot-property".into(),
        low: None,
        high: None,
        range: None,
        event_iid: None,
        event_routes: vec![],
    };
    for (i, (time, v, expected)) in [
        (1, false, false),
        (200, true, false),
        (201, false, false),
        (202, true, true),
        (201, false, false),
        (203, true, false),
        (204, false, false),
        (205, true, false),
        (206, false, false),
        (207, true, true),
    ]
    .into_iter()
    .enumerate()
    {
        if time == 205 {
            engine.reconnect()
        }
        let report = Report {
            index: 0,
            instant: false,
            time,
            value: json!(v),
            ..Default::default()
        };
        assert_eq!(
            engine
                .check("sensor".into(), &s, &fake_rule(), &report, 210, 100)
                .is_some(),
            expected,
            "report {i}"
        );
    }
    let mut failures = 0;
    for seconds in [1, 2, 4, 8, 16, 32, 64, 128, 128] {
        let at = tokio::time::Instant::now();
        let delay = worker::backoff(&mut failures) - at;
        assert!(delay.as_millis() >= (seconds * 1000) && delay.as_millis() < seconds * 1000 + 900);
    }
}
#[test]
fn native_registration_and_single_use_private_launch() {
    use std::{
        cell::RefCell,
        io,
        time::{Duration, Instant},
    };
    #[derive(Default)]
    struct Fake(RefCell<String>);
    impl Platform for Fake {
        fn register(&self, _: bool, _: bool) -> io::Result<()> {
            unreachable!()
        }
        fn send(&self, xml: &str) -> io::Result<()> {
            if self.0.borrow().as_str() == "fail" {
                return Err(io::Error::other("notification mock"));
            }
            *self.0.borrow_mut() = xml.to_string();
            Ok(())
        }
    }
    let fake = Fake::default();
    let mut table = native::Tokens::default();
    for (private, expired) in [(false, false), (true, false), (true, true)] {
        let (_, xml) = table.prepare(&fake_rule(), "玄关<&>", "打开", private);
        let expected = if private {
            "<text>收到一条设备通知</text>"
        } else {
            "<text>玄关&lt;&amp;&gt;</text><text>打开</text>"
        };
        assert!(xml.contains(&format!(
            r#"<binding template="ToastGeneric">{expected}</binding>"#
        )));
        let launch = xml
            .split("launch=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let id = native::token(launch).unwrap();
        assert!(!launch.contains("unit") && !launch.contains("house"));
        assert!(native::token(&format!("{launch}/extra")).is_none());
        let now = Instant::now() + Duration::from_secs(if expired { 3601 } else { 0 });
        assert_eq!(table.consume_at(&id, now).is_some(), !expired);
        assert!(table.take(&id).is_none());
    }
    let shared = coordinator::Shared::new(&enabled_file(false));
    *fake.0.borrow_mut() = "fail".into();
    delivery::record(
        &shared,
        1,
        delivery::send_notice(&shared, &fake, &fake_rule(), "开关", "已开启", true),
    );
    shared.state("connected");
    assert_eq!(shared.status(), "deliveryFailed");
    shared.state("partial");
    assert_eq!(shared.status(), "deliveryFailed");
    fake.0.borrow_mut().clear();
    delivery::record(
        &shared,
        2,
        delivery::send_notice(&shared, &fake, &fake_rule(), "开关", "已关闭", true),
    );
    assert_eq!(shared.status(), "partial");
    let mut keys = std::collections::BTreeMap::new();
    let assets = tempfile::tempdir().unwrap();
    for (exe, on, background) in [
        (r"C:\first.exe", true, true),
        (r"C:\moved.exe", true, true),
        (r"C:\moved.exe", true, false),
        (r"C:\moved.exe", false, false),
    ] {
        keys.clear();
        native::register_with(exe, background, on, assets.path(), |_, key, value| {
            keys.insert(key.to_string(), value.map(str::to_string));
            Ok(())
        })
        .unwrap();
        if on {
            let icon = std::path::Path::new(keys["IconUri"].as_deref().unwrap());
            assert_eq!(icon.parent(), Some(assets.path()));
            assert_eq!(icon.extension().unwrap(), "png");
            let png = include_bytes!("../../icons/128x128.png");
            assert_eq!(std::fs::read(icon).unwrap(), png);
            assert!(keys[""]
                .as_deref()
                .unwrap()
                .starts_with(&format!("\"{exe}\" ")));
            if exe == r"C:\first.exe" {
                // A stale or damaged file gets replaced on registration.
                std::fs::write(icon, vec![0; png.len()]).unwrap();
            }
        } else {
            assert!(!keys.contains_key("IconUri"));
        }
        assert_eq!(
            keys["MiJiaDesktopNotifications"]
                .as_deref()
                .is_some_and(|cmd| cmd.ends_with("--notification-worker")),
            on && background
        );
    }
}
#[test]
fn desktop_permissions_and_exit_paths() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION,
    };
    assert!(native::closing(WM_CLOSE, 0) && native::closing(WM_ENDSESSION, 1));
    assert!(!native::closing(WM_ENDSESSION, 0) && !native::closing(WM_QUERYENDSESSION, 1));
    for (name, text) in [
        ("main", include_str!("../../capabilities/main.json")),
        ("widget", include_str!("../../capabilities/widgets.json")),
        ("mini", include_str!("../../capabilities/camera-mini.json")),
        ("monitor", include_str!("../../capabilities/monitor.json")),
    ] {
        let data: Value = serde_json::from_str(text).unwrap();
        assert_eq!(
            data["permissions"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| v
                    .as_str()
                    .is_some_and(|p| p.starts_with("device-notifications:")))
                .count(),
            if name == "main" { 5 } else { 0 }
        );
    }
    let mut f = enabled_file(false);
    assert!(worker::allowed(&f, true));
    assert!(!worker::allowed(&f, false));
    f.paused = true;
    assert!(!worker::allowed(&f, true));
    f.paused = false;
    f.accounts.get_mut("a").unwrap().enabled = false;
    assert!(!worker::allowed(&f, true));
    assert!(worker::allowed(&enabled_file(true), false));
}
#[test]
fn editing_another_home_preserves_saved_rules_and_active_subscription_time() {
    let typ = "urn:miot-spec-v2:device:magnet-sensor:0000A016:fixture:2";
    let spec = json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:magnet-sensor:00007827:fixture:2","properties":[
        {"iid":1,"type":"urn:miot-spec-v2:property:contact-state:0000007C:fixture:2","access":["read","notify"],"format":"bool"}
    ]}]});
    let homes = ["house", "other"].map(|home| directory::House {
        id: home.into(),
        name: "我的家".into(),
        devices: vec![directory::Entry {
            artwork: None,
            id: "unit".into(),
            name: "门窗".into(),
            signals: compile("x", typ, &spec, None),
            did: format!("device-{home}"),
            room: "客厅".into(),
            room_id: "1".into(),
            target: "member".into(),
            home: home.into(),
        }],
    });
    let dir = directory::Directory {
        homes: homes.into(),
        incomplete: false,
    };
    let mut active = std::collections::HashMap::new();
    let mut file = enabled_file(true);
    worker::activate(&mut active, &dir.bindings(file.current().unwrap()), 10);
    file.accounts.get_mut("a").unwrap().rules.push(Selection {
        home: "other".into(),
        ..fake_rule()
    });
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("notifications-v1.json");
    file.save(&path).unwrap();
    let saved = File::read(&path).unwrap();
    worker::activate(&mut active, &dir.bindings(saved.current().unwrap()), 20);
    assert_eq!(active.len(), 2);
    for (binding, since) in active.values() {
        assert_eq!(
            *since,
            if binding.selection.home == "house" {
                10
            } else {
                20
            }
        );
    }
}

#[tokio::test]
async fn confirmed_cache_only_seeds_new_rules_and_never_emits_an_alert() {
    use directory::Binding;
    let typ = "urn:miot-spec-v2:device:magnet-sensor:0000A016:fixture:2";
    let spec = json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:magnet-sensor:00007827:fixture:2","properties":[
        {"iid":1,"type":"urn:miot-spec-v2:property:contact-state:0000007C:fixture:2","access":["read","notify"],"format":"bool"}
    ]}]});
    let mut bindings: Vec<_> = compile("fixture", typ, &spec, None)
        .into_iter()
        .map(|signal| Binding {
            selection: Selection {
                event: signal.id.clone(),
                ..fake_rule()
            },
            did: "123".into(),
            signal,
        })
        .collect();
    assert_eq!(bindings.len(), 2);
    let start = 1_800_000_000_000u64;
    let mut engine = Engine::default();
    for (i, (age, code, count, expected)) in [
        (10, 0, 1, true),
        (0, 0, 1, false),
        (901, 0, 1, false),
        (2, 0, 2, false),
        (1, -1, 1, false),
        (3, 0, 1, true),
    ]
    .into_iter()
    .enumerate()
    {
        let now = start + (i as u64) * 60000;
        engine.reconnect();
        let cloud=crate::cloud::Cloud::new(wire_tests::session()).unwrap().with_test_request(move|path,body| {
            assert_eq!(path,"/miotspec/prop/get");
            assert_eq!(body.unwrap(),json!({"datasource":3,"params":[{"did":"123","siid":2,"piid":1}]}));
            let row=json!({"did":123,"siid":2,"piid":1,"value":false,"code":code,"updateTime":now/1000-age});
            Ok(serde_json::Value::Array(vec![row;count]))
        });
        baseline::seed(&mut engine, &cloud, bindings.iter(), now).await;
        let msg = Report {
            time: now + 500,
            value: json!(true),
            ..Default::default()
        };
        for b in &bindings {
            let got = engine.check(b.key(), &b.signal, &b.selection, &msg, msg.time, now);
            assert_eq!(got.is_some(), expected && b.signal.id == "2.1.yes");
        }
    }
    let cloud = crate::cloud::Cloud::new(wire_tests::session())
        .unwrap()
        .with_test_request(|_, _| panic!("notify-only"));
    for b in &mut bindings {
        b.signal.readable = false
    }
    baseline::seed(&mut engine, &cloud, bindings.iter(), start).await;
}

#[tokio::test]
async fn worker_directory_reads_only_selected_homes_and_respects_backoff() {
    use std::sync::Arc;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let cloud=Arc::new(crate::cloud::Cloud::new(wire_tests::session()).unwrap().with_test_request(move|path,payload|{
 match path{
 "/v2/homeroom/gethome_merged"=>Ok(json!({"homelist":[{"id":10,"uid":1,"dids":[]},{"id":20,"uid":1,"dids":[]},{"id":30,"uid":1,"dids":[]}]})),
 "/v2/home/home_device_list"=>{log.lock().unwrap().push(payload.unwrap()["home_id"].as_u64().unwrap());Ok(json!({"device_info":[],"has_more":false}))}
 _=>panic!("unexpected request")
 }
 }));
    let id = scope(&cloud.credentials);
    // Page reads are limited to the selected household. Its cache must
    // never constrain the worker's multi-home subscriptions below.
    let cache = directory::Cache::default();
    for home in ["10", "10", "20"] {
        let keys = [directory::home_key(&id, home, "1")].into();
        Box::pin(cache.get(cloud.clone(), 1, keys)).await.unwrap();
    }
    assert_eq!(std::mem::take(&mut *calls.lock().unwrap()), [10, 20]);
    let p = Preferences {
        enabled: true,
        rules: ["10", "30"]
            .map(|home| Selection {
                home: hash((&id, home, "1")),
                ..fake_rule()
            })
            .to_vec(),
        ..Default::default()
    };
    let result = Box::pin(directory::read(
        cloud.clone(),
        directory::Filter::Subscribed(&p),
        None,
    ))
    .await
    .unwrap();
    assert!(result.homes.is_empty() && !result.incomplete);
    let mut got = calls.lock().unwrap().clone();
    got.sort();
    assert_eq!(got, [10, 30]);
    let _ = cloud
        .backoff
        .enter(false)
        .unwrap()
        .finish::<()>(Err(AppError::new("rateLimited", "fixture", false)));
    assert!(Box::pin(directory::read(
        cloud.clone(),
        directory::Filter::Subscribed(&p),
        None
    ))
    .await
    .is_err());
    assert_eq!(calls.lock().unwrap().len(), 2);
}
