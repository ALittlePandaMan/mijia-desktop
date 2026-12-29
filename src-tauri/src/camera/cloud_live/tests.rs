use super::*;
use crate::camera::{tests::fixture_cloud, ts};
use std::sync::Mutex;

const PLAYLIST: &str =
    "https://cn01.livestreaming.io.mi.com/hlstranscoder/fixture/playlist.m3u8?sign=canary";

fn device() -> Device {
    let mut device: Device = serde_json::from_value(json!({
        "did":"fixture", "model": MODEL, "specType":SPEC, "name":"fixture", "roomId":"room",
        "roomName":"room","online":true
    }))
    .unwrap();
    device.firmware_version = Some("4.1.8_0094".into());
    device
}

fn panel() -> DevicePanel {
    crate::spec::parse_panel(&device(), &json!({"type": SPEC, "services":[
        {"iid":3,"type":"urn:miot-spec-v2:service:camera-stream-for-amazon-alexa:00007830:mijia-v3:1",
         "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:stream-status","format":"uint8","access":["read"]}]},
        {"iid":4,"type":"urn:miot-spec-v2:service:camera-stream-for-google-home:00007831:mijia-v3:1",
         "properties":[
            {"iid":2,"type":"urn:miot-spec-v2:property:video-attribute","format":"uint8","access":[],
              "value-list":[{"value":0,"description":"Auto"},{"value":2,"description":"640_360_20"}]},
            {"iid":5,"type":"urn:miot-spec-v2:property:stream-address","format":"string","access":[]}
         ],
         "actions":[{"iid":1,"type":"urn:miot-spec-v2:action:start-hls-stream","in":[2],"out":[5]},
                    {"iid":2,"type":"urn:miot-spec-v2:action:stop-stream","in":[],"out":[]}]}
    ]})).unwrap()
}

fn miss_response(vendor: u8, peer: &str) -> Value {
    json!({
        "vendor":{"vendor":vendor,"vendor_params":{"p2p_id":peer}},
        "public_key":format!("09{}", "00".repeat(31)),
        "sign":format!("canary-receipt-{vendor}")
    })
}

#[tokio::test]
async fn off_lan_cs2_selection_needs_a_new_explicit_grant_and_fresh_keys() {
    use crate::camera::negotiate_with_host;
    for (vendor, peer) in [(4, "TEST-1234-ABCD"), (1, "FIXTURE-UID"), (6, "unknown"), (4, "bad")] {
        let keys = Arc::new(Mutex::new(Vec::new()));
        let seen = keys.clone();
        let cloud = Arc::new(fixture_cloud(move |path, body| {
            assert_eq!(path, "/v2/device/miss_get_vendor");
            let mut sent = seen.lock().unwrap();
            let body = body.unwrap();
            assert_eq!(body["did"], "fixture");
            let key = body["app_pubkey"].as_str().unwrap().to_owned();
            assert_eq!(key.len(), 64);
            assert!(!sent.contains(&key));
            sent.push(key);
            if sent.len() == 1 {
                assert_eq!(body["support_vendors"], "TUTK_CS2_MTP");
                return Ok(miss_response(1, "FIXTURE-UID"));
            }
            assert_eq!(sent.len(), 2);
            assert_eq!(body["support_vendors"], "CS2");
            assert_eq!(body["obsolete_tutk"], "1");
            Ok(miss_response(vendor, peer))
        }));
        let mut config = negotiate_with_host(&cloud, &device(), None, &|| Ok(())).await.unwrap();
        let old_public = config.miss().unwrap().public.clone();
        let req = request(&cloud, &device(), &panel(), 1).unwrap();
        let stop = AtomicBool::new(false);
        let result = req.select_remote(&mut config, &stop).await;
        assert_eq!(keys.lock().unwrap().len(), 2);
        if peer == "bad" {
            let error = result.unwrap_err();
            assert_eq!(error.kind, "videoNegotiationInvalid");
            assert!(!serde_json::to_string(&error).unwrap().contains("canary"));
            assert_eq!(config.protocol, Protocol::Tutk);
        } else if vendor == 4 {
            assert_eq!(result.unwrap(), None);
            assert_eq!(config.protocol, Protocol::Cs2);
            assert_eq!(config.initial_vendor, Some(1));
            assert_ne!(config.miss().unwrap().public, old_public);
            assert_eq!(config.uid.as_ref().unwrap().as_str(), peer);
            assert_eq!(config.miss().unwrap().sign.as_str(), "canary-receipt-4");
        } else {
            let outcome = if vendor == 1 { RemoteOffer::TutkOnly } else { RemoteOffer::Unsupported };
            assert_eq!(result.unwrap(), Some(outcome));
            assert_eq!(config.protocol, Protocol::Tutk);
            assert_eq!(config.miss().unwrap().public, old_public);
        }
    }
}

