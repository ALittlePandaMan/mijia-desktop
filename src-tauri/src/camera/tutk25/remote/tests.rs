use super::*;
use crate::camera::{
    authenticate, connect, negotiate_with_host, session,
    tests::fixture_cloud,
    tutk25::tests::{fragment, packet, receive},
};
use serde_json::json;

const UID: [u8; 20] = *b"FIXTUREUID1234567890";
const SID: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

fn socket() -> UdpSocket {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    socket
}

fn response(length: usize, kind: [u8; 3]) -> Vec<u8> {
    let mut b = packet(0, &vec![0; length - 28]);
    b[3] = 2;
    b[8..11].copy_from_slice(&kind);
    b[16..36].copy_from_slice(&UID);
    b
}

fn directory(port: u16) -> Vec<u8> {
    let mut data = response(92, [8, 16, 0x81]);
    data[70..76].copy_from_slice(&[1, 0, 2, 0, 16, 0]);
    data[76..78].copy_from_slice(&[2, 0]);
    data[78..80].copy_from_slice(&port.to_be_bytes());
    data[80..84].copy_from_slice(&Ipv4Addr::LOCALHOST.octets());
    data
}

// Model the SDK sender independently of the receiver. The low header bit
// leaves the records and extended session fields beyond byte 64 untouched.
fn prefix_reply(mut message: Vec<u8>) -> Vec<u8> {
    message[3] |= 1;
    let mut wire = exchange_wire(&message[..64], false);
    wire.extend_from_slice(&message[64..]);
    wire
}

#[test]
fn remote_replies_preserve_directory_records_and_extended_session_fields() {
    let attempt = Attempt {
        uid: UID,
        sid: SID,
        stop: &AtomicBool::new(false),
    };
    let reply = directory(12001);
    for wire in [exchange_wire(&reply, false), prefix_reply(reply)] {
        let nodes = attempt.directory(&datagram(&wire).unwrap()).unwrap();
        assert_eq!(nodes, [SocketAddr::from((Ipv4Addr::LOCALHOST, 12001))]);
    }
    let mut answer = response(132, [1, 3, 0x43]);
    answer[38..40].copy_from_slice(&12002u16.to_be_bytes());
    answer[40..44].copy_from_slice(&Ipv4Addr::LOCALHOST.octets());
    answer[116..124].copy_from_slice(&SID);
    let mut wire = prefix_reply(answer);
    assert_eq!(
        attempt
            .rendezvous(&datagram(&wire).unwrap())
            .unwrap()
            .port(),
        12002
    );
    wire[116] ^= 1;
    assert!(attempt.rendezvous(&datagram(&wire).unwrap()).is_none());
}

#[test]
fn directory_peer_and_session_are_bound_before_miss() {
    let attempt = Attempt {
        uid: UID,
        sid: SID,
        stop: &AtomicBool::new(false),
    };
    for ip in [
        "0.1.2.3",
        "10.1.2.3",
        "100.65.1.1",
        "192.168.1.1",
        "127.0.0.1",
        "169.254.169.254",
        "192.0.2.1",
        "255.255.255.255",
        "224.0.0.1",
    ] {
        assert!(!public_peer(ip.parse().unwrap()));
    }
    let valid = directory(10001);
    let check = |i: usize| {
        let mut bad = valid.clone();
        bad[i] ^= 255;
        assert!(attempt.directory(&bad).is_none());
    };
    for i in [8, 16, 35, 70, 72, 74, 75] {
        check(i);
    }
    for i in 0..valid.len() {
        assert!(attempt.directory(&valid[..i]).is_none());
    }
    assert!(attempt.directory(&directory(80)).is_none());
    let mut answer = response(132, [1, 3, 0x43]);
    answer[38..40].copy_from_slice(&12345u16.to_be_bytes());
    answer[40..44].copy_from_slice(&Ipv4Addr::LOCALHOST.octets());
    assert!(attempt.rendezvous(&answer).is_none());
    answer[116..124].copy_from_slice(&SID);
    for end in 117..124 {
        assert!(attempt.rendezvous(&answer[..end]).is_none());
    }
    assert_eq!(attempt.rendezvous(&answer).unwrap().port(), 12345);
    answer[40..44].copy_from_slice(&[192, 168, 1, 1]);
    assert!(attempt.rendezvous(&answer).is_none());
    let mut peer = response(52, [4, 4, 0x33]);
    assert!(attempt.peer(&peer).is_none());
    peer[36..44].copy_from_slice(&SID);
    assert_eq!(attempt.peer(&peer), Some(25));
    peer[16] ^= 1;
    assert!(attempt.peer(&peer).is_none());
}

