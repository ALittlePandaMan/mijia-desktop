//! Camera privacy sleep is a descriptor-bound device property, never VideoStop.
use crate::{
    cloud::Cloud,
    error::{AppError, CameraStage, Result},
    models::{DevicePanel, Property, Service},
};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub awake: Option<bool>,
    pub supported: bool,
    pub writable: bool,
    pub reason: Option<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub report: Snapshot,
    pub confirmed: bool,
}

/// The standard dual-camera plugin explicitly selects the whole-device service
/// by its descriptor identity, not the first `on` or the first camera service.
/// Per-lens services such as "Camera Control0" and "Camera Control10" must never
/// receive a whole-device sleep command.
pub fn global_service(panel: &DevicePanel) -> Option<&Service> {
    let mut services = panel.services.iter().filter(|s| s.name == "camera-control");
    let first = services.next()?;
    if services.next().is_none() {
        if first
            .description
            .trim()
            .strip_prefix("Camera Control")
            .is_some_and(|suffix| {
                let suffix = suffix.trim();
                !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit())
            })
        {
            return None;
        }
        return Some(first);
    }
    let mut global = panel
        .services
        .iter()
        .filter(|s| s.name == "camera-control" && s.description.trim() == "Camera Control");
    let candidate = global.next()?;
    global.next().is_none().then_some(candidate)
}

