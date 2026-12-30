//! Try a verified on-link route first. Only a fully authenticated session can start video.
use super::{startup::Route, transport::Connection, *};
use std::sync::mpsc;

use crate::error::{CameraNetworkEvidence, CameraNetworkPath};
#[cfg(test)]
use crate::error::CameraTutkRemote;

fn connection_failure(mut error: AppError, protocol: u8) -> AppError {
    if matches!(error.kind.as_str(), "staleContext" | "authExpired" | "permissionDenied" | "forbidden" | "offline") {
        return error;
    }
    if let Some(diagnostic) = &mut error.camera_diagnostic {
        diagnostic.protocol_id = Some(protocol);
    } else {
        error.camera_diagnostic = Some(CameraDiagnostic { battery_wake: None,
            stage: CameraStage::Transport,
            initial_vendor: None,
            business_code: None,
            protocol_id: Some(protocol),
            tutk_version: None,
            legacy_mode: None,
            network: None,
        });
    }
    error
}

pub(super) fn transport_failure(error: AppError) -> AppError {
    let error = if matches!(error.kind.as_str(), "network" | "protocol") {
        at_stage(error, CameraStage::Transport)
    } else {
        error
    };
    connection_failure(error, 4)
}

pub(super) fn tutk_failure(error: AppError, network: CameraNetworkEvidence) -> AppError {
    let mut error = connection_failure(error, 1);
    if let Some(diagnostic) = &mut error.camera_diagnostic {
        if matches!(diagnostic.stage, CameraStage::Transport) {
            diagnostic.tutk_version = network.observed_version;
            diagnostic.network = Some(Box::new(network));
        }
    }
    error
}

pub(super) fn tutk(config: &Config, stop: &AtomicBool) -> Result<(tutk25::Connection, Route)> {
    let dialect = match config.legacy() {
        Some(auth) => tutk25::Dialect::Legacy {
            username: auth.username(legacy::profile(&config.model, config.firmware.as_deref())),
        },
        None => tutk25::Dialect::Miss {
            allow_18: tutk25::supports_miss18(&config.model, config.firmware.as_deref()),
        },
    };
    // Legacy TUTK cameras are intentionally LAN-only; cross-network TUTK
    // relay/punch dialing is disabled so off-LAN attempts report immediately
    // or fall through to verified cloud live where supported (e.g. ipc009/v3).
    local_tutk(config, dialect, stop).map(|connection| (connection, Route::Local))
}

#[cfg(test)]
fn prefer_tutk_lan<T>(
    local: Result<T>,
    eligibility: Option<CameraTutkRemote>,
    remote: impl FnOnce(CameraNetworkEvidence) -> Result<(T, Route)>,
) -> Result<(T, Route)> {
    let mut error = match local {
        Ok(connection) => return Ok((connection, Route::Local)),
        Err(error) => error,
    };
    let may_fallback = cloud_live::no_direct_path(&error);
    if let Some(network) = error.camera_diagnostic.as_mut().and_then(|d| d.network.as_mut()) {
        network.remote_eligibility = eligibility;
    }
    if may_fallback && eligibility == Some(CameraTutkRemote::Eligible) {
        if let Some(network) = error.camera_diagnostic.as_mut().and_then(|d| d.network.take()) {
            return remote(*network);
        }
    }
    Err(error)
}

// An authenticated discovery or punch reply identifies generation 18 before
// any handshake, OR a verified ipc009 fails TUTK/18 LAN handshake/auth timeout.
// Never fall back after an explicit videoAuthRejected denial.
// Only an already prepared, owned, awake HLS request can be used here.
pub(super) fn ipc009_cloud_fallback(model: &str, firmware: Option<&str>, error: &AppError) -> bool {
    use crate::error::CameraTransportPhase::{Authentication, Discovery, Handshake, Punch};
    if model != "chuangmi.camera.ipc009" {
        return false;
    }
    let Some(d) = error.camera_diagnostic.as_ref() else {
        return false;
    };
    if d.protocol_id != Some(1) || !matches!(d.stage, CameraStage::Transport) {
        return false;
    }
    let Some(n) = d.network.as_ref() else {
        return false;
    };
    if firmware == Some("4.0.9_0409")
        && error.kind == "videoProtocolUnsupported"
        && matches!((n.route, n.phase), ("lan", Discovery) | ("punch", Punch))
        && n.observed_version == Some(18)
        && n.unidentified_headers == 0
    {
        return true;
    }
    super::profiles::firmware_eligibility(model, firmware) == Some(true)
        && n.route == "lan"
        && n.observed_version == Some(18)
        && matches!(
            (n.phase, error.kind.as_str()),
            (Handshake, "videoConnectTimeout" | "videoNetwork")
                | (Authentication, "videoAuthTimeout" | "videoNetwork")
        )
}