#[test]
fn directory_padding_never_supplies_missing_records() {
    let attempt = Attempt {
        uid: UID,
        sid: SID,
        stop: &AtomicBool::new(false),
    };
    let mut reply = directory(12001);
    let mut padded = prefix_reply(reply.clone());
    padded.extend_from_slice(&[0x55; 16]);
    assert_eq!(remote_reply(&padded).unwrap().len(), reply.len());
    assert!(datagram(&padded).is_none());
    assert!(remote_reply(&padded[..reply.len() - 1]).is_none());
    // A TLV that points into padding must never become a valid destination.
    reply[4..6].copy_from_slice(&56u16.to_le_bytes());
    assert!(attempt
        .directory(&remote_reply(&prefix_reply(reply)).unwrap())
        .is_none());
}

#[test]
fn remote_probe_distinguishes_silence_wrong_port_and_invalid_replies_without_identifiers() {
    let master = socket();
    let client = socket();
    let dest = client.local_addr().unwrap();
    let mut network = CameraNetworkEvidence::tutk();
    let attempt = Attempt {
        uid: UID,
        sid: SID,
        stop: &AtomicBool::new(false),
    };
    client
        .set_read_timeout(Some(Duration::from_millis(20)))
        .unwrap();
    let probe = |net: &mut CameraNetworkEvidence| {
        let result = attempt.exchange(
            &client,
            &[master.local_addr().unwrap()],
            &attempt.request::<54>([7, 16, 0x18]),
            Instant::now() + Duration::from_millis(180),
            net,
            |b, _| attempt.directory(b),
        );
        assert_eq!(result.unwrap_err().kind, "videoTutkRemoteUnavailable");
    };
    let wire = prefix_reply(directory(12001));
    socket().send_to(&wire, dest).unwrap(); // same host, wrong port
    master.send_to(&[0; 12], dest).unwrap();
    let mut mismatch = directory(12001);
    mismatch[16] ^= 1;
    master.send_to(&prefix_reply(mismatch), dest).unwrap();
    master.send_to(&prefix_reply(directory(80)), dest).unwrap();
    probe(&mut network);
    assert_eq!(network.target_replies, 3);
    assert_eq!(network.unidentified_headers, 1);
    assert_eq!(network.tutk_headers, 2);
    let report = serde_json::to_value(&network).unwrap();
    let evidence = &report["remoteProbe"];
    assert_eq!(evidence["sent"], 1);
    assert_eq!(evidence["changedPorts"], 1);
    assert_eq!(evidence["prefixReplies"], 2);
    assert_eq!(evidence["matchingReplies"], 1);
    for secret in ["FIXTUREUID", "127.0.0.1", "12001", "offline-only"] {
        assert!(!report.to_string().contains(secret));
    }
    probe(&mut network);
    let evidence = network.remote_probe.unwrap();
    assert_eq!(evidence.sent, 1);
    assert_eq!(evidence.send_errors, 0);
    assert_eq!(evidence.receive_errors, 0);
    assert_eq!(evidence.changed_ports, 0);
    assert_eq!(network.target_replies, 0);
    assert_eq!(network.unrecognized_replies, 0);
}

