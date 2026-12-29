//! Video-only MIoT HLS fallback within a scoped camera session.
//! Never expose stream URLs to the webview or retry a stream action.
use super::{
    check_viewer_activity, power, queue, AppError, Cloud, Config, Device, Event, Home,
    MediaEvidence, Protocol, Result,
};
use crate::models::{DevicePanel, Property};
use crate::error::{CameraDiagnostic, CameraStage};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};
use url::Url;

mod hls;
#[cfg(test)]
mod tests;

const MODEL: &str = "mijia.camera.v3";
const SPEC: &str = "urn:miot-spec-v2:device:camera:0000A01C:mijia-v3:1";
fn hls_spec(model: &str) -> Option<&'static str> {
    match model {
        MODEL => Some(SPEC),
        "chuangmi.camera.ipc009" => Some("urn:miot-spec-v2:device:camera:0000A01C:chuangmi-ipc009:1"),
        _ => None,
    }
}

const SERVICE: u32 = 4;
const START: u32 = 1;
const STOP: u32 = 2;

fn unavailable() -> AppError {
    AppError::new(
        "videoCloudLiveUnavailable",
        "此摄像机暂时无法使用云直播。",
        false,
    )
}
fn denied() -> AppError {
    AppError::new("videoCloudLiveDenied", "小米云未授权本次直播。", false)
}
fn invalid() -> AppError {
    AppError::new(
        "videoCloudLiveFormat",
        "云直播返回的媒体格式暂不支持。",
        false,
    )
}
fn timed_out() -> AppError {
    AppError::new("videoCloudLiveTimeout", "等待云直播画面超时。", false)
}

fn staged(mut error: AppError, stage: CameraStage) -> AppError {
    error.camera_diagnostic = Some(CameraDiagnostic { battery_wake: None,
        stage,
        initial_vendor: None,
        protocol_id: Some(1),
        business_code: error.cloud_business_code.filter(|&n| n != 0 && i32::try_from(n).is_ok()),
        tutk_version: None,
        legacy_mode: None,
        network: None,
    });
    error
}

// An unconfirmed action, an invalid receipt and a rejected URL are distinct.
// Never carry arbitrary server text or replay an ambiguous start.
fn start_error(error: AppError) -> AppError {
    let stage = match error.kind.as_str() {
        "authExpired" | "staleContext" => return error,
        "deviceError" | "offline" | "permissionDenied" | "unsupported" | "invalidValue" =>
            CameraStage::CloudReceipt,
        _ => CameraStage::CloudStart,
    };
    let mut safe = match error.kind.as_str() {
        "permissionDenied" | "forbidden" => denied(),
        "protocol" => invalid(),
        _ if error.cloud_business_code == Some(-704083036) => timed_out(),
        _ => unavailable(),
    };
    safe.cloud_business_code = error.cloud_business_code;
    staged(safe, stage)
}

pub(crate) fn eligible(cloud: &Cloud, home: &Home, device: &Device) -> bool {
    let Some(spec) = hls_spec(&device.model) else { return false };
    let owner = &cloud.credentials.user_id;
    cloud.credentials.region == "cn"
        && !owner.is_empty()
        && !home.shared
        && !home.virtual_shared
        && home.owner_id == *owner
        && device.spec_type.as_deref().is_none_or(|value| value == spec)
        && device.online
        && !device.shared_read_only
        && !device.is_individually_shared()
        && device.split_route.is_none()
        && device.owner_id.as_ref().is_none_or(|id| id == owner)
        && super::profiles::firmware_eligibility(&device.model, device.firmware_version.as_deref())
            == Some(true)
}

fn can_fallback(
    protocol: Protocol,
    cloud: &Cloud,
    home: &Home,
    device: &Device,
    reading: &power::Reading,
) -> bool {
    protocol == Protocol::Tutk
        && eligible(cloud, home, device)
        && reading.privacy == power::PrivacyState::Allowed
        && reading.snapshot.awake == Some(true)
}