#[tokio::test]
async fn remote_offer_respects_previous_negotiation_cancellation_privacy_and_denial() {
    let cloud = Arc::new(fixture_cloud(|_, _| panic!("unexpected extra request")));
    let req = request(&cloud, &device(), &panel(), 1).unwrap();
    let mut config = super::super::negotiate_with_host(
        &fixture_cloud(|_, _| Ok(miss_response(1, "FIXTURE-UID"))),
        &device(), None, &|| Ok(()),
    ).await.unwrap();
    let stop = AtomicBool::new(false);
    config.initial_vendor = Some(6);
    assert_eq!(req.select_remote(&mut config, &stop).await.unwrap(), None);
    config.initial_vendor = None;
    assert_eq!(req.select_remote(&mut config, &AtomicBool::new(true)).await.unwrap_err().kind, "staleContext");
    let gate = Arc::new(power::PrivacyGate::default());
    config.privacy = Some((gate.clone(), gate.revision().unwrap()));
    let denied = Arc::new(fixture_cloud(|path, _| {
        assert_eq!(path, "/v2/device/miss_get_vendor");
        Err(AppError::new("permissionDenied", "denied", false))
    }));
    let rejected = request(&denied, &device(), &panel(), 1).unwrap();
    assert_eq!(rejected.select_remote(&mut config, &stop).await.unwrap_err().kind, "permissionDenied");
    let revoked = Arc::new(fixture_cloud(move |_, _| {
        let _ = gate.observe(power::PrivacyState::Blocked, gate.revision().unwrap());
        Ok(miss_response(4, "TEST-1234-ABCD"))
    }));
    let revoked = request(&revoked, &device(), &panel(), 1).unwrap();
    assert!(revoked.select_remote(&mut config, &stop).await.is_err());
    assert_eq!(config.protocol, Protocol::Tutk);
}

#[test]
fn only_verified_awake_owned_v3_is_eligible() {
    let cloud = fixture_cloud(|_, _| panic!("unexpected request"));
    let mut home: Home = serde_json::from_value(
        json!({"id":"home","ownerId":"1","name":"fixture","shared":false,"rooms":[]}),
    )
    .unwrap();
    let mut device = device();
    let mut reading = power::Reading {
        privacy: power::PrivacyState::Allowed,
        prior: None,
        snapshot: power::Snapshot {
            awake: Some(true),
            supported: true,
            writable: true,
            reason: None,
        },
    };
    assert!(can_fallback(
        Protocol::Tutk,
        &cloud,
        &home,
        &device,
        &reading
    ));
    assert!(!can_fallback(
        Protocol::Cs2,
        &cloud,
        &home,
        &device,
        &reading
    ));
    for state in [power::PrivacyState::Unknown, power::PrivacyState::Blocked] {
        reading.privacy = state;
        assert!(!can_fallback(
            Protocol::Tutk,
            &cloud,
            &home,
            &device,
            &reading
        ));
    }
    reading.privacy = power::PrivacyState::Allowed;
    reading.snapshot.awake = None;
    assert!(!can_fallback(
        Protocol::Tutk,
        &cloud,
        &home,
        &device,
        &reading
    ));
    home.shared = true;
    assert!(!eligible(&cloud, &home, &device));
    home.shared = false;
    device.owner_id = Some("other".into());
    assert!(!eligible(&cloud, &home, &device));
    device.owner_id = None;
    device.firmware_version = Some("3.5.1_0069".into());
    assert!(!eligible(&cloud, &home, &device));
    device.firmware_version = None;
    assert!(!eligible(&cloud, &home, &device));
    assert!(binding(&panel(), "fixture", 0).is_ok());
    assert!(binding(&panel(), "other", 0).is_err());
    assert!(binding(&panel(), "fixture", 1).is_err());
    let mut invalid = panel();
    invalid.services[1].actions[0].out = vec![7];
    assert!(binding(&invalid, "fixture", 0).is_err());
}