#[test]
fn unsupported_peer_format_sends_nothing_and_does_not_inherit_lan_counts() {
    let mut lan = CameraNetworkEvidence::tutk();
    lan.target_replies = 2;
    lan.tutk_headers = 1;
    let err = Connection::remote("FIXTUREUID1234567890XX", lan, Dialect::Miss { allow_18: false }, &AtomicBool::new(false))
        .err()
        .unwrap();
    let net = err.camera_diagnostic.unwrap().network.unwrap();
    assert_eq!((net.target_replies, net.tutk_headers), (0, 0));
    let probe = net.remote_probe.unwrap();
    assert_eq!(probe.setup_error, Some("peerFormat"));
    assert_eq!(probe.sent, 0);
    assert_eq!(
        io_category(&io::ErrorKind::PermissionDenied.into()),
        "permissionDenied"
    );
    assert_eq!(
        io_category(&io::ErrorKind::ConnectionReset.into()),
        "portUnreachable"
    );
}

#[test]
fn cancellation_denial_and_authentication_never_start_another_transport() {
    let stop = AtomicBool::new(true);
    let mut network = CameraNetworkEvidence::tutk();
    let result = Connection::remote("FIXTURE", network.clone(), Dialect::Miss { allow_18: false }, &stop);
    assert_eq!(result.err().unwrap().kind, "staleContext");
    network.route = "punch";
    for phase in [
        CameraTransportPhase::Directory,
        CameraTransportPhase::Rendezvous,
        CameraTransportPhase::Punch,
    ] {
        network.phase = phase;
        let failure = connect::tutk_failure(unavailable(), network.clone());
        assert!(connect::can_try_alternate(&failure));
        assert!(!connect::can_try_alternate(&connect::tutk_failure(
            err("videoAuthRejected", ""),
            network.clone()
        )));
    }
    for phase in [
        CameraTransportPhase::Authentication,
        CameraTransportPhase::Handshake,
    ] {
        network.phase = phase;
        assert!(!connect::can_try_alternate(&connect::tutk_failure(
            unavailable(),
            network.clone()
        )));
    }
}

#[tokio::test]
async fn regional_directory_rendezvous_punch_signed_auth_and_media_share_one_socket() {
    live_fixture(false).await
}

#[tokio::test]
async fn punch_timeout_then_relay_needs_allocation_and_signed_miss_for_media() {
    live_fixture(true).await
}

fn result_packet(code: i32) -> Vec<u8> {
    let mut b = response(48, [8, 2, 0x43]);
    b[36..40].copy_from_slice(&code.to_le_bytes());
    b[40..48].copy_from_slice(&SID);
    b
}

fn allocated() -> Vec<u8> {
    let mut b = response(104, [3, 3, 0x43]);
    b[36..40].copy_from_slice(&0x55443322u32.to_le_bytes());
    b[72..80].copy_from_slice(&SID);
    for n in [88, 92] {
        b[n..n + 4].copy_from_slice(&25u32.to_le_bytes());
    }
    b
}

#[test]
fn relay_ignores_short_or_unmatched_replies_and_rejects_other_dialects() {
    let attempt = Attempt {
        uid: UID,
        sid: SID,
        stop: &AtomicBool::new(false),
    };
    let node = SocketAddr::from((Ipv4Addr::LOCALHOST, 12001));
    let mut b = allocated();
    for n in 0..96 {
        assert!(attempt.allocation(&b[..n], node).is_none());
    }
    for index in [2, 8, 9, 10, 16, 35, 72, 79] {
        b[index] ^= 1;
        assert!(attempt.allocation(&b, node).is_none());
        b[index] ^= 1;
    }
    b[36..38].fill(0);
    assert!(attempt.allocation(&b, node).is_none());
    let mut b = allocated();
    b[92] = 18;
    assert_eq!(
        attempt.allocation(&b, node).unwrap().err().unwrap().kind,
        "videoProtocolUnsupported"
    );
    let mut result = result_packet(0);
    for n in 0..48 {
        assert!(attempt.decision(&result[..n]).is_none());
    }
    for index in [8, 9, 16, 35, 40, 47] {
        result[index] ^= 1;
        assert!(attempt.decision(&result).is_none());
        result[index] ^= 1;
    }
}