#[test]
fn ipc009_only_falls_back_before_any_handshake_on_the_observed_firmware() {
    use crate::error::CameraTransportPhase::{Discovery, Handshake, Punch};
    let mut punch = CameraNetworkEvidence::tutk();
    punch.route = "punch";
    punch.observed_version = Some(18);
    punch.phase = Punch;
    let mut lan = CameraNetworkEvidence::tutk();
    lan.route = "lan";
    lan.observed_version = Some(18);
    lan.phase = Discovery;
    let gate = |fw, kind, net| ipc009_cloud_fallback("chuangmi.camera.ipc009", Some(fw), &tutk_failure(err(kind, ""), net));
    assert!(gate("4.0.9_0409", "videoProtocolUnsupported", punch.clone()));
    assert!(gate("4.0.9_0409", "videoProtocolUnsupported", lan.clone()));
    let mut punch_with_tutk_replies = punch.clone();
    punch_with_tutk_replies.unrecognized_replies = 9;
    punch_with_tutk_replies.tutk_headers = 9;
    assert!(gate("4.0.9_0409", "videoProtocolUnsupported", punch_with_tutk_replies));
    let mut punch_with_unknown_headers = punch.clone();
    punch_with_unknown_headers.unidentified_headers = 1;
    assert!(!gate("4.0.9_0409", "videoProtocolUnsupported", punch_with_unknown_headers));
    assert!(!gate("4.0.9_0408", "videoProtocolUnsupported", punch.clone()));
    assert!(!gate("4.0.9_0409", "videoAuthRejected", punch.clone()));
    let mut handshake = lan.clone();
    handshake.phase = Handshake;
    assert!(!gate("4.0.9_0409", "videoProtocolUnsupported", handshake.clone()));
    assert!(gate("4.0.9_0409", "videoConnectTimeout", handshake.clone()));
    let mut auth = lan.clone();
    auth.phase = crate::error::CameraTransportPhase::Authentication;
    assert!(gate("4.0.9_0409", "videoAuthTimeout", auth.clone()));
    assert!(!gate("4.0.9_0409", "videoAuthRejected", auth));
    punch.route = "relay";
    assert!(!gate("4.0.9_0409", "videoProtocolUnsupported", punch));
}

pub(super) fn can_try_alternate(error: &AppError) -> bool {
    use crate::error::CameraTransportPhase::{Directory, Rendezvous, Punch, RelayRequest, RelaySession};
    cloud_live::no_direct_path(error) || (error.kind == "videoTutkRemoteUnavailable"
        && error.camera_diagnostic.as_ref().is_some_and(|d| d.protocol_id == Some(1)
            && d.network.as_ref().is_some_and(|n| n.unrecognized_replies == 0 && matches!((n.route, n.phase),
                ("punch", Directory | Rendezvous | Punch) | ("relay", RelayRequest | RelaySession)))))
}

fn local_tutk(config: &Config, dialect: tutk25::Dialect<'_>, stop: &AtomicBool) -> Result<tutk25::Connection> {
    let host = config.host.ok_or_else(|| {
        let mut network = CameraNetworkEvidence::tutk();
        network.path = CameraNetworkPath::MissingHost;
        tutk_failure(
            AppError::new("videoTransportUnavailable", "此摄像机仅支持同一局域网下观看。", false),
            network,
        )
    })?;
    let uid = config.uid.as_deref().ok_or_else(invalid_negotiation)?;
    tutk25::Connection::local(host, uid, dialect, stop)
}

// A remote-capable camera should not pay the full 15 s discovery timeout
// when two different sites use the same private subnet.
const LAN_DISCOVERY: Duration = Duration::from_millis(1200);
const LAN_AUTH: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) enum LanStatus {
    Direct,
    MissingHost,
    OffSubnet,
    NoRoute,
    Ambiguous,
    NoReply,
    IdentityMismatch,
    ConnectionFailed,
    AuthenticationFailed,
}