#[tokio::test]
async fn ipc009_hls_is_bound_to_its_own_spec_and_awake_owned_session() {
    let cloud = Arc::new(fixture_cloud(|_, _| panic!("qualification must not send an action")));
    let mut device = device();
    device.model = "chuangmi.camera.ipc009".into();
    device.spec_type = hls_spec(&device.model).map(String::from);
    device.firmware_version = Some("3.5.3_0399".into());
    let mut panel = panel();
    panel.model = device.model.clone();
    panel.spec_type = device.spec_type.clone();
    let mut home = Home {
        id: "10".into(), owner_id: "1".into(), shared: false, virtual_shared: false,
        ..Home::shared_devices()
    };
    let mut reading = power::Reading {
        privacy: power::PrivacyState::Allowed, prior: None,
        snapshot: power::snapshot(&panel, false, true),
    };
    reading.snapshot.awake = Some(true);
    assert!(can_fallback(Protocol::Tutk, &cloud, &home, &device, &reading));
    assert!(request(&cloud, &device, &panel, 1).is_ok());
    assert!(!can_fallback(Protocol::Cs2, &cloud, &home, &device, &reading));
    home.shared = true;
    assert!(!eligible(&cloud, &home, &device));
    home.shared = false;
    reading.snapshot.awake = None;
    assert!(!can_fallback(Protocol::Tutk, &cloud, &home, &device, &reading));
    panel.spec_type = Some(SPEC.into());
    assert!(request(&cloud, &device, &panel, 1).is_err());
    device.model = "chuangmi.camera.v3".into();
    assert!(!eligible(&cloud, &home, &device));
}

#[test]
fn https_scope_and_receipt_identity_are_mandatory() {
    for url in [
        "http://cn.livestreaming.io.mi.com/hlstranscoder/f/playlist.m3u8",
        "https://cn.livestreaming.io.mi.com.invalid/hlstranscoder/f/playlist.m3u8",
        "https://127.0.0.1/hlstranscoder/f/playlist.m3u8",
        "https://us.livestreaming.io.mi.com/hlstranscoder/f/playlist.m3u8",
        "https://a:b@cn.livestreaming.io.mi.com/hlstranscoder/f/playlist.m3u8",
        "https://cn.livestreaming.io.mi.com:8443/hlstranscoder/f/playlist.m3u8",
        "https://cn.livestreaming.io.mi.com/hlstranscoder/x/../f/playlist.m3u8",
    ] {
        assert!(hls::playlist_url(url).is_err());
    }
    for reply in [
        json!({"code":1}),
        json!({"code":0,"did":"wrong"}),
        json!({"code":0,"siid":3}),
        json!({"code":0,"aiid":2}),
    ] {
        assert!(!accepted(&reply, "fixture"));
    }
    assert!(address(&json!({"out":[PLAYLIST]})).is_ok());
    assert!(address(&json!({"out":[{"piid":5,"value":PLAYLIST}]})).is_ok());
    assert!(address(&json!({"out":[{"piid":7,"value":PLAYLIST}]})).is_err());
}