#[test]
fn same_subnet_relay_session_needs_matching_sid_not_just_uid() {
    let node=socket();
    let addr=node.local_addr().unwrap();
    let server=std::thread::spawn(move || {
        let (_,peer)=receive(&node);
        node.send_to(&exchange_wire(&result_packet(0),false),peer).unwrap();
        let (req,peer)=receive(&node);
        assert_eq!(&req[8..11], &[9,2,0x24]);
        let mut wrong=allocated();
        wrong[72]^=1;
        for b in [wrong,result_packet(-7)] {
            node.send_to(&exchange_wire(&b,false),peer).unwrap();
        }
        std::thread::sleep(Duration::from_millis(1900));
    });
    let attempt=Attempt{uid:UID,sid:SID,stop:&AtomicBool::new(false)};
    let mut net=CameraNetworkEvidence::tutk();
    net.phase=CameraTransportPhase::Punch;
    net.same_subnet=Some(true);
    let e=attempt.relay(&socket(),addr,&mut net).err().unwrap();
    assert_eq!(e.kind,"videoTutkRemoteUnavailable");
    assert_eq!(net.relay_status,Some("pending"));
    assert!(matches!(net.direct_phase,Some(CameraTransportPhase::Punch)));
    assert_eq!(net.remote_probe.unwrap().matching_replies,2);
    server.join().unwrap();
}

#[test]
fn relay_denial_is_final_and_never_becomes_a_cloud_retry() {
    let node = socket();
    let addr = node.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (req, peer) = receive(&node);
        assert_eq!(&req[8..11], &[7, 2, 0x24]);
        let mut stale = result_packet(0);
        stale[47] ^= 1;
        for b in [stale, allocated(), result_packet(-22)] {
            node.send_to(&exchange_wire(&b, false), peer).unwrap();
        }
    });
    let attempt = Attempt {
        uid: UID,
        sid: SID,
        stop: &AtomicBool::new(false),
    };
    let mut net = CameraNetworkEvidence::tutk();
    net.phase = CameraTransportPhase::Rendezvous;
    let e = attempt.relay(&socket(), addr, &mut net).err().unwrap();
    assert_eq!(net.relay_status, Some("denied"));
    assert_eq!(e.kind, "videoAuthRejected");
    assert!(!e.retryable);
    assert!(!connect::can_try_alternate(&connect::tutk_failure(e, net)));
    server.join().unwrap();
}

#[test]
fn a_scoped_refusal_or_sleep_message_stops_before_relay_or_alternates() {
    for (kind, expected) in [
        (0x29, "cameraOff"),
        (0x2e, "videoAuthRejected"),
        (0x27, "offline"),
    ] {
        let node = socket();
        let addr = node.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (_, peer) = receive(&node);
            let response = response(40, [kind, 2, 0x43]);
            node.send_to(&exchange_wire(&response, false), peer)
                .unwrap();
        });
        let attempt = Attempt {
            uid: UID,
            sid: SID,
            stop: &AtomicBool::new(false),
        };
        let mut net = CameraNetworkEvidence::tutk();
        net.phase = CameraTransportPhase::Rendezvous;
        let e = attempt.relay(&socket(), addr, &mut net).err().unwrap();
        assert_eq!(e.kind, expected);
        assert!(!e.retryable);
        assert!(!connect::can_try_alternate(&connect::tutk_failure(e, net)));
        server.join().unwrap();
    }
}

#[test]
fn relay_unavailable_can_fall_back_only_before_handshake() {
    let mut net = CameraNetworkEvidence::tutk();
    net.route = "relay";
    for phase in [
        CameraTransportPhase::RelayRequest,
        CameraTransportPhase::RelaySession,
    ] {
        net.phase = phase;
        assert!(connect::can_try_alternate(&connect::tutk_failure(
            unavailable(),
            net.clone()
        )));
    }
    net.phase = CameraTransportPhase::Handshake;
    assert!(!connect::can_try_alternate(&connect::tutk_failure(
        unavailable(),
        net
    )));
}

