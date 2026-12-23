//! All sockets bind loopback. No OS proxy lookup, system roots, real login or registration.
use super::{catalog::*, directory::Binding, mqtt::*, proxy, settings::*};
use crate::{
    auth::Credentials,
    network::{Credentials as Basic, Route},
};
use rumqttc::{
    ConnAck, ConnectReturnCode, Packet, Publish, QoS, SubAck, SubscribeReasonCode, UnsubAck,
};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

fn tls() -> (TlsAcceptor, TlsConnector) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let key = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let cert = key.cert.der().clone();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.clone()).unwrap();
    let server = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(key.signing_key.serialize_der()).into(),
        )
        .unwrap();
    let client = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    (Arc::new(server).into(), Arc::new(client).into())
}
pub(super) fn session() -> Credentials {
    Credentials {
        region: "cn".into(),
        user_id: "1".into(),
        c_user_id: "local".into(),
        service_id: "mijia".into(),
        service_token: "fake".into(),
        security: "AAECAwQFBgcICQoLDA0ODw==".into(),
        device_id: "local".into(),
    }
}
#[test]
fn broker_id_stays_local_to_the_desktop_installation_account_and_region() {
    let mut c = session();
    let original = client_id(&c);
    c.service_token = "renewed".into();
    c.c_user_id = "renewed-user".into();
    assert_eq!(client_id(&c), original);
    let mut other = session();
    other.device_id = "other-install".into();
    assert_ne!(client_id(&other), original);
    let mut other = session();
    other.user_id = "2".into();
    assert_ne!(client_id(&other), original);
    let mut other = session();
    other.region = "de".into();
    assert_ne!(client_id(&other), original);
}