#[test]
fn playlist_is_bounded_and_cannot_redirect_or_replay_sequences() {
    let base = hls::playlist_url(PLAYLIST).unwrap();
    let playlist =
        b"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:40\n#EXTINF:2,\na.ts\n#EXTINF:2,\nb.ts?sign=canary\n";
    let (last, url) = hls::next_segment(&base, playlist, None).unwrap().unwrap();
    assert_eq!(last, 41);
    assert!(url.path().ends_with("/b.ts"));
    assert!(hls::next_segment(&base, playlist, Some(last))
        .unwrap()
        .is_none());
    assert_eq!(
        hls::next_segment(&base, playlist, Some(39))
            .unwrap()
            .unwrap()
            .0,
        40
    );
    for target in [
        "../a.ts",
        "nested/a.ts",
        "%2e%2e/a.ts",
        "https://example.org/a.ts",
        "//localhost/a.ts",
        "a.m3u8",
        "#EXT-X-KEY:METHOD=AES-128,URI=\"a\"\na.ts",
        "#EXT-X-MAP:URI=\"a.mp4\"\na.ts",
    ] {
        let data = format!("#EXTM3U\n#EXTINF:1,\n{target}\n");
        assert!(hls::next_segment(&base, data.as_bytes(), None).is_err());
    }
    assert!(hls::next_segment(&base, &vec![0; hls::PLAYLIST_LIMIT + 1], None).is_err());
    assert!(hls::video(&[0x47; 187], &mut ts::Mux::default()).is_err());
    assert!(hls::video(&vec![0; hls::SEGMENT_LIMIT + 1], &mut ts::Mux::default()).is_err());
}

struct FakeSegments;
impl hls::Source for FakeSegments {
    async fn fetch(&self, url: &Url, limit: usize) -> hls::FetchResult {
        if url.path().ends_with(".m3u8") {
            assert_eq!(limit, hls::PLAYLIST_LIMIT);
            return Ok(b"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:8\n#EXTINF:2,\nfixture.ts\n".to_vec());
        }
        assert!(url.path().ends_with("/fixture.ts"));
        assert_eq!(limit, hls::SEGMENT_LIMIT);
        ts::Mux::default().video(
            4,
            0,
            &[0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2, 0, 0, 1, 0x65, 3],
            true,
        ).map_err(|_| hls::FetchError::Body)
    }
}

struct ScriptedReads {
    errors: Vec<hls::FetchError>,
    calls: AtomicU64,
}

impl ScriptedReads {
    fn new(errors: Vec<hls::FetchError>) -> Self {
        Self { errors, calls: AtomicU64::new(0) }
    }
}

impl hls::Source for ScriptedReads {
    async fn fetch(&self, url: &Url, limit: usize) -> hls::FetchResult {
        let index = self.calls.fetch_add(1, Ordering::Relaxed) as usize;
        if let Some(&error) = self.errors.get(index) {
            assert_eq!(url.as_str(), PLAYLIST);
            return Err(error);
        }
        FakeSegments.fetch(url, limit).await
    }
}