// Bind to the exact published services for the verified models. The separate Alexa status is a veto
// for a busy camera, not evidence that Xiaomi will grant an HLS address.
fn binding<'a>(panel: &'a DevicePanel, did: &str, quality: u8) -> Result<&'a Property> {
    let spec = hls_spec(&panel.model).ok_or_else(unavailable)?;
    if panel.did != did
        || panel.control_did() != did
        || panel.spec_type.as_deref() != Some(spec)
        || panel.unsupported_reason.is_some()
    {
        return Err(unavailable());
    }
    let service = |id, name: &str| {
        let mut rows = panel.services.iter().filter(|s| s.siid == id);
        rows.next()
            .filter(|s| s.name == name && rows.next().is_none())
            .ok_or_else(unavailable)
    };
    let status = service(3, "camera-stream-for-amazon-alexa")?
        .properties
        .iter()
        .find(|p| {
            p.siid == 3
                && p.piid == 1
                && p.name == "stream-status"
                && p.format == "uint8"
                && p.access.iter().any(|a| a == "read")
        })
        .ok_or_else(unavailable)?;
    let hls = service(SERVICE, "camera-stream-for-google-home")?;
    let action = |id, name: &str, input: &[u32], output: &[u32]| {
        let mut actions = hls.actions.iter().filter(|a| a.aiid == id);
        actions.next().is_some_and(|a| {
            a.siid == SERVICE
                && a.name == name
                && a.inputs == input
                && a.out == output
                && a.unsupported_reason.is_none()
        }) && actions.next().is_none()
    };
    let property = |id, name: &str, format: &str| {
        let mut properties = hls.properties.iter().filter(|p| p.piid == id);
        properties
            .next()
            .filter(|p| {
                p.siid == SERVICE
                    && p.name == name
                    && p.format == format
                    && p.unsupported_reason.is_none()
                    && properties.next().is_none()
            })
            .ok_or_else(unavailable)
    };
    let attribute = property(2, "video-attribute", "uint8")?;
    property(5, "stream-address", "string")?;
    if !action(START, "start-hls-stream", &[2], &[5])
        || !action(STOP, "stop-stream", &[], &[])
        || !matches!(quality, 0 | 2)
        || !attribute
            .value_list
            .iter()
            .flatten()
            .any(|v| v.value == quality)
    {
        return Err(unavailable());
    }
    Ok(status)
}

pub(super) struct Request {
    cloud: Arc<Cloud>,
    device: Device,
    panel: DevicePanel,
    quality: u8,
    runtime: tokio::runtime::Handle,
}

pub(crate) fn prepare(
    config: &mut Config,
    cloud: &Arc<Cloud>,
    home: &Home,
    device: &Device,
    panel: &DevicePanel,
    reading: &power::Reading,
) {
    if config.legacy().is_none() && can_fallback(config.protocol, cloud, home, device, reading) {
        config.cloud_live = request(cloud, device, panel, config.quality)
            .ok()
            .map(Box::new);
    }
}

// Consume the real route decision. Two unrelated networks can have identical
// private subnets. Do not fall through after a reply, handshake or denial.
pub(super) fn no_direct_path(error: &AppError) -> bool {
    use crate::error::{CameraNetworkPath as Path, CameraTransportPhase as Phase};
    let Some(diagnostic) = &error.camera_diagnostic else {
        return false;
    };
    let Some(network) = diagnostic.network.as_deref() else {
        return false;
    };
    diagnostic.protocol_id == Some(1)
        && network.target_replies == 0
        && network.unrecognized_replies == 0
        && matches!(
            (network.phase, network.path, error.kind.as_str()),
            (
                Phase::Route,
                Path::CrossSubnet,
                "videoTutkRemoteUnavailable"
            ) | (
                Phase::Route,
                Path::MissingHost | Path::NoOnLink,
                "videoTransportUnavailable"
            ) | (
                Phase::Discovery,
                Path::OnLink | Path::Ambiguous | Path::Unknown,
                "videoConnectTimeout" | "videoNetwork"
            )
        )
}

fn request(
    cloud: &Arc<Cloud>,
    device: &Device,
    panel: &DevicePanel,
    wire_quality: u8,
) -> Result<Request> {
    // MISS SD = 1 maps to HLS 640x360 (2); Auto (0) and HD (2) map to HLS Auto (0)
    // so choosing HD on mijia.camera.v3 never disables remote CS2 or cloud HLS fallback.
    let quality = match wire_quality {
        0 | 2 => 0,
        1 => 2,
        _ => return Err(unavailable()),
    };
    if panel.model != device.model
        || device.spec_type.as_ref().is_some_and(|spec| panel.spec_type.as_ref() != Some(spec)) {
        return Err(unavailable());
    }
    binding(panel, &device.did, quality)?;
    Ok(Request {
        cloud: cloud.clone(),
        device: device.clone(),
        panel: panel.clone(),
        quality,
        runtime: tokio::runtime::Handle::current(),
    })
}