fn binding() -> Binding {
    Binding {
        did: "123".into(),
        selection: Default::default(),
        signal: Signal {
            id: "2.1.event".into(),
            kind: Kind::Event,
            readable: false,
            label: "按铃".into(),
            source: "miot-event".into(),
            unit: "".into(),
            siid: 2,
            iid: 1,
            range: None,
            event_iid: None,
            event_routes: vec![],
            low: None,
            high: None,
        },
    }
}
async fn exchange(mode: u8) {
    let (acceptor, client) = tls();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut wire: Wire = Box::new(stream);
        if mode > 0 && mode <= 3 {
            if mode == 3 {
                wire = Box::new(acceptor.accept(wire).await.unwrap());
            }
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(wire.read_u8().await.unwrap());
                assert!(head.len() < 1024)
            }
            let head = String::from_utf8(head).unwrap();
            assert!(head.starts_with("CONNECT 127.0.0.1:8883 HTTP/1.1\r\n"));
            assert_eq!(
                head.contains("Proxy-Authorization: Basic dTpw\r\n"),
                mode != 1
            );
            wire.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
        }
        let mut sock = Socket {
            io: Box::new(acceptor.accept(wire).await.unwrap()),
            buf: Default::default(),
        };
        let Packet::Connect(c) = sock.read().await.unwrap() else {
            panic!()
        };
        let id = c.client_id.strip_prefix("app.xiaomi:").unwrap();
        assert_eq!(id.len(), 30);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(c.client_id, client_id(&session()));
        assert!(c.clean_session);
        assert!(c
            .login
            .is_some_and(|l| l.username == "local" && l.password == "fake"));
        sock.send(Packet::ConnAck(ConnAck::new(
            match mode {
                4 => ConnectReturnCode::NotAuthorized,
                7 => ConnectReturnCode::ServiceUnavailable,
                _ => ConnectReturnCode::Success,
            },
            false,
        )))
        .await
        .unwrap();
        if matches!(mode, 4 | 7) {
            return;
        }
        let Packet::Subscribe(s) = sock.read().await.unwrap() else {
            panic!()
        };
        assert_eq!(s.filters.len(), 2);
        assert!(s
            .filters
            .iter()
            .all(|f| f.path.starts_with("device/123/up/event_")));
        let code = if mode == 5 {
            SubscribeReasonCode::Failure
        } else {
            SubscribeReasonCode::Success(QoS::AtMostOnce)
        };
        let codes = s
            .filters
            .iter()
            .map(|f| {
                if mode == 6 && f.path.contains("_v3/") {
                    SubscribeReasonCode::Failure
                } else {
                    code.clone()
                }
            })
            .collect();
        sock.send(Packet::SubAck(SubAck::new(s.pkid, codes)))
            .await
            .unwrap();
        if mode == 5 {
            return;
        }
        assert!(matches!(sock.read().await.unwrap(), Packet::PingReq));
        sock.send(Packet::PingResp).await.unwrap();
        for (topic, data) in [
            (
                "event_occured/2/1",
                json!({"body":{"did":"123","attrs":[{"key":"event.2.1","value":[],"time":1800000000}]}}),
            ),
            (
                "event_occurred_v3/2/1/0",
                json!({"sndtime":1800000001000u64,"params":{"did":"123","siid":2,"eiid":1,"arguments":[]}}),
            ),
        ] {
            sock.send(Packet::Publish(Publish::new(
                format!("device/123/up/{topic}"),
                QoS::AtMostOnce,
                data.to_string(),
            )))
            .await
            .unwrap();
        }
        let Packet::Unsubscribe(u) = sock.read().await.unwrap() else {
            panic!()
        };
        assert_eq!(u.topics.len(), if mode == 6 { 1 } else { 2 });
        sock.send(Packet::UnsubAck(UnsubAck::new(u.pkid)))
            .await
            .unwrap();
        assert!(matches!(sock.read().await.unwrap(), Packet::Disconnect));
    });
    let endpoint = format!(
        "{}://127.0.0.1:{port}",
        if mode == 3 { "https" } else { "http" }
    );
    let (route, system, target) = match mode {
        1 => (Route::System, Some(endpoint), 8883),
        2 | 3 => (
            Route::Custom {
                address: endpoint,
                credential: Some("test".into()),
                auth: Some(Arc::new(Basic {
                    username: "u".into(),
                    password: String::from("p").into(),
                })),
            },
            None,
            8883,
        ),
        _ => (Route::Direct, None, port),
    };
    let wire = proxy::dial("127.0.0.1", target, route, system, &client)
        .await
        .unwrap();
    let mut mqtt = Mqtt::default();
    let login = mqtt.login(wire, &session()).await;
    if mode == 4 {
        assert_eq!(login, Err(Fault::Denied));
        assert!(!mqtt.ready());
    } else if mode == 7 {
        assert_eq!(login, Err(Fault::Network));
        assert!(!mqtt.ready());
    } else {
        login.unwrap();
        mqtt.change(&[binding()]).await.unwrap();
        assert!(!mqtt.ready());
        let ack = mqtt.next().await;
        ack.unwrap();
        if mode == 5 {
            assert_eq!(mqtt.status(false), "offline");
        } else {
            assert_eq!(
                mqtt.status(false),
                if mode == 6 { "partial" } else { "connected" }
            );
            assert!(mqtt.ready());
            mqtt.change(&[binding()]).await.unwrap();
            mqtt.force_heartbeat();
            mqtt.heartbeat().await.unwrap();
            assert!(mqtt.next().await.unwrap().is_empty());
            for t in [1800000000000u64, 1800000001000] {
                let events = mqtt.next().await.unwrap();
                if mode == 6 && t == 1800000001000 {
                    assert!(events.is_empty());
                    continue;
                }
                assert_eq!(events.len(), 1);
                assert_eq!(events[0].1.time, t)
            }
            mqtt.change(&[]).await.unwrap();
            mqtt.next().await.unwrap();
            mqtt.close().await;
            assert!(!mqtt.ready())
        }
    }
    server.await.unwrap();
}
#[tokio::test]
async fn local_tls_direct_system_authenticated_connect_and_denials() {
    for mode in 0..=7 {
        timeout(Duration::from_secs(6), exchange(mode))
            .await
            .unwrap()
    }
}
#[tokio::test]
async fn proxy_failure_never_connects_directly() {
    let (_, tls) = tls();
    let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = target.local_addr().unwrap().port();
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", proxy.local_addr().unwrap());
    drop(proxy);
    assert!(matches!(
        proxy::dial("127.0.0.1", port, Route::System, Some(address), &tls).await,
        Err(Fault::Route)
    ));
    assert!(timeout(Duration::from_millis(40), target.accept())
        .await
        .is_err());
}
#[test]
fn topic_identity_and_account_scope() {
    let mut c = session();
    let original = scope(&c);
    c.region = "de".into();
    assert_ne!(scope(&c), original);
    let mut b = binding();
    b.signal.kind = Kind::Threshold(1.);
    let mut p = Publish::new(
        "device/123/up/properties_changed/2/1",
        QoS::AtMostOnce,
        json!({"sndtime":1800000000,"body":{"did":"123","attrs":[["prop.2.1",0]]}}).to_string(),
    );
    assert_eq!(super::mqtt::decode(&p, &b).unwrap().value, json!(0));
    let tagged = |key: &str, did: &str| {
        Publish::new(
        "device/123/up/properties_changed_v3/2/1/1", QoS::AtMostOnce,
        json!({"body":{"attrs":[{"key":key,"did":did,"value":0,"time":1800000000,"timeMillis":1800000000123u64}]}}).to_string()
    )
    };
    let channel = super::mqtt::decode(&tagged("prop.2.1.1", "123"), &b).unwrap();
    assert_eq!((channel.index, channel.time), (1, 1800000000123));
    assert!(super::mqtt::decode(&tagged("prop.2.1.0", "123"), &b).is_none());
    assert!(super::mqtt::decode(&tagged("prop.2.1.1", "456"), &b).is_none());
    p.retain = true;
    assert!(super::mqtt::decode(&p, &b).is_none());
    p.retain = false;
    p.dup = true;
    assert!(super::mqtt::decode(&p, &b).is_none());
    p.dup = false;
    b.did = "456".into();
    assert!(super::mqtt::decode(&p, &b).is_none());
}

#[test]
fn one_press_across_both_protocols_does_not_silence_the_next_press() {
    let b = binding();
    let start = 1_800_000_000_000u64;
    let mut engine = super::rules::Engine::default();
    let mut check = |v3: bool, channel: u8, time: u64, arg: serde_json::Value| {
        let (path, data) = if v3 {
            (
                format!("event_occurred_v3/2/1/{channel}"),
                json!({"sndtime":time,"params":{"siid":2,"eiid":1,"arguments":arg}}),
            )
        } else {
            (
                "event_occured/2/1".into(),
                json!({"body":{"attrs":[{"key":"event.2.1","time":time,"value":arg}]}}),
            )
        };
        let p = Publish::new(
            format!("device/123/up/{path}"),
            QoS::AtMostOnce,
            data.to_string(),
        );
        let msg = decode(&p, &b).unwrap();
        engine
            .check(b.key(), &b.signal, &b.selection, &msg, start + 4000, start)
            .is_some()
    };
    assert!(check(false, 0, start / 1000, json!(null)));
    assert!(check(true, 1, start + 100, json!([])));
    assert!(!check(true, 0, start + 145, json!([])));
    assert!(!check(true, 0, start + 145, json!([])));
    assert!(check(true, 0, start + 180, json!([])));
    assert!(check(true, 0, start + 1400, json!([])));
    assert!(!check(false, 0, start / 1000 + 1, json!([])));
    assert!(check(false, 0, start / 1000 + 2, json!([1])));
    assert!(check(true, 0, start + 2010, json!([2])));
    assert!(check(false, 0, start + 3000, json!([])));
    assert!(check(true, 0, start + 3005, json!([])));
}