async fn live_fixture(relayed: bool) {
    let master = socket();
    let addr = master.local_addr().unwrap();
    let cloud = fixture_cloud(|endpoint, _| {
        assert_eq!(endpoint, "/v2/device/miss_get_vendor");
        Ok(
            json!({"vendor":{"vendor":1,"vendor_params":{"p2p_id":std::str::from_utf8(&UID).unwrap()}},
            "public_key":format!("09{}", "00".repeat(31)), "sign":"offline-only"}),
        )
    });
    let mut device: crate::models::Device = serde_json::from_value(json!({
        "did":"fixture","model":"chuangmi.camera.ipc009","name":"fixture","roomId":"","roomName":"","online":true
    })).unwrap();
    device.firmware_version = Some("3.5.3_0399".into());
    let config = negotiate_with_host(&cloud, &device, None, &|| Ok(()))
        .await
        .unwrap();
    assert_eq!(config.tutk_remote, Some(CameraTutkRemote::Eligible));
    let key = *config.miss().unwrap().key;
    let server = std::thread::spawn(move || {
        let node = socket();
        let peer = socket();
        let (q, source) = receive(&master);
        let send = |s: &UdpSocket, b: &[u8]| {
            s.send_to(&exchange_wire(b, false), source).unwrap();
        };
        assert_eq!(q.len(), 54);
        assert_eq!(&q[8..11], &[7, 16, 0x18]);
        assert_eq!(&q[16..36], &UID);
        assert_eq!(q[52], 6);
        send(&peer, &directory(peer.local_addr().unwrap().port()));
        master
            .send_to(
                &prefix_reply(directory(node.local_addr().unwrap().port())),
                source,
            )
            .unwrap();
        let (lookup, from) = receive(&node);
        assert_eq!(from, source);
        assert_eq!(lookup.len(), 112);
        assert_eq!(&lookup[8..11], &[3, 2, 0x34]);
        assert_eq!(&lookup[100..108], &SID);
        let mut reply = response(132, [1, 3, 0x43]);
        reply[38..40].copy_from_slice(&peer.local_addr().unwrap().port().to_be_bytes());
        reply[40..44].copy_from_slice(&Ipv4Addr::LOCALHOST.octets());
        reply[116..124].copy_from_slice(&SID);
        node.send_to(&prefix_reply(reply), source).unwrap();
        let (punch, from) = receive(&peer);
        assert_eq!(from, source);
        assert_eq!(&punch[8..11], &[2, 4, 0x33]);
        assert_eq!(&punch[36..44], &SID);
        let link = if relayed {
            // Silence on the direct path, then one allocation on the same socket.
            let (request, from) = receive(&node);
            assert_eq!(from, source);
            assert_eq!(request.len(), 52);
            assert_eq!(&request[8..11], &[7, 2, 0x24]);
            assert_eq!(&request[16..36], &UID);
            assert_eq!(&request[36..44], &SID);
            assert_eq!(&request[44..], &[60, 0, 0, 0, 5, 0, 0, 0]);
            send(&node, &result_packet(-7));
            send(&node, &result_packet(0));
            let info = receive(&node).0;
            assert_eq!(info.len(), 60);
            assert_eq!(&info[8..11], &[9, 2, 0x24]);
            assert_eq!(&info[36..44], &SID);
            assert_eq!(
                &info[44..],
                &[1, 0, 0, 0, 7, 0, 3, 3, 25, 0, 0, 0, 0, 0, 0, 0]
            );
            // The vendor SDK keeps the allocation source as its media node.
            // A forged allocation and an address in the body cannot redirect it.
            let mut allocation = allocated();
            allocation[38..40].copy_from_slice(&peer.local_addr().unwrap().port().to_be_bytes());
            allocation[40..44].copy_from_slice(&Ipv4Addr::LOCALHOST.octets());
            peer.send_to(&prefix_reply(allocation.clone()), source).unwrap();
            let mut stale = allocation.clone();
            stale[72] ^= 1;
            node.send_to(&prefix_reply(stale), source).unwrap();
            node.send_to(&prefix_reply(allocation), source).unwrap();
            let ack = receive(&node).0;
            assert_eq!(&ack[8..11], &[12, 3, 0x24]);
            assert_eq!(&ack[12..14], &[0x22, 0x33]);
            assert_eq!(&ack[36..44], &SID);
            &node
        } else {
            let mut ack = response(52, [4, 4, 0x33]);
            send(&peer, &ack); // delayed response for another session
            ack[36..44].copy_from_slice(&SID);
            send(&peer, &ack);
            assert_eq!(&receive(&peer).0[8..11], &[4, 4, 0x33]);
            &peer
        };
        let outgoing = || {
            let (b, from) = receive(link);
            assert_eq!(from, source);
            if relayed {
                assert_eq!(&b[8..11], &[4, 5, 0x24]);
                assert_eq!(&b[12..14], &[0x22, 0x33]);
                assert_eq!(&b[20..28], &SID);
            }
            b
        };
        let inbound = |payload: &[u8]| {
            let mut b = packet(8, payload);
            if relayed {
                b[8..11].copy_from_slice(&[3, 5, 0x42]);
                b[12..14].copy_from_slice(&[0x22, 0x33]);
                b[16] = 12;
                b[20..28].copy_from_slice(&SID);
            }
            b
        };
        for _ in 0..2 {
            assert_eq!(&outgoing()[52..56], b"Miss");
        }
        if relayed {
            let mut alive = vec![0; 24];
            alive[..6].copy_from_slice(&[4, 2, 25, 10, 8, 0]);
            alive[8..11].copy_from_slice(&[0x23, 5, 0x42]);
            alive[12..14].copy_from_slice(&[0x22, 0x33]);
            alive[16..].copy_from_slice(&SID);
            send(link, &alive);
            let pong = receive(link).0;
            assert_eq!(&pong[8..11], &[0x24, 5, 0x24]);
            assert_eq!(&pong[16..], &SID);
        }
        let mut started = [0; 56];
        started[1] = 0x14;
        if relayed {
            send(link, &packet(8, &started));
            for index in [12, 20, 27] {
                let mut bad = inbound(&started);
                bad[index] ^= 1;
                send(link, &bad);
            }
        }
        send(link, &inbound(&started));
        let auth = outgoing();
        assert_eq!(&auth[56..60], &0x100u32.to_le_bytes());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&auth[60..]).unwrap()["sign"],
            "offline-only"
        );
        let mut ok = vec![0; 28];
        ok[1] = 0x70;
        ok.extend_from_slice(&0x101u32.to_le_bytes());
        ok.extend_from_slice(br#"{"result":"success"}"#);
        send(link, &inbound(&ok));
        assert_eq!(outgoing()[28], 9);
        let play = outgoing();
        let plain = crate::camera::crypt(&play[68..], &key, &play[60..68]).unwrap();
        assert_eq!(&plain[..4], &0x102u32.to_be_bytes());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&plain[4..]).unwrap()["videoquality"],
            1
        );
        send(link, &inbound(&fragment(1, 0, 1, 0x20, true, &[0xcc; 48])));
        assert_eq!(outgoing()[28], 9);

        // The reverse AV subscription must survive the same allocation and
        // session filters as video, without changing channel zero's routing.
        let mut subscribe = inbound(&[0; 24]);
        subscribe[14] = 1;
        subscribe[29] = 0x20;
        send(link, &subscribe);
        let response = outgoing();
        assert_eq!((response[14], response[29]), (1, 0x21));
        let audio = outgoing();
        assert_eq!((audio[14], audio[28]), (1, 3));
        let (_, miss) = crate::camera::tutk25::Assembly::default().add(&audio[28..]).unwrap();
        assert_eq!(&miss[4..8], &1027u32.to_le_bytes());
        assert_eq!(crate::camera::crypt(&miss[40..], &key, &miss[32..40]).unwrap(), [0xd5; 160]);
        send(link, &inbound(&fragment(2, 1, 1, 0x20, true, &[0xcd; 48])));
        assert_eq!(outgoing()[28], 9);
        if relayed {
            let bye = receive(link).0;
            assert_eq!(&bye[8..11], &[0x14, 5, 0x24]);
            assert_eq!(&bye[16..], &SID);
        }
    });
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    let mut network = CameraNetworkEvidence::tutk();
    network.route = "punch";
    network.same_subnet = Some(false);
    network.path = CameraNetworkPath::CrossSubnet;
    let conn = Attempt {
        uid: UID,
        sid: SID,
        stop: &stop,
    }
    .connect(socket(), &[addr], Dialect::Miss { allow_18: false }, &mut network)
    .unwrap();
    let mut session = session::Connection::Tutk(conn);
    authenticate(&mut session, &config, &stop, Duration::from_secs(3)).unwrap();
    let sd = crate::camera::media_control::quality_value_for(
        &device.model, device.firmware_version.as_deref(), "sd",
    ).unwrap();
    session
        .start_video(&device.model, &json!({"videoquality":sd,"enableaudio":1}), sd, &key, &stop)
        .unwrap();
    let mut frame = None;
    while frame.is_none() && start.elapsed() < Duration::from_secs(4) {
        frame = session.next().unwrap();
    }
    assert_eq!(frame, Some((2, vec![0xcc; 48])));
    assert!(session.next().unwrap().is_none());
    assert!(session.speaker_ready());
    let mut miss = vec![0; 32];
    miss[..4].copy_from_slice(&168u32.to_le_bytes());
    miss[4..8].copy_from_slice(&1027u32.to_le_bytes());
    miss.extend([7; 8]);
    miss.extend(crate::camera::crypt(&[0xd5; 160], &key, &[7; 8]).unwrap());
    session.send_microphone(&miss).unwrap();
    assert_eq!(session.next().unwrap(), Some((2, vec![0xcd; 48])));
    let evidence = session.diagnostics(start, 0);
    drop(session);
    server.join().unwrap();
    if relayed {
        assert_eq!(network.relay_status, Some("allocated"));
        assert_eq!(evidence.relay_status, Some("allocated"));
        assert!(matches!(
            network.direct_phase,
            Some(CameraTransportPhase::Punch)
        ));
    }
    assert_eq!(
        (
            evidence.protocol_id,
            evidence.tutk_version,
            evidence.route,
            evidence.same_subnet
        ),
        (
            Some(1),
            Some(25),
            Some(if relayed { "relay" } else { "punch" }),
            Some(false)
        )
    );
    let text = serde_json::to_string(&evidence).unwrap();
    for secret in ["offline-only", "FIXTUREUID", "127.0.0.1"] {
        assert!(!text.contains(secret));
    }
}