async fn ensure_available(request: &Request) -> Result<()> {
    let panel = &request.panel;
    let status = binding(panel, &panel.did, request.quality)?;
    let rows = timeout(
        Duration::from_secs(4),
        Box::pin(
            request
                .cloud
                .read_panel_property(panel, status.siid, status.piid),
        ),
    )
    .await
    .map_err(|_| timed_out())?
    .map_err(|_| unavailable())?;
    if power::read_value(panel, status, &rows)
        .ok()
        .and_then(Value::as_u64)
        != Some(1)
    {
        return Err(unavailable());
    }
    Ok(())
}

pub(super) fn evidence() -> MediaEvidence {
    MediaEvidence {
        transport: "https",
        route: Some("cloud"),
        protocol_id: Some(1),
        video_only: Some(true),
        ..Default::default()
    }
}

fn accepted(reply: &Value, did: &str) -> bool {
    reply["code"].as_i64() == Some(0)
        && reply.get("did").is_none_or(|v| crate::models::id(v) == did)
        && reply.get("siid").is_none_or(|v| *v == SERVICE)
        && reply.get("aiid").is_none_or(|v| *v == START)
}

fn address(reply: &Value) -> Result<Url> {
    let [entry] = reply["out"].as_array().ok_or_else(invalid)?.as_slice() else {
        return Err(invalid());
    };
    let raw = if entry.is_string() {
        entry
    } else if entry["piid"] == 5 {
        &entry["value"]
    } else {
        return Err(invalid());
    };
    hls::playlist_url(raw.as_str().ok_or_else(invalid)?)
}

pub(super) struct Viewer<'a> {
    pub tx: &'a queue::Sender,
    pub stop: &'a AtomicBool,
    pub poll: &'a AtomicU64,
    pub started: Instant,
    pub prior: Option<CameraDiagnostic>,
    pub diagnostics: &'a mut MediaEvidence,
    pub shared: Option<&'a super::shared_live::Stream>,
    pub startup: Option<&'a mut super::startup::Startup>,
}

