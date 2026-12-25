//! Session-only observations. Nothing here can initiate a read, retry, or write.
use super::*;
use std::{cell::RefCell, collections::VecDeque, time::Instant};
use tauri::Manager;

pub(super) fn identity(d: &Device) -> String {
    crate::mcp_core::fingerprint(&(
        crate::widget_layout::device_fingerprint(d),
        &d.owner_id,
        &d.firmware_version,
        &d.plugin_version,
        &d.unsupported_reason,
        d.shared_read_only,
        d.is_individually_shared(),
    ))
}

#[derive(Default, Clone)]
pub(super) struct Read {
    // Bind provenance to the verified scalar. Neither arbitrary input nor a historical
    // report may inherit confirmation when another path replaces the panel.
    pub direct: Option<String>,
    pub failed: bool,
    pub invalid: Option<&'static str>,
    pub actual_minus_one: bool,
}
type Reads = HashMap<(u32, u32), Read>;
tokio::task_local! {static READS: RefCell<Reads>;}
pub(crate) fn note_batch(batch: &[Value]) {
    let _ = READS.try_with(|reads| {
        let mut reads = reads.borrow_mut();
        for row in batch {
            if let (Some(s), Some(p)) = (row["siid"].as_u64(), row["piid"].as_u64()) {
                if s <= 65535 && p <= 65535 && reads.len() < 4096 {
                    reads.entry((s as u32, p as u32)).or_default();
                }
            }
        }
    });
}
pub(crate) fn note_result(batch: &[Value], response: &Value) {
    let _ = READS.try_with(|reads| {
        let Some(rows) = response.as_array() else {
            return;
        };
        let mut reads = reads.borrow_mut();
        for req in batch {
            let mut matches = rows.iter().filter(|row| {
                row["did"] == req["did"] && row["siid"] == req["siid"] && row["piid"] == req["piid"]
            });
            if let Some(row) = matches.next().filter(|_| matches.next().is_none()) {
                if let Some(read) = reads.get_mut(&(
                    req["siid"].as_u64().unwrap_or(0) as u32,
                    req["piid"].as_u64().unwrap_or(0) as u32,
                )) {
                    read.actual_minus_one = row["code"] == -1;
                    let value = &row["value"];
                    read.direct = (row["code"] == 0 && (value.is_boolean() || value.is_number()))
                        .then(|| crate::mcp_core::fingerprint(value));
                }
            }
        }
    });
}
pub(super) fn value_state(p: &Property, v: &Value) -> &'static str {
    if v.is_null() {
        "null"
    } else if !spec::valid_scalar(&p.format, v) {
        "typeMismatch"
    } else if spec::validate_value(p, v).is_err() {
        "outOfRange"
    } else {
        "present"
    }
}
pub(crate) fn note_invalid(p: &Property, v: &Value) {
    let _ = READS.try_with(|reads| {
        reads
            .borrow_mut()
            .entry((p.siid, p.piid))
            .or_default()
            .invalid = Some(value_state(p, v))
    });
}
pub(in crate::state) async fn track_panel_reads(
    state: &AppState,
    home: &str,
    generation: u64,
    did: &str,
    future: impl std::future::Future<Output = Result<DevicePanel>>,
) -> Result<DevicePanel> {
    let before = {
        let inner = state.inner.lock().await;
        inner.devices.iter().find(|d| d.did == did).map(|d| {
            (
                identity(d),
                inner.state_revision,
                inner.diagnostics.revision,
            )
        })
    };
    track_reads(async {
        let result = future.await;
        if result
            .as_ref()
            .is_err_and(|e| Operation::Panel.error(e).is_some())
        {
            let requested = READS.with(|reads| std::mem::take(&mut *reads.borrow_mut()));
            if let Some((key, revision, history)) = before.filter(|_| !requested.is_empty()) {
                let mut inner = state.inner.lock().await;
                if inner.check(home, generation).is_ok()
                    && inner.diagnostics.revision == history
                    && inner
                        .devices
                        .iter()
                        .any(|d| d.did == did && identity(d) == key)
                {
                    for (s, p) in requested.into_keys() {
                        if !inner
                            .property_versions
                            .get(&property_version_key(did, s, p))
                            .is_some_and(|v| *v > revision)
                        {
                            inner.diagnostics.entry(did, key.clone()).reads.insert(
                                (s, p),
                                Read {
                                    failed: true,
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
            }
        }
        result
    })
    .await
}
pub(in crate::state) async fn track_reads<T>(future: impl std::future::Future<Output = T>) -> T {
    READS.scope(Default::default(), future).await
}

#[derive(Default, Clone)]
pub(super) struct Sample {
    pub camera: Value,
    pub template: Option<String>,
    pub layout: Option<String>,
    pub reads: Reads,
    errors: VecDeque<(Instant, Value)>,
    attempt: Option<(Uuid, u32)>,
    camera_order: u64,
}
impl Sample {
    fn fail(&mut self, error: Value) {
        if self.errors.len() >= 5 {
            self.errors.pop_back();
        }
        self.errors.push_front((Instant::now(), error));
    }
    pub(super) fn errors(&self) -> Vec<Value> {
        self.errors
            .iter()
            .map(|(at, e)| {
                let mut v = e.clone();
                v["ageBucket"] = json!(snapshot::age(at.elapsed().as_secs()));
                v
            })
            .collect()
    }
    fn observe(&mut self, attempt: Uuid, sequence: u32, camera: &Value, order: u64) {
        if sequence == 0 && order <= self.camera_order {
            return;
        }
        if sequence != 0
            && !self
                .attempt
                .is_some_and(|(id, last)| id == attempt && sequence > last)
        {
            return;
        }
        if sequence == 0 && self.attempt.is_some_and(|(id, _)| id == attempt) {
            return;
        }
        let prior = self.camera.get("kind").cloned();
        self.camera = snapshot::camera_summary(camera);
        self.attempt = Some((attempt, sequence));
        if sequence == 0 {
            self.camera_order = order;
        }
        if let Some(kind) = self.camera["kind"]
            .as_str()
            .filter(|&s| sequence == 0 || prior.as_ref().and_then(Value::as_str) != Some(s))
        {
            self.fail(
                json!({"op":"cameraPlay","kind":kind,"businessCode":self.camera["businessCode"]}),
            );
        }
    }
}
#[derive(Default)]
pub(in crate::state) struct History {
    entries: HashMap<String, (String, Sample)>,
    revision: u64,
    next_camera: u64,
}
impl History {
    pub(in crate::state) fn remove(&mut self, did: &str) {
        self.entries.remove(did);
        self.revision += 1;
    }
    pub(super) fn get(&self, d: &Device) -> Sample {
        self.entries
            .get(&d.did)
            .filter(|(key, _)| key == &identity(d))
            .map(|(_, s)| s.clone())
            .unwrap_or_default()
    }
    fn entry(&mut self, did: &str, key: String) -> &mut Sample {
        if self.entries.len() >= 512 && !self.entries.contains_key(did) {
            if let Some(key) = self.entries.keys().next().cloned() {
                self.entries.remove(&key);
            }
        }
        let entry = self
            .entries
            .entry(did.into())
            .or_insert_with(|| (key.clone(), Sample::default()));
        if entry.0 != key {
            *entry = (key, Sample::default());
        }
        &mut entry.1
    }
}
pub(in crate::state) fn capture_reads(
    inner: &mut Inner,
    panel: &DevicePanel,
    rows: &[Value],
    only: Option<(u32, u32)>,
    version: u64,
) {
    let Some(device) = inner.devices.iter().find(|d| d.did == panel.did) else {
        return;
    };
    let sample = inner.diagnostics.entry(&panel.did, identity(device));
    let mut reads = READS
        .try_with(|reads| std::mem::take(&mut *reads.borrow_mut()))
        .unwrap_or_default();
    for p in panel.services.iter().flat_map(|s| &s.properties).take(4096) {
        let k = (p.siid, p.piid);
        if only.is_some_and(|target| target != k)
            || inner
                .property_versions
                .get(&property_version_key(&panel.did, k.0, k.1))
                .is_some_and(|v| *v > version)
        {
            continue;
        }
        let mut matching = rows.iter().filter(|r| {
            id(&r["did"]) == panel.control_did() && r["siid"] == k.0 && r["piid"] == k.1
        });
        let row = matching.next();
        let mut observed = reads.remove(&k);
        if let Some(row) = row {
            // Coalesced display reads may reuse a just-confirmed scalar. A cache
            // hit alone cannot create provenance for an unobserved value.
            if observed.is_none() && row["code"] == 0 {
                observed = sample
                    .reads
                    .get(&k)
                    .filter(|old| old.direct.is_some() && !old.failed)
                    .cloned();
            }
            let r = observed.get_or_insert_with(Read::default);
            if matching.next().is_some() || row["code"] != 0 || row["value"].is_null() {
                r.direct = None;
            } else {
                r.invalid = None;
                if value_state(p, &row["value"]) != "present"
                    || r.direct
                        .as_ref()
                        .is_some_and(|hash| *hash != crate::mcp_core::fingerprint(&row["value"]))
                {
                    r.direct = None;
                }
            }
        } else if let Some(read) = observed.as_mut() {
            read.direct = None;
        }
        if let Some(read) = observed {
            sample.reads.insert(k, read);
        } else {
            sample.reads.remove(&k);
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::state) enum Operation {
    Panel,
    Property(u32, u32),
    Action(u32, u32),
    Energy,
    Sensor,
    Map,
    Camera,
}
impl Operation {
    fn error(self, err: &AppError) -> Option<Value> {
        if matches!(
            err.kind.as_str(),
            "staleContext"
                | "superseded"
                | "stateSuperseded"
                | "cancelled"
                | "canceled"
                | "cameraPreviewReleased"
                | "monitorSessionRenewed"
        ) {
            return None;
        }
        let mut v = match self {
            Self::Panel => json!({"op":"loadPanel"}),
            Self::Energy => json!({"op":"energyReport"}),
            Self::Sensor => json!({"op":"sensorHistory"}),
            Self::Map => json!({"op":"vacuumMap"}),
            Self::Camera => json!({"op":"cameraPlay"}),
            Self::Property(s, p) => {
                json!({"op":"setProperty","siid":u16::try_from(s).ok().filter(|n|*n>0),"piid":u16::try_from(p).ok().filter(|n|*n>0),"verified":false})
            }
            Self::Action(s, a) => {
                json!({"op":"doAction","siid":u16::try_from(s).ok().filter(|n|*n>0),"aiid":u16::try_from(a).ok().filter(|n|*n>0),"verified":false})
            }
        };
        let kind = match err.kind.as_str() {
            "readbackFailed" => "readback",
            "permission" => "permissionDenied",
            "specUnavailable" => "unavailable",
            "deviceError" | "invalidValue" => "rejected",
            v => snapshot::known("kinds", v).unwrap_or("unknown"),
        };
        v["kind"] = json!(kind);
        if let Some(code) = err
            .device_business_code
            .or(err.cloud_business_code)
            .or_else(|| err.camera_diagnostic.as_ref()?.business_code)
            .and_then(|v| i32::try_from(v).ok())
        {
            v["businessCode"] = json!(code);
        }
        Some(v)
    }
}
struct Stamp {
    generation: u64,
    auth: u64,
    revision: u64,
    key: String,
}
impl Stamp {
    fn new(inner: &Inner, home: &str, d: &Device, cloud: &Arc<Cloud>) -> Option<Self> {
        if !inner.authenticated()
            || inner.selected.as_deref() != Some(home)
            || !inner.cloud.as_ref().is_some_and(|c| Arc::ptr_eq(c, cloud))
            || !same_device(inner, d)
        {
            return None;
        }
        Some(Self {
            generation: inner.generation,
            auth: inner.auth_version,
            revision: inner.diagnostics.revision,
            key: identity(d),
        })
    }
    fn accept(self, inner: &mut Inner, did: &str, error: Value) {
        if inner.authenticated()
            && inner.generation == self.generation
            && inner.auth_version == self.auth
            && inner.diagnostics.revision == self.revision
            && inner
                .devices
                .iter()
                .any(|d| d.did == did && identity(d) == self.key)
        {
            let sample = inner.diagnostics.entry(did, self.key);
            sample.fail(error);
        }
    }
}
impl AppState {
    pub(crate) async fn feedback_admission(&self) -> (u64, u64) {
        let mut root = self.session_state().lock().await;
        root.diagnostics.next_camera += 1;
        (root.generation, root.diagnostics.next_camera)
    }
    pub(crate) async fn preview_failure(
        &self,
        admission: (u64, u64),
        home: &str,
        cloud: &Arc<Cloud>,
        d: &Device,
        error: &AppError,
    ) {
        let Some(summary) = Operation::Camera.error(error) else {
            return;
        };
        let mut inner = self.session_state().lock().await;
        if inner.generation != admission.0 {
            return;
        }
        let Some(stamp) = Stamp::new(&inner, home, d, cloud) else {
            return;
        };
        let sample = inner.diagnostics.entry(&d.did, stamp.key);
        if sample.camera_order >= admission.1 {
            return;
        }
        sample.camera_order = admission.1;
        let mut projection = json!({"kind":summary["kind"],"businessCode":summary["businessCode"]});
        let transport = |diag: &crate::error::CameraDiagnostic| {
            let mut projection = json!({});
            if let Some(network) = diag.network.as_ref() {
                projection = serde_json::to_value(network).unwrap_or_else(|_| json!({}));
                projection["networkPath"] = projection["path"].clone();
            }
            projection["stage"] = json!(diag.stage);
            projection["protocol"] = json!(diag.protocol_id);
            projection["initialVendor"] = json!(diag.initial_vendor);
            projection["legacyAuth"] = json!(diag.legacy_mode);
            projection["tutkVersion"] = json!(diag.tutk_version);
            projection["businessCode"] = json!(diag.business_code);
            projection
        };
        if let Some(diag) = &error.camera_diagnostic {
            projection = transport(diag);
            projection["kind"] = summary["kind"].clone();
            projection["businessCode"] = summary["businessCode"].clone();
        }
        if let Some(diag) = &error.camera_prior_diagnostic {
            projection["priorError"] = transport(diag);
        }
        if projection["legacyAuth"].is_string() {
            projection["branch"] = json!("legacy");
            if projection["priorError"]["stage"] == "negotiation"
                && projection["priorError"]["businessCode"] == -6
            {
                projection["missBusinessCode"] = json!(-6);
                projection["fallbackReason"] = json!("noVendor");
            }
        } else if projection["protocol"].is_number() || projection["stage"] == "negotiation" {
            projection["branch"] = json!("miss");
        }
        sample.attempt = None;
        sample.camera = snapshot::camera_summary(&projection);
        sample.fail(summary);
    }
    pub(in crate::state) async fn observe_failure<T>(
        &self,
        home: &str,
        generation: u64,
        did: &str,
        op: Operation,
        future: impl std::future::Future<Output = Result<T>>,
    ) -> Result<T> {
        let stamp = if let Ok((cloud, d)) = self.device(home, generation, did).await {
            Stamp::new(&*self.session_state().lock().await, home, &d, &cloud)
        } else {
            None
        };
        let mut result = future.await;
        if let (Some(stamp), Err(e)) = (stamp, &mut result) {
            if !e.feedback_handled {
                e.feedback_handled = true;
                if let Some(error) = op.error(e) {
                    stamp.accept(&mut *self.session_state().lock().await, did, error);
                }
            }
        }
        result
    }
}

#[tauri::command]
pub(crate) async fn feedback_observation(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    target: Option<crate::camera_card_preview::Target>,
    preview_id: Option<String>,
    widget_id: Option<String>,
    monitor: Option<crate::monitor::actions::Target>,
    attempt: Option<String>,
    sequence: Option<u32>,
    camera: Option<Value>,
    template: Option<String>,
    layout: Option<String>,
) -> Result<()> {
    let app = window.app_handle();
    let label = window.label();
    let (admission, order) = state.feedback_admission().await;
    if (monitor.is_some() || preview_id.is_some()) && (template.is_some() || layout.is_some()) {
        return Err(AppError::stale());
    }
    let (home, cloud, d) = if let Some(m) = monitor {
        let owner = crate::detached_monitor::media_state(app, label).await?;
        owner.monitors.require_member(&m)?;
        let (cloud, d) = owner.monitor_device(&m).await?;
        (m.home_id, cloud, d)
    } else if let Some(widget) = widget_id {
        if camera.is_some() || template.is_some() {
            return Err(AppError::stale());
        }
        let widgets = app.state::<Arc<crate::desktop_widgets::Widgets>>();
        let pin = widgets.pin_for_window(&window, Some(&widget))?;
        widgets.check_scope(&pin.scope).await?;
        let root = state.inner.lock().await;
        let device = root
            .devices
            .iter()
            .find(|d| {
                d.did == pin.did && crate::widget_layout::device_fingerprint(d) == pin.fingerprint
            })
            .ok_or_else(AppError::stale)?;
        (
            pin.home_id,
            root.cloud.clone().ok_or_else(AppError::stale)?,
            device.clone(),
        )
    } else {
        let t = target.ok_or_else(AppError::stale)?;
        let (cloud, d) = if let Some(lease) = preview_id {
            crate::camera_card_preview::feedback_member(app, label, &lease, &t).await?
        } else {
            main_only(&window)?;
            let owner =
                crate::camera_gallery::camera_state(app, label, t.gallery_id.as_deref()).await?;
            owner.device(&t.home_id, t.generation, &t.did).await?
        };
        (t.home_id, cloud, d)
    };
    let mut inner = state.inner.lock().await;
    if inner.generation != admission {
        return Err(AppError::stale());
    }
    let stamp = Stamp::new(&inner, &home, &d, &cloud).ok_or_else(AppError::stale)?;
    let sample = inner.diagnostics.entry(&d.did, stamp.key);
    if let Some(template) = template.filter(|v| snapshot::known("templates", v).is_some()) {
        sample.template = Some(template);
    }
    if let Some(layout) = layout.filter(|v| snapshot::known("layouts", v).is_some()) {
        sample.layout = Some(layout);
    }
    if let (Some(id), Some(seq), Some(data)) = (attempt, sequence, camera) {
        if !snapshot::camera_eligible(&d, d.spec_type.as_deref()) {
            return Err(AppError::stale());
        }
        sample.observe(
            Uuid::parse_str(&id).map_err(|_| AppError::stale())?,
            seq,
            &data,
            order,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delayed_events_cannot_replace_a_newer_attempt_or_duplicate_a_failure() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let mut sample = Sample::default();
        sample.observe(a, 0, &json!({"protocol":4}), 1);
        sample.observe(b, 0, &json!({"protocol":1}), 2);
        sample.observe(a, 2, &json!({"kind":"videoDecode"}), 3);
        sample.observe(
            b,
            2,
            &json!({"stage":"transport","kind":"videoNetwork","url":"CANARY"}),
            4,
        );
        sample.observe(b, 1, &json!({"stage":"power"}), 5);
        sample.observe(
            b,
            3,
            &json!({"stage":"transport","kind":"videoNetwork","summary":"CANARY"}),
            6,
        );
        sample.observe(a, 0, &json!({"protocol":4}), 1);
        assert_eq!(
            sample.camera,
            json!({"stage":"transport","kind":"videoNetwork"})
        );
        assert_eq!(sample.errors().len(), 1);
    }
    #[test]
    fn history_is_bound_to_the_session_home_and_endpoint() {
        let (mut inner, cloud, d) = crate::state::tests::light_modes_context();
        assert!(Stamp::new(&inner, "not-selected", &d, &cloud).is_none());
        for n in 0..8 {
            Stamp::new(&inner, "a", &d, &cloud).unwrap().accept(
                &mut inner,
                &d.did,
                Operation::Action(2, 3)
                    .error(&AppError::device(-100 - n))
                    .unwrap(),
            );
        }
        let errors = inner.diagnostics.get(&d).errors();
        assert_eq!(errors.len(), 5);
        assert_eq!(errors[0]["businessCode"], -107);
        let stale = Stamp::new(&inner, "a", &d, &cloud).unwrap();
        let mut other = d.clone();
        other.owner_id = Some("CANARY".into());
        assert!(inner.diagnostics.get(&other).errors().is_empty());
        inner.diagnostics.remove(&d.did);
        stale.accept(&mut inner, &d.did, json!({"op":"loadPanel"}));
        assert!(inner.diagnostics.get(&d).errors().is_empty());
        let stale = Stamp::new(&inner, "a", &d, &cloud).unwrap();
        inner.clear_home();
        stale.accept(&mut inner, &d.did, json!({}));
        assert!(inner.diagnostics.entries.is_empty());
        inner.auth_version += 1;
        assert!(Stamp::new(&inner, "a", &d, &cloud).is_none());
        for kind in [
            "staleContext",
            "cancelled",
            "superseded",
            "cameraPreviewReleased",
        ] {
            assert!(Operation::Property(2, 3)
                .error(&AppError::new(kind, "CANARY", false))
                .is_none());
        }
    }
    #[test]
    fn recursively_filter_both_players_cloud_relay_and_original_error() {
        let attack = json!({"url":"https://example.invalid/CANARY","ip":"192.0.2.1","mac":"00:11:22:33:44:55","token":"CANARY","uid":"CANARY","sign":"CANARY","home":"CANARY"});
        let mut value = attack.clone();
        value["playback"] = json!({"mode":"software","lastIgnoredPlay":{"startedIn":"system","ignored":true,"uid":"CANARY"}});
        value["secondaryPlayback"] =
            json!({"mode":"system","framePresented":false,"password":"CANARY"});
        value["priorError"] = json!({"stage":"transport","relayNode":"allocationSource","remoteProbe":attack,"did":"CANARY"});
        value["timeline"] =
            json!([{"stage":"requested","ms":0,"ssid":"CANARY"},{"stage":"CANARY","ms":1111}]);
        value["cloudRead"] = json!({"phase":"http","httpStatus":403,"url":"CANARY"});
        let out = snapshot::camera_summary(&value);
        for bad in [
            "CANARY",
            "192.0.2.1",
            "00:11:22:33:44:55",
            "example.invalid",
        ] {
            assert!(!out.to_string().contains(bad));
        }
        assert_eq!(out["timeline"].as_array().unwrap().len(), 1);
        assert_eq!(out["secondaryPlayback"]["framePresented"], false);
        assert_eq!(out["playback"]["lastIgnoredPlay"]["ignored"], true);
        assert_eq!(out["priorError"]["relayNode"], "allocationSource");
        let stages = snapshot::rules()["camera"]["stage"].as_array().unwrap();
        assert_eq!(stages.len(), 13);
        for stage in stages {
            assert_eq!(
                &snapshot::camera_summary(&json!({"stage":stage}))["stage"],
                stage
            );
        }
    }
}