#[test]
fn unsupported_generation_stops_without_a_relay_retry() {
    let unsupported = [16, 18, 26, 255];
    for version in unsupported {
        assert!(!(Dialect::Miss { allow_18: false }).accepts(version, false));
        assert!(!(Dialect::Miss { allow_18: true }).accepts(version, true));
    }
    assert!((Dialect::Miss { allow_18: true }).accepts(18, false));
    assert!((Dialect::Miss { allow_18: false }).accepts(25, true));
}

#[test]
fn legacy_remote_discovery_reports_the_generation_without_sending_an_av_login() {
    for version in [16, 18, 25] {
        let master = socket();
        let mut network = CameraNetworkEvidence::tutk();
        network.route = "punch";
        let address = master.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            let node = socket();
            let peer = socket();
            let (_, from) = receive(&master);
            let send = |socket: &UdpSocket, bytes: &[u8]| {
                socket.send_to(&prefix_reply(bytes.to_vec()), from).unwrap();
            };
            send(&master, &directory(node.local_addr().unwrap().port()));
            let (_, reply) = receive(&node);
            assert_eq!(reply, from);
            let mut rendezvous = response(132, [1, 3, 0x43]);
            rendezvous[38..40].copy_from_slice(&peer.local_addr().unwrap().port().to_be_bytes());
            rendezvous[40..44].copy_from_slice(&Ipv4Addr::LOCALHOST.octets());
            rendezvous[116..124].copy_from_slice(&SID);
            send(&node, &rendezvous);
            let (punch, reply) = receive(&peer);
            assert_eq!(reply, from);
            assert_eq!(&punch[8..11], &[2, 4, 0x33]);
            let mut confirmed = response(52, [4, 4, 0x33]);
            confirmed[2] = version;
            confirmed[36..44].copy_from_slice(&SID);
            peer.send_to(&exchange_wire(&confirmed, false), from).unwrap();
            assert_eq!(&receive(&peer).0[8..11], &[4, 4, 0x33]);
            peer.set_read_timeout(Some(Duration::from_millis(150))).unwrap();
            assert!(is_timeout(&peer.recv_from(&mut [0u8; 1501]).unwrap_err()));
        });
        let stop = AtomicBool::new(false);
        let conn = Attempt { uid: UID, sid: SID, stop: &stop }
            .connect(socket(), &[address], Dialect::Legacy { username: None }, &mut network).unwrap();
        let media = conn.diagnostics(Instant::now(), 0);
        assert_eq!(media.tutk_version, Some(version));
        assert!(media.client_start_ms.is_none());
        assert_eq!(network.observed_version, Some(version));
        drop(conn);
        worker.join().unwrap();
    }
}