pub fn binding(panel: &DevicePanel) -> Option<&Property> {
    let mut candidates = global_service(panel)?.properties.iter().filter(|p| {
        p.name == "on"
            && p.format == "bool"
            && p.access.iter().any(|a| a == "read")
            && p.unsupported_reason.is_none()
    });
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}
pub fn snapshot(panel: &DevicePanel, read_only: bool, online: bool) -> Snapshot {
    let p = binding(panel);
    let awake = p
        .filter(|_| online)
        .filter(|p| p.code == Some(0))
        .and_then(|p| p.value.as_ref())
        .and_then(Value::as_bool);
    let writable = online && !read_only && p.is_some_and(|p| p.access.iter().any(|a| a == "write"));
    let reason = if p.is_none() {
        Some("此型号未提供可核实的休眠／唤醒属性。")
    } else if !online {
        Some("摄像机离线。")
    } else if read_only {
        Some("此共享设备只有读取权限。")
    } else if !writable {
        Some("此型号的休眠状态仅支持读取。")
    } else if awake.is_none() {
        Some("尚未读到摄像机的休眠状态。")
    } else {
        None
    };
    Snapshot {
        awake,
        supported: p.is_some(),
        writable,
        reason: reason.map(str::to_owned),
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrivacyState {
    Allowed,
    Blocked,
    Unknown,
}


#[derive(Default)]
pub(crate) struct PrivacyGate(std::sync::Mutex<GateState>, pub(super) tokio::sync::Mutex<Option<WakeAttempt>>);

pub(super) struct WakeAttempt {
    pub home:String,
    pub model:String,
    pub revision:u64,
    pub when:std::time::Instant,
    pub acknowledged:bool,
}

#[derive(Default)]
struct GateState {
    revision: u64,
    blocked: bool,
    readers: Vec<std::sync::Weak<std::sync::atomic::AtomicBool>>,
}

impl PrivacyGate {
    pub(crate) fn revision(&self) -> Result<u64> {
        Ok(self.0.lock().map_err(|_| AppError::stale())?.revision)
    }

    pub(crate) fn observe(&self, observed: PrivacyState, revision: u64) -> Result<(PrivacyState, u64)> {
        use std::sync::atomic::Ordering;
        let mut gate = self.0.lock().map_err(|_| AppError::stale())?;
        if observed != PrivacyState::Blocked && revision != gate.revision {
            return Err(if gate.blocked { blocked() } else { AppError::stale() });
        }
        if observed == PrivacyState::Blocked && !gate.blocked {
            gate.blocked = true;
            gate.revision = gate.revision.wrapping_add(1);
            for reader in gate.readers.drain(..).filter_map(|reader| reader.upgrade()) {
                reader.store(true, Ordering::Release);
            }
        } else if observed == PrivacyState::Allowed && gate.blocked && revision == gate.revision {
            gate.blocked = false;
            gate.revision = gate.revision.wrapping_add(1);
        }
        let effective = if gate.blocked { PrivacyState::Blocked } else { observed };
        Ok((effective, gate.revision))
    }

    pub(crate) fn check(&self, revision: u64) -> Result<()> {
        let gate = self.0.lock().map_err(|_| AppError::stale())?;
        if gate.blocked {
            return Err(blocked());
        }
        if revision != gate.revision {
            return Err(AppError::stale());
        }
        Ok(())
    }

    pub(crate) fn watch(&self, revision: u64, worker_stop: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> Result<()> {
        let mut gate = self.0.lock().map_err(|_| AppError::stale())?;
        if gate.blocked {
            return Err(blocked());
        }
        if revision != gate.revision {
            return Err(AppError::stale());
        }
        gate.readers.retain(|reader| reader.strong_count() != 0);
        gate.readers.push(std::sync::Arc::downgrade(worker_stop));
        Ok(())
    }
}

fn unknown_privacy() -> AppError {
    super::at_stage(AppError::new("cameraPrivacyUnknown", "无法确认摄像机隐私状态，请稍后重试。", true), CameraStage::Power)
}

fn blocked() -> AppError {
    AppError::new("cameraOff", "摄像机休眠中", false)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PlaybackIntent {
    pub(crate) manual: bool,
    pub(crate) single_wake: bool,
}

pub(crate) struct Reading {
    pub(crate) privacy: PrivacyState,
    pub(crate) prior: Option<AppError>,
    pub(crate) snapshot: Snapshot,
}

pub(crate) fn power_error() -> AppError {
    super::at_stage(AppError::new(
        "cameraStateUnknown",
        "暂时无法读取摄像机休眠状态。",
        true,
    ), CameraStage::Power)
}

pub(crate) fn allow_playback(
    privacy: PrivacyState, prior: Option<&AppError>, intent: PlaybackIntent,
) -> Result<()> {
    match privacy {
        PrivacyState::Allowed => Ok(()),
        PrivacyState::Blocked => Err(blocked()),
        PrivacyState::Unknown if intent.manual => Ok(()),
        PrivacyState::Unknown => {
            let mut error = prior.cloned().unwrap_or_else(power_error);
            error.kind = "cameraPrivacyUnknown".into();
            // This path may be retried by an explicit viewer action only.
            error.retryable = true;
            Err(error)
        }
    }
}

#[derive(Clone, Copy)]
struct PrivacySignal<'a> {
    property: &'a Property,
    allowed: bool,
}

fn bindings(panel: &DevicePanel) -> Vec<PrivacySignal<'_>> {
    let mut signals = Vec::new();
    if let Some(on) = binding(panel) {
        signals.push(PrivacySignal { property: on, allowed: true });
    }
    // These names have opposite polarity. Only the named camera privacy
    // services and the global camera control descriptor can authorize live view.
    let global = global_service(panel);
    for service in &panel.services {
        if !matches!(service.name.as_str(), "camera-privacy" | "privacy-mode")
            && !global.is_some_and(|camera| std::ptr::eq(camera, service))
        {
            continue;
        }
        signals.extend(service.properties.iter().filter_map(|property| {
            let allowed = match property.name.as_str() {
                "privacy-mode" => false,
                "live-switch" => true,
                _ => return None,
            };
            Some(PrivacySignal { property, allowed })
        }));
    }
    signals
}

/// A one-property request must return exactly its matching row.
pub(crate) fn read_value<'a>(panel: &DevicePanel, property: &Property, rows: &'a [Value]) -> Result<&'a Value> {
    let [row] = rows else { return Err(power_error()) };
    if crate::models::id(&row["did"]) != panel.control_did()
        || row["siid"].as_u64() != Some(u64::from(property.siid))
        || row["piid"].as_u64() != Some(u64::from(property.piid))
    {
        return Err(power_error());
    }
    match row["code"].as_i64() {
        Some(0) => row.get("value").filter(|v| !v.is_null()).ok_or_else(power_error),
        Some(code) => {
            let mut error = AppError::device(code);
            error.cloud_business_code = Some(code);
            Err(super::at_stage(error, CameraStage::Power))
        }
        None => Err(power_error()),
    }
}

