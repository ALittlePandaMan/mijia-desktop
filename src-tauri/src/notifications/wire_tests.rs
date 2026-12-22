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
fn binding() -> Binding {
    Binding {
        did: "123".into(),
        name: "传感器".into(),
        selection: Default::default(),
        signal: Signal {
            id: "2.1.event".into(),
            kind: Kind::Event,
            label: "按铃".into(),
            source: "miot-event".into(),
            unit: "".into(),
            siid: 2,
            iid: 1,
            range: None,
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
        assert!(c.client_id.starts_with("desktop-") && c.clean_session);
        assert!(c
            .login
            .is_some_and(|l| l.username == "local" && l.password == "fake"));
        sock.send(Packet::ConnAck(ConnAck::new(
            if mode == 4 {
                ConnectReturnCode::NotAuthorized
            } else {
                ConnectReturnCode::Success
            },
            false,
        )))
        .await
        .unwrap();
        if mode == 4 {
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
        sock.send(Packet::SubAck(SubAck::new(s.pkid, vec![code; 2])))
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
        assert_eq!(u.topics.len(), 2);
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
        assert_eq!(login, Err(Fault::Denied))
    } else {
        login.unwrap();
        mqtt.change(&[binding()]).await.unwrap();
        assert!(!mqtt.ready());
        let ack = mqtt.next().await;
        if mode == 5 {
            assert!(matches!(ack, Err(Fault::Denied)))
        } else {
            ack.unwrap();
            assert!(mqtt.ready());
            mqtt.change(&[binding()]).await.unwrap();
            mqtt.force_heartbeat();
            assert!(mqtt.next().await.unwrap().is_empty());
            for t in [1800000000000u64, 1800000001000] {
                let events = mqtt.next().await.unwrap();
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
    for mode in 0..=5 {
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