#[tokio::test]
async fn only_temporary_first_playlist_reads_can_repeat() {
    use hls::FetchError::*;
    let url = hls::playlist_url(PLAYLIST).unwrap();
    for (error, kind) in [
        (Http(401), "videoCloudLiveDenied"),
        (Http(403), "videoCloudLiveDenied"),
        (Http(429), "videoCloudLiveUnavailable"),
        (Http(302), "videoCloudLiveUnavailable"),
        (Timeout, "videoCloudLiveTimeout"),
        (Size, "videoCloudLiveFormat"),
    ] {
        let source = ScriptedReads::new(vec![error]);
        let mut stats = evidence();
        let failure = read_media(&source, &url, CameraStage::CloudPlaylist, Instant::now(), &mut stats)
            .await.unwrap_err();
        assert_eq!(source.calls.load(Ordering::Relaxed), 1);
        assert_eq!(failure.kind, kind);
        assert!(!failure.retryable);
        let projected = serde_json::to_value(&failure).unwrap();
        assert_eq!(projected["cameraDiagnostic"]["stage"], "cloudPlaylist");
        if let Http(code) = error {
            assert_eq!(projected["cameraDiagnostic"]["businessCode"], code);
            assert_eq!(stats.cloud_read.unwrap().http_status, Some(code));
        }
        assert!(!serde_json::to_string(&(stats, failure)).unwrap().contains("canary"));
    }
    for (stage, packets) in [(CameraStage::CloudSegment, 0), (CameraStage::CloudPlaylist, 1)] {
        let source = ScriptedReads::new(vec![Http(404)]);
        let mut stats = evidence();
        stats.network_packets = packets;
        assert!(read_media(&source, &url, stage, Instant::now(), &mut stats).await.is_err());
        assert_eq!(source.calls.load(Ordering::Relaxed), 1);
    }
}

#[tokio::test]
async fn temporary_playlist_failure_is_bounded_and_preserves_the_last_stage() {
    use hls::FetchError::*;
    let url = hls::playlist_url(PLAYLIST).unwrap();
    let source = ScriptedReads::new(vec![Connect, Http(503), Http(404), Http(404), Http(404), Http(404)]);
    let mut stats = evidence();
    let failure = read_media(&source, &url, CameraStage::CloudPlaylist, Instant::now(), &mut stats)
        .await.unwrap_err();
    assert_eq!(failure.camera_diagnostic.unwrap().business_code, Some(404));
    assert_eq!(source.calls.load(Ordering::Relaxed), 6);
    let read = stats.cloud_read.unwrap();
    assert_eq!((read.attempts, read.http_status, read.phase), (6, Some(404), "http"));
    assert_eq!(stats.network_packets, 0);
}

#[tokio::test]
async fn playlist_warmup_reuses_one_receipt_and_cancels_before_get_or_after_video() {
    use hls::FetchError::*;
    for cancel in [true, false] {
        let actions = Arc::new(Mutex::new(Vec::new()));
        let seen = actions.clone();
        let cloud = Arc::new(fixture_cloud(move |path, body| {
            if path == "/miotspec/prop/get" {
                return Ok(json!([{"did":"fixture","siid":3,"piid":1,"code":0,"value":1}]));
            }
            assert_eq!(path, "/miotspec/action");
            let action = body.unwrap()["params"]["aiid"].as_u64().unwrap();
            seen.lock().unwrap().push(action);
            Ok(json!({"code":0,"out":[PLAYLIST]}))
        }));
        let request = request(&cloud, &device(), &panel(), 0).unwrap();
        let source = ScriptedReads::new(vec![Http(404), Response]);
        let (tx, rx) = queue::channel();
        let poll = AtomicU64::new(0);
        let stop = AtomicBool::new(false);
        let mut diagnostics = evidence();
        let started = Instant::now();
        let viewer = Viewer {tx:&tx,stop:&stop,poll:&poll,started,
            diagnostics:&mut diagnostics,prior:None,shared:None,startup:None};
        let watch = async {
            loop {
                if let Ok(event) = rx.try_recv() {
                    if event.state == "authenticated" {
                        assert_eq!(source.calls.load(Ordering::Relaxed), 0);
                    }
                    if event.state == if cancel { "authenticated" } else { "media" } {
                        stop.store(true, Ordering::Release);
                        return;
                    }
                }
                poll.store(started.elapsed().as_millis() as u64, Ordering::Release);
                sleep(Duration::from_millis(10)).await;
            }
        };
        let (result, ()) = timeout(Duration::from_secs(9), async {
            tokio::join!(request.run(viewer, &source), watch)
        }).await.unwrap();
        assert_eq!(result.unwrap_err().kind, "staleContext");
        assert_eq!(*actions.lock().unwrap(), [1, 2]);
        assert_eq!(source.calls.load(Ordering::Relaxed), if cancel { 0 } else { 4 });
        assert_eq!(diagnostics.network_packets, u64::from(!cancel));
        if !cancel {
            assert!(started.elapsed() >= PLAYLIST_WARMUP);
        }
    }
}