pub(super) fn cs2(
    config: &Config,
    stop: &AtomicBool,
) -> Result<(session::Connection, Route, LanStatus)> {
    if stop.load(Ordering::Acquire) {
        return Err(AppError::stale());
    }
    let uid = config.uid.as_ref().map(|id| id.as_str());
    // An invalid identifier is not a license to skip peer matching.
    let expected = uid.map(relay::uid).transpose().map_err(|_| invalid_negotiation())?;
    let has_remote = expected.is_some();
    let target = transport::LocalTarget::resolve(config.host);
    authenticated(
        target,
        |target| {
            let budget = if has_remote { LAN_DISCOVERY } else { Duration::from_secs(15) };
            Connection::connect(target, expected, budget, stop).map(Into::into)
        },
        || {
            let uid = uid.ok_or_else(|| err("videoTransportUnavailable", "没有可用的视频连接路径。"))?;
            let result = if let Some(startup) = config.startup.as_ref() {
                race_remote(uid, &config.servers, startup.hint(), stop)
            } else {
                remote_ordered(
                    || relay_list::connect(uid, &config.servers, stop),
                    || relay::connect(uid, stop),
                    stop,
                ).and_then(|(peer, route)| Ok((Connection::from_relay(peer)?, route)))
            };
            result.map(|(connection, route)| (connection.into(), route))
        },
        |connection, route| {
            if let Some(startup) = config.startup.as_ref() {
                startup.mark(|t, ms| {
                    t.connected_ms = Some(ms);
                    t.route = Some(match route {
                        Route::Local => "local",
                        Route::Relay => "relay",
                        Route::Punch => "punch",
                    });
                });
            }
            let budget = if route == Route::Local && has_remote {
                LAN_AUTH
            } else {
                Duration::from_secs(15)
            };
            authenticate(connection, config, stop, budget)
        },
        has_remote,
        stop,
    )
}

// Keep the existing detail/card order. A failed relay may fall through to
// peer-to-peer transport, never to a second video-start command.
fn remote_ordered<T>(
    relay: impl FnOnce() -> Result<T>,
    punch: impl FnOnce() -> Result<T>,
    stop: &AtomicBool,
) -> Result<(T, Route)> {
    match relay() {
        Ok(peer) => Ok((peer, Route::Relay)),
        Err(_) if stop.load(Ordering::Acquire) => Err(AppError::stale()),
        Err(error) => punch().map(|peer| (peer, Route::Punch)).map_err(|_| error),
    }
}