// MIoT "operation timeout" can occur on either the property row or the RPC.
// It says nothing about the value of the camera's privacy switch.
const PROPERTY_TIMEOUT: i64 = -704083036;

fn read_timed_out(error: &AppError) -> bool {
    matches!(error.kind.as_str(), "deviceError" | "cloud")
        && error.cloud_business_code == Some(PROPERTY_TIMEOUT)
}

fn is_unknown_read(error: &AppError) -> bool {
    matches!(error.kind.as_str(), "network" | "protocol" | "cameraStateUnknown" | "unsupported")
        || error.kind == "cloud" && error.cloud_business_code == Some(-6)
        || read_timed_out(error)
}

async fn read_signal(cloud: &Cloud, panel: &DevicePanel, property: &Property) -> Result<bool> {
    let rows = cloud.read_panel_property(panel, property.siid, property.piid).await
        .map_err(|error| super::at_stage(error, CameraStage::Power))?;
    read_value(panel, property, &rows)?.as_bool().ok_or_else(power_error)
}

pub(crate) async fn inspect(
    cloud: &Cloud,
    panel: &DevicePanel,
    read_only: bool,
    online: bool,
) -> Result<Reading> {
    inspect_for_playback(cloud, panel, read_only, online, PlaybackIntent::default()).await
}

const CAMERA_4G_SPEC: &str = "urn:miot-spec-v2:device:camera:0000A01C:xiaomi-093ac1:1:0000D070";
const DOORBELL_MI3IOT_SPEC: &str = "urn:miot-spec-v2:device:video-doorbell:0000A03A:madv-mi3iot:1";

pub(crate) async fn inspect_for_playback(
    cloud: &Cloud,
    panel: &DevicePanel,
    read_only: bool,
    online: bool,
    intent: PlaybackIntent,
) -> Result<Reading> {
    let mut view = snapshot(panel, read_only, online);
    // The specification may contain cached data, which cannot authorize an opening.
    view.awake = None;
    let mut privacy = PrivacyState::Unknown;
    let mut prior = None;
    let mut retried = false;
    if online {
        let signals = bindings(panel);
        let strict = matches!(panel.model.as_str(), "chuangmi.camera.v6" | "madv.cateye.mi3iot" | "isa.camera.isc5");
        // Doorbell 3's sole released spec has no camera-control or privacy
        // switch. Allow an explicit single-viewer manual open only when that
        // exact spec is verified and no camera-control/privacy service exists;
        // write-only switches, auto opens and monitor walls stay blocked.
        let has_privacy_service = panel.services.iter().any(|s| {
            matches!(s.name.as_str(), "camera-control" | "camera-privacy" | "privacy-mode")
        });
        let verified_no_privacy_doorbell = panel.model == "madv.cateye.mi3iot"
            && panel.spec_type.as_deref() == Some(DOORBELL_MI3IOT_SPEC)
            && panel.unsupported_reason.is_none()
            && !has_privacy_service;
        // A write-only switch, a doorbell operating state or an LED does not grant playback.
        if signals.is_empty() && strict {
            if verified_no_privacy_doorbell && intent.manual && intent.single_wake {
                privacy = PrivacyState::Allowed;
            } else {
                return Err(unknown_privacy());
            }
        }
        let has_privacy_switch = signals.iter().any(|s| s.property.name != "on");
        if !signals.is_empty() {
            privacy = PrivacyState::Allowed;
        }
        for signal in signals {
            let property = signal.property;
            // A failed whole-camera power read is not an instruction to wake the device.
            // This exception never covers privacy switches, passive previews or writes.
            let unavailable_power = |error: &AppError| {
                // A user opening details can retry the read. Only a manual play
                // can proceed with Unknown, enforced separately by allow_playback.
                intent.single_wake && panel.unsupported_reason.is_none()
                    && matches!((panel.model.as_str(), panel.spec_type.as_deref()),
                        ("xiaomi.camera.093ac1", Some(CAMERA_4G_SPEC)) |
                        ("isa.camera.isc5", Some("urn:miot-spec-v2:device:camera:0000A01C:isa-isc5:1")))
                    && property.name == "on" && (property.siid, property.piid) == (2, 1)
                    && matches!(error.kind.as_str(), "deviceError" | "cloud")
                    && error.cloud_business_code == Some(-704002000)
            };
            let value = if property.format == "bool"
                && property.access.iter().any(|access| access == "read")
                && property.unsupported_reason.is_none()
            {
                match read_signal(cloud, panel, property).await {
                    Err(error) if !retried && (read_timed_out(&error) || unavailable_power(&error)) => {
                        if unavailable_power(&error) {
                            prior = Some(error.clone());
                        }
                        // One fresh read per inspection, never a write, wake or cached value.
                        retried = true;
                        tokio::time::timeout(
                            std::time::Duration::from_secs(2),
                            Box::pin(read_signal(cloud, panel, property)),
                        ).await.unwrap_or(Err(error))
                    }
                    result => result,
                }
            } else {
                Err(power_error())
            };
            match value {
                Ok(value) => {
                    if property.name == "on" {
                        view.awake = Some(value);
                    }
                    if value != signal.allowed {
                        privacy = PrivacyState::Blocked;
                        break;
                    }
                }
                Err(error) if is_unknown_read(&error) || unavailable_power(&error) => {
                    privacy = PrivacyState::Unknown;
                    if strict || property.name != "on"
                        || (panel.model == "xiaomi.camera.093ac1" && !has_privacy_switch && intent.manual) {
                        return Err(unknown_privacy());
                    }
                    prior.get_or_insert(error);
                }
                Err(error) => return Err(error),
            }
        }
    }
    if view.awake.is_some() && view.writable {
        view.reason = None;
    }
    Ok(Reading { privacy, prior, snapshot: view })
}