#[test]
fn incremental_enable_rejects_history_and_preserves_existing_bindings() {
    use super::{rules::Engine, worker::activate};
    let mut a = binding();
    a.selection.event = a.signal.id.clone();
    let mut b = a.clone();
    b.did = "456".into();
    let mut active = std::collections::HashMap::new();
    let t = 1800000000000u64;
    activate(&mut active, &[a.clone()], t);
    activate(&mut active, &[a.clone(), b.clone()], t + 30000);
    let mut engine = Engine::default();
    for (entry, pass) in [(&a, true), (&b, false)] {
        let key = entry.key();
        let p = Publish::new(
            format!("device/{}/up/event_occured/2/1", entry.did),
            QoS::AtMostOnce,
            json!({"sndtime":t+18000,"params":{"siid":2,"eiid":1,"arguments":[]}}).to_string(),
        );
        let msg = decode(&p, entry).unwrap();
        let (_, since) = &active[&key];
        assert_eq!(
            engine
                .check(
                    key,
                    &entry.signal,
                    &entry.selection,
                    &msg,
                    t + 31000,
                    *since
                )
                .is_some(),
            pass
        );
    }
    activate(&mut active, &[b.clone()], t + 33000);
    activate(&mut active, &[a.clone(), b.clone()], t + 36000);
    assert_eq!(active[&a.key()].1, t + 36000);
    assert_eq!(active[&b.key()].1, t + 30000);
}

#[tokio::test]
async fn paired_alarm_topics_report_the_first_alarm_once() {
    let typ = "urn:miot-spec-v2:device:smoke-sensor:0000A023:xiaomi-yg2:1:0000D020";
    let raw = json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:smoke-sensor:00007838:xiaomi-yg2:1",
        "properties":[{"iid":1004,"type":"urn:miot-spec-v2:property:status:00000007:xiaomi-yg2:1:0000D020",
            "access":["read","notify"],"format":"uint8","value-list":[
              {"value":1,"description":"Normal Monitoring"},{"value":2,"description":"In Fire Alarm"},
              {"value":4,"description":"In Fault"},{"value":5,"description":"Smoke Chamber Dust Warning"},
              {"value":6,"description":"High Temperature Alarm No Smoke"}]}],
        "events":[{"iid":1017,"type":"urn:miot-spec-v2:event:high-concentration-of-smoke-detected:00005027:xiaomi-yg2:1:0000D020","arguments":[1001,1130,8]}]}]});
    let signals = compile("xiaomi.sensor_smoke.yg2", typ, &raw, None);
    assert_eq!(signals.len(), 2);
    let mut b = binding();
    b.signal = signals.into_iter().find(|s| s.id == "2.1004.yes").unwrap();
    assert_eq!(b.signal.event_iid, Some(1017));
    paired_topics(b, 1004, 1017, 1, 2).await;
}

#[tokio::test]
async fn gas_properties_and_paired_events_share_one_edge_after_reconnect() {
    for (model, pi, ei, normal, alarm, description) in [
        (
            "bkxh.sensor_gas.s2",
            1001,
            1016,
            0,
            1,
            "In Gas Leakage Alarm",
        ),
        ("rttrp.sensor_gas.jy500", 1, 2, 1, 2, "Alarm"),
    ] {
        let typ = if pi == 1001 {
            "urn:miot-spec-v2:device:gas-sensor:0000A022:bkxh-s2:1"
        } else {
            "urn:miot-spec-v2:device:gas-sensor:0000A022:rttrp-jy500:1"
        };
        let raw = json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:gas-sensor:00007837:fixture:1",
        "properties":[{"iid":pi,"type":"urn:miot-spec-v2:property:status:00000007:fixture:1","access":["read","notify"],"format":"uint8",
        "value-list":[{"value":normal,"description":"Normal"},{"value":alarm,"description":description}]}],
        "events":[{"iid":ei,"type":"urn:miot-spec-v2:event:high-concentration-of-gas-detected:00005026:fixture:1","arguments":[]}]}]});
        let mut b = binding();
        let signals = compile(model, typ, &raw, None);
        assert_eq!(signals.len(), 2);
        b.signal = signals
            .into_iter()
            .find(|s| matches!(s.kind, Kind::Gas(_)))
            .unwrap();
        assert_eq!(b.signal.event_iid, Some(ei));
        assert_eq!(
            b.signal.id,
            if pi == 1001 {
                "2.1016.event"
            } else {
                "2.1.yes"
            }
        );
        paired_topics(b, pi, ei, normal, alarm).await;
    }
}