impl Viewer<'_> {
    fn hidden(&self) -> bool {
        self.startup
            .as_ref()
            .is_some_and(|s| s.background.load(Ordering::Acquire))
            && !self.shared.is_some_and(|stream| stream.has_mirrors())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum RemoteOffer {
    TutkOnly,
    Unsupported,
    Unavailable,
}

impl Request {
    // Only called on the media worker before any handshake or stream action.
    // The original TUTK identifier and credentials must never reach CS2.
    pub(super) fn remote_offer(
        &self,
        config: &mut Config,
        stop: &AtomicBool,
    ) -> Result<Option<RemoteOffer>> {
        self.runtime.block_on(self.select_remote(config, stop))
    }

    async fn select_remote(
        &self,
        config: &mut Config,
        stop: &AtomicBool,
    ) -> Result<Option<RemoteOffer>> {
        let check = || {
            if stop.load(Ordering::Acquire) {
                return Err(AppError::stale());
            }
            if let Some((gate, revision)) = &config.privacy {
                gate.check(*revision)?;
            }
            Ok(())
        };
        check()?;
        // Respect the two-offer ceiling, including a previous 3/6 fallback.
        if self.device.model != MODEL || config.initial_vendor.is_some() || config.protocol != Protocol::Tutk {
            return Ok(None);
        }
        let offer = super::negotiate_offer(&self.cloud, &self.device, None, super::Offer::RemoteCs2);
        let result = tokio::select! {
            biased;
            _ = async {
                while !stop.load(Ordering::Acquire) {
                    sleep(Duration::from_millis(50)).await;
                }
            } => return Err(AppError::stale()),
            result = timeout(Duration::from_millis(2500), Box::pin(offer)) => result,
        };
        check()?;
        let next = match result {
            Err(_) => return Ok(Some(RemoteOffer::Unavailable)),
            Ok(Err(e)) if e.kind == "videoProtocolUnsupported" => return Ok(Some(RemoteOffer::Unsupported)),
            Ok(Err(e)) if matches!(e.kind.as_str(), "videoCloudNetwork" | "videoCloudService") =>
                return Ok(Some(RemoteOffer::Unavailable)),
            Ok(Err(mut e)) => {
                if let Some(diagnostic) = &mut e.camera_diagnostic {
                    diagnostic.initial_vendor = Some(Protocol::Tutk as u8);
                }
                return Err(e);
            }
            Ok(Ok(candidate)) => candidate,
        };
        if next.protocol == Protocol::Tutk {
            return Ok(Some(RemoteOffer::TutkOnly));
        }
        if !next.uid.as_deref().is_some_and(|id| super::relay::uid(id).is_ok()) {
            let mut error = super::invalid_negotiation();
            if let Some(diagnostic) = &mut error.camera_diagnostic {
                diagnostic.initial_vendor = Some(Protocol::Tutk as u8);
                diagnostic.protocol_id = Some(Protocol::Cs2 as u8);
            }
            return Err(error);
        }
        // Keep the same claim, scope, privacy watcher and selected quality.
        config.initial_vendor = Some(Protocol::Tutk as u8);
        config.protocol = next.protocol;
        config.host = None;
        config.uid = next.uid;
        config.servers = next.servers;
        config.auth = next.auth;
        Ok(None)
    }

    pub(super) fn play(&self, viewer: Viewer<'_>) -> Result<()> {
        self.runtime
            .block_on(async { self.run(viewer, &hls::client()?).await })
    }

    async fn run(&self, mut viewer: Viewer<'_>, client: &impl hls::Source) -> Result<()> {
        let Viewer {
            stop,
            poll,
            started,
            ..
        } = viewer;
        if stop.load(Ordering::Acquire) {
            return Err(AppError::stale());
        }
        ensure_available(self).await?;
        if stop.load(Ordering::Acquire) {
            return Err(AppError::stale());
        }
        // Wait for the bounded receipt even if the viewer closes mid-request.
        // Never retry an uncertain action or stop a stream we did not start.
        let action =
            self.cloud
                .panel_action(&self.panel, SERVICE, START, vec![json!(self.quality)]);
        let reply = timeout(Duration::from_secs(8), Box::pin(action))
            .await
            .map_err(|_| staged(timed_out(), CameraStage::CloudStart))?
            .map_err(start_error)?;
        if !accepted(&reply, &self.panel.did) {
            return Err(staged(invalid(), CameraStage::CloudReceipt));
        }
        let result = async {
            let url = address(&reply).map_err(|err| staged(err, CameraStage::CloudReceipt))?;
            if stop.load(Ordering::Acquire) {
                return Err(AppError::stale());
            }
            if let Some(monitor) = viewer.startup.as_mut() {
                monitor.mark(|t, ms| {
                    t.connected_ms = Some(ms);
                    t.authenticated_ms = Some(ms);
                    t.route = Some("cloud");
                });
                monitor.permits.clear();
            }
            let authenticated = Event {
                prior: viewer.prior.clone(),
                evidence: Some(viewer.diagnostics.clone()),
                ..Event::state("authenticated")
            };
            if let Some(shared) = viewer.shared {
                shared.authenticated(&authenticated);
            }
            viewer
                .tx
                .try_send(authenticated)
                .map_err(|_| AppError::stale())?;
            let background = viewer.startup.as_ref().map(|s| s.background.clone());
            let shared = viewer.shared;
            let canceled = async {
                let mut was_hidden = false;
                loop {
                    if stop.load(Ordering::Acquire) {
                        return Err(AppError::stale());
                    }
                    let hidden = background
                        .as_ref()
                        .is_some_and(|s| s.load(Ordering::Acquire))
                        && !shared.is_some_and(|stream| stream.has_mirrors());
                    check_viewer_activity(
                        started.elapsed().as_millis() as u64,
                        poll,
                        hidden,
                        was_hidden && !hidden,
                    )?;
                    was_hidden = hidden;
                    sleep(Duration::from_millis(100)).await;
                }
            };
            tokio::select! {
                biased;
                result = canceled => result,
                result = stream(client, &url, viewer) => result,
            }
        }
        .await;
        let close = self.cloud.panel_action(&self.panel, SERVICE, STOP, vec![]);
        let _ = timeout(Duration::from_secs(2), Box::pin(close)).await;
        result
    }
}

// The action receipt contains an address, not a playable segment. Give the
// publisher time to create its first playlist. Only read the original URL.
const PLAYLIST_WARMUP: Duration = Duration::from_millis(2500);
const READ_LIMIT: Duration = Duration::from_secs(16);

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CloudRead {
    phase: &'static str,
    attempts: u8,
    elapsed_ms: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    http_status: Option<u16>,
}

async fn read_media(
    client: &impl hls::Source,
    url: &Url,
    stage: CameraStage,
    progress: Instant,
    diagnostics: &mut MediaEvidence,
) -> Result<Vec<u8>> {
    use hls::FetchError::*;
    let playlist = matches!(stage, CameraStage::CloudPlaylist);
    let limit = if playlist { hls::PLAYLIST_LIMIT } else { hls::SEGMENT_LIMIT };
    let opening = playlist && diagnostics.network_packets == 0;
    let mut attempts = 0;
    loop {
        attempts += 1;
        let remaining = READ_LIMIT.saturating_sub(progress.elapsed());
        let result = if remaining.is_zero() {
            Err(Timeout)
        } else {
            timeout(remaining, client.fetch(url, limit)).await.unwrap_or(Err(Timeout))
        };
        let (phase, http_status) = match &result {
            Ok(_) => ("received", Some(200)),
            Err(Http(status)) => ("http", Some(*status)),
            Err(Timeout) => ("timeout", None),
            Err(Connect) => ("connect", None),
            Err(Response) => ("response", None),
            Err(Body) => ("body", Some(200)),
            Err(Size) => ("size", Some(200)),
        };
        diagnostics.cloud_read = Some(CloudRead {
            phase, attempts, http_status,
            elapsed_ms: progress.elapsed().as_millis().min(u32::MAX as u128) as u32,
        });
        let failure = match result {
            Ok(bytes) => return Ok(bytes),
            Err(error) => error,
        };
        // This is a bounded GET on the same receipt, never a second start.
        // A denial, redirect, rate limit or malformed response is terminal.
        if opening && attempts < 6 && failure.temporary() && progress.elapsed() < Duration::from_secs(13) {
            let backoff_ms = match attempts {
                1 => 800,
                2 => 1200,
                _ => 1500,
            };
            sleep(Duration::from_millis(backoff_ms)).await;
            continue;
        }
        let mut error = match failure {
            Http(401 | 403) => denied(),
            Timeout => timed_out(),
            Size => invalid(),
            _ => unavailable(),
        };
        if let Http(status) = failure {
            error.cloud_business_code = Some(i64::from(status));
        }
        return Err(staged(error, stage));
    }
}

async fn stream(client: &impl hls::Source, url: &Url, viewer: Viewer<'_>) -> Result<()> {
    let mut mux = super::ts::Mux::default();
    let mut last = None;
    let mut progress = Instant::now();
    sleep(PLAYLIST_WARMUP).await;
    loop {
        if viewer.hidden() {
            viewer.tx.clear_preview();
            while viewer.hidden() {
                sleep(Duration::from_millis(300)).await;
            }
            last = None;
            progress = Instant::now();
        }
        if progress.elapsed() > READ_LIMIT {
            return Err(staged(timed_out(), CameraStage::CloudPlaylist));
        }
        let playlist_error = |err| staged(err, CameraStage::CloudPlaylist);
        let segment_error = |err| staged(err, CameraStage::CloudSegment);
        let bytes = read_media(client, url, CameraStage::CloudPlaylist, progress, viewer.diagnostics).await?;
        if let Some((sequence, segment)) = hls::next_segment(url, &bytes, last).map_err(playlist_error)? {
            if viewer.hidden() {
                continue;
            }
            let bytes = read_media(client, &segment, CameraStage::CloudSegment, progress, viewer.diagnostics).await?;
            if viewer.hidden() {
                continue;
            }
            let data = hls::video(&bytes, &mut mux).map_err(segment_error)?;
            let diagnostics = &mut *viewer.diagnostics;
            diagnostics.network_packets += 1;
            diagnostics
                .first_packet_ms
                .get_or_insert(viewer.started.elapsed().as_millis() as u64);
            if let Some(monitor) = viewer.startup.as_ref() {
                monitor.mark(|t, ms| {
                    t.first_packet_ms.get_or_insert(ms);
                });
            }
            diagnostics.queue_drops = viewer.tx.drops();
            let _ = viewer.tx.try_send(Event {
                receive_bytes_per_second: Some(
                    (bytes.len() as f64 / progress.elapsed().as_secs_f64().max(0.001)) as u64,
                ),
                ..Event::state("throughput")
            });
            let event = Event {
                keyframe: Some(true),
                codec: Some("h264"),
                data: Some(STANDARD.encode(data)),
                evidence: Some(diagnostics.clone()),
                ..Event::state("media")
            };
            let _delivery = viewer.shared.map(|s| s.delivery.lock());
            if let Some(shared) = viewer.shared {
                shared.video(&event);
            }
            match viewer.tx.try_send_video(event, false) {
                Ok(()) | Err(queue::SendError::Full) => (),
                Err(_) => return Err(AppError::stale()),
            }
            last = Some(sequence);
            progress = Instant::now();
        }
        sleep(Duration::from_secs(1)).await;
    }
}