#[tokio::test]
async fn scoped_stream_starts_once_and_stops_only_after_an_accepted_start() {
    for (response, expected) in [
        (json!({"code":0,"out":[PLAYLIST]}), vec![1, 2]),
        (
            json!({"code":0,"out":["http://invalid.test/?key=canary"]}),
            vec![1, 2],
        ),
        (json!({"code":0,"did":"other","out":[PLAYLIST]}), vec![1]),
        (json!({"code":-6}), vec![1]),
        (json!({"code":-704010000}), vec![1]),
        (json!({"code":-704083036}), vec![1]),
        (json!({"code":1}), vec![1]),
    ] {
        let actions = Arc::new(Mutex::new(Vec::<u64>::new()));
        let seen = actions.clone();
        let success = response["out"][0] == PLAYLIST && response.get("did").is_none();
        let code = response["code"].as_i64().unwrap();
        let cloud = Arc::new(fixture_cloud(move |path, body| {
            let body = body.unwrap();
            if path == "/miotspec/prop/get" {
                assert_eq!(body["params"], json!([{"did":"fixture","siid":3,"piid":1}]));
                return Ok(json!([{"did":"fixture","siid":3,"piid":1,"code":0,"value":1}]));
            }
            assert_eq!(path, "/miotspec/action");
            let params = &body["params"];
            assert_eq!(params["did"], "fixture");
            assert_eq!(params["siid"], 4);
            let action = params["aiid"].as_u64().unwrap();
            seen.lock().unwrap().push(action);
            if action == 1 {
                assert_eq!(params["in"], json!([2]));
                return Ok(response.clone());
            }
            assert_eq!(params["in"], json!([]));
            Ok(json!({"code":0}))
        }));
        let request = request(&cloud, &device(), &panel(), 1).unwrap();
        let (tx, rx) = queue::channel();
        let stop = AtomicBool::new(false);
        let poll = AtomicU64::new(0);
        let mut diagnostics = evidence();
        let viewer = Viewer {
            tx: &tx,
            stop: &stop,
            poll: &poll,
            started: Instant::now(),
            diagnostics: &mut diagnostics,
            prior: None,
            shared: None,
            startup: None,
        };
        let watch = async {
            if !success {
                return;
            }
            loop {
                if let Ok(event) = rx.try_recv() {
                    let outward = serde_json::to_string(&event).unwrap();
                    assert!(!outward.contains("canary") && !outward.contains("mi.com"));
                    if event.state == "media" {
                        assert_eq!(event.keyframe, Some(true));
                        assert_eq!(event.codec, Some("h264"));
                        stop.store(true, Ordering::Release);
                        return;
                    }
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        let (result, ()) = timeout(PLAYLIST_WARMUP + Duration::from_secs(2), async {
            tokio::join!(request.run(viewer, &FakeSegments), watch)
        })
        .await
        .unwrap();
        let error = result.unwrap_err();
        assert!(!error.message.contains("canary"));
        if !success {
            assert!(!error.retryable);
            let diag = error.camera_diagnostic.as_ref().unwrap();
            assert!(matches!(diag.stage, CameraStage::CloudReceipt));
            assert_eq!(diag.protocol_id, Some(1));
            assert_eq!(diag.business_code, (code < 0).then_some(code));
            assert_eq!(error.kind, match code {
                -704010000 => "videoCloudLiveDenied",
                -704083036 => "videoCloudLiveTimeout",
                -6 => "videoCloudLiveUnavailable",
                _ => "videoCloudLiveFormat",
            });
        }
        assert_eq!(*actions.lock().unwrap(), expected);
    }
}

#[tokio::test]
async fn unavailable_or_mismatched_status_never_starts_a_stream() {
    for (did, value) in [("fixture", 2), ("fixture", 3), ("other", 1)] {
        let cloud = Arc::new(fixture_cloud(move |path, _| {
            assert_eq!(path, "/miotspec/prop/get");
            Ok(json!([{"did":did,"siid":3,"piid":1,"code":0,"value":value}]))
        }));
        let req = request(&cloud, &device(), &panel(), 0).unwrap();
        assert!(ensure_available(&req).await.is_err());
    }
}

#[test]
fn fallback_only_precedes_a_direct_handshake() {
    use crate::error::{
        CameraNetworkEvidence, CameraNetworkPath as Path, CameraTransportPhase as Phase,
    };
    let mut network = CameraNetworkEvidence::tutk();
    network.path = Path::CrossSubnet;
    network.same_subnet = Some(false);
    let error = |kind: &str, network| {
        crate::camera::connect::tutk_failure(AppError::new(kind, "fixture", false), network)
    };
    assert!(no_direct_path(&error(
        "videoTutkRemoteUnavailable",
        network.clone()
    )));
    assert!(!no_direct_path(&error(
        "videoAuthRejected",
        network.clone()
    )));
    network.phase = Phase::Discovery;
    network.path = Path::OnLink;
    network.same_subnet = Some(true);
    assert!(no_direct_path(&error(
        "videoConnectTimeout",
        network.clone()
    )));
    network.target_replies = 1;
    assert!(!no_direct_path(&error(
        "videoConnectTimeout",
        network.clone()
    )));
    network.target_replies = 0;
    network.phase = Phase::Handshake;
    assert!(!no_direct_path(&error("videoConnectTimeout", network.clone())));
    network.phase = Phase::Discovery;
    network.path = Path::Unknown;
    network.same_subnet = None;
    assert!(no_direct_path(&error("videoConnectTimeout", network)));
}

#[tokio::test]
async fn v3_hd_quality_maps_to_auto_hls_attribute() {
    let cloud = Arc::new(fixture_cloud(|_, _| panic!("unexpected request")));
    // quality 0 (auto) and 2 (HD) both map to wire_quality 0 so mijia.camera.v3
    // HD streams do not disable remote CS2 / cloud HLS fallback.
    assert!(request(&cloud, &device(), &panel(), 0).is_ok());
    assert!(request(&cloud, &device(), &panel(), 1).is_ok());
    assert!(request(&cloud, &device(), &panel(), 2).is_ok());
}

#[test]
#[ignore = "requires local FFmpeg with libx264; synthetic offline video and audio only"]
fn hls_roundtrip_retains_video_frames_and_removes_audio() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let input = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=10:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=2",
            "-c:v",
            "libx264",
            "-bf",
            "0",
            "-g",
            "10",
            "-c:a",
            "aac",
            "-f",
            "mpegts",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(input.status.success());
    let video = hls::video(&input.stdout, &mut ts::Mux::default()).unwrap();
    assert!(video
        .chunks_exact(188)
        .all(|p| matches!(u16::from_be_bytes([p[1] & 31, p[2]]), 0 | 0x100 | 0x101)));
    let mut decoder = Command::new("ffmpeg")
        .args([
            "-xerror",
            "-loglevel",
            "error",
            "-f",
            "mpegts",
            "-i",
            "pipe:0",
            "-f",
            "framemd5",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    decoder.stdin.take().unwrap().write_all(&video).unwrap();
    let result = decoder.wait_with_output().unwrap();
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    assert_eq!(text.lines().filter(|l| !l.starts_with('#')).count(), 20);
    assert!(!text.contains("audio"));
}