#[cfg(test)]
pub async fn read(
    cloud: &Cloud,
    panel: &DevicePanel,
    read_only: bool,
    online: bool,
) -> Result<Snapshot> {
    let reading = inspect(cloud, panel, read_only, online).await?;
    if let Some(error) = reading.prior {
        return Err(error);
    }
    Ok(reading.snapshot)
}
/// Bounded local command history contains no credentials, addresses or media.
pub fn record(model: &str, awake: bool, outcome: &str) {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Ok(_guard) = LOCK.lock() else {
        return;
    };
    let Some(base) = crate::platform_paths::local_data_dir() else {
        return;
    };
    let path = std::path::PathBuf::from(base)
        .join("io.mijiadesktop.client")
        .join("camera-power-history.json");
    let mut rows = std::fs::metadata(&path)
        .ok()
        .filter(|m| m.len() <= 65536)
        .and_then(|_| std::fs::read(&path).ok())
        .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
        .unwrap_or_default();
    for row in &mut rows {
        if let Some(row) = row.as_object_mut() {
            row.remove("device");
        }
    }
    rows.push(serde_json::json!({"time":crate::models::epoch_secs(),"model":model,"awake":awake,"source":"property_write","outcome":outcome}));
    if rows.len() > 64 {
        rows.drain(..rows.len() - 64);
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(&rows) {
        let _ = std::fs::write(path, bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::fixture_cloud;
    use serde_json::json;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    fn panel() -> DevicePanel {
        serde_json::from_value(json!({
            "did":"fixture-device","model":"fixture.camera.power","name":"fixture",
            "services":[{"siid":2,"name":"camera-control","description":"Camera Control",
                "properties":[
                    {"siid":2,"piid":1,"name":"on","description":"","format":"bool","access":["read"]},
                    {"siid":2,"piid":2,"name":"privacy-mode","description":"","format":"bool","access":["read"]}
                ],"actions":[]
            }]
        })).unwrap()
    }

    #[tokio::test]
    async fn write_only_switch_led_and_work_status_never_authorize_live_video() {
        for model in ["chuangmi.camera.v6", "madv.cateye.mi3iot"] {
            let mut p = panel();
            p.model = model.into();
            let props = &mut p.services[0].properties;
            props[0].access = vec!["write".into()];
            props[1].name = if model.ends_with("v6") { "indicator-light" } else { "status" }.into();
            props[1].value = Some(json!(true));
            props[1].code = Some(0);
            let cloud = fixture_cloud(|_,_| panic!("unrelated property read"));
            let result = inspect_for_playback(&cloud,&p,false,true,PlaybackIntent{manual:true,single_wake:true}).await;
            assert_eq!(result.err().unwrap().kind,"cameraPrivacyUnknown");
        }
    }

    #[tokio::test]
    async fn isc5_never_uses_a_cached_switch_or_opens_on_a_failed_retry() {
        for (direct, success) in [(false,true),(true,false),(true,true)] {
            let mut p=panel();
            p.model="isa.camera.isc5".into();
            p.spec_type=Some("urn:miot-spec-v2:device:camera:0000A01C:isa-isc5:1".into());
            p.services[0].properties[0].value=Some(json!(true));
            let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let seen=calls.clone();
            let cloud=fixture_cloud(move |path,data| {
                assert_eq!(path,"/miotspec/prop/get");
                let id=data.unwrap()["params"][0]["piid"].as_u64().unwrap();
                let code=if id==1 && (seen.fetch_add(1,Ordering::Relaxed)==0 || !success) {-704002000} else {0};
                Ok(json!([{"did":"fixture-device","siid":2,"piid":id,"code":code,"value":id==1}]))
            });
            let result=inspect_for_playback(&cloud,&p,false,true,PlaybackIntent{manual:direct,single_wake:direct}).await;
            assert_eq!(result.is_ok(),direct && success);
            assert_eq!(calls.load(Ordering::Relaxed),if direct {2} else {1});
        }
    }

    #[tokio::test]
    async fn a_4g_detail_open_needs_a_confirmed_read_after_the_retry() {
        for succeeds in [false, true] {
            let mut device = panel();
            device.model = "xiaomi.camera.093ac1".into();
            device.spec_type = Some(CAMERA_4G_SPEC.to_owned());
            let tried = AtomicBool::new(false);
            let cloud = fixture_cloud(move |path, data| {
                assert_eq!(path, "/miotspec/prop/get");
                let piid = data.unwrap()["params"][0]["piid"].as_u64().unwrap();
                let code = if piid == 1 && (!tried.swap(true, Ordering::Relaxed) || !succeeds) {
                    -704002000
                } else { 0 };
                Ok(json!([{"did":"fixture-device","siid":2,"piid":piid,"code":code,"value":piid==1}]))
            });
            let intent = PlaybackIntent { manual: false, single_wake: true };
            let reading = inspect_for_playback(&cloud, &device, false, true, intent).await.unwrap();
            assert_eq!(reading.prior.unwrap().cloud_business_code, Some(-704002000));
            assert_eq!(allow_playback(reading.privacy, None, intent).is_ok(), succeeds);
            assert_eq!(reading.snapshot.awake, succeeds.then_some(true));
        }
    }

    #[tokio::test]
    async fn a_4g_manual_open_rechecks_power_only_and_respects_privacy() {
        for (direct, matching, locked) in [(false,true,false),(true,false,false),(true,true,false),(true,true,true)] {
            let mut device = panel();
            device.model = "xiaomi.camera.093ac1".into();
            device.spec_type = matching.then(|| CAMERA_4G_SPEC.to_owned());
            let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let seen = tries.clone();
            let cloud = fixture_cloud(move |path, data| {
                assert_eq!(path, "/miotspec/prop/get");
                if data.unwrap()["params"][0]["piid"] == 2 {
                    return Ok(json!([{"did":"fixture-device","siid":2,"piid":2,"code":0,"value":locked}]));
                }
                seen.fetch_add(1, Ordering::Relaxed);
                Ok(json!([{"did":"fixture-device","siid":2,"piid":1,"code":-704002000}]))
            });
            let intent = PlaybackIntent { manual: true, single_wake: direct };
            let result = inspect_for_playback(&cloud, &device, false, true, intent).await;
            if !direct || !matching {
                assert_eq!(result.err().unwrap().cloud_business_code, Some(-704002000));
                assert_eq!(tries.load(Ordering::Relaxed), 1);
                continue;
            }
            let reading = result.unwrap();
            assert_eq!(tries.load(Ordering::Relaxed), 2);
            assert_eq!(reading.snapshot.awake, None);
            assert_eq!(reading.prior.as_ref().unwrap().cloud_business_code, Some(-704002000));
            assert_eq!(reading.privacy, if locked {PrivacyState::Blocked} else {PrivacyState::Unknown});
            assert_eq!(allow_playback(reading.privacy, reading.prior.as_ref(), intent).is_ok(), !locked);
            assert!(allow_playback(reading.privacy, reading.prior.as_ref(), PlaybackIntent::default()).is_err());
        }
    }

    #[tokio::test]
    async fn a_power_timeout_rechecks_only_the_matching_property_once() {
        for (code, awake, privacy) in [
            (0, Some(true), PrivacyState::Allowed),
            (0, Some(false), PrivacyState::Blocked),
            (PROPERTY_TIMEOUT, None, PrivacyState::Unknown),
        ] {
            let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let seen = tries.clone();
            let cloud = fixture_cloud(move |path, data| {
                assert_eq!(path, "/miotspec/prop/get");
                let data = data.unwrap();
                assert_eq!(data["params"].as_array().unwrap().len(), 1);
                let piid = &data["params"][0]["piid"];
                if *piid == 2 {
                    return Ok(json!([{"did":"fixture-device","siid":2,"piid":2,"code":0,"value":false}]));
                }
                let first = seen.fetch_add(1, Ordering::Relaxed) == 0;
                Ok(json!([{"did":"fixture-device","siid":2,"piid":1,
                    "code":if first { PROPERTY_TIMEOUT } else { code }, "value":awake.unwrap_or(true)}]))
            });
            let reading = inspect(&cloud, &panel(), false, true).await.unwrap();
            assert_eq!(tries.load(Ordering::Relaxed), 2);
            assert_eq!(reading.snapshot.awake, awake);
            assert_eq!(reading.privacy, privacy);
            if awake.is_none() {
                let prior = reading.prior.as_ref();
                assert_eq!(prior.unwrap().camera_diagnostic.as_ref().unwrap().business_code, Some(PROPERTY_TIMEOUT));
                assert!(allow_playback(privacy, prior, PlaybackIntent { manual: true, single_wake:true }).is_ok());
                assert!(allow_playback(privacy, prior, PlaybackIntent::default()).is_err());
            }
        }
    }

    #[tokio::test]
    async fn power_timeout_does_not_hide_a_lock_or_retry_a_denial() {
        let cloud = fixture_cloud(|path, data| {
            assert_eq!(path, "/miotspec/prop/get");
            if data.unwrap()["params"][0]["piid"] == 1 {
                return Err(AppError::cloud_rejected(PROPERTY_TIMEOUT));
            }
            Ok(json!([{"did":"fixture-device","siid":2,"piid":2,"code":0,"value":true}]))
        });
        assert_eq!(inspect(&cloud, &panel(), false, true).await.unwrap().privacy, PrivacyState::Blocked);
        let seen = Arc::new(AtomicBool::new(false));
        let cloud = fixture_cloud(move |_, _| {
            assert!(!seen.swap(true, Ordering::Relaxed));
            Ok(json!([{"did":"fixture-device","siid":2,"piid":1,"code":-704010000}]))
        });
        assert_eq!(inspect(&cloud, &panel(), false, true).await.err().unwrap().kind, "permissionDenied");
    }

    #[tokio::test]
    async fn authoritative_privacy_can_block_even_if_the_main_switch_is_on() {
        let panel = panel();
        let cloud = fixture_cloud(|path, data| {
            assert_eq!(path, "/miotspec/prop/get");
            let piid = data.unwrap()["params"][0]["piid"].as_u64().unwrap();
            Ok(json!([{"did":"fixture-device","siid":2,"piid":piid,"code":0,"value":true}]))
        });
        let reading = inspect(&cloud, &panel, false, true).await.unwrap();
        assert_eq!(reading.privacy, PrivacyState::Blocked);
        assert_eq!(reading.snapshot.awake, Some(true));
        assert!(allow_playback(reading.privacy, None, PlaybackIntent { manual: true, single_wake:true }).is_err());
    }

    #[test]
    fn wrong_identity_code_and_duplicate_rows_do_not_supply_a_property() {
        let panel = panel();
        let property = binding(&panel).unwrap();
        let good = json!({"did":"fixture-device","siid":2,"piid":1,"code":0,"value":true});
        assert_eq!(read_value(&panel, property, &[good.clone()]).unwrap(), &json!(true));
        for (key, bad) in [("did", json!("another-device")), ("siid", json!(8)), ("piid", json!(8)),
            ("code", json!(-704010000)), ("value", Value::Null)] {
            let mut row = good.clone();
            row[key] = bad;
            assert!(read_value(&panel, property, &[row]).is_err());
        }
        assert!(read_value(&panel, property, &[good.clone(), good]).is_err());
        assert!(read_value(&panel, property, &[]).is_err());
    }

    #[test]
    fn unknown_requires_explicit_view_intent_and_cannot_clear_a_confirmed_lock() {
        let gate = PrivacyGate::default();
        let before = gate.revision().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        gate.watch(before, &stop).unwrap();
        let manual = PlaybackIntent { manual: true, single_wake:true };
        assert!(allow_playback(PrivacyState::Unknown, None, manual).is_ok());
        assert!(allow_playback(PrivacyState::Unknown, None, PlaybackIntent::default()).is_err());

        let (_, blocked) = gate.observe(PrivacyState::Blocked, before).unwrap();
        assert!(stop.load(Ordering::Acquire));
        assert!(gate.check(before).is_err());
        assert!(gate.observe(PrivacyState::Allowed, before).is_err());
        assert_eq!(gate.observe(PrivacyState::Unknown, blocked).unwrap().0, PrivacyState::Blocked);
        let (_, current) = gate.observe(PrivacyState::Allowed, blocked).unwrap();
        assert!(gate.check(current).is_ok());
        assert!(gate.observe(PrivacyState::Allowed, before).is_err());
    }

    #[tokio::test]
    async fn doorbell_mi3iot_exact_spec_allows_only_explicit_single_wake_manual_open() {
        let mut p: DevicePanel = serde_json::from_value(json!({
            "did": "fixture",
            "model": "madv.cateye.mi3iot",
            "specType": DOORBELL_MI3IOT_SPEC,
            "services": [
                {"siid": 2, "name": "video-doorbell", "description": "Video Doorbell", "actions": [], "properties": [
                    {"siid": 2, "piid": 2, "name": "status", "description": "Status", "format": "uint8", "access": ["read", "notify"]}
                ]},
                {"siid": 11, "name": "indicator-light", "description": "Indicator Light", "actions": [], "properties": [
                    {"siid": 11, "piid": 1, "name": "on", "description": "On", "format": "bool", "access": ["read", "write"]}
                ]}
            ]
        })).unwrap();
        let cloud = fixture_cloud(|_, _| panic!("no unrelated property reads"));
        for intent in [
            PlaybackIntent::default(),
            PlaybackIntent { manual: true, single_wake: false },
            PlaybackIntent { manual: false, single_wake: true },
        ] {
            let err = inspect_for_playback(&cloud, &p, false, true, intent).await.err().unwrap();
            assert_eq!(err.kind, "cameraPrivacyUnknown");
        }
        let reading = inspect_for_playback(&cloud, &p, false, true, PlaybackIntent { manual: true, single_wake: true }).await.unwrap();
        assert_eq!(reading.privacy, PrivacyState::Allowed);
        // Any mismatched spec or presence of an unreadable camera-control service stays blocked.
        p.spec_type = None;
        assert_eq!(
            inspect_for_playback(&cloud, &p, false, true, PlaybackIntent { manual: true, single_wake: true }).await.err().unwrap().kind,
            "cameraPrivacyUnknown"
        );
    }
}