// The monitor still races its two remote carriers. A previous remote win
// cannot suppress a new on-link candidate after a network change.
fn race_remote(
    uid: &str,
    servers: &[Ipv4Addr],
    hint: Option<Route>,
    stop: &AtomicBool,
) -> Result<(Connection, Route)> {
    let hint = hint.filter(|route| *route != Route::Local);
    race_candidates(&[Route::Relay, Route::Punch], stop, |route, cancel| {
        let delay = if hint == Some(route) || hint.is_none() && route == Route::Relay {
            0
        } else if hint.is_some() {
            250
        } else {
            1000
        };
        let until = Instant::now() + Duration::from_millis(delay);
        while Instant::now() < until {
            if cancel.load(Ordering::Acquire) {
                return Err(AppError::stale());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if cancel.load(Ordering::Acquire) {
            return Err(AppError::stale());
        }
        let peer = match route {
            Route::Relay => relay_list::connect(uid, servers, cancel),
            Route::Punch => relay::connect(uid, cancel),
            Route::Local => unreachable!("local transport already resolved"),
        }?;
        Connection::from_relay(peer)
    })
}

/// Only transport and authentication happen here. Open media exactly once,
/// on the winning authenticated socket. Cancellation always wins a fallback.
fn authenticated<T, L>(
    target: std::result::Result<L, LanStatus>,
    local: impl FnOnce(L) -> Result<T>,
    remote: impl FnOnce() -> Result<(T, Route)>,
    mut validate: impl FnMut(&mut T, Route) -> Result<()>,
    has_remote: bool,
    stop: &AtomicBool,
) -> Result<(T, Route, LanStatus)> {
    let active = || {
        if stop.load(Ordering::Acquire) { Err(AppError::stale()) } else { Ok(()) }
    };
    active()?;
    let status = match target {
        Ok(target) => {
            let mut status = LanStatus::ConnectionFailed;
            let result = local(target).and_then(|mut value| {
                active()?;
                status = LanStatus::AuthenticationFailed;
                validate(&mut value, Route::Local)?;
                active()?;
                Ok(value)
            });
            match result {
                Ok(value) => return Ok((value, Route::Local, LanStatus::Direct)),
                Err(error) => {
                    active()?;
                    if !has_remote || matches!(error.kind.as_str(),
                        "staleContext" | "authExpired" | "permissionDenied" | "forbidden" | "offline")
                    {
                        return Err(transport_failure(error));
                    }
                    match error.kind.as_str() {
                        "videoLanMismatch" => LanStatus::IdentityMismatch,
                        "videoConnectTimeout" => LanStatus::NoReply,
                        _ => status,
                    }
                }
            }
        }
        Err(status) => status,
    };
    active()?;
    if !has_remote {
        return Err(transport_failure(err("videoTransportUnavailable", "没有可用的视频连接路径。")));
    }
    let (mut value, route) = remote().map_err(transport_failure)?;
    active()?;
    validate(&mut value, route).map_err(transport_failure)?;
    active()?;
    Ok((value, route, status))
}
fn race_candidates<T: Send>(
    routes: &[Route],
    stop: &AtomicBool,
    connect: impl Fn(Route, &AtomicBool) -> Result<T> + Sync,
) -> Result<(T, Route)> {
    if routes.is_empty() {
        return Err(err("videoTransportUnavailable", "没有可用的视频连接路径。"));
    }
    let cancels = routes
        .iter()
        .map(|_| AtomicBool::new(false))
        .collect::<Vec<_>>();
    std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel();
        for (&route, cancel) in routes.iter().zip(&cancels) {
            let tx = tx.clone();
            let connect = &connect;
            scope.spawn(move || {
                let result = connect(route, cancel);
                let _ = tx.send((route, result));
            });
        }
        drop(tx);
        let mut remaining = routes.len();
        let mut last = None;
        let result = loop {
            if stop.load(Ordering::Acquire) {
                break Err(AppError::stale());
            }
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok((route, Ok(value))) => break Ok((value, route)),
                Ok((_, Err(error))) => {
                    remaining -= 1;
                    if remaining == 0 {
                        break Err(transport_failure(error));
                    }
                    last = Some(error);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break Err(last.take().map(transport_failure).unwrap_or_else(|| {
                    at_stage(err("videoTransportUnavailable", "视频连接路径未返回结果。"), CameraStage::Transport)
                })),
            }
        };
        for cancel in &cancels {
            cancel.store(true, Ordering::Release);
        }
        result
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tutk_remote_requires_no_lan_response_and_an_eligible_protocol() {
        for (eligibility, expected) in [
            (CameraTutkRemote::Eligible, true),
            (CameraTutkRemote::Firmware, false),
            (CameraTutkRemote::Region, false),
            (CameraTutkRemote::PeerFormat, false),
        ] {
            let mut network = CameraNetworkEvidence::tutk();
            network.path = CameraNetworkPath::CrossSubnet;
            network.same_subnet = Some(false);
            let error = tutk_failure(err("videoTutkRemoteUnavailable", ""), network);
            let route = prefer_tutk_lan(Err(error), Some(eligibility), |network| {
                assert!(expected);
                assert_eq!(network.remote_eligibility, Some(eligibility));
                Ok(((), Route::Punch))
            });
            if expected {
                assert_eq!(route.unwrap(), ((), Route::Punch));
            } else {
                let error = route.unwrap_err();
                assert_eq!(error.camera_diagnostic.unwrap().network.unwrap().remote_eligibility, Some(eligibility));
            }
        }
        let eligible = Some(CameraTutkRemote::Eligible);
        assert_eq!(prefer_tutk_lan(Ok(()), eligible, |_| panic!("LAN worked")).unwrap(), ((), Route::Local));

        for path in [CameraNetworkPath::MissingHost, CameraNetworkPath::NoOnLink] {
            let mut network = CameraNetworkEvidence::tutk();
            network.path = path;
            let error = tutk_failure(err("videoTransportUnavailable", ""), network);
            assert_eq!(prefer_tutk_lan(Err(error), eligible, |_| Ok(((), Route::Punch))).unwrap(), ((), Route::Punch));
        }
        let mut network = CameraNetworkEvidence::tutk();
        network.phase = crate::error::CameraTransportPhase::Discovery;
        network.path = CameraNetworkPath::OnLink;
        network.same_subnet = Some(true);
        for replies in [0, 1] {
            network.target_replies = replies;
            let error = tutk_failure(err("videoConnectTimeout", ""), network.clone());
            assert_eq!(prefer_tutk_lan(Err(error), eligible, |_| Ok(((), Route::Relay))).is_ok(), replies == 0);
        }
        for kind in ["videoAuthRejected", "cameraOff", "offline", "staleContext", "permissionDenied"] {
            let error = tutk_failure(err(kind, ""), network.clone());
            assert!(prefer_tutk_lan::<()>(Err(error), eligible, |_| panic!("scoped failure")).is_err());
        }
    }

    #[test]
    fn tutk_connect_is_lan_only_and_preserves_cloud_live_fallback_signal() {
        let config = Config {
            protocol: Protocol::Tutk,
            tutk_remote: Some(CameraTutkRemote::Eligible),
            read_only: false,
            initial_vendor: None,
            model: "chuangmi.camera.ipc019".into(),
            firmware: Some("4.3.9_0448".into()),
            quality: 0,
            host: None,
            uid: Some(Zeroizing::new("FIXTUREUID1234567890".into())),
            servers: Vec::new(),
            auth: LiveAuth::Legacy(legacy::Auth::Password),
            startup: None,
            privacy: None,
            opening_stop: None,
            share_scope: None,
            cloud_live: None,
            prior: None,
        };
        let error = tutk(&config, &AtomicBool::new(false)).err().unwrap();
        assert_eq!(error.kind, "videoTransportUnavailable");
        let net = error.camera_diagnostic.as_ref().unwrap().network.as_deref().unwrap();
        assert_eq!(net.route, "lan");
        assert!(matches!(net.path, CameraNetworkPath::MissingHost));
        assert!(net.remote_eligibility.is_none());
        assert!(can_try_alternate(&error));

        let mut public_host = config;
        public_host.host = Some(std::net::Ipv4Addr::new(192, 0, 2, 1));
        let error = tutk(&public_host, &AtomicBool::new(false)).err().unwrap();
        assert_eq!(error.kind, "videoTransportUnavailable");
        let net = error.camera_diagnostic.as_ref().unwrap().network.as_deref().unwrap();
        assert_eq!(net.route, "lan");
        assert!(matches!(net.path, CameraNetworkPath::MissingHost));
        assert!(net.remote_eligibility.is_none());
    }

    #[test]
    fn cs2_pre_auth_failures_preserve_negotiated_vendor() {
        for kind in ["network", "videoNetwork", "videoConnectTimeout", "videoAuthTimeout", "videoTransportUnavailable"] {
            let error = transport_failure(err(kind, "fixture"));
            let json = serde_json::to_value(error).unwrap();
            assert_eq!(json["cameraDiagnostic"]["stage"], "transport");
            assert_eq!(json["cameraDiagnostic"]["protocolId"], 4);
        }
        assert!(transport_failure(AppError::stale()).camera_diagnostic.is_none());
    }

    #[test]
    fn route_evidence_contains_only_a_stable_status_code() {
        for (status, code) in [
            (LanStatus::Direct, "direct"),
            (LanStatus::MissingHost, "missingHost"),
            (LanStatus::OffSubnet, "offSubnet"),
            (LanStatus::NoRoute, "noRoute"),
            (LanStatus::Ambiguous, "ambiguous"),
            (LanStatus::NoReply, "noReply"),
            (LanStatus::IdentityMismatch, "identityMismatch"),
            (LanStatus::ConnectionFailed, "connectionFailed"),
            (LanStatus::AuthenticationFailed, "authenticationFailed"),
        ] {
            let evidence = MediaEvidence {
                lan_status: Some(status),
                ..Default::default()
            };
            assert_eq!(serde_json::to_value(evidence).unwrap()["lanStatus"], code);
        }
    }

    #[test]
    fn same_lan_authenticates_locally_without_opening_remote_paths() {
        let result = authenticated(
            Ok(7), |target| Ok(target), || panic!("unexpected remote probe"),
            |value, route| {
                assert_eq!((*value, route), (7, Route::Local));
                Ok(())
            },
            true, &AtomicBool::new(false),
        ).unwrap();
        assert_eq!(result, (7, Route::Local, LanStatus::Direct));
    }

    #[test]
    fn off_link_unknown_and_ambiguous_routes_skip_lan_even_with_a_private_address() {
        for status in [LanStatus::OffSubnet, LanStatus::NoRoute, LanStatus::MissingHost, LanStatus::Ambiguous] {
            let stop = AtomicBool::new(false);
            let result = authenticated(
                Err::<(), _>(status), |_| panic!("never probe"),
                || remote_ordered(|| Ok(9), || panic!("relay already connected"), &stop),
                |_, route| { assert_eq!(route, Route::Relay); Ok(()) },
                true, &stop,
            ).unwrap();
            assert_eq!(result, (9, Route::Relay, status));
        }
    }

    #[test]
    fn unanswered_or_mismatched_lan_still_reaches_relay_then_punch() {
        for (reason, status) in [
            ("videoLanMismatch", LanStatus::IdentityMismatch),
            ("videoConnectTimeout", LanStatus::NoReply),
            ("videoNetwork", LanStatus::ConnectionFailed),
        ] {
            let stop = AtomicBool::new(false);
            let mut calls = vec![];
            let result = authenticated(
                Ok(()), |_| Err(err(reason, "fixture")),
                || remote_ordered(|| Err(AppError::protocol()), || Ok(2), &stop),
                |_, route| { calls.push(route); Ok(()) },
                true, &stop,
            ).unwrap();
            assert_eq!(result, (2, Route::Punch, status));
            assert_eq!(calls, [Route::Punch]);
        }
    }

    #[test]
    fn rejected_foreign_local_address_falls_back_to_signed_remote_once() {
        let stop = AtomicBool::new(false);
        let mut calls = vec![];
        let result = authenticated(
            Ok(()), |_| Ok(0),
            || Ok((1, Route::Relay)),
            |value, route| {
                calls.push(route);
                if *value == 0 {
                    Err(err("videoAuthRejected", "foreign local peer"))
                } else {
                    Ok(())
                }
            },
            true, &stop,
        ).unwrap();
        assert_eq!(result, (1, Route::Relay, LanStatus::AuthenticationFailed));
        assert_eq!(calls, vec![Route::Local, Route::Relay]);
    }

    #[test]
    fn remote_auth_rejection_does_not_repeat_commands() {
        let stop = AtomicBool::new(false);
        let result = authenticated(
            Err::<(), _>(LanStatus::OffSubnet), |_| panic!("off-subnet"),
            || Ok((1, Route::Relay)),
            |_, _| Err(err("videoAuthRejected", "rejected")),
            true, &stop,
        );
        assert_eq!(result.unwrap_err().kind, "videoAuthRejected");
    }

    #[test]
    fn cancelled_local_auth_never_opens_a_remote_session() {
        let stop = AtomicBool::new(false);
        let result = authenticated(
            Ok(()), |_| Ok(1),
            || panic!("cancelled"),
            |_, _| {
                stop.store(true, Ordering::Release);
                Err(err("videoAuthTimeout", "cancelled"))
            },
            true, &stop,
        );
        assert_eq!(result.unwrap_err().kind, AppError::stale().kind);
    }

    #[test]
    fn no_device_grant_or_missing_remote_does_not_trigger_fallback() {
        for (has_remote, kind) in [(true, "permissionDenied"), (true, "authExpired"), (false, "videoNetwork")] {
            let result = authenticated(
                Ok(()), |_| Ok(1), || panic!("no fallback"),
                |_, _| Err(err(kind, "fixture")), has_remote, &AtomicBool::new(false),
            );
            assert_eq!(result.unwrap_err().kind, kind);
        }
    }

    #[test]
    fn fast_route_does_not_wait_for_slow_timeout() {
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let result = race_candidates(&[Route::Local, Route::Relay], &stop, |r, c| {
            if r == Route::Local {
                return Ok(7);
            }
            while !c.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(AppError::stale())
        })
        .unwrap();
        assert_eq!(result, (7, Route::Local));
        assert!(started.elapsed() < Duration::from_secs(1));
    }
    #[test]
    fn failures_do_not_cancel_another_viable_route() {
        let stop = AtomicBool::new(false);
        assert_eq!(
            race_candidates(&[Route::Local, Route::Relay], &stop, |r, _| {
                if r == Route::Local {
                    Err(AppError::protocol())
                } else {
                    Ok(2)
                }
            })
            .unwrap(),
            (2, Route::Relay)
        );
    }
    #[test]
    fn stop_cancels_every_candidate() {
        let stop = AtomicBool::new(true);
        assert!(
            race_candidates::<()>(&[Route::Local, Route::Relay], &stop, |_, c| {
                while !c.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(AppError::stale())
            })
            .is_err()
        );
    }
}