#[tokio::test]
async fn camera_aliases_keep_the_saved_selection_and_accept_both_wire_formats() {
    // The existing CW500 motion rule is 13.1. Its additional event is 6.1.
    let typ = "urn:miot-spec-v2:device:camera:0000A01C:isa-cw500:1";
    let raw = json!({"type":typ,"services":[
        {"iid":6,"type":"urn:isa-spec:service:other-functions:00007801:isa-cw500:1","events":[
            {"iid":1,"type":"urn:isa-spec:event:event-motion:00005001:isa-cw500:1","arguments":[]},
            {"iid":2,"type":"urn:isa-spec:event:people-motion:00005002:isa-cw500:1","arguments":[]}]},
        {"iid":13,"type":"urn:miot-spec-v2:service:ai-detection:000078C8:isa-cw500:1","events":[
            {"iid":1,"type":"urn:miot-spec-v2:event:object-motion:00005055:isa-cw500:1","arguments":[]}]}
    ]});
    let mut b = binding();
    b.selection.event = "13.1.event".into();
    let signals = compile("isa.camera.cw500", typ, &raw, None);
    assert_eq!(signals.len(), 2);
    b.signal = signals
        .into_iter()
        .find(|s| b.selection.validate(s))
        .unwrap();
    let (mut mqtt, mut sock) = subscribed(&b, &["6/1", "13/1"]).await;
    let mut engine = super::rules::Engine::default();
    let start = 1_800_000_000_000u64;
    for (path, offset, key, notify) in [
        ("event_occured/6/1", 1, "event.6.1", true),
        ("event_occurred_v3/13/1/0", 2, "event.13.1.0", false),
        ("event_occurred_v3/6/1/0", 60001, "event.6.1.0", true),
    ] {
        let time = start + offset;
        let p =
            json!({"body":{"did":"123","timeMillis":time,"attrs":[{"key":key,"arguments":[]}]}});
        sock.send(Packet::Publish(Publish::new(
            format!("device/123/up/{path}"),
            QoS::AtMostOnce,
            p.to_string(),
        )))
        .await
        .unwrap();
        let reports = mqtt.next().await.unwrap();
        assert_eq!(reports.len(), 1);
        let (id, report) = &reports[0];
        assert_eq!(id, &b.key());
        assert_eq!(
            engine
                .check(id.clone(), &b.signal, &b.selection, report, time, start)
                .is_some(),
            notify
        );
    }
}

#[tokio::test]
async fn multiplexed_camera_events_only_match_the_selected_detection() {
    let typ = "urn:miot-spec-v2:device:camera:0000A01C:loock-c1k:2";
    let raw = json!({"type":typ,"services":[{"iid":7,"type":"urn:loock-spec:service:home-help:00007802:loock-c1k:1",
        "events":[
            {"iid":2,"type":"urn:loock-spec:event:ai-event:00005002:loock-c1k:1","arguments":[9]},
            {"iid":3,"type":"urn:loock-spec:event:ai-push-event:00005003:loock-c1k:2","arguments":[10,11]}],
        "properties":[
            {"iid":9,"format":"uint32","type":"urn:loock-spec:property:motion:00000009:loock-c1k:1",
                "value-list":[{"value":1,"description":"Motion"},{"value":9,"description":"Human"},{"value":5,"description":"Knowface"}]},
            {"iid":10,"format":"uint32","type":"urn:loock-spec:property:event-time:0000000a:loock-c1k:2"},
            {"iid":11,"format":"uint32","type":"urn:loock-spec:property:event-type:0000000b:loock-c1k:2",
                "value-list":[{"value":1,"description":"PeopleMotion"},{"value":3,"description":"Unknown"},{"value":7,"description":"KnownFace"}]}]}]});
    let signals = compile("loock.camera.c1k", typ, &raw, None);
    assert_eq!(signals.len(), 3);
    let mut b = binding();
    b.signal = signals
        .iter()
        .find(|s| s.id == "7.2.event.known")
        .unwrap()
        .clone();
    b.selection.event = b.signal.id.clone();
    {
        let (mut mqtt, mut sock) = subscribed(&b, &["7/2", "7/3"]).await;
        for (eid, piid, code, matched) in [
            (2, 9, 5, true),
            (3, 11, 7, true),
            (3, 11, 2, false),
            (2, 9, 7, false),
            (3, 11, 5, false),
        ] {
            let body = json!({"params":{"siid":7,"eiid":eid,"time":1800000000,"arguments":[{"piid":piid,"value":code}]}});
            sock.send(Packet::Publish(Publish::new(
                format!("device/123/up/event_occurred_v3/7/{eid}/0"),
                QoS::AtMostOnce,
                body.to_string(),
            )))
            .await
            .unwrap();
            let reports = mqtt.next().await.unwrap();
            assert_eq!(reports.len(), usize::from(matched));
        }
    }
    b.signal = signals
        .into_iter()
        .find(|s| s.id == "7.2.event.person")
        .unwrap();
    b.selection.event = b.signal.id.clone();
    let (mut mqtt, mut sock) = subscribed(&b, &["7/2", "7/3"]).await;
    for (eiid, args, matched) in [
        (2, json!([{"piid":9,"value":9}]), true),
        (2, json!([{"piid":9,"value":1}]), false),
        (
            3,
            json!([{"piid":11,"value":1},{"piid":10,"value":1800000000}]),
            true,
        ),
        (3, json!([{"piid":11,"value":7}]), false),
        (
            3,
            json!([{"piid":11,"value":1},{"piid":11,"value":0}]),
            false,
        ),
        (3, json!([{"piid":9,"value":1}]), false),
        (3, json!([]), false),
    ] {
        let p = json!({"params":{"siid":7,"eiid":eiid,"time":1800000000,"arguments":args}});
        sock.send(Packet::Publish(Publish::new(
            format!("device/123/up/event_occured/7/{eiid}"),
            QoS::AtMostOnce,
            p.to_string(),
        )))
        .await
        .unwrap();
        let reports = mqtt.next().await.unwrap();
        assert_eq!(reports.len(), usize::from(matched));
    }
}

