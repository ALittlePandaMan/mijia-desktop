use crate::{
    auth::{self, LoginAttempt, PollResult},
    cloud::Cloud,
    error::{AppError, Result},
    models::*,
    preferences::{PreferenceChange, PreferenceStore, PreferenceView},
    spec::{self, SpecRepository},
};
use serde_json::Value;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::{Mutex, OnceCell};
#[cfg(feature = "desktop")]
#[path = "state_feedback.rs"]
pub(crate) mod feedback;
#[path = "state_control.rs"]
mod control_state;
#[path = "state_ui_control.rs"]
pub(crate) mod ui_control;
#[path = "state_home_scenes.rs"]
mod home_scenes_state;
#[path = "state_home_card_presentation.rs"]
mod home_card_presentation_state;
#[path = "state_inventory.rs"]
mod inventory_state;
#[path = "state_assistant.rs"]
mod assistant_state;

#[path = "state_bath_heater.rs"]
mod bath_heater_state;
#[path = "state_camera.rs"]
mod camera_state;
#[path = "state_ceiling_fan.rs"]
mod ceiling_fan_state;
#[path = "state_ir_remote.rs"]
mod ir_remote_state;
#[path = "state_scale.rs"]
mod scale_state;
#[path = "state_monitor.rs"]
mod monitor_state;
#[path = "state_monitor_catalog.rs"]
mod monitor_catalog_state;
#[path = "state_vacuum.rs"]
mod vacuum_state;

#[path = "state_fryer.rs"]
mod fryer_state;

pub struct AppState {
    pub(crate) assistant: Arc<crate::cloud_assistant::Authorization>,
    session_owner: Option<Arc<Mutex<Inner>>>,
    #[cfg(feature = "desktop")]
    desktop_app: Arc<std::sync::OnceLock<tauri::AppHandle>>,
    ui_controls: Arc<ui_control::UiControls>,
    pub(crate) card_changes: tokio::sync::broadcast::Sender<(String, String)>,
    cameras: crate::camera::Sessions,
    camera_connections: Arc<crate::camera::Connections>,
    media_window: String,
    monitors: Arc<crate::monitor::Registry>,
    monitor_catalog: Arc<crate::monitor_catalog::Catalog>,
    camera_lifecycle: Arc<Mutex<()>>,
    camera_power_write: Arc<Mutex<()>>,
    vacuum_write: Arc<Mutex<()>>,
    camera_exports: Arc<crate::camera::saved_media::Exports>,
    pub(crate) cloud_playbacks: Arc<crate::camera::cloud_media::PlaybackSessions>,
    inner: Arc<Mutex<Inner>>,
    inventory_time: Mutex<Option<(String, std::time::Instant)>>,
    specs: Arc<SpecRepository>,
    pub(crate) property_intents: Arc<crate::mcp_core::intent::Intents>,
    local_preferences: Arc<Mutex<()>>,
    washer_program_write: Arc<Mutex<HashMap<String, WasherCommandRecord>>>,
    purifier_write: Arc<Mutex<()>>,
    scale_pending_write: Arc<Mutex<()>>,
    airer_write: Arc<Mutex<()>>,
    fridge_write: Arc<Mutex<()>>,
    bath_heater_write: Arc<Mutex<()>>,
    ceiling_fan_write: Arc<Mutex<()>>,
    fryer_write: Arc<Mutex<()>>,
    fryer_requests: Arc<Mutex<HashMap<String, String>>>,


    ir_remote_write: Arc<Mutex<()>>,
    ir_remote_nonces: Arc<Mutex<HashMap<String, std::collections::VecDeque<String>>>>,
    dispenser_write: Arc<Mutex<()>>,
    dispenser_selfcheck_pending: Arc<Mutex<HashMap<String, crate::dispenser_selfcheck::Change>>>,
    dispenser_selfcheck_completed: Arc<Mutex<HashMap<String, crate::dispenser_selfcheck::Change>>>,
    panel_flights: Arc<Mutex<HashMap<String, Arc<OnceCell<Result<DevicePanel>>>>>>,
    pub(crate) home_cards: Arc<crate::home_cards::HomeCardRepository>,
    home_scene_write: Arc<Mutex<()>>,
    home_scene_requests: Arc<Mutex<HashMap<String, std::collections::VecDeque<String>>>>,
    property_writes: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
    ui_resources: Arc<crate::ui_resources::UiResourceRepository>,
}
struct Inner {
    auth_epoch: Arc<std::sync::atomic::AtomicU64>,
    auth_version: u64,
    monitor_alive: Option<Arc<std::sync::atomic::AtomicBool>>,
    cloud: Option<Arc<Cloud>>,
    boot_error: Option<AppError>,
    login: Option<Arc<LoginAttempt>>,
    epoch: u64,
    generation: u64,
    selected: Option<String>,
    homes: Vec<Home>,
    devices: Vec<Device>,
    panels: HashMap<String, DevicePanel>,
    panel_updated_at: HashMap<String, u64>,
    scene_meters: crate::home_scenes::usage::Support,
    state_revision: u64,
    #[cfg(feature = "desktop")]
    feedback: HashMap<String, feedback::Preview>,
    #[cfg(feature="desktop")]
    diagnostics: feedback::History,
    property_versions: HashMap<String, u64>,
}
#[derive(Clone)]
struct WasherReadContext {
    cloud: Arc<Cloud>,
    device: Device,
    home_id: String,
    generation: u64,
    epoch: u64,
    revision: u64,
}
struct WasherCommandRecord {
    context: WasherReadContext,
    draft: crate::washer_programs::ProgramDraft,
    plan: crate::washer_programs::ProgramPlan,
    result: crate::washer_command::CommandResult,
    in_flight: bool,
}
impl Inner {
    fn authenticated(&self) -> bool {
        self.monitor_alive.as_ref().is_none_or(|alive|alive.load(std::sync::atomic::Ordering::Acquire))
            && self.cloud.is_some()
            && self.auth_version == self.auth_epoch.load(std::sync::atomic::Ordering::Acquire)
    }
    fn check_washer_identity(&self, context: &WasherReadContext) -> Result<()> {
        self.check_direct_device_context(
            &context.home_id,
            context.generation,
            context.epoch,
            &context.cloud,
            &context.device,
        )?;
        if !self.devices.iter().any(|d| {
            d.did == context.device.did && d.firmware_version == context.device.firmware_version
        }) {
            return Err(AppError::stale());
        }
        Ok(())
    }
    fn check_washer_read(&self, context: &WasherReadContext) -> Result<()> {
        self.check_washer_identity(context)?;
        if self.state_revision != context.revision && !crate::washer_command::live_program(&context.device) {
            return Err(AppError::stale());
        }
        Ok(())
    }
    fn clear_home(&mut self) {
        #[cfg(feature = "desktop")]
        { self.feedback.clear(); self.diagnostics = Default::default(); }
        self.state_revision += 1;
        self.property_versions.clear();
        self.generation += 1;
        self.selected = None;
        self.devices.clear();
        self.panels.clear();
        self.panel_updated_at.clear();
        self.scene_meters = Default::default();
    }
    fn check(&self, home: &str, generation: u64) -> Result<()> {
        if !crate::mcp_core::intent::active_current() {
            return Err(AppError::new(
                "superseded",
                "此操作已被更新的控制意图替代。",
                false,
            ));
        }
        if !self.authenticated() {
            return Err(AppError::auth());
        }
        if self.generation != generation || self.selected.as_deref() != Some(home) {
            Err(AppError::stale())
        } else {
            Ok(())
        }
    }
    fn check_panel(&self, home: &str, generation: u64, panel: &DevicePanel) -> Result<()> {
        self.check(home, generation)?;
        let current = self
            .devices
            .iter()
            .find(|device| device.did == panel.did)
            .ok_or_else(AppError::stale)?;
        if !panel_context_matches(current, panel) {
            return Err(AppError::stale());
        }
        Ok(())
    }
    fn check_control(&self, home: &str, generation: u64, panel: &DevicePanel) -> Result<()> {
        self.check_panel(home, generation, panel)?;
        if self
            .devices
            .iter()
            .any(|device| device.did == panel.did && device.shared_read_only)
        {
            return Err(AppError::new(
                "permissionDenied",
                "此共享设备只有查看权限。",
                false,
            ));
        }
        if self
            .devices
            .iter()
            .any(|device| device.did == panel.did && !device.online)
        {
            return Err(AppError::new("offline", "设备离线，暂不能控制。", false));
        }
        Ok(())
    }
    fn check_direct_device_context(
        &self,
        home: &str,
        generation: u64,
        epoch: u64,
        cloud: &Arc<Cloud>,
        device: &Device,
    ) -> Result<()> {
        self.check(home, generation)?;
        if self.epoch != epoch
            || !self
                .cloud
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, cloud))
            || !self.devices.iter().any(|current| {
                current.did == device.did
                    && current.model == device.model
                    && current.control_did() == device.control_did()
                    && current.split_route.is_none()
                    && current.unsupported_reason.is_none()
            })
        {
            return Err(AppError::stale());
        }
        Ok(())
    }
}

fn panel_context_matches(device: &Device, panel: &DevicePanel) -> bool {
    if device.did != panel.did || device.model != panel.model {
        return false;
    }
    if panel.unsupported_reason.is_some() && panel.services.is_empty() {
        return true;
    }
    device.unsupported_reason.is_none()
        && device.control_did() == panel.control_did()
        && device.split_route.is_some() == panel.route_did.is_some()
        && device.split_route.as_ref().is_none_or(|route| {
            !panel.services.is_empty()
                && panel
                    .services
                    .iter()
                    .all(|service| service.siid == route.service_iid)
        })
}
fn property_version_key(did: &str, siid: u32, piid: u32) -> String {
    format!("{did}\n{siid}\n{piid}")
}
pub(crate) fn write_error_is_uncertain(error: &AppError) -> bool {
    if ui_control::dispatch_only(){return false;}
    matches!(
        error.kind.as_str(),
        "network" | "protocol" | "deviceError" | "offline"
    )
}
fn merge_newer_properties(
    incoming: &mut DevicePanel,
    current: &DevicePanel,
    read_version: u64,
    versions: &HashMap<String, u64>,
) {
    for prop in incoming.services.iter_mut().flat_map(|s| &mut s.properties) {
        if versions
            .get(&property_version_key(&incoming.did, prop.siid, prop.piid))
            .is_some_and(|version| *version > read_version)
        {
            if let Some(confirmed) = current
                .services
                .iter()
                .flat_map(|s| &s.properties)
                .find(|p| p.siid == prop.siid && p.piid == prop.piid)
            {
                *prop = confirmed.clone();
            }
        }
    }
}

fn protect_runtime_panel(inner: &mut Inner, panel: &DevicePanel) {
    inner.state_revision += 1;
    let revision = inner.state_revision;
    for p in panel.services.iter().flat_map(|s| &s.properties) {
        inner
            .property_versions
            .insert(property_version_key(&panel.did, p.siid, p.piid), revision);
    }
    inner.panels.insert(panel.did.clone(), panel.clone());
    inner
        .panel_updated_at
        .insert(panel.did.clone(), epoch_secs());
}
fn property_matches(panel: &DevicePanel, siid: u32, piid: u32, value: &Value) -> bool {
    panel.services.iter().flat_map(|s| &s.properties).any(|p| {
        p.siid == siid
            && p.piid == piid
            && p.code == Some(0)
            && p.value
                .as_ref()
                .is_some_and(|v| spec::values_equal(v, value))
    })
}

fn directory_retry_error(error: AppError) -> AppError {
    if error.kind == "authExpired" {
        AppError::new("sessionExchange", "续期后仍无法读取家庭，请核对账号地区和网络。", false)
    } else { error }
}

// Only called for an explicit MIoT authExpired response. The assistant
// cannot renew overseas or legacy xiaomiio sessions.
async fn expired_session_error(
    region: &str,
    sid: &str,
    refresh: impl std::future::Future<Output = Result<()>>,
) -> AppError {
    if region != "cn" || sid != "mijia" {
        return AppError::auth();
    }
    // A new SID invalidates the original request. Never replay a write.
    refresh.await.err().unwrap_or_else(AppError::stale)
}

fn requires_reauthentication(error: &AppError) -> bool {
    matches!(error.kind.as_str(), "authExpired" | "loginVerification" |
        "assistantSsoVerificationRequired" | "assistantAccountMismatch")
}

impl AppState {
    /// Fork account-local coordination without loading credentials or creating repositories.
    async fn shared_context(
        &self,
        copy_panels: bool,
        expected: Option<(&str, u64)>,
    ) -> Result<Self> {
        let parent = self.inner.lock().await;
        if !parent.authenticated() {
            return Err(AppError::auth());
        }
        if let Some((home, generation)) = expected {
            parent.check(home, generation)?;
        }
        let inner = Inner {
            auth_epoch: parent.auth_epoch.clone(),
            auth_version: parent.auth_version,
            monitor_alive: parent.monitor_alive.clone(),
            cloud: parent.cloud.clone(),
            boot_error: None,
            login: None,
            epoch: parent.epoch,
            generation: parent.generation,
            selected: parent.selected.clone(),
            homes: parent.homes.clone(),
            devices: parent.devices.clone(),
            panels: if copy_panels {
                parent.panels.clone()
            } else {
                HashMap::new()
            },
            scene_meters: Default::default(),
            panel_updated_at: if copy_panels {
                parent.panel_updated_at.clone()
            } else {
                HashMap::new()
            },
            state_revision: parent.state_revision,
            #[cfg(feature = "desktop")]
            feedback: HashMap::new(),
            #[cfg(feature="desktop")]
            diagnostics: Default::default(),
            property_versions: if copy_panels {
                parent.property_versions.clone()
            } else {
                HashMap::new()
            },
        };
        crate::mcp_core::metrics::count("sharedContextForks");
        Ok(Self {
            assistant: self.assistant.clone(),
            session_owner: Some(self.session_owner.as_ref().unwrap_or(&self.inner).clone()),
            #[cfg(feature = "desktop")]
            desktop_app: self.desktop_app.clone(),
            card_changes: self.card_changes.clone(),
            cameras: crate::camera::Sessions::default(),
            camera_connections: self.camera_connections.clone(),
            media_window: self.media_window.clone(),
            monitors: Arc::new(crate::monitor::Registry::with_owner(
                self.camera_connections.clone(), self.media_window.clone(), None,
            )),
            monitor_catalog: Arc::new(crate::monitor_catalog::Catalog::default()),
            camera_lifecycle: self.camera_lifecycle.clone(),
            camera_power_write: self.camera_power_write.clone(),
            vacuum_write: self.vacuum_write.clone(),
            camera_exports: self.camera_exports.clone(),
            cloud_playbacks: self.cloud_playbacks.clone(),
            inner: Arc::new(Mutex::new(inner)),
            inventory_time: Mutex::new(self.inventory_time.lock().await.clone()),
            specs: self.specs.clone(),
            property_intents: self.property_intents.clone(),
            local_preferences: self.local_preferences.clone(),
            washer_program_write: self.washer_program_write.clone(),
            purifier_write: self.purifier_write.clone(),
            scale_pending_write: self.scale_pending_write.clone(),
            airer_write: self.airer_write.clone(),
            fridge_write: self.fridge_write.clone(),
            bath_heater_write: self.bath_heater_write.clone(),
            ceiling_fan_write: self.ceiling_fan_write.clone(),
            fryer_write: self.fryer_write.clone(),
            fryer_requests: self.fryer_requests.clone(),


            ir_remote_write: self.ir_remote_write.clone(),
            ir_remote_nonces: self.ir_remote_nonces.clone(),
            dispenser_write: self.dispenser_write.clone(),
            dispenser_selfcheck_pending: self.dispenser_selfcheck_pending.clone(),
            dispenser_selfcheck_completed: self.dispenser_selfcheck_completed.clone(),
            panel_flights: self.panel_flights.clone(),
            home_cards: self.home_cards.clone(),
            home_scene_write: self.home_scene_write.clone(),
            home_scene_requests: self.home_scene_requests.clone(),
            property_writes: self.property_writes.clone(),
            ui_controls:self.ui_controls.clone(),
            ui_resources: self.ui_resources.clone(),
        })
    }

    /// Widgets keep an inventory and shared card cache, not a second full panel cache.
    pub(crate) async fn card_context(&self) -> Result<Self> {
        let (home, generation) = self.context_identity().await?;
        self.shared_context(false, Some((&home, generation))).await
    }

    /// Desktop widgets have an independent home selection and share the account and write queue.
    pub(crate) async fn fork_home(&self, home_id: String) -> Result<Self> {
        self.fork_session_home(home_id, None).await
    }
    pub(crate) async fn fork_session_home(&self, home_id: String, expected: Option<&Arc<Cloud>>) -> Result<Self> {
        let fork = self.shared_context(false, None).await?;
        if let Some(cloud) = expected {
            fork.check_plugin_session(cloud).await?;
        }
        if fork.inner.lock().await.homes.is_empty() {
            fork.list_homes().await?;
        }
        if home_id == crate::models::SHARED_DEVICES_HOME_ID {
            fork.inner.lock().await.homes.push(Home::shared_devices());
        }
        fork.select_inventory(home_id).await?;
        Ok(fork)
    }
    pub(crate) async fn context_identity(&self) -> Result<(String, u64)> {
        let inner = self.inner.lock().await;
        let home = inner.selected.clone().ok_or_else(AppError::stale)?;
        inner.check(&home, inner.generation)?;
        Ok((home, inner.generation))
    }
    pub(crate) async fn context_devices(&self) -> Result<Vec<Device>> {
        let inner = self.inner.lock().await;
        let home = inner.selected.as_deref().ok_or_else(AppError::stale)?;
        inner.check(home, inner.generation)?;
        Ok(inner.devices.clone())
    }
    pub(crate) async fn check_plugin_session(&self, expected: &Arc<Cloud>) -> Result<()> {
        let current = self.cloud().await?;
        if !Arc::ptr_eq(&current, expected) { return Err(AppError::stale()); }
        Ok(())
    }

    pub(crate) async fn account_scope(&self) -> Result<String> {
        let cloud = self.cloud().await?;
        Ok(PreferenceStore::scope(
            &cloud.credentials.user_id,
            &cloud.credentials.region,
        ))
    }

    pub(crate) async fn inventory_time(&self, home: &str) -> Option<std::time::Instant> {
        self.inventory_time
            .lock()
            .await
            .as_ref()
            .filter(|(h, _)| h == home)
            .map(|(_, at)| *at)
    }
    async fn mark_inventory(&self, home: &str) {
        *self.inventory_time.lock().await = Some((home.to_owned(), std::time::Instant::now()));
    }