#[test]
fn signed_legacy_18_uses_the_legacy_start_and_bounded_media_frame() {
    use crate::camera::{legacy::Profile, session};
    let peer = socket();
    let socket = socket();
    socket.connect(peer.local_addr().unwrap()).unwrap();
    let local = socket.local_addr().unwrap();
    let key = [0x7b; 32];
    let task = std::thread::spawn(move || {
        for _ in 0..2 {
            let (hello, from) = receive(&peer);
            assert_eq!(from, local);
            assert_eq!(&hello[52..62], b"signed-av!");
            assert!(hello[309..566].iter().all(|&b| b == 0));
        }
        let mut body = [0; 56];
        body[1] = 0x14;
        let mut response = packet(8, &body);
        response[2] = 18;
        response[20..28].copy_from_slice(&SID);
        let mut stale = response.clone();
        stale[27] ^= 1;
        peer.send_to(&exchange_wire(&stale, false), local).unwrap();
        peer.send_to(&exchange_wire(&response, false), local).unwrap();
        for (command, payload) in [(0x0300u32, &b"{}"[..]), (0x01ff, &b"{}"[..]), (0x0320, &br#"{"videoquality":1}"#[..])] {
            let (command_packet, from) = receive(&peer);
            assert_eq!(from, local);
            assert_eq!(&command_packet[52..56], &command.to_le_bytes());
            assert_eq!(&command_packet[56..], payload);
        }
        let nonce = [0x22; 8];
        let mut frame = vec![0; 24+32];
        frame[..2].copy_from_slice(&[1, 4]);
        frame[14..16].copy_from_slice(&32u16.to_le_bytes());
        frame[24] = 0x4e;
        frame.extend(nonce);
        frame.extend(crate::camera::crypt(&[0, 0, 0, 1, 0x65, 0x80], &key, &nonce).unwrap());
        let mut packet = packet(8, &frame);
        packet[2] = 18;
        packet[20..28].copy_from_slice(&SID);
        peer.send_to(&exchange_wire(&packet, false), local).unwrap();
        assert_eq!(&receive(&peer).0[52..56], &0x02ffu32.to_le_bytes());
    });
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    let conn = Connection::start_peer(socket, SID, 18, Dialect::Legacy { username: Some("signed-av!") },
        Some(false), &stop, start + Duration::from_secs(2), None).unwrap();
    let mut conn = session::Connection::Tutk(conn);
    Profile::ChuangmiV2.start(&mut conn, 1, &stop).unwrap();
    let (channel, bytes) = conn.next().unwrap().unwrap();
    assert_eq!(channel, 2);
    let (codec, _, _, media) = Profile::ChuangmiV2.media(&bytes, &key, start).unwrap().unwrap();
    assert_eq!((codec, media), (4, vec![0, 0, 0, 1, 0x65, 0x80]));
    Profile::stop(&mut conn);
    task.join().unwrap();
}