async fn subscribed(b: &Binding, expected_events: &[&str]) -> (Mqtt, Socket) {
    let (local, server) = tokio::io::duplex(8192);
    let mut sock = Socket {
        io: Box::new(server),
        buf: Default::default(),
    };
    let mut mqtt = Mqtt::default();
    sock.send(Packet::ConnAck(ConnAck::new(
        ConnectReturnCode::Success,
        false,
    )))
    .await
    .unwrap();
    mqtt.login(Box::new(local), &session()).await.unwrap();
    let _ = sock.read().await.unwrap();
    mqtt.change(std::slice::from_ref(b)).await.unwrap();
    let Packet::Subscribe(req) = sock.read().await.unwrap() else {
        panic!()
    };
    assert_eq!(req.filters.len(), 4);
    for path in expected_events {
        for topic in [
            format!("device/123/up/event_occured/{path}"),
            format!("device/123/up/event_occurred_v3/{path}/+"),
        ] {
            assert!(req.filters.iter().any(|f| f.path == topic));
        }
    }
    sock.send(Packet::SubAck(SubAck::new(
        req.pkid,
        vec![SubscribeReasonCode::Success(QoS::AtMostOnce); 4],
    )))
    .await
    .unwrap();
    mqtt.next().await.unwrap();
    (mqtt, sock)
}

async fn paired_topics(mut b: Binding, pi: u32, ei: u32, normal: u32, alarm: u32) {
    use super::rules::Engine;
    b.selection.event = b.signal.id.clone();
    let (mut mqtt, mut sock) = subscribed(&b, &[&format!("2/{ei}")]).await;
    let mut engine = Engine::default();
    let start = 1800000000000u64;
    for (offset, event, value, alert) in [
        (1u64, false, true, false),
        (1, true, true, true),
        (1, true, true, false),
        (2, false, true, false),
        (3, false, false, false),
        (4, false, true, true),
        (5, true, true, false),
        (6, true, true, true),
        (7, false, true, false),
        (8, true, true, true),
        (9, false, true, false),
        (10, false, false, false),
        (11, false, true, true),
        (11, true, true, false),
        (12, true, true, true),
        (13, false, false, false),
        (14, true, true, true),
        (15, false, true, false),
        (16, false, false, false),
        (17, false, true, false),
        (18, false, false, false),
        (19, false, true, true),
        (20, true, true, true),
    ] {
        if matches!(offset, 8 | 17 | 20) {
            engine.reconnect();
        }
        let (path, key) = if event {
            (format!("event_occured/2/{ei}"), format!("event.2.{ei}"))
        } else {
            (format!("properties_changed/2/{pi}"), format!("prop.2.{pi}"))
        };
        let mut row = json!({"key":key,"timeMillis":start+offset});
        if !event {
            row["value"] = json!(if value { alarm } else { normal });
        }
        sock.send(Packet::Publish(Publish::new(
            format!("device/123/up/{path}"),
            QoS::AtMostOnce,
            json!({"body":{"attrs":[row]}}).to_string(),
        )))
        .await
        .unwrap();
        let (key, msg) = mqtt.next().await.unwrap().pop().unwrap();
        assert_eq!(key, b.key());
        assert_eq!(
            engine
                .check(key, &b.signal, &b.selection, &msg, start + 20, start)
                .is_some(),
            alert,
            "offset {offset}"
        );
    }
    // A paired alarm can arrive over both event topics, followed by a
    // duplicate of the millisecond packet. The next alarm must still pass.
    for (offset, seconds, alert) in [
        (1000, true, true),
        (1050, false, false),
        (1050, false, false),
        (1100, false, true),
    ] {
        let msg = super::rules::Report {
            instant: true,
            seconds,
            v3: !seconds,
            time: start + offset,
            ..Default::default()
        };
        assert_eq!(
            engine
                .check(b.key(), &b.signal, &b.selection, &msg, start + 1100, start)
                .is_some(),
            alert
        );
    }
}