    pub fn new() -> Result<Self> {
        let (cloud, boot_error) = match auth::load().and_then(|c| c.map(Cloud::new).transpose()) {
            Ok(cloud) => (cloud.map(Arc::new), None),
            Err(error) => (None, Some(error)),
        };
        Self::with_session(cloud, boot_error)
    }
    pub(crate) fn with_session(cloud: Option<Arc<Cloud>>, boot_error: Option<AppError>) -> Result<Self> {
        let camera_connections = Arc::new(crate::camera::Connections::default());
        let monitors = Arc::new(crate::monitor::Registry::with_owner(
            camera_connections.clone(), "main".into(), None,
        ));
        Ok(Self {
            session_owner: None,
            #[cfg(feature = "desktop")]
            desktop_app: Arc::default(),
            assistant: Arc::new(crate::cloud_assistant::Authorization::production()?),
            card_changes: tokio::sync::broadcast::channel(128).0,
            cameras: crate::camera::Sessions::default(),
            camera_connections,
            media_window: "main".into(),
            camera_power_write: Arc::new(Mutex::new(())),
            monitors,
            monitor_catalog: Arc::new(crate::monitor_catalog::Catalog::default()),
            camera_lifecycle: Arc::new(Mutex::new(())),
            vacuum_write: Arc::new(Mutex::new(())),
            camera_exports: Arc::new(crate::camera::saved_media::Exports::default()),
            cloud_playbacks: Arc::new(crate::camera::cloud_media::PlaybackSessions::default()),
            home_cards: Arc::new(crate::home_cards::HomeCardRepository::new()?),
            home_scene_write: Arc::new(Mutex::new(())),
            home_scene_requests: Arc::new(Mutex::new(HashMap::new())),
            property_writes: Arc::new(Mutex::new(HashMap::new())),
            ui_controls:Arc::new(ui_control::UiControls::default()),
            local_preferences: Arc::new(Mutex::new(())),
            washer_program_write: Arc::new(Mutex::new(HashMap::new())),
            purifier_write: Arc::new(Mutex::new(())),
            scale_pending_write: Arc::new(Mutex::new(())),
            airer_write: Arc::new(Mutex::new(())),
            fridge_write: Arc::new(Mutex::new(())),
            bath_heater_write: Arc::new(Mutex::new(())),
            ceiling_fan_write: Arc::new(Mutex::new(())),
            fryer_write: Arc::new(Mutex::new(())),
            fryer_requests: Arc::new(Mutex::new(HashMap::new())),


            ir_remote_write: Arc::new(Mutex::new(())),
            ir_remote_nonces: Arc::new(Mutex::new(HashMap::new())),
            dispenser_write: Arc::new(Mutex::new(())),
            dispenser_selfcheck_pending: Arc::new(Mutex::new(HashMap::new())),
            dispenser_selfcheck_completed: Arc::new(Mutex::new(HashMap::new())),
            inventory_time: Mutex::new(None),
            inner: Arc::new(Mutex::new(Inner {
                auth_epoch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                auth_version: 0,
                monitor_alive: None,
                    cloud,
                boot_error,
                login: None,
                epoch: 0,
                generation: 0,
                selected: None,
                homes: vec![],
                devices: vec![],
                panels: HashMap::new(),
                scene_meters: Default::default(),
                panel_updated_at: HashMap::new(),
                state_revision: 0,
                #[cfg(feature = "desktop")]
                feedback: HashMap::new(),
                #[cfg(feature="desktop")]
                diagnostics: Default::default(),
                property_versions: HashMap::new(),
            })),
            specs: Arc::new(SpecRepository::new()?),
            property_intents: Arc::new(crate::mcp_core::intent::Intents::default()),
            panel_flights: Arc::new(Mutex::new(HashMap::new())),
            ui_resources: Arc::new(crate::ui_resources::UiResourceRepository::new()),
        })
    }
    #[cfg(feature = "desktop")]
    pub(crate) async fn notification_home<T>(
        &self, home_id: &str, epoch: u64, inspect: impl FnOnce(&[Device]) -> T,
    ) -> Result<(String, T)> {
        let inner = self.inner.lock().await;
        inner.check(home_id, inner.generation)?;
        if inner.auth_version != epoch {
            return Err(AppError::stale());
        }
        let home = inner.homes.iter().find(|h| h.id == home_id).ok_or_else(AppError::stale)?;
        Ok((home.owner_id.clone(), inspect(&inner.devices)))
    }
    #[cfg(feature = "desktop")]
    pub(crate) async fn notification_session(&self, epoch: u64) -> Result<impl Send + '_> {
        let guard = self.inner.lock().await;
        if !guard.authenticated() || guard.auth_version != epoch {
            return Err(AppError::stale());
        }
        Ok(guard)
    }
    // A widget or monitor fork owns a household snapshot. Only the primary
    // session can replace or invalidate the account's credentials.
    fn session_state(&self) -> &Mutex<Inner> {
        self.session_owner.as_deref().unwrap_or(self.inner.as_ref())
    }
    pub async fn session(&self) -> Result<SessionView> {
        let inner = self.inner.lock().await;
        if (inner.cloud.is_some() || inner.auth_version > 0) && !inner.authenticated() {
            return Ok(SessionView {
                logged_in: false,
                user_id: None,
                region: "cn".into(),
            });
        }
        if let Some(error) = &inner.boot_error {
            return Err(error.clone());
        }
        Ok(inner
            .cloud
            .as_ref()
            .map(|c| c.credentials.view())
            .unwrap_or(SessionView {
                logged_in: false,
                user_id: None,
                region: "cn".into(),
            }))
    }
    pub async fn account_profile(&self) -> Result<AccountProfile> {
        let cloud = self.cloud().await?;
        let profile = match cloud.account_profile().await {
            Err(error) if error.kind == "authExpired" => {
                // The optional profile route can reject an otherwise valid
                // session. Confirm expiry against the home API before clearing it.
                self.handle(&cloud, Box::pin(cloud.real_homes()).await).await?;
                return Err(AppError::new("profileUnavailable", "暂时无法读取账号信息。", true));
            }
            result => result?,
        };
        let inner = self.inner.lock().await;
        if !inner
            .cloud
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &cloud))
        {
            return Err(AppError::stale());
        }
        Ok(profile)
    }
    pub async fn start_login(&self, region: String) -> Result<QrView> {
        let epoch = {
            let mut inner = self.inner.lock().await;
            inner.epoch += 1;
            inner.login = None;
            inner.epoch
        };
        let (attempt, view) = LoginAttempt::start(&region).await?;
        let mut inner = self.inner.lock().await;
        if inner.epoch != epoch {
            return Err(AppError::stale());
        }
        inner.login = Some(Arc::new(attempt));
        Ok(view)
    }
    pub async fn cancel_login(&self, attempt_id: String) -> Result<()> {
        let mut inner = self.inner.lock().await;
        if inner.login.as_ref().is_some_and(|l| l.id == attempt_id) {
            inner.login = None;
            inner.epoch += 1;
        }
        Ok(())
    }
    pub async fn poll_login(&self, attempt_id: String) -> Result<PollView> {
        let attempt = self
            .inner
            .lock()
            .await
            .login
            .as_ref()
            .filter(|a| a.id == attempt_id)
            .cloned()
            .ok_or_else(AppError::stale)?;
        let _guard = attempt
            .poll_lock
            .try_lock()
            .map_err(|_| AppError::new("busy", "已有扫码确认请求，请稍候。", true))?;
        let result = attempt.poll().await?;
        let mut inner = self.inner.lock().await;
        if !inner
            .login
            .as_ref()
            .is_some_and(|a| Arc::ptr_eq(a, &attempt))
        {
            return Err(AppError::stale());
        }
        match result {
            PollResult::Pending => Ok(PollView {
                status: "pending".into(),
                session: None,
            }),
            PollResult::Expired => {
                inner.login = None;
                Ok(PollView {
                    status: "expired".into(),
                    session: None,
                })
            }
            PollResult::Success(credentials,pass) => {
                let view = credentials.view();
                let cloud = Cloud::new(credentials)?;
                let same_account=inner.cloud.as_ref().is_some_and(|old|old.credentials.user_id==cloud.credentials.user_id&&old.credentials.region==cloud.credentials.region);
                // A failed keyring write must leave the old account and its workers intact.
                auth::save(&cloud.credentials)?;
                if !same_account{let _=self.assistant.logout().await;}
                #[cfg(all(feature="desktop",not(test)))]
                if !same_account { crate::notifications::revoked().await; }
                #[cfg(feature = "desktop")]
                let ended_epoch = inner.auth_version;
                self.stop_camera_sessions();
                inner.auth_version = inner
                    .auth_epoch
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                    + 1;
                let cloud=Arc::new(cloud);
                inner.cloud = Some(cloud.clone());
                let assistant=self.assistant.clone();let epoch=inner.auth_version;
                // Saves this scan and publishes the connecting state before
                // login success; assistant network work runs independently.
                let _=Box::pin(assistant.begin_login(&cloud.credentials,epoch,pass)).await;
                inner.boot_error = None;
                inner.login = None;
                inner.epoch += 1;
                inner.clear_home();
                inner.homes.clear();
                drop(inner);
                #[cfg(feature = "desktop")]
                self.end_detached_monitor(ended_epoch);
                #[cfg(all(feature="desktop",not(test)))]
                {
                    let session = self.inner.clone();
                    tokio::spawn(async move {
                        let guard = session.lock().await;
                        if guard.authenticated() && guard.auth_version == epoch {
                            let scope = crate::mcp_core::fingerprint(&(&cloud.credentials.user_id, &cloud.credentials.region));
                            if same_account {
                                crate::notifications::network_changed();
                            }
                            crate::notifications::resume(&scope, true, guard).await;
                        }
                    });
                }
                Ok(PollView {
                    status: "success".into(),
                    session: Some(view),
                })
            }
        }
    }
    pub async fn logout(&self) -> Result<()> {
        let mut inner = self.session_state().lock().await;
        #[cfg(feature = "desktop")]
        let ended_epoch = inner.auth_version;
        #[cfg(all(feature="desktop",not(test)))]
        crate::notifications::revoked().await;
        let assistant_result=self.assistant.logout().await;
        self.stop_camera_sessions();
        inner.auth_version = inner
            .auth_epoch
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1;
        inner.cloud = None;
        inner.login = None;
        inner.epoch += 1;
        inner.clear_home();
        inner.homes.clear();
        inner.boot_error = None;
        let result = auth::delete();
        drop(inner);
        #[cfg(feature = "desktop")]
        self.end_detached_monitor(ended_epoch);
        self.dispenser_selfcheck_pending.lock().await.clear();
        self.dispenser_selfcheck_completed.lock().await.clear();
        result.and(assistant_result)
    }
    pub(crate) async fn cloud(&self) -> Result<Arc<Cloud>> {
        let inner = self.inner.lock().await;
        if !inner.authenticated() {
            return Err(AppError::auth());
        }
        inner.cloud.clone().ok_or_else(AppError::auth)
    }
    async fn handle<T>(&self, cloud: &Arc<Cloud>, result: Result<T>) -> Result<T> {
        if result
            .as_ref()
            .err()
            .is_some_and(|e| e.kind == "authExpired")
        {
            let current = {
                let inner = self.session_state().lock().await;
                inner.authenticated() && inner.cloud.as_ref().is_some_and(|c| Arc::ptr_eq(c, cloud))
            };
            if !current{return Err(AppError::stale());}
            let refresh_error = expired_session_error(
                &cloud.credentials.region,
                &cloud.credentials.service_id,
                Box::pin(self.refresh_mijia_for(cloud)),
            ).await;
            let mut inner = self.session_state().lock().await;
            if !inner.authenticated() || !inner.cloud.as_ref().is_some_and(|c| Arc::ptr_eq(c, cloud)) {
                return Err(AppError::stale());
            }
            if !requires_reauthentication(&refresh_error) {
                return Err(refresh_error);
            }
            #[cfg(feature = "desktop")]
            let ended_epoch = inner.auth_version;
            let _ = self.assistant.logout().await;
            self.stop_camera_sessions();
            inner.auth_version = inner
                .auth_epoch
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                + 1;
            inner.cloud = None;
            inner.login = None;
            inner.epoch += 1;
            inner.clear_home();
            inner.homes.clear();
            #[cfg(all(feature="desktop",not(test)))]
            crate::notifications::revoked().await;
            if let Err(error) = auth::delete() {
                inner.boot_error = Some(error);
            }

            if let Ok(mut records) = self.dispenser_selfcheck_pending.try_lock() {
                records.clear();
            }
            if let Ok(mut records) = self.dispenser_selfcheck_completed.try_lock() {
                records.clear();
            }
            #[cfg(feature = "desktop")]
            if let Some(app) = self.desktop_app.get() {
                use tauri::{Emitter, Manager};
                if self.session_owner.is_some() {
                    app.state::<AppState>().stop_camera_sessions();
                }
                self.end_detached_monitor(ended_epoch);
                let _ = app.emit_to("main", "desktop-session-expired", ());
            }
        }
        result
    }

    #[cfg(feature = "desktop")]
    fn end_detached_monitor(&self, epoch: u64) {
        use tauri::Manager;
        if let Some(app) = self.desktop_app.get() {
            if let Some(runtime) = app.try_state::<crate::app_runtime::Runtime>() {
                crate::camera_mini::account_ended(app, epoch);
                runtime.detached_monitor.account_ended(app, epoch);
            }
        }
    }
    pub async fn home_preferences(
        &self,
        home_id: String,
        generation: u64,
        change: Option<PreferenceChange>,
    ) -> Result<PreferenceView> {
        // Keep local changes ordered, independently of cloud/device writes.
        let _serial = self.local_preferences.lock().await;
        let (cloud, scope, devices, rooms) = {
            let inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            let cloud = inner.cloud.clone().ok_or_else(AppError::auth)?;
            let scope =
                PreferenceStore::scope(&cloud.credentials.user_id, &cloud.credentials.region);
            let home = inner
                .homes
                .iter()
                .find(|h| h.id == home_id)
                .ok_or_else(AppError::stale)?;
            (
                cloud,
                scope,
                inner.devices.clone(),
                home.rooms.iter().map(|r| r.id.clone()).chain(
                    inner.devices.iter().any(Device::is_individually_shared)
                        .then(|| crate::models::SHARED_DEVICES_ROOM_ID.to_owned())
                ).collect::<Vec<_>>(),
            )
        };
        use crate::preferences::CardSize;
        let (card_room, requested_large): (&str, Vec<&str>) = match &change {
            Some(PreferenceChange::SetCardSize { room_id, did, size: CardSize::Large }) => (room_id, vec![did]),
            Some(PreferenceChange::SetCardLayout { room_id, card_sizes, .. }) => (room_id, card_sizes.iter()
                .filter_map(|(did, size)| (*size == CardSize::Large).then_some(did.as_str())).collect()),
            _ => ("*", vec![]),
        };
        if !requested_large.is_empty() {
            let (scope, home) = (scope.clone(), home_id.clone());
            let stored = tokio::task::spawn_blocking(move || PreferenceStore::new()?.view(&scope, &home))
                .await.map_err(|_| AppError::protocol())??;
            for did in requested_large {
                if stored.card_size_in_room(card_room, did) == CardSize::Large { continue; }
                let device = devices.iter().find(|d| d.did == did).ok_or_else(AppError::stale)?;
                if !self.large_layout_for_device(&home_id, generation, &cloud, device).await? {
                    return Err(AppError::invalid("此设备没有可用的大卡片布局。"));
                }
            }
        }
        {
            let inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            if !inner.cloud.as_ref().is_some_and(|current| Arc::ptr_eq(current, &cloud)) {
                return Err(AppError::stale());
            }
        }
        let selected = home_id.clone();
        #[cfg(feature = "desktop")]
        let split_lenses = {
            use tauri::Manager;
            self.desktop_app.get().and_then(|app| app.try_state::<crate::app_runtime::Runtime>())
                .is_some_and(|runtime| runtime.settings.desktop_options().monitor_split_lenses)
        };
        #[cfg(not(feature = "desktop"))]
        let split_lenses = false;
        let result = tokio::task::spawn_blocking(move || {
            let store = PreferenceStore::new()?;
            match change {
                Some(change) => store.change_with_monitor_mode(&scope, &selected, change, &devices, &rooms, split_lenses),
                None => store.view(&scope, &selected),
            }
        })
        .await
        .map_err(|_| AppError::new("localPreferences", "本地设置无法读取或保存，请重试。", true))?;
        let inner = self.inner.lock().await;
        inner.check(&home_id, generation)?;
        if !inner
            .cloud
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &cloud))
        {
            return Err(AppError::stale());
        }
        result.map(|mut view| {
            view.monitor_order_generation = inner.auth_version;
            view
        })
    }
    // Only directory GETs can consume a renewed SID. Never replay a control.
    async fn directory_successor(&self, previous: &Arc<Cloud>, scope: (u64, u64)) -> Result<Arc<Cloud>> {
        let inner = self.inner.lock().await;
        let current = inner.cloud.as_ref().ok_or_else(AppError::stale)?;
        if !inner.authenticated() || (inner.auth_version, inner.generation) != scope
            || Arc::ptr_eq(current, previous) || !Arc::ptr_eq(&current.backoff, &previous.backoff)
            || current.credentials.user_id != previous.credentials.user_id
            || current.credentials.region != previous.credentials.region {
            return Err(AppError::stale());
        }
        Ok(current.clone())
    }

    pub async fn list_homes(&self) -> Result<Vec<Home>> {
        let (mut cloud, scope) = {
            let inner = self.inner.lock().await;
            if !inner.authenticated() { return Err(AppError::auth()); }
            (inner.cloud.clone().ok_or_else(AppError::auth)?, (inner.auth_version, inner.generation))
        };
        let result = Box::pin(cloud.homes()).await;
        let homes = if result.as_ref().is_err_and(|e| e.kind == "authExpired") {
            let err = Box::pin(self.handle(&cloud, result)).await.err().unwrap_or_else(AppError::stale);
            if err.kind != "staleContext" { return Err(err); }
            cloud = self.directory_successor(&cloud, scope).await?;
            Box::pin(cloud.homes()).await.map_err(directory_retry_error)?
        } else { result? };
        let mut inner = self.inner.lock().await;
        if !inner.cloud.as_ref().is_some_and(|c| Arc::ptr_eq(c, &cloud)) {
            return Err(AppError::stale());
        }
        if inner.selected.as_ref().is_some_and(|id| !homes.iter().any(|home| &home.id == id)) {
            self.stop_camera_sessions();
            inner.clear_home();
        }
        inner.homes = homes.clone();
        Ok(homes)
    }
    pub async fn select_home(&self, home_id: String) -> Result<HomeSnapshot> {
        let (cloud, home, generation) = {
            let mut inner = self.inner.lock().await;
            if inner.selected.as_ref() == Some(&home_id) && !inner.devices.is_empty() {
                let generation = inner.generation;
                drop(inner);
                return self.refresh_devices(home_id, generation).await;
            }
            let cloud = inner.cloud.clone().ok_or_else(AppError::auth)?;
            let home = inner
                .homes
                .iter()
                .find(|h| h.id == home_id)
                .cloned()
                .ok_or_else(|| AppError::invalid("家庭不在当前账号可访问的列表中。"))?;
            self.stop_camera_sessions();
            inner.clear_home();
            inner.selected = Some(home_id.clone());
            (cloud, home, inner.generation)
        };
        let snapshot = self.read_home_snapshot(&cloud, &home, generation, false).await?;
        let mut inner = self.inner.lock().await;
        inner.check(&home_id, generation)?;
        inner.devices = snapshot.devices.clone();
        drop(inner);
        self.mark_inventory(&home_id).await;
        Ok(snapshot)
    }
    pub async fn refresh_devices(&self, home_id: String, generation: u64) -> Result<HomeSnapshot> {
        let (cloud, home, had_shared) = {
            let inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            (
                inner.cloud.clone().unwrap(),
                inner
                    .homes
                    .iter()
                    .find(|h| h.id == home_id)
                    .cloned()
                    .ok_or_else(AppError::stale)?,
                inner.devices.iter().any(Device::is_individually_shared),
            )
        };
        let snapshot = self.read_home_snapshot(&cloud, &home, generation, had_shared).await?;
        let mut inner = self.inner.lock().await;
        inner.check(&home_id, generation)?;
        let revoked = inner.devices.iter().filter(|device| device.is_individually_shared()).any(|old| {
            !snapshot.devices.iter().any(|device| device.is_individually_shared() && crate::monitor::same_shared_member(old, device))
        });
        inventory_state::retain_matching_panels(&mut inner, &snapshot.devices);
        inner.devices = snapshot.devices.clone();
        // Refreshing inventory invalidates in-flight context-sensitive reads,
        // while unchanged endpoints retain observed panels and write versions.
        inner.state_revision += 1;
        drop(inner);
        if revoked {
            self.monitors.refresh_shared_members(&snapshot.devices);
            cloud.invalidate_observed(Some(&home_id), None);
            self.cameras.stop_all();
            self.cloud_playbacks.clear();
            let _ = self.card_changes.send((home_id.clone(), String::new()));
        }
        self.mark_inventory(&home_id).await;
        Ok(snapshot)
    }

    pub async fn router_overview(
        &self,
        home_id: String,
        generation: u64,
        did: String,
    ) -> Result<crate::router::RouterReport> {
        let (cloud, device) = {
            let inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            let device = inner
                .devices
                .iter()
                .find(|d| d.did == did)
                .cloned()
                .ok_or_else(AppError::stale)?;
            (
                inner.cloud.as_ref().ok_or_else(AppError::auth)?.clone(),
                device,
            )
        };
        let result = Box::pin(crate::router::load(&cloud, &self.specs, &device)).await;
        {
            let inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            if !inner.cloud.as_ref().is_some_and(|c| Arc::ptr_eq(c, &cloud))
                || !inner.devices.iter().any(|current| current.did == device.did
                    && current.model == device.model && current.spec_type == device.spec_type
                    && current.partner_id == device.partner_id && current.owner_id == device.owner_id
                    && current.split_route == device.split_route && current.online == device.online
                    && current.shared_read_only == device.shared_read_only
                    && current.is_individually_shared() == device.is_individually_shared()
                    && current.unsupported_reason == device.unsupported_reason)
            {
                return Err(AppError::stale());
            }
        }
        self.handle(&cloud, result).await
    }

    pub async fn home_cards(
        &self,
        home_id: String,
        generation: u64,
    ) -> Result<crate::home_cards::HomeCardReport> {
        let (cloud, devices, revision) = {
            let inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            (
                inner.cloud.as_ref().ok_or_else(AppError::auth)?.clone(),
                inner.devices.clone(),
                inner.state_revision,
            )
        };
        let result = self
            .home_cards
            .load(
                cloud.clone(),
                &self.specs,
                &self.ui_resources,
                &home_id,
                generation,
                &devices,
            )
            .await;
        {
            let inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            if inner.state_revision != revision {
                return Err(AppError::stale());
            }
            if !inner
                .cloud
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &cloud))
            {
                return Err(AppError::stale());
            }
        }
        self.handle(&cloud, result).await
    }
    pub(crate) fn home_card_metrics(&self) -> Value {
        self.home_cards.metrics()
    }
    pub(crate) async fn invalidate_home_card(
        &self,
        home: &str,
        generation: u64,
        did: &str,
    ) -> Result<()> {
        let (cloud, device) = self.device(home, generation, did).await?;
        cloud.invalidate_observed(Some(home),Some(device.control_did()));
        self.home_cards.invalidate(device.control_did()).await;
        Ok(())
    }
    pub(crate) async fn notify_home_cards_changed_for_scope(&self, scope: &str, home_ids: &[String]) {
        let Ok(cloud) = self.cloud().await else { return };
        if PreferenceStore::scope(&cloud.credentials.user_id, &cloud.credentials.region) != scope {
            return;
        }
        let mut seen = std::collections::HashSet::new();
        let unique: Vec<&str> = home_ids
            .iter()
            .map(String::as_str)
            .filter(|home| !home.is_empty() && seen.insert(*home))
            .collect();
        if unique.is_empty() {
            return;
        }
        for &home in &unique {
            cloud.invalidate_observed(Some(home), None);
            self.home_cards.invalidate_home(home).await;
        }
        if self.account_scope().await.ok().as_deref() != Some(scope) {
            return;
        }
        for home in unique {
            let _ = self.card_changes.send((home.to_owned(), String::new()));
            #[cfg(feature = "desktop")]
            if let Some(app) = self.desktop_app.get() {
                use tauri::Emitter;
                let _ = app.emit_to("main", "home-cards-invalidated", home);
            }
        }
    }
    pub(crate) async fn home_cards_for(
        &self,
        home: &str,
        generation: u64,
        ids: &[String],
    ) -> Result<crate::home_cards::HomeCardReport> {
        let (cloud, devices) = {
            let inner = self.inner.lock().await;
            inner.check(home, generation)?;
            (
                inner.cloud.clone().ok_or_else(AppError::auth)?,
                inner
                    .devices
                    .iter()
                    .filter(|d| ids.contains(&d.did))
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        };
        let report = self
            .home_cards
            .load(
                cloud.clone(),
                &self.specs,
                &self.ui_resources,
                home,
                generation,
                &devices,
            )
            .await;
        let inner = self.inner.lock().await;
        inner.check(home, generation)?;
        if !inner.cloud.as_ref().is_some_and(|current| Arc::ptr_eq(current, &cloud)) {
            return Err(AppError::stale());
        }
        drop(inner);
        self.handle(&cloud, report).await
    }
    async fn washer_read_context(
        &self,
        home_id: String,
        generation: u64,
        did: String,
    ) -> Result<WasherReadContext> {
        let inner = self.inner.lock().await;
        inner.check(&home_id, generation)?;
        let device = inner
            .devices
            .iter()
            .find(|d| d.did == did)
            .cloned()
            .ok_or_else(AppError::stale)?;
        if !(crate::washer::supports_metadata(&device)
            || crate::washer_command::live_program(&device))
            || device.split_route.is_some()
            || device.unsupported_reason.is_some()
        {
            return Err(AppError::new(
                "unsupported",
                "此设备尚无已核实的专用洗衣接口。",
                false,
            ));
        }
        Ok(WasherReadContext {
            cloud: inner.cloud.as_ref().ok_or_else(AppError::auth)?.clone(),
            device,
            home_id,
            generation,
            epoch: inner.epoch,
            revision: inner.state_revision,
        })
    }
    async fn finish_washer_read<T>(
        &self,
        context: &WasherReadContext,
        result: Result<T>,
    ) -> Result<T> {
        self.inner.lock().await.check_washer_read(context)?;
        let result = self.handle(&context.cloud, result).await;
        if result.as_ref().is_err_and(|e| e.kind == "authExpired") {
            return result;
        }
        self.inner.lock().await.check_washer_read(context)?;
        result
    }
    async fn washer_program_input(
        &self,
        context: &WasherReadContext,
        draft: &crate::washer_programs::ProgramDraft,
    ) -> Result<(DevicePanel, crate::washer_programs::ProgramPlan)> {
        let now_ms = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .map_err(|_| AppError::invalid("系统时间不正确。"));
        if crate::washer_zones::device_kind(&context.device) || crate::washer_zones::published(draft).is_some() {
            let mut panel = self.specs.panel(&context.device).await?;
            let params = crate::washer_zones::preflight_params(&panel, draft)?;
            self.inner.lock().await.check_washer_read(context)?;
            let rows = context.cloud.read_washer_preflight(&panel, params).await?;
            self.inner.lock().await.check_washer_read(context)?;
            spec::apply_reads(&mut panel, &rows);
            let plan = crate::washer_zones::prepare(&panel, draft, now_ms()?)?;
            return Ok((panel, plan));
        }
        if crate::washer_command::live_program(&context.device) {
            let mut panel=self.specs.panel(&context.device).await?;
            self.inner.lock().await.check_washer_read(context)?;
            let rows=Box::pin(context.cloud.read_panel_properties(&panel)).await?;
            self.inner.lock().await.check_washer_read(context)?;
            spec::apply_reads(&mut panel,&rows);
            let plan=crate::dryer::prepare(&context.device,&panel,draft,now_ms()?)?;
            return Ok((panel,plan));
        }
        let (config, schema) = tokio::try_join!(
            crate::washer::load(&context.cloud, &context.device),
            self.specs.panel(&context.device)
        )?;
        self.inner.lock().await.check_washer_read(context)?;
        let rows = context.cloud.read_panel_properties(&schema).await?;
        self.inner.lock().await.check_washer_read(context)?;
        let mut panel = schema;
        spec::apply_reads(&mut panel, &rows);
        let plan =
            crate::washer_programs::prepare(&context.device, &panel, &config, draft, now_ms()?)?;
        Ok((panel, plan))
    }
    pub async fn washer_program_preview(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        draft: crate::washer_programs::ProgramDraft,
    ) -> Result<crate::washer_programs::ProgramPreview> {
        let context = self.washer_read_context(home_id, generation, did).await?;
        let input = self.washer_program_input(&context, &draft).await;
        let (panel, plan) = self.finish_washer_read(&context, input).await?;
        let commands = self.washer_program_write.lock().await;
        let inner = self.inner.lock().await;
        inner.check_washer_read(&context)?;
        let pending = commands.iter().find(|(_, record)| {
            record.context.device.did == context.device.did
                && (plan.published != Some(crate::washer_programs::PublishedWasher::Drum) || record.plan.start_siid == plan.start_siid)
                && record.result.status == crate::washer_command::CommandStatus::Uncertain
                && inner.check_washer_identity(&record.context).is_ok()
        });
        let reason = pending
            .map(|_| "该洗衣机仍有未确认的请求，请先重新读取状态。".into())
            .or_else(|| {
                crate::washer_command::ready(&context.device, &panel, &plan)
                    .err()
                    .map(|e| e.message)
            });
        Ok(crate::washer_programs::ProgramPreview {
            estimated_minutes: plan.estimated_minutes,
            can_start: reason.is_none(),
            reason,
            request_id: pending.map(|(id, _)| id.clone()),
            panel,
        })
    }
    fn washer_request_id(request_id: &str) -> Result<()> {
        if request_id.len() != 36
            || !request_id.bytes().enumerate().all(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
        {
            return Err(AppError::invalid("洗涤请求标识无效。"));
        }
        Ok(())
    }
    async fn accept_washer_command(
        &self,
        context: &WasherReadContext,
        result: &crate::washer_command::CommandResult,
    ) -> Result<()> {
        let mut inner = self.inner.lock().await;
        inner.check_washer_read(context)?;
        if let Some(panel) = &result.panel {
            inner.check_panel(&context.home_id, context.generation, panel)?;
            inner.state_revision += 1;
            let revision = inner.state_revision;
            for p in panel.services.iter().flat_map(|s| &s.properties) {
                inner
                    .property_versions
                    .insert(property_version_key(&panel.did, p.siid, p.piid), revision);
            }
            inner.panels.insert(panel.did.clone(), panel.clone());
            inner
                .panel_updated_at
                .insert(panel.did.clone(), epoch_secs());
        }
        Ok(())
    }
    pub async fn start_washer_program(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        request_id: String,
        draft: crate::washer_programs::ProgramDraft,
    ) -> Result<crate::washer_command::CommandResult> {
        use crate::washer_command::{self, CloudTransport, CommandPhase, CommandStatus};
        Self::washer_request_id(&request_id)?;
        let context = self.washer_read_context(home_id, generation, did).await?;
        let published = crate::washer_zones::published(&draft);
        let live_program = crate::washer_command::live_program(&context.device) || published.is_some();
        let drum = (published == Some(crate::washer_programs::PublishedWasher::Drum))
            .then(|| draft.program.split('-').nth(1)?.parse::<u32>().ok()).flatten();
        let mut commands = self.washer_program_write.lock().await;
        if let Some(old) = commands.get(&request_id) {
            self.inner
                .lock()
                .await
                .check_washer_identity(&old.context)?;
            if old.context.device.did != context.device.did
                || old.draft.program != draft.program
                || old.draft.values != draft.values
                || old.draft.reservation_at != draft.reservation_at
            {
                return Err(AppError::invalid("不能用同一请求标识提交其他程序。"));
            }
            return Ok(old.result.clone());
        }
        // A lost UI reply cannot turn another click into another start request.
        let inner = self.inner.lock().await;
        commands.retain(|_, record| inner.check_washer_identity(&record.context).is_ok());
        if commands.values().any(|record| {
            record.context.device.did == context.device.did
                && drum.is_none_or(|siid|siid==record.plan.start_siid)
                && record.result.status == CommandStatus::Uncertain
        }) {
            return Err(AppError::new(
                "unconfirmedCommand",
                "该洗衣机仍有未确认的请求，请先重新读取状态。",
                false,
            ));
        }
        if commands.len() >= 256 {
            return Err(AppError::new(
                "busy",
                "本次会话的洗涤请求已达上限，请重新登录后重试。",
                false,
            ));
        }
        drop(inner);
        let mut held=if live_program {drop(commands);None}else{Some(commands)};
        let input = self.washer_program_input(&context, &draft).await;
        let (panel, plan) = self.finish_washer_read(&context, input).await?;
        {
            let inner = self.inner.lock().await;
            inner.check_washer_read(&context)?;
            inner.check_control(&context.home_id, context.generation, &panel)?;
        }
        crate::washer_command::ready(&context.device, &panel, &plan)?;
        let transport = CloudTransport {
            cloud: &context.cloud,
            device: &context.device,
            schema: &panel,
        };
        let check = || async {
            let inner = self.inner.lock().await;
            inner.check_washer_read(&context)?;
            inner.check_control(&context.home_id, context.generation, &panel)
        };
        let mut commands=match held.take(){Some(commands)=>commands,None=>self.washer_program_write.lock().await};
        if live_program && (commands.contains_key(&request_id) || commands.len() >= 256
            || commands.values().any(|record| record.context.device.did == context.device.did
                && drum.is_none_or(|siid| siid == record.plan.start_siid)
                && (record.in_flight || record.result.status == CommandStatus::Uncertain))) {
            return Err(AppError::stale());
        }
        commands.insert(
            request_id.clone(),
            WasherCommandRecord {
                context: context.clone(),
                draft,
                plan: plan.clone(),
                result: washer_command::uncertain(
                    CommandPhase::Start,
                    "请求结果尚未确认，请重新读取设备状态。",
                ),
                in_flight: live_program,
            },
        );
        let held=if live_program {drop(commands);None}else{Some(commands)};
        let result = Box::pin(washer_command::commit(
            &transport,
            &context.device,
            &panel,
            &plan,
            &check,
            Duration::from_millis(600),
        ))
        .await;
        let mut commands=match held {Some(commands)=>commands,None=>self.washer_program_write.lock().await};
        let record = commands.get_mut(&request_id).ok_or_else(AppError::stale)?;
        record.in_flight = false;
        let result = self.finish_washer_read(&context, result).await?;
        record.result = result.clone();
        self.accept_washer_command(&context, &result).await?;
        Ok(result)
    }
    pub async fn confirm_washer_program(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        request_id: String,
    ) -> Result<crate::washer_command::CommandResult> {
        use crate::washer_command::{self, CloudTransport};
        Self::washer_request_id(&request_id)?;
        let mut commands = self.washer_program_write.lock().await;
        let context = self.washer_read_context(home_id, generation, did).await?;
        let record = commands.get_mut(&request_id).ok_or_else(|| {
            AppError::new(
                "commandNotFound",
                "此前请求尚未提交，可重新核对程序。",
                false,
            )
        })?;
        self.inner
            .lock()
            .await
            .check_washer_identity(&record.context)?;
        if record.context.device.did != context.device.did {
            return Err(AppError::stale());
        }
        if crate::washer_command::live_program(&context.device) || record.plan.published.is_some() {
            if record.in_flight || record.result.status != washer_command::CommandStatus::Uncertain {
                return Ok(record.result.clone());
            }
            let (plan, phase) = (record.plan.clone(), record.result.phase);
            record.in_flight = true;
            drop(commands);
            let result = Box::pin(async {
                let schema = self.specs.panel(&context.device).await?;
                let transport = CloudTransport { cloud: &context.cloud, device: &context.device, schema: &schema };
                let check = || async { self.inner.lock().await.check_washer_read(&context) };
                washer_command::confirm(&transport, &context.device, &plan, phase, &check, Duration::from_millis(1200)).await
            }).await;
            let mut commands = self.washer_program_write.lock().await;
            let record = commands.get_mut(&request_id).ok_or_else(AppError::stale)?;
            record.in_flight = false;
            let mut result = self.finish_washer_read(&context, result).await?;
            let mut inner = self.inner.lock().await;
            inner.check_washer_identity(&context)?;
            if let Some(panel) = &mut result.panel {
                inner.check_panel(&context.home_id, context.generation, panel)?;
                let drum = plan.published == Some(crate::washer_programs::PublishedWasher::Drum);
                if panel.services.iter().flat_map(|s| &s.properties).filter(|p|!drum || p.siid==plan.start_siid).any(|p| {
                    inner.property_versions.get(&property_version_key(&panel.did, p.siid, p.piid))
                        .is_some_and(|revision| *revision > context.revision)
                }) {
                    return Err(AppError::stale());
                }
                if drum {
                    if let Some(current)=inner.panels.get(&panel.did) {
                        merge_newer_properties(panel,current,context.revision,&inner.property_versions);
                        crate::washer_runtime::refresh(panel);
                    }
                }
                protect_runtime_panel(&mut inner, panel);
            }
            record.result = result.clone();
            return Ok(result);
        }
        let schema = self.specs.panel(&context.device).await?;
        let transport = CloudTransport {
            cloud: &context.cloud,
            device: &context.device,
            schema: &schema,
        };
        let check = || async { self.inner.lock().await.check_washer_read(&context) };
        let result = washer_command::confirm(
            &transport,
            &context.device,
            &record.plan,
            record.result.phase,
            &check,
            Duration::from_millis(600),
        )
        .await;
        let result = self.finish_washer_read(&context, result).await?;
        self.accept_washer_command(&context, &result).await?;
        record.result = result.clone();
        Ok(result)
    }
    pub async fn washer_config(
        &self,
        home_id: String,
        generation: u64,
        did: String,
    ) -> Result<crate::washer::WasherConfigReport> {
        let (cloud, device, epoch, revision) = {
            let inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            let device = inner
                .devices
                .iter()
                .find(|d| d.did == did)
                .cloned()
                .ok_or_else(AppError::stale)?;
            crate::washer::query(&device)?;
            (
                inner.cloud.as_ref().ok_or_else(AppError::auth)?.clone(),
                device,
                inner.epoch,
                inner.state_revision,
            )
        };
        let result = crate::washer::load(&cloud, &device).await;
        {
            let inner = self.inner.lock().await;
            inner.check_direct_device_context(&home_id, generation, epoch, &cloud, &device)?;
            if inner.state_revision != revision
                || !inner
                    .devices
                    .iter()
                    .any(|d| d.did == device.did && d.firmware_version == device.firmware_version)
            {
                return Err(AppError::stale());
            }
        }
        let result = self.handle(&cloud, result).await;
        if result.as_ref().is_err_and(|e| e.kind == "authExpired") {
            return result;
        }
        let inner = self.inner.lock().await;
        inner.check_direct_device_context(&home_id, generation, epoch, &cloud, &device)?;
        if inner.state_revision != revision {
            return Err(AppError::stale());
        }
        result
    }
    pub async fn change_home_card(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        intent: String,
        confirm_only: bool,
    ) -> Result<crate::home_cards::HomeCardResult> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        let prepared = Box::pin(self.home_cards.prepare_write(
            &cloud, &home_id, &self.specs, &device, &intent, confirm_only,
        )).await;
        // Even a failed prepare must not expose another account's result.
        {
            let inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            if !inner
                .cloud
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &cloud))
            {
                return Err(AppError::stale());
            }
        }
        let prepared = self.handle(&cloud, prepared).await?;
        let result = if confirm_only {
            self.confirm_property(
                home_id.clone(),
                generation,
                did.clone(),
                prepared.siid,
                prepared.piid,
                prepared.value,
            )
            .await?
        } else {
            self.set_property(
                home_id.clone(),
                generation,
                did.clone(),
                prepared.siid,
                prepared.piid,
                prepared.value,
            )
            .await?
        };
        if ui_control::dispatch_only()&&!confirm_only{return Ok(crate::home_cards::HomeCardResult{verified:false,message:String::new(),card:None,status:None,actual:None});}
        self.home_cards.invalidate(device.control_did()).await;
        let current = Box::pin(self.home_cards.load(
                cloud.clone(),
                &self.specs,
                &self.ui_resources,
                &home_id,
                generation,
                std::slice::from_ref(&device),
            ))
            .await;
        let (card, status) = match self.handle(&cloud, current).await {
            Ok(report) => (
                report.cards.into_iter().find(|card| card.did == did),
                report.statuses.into_iter().find(|status| status.did == did),
            ),
            Err(error) if error.kind == "authExpired" => return Err(error),
            Err(_) => (None, None),
        };
        self.inner.lock().await.check(&home_id, generation)?;
        let actual = if result.verified {
            Some(intent)
        } else {
            card.as_ref()
                .filter(|card| card.kind == "power")
                .and_then(|card| card.selected)
                .map(|selected| if selected { "on" } else { "off" }.into())
        };
        Ok(crate::home_cards::HomeCardResult {
            verified: result.verified,
            message: result.message,
            card,
            status,
            actual,
        })
    }
    async fn read_home_snapshot(
        &self,
        cloud: &Arc<Cloud>,
        home: &Home,
        generation: u64,
        require_shared: bool,
    ) -> Result<HomeSnapshot> {
        let scope = {
            let inner = self.inner.lock().await;
            inner.check(&home.id, generation)?;
            (inner.auth_version, generation)
        };
        let first = Box::pin(cloud.devices(home, require_shared)).await;
        let renewed;
        let (cloud, devices) = if first.as_ref().is_err_and(|e| e.kind == "authExpired") {
            let err = Box::pin(self.handle(cloud, first)).await.err().unwrap_or_else(AppError::stale);
            if err.kind != "staleContext" { return Err(err); }
            renewed = self.directory_successor(cloud, scope).await?;
            let devices = Box::pin(renewed.devices(home, require_shared)).await.map_err(directory_retry_error)?;
            (&renewed, devices)
        } else { (cloud, first?) };
        self.inner.lock().await.check(&home.id, generation)?;
        let (order, order_notice) = if home.is_shared_devices()
            || (home.rooms.is_empty() && devices.iter().all(Device::is_individually_shared))
        {
            (None, None)
        } else {
            match tokio::time::timeout(Duration::from_secs(5), cloud.home_order(home, &devices))
                .await
            {
                Ok(result) => match self.handle(cloud, result).await {
                    Ok(order) => (Some(order), None),
                    Err(error) if error.kind == "authExpired" => return Err(error),
                    Err(error) if error.kind == "unsupported" || crate::cloud_backoff::limited(&error) => (None, None),
                    Err(_) => (
                        None,
                        Some("设备已加载，暂无法同步米家中的排列顺序。".into()),
                    ),
                },
                Err(_) => (None, Some("设备已加载，排列顺序同步超时。".into())),
            }
        };
        Ok(HomeSnapshot {
            home_id: home.id.clone(),
            generation,
            devices,
            order,
            order_notice,
            cloud_pause: cloud.backoff.pause(),
        })
    }
    pub(crate) async fn device(
        &self,
        home_id: &str,
        generation: u64,
        did: &str,
    ) -> Result<(Arc<Cloud>, Device)> {
        if !ui_control::current(){return Err(AppError::new("timeout","",false));}
        let inner = self.inner.lock().await;
        inner.check(home_id, generation)?;
        let device = inner
            .devices
            .iter()
            .find(|d| d.did == did)
            .cloned()
            .ok_or_else(|| AppError::invalid("设备不属于当前家庭。"))?;
        Ok((inner.cloud.clone().unwrap(), device))
    }
    pub async fn speaker_player(
        &self,
        home_id: String,
        generation: u64,
        did: String,
    ) -> Result<crate::speaker::Player> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if !device.online {
            return Err(AppError::new(
                "offline",
                "音箱离线，暂不能读取播放状态。",
                true,
            ));
        }
        let report = tokio::time::timeout(
            Duration::from_secs(10),
            crate::speaker::load(&cloud, &device),
        )
        .await
        .map_err(|_| AppError::new("network", "播放状态读取超时。", true))??;
        self.inner.lock().await.check(&home_id, generation)?;
        Ok(report)
    }
    pub async fn change_speaker(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        change: crate::speaker::Change,
    ) -> Result<()> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if !device.online {
            return Err(AppError::new(
                "offline",
                "音箱离线，恢复在线后可操作。",
                false,
            ));
        }
        if device.shared_read_only {
            return Err(AppError::new(
                "permissionDenied",
                "此共享音箱只有查看权限。",
                false,
            ));
        }
        crate::speaker::command(&change)?;
        let result = tokio::time::timeout(
            Duration::from_secs(10),
            cloud.change_speaker(&device, &change),
        )
        .await
        .map_err(|_| AppError::new("network", "播放器操作待确认。", true))?;
        self.inner.lock().await.check(&home_id, generation)?;
        self.handle(&cloud, result).await
    }
    pub async fn device_panel(
        &self,
        home_id: String,
        generation: u64,
        did: String,
    ) -> Result<DevicePanel> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        let scope = self.account_scope().await?;
        let key = format!("{scope}\n{generation}\n{home_id}\n{did}");
        let flight = {
            let mut flights = self.panel_flights.lock().await;
            flights.entry(key.clone()).or_default().clone()
        };
        let result = flight
            .get_or_init(|| async {
                let work = Box::pin(async {
                    let panel = self.specs.panel(&device).await?;
                    self.read_panel(&cloud, &home_id, generation, panel, true).await
                });
                #[cfg(feature = "desktop")]
                let work = self.observe_failure(&home_id, generation, &did, feedback::Operation::Panel, work);
                work.await
            })
            .await
            .clone();
        let mut flights = self.panel_flights.lock().await;
        if flights
            .get(&key)
            .is_some_and(|current| Arc::ptr_eq(current, &flight))
        {
            flights.remove(&key);
        }
        result
    }
    pub(crate) async fn observed_device_panel(
        &self,home_id:String,generation:u64,did:String,
    )->Result<DevicePanel>{
        let work = Box::pin(self.perform_observed_device_panel(home_id.clone(), generation, did.clone()));
        #[cfg(feature = "desktop")]
        let work = self.observe_failure(&home_id, generation, &did, feedback::Operation::Panel, work);
        work.await
    }
    async fn perform_observed_device_panel(
        &self,home_id:String,generation:u64,did:String,
    )->Result<DevicePanel>{
        let (cloud,device)=self.device(&home_id,generation,&did).await?;
        let panel=self.specs.panel(&device).await?;
        self.read_panel_with_mode(&cloud,&home_id,generation,panel,true,true).await
    }
    pub(crate) async fn read_climate_mode(
        &self, home_id: String, generation: u64, did: String,
    ) -> Result<crate::models::Property> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if device.model != "xiaomi.airc.rr1r00" || !crate::cloud::CompatibleRead::permits_device(&device) {
            return Err(AppError::invalid("此设备没有适用的模式读取方式。"));
        }
        let panel = self.specs.panel(&device).await?;
        let read_version = {
            let inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &panel)?;
            inner.state_revision
        };
        let result = Box::pin(cloud.read_climate_mode_for_display(&home_id, &panel)).await;
        let property = self.handle(&cloud, result).await?;
        let mut inner = self.inner.lock().await;
        inner.check_control(&home_id, generation, &panel)?;
        let key = property_version_key(&panel.did, property.siid, property.piid);
        if inner.property_versions.get(&key).is_some_and(|version| *version > read_version) {
            return Err(AppError::new("stateSuperseded", "", true));
        }
        if let Some(current) = inner.panels.get_mut(&panel.did)
            .filter(|current| current.spec_type == panel.spec_type && current.control_did() == panel.control_did())
            .and_then(|panel| panel.services.iter_mut().flat_map(|s| &mut s.properties)
                .find(|p| p.siid == property.siid && p.piid == property.piid))
        {
            *current = property.clone();
            inner.state_revision += 1;
            let revision = inner.state_revision;
            inner.property_versions.insert(key, revision);
        }
        Ok(property)
    }
    pub async fn device_ui_resources(
        &self,
        home_id: String,
        generation: u64,
        did: String,
    ) -> Result<crate::ui_resources::DeviceUiResources> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        let schema = self.specs.panel(&device).await?;
        let instance = if let Some(typ) = schema
            .spec_type
            .as_deref()
            .filter(|typ| typ.starts_with("urn:miot-spec-v2:device:"))
        {
            (*self.specs.instance(typ).await?).clone()
        } else {
            Value::Null
        };
        let resources = self
            .ui_resources
            .load(cloud.clone(), &device, &schema, instance)
            .await;
        let resources = self.handle(&cloud, resources).await?;
        // Resources contain no state. Even a valid cached model must never
        // reopen an old account/home/device after its independent read finished.
        self.inner
            .lock()
            .await
            .check_panel(&home_id, generation, &schema)?;
        Ok(resources)
    }
    pub async fn device_preview(
        &self,
        home_id: String,
        generation: u64,
        did: String,
    ) -> Result<PanelPreview> {
        let (_, device) = self.device(&home_id, generation, &did).await?;
        {
            let inner = self.inner.lock().await;
            if let Some(panel) = inner
                .panels
                .get(&did)
                .filter(|panel| panel_context_matches(&device, panel))
            {
                if let Some(at) = inner
                    .panel_updated_at
                    .get(&did)
                    .filter(|at| epoch_secs().saturating_sub(**at) <= 300)
                {
                    return Ok(PanelPreview {
                        panel: panel.clone(),
                        cached_at: Some(*at),
                        has_cached_state: true,
                    });
                }
            }
        }
        let panel = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_panel(&home_id, generation, &panel)?;
        Ok(PanelPreview {
            panel,
            cached_at: None,
            has_cached_state: false,
        })
    }
    pub async fn dispenser_selfcheck_records(
        &self,
        home_id: String,
        generation: u64,
        did: String,
    ) -> Result<crate::dispenser_selfcheck_history::Records> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        let owner = self.device_history_owner(&home_id, generation, &device).await?;
        let panel = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_panel(&home_id, generation, &panel)?;
        let result =
            crate::dispenser_selfcheck_history::read(&cloud, &device, &owner, &panel).await;
        let result = self.handle(&cloud, result).await;
        self.inner
            .lock()
            .await
            .check_panel(&home_id, generation, &panel)?;
        result
    }
    pub async fn sensor_history(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        metric: Option<HistoryMetric>,
    ) -> Result<SensorHistory> {
        let work = Box::pin(self.perform_sensor_history(home_id.clone(), generation, did.clone(), metric));
        // Include ownership and Spec lookup in the same history deadline.
        let work = Box::pin(async move {
            tokio::time::timeout(Duration::from_secs(25), work).await
                .map_err(|_| AppError::new("network", "读取历史记录超时，请重试。", true))?
        });
        #[cfg(feature = "desktop")]
        let work = self.observe_failure(&home_id, generation, &did, feedback::Operation::Sensor, work);
        work.await
    }
    async fn perform_sensor_history(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        metric: Option<HistoryMetric>,
    ) -> Result<SensorHistory> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        let owner = self.device_history_owner(&home_id, generation, &device).await?;
        let panel = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_panel(&home_id, generation, &panel)?;
        let result = Box::pin(crate::history::load(&cloud, &device, &owner, &panel, metric)).await;
        let history = self.handle(&cloud, result).await?;
        self.inner
            .lock()
            .await
            .check_panel(&home_id, generation, &panel)?;
        Ok(history)
    }
    pub async fn outlet_energy(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        selection: EnergySelection,
    ) -> Result<EnergyReport> {
        let work = Box::pin(self.perform_outlet_energy(home_id.clone(), generation, did.clone(), selection));
        #[cfg(feature = "desktop")]
        let work = self.observe_failure(&home_id, generation, &did, feedback::Operation::Energy, work);
        work.await
    }
    async fn perform_outlet_energy(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        selection: EnergySelection,
    ) -> Result<EnergyReport> {
        crate::energy::validate(&selection)?;
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        let owner = self.device_history_owner(&home_id, generation, &device).await?;
        let panel = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_panel(&home_id, generation, &panel)?;
        let result = tokio::time::timeout(
            Duration::from_secs(20),
            crate::energy::load(&cloud, &device, &owner, &panel, selection),
        )
        .await
        .map_err(|_| AppError::new("network", "读取用电统计超时，请重试。", true))?;
        let report = self.handle(&cloud, result).await?;
        self.inner
            .lock()
            .await
            .check_panel(&home_id, generation, &panel)?;
        Ok(report)
    }
    async fn device_history_owner(&self, home_id: &str, generation: u64, device: &Device) -> Result<String> {
        let inner = self.inner.lock().await;
        inner.check(home_id, generation)?;
        let home = inner.homes.iter().find(|home| home.id == home_id).ok_or_else(AppError::stale)?;
        let current = inner.devices.iter().find(|current| {
            current.did == device.did && current.control_did() == device.control_did()
                && current.owner_id == device.owner_id
        }).ok_or_else(AppError::stale)?;
        current.history_owner(Some(&home.owner_id)).map(str::to_owned)
            .ok_or_else(|| AppError::new("unavailable", "暂时无法读取设备历史。", false))
    }
    pub async fn change_dispenser(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        change: crate::dispenser_config::Change,
    ) -> Result<ControlResult> {
        let _guard = self.dispenser_write.lock().await;
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if device.model != crate::dispenser::MODEL || device.split_route.is_some() {
            return Err(AppError::invalid("此管线机型号的设置尚未核实。"));
        }
        let schema = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_control(&home_id, generation, &schema)?;
        let mut panel = self
            .read_panel(&cloud, &home_id, generation, schema.clone(), false)
            .await?;
        let plan = crate::dispenser_config::plan(&panel, &change)?;
        if plan.no_op {
            let mut inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &panel)?;
            protect_runtime_panel(&mut inner, &panel);
            return Ok(ControlResult {
                confirmation_policy: None,
                verified: true,
                message: "当前设备设置与目标一致。".into(),
                panel,
            });
        }
        {
            let mut inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &schema)?;
            inner.state_revision += 1;
            let version = inner.state_revision;
            for p in schema
                .services
                .iter()
                .flat_map(|s| &s.properties)
                .filter(|p| p.access.iter().any(|a| a == "read"))
            {
                inner
                    .property_versions
                    .insert(property_version_key(&did, p.siid, p.piid), version);
            }
        }
        match self
            .handle(
                &cloud,
                cloud
                    .write_panel_property(&schema, plan.siid, plan.piid, plan.value)
                    .await,
            )
            .await
        {
            Ok(_) => {}
            Err(e) if write_error_is_uncertain(&e) => {}
            Err(e) => return Err(e),
        }
        for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            match self
                .read_panel(&cloud, &home_id, generation, schema.clone(), false)
                .await
            {
                Ok(p) => panel = p,
                Err(e) if matches!(e.kind.as_str(), "authExpired" | "staleContext") => {
                    return Err(e)
                }
                Err(_) => continue,
            }
            if crate::dispenser_config::target_matches(&panel, &change) {
                let mut inner = self.inner.lock().await;
                inner.check_control(&home_id, generation, &panel)?;
                protect_runtime_panel(&mut inner, &panel);
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: true,
                    message: "设备已实时回读目标设置，请同时核实设备实际反馈。".into(),
                    panel,
                });
            }
        }
        let mut inner = self.inner.lock().await;
        inner.check_control(&home_id, generation, &panel)?;
        protect_runtime_panel(&mut inner, &panel);
        Ok(ControlResult {
            confirmation_policy: None,
            verified: false,
            message: "管线机设置结果待确认，请重新读取；未重复发送。".into(),
            panel,
        })
    }
    async fn load_dispenser_reminders(
        &self,
        cloud: &Arc<Cloud>,
        home: &str,
        generation: u64,
        device: &Device,
        schema: &DevicePanel,
    ) -> Result<crate::dispenser_reminders::Loaded> {
        let (panel, push, scenes) = tokio::join!(
            self.read_panel(cloud, home, generation, schema.clone(), false),
            cloud.dispenser_push_setting(device),
            cloud.dispenser_reminder_scenes(device)
        );
        let panel = match panel {
            Ok(p) => p,
            Err(e) if matches!(e.kind.as_str(), "authExpired" | "staleContext") => return Err(e),
            Err(_) => schema.clone(),
        };
        let push = match self.handle(cloud, push).await {
            Ok(p) => Some(p),
            Err(e) if e.kind == "authExpired" => return Err(e),
            Err(_) => None,
        };
        let scenes = match self.handle(cloud, scenes).await {
            Ok(p) => Some(p),
            Err(e) if e.kind == "authExpired" => return Err(e),
            Err(_) => None,
        };
        let inner = self.inner.lock().await;
        inner.check_panel(home, generation, &panel)?;
        let owner = inner
            .homes
            .iter()
            .any(|h| h.id == home && !h.shared && h.owner_id == cloud.credentials.user_id);
        let report = crate::dispenser_reminders::project(
            device,
            &panel,
            push.as_ref(),
            scenes.as_ref(),
            owner,
        )?;
        Ok(crate::dispenser_reminders::Loaded {
            panel,
            push,
            scenes,
            report,
        })
    }
    pub async fn dispenser_reminders(
        &self,
        home_id: String,
        generation: u64,
        did: String,
    ) -> Result<crate::dispenser_reminders::Report> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        let schema = self.specs.panel(&device).await?;
        Ok(self
            .load_dispenser_reminders(&cloud, &home_id, generation, &device, &schema)
            .await?
            .report)
    }
    async fn commit_dispenser_reminder_scene(
        &self,
        cloud: &Arc<Cloud>,
        home: &str,
        generation: u64,
        device: &Device,
        panel: &DevicePanel,
        mutation: (&Value, bool),
    ) -> Result<bool> {
        let (body, delete) = mutation;
        self.inner
            .lock()
            .await
            .check_control(home, generation, panel)?;
        match self
            .handle(
                cloud,
                cloud.change_timer_scene(device, delete, body.clone()).await,
            )
            .await
        {
            Ok(_) => {}
            Err(e) if write_error_is_uncertain(&e) => {}
            Err(e) => return Err(e),
        }
        for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            self.inner
                .lock()
                .await
                .check_control(home, generation, panel)?;
            match self
                .handle(cloud, cloud.dispenser_reminder_scenes(device).await)
                .await
            {
                Ok(raw) if crate::dispenser_reminders::confirmed(device, &raw, body, delete) => {
                    return Ok(true)
                }
                Err(e) if e.kind == "authExpired" => return Err(e),
                _ => {}
            }
        }
        Ok(false)
    }
    async fn stop_dispenser_reminder(
        &self,
        cloud: &Arc<Cloud>,
        home: &str,
        generation: u64,
        schema: &DevicePanel,
        target: (f64, u32),
        strict: bool,
    ) -> Result<bool> {
        let (interval, union) = target;
        let mut panel = self
            .read_panel(cloud, home, generation, schema.clone(), false)
            .await?;
        let Some((hours, enabled, current)) = crate::dispenser_reminders::active_values(&panel)
        else {
            return Ok(false);
        };
        if current != union {
            return Ok(!strict);
        }
        if !enabled {
            return Ok(true);
        }
        if (hours - interval).abs() > 0.001 {
            return Ok(false);
        }
        self.inner
            .lock()
            .await
            .check_control(home, generation, &panel)?;
        {
            let mut inner = self.inner.lock().await;
            inner.state_revision += 1;
            let version = inner.state_revision;
            for p in schema
                .services
                .iter()
                .flat_map(|s| &s.properties)
                .filter(|p| p.access.iter().any(|a| a == "read"))
            {
                inner
                    .property_versions
                    .insert(property_version_key(&schema.did, p.siid, p.piid), version);
            }
        }
        let inputs = vec![
            crate::dispenser_reminders::interval_value(interval),
            serde_json::json!(false),
            serde_json::json!(union),
        ];
        match self
            .handle(cloud, cloud.panel_action(schema, 2, 4, inputs).await)
            .await
        {
            Ok(_) => {}
            Err(e) if write_error_is_uncertain(&e) => {}
            Err(e) => return Err(e),
        }
        for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            match self
                .read_panel(cloud, home, generation, schema.clone(), false)
                .await
            {
                Ok(p) => panel = p,
                Err(e) if matches!(e.kind.as_str(), "authExpired" | "staleContext") => {
                    return Err(e)
                }
                Err(_) => continue,
            }
            if crate::dispenser_reminders::cleanup_target(&panel, interval, union) {
                let mut inner = self.inner.lock().await;
                inner.check_control(home, generation, &panel)?;
                protect_runtime_panel(&mut inner, &panel);
                return Ok(true);
            }
        }
        let mut inner = self.inner.lock().await;
        inner.check_control(home, generation, &panel)?;
        protect_runtime_panel(&mut inner, &panel);
        Ok(false)
    }
    pub async fn change_dispenser_reminder(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        change: crate::dispenser_reminders::Change,
    ) -> Result<crate::dispenser_reminders::ChangeResult> {
        use crate::dispenser_reminders::{self as reminders, ChangeResult, Plan};
        let _guard = self.dispenser_write.lock().await;
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        let schema = self.specs.panel(&device).await?;
        let loaded = self
            .load_dispenser_reminders(&cloud, &home_id, generation, &device, &schema)
            .await?;
        let owner = {
            let inner = self.inner.lock().await;
            inner.check_panel(&home_id, generation, &schema)?;
            inner
                .homes
                .iter()
                .any(|h| h.id == home_id && !h.shared && h.owner_id == cloud.credentials.user_id)
        };
        let plan = reminders::prepare(
            &device,
            &loaded.panel,
            loaded.push.as_ref(),
            loaded.scenes.as_ref(),
            owner,
            &change,
        )?;
        let mut verified = false;
        let mut message = "提醒设置结果待确认，请重新读取；未重复发送。";
        match &plan {
            Plan::Noop => verified = true,
            Plan::Push {
                field,
                enabled,
                no_op,
            } => {
                if *no_op {
                    verified = true
                } else {
                    self.inner
                        .lock()
                        .await
                        .check_panel(&home_id, generation, &schema)?;
                    match self
                        .handle(
                            &cloud,
                            cloud.change_dispenser_push(&device, *field, *enabled).await,
                        )
                        .await
                    {
                        Ok(_) => {}
                        Err(e) if write_error_is_uncertain(&e) => {}
                        Err(e) => return Err(e),
                    }
                    for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                        self.inner
                            .lock()
                            .await
                            .check_panel(&home_id, generation, &schema)?;
                        match self
                            .handle(&cloud, cloud.dispenser_push_setting(&device).await)
                            .await
                        {
                            Ok(raw)
                                if raw["settings"][field.key()]
                                    == serde_json::json!(if *enabled { "1" } else { "0" }) =>
                            {
                                verified = true;
                                break;
                            }
                            Err(e) if e.kind == "authExpired" => return Err(e),
                            _ => {}
                        }
                    }
                }
            }
            Plan::Cycle { value, no_op } => {
                if *no_op {
                    verified = true
                } else {
                    self.inner
                        .lock()
                        .await
                        .check_control(&home_id, generation, &schema)?;
                    {
                        let mut inner = self.inner.lock().await;
                        inner.state_revision += 1;
                        let version = inner.state_revision;
                        inner
                            .property_versions
                            .insert(property_version_key(&did, 2, 9), version);
                    }
                    match self
                        .handle(
                            &cloud,
                            cloud
                                .write_panel_property(&schema, 2, 9, serde_json::json!(value))
                                .await,
                        )
                        .await
                    {
                        Ok(_) => {}
                        Err(e) if write_error_is_uncertain(&e) => {}
                        Err(e) => return Err(e),
                    }
                    for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                        match self
                            .read_panel(&cloud, &home_id, generation, schema.clone(), false)
                            .await
                        {
                            Ok(p) if reminders::cycle(&p) == Some(*value) => {
                                let mut inner = self.inner.lock().await;
                                inner.check_control(&home_id, generation, &p)?;
                                protect_runtime_panel(&mut inner, &p);
                                verified = true;
                                break;
                            }
                            Err(e) if matches!(e.kind.as_str(), "authExpired" | "staleContext") => {
                                return Err(e)
                            }
                            _ => {}
                        }
                    }
                }
            }
            Plan::StopActive { interval, union } => {
                verified = self
                    .stop_dispenser_reminder(
                        &cloud,
                        &home_id,
                        generation,
                        &schema,
                        (*interval, *union),
                        true,
                    )
                    .await?;
            }
            Plan::Schedule {
                body,
                delete,
                pause,
                cleanup,
                baseline,
            } => {
                let raw = self
                    .handle(&cloud, cloud.dispenser_reminder_scenes(&device).await)
                    .await?;
                if !reminders::unchanged(&device, &raw, baseline, None) {
                    return Err(AppError::new(
                        "reminderConflict",
                        "云提醒已被其他应用改变，未覆盖新的设置，请重新读取。",
                        true,
                    ));
                }
                let paused = if let Some(pause) = pause {
                    self.commit_dispenser_reminder_scene(
                        &cloud,
                        &home_id,
                        generation,
                        &device,
                        &schema,
                        (pause, false),
                    )
                    .await?
                } else {
                    true
                };
                if !paused {
                    message = "旧提醒的暂停状态未确认，未继续修改，请重新读取。"
                } else {
                    let stopped = if let Some((interval, union)) = cleanup {
                        self.stop_dispenser_reminder(
                            &cloud,
                            &home_id,
                            generation,
                            &schema,
                            (*interval, *union),
                            false,
                        )
                        .await?
                    } else {
                        true
                    };
                    if !stopped {
                        message = "旧云提醒已暂停，但设备提醒尚未确认停止，请重新读取。"
                    } else {
                        let raw = self
                            .handle(&cloud, cloud.dispenser_reminder_scenes(&device).await)
                            .await?;
                        if reminders::unchanged(&device, &raw, baseline, pause.as_ref()) {
                            verified = self
                                .commit_dispenser_reminder_scene(
                                    &cloud,
                                    &home_id,
                                    generation,
                                    &device,
                                    &schema,
                                    (body, *delete),
                                )
                                .await?
                        } else {
                            message = "云提醒已被其他应用改变，未覆盖新的设置，请重新读取。"
                        }
                    }
                }
            }
        }
        let final_read = self
            .load_dispenser_reminders(&cloud, &home_id, generation, &device, &schema)
            .await?;
        if verified {
            verified = match &plan {
                Plan::Noop => {
                    matches!(&change, reminders::Change::Toggle { key, enabled, .. } if final_read.report.reminders.iter().any(|r| &r.key == key && &r.enabled == enabled))
                }
                Plan::Push { field, enabled, .. } => {
                    let s = match field {
                        reminders::PushField::CleanFinish => &final_read.report.clean_finish,
                        reminders::PushField::LackWater => &final_read.report.lack_water,
                    };
                    s.source == "cloud" && s.value == Some(*enabled)
                }
                Plan::Cycle { value, .. } => final_read.report.cycle == Some(*value),
                Plan::Schedule { body, delete, .. } => final_read
                    .scenes
                    .as_ref()
                    .is_some_and(|s| reminders::confirmed(&device, s, body, *delete)),
                Plan::StopActive { interval, union } => {
                    reminders::cleanup_target(&final_read.panel, *interval, *union)
                }
            }
        }
        self.inner
            .lock()
            .await
            .check_panel(&home_id, generation, &schema)?;
        Ok(ChangeResult {
            verified,
            message: if verified {
                "提醒设置已回读确认；到点执行与手机通知仍需实际反馈验证。"
            } else {
                message
            }
            .into(),
            report: Some(final_read.report),
        })
    }
    pub async fn dispenser_selfcheck(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        change: crate::dispenser_selfcheck::Change,
        confirm_only: bool,
    ) -> Result<ControlResult> {
        use crate::dispenser_selfcheck as check;
        let _guard = self.dispenser_write.lock().await;
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if device.model != crate::dispenser::MODEL || device.split_route.is_some() {
            return Err(AppError::invalid("此设备的自检动作尚未核实。"));
        }
        let schema = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_control(&home_id, generation, &schema)?;
        let mut panel = self
            .read_panel(&cloud, &home_id, generation, schema.clone(), false)
            .await?;
        let key = format!(
            "{}\n{}\n{}\n{}",
            cloud.credentials.user_id, cloud.credentials.region, home_id, did
        );
        let existing = self
            .dispenser_selfcheck_pending
            .lock()
            .await
            .get(&key)
            .cloned();
        if let Some(pending) = existing {
            if pending != change {
                return Err(AppError::new("busy", "另一项自检操作尚未确认。", false));
            }
            if check::target_matches(&panel, pending.operation) {
                self.dispenser_selfcheck_pending.lock().await.remove(&key);
                self.dispenser_selfcheck_completed
                    .lock()
                    .await
                    .insert(key.clone(), pending);
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: true,
                    message: "自检阶段已回读，请结合设备实际反馈确认。".into(),
                    panel,
                });
            }
            return Ok(ControlResult {
                confirmation_policy: None,
                verified: false,
                message: "上次自检操作尚未回读确认，正在查询，不会重复发送。".into(),
                panel,
            });
        }
        if confirm_only {
            let completed = self
                .dispenser_selfcheck_completed
                .lock()
                .await
                .get(&key)
                .cloned();
            if completed.as_ref() == Some(&change) {
                let verified = check::target_matches(&panel, change.operation);
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified,
                    message: if verified {
                        "自检阶段已回读，请结合设备实际反馈确认。"
                    } else {
                        "设备状态已变化，无法再次确认原阶段。"
                    }
                    .into(),
                    panel,
                });
            }
            return Err(AppError::invalid("没有待确认的自检操作。"));
        }
        let (aiid, inputs) = check::action(&panel, &change)?;
        {
            let mut inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &schema)?;
            inner.state_revision += 1;
            let version = inner.state_revision;
            for p in schema
                .services
                .iter()
                .flat_map(|s| &s.properties)
                .filter(|p| p.access.iter().any(|a| a == "read"))
            {
                inner
                    .property_versions
                    .insert(property_version_key(&did, p.siid, p.piid), version);
            }
        }
        self.dispenser_selfcheck_completed.lock().await.remove(&key);
        self.dispenser_selfcheck_pending
            .lock()
            .await
            .insert(key.clone(), change.clone());
        match self
            .handle(&cloud, cloud.panel_action(&schema, 7, aiid, inputs).await)
            .await
        {
            Ok(_) => {}
            Err(e) if write_error_is_uncertain(&e) => {}
            Err(e) => {
                self.dispenser_selfcheck_pending.lock().await.remove(&key);
                self.dispenser_selfcheck_completed
                    .lock()
                    .await
                    .insert(key.clone(), change.clone());
                return Err(e);
            }
        }
        for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            match self
                .read_panel(&cloud, &home_id, generation, schema.clone(), false)
                .await
            {
                Ok(p) => panel = p,
                Err(e) if matches!(e.kind.as_str(), "authExpired" | "staleContext") => {
                    return Err(e)
                }
                Err(_) => continue,
            }
            if check::target_matches(&panel, change.operation) {
                let mut inner = self.inner.lock().await;
                inner.check_control(&home_id, generation, &panel)?;
                protect_runtime_panel(&mut inner, &panel);
                drop(inner);
                self.dispenser_selfcheck_pending.lock().await.remove(&key);
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: true,
                    message: "自检阶段已回读，请结合设备实际反馈确认。".into(),
                    panel,
                });
            }
        }
        let mut inner = self.inner.lock().await;
        inner.check_control(&home_id, generation, &panel)?;
        protect_runtime_panel(&mut inner, &panel);
        Ok(ControlResult {
            confirmation_policy: None,
            verified: false,
            message: "自检操作尚未回读确认，只会继续查询，不会重复发送。".into(),
            panel,
        })
    }
    pub async fn dispenser_sterilization(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        change: crate::dispenser_sterilization::Change,
    ) -> Result<ControlResult> {
        let _guard = self.dispenser_write.lock().await;
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if device.model != crate::dispenser::MODEL || device.split_route.is_some() {
            return Err(AppError::invalid("此型号的杀菌动作尚未核实。"));
        }
        let schema = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_control(&home_id, generation, &schema)?;
        let mut panel = self
            .read_panel(&cloud, &home_id, generation, schema.clone(), false)
            .await?;
        let aiid = crate::dispenser_sterilization::action(&panel, &change)?;
        {
            let mut inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &schema)?;
            inner.state_revision += 1;
            let version = inner.state_revision;
            for p in schema
                .services
                .iter()
                .flat_map(|s| &s.properties)
                .filter(|p| p.access.iter().any(|a| a == "read"))
            {
                inner
                    .property_versions
                    .insert(property_version_key(&did, p.siid, p.piid), version);
            }
        }
        // Vendor start/stop have no inputs. Send once, including when an
        // acknowledgement is lost; only direct status reads establish outcome.
        match self
            .handle(&cloud, cloud.panel_action(&schema, 2, aiid, vec![]).await)
            .await
        {
            Ok(_) => {}
            Err(e) if write_error_is_uncertain(&e) => {}
            Err(e) => return Err(e),
        }
        for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            match self
                .read_panel(&cloud, &home_id, generation, schema.clone(), false)
                .await
            {
                Ok(p) => panel = p,
                Err(e) if matches!(e.kind.as_str(), "authExpired" | "staleContext") => {
                    return Err(e)
                }
                Err(_) => continue,
            }
            if crate::dispenser_sterilization::target_matches(&panel, change.operation) {
                let mut inner = self.inner.lock().await;
                inner.check_control(&home_id, generation, &panel)?;
                protect_runtime_panel(&mut inner, &panel);
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: true,
                    message: "设备状态已实时回读，请以设备提示和实际反馈为准。".into(),
                    panel,
                });
            }
        }
        let mut inner = self.inner.lock().await;
        inner.check_control(&home_id, generation, &panel)?;
        protect_runtime_panel(&mut inner, &panel);
        Ok(ControlResult {
            confirmation_policy: None,
            verified: false,
            message: "杀菌动作结果待确认，请重新读取；未重复发送。".into(),
            panel,
        })
    }
    pub async fn change_fridge(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        change: crate::fridge::Change,
    ) -> Result<ControlResult> {
        let _guard = self.fridge_write.lock().await;
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if device.model != crate::fridge::MODEL || device.split_route.is_some() {
            return Err(AppError::invalid("此冰箱型号的控制绑定尚未确认。"));
        }
        let schema = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_control(&home_id, generation, &schema)?;
        let mut panel = self
            .read_panel(&cloud, &home_id, generation, schema.clone(), false)
            .await?;
        let property = crate::fridge::validate(&panel, &change)?;
        let (siid, piid) = (property.siid, property.piid);
        if crate::fridge::target_matches(&panel, &change) && !ui_control::dispatch_only() {
            return Ok(ControlResult {
                confirmation_policy: None,
                verified: true,
                message: "当前设备设置与目标一致。".into(),
                panel,
            });
        }
        {
            let mut inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &schema)?;
            inner.state_revision += 1;
            let revision = inner.state_revision;
            for (siid, piid) in crate::fridge::version_keys(&schema) {
                inner
                    .property_versions
                    .insert(property_version_key(&did, siid, piid), revision);
            }
        }
        match self
            .handle(
                &cloud,
                cloud
                    .write(
                        schema.control_did(),
                        siid,
                        piid,
                        crate::fridge::value(&change),
                    )
                    .await,
            )
            .await
        {
            Ok(_) => {}
            Err(e) if write_error_is_uncertain(&e) => {}
            Err(e) => return Err(e),
        }
        for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            match self
                .read_panel(&cloud, &home_id, generation, schema.clone(), false)
                .await
            {
                Ok(p) => panel = p,
                Err(e) if matches!(e.kind.as_str(), "authExpired" | "staleContext") => {
                    return Err(e)
                }
                Err(_) => continue,
            }
            if crate::fridge::target_matches(&panel, &change) && !ui_control::dispatch_only() {
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: true,
                    message: "目标设置已由设备实时回读确认，请同时核实设备实际反馈。".into(),
                    panel,
                });
            }
        }
        Ok(ControlResult {
            confirmation_policy: None,
            verified: false,
            message: "冰箱设置结果尚未确认，请重新读取；未重复发送。".into(),
            panel,
        })
    }
    pub async fn airer_lift(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        change: crate::airer::LiftChange,
    ) -> Result<ControlResult> {
        let _guard = self.airer_write.lock().await;
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if device.model != crate::airer::MODEL || device.split_route.is_some() {
            return Err(AppError::invalid("此晾衣机型号的升降尚未确认。"));
        }
        let schema = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_control(&home_id, generation, &schema)?;
        let mut panel = self
            .read_panel(&cloud, &home_id, generation, schema.clone(), false)
            .await?;
        let plan = crate::airer::lift(&panel, &change)?;
        if plan.no_op {
            let verified = crate::airer::lift_confirmed(&panel, change.intent);
            return Ok(ControlResult {
                confirmation_policy: None,
                verified,
                message: if verified {
                    plan.message.into()
                } else {
                    "当前位置与升降状态不一致，请重新读取。".into()
                },
                panel,
            });
        }
        {
            let mut inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &schema)?;
            inner.state_revision += 1;
            let revision = inner.state_revision;
            for (siid, piid) in [(2, 4), (4, 11), (4, 12)] {
                inner
                    .property_versions
                    .insert(property_version_key(&did, siid, piid), revision);
            }
        }
        match self
            .handle(
                &cloud,
                cloud.write(schema.control_did(), 2, 2, plan.value).await,
            )
            .await
        {
            Ok(_) => {}
            Err(e) if write_error_is_uncertain(&e) => {}
            Err(e) => return Err(e),
        }
        for delay in crate::state::ui_control::delays(&[350, 800, 1500, 2500]) {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            match self
                .read_panel(&cloud, &home_id, generation, schema.clone(), false)
                .await
            {
                Ok(p) => panel = p,
                Err(e) if matches!(e.kind.as_str(), "authExpired" | "staleContext") => {
                    return Err(e)
                }
                Err(_) => continue,
            }
            if crate::airer::lift_confirmed(&panel, change.intent) {
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: true,
                    message: "升降状态已由设备实时回读确认。".into(),
                    panel,
                });
            }
        }
        Ok(ControlResult {
            confirmation_policy: None,
            verified: false,
            message: "升降结果尚未确认，请重新读取；未重复发送。".into(),
            panel,
        })
    }
    pub async fn save_airer_night(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        change: crate::airer::NightChange,
    ) -> Result<ControlResult> {
        let _guard = self.airer_write.lock().await;
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if device.model != crate::airer::MODEL || device.split_route.is_some() {
            return Err(AppError::invalid("此晾衣机型号的夜灯设置尚未确认。"));
        }
        let schema = self.specs.panel(&device).await?;
        self.inner
            .lock()
            .await
            .check_control(&home_id, generation, &schema)?;
        let mut panel = self
            .read_panel(&cloud, &home_id, generation, schema.clone(), false)
            .await?;
        let params = crate::airer::night_params(&panel, &change)?;
        if crate::airer::night(&panel).as_ref() == Some(&change.target) && !ui_control::dispatch_only() {
            return Ok(ControlResult {
                confirmation_policy: None,
                verified: true,
                message: "当前夜灯设置与目标一致。".into(),
                panel,
            });
        }
        {
            let mut inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &schema)?;
            inner.state_revision += 1;
            let revision = inner.state_revision;
            for piid in 1..=6 {
                inner
                    .property_versions
                    .insert(property_version_key(&did, 4, piid), revision);
            }
        }
        self.home_cards.invalidate(device.control_did()).await;
        let sent = self
            .handle(&cloud, cloud.write_airer_night(&device, params).await)
            .await;
        if let Err(e) = sent {
            if !write_error_is_uncertain(&e) && e.kind != "partialWrite" {
                return Err(e);
            }
        }
        for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            match self
                .read_panel(&cloud, &home_id, generation, schema.clone(), false)
                .await
            {
                Ok(p) => panel = p,
                Err(e) if matches!(e.kind.as_str(), "authExpired" | "staleContext") => {
                    return Err(e)
                }
                Err(_) => continue,
            }
            if crate::airer::night(&panel).as_ref() == Some(&change.target) && !ui_control::dispatch_only() {
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: true,
                    message: "六项夜灯设置均已由设备回读确认。".into(),
                    panel,
                });
            }
        }
        Ok(ControlResult {
            confirmation_policy: None,
            verified: false,
            message: "夜灯设置尚未全部确认，请重新读取；未重复发送。".into(),
            panel,
        })
    }
    async fn read_panel(
        &self,
        cloud: &Arc<Cloud>,
        home_id: &str,
        generation: u64,
        panel: DevicePanel,
        display_records: bool,
    ) -> Result<DevicePanel> {
        Box::pin(self.read_panel_with_mode(cloud, home_id, generation, panel, display_records, false)).await
    }
    async fn read_panel_with_mode(
        &self,cloud:&Arc<Cloud>,home_id:&str,generation:u64,panel:DevicePanel,
        display_records:bool,observed:bool,
    )->Result<DevicePanel>{
        #[cfg(feature = "desktop")]
        let did=panel.did.clone();
        let work = Box::pin(self.perform_read_panel_with_mode(cloud, home_id, generation, panel, display_records, observed));
        #[cfg(feature = "desktop")]
        let work = Box::pin(feedback::track_panel_reads(self,home_id,generation,&did,work));
        work.await
    }
    async fn perform_read_panel_with_mode(
        &self,cloud:&Arc<Cloud>,home_id:&str,generation:u64,mut panel:DevicePanel,
        display_records:bool,observed:bool,
    )->Result<DevicePanel>{
        let (read_version, allow_compatible, passive, login) = {
            let inner = self.inner.lock().await;
            inner.check_panel(home_id, generation, &panel)?;
            let allow = inner.devices.iter().find(|device| device.did == panel.did)
                .is_some_and(crate::cloud::CompatibleRead::permits_device);
            let passive = if display_records && inner.homes.iter().any(|h| h.id == home_id && !h.shared
                && !h.is_shared_devices() && h.owner_id == cloud.credentials.user_id) {
                inner.devices.iter().find(|d| d.did == panel.did)
                    .map(|d| crate::cloud::passive_sensor_params(&panel,d,&cloud.credentials.user_id))
                    .unwrap_or_default()
            } else { vec![] };
            (inner.state_revision, allow, passive, inner.auth_version)
        };
        // The observed route can reuse a cached row. It cannot confirm a write.
        let scope = ui_control::scope_key(cloud, login, home_id, panel.control_did());
        let mut pending = if !observed && passive.is_empty() {
            self.ui_controls.snapshot(&scope).await
        } else { vec![] };
        let fridge_params = display_records
            .then(|| crate::fridge::detail_read_params(&panel))
            .flatten();
        let fridge_detail = fridge_params.is_some();
        let rows = if !passive.is_empty() {
            let result = Box::pin(cloud.read_cached(passive.clone())).await;
            let records = crate::cloud::passive_records(&panel, &passive, &self.handle(cloud,result).await?);
            spec::apply_reads(&mut panel, &[]);
            spec::apply_reported(&mut panel, &records, epoch_secs());
            Vec::new()
        } else if let Some(params) = fridge_params {
            let result = if observed {
                cloud.read_observed(home_id, params).await
            } else {
                cloud.read(params).await
            };
            let rows = self.handle(cloud, result).await?;
            spec::apply_reads(&mut panel, &rows);
            rows
        } else if !spec::read_params(&panel).is_empty() {
            let result = if display_records {
                Box::pin(cloud.read_display_panel(&panel, home_id, observed, allow_compatible)).await
            } else {
                Box::pin(cloud.read_panel_properties(&panel)).await
            };
            let rows=self.handle(cloud,result).await?;
            spec::apply_reads(&mut panel, &rows);
            rows
        } else { Vec::new() };
        // Match before applying optional cloud reports or merging any prior panel.
        pending.retain(|t| property_matches(&panel, t.siid, t.piid, &t.value)
            && rows.iter().filter(|r| id(&r["did"]) == panel.control_did()
                && r["siid"] == t.siid && r["piid"] == t.piid).count() == 1);
        // Fridge detail uses live values. Missing readings remain unavailable.
        if display_records && !fridge_detail && passive.is_empty() {
            let owned_sensor = {
                let inner = self.inner.lock().await;
                inner.check_panel(home_id, generation, &panel)?;
                if inner.homes.iter().any(|h| h.id == home_id && !h.shared
                    && !h.is_shared_devices() && h.owner_id == cloud.credentials.user_id)
                {
                    inner.devices.iter().find(|d| d.did == panel.did)
                        .map(|d| crate::cloud::owned_sensor_cache_params(&panel, d, &cloud.credentials.user_id))
                        .unwrap_or_default()
                } else {
                    Vec::new()
                }
            };
            let mut missing = crate::cloud::display_cache_params(&panel);
            let mut validated_params = owned_sensor;
            for row in &validated_params {
                let exists = missing.iter().any(|item| {
                    id(&item["did"]) == id(&row["did"])
                        && item["siid"] == row["siid"]
                        && item["piid"] == row["piid"]
                });
                if !exists {
                    missing.push(row.clone());
                }
            }
            let purifier = crate::purifier::is_water_purifier(&panel);
            if purifier {
                let fields = crate::purifier::display_fields(&panel);
                missing.retain(|row| {
                    let siid = row["siid"].as_u64().unwrap_or_default() as u32;
                    let piid = row["piid"].as_u64().unwrap_or_default() as u32;
                    fields.contains(&(siid, piid))
                });
                validated_params.retain(|row| {
                    let siid = row["siid"].as_u64().unwrap_or_default() as u32;
                    let piid = row["piid"].as_u64().unwrap_or_default() as u32;
                    fields.contains(&(siid, piid))
                });
            }
            if !missing.is_empty() {
                let timeout = if purifier { Duration::from_millis(1500) } else { Duration::from_secs(5) };
                if let Ok(result) = tokio::time::timeout(timeout, cloud.read_cached(missing)).await
                {
                    match self.handle(cloud, result).await {
                        Ok(rows) => {
                            if validated_params.is_empty() {
                                spec::apply_reported(&mut panel, &rows, epoch_secs());
                            } else {
                                let validated = crate::cloud::passive_records(&panel, &validated_params, &rows);
                                let general: Vec<_> = rows.into_iter().filter(|row| {
                                    !validated_params.iter().any(|s| {
                                        id(&s["did"]) == id(&row["did"]) && s["siid"] == row["siid"] && s["piid"] == row["piid"]
                                    })
                                }).collect();
                                spec::apply_reported(&mut panel, &general, epoch_secs());
                                spec::apply_reported(&mut panel, &validated, epoch_secs());
                            }
                        }
                        Err(error) if error.kind == "authExpired" => return Err(error),
                        Err(_) => {} // Optional records cannot hide a direct read result.
                    }
                }
            }
        }
        let mut inner = self.inner.lock().await;
        inner.check_panel(home_id, generation, &panel)?;
        #[cfg(feature = "desktop")]
        feedback::capture_reads(&mut inner, &panel, &rows, None, read_version);
        if let Some(current) = inner.panels.get(&panel.did) {
            merge_newer_properties(&mut panel, current, read_version, &inner.property_versions);
        }
        crate::washer_runtime::refresh(&mut panel);
        crate::purifier::refresh(&mut panel);
        crate::dispenser_config::refresh(&mut panel);
        inner.panels.insert(panel.did.clone(), panel.clone());
        inner
            .panel_updated_at
            .insert(panel.did.clone(), epoch_secs());
        drop(inner);
        self.ui_controls.retire(&scope, &pending).await;
        Ok(panel)
    }
    pub async fn set_property(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        siid: u32,
        piid: u32,
        value: Value,
    ) -> Result<ControlResult> {
        let scope = self.account_scope().await?;
        let (_, device) = self.device(&home_id, generation, &did).await?;
        let key =
            crate::mcp_core::catalog::endpoint(&scope, &home_id, device.control_did(), siid, piid);
        let ticket = if let Ok(active) = crate::mcp_core::intent::ACTIVE.try_with(Clone::clone) {
            if !crate::mcp_core::intent::active_current() {
                return Err(AppError::stale());
            }
            self.property_intents
                .bind(active.ticket.version, [key.clone()])
        } else {
            self.property_intents.claim([key.clone()])
        };
        let result = Box::pin(self.set_property_ticket(
            home_id.clone(), generation, did.clone(), siid, piid, value, ticket, key,
        )).await;
        if let Ok((_, device)) = self.device(&home_id, generation, &did).await {
            self.home_cards.invalidate(device.control_did()).await;
        }
        let _ = self.card_changes.send((home_id, did));
        result
    }
    pub(crate) async fn set_property_ticket(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        siid: u32,
        piid: u32,
        value: Value,
        ticket: crate::mcp_core::intent::Ticket,
        intent_key: String,
    ) -> Result<ControlResult> {
        let work = Box::pin(self.perform_set_property_ticket(home_id.clone(), generation, did.clone(), siid, piid, value, ticket, intent_key));
        #[cfg(feature = "desktop")]
        let work = self.observe_failure(&home_id, generation, &did, feedback::Operation::Property(siid, piid), work);
        work.await
    }
    async fn perform_set_property_ticket(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        siid: u32,
        piid: u32,
        value: Value,
        ticket: crate::mcp_core::intent::Ticket,
        intent_key: String,
    ) -> Result<ControlResult> {
        // Homepage shortcuts and the open panel share the same native queue.
        // Different properties remain independent; stale generations are
        // rechecked after waiting and before any cloud write.
        let write_key = intent_key.clone();
        let write_lock = {
            let mut locks = self.property_writes.lock().await;
            if locks.len() >= 512 {
                locks.retain(|_, lock| Arc::strong_count(lock) > 1);
            }
            locks.entry(write_key).or_default().clone()
        };
        let _write_guard = write_lock.lock().await;
        if !self.property_intents.current(&ticket, &intent_key) {
            return Err(AppError::new(
                "superseded",
                "此控制已被更新的意图替代。",
                false,
            ));
        }
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if device.model == crate::purifier::MODEL && siid == 7 && piid == 1 {
            return Err(AppError::invalid(
                "请使用杯量编辑页保存，以检查当前状态和其他客户端的修改。",
            ));
        }
        if device.model == crate::dispenser::MODEL
            && [
                (2, 7),
                (2, 6),
                (3, 1),
                (4, 1),
                (5, 1),
                (2, 9),
                (2, 10),
                (2, 11),
                (2, 12),
            ]
            .contains(&(siid, piid))
        {
            return Err(AppError::invalid(
                "请使用管线机专用设置，以核对设备上的模式和当前设置。",
            ));
        }
        let _dispenser_guard = if device.model == crate::dispenser::MODEL {
            Some(self.dispenser_write.lock().await)
        } else {
            None
        };
        if device.model == crate::fridge::MODEL {
            let p = self.specs.panel(&device).await?;
            if [
                crate::fridge::Field::Mode,
                crate::fridge::Field::Refrigerating,
                crate::fridge::Field::Freezing,
                crate::fridge::Field::Maternal,
            ]
            .into_iter()
            .filter_map(|f| crate::fridge::binding(&p, f))
            .any(|q| q.siid == siid && q.piid == piid)
            {
                return Err(AppError::invalid(
                    "请使用冰箱专用模式或调温控件，以核对当前状态并同步联动属性。",
                ));
            }
        }
        let _fridge_guard = if device.model == crate::fridge::MODEL {
            Some(self.fridge_write.lock().await)
        } else {
            None
        };
        if device.model == crate::airer::MODEL
            && ((siid == 2 && [2, 6].contains(&piid))
                || (siid == 4 && (1..=6).contains(&piid)))
        {
            return Err(AppError::invalid("请使用晾衣机专用升降或夜灯编辑页操作。"));
        }
        let _airer_guard = if device.model == crate::airer::MODEL {
            Some(self.airer_write.lock().await)
        } else {
            None
        };
        if device.model == crate::purifier::MODEL && siid == 6 && piid == 1 {
            return Err(AppError::invalid(
                "请使用勿扰模式页设置，以同步云端定时与设备属性。",
            ));
        }
        if !device.online {
            return Err(AppError::new("offline", "设备离线，暂不能控制。", false));
        }
        if device.shared_read_only {
            return Err(AppError::new(
                "permissionDenied",
                "此共享设备只有查看权限。",
                false,
            ));
        }
        // Ordinary reversible properties validate against the descriptor.
        // Model-specific dependencies below also require a fresh panel read.
        let _washer_guard = if crate::washer::supports_metadata(&device) {
            Some(self.washer_program_write.lock().await)
        } else {
            None
        };
        let purifier_setting =
            device.model == crate::purifier::MODEL && crate::purifier::is_setting(siid, piid);
        let _purifier_guard = if purifier_setting {
            Some(self.purifier_write.lock().await)
        } else {
            None
        };
        let schema = self.specs.panel(&device).await?;
        let mut owners = schema.services.iter().filter(|s| s.siid == siid);
        let owner = owners.next().ok_or_else(|| AppError::invalid("MIoT描述中不存在此服务。"))?;
        let mut candidates = owner.properties.iter().filter(|p| p.piid == piid);
        let property = candidates.next().ok_or_else(|| AppError::invalid("MIoT描述中不存在此属性。"))?;
        if siid == 0 || piid == 0 || property.siid != siid || owners.next().is_some() || candidates.next().is_some() {
            return Err(AppError::invalid("设备属性标识不唯一。"));
        }
        if !crate::capabilities::property_write_allowed(&schema, siid, piid) {
            return Err(AppError::new(
                "permissionDenied",
                "此类设备在桌面仅支持读取状态。",
                false,
            ));
        }
        if !property.access.iter().any(|a| a == "write") {
            return Err(AppError::new(
                "permissionDenied",
                "此MIoT属性不允许写入。",
                false,
            ));
        }
        if let Some(reason) = &property.unsupported_reason {
            return Err(AppError::new("unsupported", reason.clone(), false));
        }
        spec::validate_value(property, &value)?;
        if crate::capabilities::category(schema.spec_type.as_deref()).as_deref()==Some("kettle") {
            let operation = crate::kettle::Operation::Set { siid, piid, turn_on: value == true };
            Box::pin(crate::kettle::preflight(&cloud,&schema,operation)).await?;
            self.inner.lock().await.check_control(&home_id,generation,&schema)?;
        }
        // The companion relay is never a substitute for the AC power reading.
        let heater = device.model=="xiaomi.airc.h09r00" && (siid,piid)==(2,9);
        let companion = device.model=="lumi.acpartner.v2" && (siid,piid)!=(2,1);
        if heater || companion {
            let targets=ui_control::targets().await;
            let requirements=if heater {vec![(1,serde_json::json!(true)),(2,serde_json::json!(5))]}
                else {vec![(1,serde_json::json!(true))]};
            for (id,expected) in requirements {
                let valid=if let Some(t)=targets.iter().find(|t|t.siid==2 && t.piid==id) {
                    t.value==expected
                } else {
                    let rows=Box::pin(cloud.read_panel_property(&schema,2,id)).await?;
                    rows.len()==1 && crate::models::id(&rows[0]["did"])==schema.control_did()
                        && rows[0]["siid"]==2 && rows[0]["piid"]==id && rows[0]["code"]==0
                        && rows[0]["value"]==expected
                };
                if !valid {return Err(AppError::new("unavailable","",false));}
            }
        }
        if crate::bed::bed(&schema) {
            Box::pin(crate::bed::preflight(&cloud, &schema)).await?;
        }
        if crate::bathroom::property_requires_seat(&schema, property, &value) {
            let seat = crate::bathroom::seating_property(&schema)
                .ok_or_else(|| AppError::new("unavailable", "设备尚未确认着座。", true))?;
            let (seat_siid, seat_piid) = (seat.siid, seat.piid);
            let values = Box::pin(cloud.read_panel_property(&schema, seat_siid, seat_piid)).await?;
            let mut actual = schema.clone();
            spec::apply_property_read(&mut actual, &values, seat_siid, seat_piid);
            crate::bathroom::require_seated(&actual)?;
        }
        if crate::bathroom::flush_property(&schema, property) {
            if let Some(status) = crate::bathroom::flush_status(&schema) {
                let (status_siid, status_piid) = (status.siid, status.piid);
                let values = Box::pin(cloud.read_panel_property(&schema, status_siid, status_piid)).await?;
                let mut actual = schema.clone();
                spec::apply_property_read(&mut actual, &values, status_siid, status_piid);
                crate::bathroom::require_flush_ready(&actual)?;
            }
        }
        let capabilities = crate::capabilities::resolve_device_capabilities(&schema);
        if capabilities.category.as_deref() == Some("electric-blanket")
            && schema.services.iter().any(|s| s.siid == siid && s.name == "electric-blanket")
            && matches!(property.name.as_str(), "on" | "target-temperature" | "left-temperature" | "right-temperature")
            && !(property.name == "on" && value.as_bool() == Some(false))
        {
            if let Some(remote) = schema.services.iter().filter(|s| s.name == "recommended-standard")
                .flat_map(|s| &s.properties)
                .find(|p| p.name == "remote-controllable" && p.format == "bool" && p.access.iter().any(|v| v == "read"))
            {
                let values = Box::pin(cloud.read_panel_property(&schema, remote.siid, remote.piid)).await?;
                let mut actual = schema.clone();
                spec::apply_property_read(&mut actual, &values, remote.siid, remote.piid);
                if !property_matches(&actual, remote.siid, remote.piid, &Value::Bool(true)) {
                    return Err(AppError::new("permissionDenied", "", false));
                }
            }
        }
        if capabilities.category.as_deref() == Some("airer") && property.name == "target-position"
            || crate::airer::uses_extension_position(&device.model) && (siid, piid) == (4, 9)
        {
            let rail = crate::airer::position_rail(&schema, property)?;
            let mut actual = schema.clone();
            let values = Box::pin(cloud.read_panel_properties(&actual)).await?;
            spec::apply_reads(&mut actual, &values);
            self.inner.lock().await.check_control(&home_id, generation, &actual)?;
            crate::airer::check_standard_motor_state(&actual, rail)?;
            crate::airer::check_position_limits(&actual, &value)?;
        } else if capabilities.category.as_deref() == Some("airer") && property.name == "motor-control" {
            let intent=crate::airer::standard_motor_intent(&schema,siid,piid,&value)?;
            if intent!=crate::airer::Intent::Pause {
                let mut actual=schema.clone();
                let values=Box::pin(cloud.read_panel_properties(&actual)).await?;
                spec::apply_reads(&mut actual,&values);
                self.inner.lock().await.check_control(&home_id,generation,&actual)?;
                crate::airer::check_standard_motor_state(&actual,siid)?;
            }
        } else if capabilities
            .properties
            .iter()
            .any(|p| p.siid == siid && p.piid == piid && p.kind == "command")
        {
            let mut actual = schema.clone();
            let values = cloud.read_panel_properties(&actual).await?;
            spec::apply_reads(&mut actual, &values);
            self.inner.lock().await.check(&home_id, generation)?;
            if crate::capabilities::motion_feedback(&actual, siid)
                .is_none_or(|p| p.code != Some(0) || p.value.is_none())
            {
                return Err(AppError::new(
                    "stateUnavailable",
                    "运动状态尚未读取，暂不能控制。",
                    true,
                ));
            }
        }
        if property.name == "on" && crate::switch_mode::property(&schema, siid).is_some() {
            // Fresh mode preflight also protects direct commands and non-panel
            // callers. Cached/last-reported mode never authorizes a write.
            let mode = crate::switch_mode::property(&schema, siid).unwrap();
            let guards=crate::switch_mode::giot_fields(&schema).map(Vec::from).unwrap_or_else(||vec![mode]);
            let rows=Box::pin(cloud.read(guards.iter().map(|p|
                serde_json::json!({"did":schema.control_did(),"siid":p.siid,"piid":p.piid})).collect())).await?;
            if guards.iter().any(|p|rows.iter().filter(|row|id(&row["did"])==schema.control_did()
                && row["siid"]==p.siid && row["piid"]==p.piid).count()!=1){
                return Err(AppError::new("switchModeUnavailable","",true));
            }
            let mut current = schema.clone();
            spec::apply_reads(&mut current, &rows);
            crate::switch_mode::validate(&current, siid)?;
        }
        if purifier_setting {
            if (siid, piid) == (2, 7)
                && crate::purifier::flushing_supported(&device) != Some(true)
            {
                return Err(AppError::new(
                    "unsupported",
                    "当前设备版本未确认支持滤芯冲洗设置。",
                    false,
                ));
            }
            let current = self
                .read_panel(&cloud, &home_id, generation, schema.clone(), false)
                .await?;
            crate::purifier::validate_setting(&current, siid, piid, &value)?;
            self.inner
                .lock()
                .await
                .check_control(&home_id, generation, &schema)?;
            if property_matches(&current, siid, piid, &value) && !ui_control::dispatch_only() {
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: true,
                    message: "设备当前设置与目标一致。".into(),
                    panel: current,
                });
            }
        }
        let runtime = if device.model == crate::washer::MODEL {
            let current = self
                .read_panel(&cloud, &home_id, generation, schema.clone(), false)
                .await?;
            crate::washer_runtime::validate_property(&current, siid, piid, &value)?
        } else {
            None
        };
        let readable = property.access.iter().any(|a| a == "read");
        let mut latest = {
            let inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &schema)?;
            inner
                .panels
                .get(&did)
                .filter(|panel| {
                    panel_context_matches(&device, panel) && panel.spec_type == schema.spec_type
                })
                .cloned()
                .unwrap_or_else(|| schema.clone())
        };
        let mut read_code = latest.services.iter().flat_map(|s| &s.properties)
            .find(|p| p.siid == siid && p.piid == piid).and_then(|p| p.code);
        let group = device.online && !device.shared_read_only && ui_control::dispatch_only()
            && crate::capabilities::group_brightness(&schema, property);
        let mut confirmation_policy = None;
        if group {
            if let Some(code) = ui_control::GROUP_READ.try_with(|code| *code).ok().flatten() {
                read_code = Some(code);
            }
            let power = ui_control::targets().await.into_iter().find(|t| (t.siid,t.piid)==(2,1));
            let on = match power {
                Some(t) => t.value == true,
                None => {
                    let rows = Box::pin(cloud.read_panel_property(&schema,2,1)).await?;
                    rows.len()==1 && id(&rows[0]["did"]) == schema.control_did()
                        && rows[0]["siid"]==2 && rows[0]["piid"]==1
                        && rows[0]["code"]==0 && rows[0]["value"]==true
                }
            };
            if !on { return Err(AppError::new("unavailable","",false)); }
        }
        if readable && read_code.is_some_and(|code| code != 0) {
            latest = Box::pin(self.read_property_panel(&cloud, &home_id, generation, &schema, siid, piid)).await?;
            if latest.services.iter().flat_map(|s| &s.properties)
                .find(|p| p.siid == siid && p.piid == piid).is_none_or(|p| {
                    if group && read_code == Some(-704220043) && p.code == read_code {
                        confirmation_policy = Some(crate::models::ConfirmationPolicy::SubmitOnly);
                        return false;
                    }
                    let explicit = read_code == Some(-704220043) && p.code == read_code && value.is_boolean()
                        && crate::capabilities::absolute_light_power(&schema, property);
                    !explicit && (p.code != Some(0)
                        || p.value.as_ref().is_none_or(|v| spec::validate_value(p, v).is_err()))
                }) {
                return Err(AppError::new(
                    "unavailable",
                    "设备目前无法读取此属性。",
                    true,
                ));
            }
        }
        {
            let mut inner = self.inner.lock().await;
            inner.check_control(&home_id, generation, &schema)?;
            inner.state_revision += 1;
            let revision = inner.state_revision;
            inner
                .property_versions
                .insert(property_version_key(&did, siid, piid), revision);
        }
        if crate::camera::category_supported(&device)
            && crate::camera::power::binding(&schema)
                .is_some_and(|p| p.siid == siid && p.piid == piid)
        {
            if let Some(awake) = value.as_bool() {
                crate::camera::power::record(
                    &device.model,
                    awake,
                    "submitted",
                );
            }
        }
        if !self.property_intents.current(&ticket, &intent_key) {
            return Err(AppError::new(
                "superseded",
                "此控制已被更新的意图替代。",
                false,
            ));
        }
        self.inner
            .lock()
            .await
            .check_control(&home_id, generation, &schema)?;
        let sent = self
            .handle(
                &cloud,
                cloud
                    .write_panel_property(&schema, siid, piid, value.clone())
                    .await,
            )
            .await;
        let uncertain = match sent {
            Ok(code) if confirmation_policy.is_some() && code != 0 =>
                return Err(AppError::new("unavailable","",false)),
            Err(e) if confirmation_policy.is_some() && e.kind!="authExpired" =>
                return Err(AppError::new("unavailable","",true)),
            Ok(_) => false,
            Err(error) if write_error_is_uncertain(&error) => true,
            Err(error) => return Err(error),
        };
        if ui_control::dispatch_only(){
            if uncertain{return Err(AppError::new("timeout","",true));}
            self.inner.lock().await.check_control(&home_id,generation,&schema)?;
            let controls=self.home_cards.presentation_controls_for_property(&device,&schema,siid,piid).await;
            if readable || !controls.is_empty() {
                ui_control::record_property(siid,piid,value.clone(),controls,confirmation_policy).await;
            }
            return Ok(ControlResult {
                confirmation_policy,
                verified:false,
                message:String::new(),
                panel:latest,
            });
        }
        if let Some(control) = runtime {
            return self
                .read_washer_runtime_control(&cloud, &home_id, generation, latest, &control)
                .await;
        }
        if !readable {
            return Ok(ControlResult {
                confirmation_policy: None,
                verified: false,
                message: "命令已提交；此属性没有读取权限，无法确认设备实际状态。".into(),
                panel: latest,
            });
        }
        if let Some(prop) = latest
            .services
            .iter_mut()
            .flat_map(|s| &mut s.properties)
            .find(|p| p.siid == siid && p.piid == piid)
        {
            prop.value = None;
            prop.code = None;
            prop.last_reported = None;
        }
        for delay in crate::state::ui_control::delays(&[350, 800, 1500]) {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            match self
                .read_property_panel(&cloud, &home_id, generation, &schema, siid, piid)
                .await
            {
                Ok(panel) => latest = panel,
                Err(error) if matches!(error.kind.as_str(), "authExpired" | "staleContext") => {
                    return Err(error)
                }
                Err(_) => continue,
            }
            if !self.property_intents.current(&ticket, &intent_key) {
                return Err(AppError::new(
                    "superseded",
                    "回读期间出现更新的控制意图。",
                    false,
                ));
            }
            if property_matches(&latest, siid, piid, &value) {
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: true,
                    message: "设备实时回读与目标值一致，请同时核实设备实际反馈。".into(),
                    panel: latest,
                });
            }
        }
        Ok(ControlResult {
            confirmation_policy: None,
            verified: false,
            message: if uncertain {
                "命令响应超时或无法识别，执行结果待确认；正在查询，未重复下发。"
            } else {
                "命令已提交，但尚未回读到目标值，仍待确认。"
            }
            .into(),
            panel: latest,
        })
    }
    pub async fn confirm_property(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        siid: u32,
        piid: u32,
        value: Value,
    ) -> Result<ControlResult> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        let panel = self.specs.panel(&device).await?;
        let property = panel
            .services
            .iter()
            .flat_map(|s| &s.properties)
            .find(|p| p.siid == siid && p.piid == piid)
            .filter(|p| p.access.iter().any(|a| a == "read"))
            .ok_or_else(|| AppError::new("unsupported", "此属性不允许实时回读。", false))?;
        spec::validate_value(property, &value)?;
        let latest = self.with_ui_readback_matching(
            &home_id, generation, &did, vec![format!("{siid}:{piid}")],
            Box::pin(async {
                let latest = Box::pin(self.read_property_panel(&cloud, &home_id, generation, &panel, siid, piid)).await?;
                let valid = latest.services.iter().flat_map(|s| &s.properties)
                    .find(|p| p.siid == siid && p.piid == piid)
                    .filter(|p| p.code == Some(0))
                    .and_then(|p| p.value.as_ref())
                    .is_some_and(|actual| spec::validate_value(property, actual).is_ok());
                if !valid {
                    return Err(AppError::new("readbackFailed", "", true));
                }
                Ok(latest)
            }),
            |live, t| property_matches(live, t.siid, t.piid, &t.value),
        ).await?;
        let verified = property_matches(&latest, siid, piid, &value);
        Ok(ControlResult {
            confirmation_policy: None,
            verified,
            message: if verified {
                "设备实时状态已确认。"
            } else {
                "尚未回读到目标值。"
            }
            .into(),
            panel: latest,
        })
    }
    async fn read_property_panel(
        &self,
        cloud: &Arc<Cloud>,
        home_id: &str,
        generation: u64,
        schema: &DevicePanel,
        siid: u32,
        piid: u32,
    ) -> Result<DevicePanel> {
        let work = Box::pin(self.perform_read_property_panel(cloud, home_id, generation, schema, siid, piid));
        #[cfg(feature = "desktop")]
        let work = Box::pin(feedback::track_panel_reads(self,home_id,generation,&schema.did,work));
        work.await
    }
    async fn perform_read_property_panel(
        &self,
        cloud: &Arc<Cloud>,
        home_id: &str,
        generation: u64,
        schema: &DevicePanel,
        siid: u32,
        piid: u32,
    ) -> Result<DevicePanel> {
        let (read_version, allow_compatible) = {
            let inner = self.inner.lock().await;
            inner.check_panel(home_id, generation, schema)?;
            let allow = inner.devices.iter().find(|device| device.did == schema.did)
                .is_some_and(crate::cloud::CompatibleRead::permits_device);
            (inner.state_revision, allow)
        };
        let rows = if allow_compatible {
            cloud.read_scoped_panel_property(home_id, schema, siid, piid).await
        } else {
            Box::pin(cloud.read_panel_property(schema, siid, piid)).await
        };
        let rows = self.handle(cloud, rows).await?;
        let mut requested = rows.iter().filter(|row| {
            id(&row["did"]) == schema.control_did() && row["siid"] == siid && row["piid"] == piid
        });
        if requested.nth(1).is_some() {
            return Err(AppError::new("readbackFailed", "", true));
        }
        let mut inner = self.inner.lock().await;
        inner.check_panel(home_id, generation, schema)?;
        let mut panel = inner
            .panels
            .get(&schema.did)
            .filter(|panel| {
                panel.spec_type == schema.spec_type && panel.control_did() == schema.control_did()
            })
            .cloned()
            .unwrap_or_else(|| schema.clone());
        let version_key = property_version_key(&schema.did, siid, piid);
        if inner
            .property_versions
            .get(&version_key)
            .is_none_or(|version| *version <= read_version)
        {
            #[cfg(feature = "desktop")]
            feedback::capture_reads(&mut inner, &panel, &rows, Some((siid, piid)), read_version);
            spec::apply_property_read(&mut panel, &rows, siid, piid);
            inner.state_revision += 1;
            let revision = inner.state_revision;
            inner.property_versions.insert(version_key, revision);
        } else {
            return Err(AppError::new(
                "stateSuperseded",
                "此属性已有更新的操作或回读，请重新确认状态。",
                true,
            ));
        }
        inner.panels.insert(panel.did.clone(), panel.clone());
        Ok(panel)
    }

    async fn read_washer_runtime_control(
        &self,
        cloud: &Arc<Cloud>,
        home_id: &str,
        generation: u64,
        mut latest: DevicePanel,
        control: &crate::washer_runtime::RuntimeControl,
    ) -> Result<ControlResult> {
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(600)).await;
            }
            match self
                .read_panel(cloud, home_id, generation, latest.clone(), false)
                .await
            {
                Ok(panel) => {
                    latest = panel;
                    if crate::washer_runtime::confirmed(control, &latest) {
                        let mut inner = self.inner.lock().await;
                        inner.check_panel(home_id, generation, &latest)?;
                        protect_runtime_panel(&mut inner, &latest);
                        return Ok(ControlResult {
                            confirmation_policy: None,
                            verified: true,
                            message: "已回读确认设备运行状态变更，请结合洗衣机实际反馈核对。"
                                .into(),
                            panel: latest,
                        });
                    }
                }
                Err(e) if e.kind == "authExpired" || e.kind == "staleContext" => return Err(e),
                Err(_) => {}
            }
        }
        let mut inner = self.inner.lock().await;
        inner.check_panel(home_id, generation, &latest)?;
        protect_runtime_panel(&mut inner, &latest);
        Ok(ControlResult {
            confirmation_policy: None,
            verified: false,
            message: "操作请求已发出，但目标运行状态尚未确认。请重新读取，勿重复提交。".into(),
            panel: latest,
        })
    }
    pub async fn run_action(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        siid: u32,
        aiid: u32,
        inputs: Vec<Value>,
        washer_intent: Option<String>,
        cooking_mode: Option<Value>,
    ) -> Result<ControlResult> {
        let work = Box::pin(self.perform_run_action(home_id.clone(), generation, did.clone(), siid, aiid, inputs, washer_intent, cooking_mode));
        #[cfg(feature = "desktop")]
        let work = self.observe_failure(&home_id, generation, &did, feedback::Operation::Action(siid, aiid), work);
        work.await
    }
    async fn perform_run_action(
        &self,
        home_id: String,
        generation: u64,
        did: String,
        siid: u32,
        aiid: u32,
        inputs: Vec<Value>,
        washer_intent: Option<String>,
        cooking_mode: Option<Value>,
    ) -> Result<ControlResult> {
        let (cloud, device) = self.device(&home_id, generation, &did).await?;
        if crate::ir_remote::supported(&device.model) {
            return Err(AppError::invalid("请使用按真实按键表生成的红外遥控页面。"));
        }
        let _dispenser_guard = if device.model == crate::dispenser::MODEL {
            Some(self.dispenser_write.lock().await)
        } else {
            None
        };
        if device.model == crate::fridge::MODEL && siid == 7 && aiid == 1 {
            return Err(AppError::invalid("此设备的恢复出厂设置不可用。"));
        }
        if device.model == crate::dispenser::MODEL && siid == 2 && matches!(aiid, 2..=4) {
            return Err(AppError::invalid(if aiid == 4 {
                "请使用喝水提醒页面，以核对云定时和当前设备状态。"
            } else {
                "请使用管路高温杀菌专页，以核对当前状态并确认操作结果。"
            }));
        }
        if device.model == crate::dispenser::MODEL && siid == 7 && matches!(aiid, 1 | 2) {
            return Err(AppError::invalid(
                "请使用设备自检页面，以核对阶段并避免重复操作。",
            ));
        }
        if device.model == crate::airer::MODEL && siid == 4 && (1..=5).contains(&aiid) {
            return Err(AppError::invalid(
                "升降请使用专用控制页；限位校准尚未接入。",
            ));
        }
        if !device.online {
            return Err(AppError::new(
                "offline",
                "设备离线，暂不能执行动作。",
                false,
            ));
        }
        let panel = self
            .device_panel(home_id.clone(), generation, did.clone())
            .await?;
        let service = panel
            .services
            .iter()
            .find(|s| s.siid == siid)
            .ok_or_else(|| AppError::invalid("不存在此 MIoT 服务。"))?;
        if !crate::capabilities::action_write_allowed(&panel, siid, aiid) {
            return Err(AppError::new(
                "permissionDenied",
                "此类设备在桌面仅支持读取状态。",
                false,
            ));
        }
        let action = service
            .actions
            .iter()
            .find(|a| a.aiid == aiid)
            .ok_or_else(|| AppError::invalid("不存在此 MIoT 动作。"))?;
        if let Some(reason) = &action.unsupported_reason {
            return Err(AppError::new("unsupported", reason, false));
        }
        if crate::bathroom::action_requires_seat(&panel, service, action) {
            crate::bathroom::require_seated(&panel)?;
        }
        if crate::bathroom::flush_action(&panel, service, action) {
            crate::bathroom::require_flush_ready(&panel)?;
        }
        if service.siid == 0 || aiid == 0 || action.siid != service.siid
            || panel.services.iter().filter(|s| s.siid == siid).count() != 1
            || service.actions.iter().filter(|a| a.aiid == aiid).count() != 1
            || inputs.len() != action.inputs.len() || !spec::unique_action_inputs(service, action)
        {
            return Err(AppError::invalid("动作参数数量与 MIoT 描述不符。"));
        }
        for (piid, value) in action.inputs.iter().zip(&inputs) {
            let property = service
                .properties
                .iter()
                .find(|p| p.piid == *piid)
                .ok_or_else(AppError::protocol)?;
            spec::validate_value(property, value)?;
        }
        if crate::bed::bed(&panel) {
            Box::pin(crate::bed::preflight(&cloud, &panel)).await?;
        }
        if crate::capabilities::category(panel.spec_type.as_deref()).as_deref()==Some("kettle") {
            self.inner.lock().await.check_control(&home_id, generation, &panel)?;
            if crate::kettle::can_start(&panel, siid, aiid) {
                Box::pin(crate::kettle::preflight_start(&cloud, &panel, &inputs, cooking_mode.as_ref())).await?;
            } else if crate::kettle::cancellation(&panel, siid, aiid) && cooking_mode.is_none() {
                Box::pin(crate::kettle::preflight(&cloud,&panel,crate::kettle::Operation::Cancel)).await?;
            } else {
                return Err(AppError::invalid("无效的热水瓶动作。"));
            }
        } else {
            crate::cooking::validate_command(&panel, service, action, &inputs)?;
            if let Some(mode) = cooking_mode.as_ref() {
                crate::cooking::validate_selected_fryer_mode(&panel, service, action, mode)?;
            }
        }
        self.inner
            .lock()
            .await
            .check_control(&home_id, generation, &panel)?;
        let state_key=if crate::washer_runtime::drum_status(&panel,siid).is_some(){format!("washer.state.{siid}")}else{"washer.state".into()};
        let runtime = if crate::washer_runtime::is_laundry(&panel) {
            crate::washer_runtime::validate_action(&ui_control::washer_gate(&panel, generation, siid).await, siid, aiid)?
        } else {
            None
        };
        let sent = self
            .handle(&cloud, cloud.panel_action(&panel, siid, aiid, inputs).await)
            .await;
        if ui_control::dispatch_only() {
            if let Err(error) = sent {
                if runtime.is_some() {
                    ui_control::forget_setting(&state_key).await;
                }
                return Err(error);
            }
            if let Some(control) = &runtime {
                let state = match control.key.as_str() {
                    "pause" => "paused",
                    "resume" => "busy",
                    "stop" => "idle",
                    _ => "",
                };
                if !state.is_empty() {
                    ui_control::record_setting(&state_key, serde_json::json!({
                        "state":state, "siid":siid, "did":did, "generation":generation,
                        "sequence":ui_control::sequence(), "intent":washer_intent.as_deref()
                            .filter(|id| id.len() <= 64 && id.is_ascii())
                    })).await;
                }
            }
            return Ok(ControlResult { confirmation_policy: None, verified: false, message: String::new(), panel });
        }
        if let Some(control) = runtime {
            if let Err(error) = &sent {
                if error.kind == "authExpired" || error.kind == "staleContext" {
                    return Err(error.clone());
                }
            }
            return self
                .read_washer_runtime_control(&cloud, &home_id, generation, panel, &control)
                .await;
        }
        sent?;
        tokio::time::sleep(Duration::from_millis(700)).await;
        let latest = match self
            .read_panel(&cloud, &home_id, generation, panel.clone(), false)
            .await
        {
            Ok(panel) => panel,
            Err(e) if e.kind == "authExpired" || e.kind == "staleContext" => return Err(e),
            Err(_) => {
                return Ok(ControlResult {
                    confirmation_policy: None,
                    verified: false,
                    message: "动作请求已被接受，但状态回读失败；请核实设备实际反馈。".into(),
                    panel,
                })
            }
        };
        Ok(ControlResult {
            confirmation_policy: None,
            verified: false,
            message:
                "动作请求已被接受并已重新读取属性；通用面板无法判断动作实际效果，请核实设备反馈。"
                    .into(),
            panel: latest,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirmed_dispenser_configuration_survives_older_reads() {
        let mut state = inner();
        let mut current: DevicePanel =
            serde_json::from_str(include_str!("fixtures/dispenser-panel.json")).unwrap();
        let mut incoming = current.clone();
        for (p, value) in [
            (&mut current, "[[1,常温,25,150],[5,热水,55,150]]"),
            (&mut incoming, "[[1,常温,25,150],[5,热水,50,150]]"),
        ] {
            let property = p
                .services
                .iter_mut()
                .flat_map(|s| &mut s.properties)
                .find(|p| p.siid == 2 && p.piid == 7)
                .unwrap();
            property.code = Some(0);
            property.value = Some(Value::String(value.into()));
        }
        crate::dispenser_config::refresh(&mut current);
        protect_runtime_panel(&mut state, &current);
        merge_newer_properties(&mut incoming, &current, 0, &state.property_versions);
        crate::dispenser_config::refresh(&mut incoming);
        assert_eq!(incoming.dispenser.unwrap().modes[1].temperature, 55);
    }
    pub(super) fn inner() -> Inner {
        Inner {
            auth_epoch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            auth_version: 0,
            monitor_alive: None,
            cloud: None,
            boot_error: None,
            login: None,
            epoch: 1,
            generation: 3,
            selected: Some("a".into()),
            homes: vec![],
            devices: vec![],
            panels: HashMap::new(),
            scene_meters: Default::default(),
            panel_updated_at: HashMap::new(),
            state_revision: 0,
            #[cfg(feature = "desktop")]
            feedback: HashMap::new(),
            #[cfg(feature="desktop")]
            diagnostics: Default::default(),
            property_versions: HashMap::new(),
        }
    }
    #[test]
    fn switching_home_invalidates_generation_and_clears_device_state() {
        let mut state = inner();
        state
            .panel_updated_at
            .insert("old-device".into(), epoch_secs());
        state.property_versions.insert("old-device".into(), 3);
        state.clear_home();
        assert_eq!(state.generation, 4);
        assert!(state.selected.is_none());
        assert!(state.devices.is_empty());
        assert!(state.panels.is_empty());
        assert!(state.panel_updated_at.is_empty());
        assert!(state.property_versions.is_empty());
    }
    #[tokio::test]
    async fn refused_refresh_preserves_session_and_inventory_until_an_authoritative_empty_list() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let reads = Arc::new(AtomicUsize::new(0));
        let calls = reads.clone();
        let (_, cloud, light) = light_modes_context();
        let cloud = Cloud::new(cloud.credentials.copy_secret())
            .unwrap()
            .with_test_request(move |path, _| match path {
                "/v2/homeroom/gethome_merged" if calls.load(Ordering::Relaxed) == 0 => {
                    Ok(serde_json::json!({"homelist":[{"id":100,"uid":1,"name":"fixture"}]}))
                }
                "/v2/homeroom/gethome_merged" => Ok(serde_json::json!({"homelist":[]})),
                "/v2/home/home_device_list" => match calls.fetch_add(1, Ordering::Relaxed) {
                    0 => Err(AppError::new("network", "offline", true)),
                    1 => Ok(serde_json::json!({"device_info":[]})),
                    _ => panic!("unexpected inventory read"),
                },
                "/v2/home/device_list_page" => Ok(serde_json::json!({"list":[]})),
                _ => panic!("unexpected request: {path}"),
            });
        let state = AppState::with_session(Some(Arc::new(cloud)), None).unwrap();
        state.list_homes().await.unwrap();
        let generation = {
            let mut inner = state.inner.lock().await;
            inner.selected = Some("100".into());
            inner.devices.push(light);
            inner.generation
        };
        assert_eq!(
            state.select_home("100".into()).await.err().unwrap().kind,
            "network"
        );
        assert!(state.session().await.unwrap().logged_in);
        assert!(state
            .device("100", generation, "fixture-light")
            .await
            .is_ok());
        let empty = state
            .refresh_devices("100".into(), generation)
            .await
            .unwrap();
        assert!(empty.devices.is_empty());
        assert_eq!(empty.generation, generation);
        assert!(state
            .device("100", generation, "fixture-light")
            .await
            .is_err());
        assert!(state.list_homes().await.unwrap().is_empty());
        assert!(state.context_identity().await.is_err());
    }

    #[tokio::test]
    async fn limited_optional_order_does_not_undo_an_authoritative_removal() {
        let (_, cloud, light) = light_modes_context();
        let cloud = Cloud::new(cloud.credentials.copy_secret())
            .unwrap()
            .with_test_request(|path, _| match path {
                "/v2/homeroom/gethome_merged" => Ok(serde_json::json!({
                    "homelist":[{"id":100,"uid":1,"roomlist":[{"id":3}]}]
                })),
                "/v2/home/home_device_list" => Ok(serde_json::json!({"device_info":[]})),
                "/v2/home/device_list_page" => Ok(serde_json::json!({"list":[]})),
                "/v2/home/get_union_order" => Err(crate::cloud_backoff::check_code(
                    &serde_json::json!({"code":-127}),
                )
                .unwrap_err()),
                _ => panic!("unexpected request: {path}"),
            });
        let state = AppState::with_session(Some(Arc::new(cloud)), None).unwrap();
        state.list_homes().await.unwrap();
        let generation = {
            let mut inner = state.inner.lock().await;
            inner.selected = Some("100".into());
            inner.devices.push(light);
            inner.generation
        };
        let empty = state
            .refresh_devices("100".into(), generation)
            .await
            .unwrap();
        assert!(empty.devices.is_empty());
        assert_eq!(empty.cloud_pause.unwrap().kind, "clientWithdrawn");
        assert!(state
            .device("100", generation, "fixture-light")
            .await
            .is_err());
        assert!(state.session().await.unwrap().logged_in);
    }

    pub(super) fn light_modes_context() -> (Inner, Arc<Cloud>, Device) {
        let cloud = Arc::new(
            Cloud::new(auth::Credentials {
                user_id: "0".into(),
                security: "AAAAAAAAAAAAAAAAAAAAAA==".into(),
                service_token: "isolated-state-fixture".into(),
                region: "cn".into(),
                device_id: "isolated-fixture-device".into(),
                service_id: "mijia".into(),
                c_user_id: "isolated-fixture-user".into(),
            })
            .unwrap(),
        );
        let device: Device = serde_json::from_value(serde_json::json!({
            "did":"fixture-light","model":"yeelink.light.wyra01","name":"light",
            "online":true,"roomId":"room","roomName":"room"
        }))
        .unwrap();
        let mut state = inner();
        state.cloud = Some(cloud.clone());
        state.devices.push(device.clone());
        (state, cloud, device)
    }

    #[test]
    fn detail_reads_recover_core_values_on_a_windows_stack_without_recovering_confirmation() {
        std::thread::Builder::new().stack_size(1024 * 1024).spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(Box::pin(async {
                use serde_json::json;
                use std::sync::{atomic::{AtomicBool, Ordering}, Mutex};

                let (mut inner, _, mut device) = light_modes_context();
                let confirm = Arc::new(AtomicBool::new(false));
                let requests = Arc::new(Mutex::new(Vec::new()));
                let cloud = {
                    let confirm = confirm.clone();
                    let requests = requests.clone();
                    let credentials = auth::Credentials {
                        user_id: "0".into(), security: "AAAAAAAAAAAAAAAAAAAAAA==".into(),
                        service_token: "fixture".into(), region: "cn".into(), device_id: "fixture".into(),
                        service_id: "mijia".into(), c_user_id: "fixture".into(),
                    };
                    Arc::new(Cloud::new(credentials).unwrap().with_test_request(move |path, body| {
                        assert_eq!(path, "/miotspec/prop/get");
                        let body = body.unwrap();
                        let params = body["params"].as_array().unwrap();
                        let source = body["datasource"].as_u64().unwrap();
                        let keys = params.iter().map(|p| {
                            assert_eq!(p["did"], "fixture-light");
                            (p["siid"].as_u64().unwrap(), p["piid"].as_u64().unwrap())
                        }).collect::<Vec<_>>();
                        requests.lock().unwrap().push((source, keys.clone()));
                        if confirm.load(Ordering::Relaxed) {
                            assert_eq!((source, keys.as_slice()), (2, &[(2, 1)][..]));
                            return Ok(json!([{"did":"fixture-light","siid":2,"piid":1,"code":-704083036}]));
                        }
                        if source == 3 {
                            assert!(keys.iter().all(|key| key.0 == 3));
                            return Ok(json!([{"did":"fixture-light","siid":3,"piid":1,"code":0,"value":36}]));
                        }
                        if keys.iter().any(|key| key.0 == 3) {
                            // Even a spurious duplicate control row in an
                            // unrelated batch cannot replace a confirmed value.
                            return Ok(json!([{"did":"fixture-light","siid":2,"piid":1,"code":0,"value":false}]));
                        }
                        Ok(json!(keys.iter().map(|&(siid, piid)| {
                            let (code, value) = match piid {
                                1 => (0, json!(true)),
                                2 if keys.len() > 1 => (-704083036, Value::Null),
                                2 => (0, json!(65)),
                                3 => (0, json!(4000)),
                                _ => unreachable!(),
                            };
                            json!({"did":"fixture-light","siid":siid,"piid":piid,"code":code,"value":value})
                        }).collect::<Vec<_>>()))
                    }))
                };
                let typ = "urn:miot-spec-v2:device:light:fixture:1";
                let settings: Vec<_> = (1..=14).map(|iid| json!({
                    "iid":iid,"type":"urn:miot-spec-v2:property:setting:fixture:1","format":"uint8","access":["read"]
                })).collect();
                let spec = json!({"type":typ,"services":[
                    {"iid":3,"type":"urn:miot-spec-v2:service:custom:fixture:1","properties":settings},
                    {"iid":2,"type":"urn:miot-spec-v2:service:light:fixture:1","properties":[
                        {"iid":1,"type":"urn:miot-spec-v2:property:on:fixture:1","format":"bool","access":["read","write"]},
                        {"iid":2,"type":"urn:miot-spec-v2:property:brightness:fixture:1","format":"uint8","access":["read","write"]},
                        {"iid":3,"type":"urn:miot-spec-v2:property:color-temperature:fixture:1","format":"uint32","access":["read","write"]}
                    ]}
                ]});
                let metadata = crate::metadata_cache::MetadataCache::fixture(
                    crate::metadata_cache::Key::Instance(typ.into()), spec,
                ).await;
                device.spec_type = Some(typ.into());
                inner.devices = vec![device];
                inner.cloud = Some(cloud.clone());
                let mut state = AppState::with_session(Some(cloud), None).unwrap();
                state.specs = Arc::new(SpecRepository::from_test_metadata(metadata));
                *state.inner.lock().await = inner;

                let did = "fixture-light";
                let panel = state.device_panel("a".into(), 3, did.into()).await.unwrap();
                let property = |siid, piid| panel.services.iter().flat_map(|s| &s.properties)
                    .find(|p| p.siid == siid && p.piid == piid).unwrap();
                assert_eq!(property(2, 1).value, Some(json!(true)));
                assert_eq!(property(2, 2).value, Some(json!(65)));
                assert_eq!(property(2, 3).value, Some(json!(4000)));
                assert!(property(3, 1).value.is_none());
                assert_eq!(property(3, 1).last_reported.as_ref().unwrap().value, 36);
                let initial_reads = requests.lock().unwrap().clone();
                assert_eq!(initial_reads[0], (2, vec![(2, 1), (2, 2), (2, 3)]));
                assert_eq!(initial_reads[1], (2, vec![(2, 2)]));

                confirm.store(true, Ordering::Relaxed);
                let result = state.confirm_property("a".into(), 3, did.into(), 2, 1, json!(true)).await;
                assert_eq!(result.err().unwrap().kind, "readbackFailed");
                assert_eq!(requests.lock().unwrap().len(), initial_reads.len() + 1);
            }));
        }).unwrap().join().unwrap();
    }
    #[tokio::test]
    async fn lightweight_context_shares_repositories_but_not_full_panel_cache() {
        let (mut inner, cloud, device) = light_modes_context();
        let panel: DevicePanel = serde_json::from_value(
            serde_json::json!({"did":device.did,"model":device.model,"services":[]}),
        )
        .unwrap();
        inner.panels.insert(device.did.clone(), panel);
        inner.panel_updated_at.insert(device.did.clone(), 1);
        let root = AppState::with_session(Some(cloud), None).unwrap();
        *root.inner.lock().await = inner;
        root.mark_inventory("a").await;
        let light = root.card_context().await.unwrap();
        let full = root.mcp_snapshot().await.unwrap();
        assert!(Arc::ptr_eq(&root.specs, &light.specs));
        assert!(Arc::ptr_eq(&root.home_cards, &light.home_cards));
        assert!(Arc::ptr_eq(&root.ui_resources, &light.ui_resources));
        assert!(Arc::ptr_eq(&root.property_writes, &light.property_writes));
        assert!(Arc::ptr_eq(&root.property_intents, &light.property_intents));
        assert!(light.inner.lock().await.panels.is_empty());
        assert_eq!(full.inner.lock().await.panels.len(), 1);
        assert_eq!(
            light.inventory_time("a").await,
            root.inventory_time("a").await
        );
        assert!(light.inventory_time("another-home").await.is_none());
        root.inner
            .lock()
            .await
            .auth_epoch
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert!(light.context_identity().await.is_err());
        assert!(full.context_identity().await.is_err());
    }
    #[test]
    fn inventory_only_invalidates_changed_routes_and_permissions() {
        let (mut inner, _, first) = light_modes_context();
        let mut second = first.clone();
        second.did = "another".into();
        inner.devices.push(second.clone());
        for d in [&first, &second] {
            let panel: DevicePanel = serde_json::from_value(
                serde_json::json!({"did":d.did,"model":d.model,"services":[]}),
            )
            .unwrap();
            inner.panels.insert(d.did.clone(), panel);
            inner.panel_updated_at.insert(d.did.clone(), 10);
            inner
                .property_versions
                .insert(format!("{}\n2\n1", d.did), 7);
        }
        let mut updated = inner.devices.clone();
        updated[0].name = "renamed".into();
        updated[0].online = false;
        inventory_state::retain_matching_panels(&mut inner, &updated);
        assert_eq!(inner.panels.len(), 2);
        updated[1].shared_read_only = true;
        inventory_state::retain_matching_panels(&mut inner, &updated);
        assert!(inner.panels.contains_key(&first.did));
        assert!(!inner.panels.contains_key(&second.did));
        assert_eq!(inner.property_versions.len(), 1);
    }
    #[tokio::test]
    async fn expired_session_refresh_is_limited_to_supported_mijia_credentials() {
        for (region, sid) in [("de", "xiaomiio"), ("cn", "xiaomiio"), ("us", "mijia")] {
            let error = expired_session_error(region, sid, async { panic!("unsupported SID") }).await;
            assert_eq!(error.kind, "authExpired");
            assert!(requires_reauthentication(&error));
        }
        for kind in ["network", "credentialStore", "assistantRegionUnsupported"] {
            let error = expired_session_error("cn", "mijia", async {
                Err(AppError::new(kind, "", false))
            }).await;
            assert_eq!(error.kind, kind);
            assert!(!requires_reauthentication(&error));
        }
        let replaced = expired_session_error("cn", "mijia", async { Ok(()) }).await;
        assert_eq!(replaced.kind, AppError::stale().kind);
        assert!(!requires_reauthentication(&replaced));
    }

    #[tokio::test]
    async fn plugin_fork_rejects_changed_login_before_inventory_or_submission() {
        let (inner, old, _) = light_modes_context();
        let root = AppState::with_session(Some(old.clone()), None).unwrap();
        *root.inner.lock().await = inner;
        root.check_plugin_session(&old).await.unwrap();
        let replacement = Arc::new(Cloud::new(old.credentials.copy_secret()).unwrap());
        root.inner.lock().await.cloud = Some(replacement.clone());
        assert!(root.fork_session_home("shared".into(), Some(&old)).await.is_err());
        root.inner.lock().await.auth_epoch.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        assert!(root.check_plugin_session(&replacement).await.is_err());
    }

    #[tokio::test]
    async fn directory_retry_is_bound_to_the_same_login_and_home() {
        for kind in ["accountSsoStore", "credentialStore", "sessionExchange", "network", "rateLimited"] {
            assert!(!requires_reauthentication(&AppError::new(kind, "", false)));
        }
        assert!(requires_reauthentication(&AppError::auth()));
        assert_eq!(directory_retry_error(AppError::auth()).kind, "sessionExchange");
        let (inner, old, _) = light_modes_context();
        let scope = (inner.auth_version, inner.generation);
        let root = AppState::with_session(Some(old.clone()), None).unwrap();
        *root.inner.lock().await = inner;
        assert!(root.directory_successor(&old, scope).await.is_err());
        let mut renewed = Cloud::new(old.credentials.copy_secret()).unwrap();
        renewed.backoff = old.backoff.clone();
        root.inner.lock().await.cloud = Some(Arc::new(renewed));
        assert!(root.directory_successor(&old, scope).await.is_ok());
        assert!(root.directory_successor(&old, (scope.0 + 1, scope.1)).await.is_err());
        assert!(root.directory_successor(&old, (scope.0, scope.1 + 1)).await.is_err());
    }
    #[tokio::test]
    async fn an_expired_fork_cannot_invalidate_a_renewed_primary_session() {
        let (inner, old_cloud, _) = light_modes_context();
        let root = AppState::with_session(Some(old_cloud.clone()), None).unwrap();
        *root.inner.lock().await = inner;
        let fork = root.card_context().await.unwrap();
        let (_, replacement, _) = light_modes_context();
        root.inner.lock().await.cloud = Some(replacement.clone());
        let result = fork.handle::<()>(&old_cloud, Err(AppError::auth())).await;
        assert_eq!(result.unwrap_err().kind, "staleContext");
        assert!(root.session().await.unwrap().logged_in);
        assert!(Arc::ptr_eq(&root.cloud().await.unwrap(), &replacement));
    }
    #[test]
    fn washer_reads_reject_inflight_results_after_refresh_model_change_home_switch_and_logout() {
        let (mut state, cloud, mut device) = light_modes_context();
        device.model = crate::washer::MODEL.into();
        state.devices = vec![device.clone()];
        let context = WasherReadContext {
            cloud,
            device,
            home_id: "a".into(),
            generation: 3,
            epoch: 1,
            revision: 0,
        };
        assert!(state.check_washer_read(&context).is_ok());
        state.state_revision = 1;
        // Another property read/write invalidates an in-flight preview, but
        // must not discard a receipt and thereby permit a repeated start.
        assert!(state.check_washer_identity(&context).is_ok());
        assert_eq!(
            state.check_washer_read(&context).unwrap_err().kind,
            "staleContext"
        );
        state.state_revision = 0;
        state.devices[0].firmware_version = Some("updated-firmware".into());
        assert!(state.check_washer_identity(&context).is_err());
        state.devices[0].firmware_version = context.device.firmware_version.clone();
        state.devices[0].model = "other.washer".into();
        assert!(state.check_washer_read(&context).is_err());
        state.devices[0].model = crate::washer::MODEL.into();
        state.epoch = 2;
        assert!(state.check_washer_read(&context).is_err());
        state.epoch = 1;
        state.clear_home();
        assert!(state.check_washer_read(&context).is_err());
        state.cloud = None;
        assert_eq!(
            state.check_washer_read(&context).unwrap_err().kind,
            "authExpired"
        );
    }
    #[test]
    fn direct_device_context_rejects_old_household_generation_logout_and_relogin() {
        let (mut state, cloud, device) = light_modes_context();
        assert!(state
            .check_direct_device_context("a", 3, 1, &cloud, &device)
            .is_ok());
        assert_eq!(
            state
                .check_direct_device_context("b", 3, 1, &cloud, &device)
                .unwrap_err()
                .kind,
            "staleContext"
        );
        assert_eq!(
            state
                .check_direct_device_context("a", 2, 1, &cloud, &device)
                .unwrap_err()
                .kind,
            "staleContext"
        );
        state.epoch = 2;
        assert_eq!(
            state
                .check_direct_device_context("a", 3, 1, &cloud, &device)
                .unwrap_err()
                .kind,
            "staleContext"
        );
        state.epoch = 1;
        let (_, new_cloud, _) = light_modes_context();
        state.cloud = Some(new_cloud);
        assert_eq!(
            state
                .check_direct_device_context("a", 3, 1, &cloud, &device)
                .unwrap_err()
                .kind,
            "staleContext"
        );
        state.cloud = None;
        assert_eq!(
            state
                .check_direct_device_context("a", 3, 1, &cloud, &device)
                .unwrap_err()
                .kind,
            "authExpired"
        );
        state.cloud = Some(cloud.clone());
        state.clear_home();
        assert_eq!(
            state
                .check_direct_device_context("a", 3, 1, &cloud, &device)
                .unwrap_err()
                .kind,
            "staleContext"
        );
    }
    #[test]
    fn direct_device_context_cannot_reuse_removed_device_changed_model_or_routing() {
        let (mut state, cloud, device) = light_modes_context();
        state.devices[0].model = "other.light.v1".into();
        assert!(state
            .check_direct_device_context("a", 3, 1, &cloud, &device)
            .is_err());
        state.devices[0] = device.clone();
        state.devices[0].split_route = Some(SplitRoute {
            parent_did: "parent".into(),
            service_iid: 2,
        });
        assert!(state
            .check_direct_device_context("a", 3, 1, &cloud, &device)
            .is_err());
        state.devices[0] = device.clone();
        state.devices[0].unsupported_reason = Some("changed route".into());
        assert!(state
            .check_direct_device_context("a", 3, 1, &cloud, &device)
            .is_err());
        state.devices.clear();
        assert!(state
            .check_direct_device_context("a", 3, 1, &cloud, &device)
            .is_err());
    }
    #[test]
    fn opaque_or_disconnected_write_results_need_readback_instead_of_assumed_failure() {
        assert!(write_error_is_uncertain(&AppError::device(-999999)));
        assert!(write_error_is_uncertain(&AppError::device(-704042011)));
        assert!(write_error_is_uncertain(&AppError::protocol()));
        assert!(!write_error_is_uncertain(&AppError::device(-704220043)));
        assert!(!write_error_is_uncertain(&AppError::device(-704010000)));
    }
    #[test]
    fn stale_full_read_preserves_a_newer_property_without_masking_other_properties() {
        let make = |on: bool, level: u32| {
            serde_json::from_value::<DevicePanel>(serde_json::json!({"did":"test-device","model":"test.model","services":[{"siid":7,"name":"fan","description":"fan","actions":[],"properties":[{"siid":7,"piid":3,"name":"on","description":"power","format":"bool","access":["read","write"],"value":on,"code":0},{"siid":7,"piid":8,"name":"fan-level","description":"level","format":"uint8","access":["read","write"],"value":level,"code":0}]}]})).unwrap()
        };
        let current = make(true, 5);
        let mut older = make(false, 2);
        let versions = HashMap::from([(property_version_key("test-device", 7, 3), 4)]);
        merge_newer_properties(&mut older, &current, 3, &versions);
        assert_eq!(
            older.services[0].properties[0].value,
            Some(Value::Bool(true))
        );
        assert_eq!(
            older.services[0].properties[1].value,
            Some(serde_json::json!(2))
        );
        let mut fresh = make(false, 1);
        merge_newer_properties(&mut fresh, &current, 5, &versions);
        assert_eq!(
            fresh.services[0].properties[0].value,
            Some(Value::Bool(false))
        );
    }
    #[test]
    fn runtime_result_protects_all_status_fields_from_earlier_background_reads() {
        let mut state = inner();
        let mut older: DevicePanel =
            serde_json::from_str(include_str!("fixtures/washer-panel.json")).unwrap();
        let mut confirmed = older.clone();
        for p in confirmed
            .services
            .iter_mut()
            .flat_map(|s| &mut s.properties)
        {
            p.code = Some(0);
            p.value = Some(serde_json::json!(0));
        }
        let status = confirmed
            .services
            .iter_mut()
            .filter(|s| s.name == "washer")
            .flat_map(|s| &mut s.properties)
            .find(|p| p.name == "status")
            .unwrap();
        status.value = Some(serde_json::json!(2));
        let read_version = state.state_revision;
        protect_runtime_panel(&mut state, &confirmed);
        merge_newer_properties(
            &mut older,
            &confirmed,
            read_version,
            &state.property_versions,
        );
        crate::washer_runtime::refresh(&mut older);
        assert_eq!(older.washer_runtime.as_ref().unwrap().state, "paused");
        assert!(older
            .services
            .iter()
            .flat_map(|s| &s.properties)
            .all(|p| state
                .property_versions
                .get(&property_version_key(&older.did, p.siid, p.piid))
                == Some(&state.state_revision)));
        let mut fresh = confirmed.clone();
        let status = fresh
            .services
            .iter_mut()
            .filter(|s| s.name == "washer")
            .flat_map(|s| &mut s.properties)
            .find(|p| p.name == "status")
            .unwrap();
        status.value = Some(serde_json::json!(3));
        merge_newer_properties(
            &mut fresh,
            &confirmed,
            state.state_revision,
            &state.property_versions,
        );
        crate::washer_runtime::refresh(&mut fresh);
        assert_eq!(fresh.washer_runtime.unwrap().state, "busy");
    }
    #[test]
    fn refreshed_split_mapping_cannot_reuse_a_sibling_or_previous_parent_panel() {
        let mut device: Device = serde_json::from_value(serde_json::json!({
            "did":"logical", "name":"switch", "model":"test.switch.v1", "online":true,
            "roomId":"r", "roomName":"room", "icon":null, "specType":null, "unsupportedReason":null
        }))
        .unwrap();
        device.split_route = Some(SplitRoute {
            parent_did: "physical".into(),
            service_iid: 2,
        });
        let mut panel: DevicePanel = serde_json::from_value(serde_json::json!({
            "did":"logical", "model":"test.switch.v1", "services":[{
                "siid":2,"name":"switch","description":"switch","properties":[],"actions":[]
            }],"unsupportedReason":null
        }))
        .unwrap();
        panel.route_did = Some("physical".into());
        assert!(panel_context_matches(&device, &panel));
        device.split_route.as_mut().unwrap().service_iid = 3;
        assert!(!panel_context_matches(&device, &panel));
        device.split_route.as_mut().unwrap().service_iid = 2;
        device.split_route.as_mut().unwrap().parent_did = "other".into();
        assert!(!panel_context_matches(&device, &panel));
        device.split_route = None;
        assert!(!panel_context_matches(&device, &panel));
    }
    #[tokio::test]
    async fn notify_home_cards_changed_checks_scope_and_deduplicates_homes() {
        let (_, cloud, _) = light_modes_context();
        let scope = PreferenceStore::scope(&cloud.credentials.user_id, &cloud.credentials.region);
        let state = AppState::with_session(Some(cloud), None).unwrap();
        let mut rx = state.card_changes.subscribe();
        state
            .notify_home_cards_changed_for_scope(
                "cn:99999",
                &["home-1".into(), "home-2".into()],
            )
            .await;
        assert!(rx.try_recv().is_err());

        state
            .notify_home_cards_changed_for_scope(
                &scope,
                &["home-1".into(), "".into(), "home-1".into(), "home-2".into()],
            )
            .await;
        assert_eq!(rx.try_recv().unwrap(), ("home-1".into(), String::new()));
        assert_eq!(rx.try_recv().unwrap(), ("home-2".into(), String::new()));
        assert!(rx.try_recv().is_err());
    }
}