#[tokio::test]
async fn stalled_toasts_do_not_block_reads_and_old_success_cannot_clear_overflow() {
    use super::{
        coordinator::Shared,
        delivery,
        directory::{Directory, Entry, House},
        native::Platform,
    };
    use std::sync::{mpsc, Mutex};
    use tokio::sync::mpsc as channel;
    struct Slow(channel::UnboundedSender<String>, Mutex<mpsc::Receiver<()>>);
    impl Platform for Slow {
        fn register(&self, _: bool, _: bool) -> std::io::Result<()> {
            unreachable!()
        }
        fn send(&self, xml: &str) -> std::io::Result<()> {
            self.0.send(xml.to_owned()).unwrap();
            if xml.contains("blocked") {
                self.1
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            }
            if xml.contains("failure") {
                return Err(std::io::Error::other("mock failure"));
            }
            Ok(())
        }
    }
    let mut b = binding();
    b.selection = Selection {
        home: "home".into(),
        device: "device".into(),
        event: b.signal.id.clone(),
        ..Default::default()
    };
    let mut file = File {
        owner: std::env::current_exe().unwrap(),
        active: "scope".into(),
        ..Default::default()
    };
    file.accounts.insert(
        file.active.clone(),
        Preferences {
            enabled: true,
            rules: vec![b.selection.clone()],
            ..Default::default()
        },
    );
    let shared = Arc::new(Shared::new(&file));
    shared.state("connected");
    let entry = Entry {
        artwork: None,
        id: b.selection.device.clone(),
        did: b.did.clone(),
        name: "mock".into(),
        signals: vec![b.signal.clone()],
        home: "1".into(),
        target: String::new(),
        room: String::new(),
        room_id: String::new(),
    };
    *shared.directory.lock().unwrap() = Some(Directory {
        homes: vec![House {
            id: "home".into(),
            name: "mock".into(),
            devices: vec![entry],
        }],
        incomplete: false,
    });
    let (tx, mut logs) = channel::unbounded_channel();
    let (release, blocked) = mpsc::channel();
    let (mut out, rx) = delivery::Outbox::new();
    let session = shared.cancel.child_token();
    let config = Arc::new(Mutex::new(file));
    let saved = config.clone();
    let task = tokio::spawn(delivery::deliver(
        shared.clone(),
        rx,
        Slow(tx, Mutex::new(blocked)),
        move || Ok(saved.lock().unwrap().clone()),
    ));
    out.enqueue(&shared, &session, &b, "blocked".into(), false);
    let wait = Duration::from_secs(5);
    timeout(wait, logs.recv()).await.unwrap().unwrap();
    assert!(shared.tokens.try_lock().is_ok());
    for _ in 0..64 {
        out.enqueue(&shared, &session, &b, "old".into(), false);
    }
    assert_eq!(shared.status(), "connected");
    out.enqueue(&shared, &session, &b, "dropped".into(), false);
    assert_eq!(shared.status(), "deliveryFailed");

    // Exercise a real PINGRESP, subscription ACK and publication while Show is blocked.
    let (local, server) = tokio::io::duplex(4096);
    let mut peer = Socket {
        io: Box::new(server),
        buf: Default::default(),
    };
    let mut mqtt = Mqtt::default();
    peer.send(Packet::ConnAck(ConnAck::new(
        ConnectReturnCode::Success,
        false,
    )))
    .await
    .unwrap();
    mqtt.login(Box::new(local), &self::session()).await.unwrap();
    let _ = peer.read().await.unwrap();
    mqtt.change(&[b.clone()]).await.unwrap();
    let Packet::Subscribe(req) = peer.read().await.unwrap() else {
        panic!()
    };
    peer.send(Packet::SubAck(SubAck::new(
        req.pkid,
        vec![SubscribeReasonCode::Success(QoS::AtMostOnce); 2],
    )))
    .await
    .unwrap();
    mqtt.next().await.unwrap();
    mqtt.force_heartbeat();
    mqtt.heartbeat().await.unwrap();
    assert!(matches!(peer.read().await.unwrap(), Packet::PingReq));
    peer.send(Packet::PingResp).await.unwrap();
    mqtt.next().await.unwrap();
    let payload = json!({"body":{"attrs":[{"key":"event.2.1","timeMillis":1800000000000u64}]}});
    peer.send(Packet::Publish(Publish::new(
        "device/123/up/event_occured/2/1",
        QoS::AtMostOnce,
        payload.to_string(),
    )))
    .await
    .unwrap();
    assert_eq!(mqtt.next().await.unwrap().len(), 1);
    // An unrelated household edit must not invalidate the 64 waiting alerts.
    {
        let mut f = config.lock().unwrap();
        f.accounts.get_mut("scope").unwrap().rules.push(Selection {
            home: "other".into(),
            ..b.selection.clone()
        });
        f.revision += 1;
        shared.lifetimes.lock().unwrap().update(&f);
        shared
            .revision
            .store(f.revision, std::sync::atomic::Ordering::Release);
    }
    release.send(()).unwrap();
    for _ in 0..64 {
        assert!(timeout(wait, logs.recv())
            .await
            .unwrap()
            .unwrap()
            .contains("old"));
    }
    assert_eq!(shared.status(), "deliveryFailed");
    out.enqueue(&shared, &session, &b, "new".into(), false);
    assert!(timeout(wait, logs.recv())
        .await
        .unwrap()
        .unwrap()
        .contains("new"));
    timeout(wait, async {
        while shared.status() != "connected" {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let stale = session.child_token();
    stale.cancel();
    out.enqueue(&shared, &stale, &b, "stale".into(), false);
    for (queued_private, send_private) in [(true, false), (false, true)] {
        {
            let mut f = config.lock().unwrap();
            f.accounts.get_mut("scope").unwrap().private = send_private;
            f.revision += 1;
        }
        out.enqueue(&shared, &session, &b, "sensitive".into(), queued_private);
        let xml = timeout(wait, logs.recv()).await.unwrap().unwrap();
        assert!(xml.contains("收到一条设备通知"));
        assert!(!xml.contains("sensitive") && !xml.contains("mock"));
    }
    {
        let mut f = config.lock().unwrap();
        f.accounts.get_mut("scope").unwrap().private = false;
        f.revision += 1;
    }
    out.enqueue(&shared, &session, &b, "failure".into(), false);
    let failed = timeout(wait, logs.recv()).await.unwrap().unwrap();
    assert!(failed.contains("failure"));
    let token = failed
        .split("://open/")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    drop(out);
    task.await.unwrap();
    assert!(shared.tokens.lock().unwrap().take(token).is_none());
    assert_eq!(shared.status(), "deliveryFailed");
}

#[test]
fn event_type_selection_is_strict_and_identity_payloads_are_discarded() {
    let typ = "urn:miot-spec-v2:device:camera:0000A01C:xiaomi-pc02:1:0000D070";
    let mut raw = json!({"type":typ,"services":[{"iid":8,"type":"urn:miot-spec-v2:service:ai-detection:000078C8:xiaomi-pc02:1",
        "events":[{"iid":9,"type":"urn:miot-spec-v2:event:event-detected:000050FB:xiaomi-pc02:1","arguments":[31]}],
        "properties":[{"iid":31,"type":"urn:miot-spec-v2:property:event-type:000004B3:xiaomi-pc02:1","format":"uint8",
        "value-list":[{"value":8,"description":"Warning Area Invasion"},{"value":3,"description":"Unknown"}]}]}]});
    let mut b = binding();
    let mut signals = compile("xiaomi.camera.pc02", typ, &raw, None);
    assert_eq!(signals.len(), 1);
    b.signal = signals.pop().unwrap();
    assert_eq!(b.signal.label, "警戒区域入侵");
    for (args, ok) in [
        (
            json!([{"piid":31,"value":8},{"piid":1,"value":"private"}]),
            true,
        ),
        (json!([{"piid":31,"value":8},{"piid":31,"value":3}]), false),
        (json!([{"piid":31,"value":3}]), false),
        (json!([]), false),
    ] {
        let packet = Publish::new(
            "device/123/up/event_occured/8/9",
            QoS::AtMostOnce,
            json!({"params":{"siid":8,"eiid":9,"time":1800000000,"arguments":args}}).to_string(),
        );
        let report = decode(&packet, &b);
        assert_eq!(report.is_some(), ok);
        assert!(report.is_none_or(|r| r.value.is_null()));
    }
    raw["services"][0]["properties"][0]["value-list"][1]["value"] = json!(8);
    assert!(compile("xiaomi.camera.pc02", typ, &raw, None).is_empty());
}

#[test]
fn batched_rows_keep_valid_edges_in_order_in_both_envelopes() {
    let mut b = binding();
    b.signal.kind = Kind::State(vec![true.into()], vec![false.into()]);
    let t = 1_800_000_000_000u64;
    for (v3, data) in [
        (
            true,
            json!({"params":[{"siid":2,"piid":1,"time":t+2,"value":true},{"did":"other","siid":2,"piid":1,"time":t+1,"value":true},{"siid":2,"piid":1,"time":t,"value":false},{"siid":2,"eiid":1,"time":t+3,"value":false}]}),
        ),
        (
            false,
            json!({"body":{"attrs":[["prop.2.1",true,t+2],["event.2.1",true,t+1],["prop.2.1",false,t]]}}),
        ),
    ] {
        let p = Publish::new(
            if v3 {
                "device/123/up/properties_changed_v3/2/1/0"
            } else {
                "device/123/up/properties_changed/2/1"
            },
            QoS::AtMostOnce,
            data.to_string(),
        );
        let rows = decode_all(&p, std::slice::from_ref(&b));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].1.value, false);
        assert_eq!(rows[1].1.time, t + 2);
    }
}

#[test]
fn lock_details_are_allowlisted_and_coercion_never_reveals_method() {
    let typ = "urn:miot-spec-v2:device:lock:0000A000:test:1";
    let spec = json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:lock:00007855:test:1",
 "properties":[{"iid":7,"type":"urn:miot-spec-v2:property:abnormal-condition:00000095:test:1","format":"uint8",
 "value-list":[{"value":0,"description":"Normal"},{"value":1,"description":"Coercion Fingerprint Unlock"},{"value":2,"description":"Anti-pry"},{"value":3,"description":"Door Was Ajar"}]}],
 "events":[{"iid":1,"type":"urn:miot-spec-v2:event:exception-occurred:00005011:test:1","arguments":[7]}]}]});
    let mut b = binding();
    b.signal = compile("fixture", typ, &spec, None).pop().unwrap();
    assert_eq!(b.signal.id, "2.1.event");
    let mut engine = super::rules::Engine::default();
    let t = 1_800_000_000_000u64;
    for (code, expected) in [
        (0, None),
        (1, Some("安全异常")),
        (2, Some("检测到撬锁或破坏")),
        (2, None),
        (3, Some("门未关好")),
        (99, None),
    ] {
        let p=Publish::new("device/123/up/event_occured/2/1",QoS::AtMostOnce,json!({"sndtime":t,"params":{"siid":2,"eiid":1,"arguments":[{"piid":7,"value":code},{"piid":8,"value":"private"}]}}).to_string());
        let msg = decode(&p, &b).unwrap();
        assert!(!msg.value.to_string().contains("private"));
        assert_eq!(
            engine
                .check(b.key(), &b.signal, &b.selection, &msg, t, t)
                .as_deref(),
            expected
        );
    }
}
#[test]
fn router_bursts_are_scoped_by_direction_and_strip_ids() {
    let typ = "urn:miot-spec-v2:device:router:0000A036:test:1";
    let spec = json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:router:00007864:test:1",
 "properties":[{"iid":20,"type":"urn:miot-spec-v2:property:connect-device-ids:00000232:test:1","format":"string"}],
 "events":[{"iid":1,"type":"urn:miot-spec-v2:event:device-connect:00005060:test:1","arguments":[20]},
 {"iid":2,"type":"urn:miot-spec-v2:event:device-disconnect:00005061:test:1","arguments":[20]}]}]});
    let events = compile("fixture", typ, &spec, None);
    assert_eq!(events.len(), 2);
    let mut engine = super::rules::Engine::default();
    let mut b = binding();
    let start = 1_800_000_000_000u64;
    for (i, ms, expected) in [
        (1, 0, Some("终端接入")),
        (1, 300, None),
        (2, 301, Some("终端断开")),
        (1, 10000, Some("终端接入")),
    ] {
        b.signal = events.iter().find(|v| v.iid == i).unwrap().clone();
        let p=Publish::new(format!("device/123/up/event_occured/2/{i}"),QoS::AtMostOnce,json!({"sndtime":start+ms,"params":{"siid":2,"eiid":i,"arguments":[{"piid":20,"value":"private"}]}}).to_string());
        let msg = decode(&p, &b).unwrap();
        assert!(msg.value.is_null());
        assert_eq!(
            engine
                .check(b.key(), &b.signal, &b.selection, &msg, start + ms, start)
                .as_deref(),
            expected
        );
    }
}
#[test]
fn smoke_reports_match_only_the_verified_subtype_and_pair_with_state() {
    let typ = "urn:miot-spec-v2:device:smoke-sensor:0000A023:bkxh-s1:1:0000D020";
    let spec = json!({"type":typ,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:smoke-sensor:00007838:bkxh-s1:1",
 "properties":[{"iid":2,"type":"urn:miot-spec-v2:property:event-type:000004B3:bkxh-s1:1","format":"uint8","value-list":[
 {"value":0,"description":"Smoke Alarm"},{"value":1,"description":"Smoke And High Temperature Alarm"},{"value":3,"description":"Smoke Alarm Cleared"}]},
 {"iid":1004,"type":"urn:miot-spec-v2:property:status:00000007:bkxh-s1:1","format":"uint8","access":["notify","read"],
 "value-list":[{"value":1,"description":"Normal Monitoring"},{"value":2,"description":"In Fire Alarm"}]}],
 "events":[{"iid":1017,"type":"urn:miot-spec-v2:event:high-concentration-of-smoke-detected:00005027:bkxh-s1:1","arguments":[2,1004]},
 {"iid":1106,"type":"urn:miot-spec-v2:event:notification:00005110:bkxh-s1:1","arguments":[2,1004]}]}]});
    let alarms = compile("bkxh.sensor_smoke.s1", typ, &spec, None);
    let s = alarms.iter().find(|a| a.id == "2.1004.yes").unwrap();
    assert_eq!(s.event_routes.len(), 4);
    assert_eq!(s.event_iid, None);
    let mut engine = super::rules::Engine::default();
    let mut b = binding();
    b.signal = s.clone();
    let t = 1_800_000_000_000u64;
    for (dt, eiid, code, expected) in [
        (0, 1004, 1, false),
        (1, 1004, 2, true),
        (2, 1017, 1, false),
        (3, 1106, 1, false),
        (4, 1017, 3, false),
        (5, 1017, 10, false),
        (2000, 1017, 0, true),
    ] {
        let mut binding = b.clone();
        let data = if eiid == 1004 {
            json!({"siid":2,"piid":1004,"value":code})
        } else {
            binding.signal.kind = Kind::Event;
            binding.signal.iid = eiid;
            json!({"siid":2,"eiid":eiid,"arguments":[{"piid":2,"value":code}]})
        };
        let p = Publish::new(
            format!("device/123/up/event_occured/2/{eiid}"),
            QoS::AtMostOnce,
            json!({"sndtime":t+dt,"params":data}).to_string(),
        );
        let result = decode(&p, &binding)
            .and_then(|msg| engine.check(b.key(), s, &b.selection, &msg, t + dt, t));
        assert_eq!(result.is_some(), expected, "dt={dt}");
    }
}

#[test]
fn routed_faults_keep_different_codes_and_exclude_other_groups() {
    let typ = "urn:miot-spec-v2:device:washer:0000A01F:mibx2-v1:1";
    let raw = json!({"type":typ,"services":[{"iid":5,"type":"urn:mibx2-spec:service:push:00007802:mibx2-v1:1","events":[
 {"iid":2,"type":"urn:mibx2-spec:event:ie:00005002:mibx2-v1:1","arguments":[]},
 {"iid":3,"type":"urn:mibx2-spec:event:oe:00005003:mibx2-v1:1","arguments":[]},
 {"iid":5,"type":"urn:mibx2-spec:event:fe:00005005:mibx2-v1:1","arguments":[]}]}]});
    let signals = compile("mibx2.washer.v1", typ, &raw, None);
    assert_eq!(signals.len(), 2);
    let mut b = binding();
    b.signal = signals.into_iter().find(|v| v.label == "工作异常").unwrap();
    let mut engine = super::rules::Engine::default();
    let t = 1_800_000_000_000u64;
    for (i, text) in [
        (2, Some("进水异常")),
        (3, Some("排水异常")),
        (3, None),
        (5, None),
    ] {
        let mut wire = b.clone();
        wire.signal.iid = i;
        let p = Publish::new(
            format!("device/123/up/event_occured/5/{i}"),
            QoS::AtMostOnce,
            json!({"sndtime":t,"params":{"siid":5,"eiid":i,"arguments":[]}}).to_string(),
        );
        let got = decode(&p, &wire)
            .and_then(|msg| engine.check(b.key(), &b.signal, &b.selection, &msg, t, t));
        assert_eq!(got.as_deref(), text);
    }
}

#[test]
fn filter_enum_channels_do_not_leak_between_parts_or_reset_notifications() {
    let typ = "urn:miot-spec-v2:device:water-purifier:0000A013:yunmi-s25:1";
    let raw = json!({"type":typ,"services":[{"iid":8,"type":"urn:yunmi-spec:service:filter-custom:00007802:yunmi-s25:1",
 "properties":[{"iid":1,"type":"urn:yunmi-spec:property:filter-type:00000001:yunmi-s25:1","format":"uint8","value-list":[
 {"value":1,"description":"Composite Filter"},{"value":2,"description":"RO Filter"},{"value":3,"description":"Unknown"}]}],
 "events":[{"iid":1,"type":"urn:yunmi-spec:event:filter-life-end:00005001:yunmi-s25:1","arguments":[1]},
 {"iid":3,"type":"urn:yunmi-spec:event:filter-life-reset:00005003:yunmi-s25:1","arguments":[1]}]}]});
    let signals = compile("yunmi.waterpuri.s25", typ, &raw, None);
    assert_eq!(signals.len(), 2);
    let mut b = binding();
    b.signal = signals
        .into_iter()
        .find(|s| s.label == "RO滤芯已到期")
        .unwrap();
    let packet=Publish::new("device/123/up/event_occured/8/1",QoS::AtMostOnce,json!({"sndtime":1800000000,"params":[
 {"siid":8,"eiid":1,"arguments":[{"piid":1,"value":1}]},{"siid":8,"eiid":1,"arguments":[{"piid":1,"value":2}]},
 {"siid":8,"eiid":1,"arguments":[{"piid":1,"value":3}]},{"siid":8,"eiid":3,"arguments":[{"piid":1,"value":2}]}]}).to_string());
    assert_eq!(decode_all(&packet, &[b]).len(), 1);
}
