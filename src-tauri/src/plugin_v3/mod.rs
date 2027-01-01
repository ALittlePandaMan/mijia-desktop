//! Plugin API v3 contracts, Effect Scope, dedicated-thread QuickJS-NG runtime,
//! atomic single-source-of-truth state registry, store, and host manager.
pub mod assets;
pub mod backend;
pub mod crypto_ops;
pub mod hardware_l2;
pub mod manifest;
pub mod mcp_contract;
pub mod mijia_bridge;
#[cfg(feature = "desktop")]
pub(crate) mod native_io;
pub mod net_security;
pub mod protocol;
pub mod registry_schema;
pub mod runtime_js;
pub mod runtime_sidecar;
pub mod scope;
pub mod service_seam;
pub mod state_registry;
pub mod store;
pub mod transports;

use backend::PluginBackend;
use manifest::{platform_supports_capability, CapabilityKey, HostPlatform, PluginManifestV3};
use protocol::{
    format_card_property_value, BlockNode, CardOp, PluginCardDelta, PluginCardSnapshot,
    ReadingBlockItem,
};
use runtime_js::{
    spawn_js_plugin, BlockActionPayload, CardActionPayload, DeltaSink, FaultSink, JsPluginHandle,
};
use runtime_sidecar::{
    build_sidecar_security_info, cleanup_orphan_shadow_dirs, compute_sidecar_approval_digest,
    resolve_sidecar_binary, spawn_sidecar_plugin, verify_sidecar_package_digests,
    SidecarPluginHandle, SidecarSecurityInfo, SidecarSpawnOptions,
};
use scope::{now_ms, PluginLogEntry, PluginRuntimeStatus};
use serde::Serialize;
use serde_json::Value;
use state_registry::{CardSyncResponse, DeviceStateRegistry};
#[cfg(feature = "desktop")]
use std::time::Duration;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use store::{LoadedPluginEntry, PluginSource, PluginV3Store};

#[cfg(feature = "desktop")]
use tauri::{Emitter, Manager};

pub(crate) const APP_CLIENT_DIR_ID: &str = "io.mijiadesktop.client";

/// Fallback local data directory matching `app.path().app_local_data_dir()`
/// (`<LOCALAPPDATA>/io.mijiadesktop.client/plugins-v3`), without creating a separate `mijia-desktop/` dir.
pub(crate) fn default_data_dir() -> PathBuf {
    crate::platform_paths::local_data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(APP_CLIENT_DIR_ID)
        .join("plugins-v3")
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginV3HostStatus {
    pub api_version: u32,
    pub status: &'static str,
    pub platform: HostPlatform,
    pub supported_capabilities: Vec<CapabilityKey>,
    pub running_count: usize,
    pub card_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginV3Summary {
    pub id: String,
    pub source: PluginSource,
    pub enabled: bool,
    pub reload_epoch: u64,
    pub manifest: Option<PluginManifestV3>,
    pub status: PluginRuntimeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility_error: Option<manifest::PlatformCompatibilityError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecar: Option<SidecarSecurityInfo>,
}

enum RunningPlugin {
    Js(JsPluginHandle),
    Sidecar(SidecarPluginHandle),
}

impl RunningPlugin {
    fn status(&self) -> PluginRuntimeStatus {
        match self {
            Self::Js(h) => h.status(),
            Self::Sidecar(h) => h.status(),
        }
    }

    fn logs(&self) -> Vec<PluginLogEntry> {
        match self {
            Self::Js(h) => h.logs(),
            Self::Sidecar(h) => h.logs(),
        }
    }

    fn register_file_handle(&self, handle_id: String) -> bool {
        match self {
            Self::Js(h) => h.register_file_handle(handle_id),
            Self::Sidecar(h) => h.register_file_handle(handle_id),
        }
    }

    async fn dispatch_card_action(&self, payload: CardActionPayload) -> Result<(), String> {
        match self {
            Self::Js(h) => h.dispatch_card_action(payload).await,
            Self::Sidecar(h) => h.dispatch_card_action(payload).await,
        }
    }

    async fn render_detail(&self, device_id: String) -> Result<Value, String> {
        match self {
            Self::Js(h) => h.render_detail(device_id).await,
            Self::Sidecar(h) => h.render_detail(device_id).await,
        }
    }

    async fn dispatch_block_action(&self, payload: BlockActionPayload) -> Result<(), String> {
        match self {
            Self::Js(h) => h.dispatch_block_action(payload).await,
            Self::Sidecar(h) => h.dispatch_block_action(payload).await,
        }
    }

    async fn shutdown(self) -> scope::ScopeSnapshot {
        match self {
            Self::Js(h) => h.shutdown().await,
            Self::Sidecar(h) => h.shutdown().await,
        }
    }
}

/// 10Hz (100ms trailing-edge) UI card delta coalescer across all plugins (Architecture Plan Section 3.3).
///
/// Emits ONE single ordered batch covering `[from_revision..=revision]` per 100ms flush so:
/// - Multi-plugin updates within the same 100ms window never collide on duplicate `revision`s.
/// - Single-plugin coalesced updates carry `from_revision` so `PluginV3CardsStore` sees continuity
///   (`fromRevision <= lastRev + 1`) instead of triggering spurious `cardsSync` calls.
/// - Consecutive `Patch` ops for the same `cardId` merge field-by-field without losing earlier fields.
#[derive(Default)]
struct CoalescedDeltaBuffer {
    from_revision: Option<u64>,
    latest_revision: u64,
    plugins: BTreeSet<String>,
    ops_by_card: BTreeMap<String, CardOp>,
}

impl CoalescedDeltaBuffer {
    fn push(&mut self, delta: PluginCardDelta) {
        let batch_from = delta
            .from_revision
            .map(|from| from.min(delta.revision))
            .unwrap_or(delta.revision);
        self.from_revision = Some(match self.from_revision {
            Some(prev) => prev.min(batch_from),
            None => batch_from,
        });
        self.latest_revision = self.latest_revision.max(delta.revision);
        if !delta.plugin_id.is_empty() {
            self.plugins.insert(delta.plugin_id);
        }
        for op in delta.ops {
            let card_id = match &op {
                CardOp::Upsert { card } => card.card_id.clone(),
                CardOp::Patch { patch } => patch.card_id.clone(),
                CardOp::Remove { card_id } => card_id.clone(),
            };
            match (self.ops_by_card.get(&card_id), &op) {
                (Some(CardOp::Upsert { card }), CardOp::Patch { patch }) => {
                    let mut merged = card.clone();
                    merged.revision = delta.revision;
                    if let Some(name) = &patch.name {
                        merged.name = name.clone();
                    }
                    if let Some(artwork) = &patch.artwork {
                        merged.artwork = artwork.clone();
                    }
                    if let Some(conn) = patch.connection {
                        merged.connection = conn;
                    }
                    if let Some(sub) = &patch.subtitle {
                        merged.subtitle = sub.clone();
                    }
                    if let Some(active) = patch.active {
                        merged.active = active;
                    }
                    if let Some(shortcut) = &patch.shortcut {
                        merged.shortcut = shortcut.clone();
                    }
                    if let Some(lp) = &patch.large_presentation {
                        merged.large_presentation = lp.clone();
                    }
                    if let Some(ls) = &patch.large_state {
                        merged.large_state = ls.clone();
                    }
                    if let Some(epoch) = patch.reload_epoch {
                        merged.reload_epoch = epoch;
                    }
                    self.ops_by_card.insert(card_id, CardOp::Upsert { card: merged });
                }
                (Some(CardOp::Patch { patch: prev }), CardOp::Patch { patch: next }) => {
                    let mut merged = prev.clone();
                    if let Some(name) = &next.name {
                        merged.name = Some(name.clone());
                    }
                    if let Some(artwork) = &next.artwork {
                        merged.artwork = Some(artwork.clone());
                    }
                    if let Some(conn) = next.connection {
                        merged.connection = Some(conn);
                    }
                    if let Some(sub) = &next.subtitle {
                        merged.subtitle = Some(sub.clone());
                    }
                    if let Some(active) = next.active {
                        merged.active = Some(active);
                    }
                    if let Some(shortcut) = &next.shortcut {
                        merged.shortcut = Some(shortcut.clone());
                    }
                    if let Some(lp) = &next.large_presentation {
                        merged.large_presentation = Some(lp.clone());
                    }
                    if let Some(ls) = &next.large_state {
                        merged.large_state = Some(ls.clone());
                    }
                    if let Some(epoch) = next.reload_epoch {
                        merged.reload_epoch = Some(epoch);
                    }
                    self.ops_by_card.insert(card_id, CardOp::Patch { patch: merged });
                }
                _ => {
                    self.ops_by_card.insert(card_id, op);
                }
            }
        }
    }

    fn drain(&mut self) -> Option<PluginCardDelta> {
        let ops: Vec<CardOp> = std::mem::take(&mut self.ops_by_card).into_values().collect();
        let from_revision = self.from_revision.take();
        let revision = std::mem::take(&mut self.latest_revision);
        let plugins = std::mem::take(&mut self.plugins);
        if ops.is_empty() {
            return None;
        }
        let plugin_id = if plugins.len() == 1 {
            plugins.into_iter().next().unwrap_or_else(|| "*".to_owned())
        } else {
            "*".to_owned()
        };
        Some(PluginCardDelta {
            from_revision,
            revision,
            plugin_id,
            ops,
        })
    }
}

// Only operations on the same generation hold this read guard. Removing a
// slot stops new dispatches before shutdown waits for its own in-flight calls.
type RuntimeSlot = Arc<tokio::sync::RwLock<Option<RunningPlugin>>>;

async fn retire(slot: RuntimeSlot) {
    let handle = slot.write().await.take();
    if let Some(handle) = handle {
        let _ = handle.shutdown().await;
    }
}

/// Plugin API v3 Host Manager.
pub struct PluginV3Host {
    platform: HostPlatform,
    data_dir: PathBuf,
    store: Mutex<PluginV3Store>,
    registry: Arc<DeviceStateRegistry>,
    backend: Arc<dyn PluginBackend>,
    running: tokio::sync::Mutex<HashMap<String, RuntimeSlot>>,
    lifecycle: tokio::sync::Mutex<()>,
    shutting_down: AtomicBool,
    faults: Arc<Mutex<HashMap<String, PluginRuntimeStatus>>>,
    delta_buffer: Arc<Mutex<CoalescedDeltaBuffer>>,
    delta_notify: Arc<tokio::sync::Notify>,
    #[cfg(feature = "desktop")]
    app: Option<tauri::AppHandle>,
    #[cfg(feature = "desktop")]
    watchers: Mutex<HashMap<String, notify::RecommendedWatcher>>,
    #[cfg(all(feature = "desktop", windows))]
    _power_signals: Option<native_io::power::PowerSignals>,
}

impl PluginV3Host {
    pub fn new(
        platform: HostPlatform,
        data_dir: PathBuf,
        backend: Arc<dyn PluginBackend>,
    ) -> crate::error::Result<Self> {
        // Automatically sweep orphan `.shadow/` run directories left by previous abnormal exits.
        let _ = cleanup_orphan_shadow_dirs(&data_dir);
        let store = PluginV3Store::open(data_dir.clone())
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))?;
        backend
            .service_seam()
            .load_preferred_standard_providers(store.standard_service_providers());
        backend
            .mijia_bridge()
            .load_scoped_grants(store.mijia_grants_by_account());
        Ok(Self {
            platform,
            data_dir,
            store: Mutex::new(store),
            registry: Arc::new(DeviceStateRegistry::new()),
            backend,
            running: tokio::sync::Mutex::new(HashMap::new()),
            lifecycle: tokio::sync::Mutex::new(()),
            shutting_down: AtomicBool::new(false),
            faults: Arc::new(Mutex::new(HashMap::new())),
            delta_buffer: Arc::new(Mutex::new(CoalescedDeltaBuffer::default())),
            delta_notify: Arc::new(tokio::sync::Notify::new()),
            #[cfg(feature = "desktop")]
            app: None,
            #[cfg(feature = "desktop")]
            watchers: Mutex::new(HashMap::new()),
            #[cfg(all(feature = "desktop", windows))]
            _power_signals: None,
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn installed_dir(&self) -> PathBuf {
        self.data_dir.join("installed")
    }

    pub fn registry(&self) -> &Arc<DeviceStateRegistry> {
        &self.registry
    }

    pub fn list_standard_services(&self) -> Vec<service_seam::StandardServiceSummary> {
        self.backend.service_seam().list_standard_services()
    }

    pub fn set_standard_service_provider(
        &self,
        service_name: &str,
        provider_plugin_id: &str,
    ) -> crate::error::Result<Vec<service_seam::StandardServiceSummary>> {
        self.backend
            .service_seam()
            .set_standard_provider(service_name, provider_plugin_id)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;
        self.store
            .lock()
            .unwrap()
            .set_standard_service_provider(service_name, provider_plugin_id)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))?;
        Ok(self.backend.service_seam().list_standard_services())
    }

    pub fn mijia_grant_for_scope(
        &self,
        scope: Option<&str>,
        plugin_id: &str,
    ) -> mijia_bridge::MijiaPluginGrant {
        self.backend
            .mijia_bridge()
            .grant_for_scope(scope, plugin_id)
    }

    pub fn set_mijia_grant_for_scope(
        &self,
        scope: Option<&str>,
        plugin_id: &str,
        grant: mijia_bridge::MijiaPluginGrant,
    ) -> crate::error::Result<mijia_bridge::MijiaPluginGrant> {
        let normalized = self
            .backend
            .mijia_bridge()
            .set_grant_for_scope(scope, plugin_id, grant);
        self.store
            .lock()
            .unwrap()
            .set_mijia_grant_for_scope(scope.unwrap_or(""), plugin_id, normalized.clone())
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))?;
        Ok(normalized)
    }

    pub async fn sync_mijia_account_scope(&self, scope: Option<&str>) {
        self.backend.mijia_bridge().sync_account_scope(scope).await;
    }

    /// Resolves a plugin's root directory across both linked local dev folders and installed plugins.
    /// Used by `plugin-asset` URI scheme handler so local hot-reload assets work seamlessly.
    pub fn resolve_plugin_root(&self, plugin_id: &str) -> Option<PathBuf> {
        if let Some(root) = self.store.lock().unwrap().plugin_root_for(plugin_id) {
            return Some(root);
        }
        let candidate = self.installed_dir().join(plugin_id);
        candidate.is_dir().then_some(candidate)
    }

    pub fn card_snapshot(&self, card_id: &str) -> Option<PluginCardSnapshot> {
        self.registry.card_snapshot(card_id)
    }

    pub fn cards_sync(&self, last_revision: u64) -> CardSyncResponse {
        self.registry.sync_since(last_revision)
    }

    pub async fn status(&self) -> PluginV3HostStatus {
        let supported_capabilities = CapabilityKey::ALL
            .into_iter()
            .filter(|cap| platform_supports_capability(&self.platform, *cap))
            .collect();
        let running_count = self.running.lock().await.len();
        let card_count = self.registry.all_cards().len();
        PluginV3HostStatus {
            api_version: manifest::PLUGIN_API_VERSION,
            status: "phase1-active",
            platform: self.platform.clone(),
            supported_capabilities,
            running_count,
            card_count,
        }
    }

    pub async fn list_plugins(&self) -> Vec<PluginV3Summary> {
        let scanned: Vec<LoadedPluginEntry> = self.store.lock().unwrap().scan(&self.platform);
        let running = self.running.lock().await;
        let faults = self.faults.lock().unwrap();
        scanned
            .into_iter()
            .map(|entry| {
                let id = entry.record.id.clone();
                let status = if matches!(entry.status, PluginRuntimeStatus::IncompatiblePlatform { .. }) {
                    entry.status
                } else if let Some(handle) = running.get(&id) {
                    handle.try_read().ok().and_then(|h| h.as_ref().map(RunningPlugin::status))
                        .unwrap_or(PluginRuntimeStatus::Stopped)
                } else if let Some(fault) = faults.get(&id) {
                    fault.clone()
                } else {
                    PluginRuntimeStatus::Stopped
                };
                let sidecar = entry.manifest.as_ref().and_then(|m| {
                    build_sidecar_security_info(
                        m,
                        self.platform.target,
                        entry.record.approved_sidecar_sha256.as_deref(),
                    )
                });
                PluginV3Summary {
                    id,
                    source: entry.record.source,
                    enabled: entry.record.enabled,
                    reload_epoch: entry.record.reload_epoch,
                    manifest: entry.manifest,
                    status,
                    compatibility_error: entry.compatibility_error,
                    sidecar,
                }
            })
            .collect()
    }

    fn make_delta_sink(&self) -> DeltaSink {
        let buf = self.delta_buffer.clone();
        let notify = self.delta_notify.clone();
        Arc::new(move |delta| {
            buf.lock().unwrap().push(delta);
            notify.notify_one();
        })
    }

    fn make_fault_sink(&self) -> FaultSink {
        let faults = self.faults.clone();
        #[cfg(feature = "desktop")]
        let app = self.app.clone();
        Arc::new(move |plugin_id, status| {
            faults.lock().unwrap().insert(plugin_id.clone(), status.clone());
            #[cfg(feature = "desktop")]
            if let Some(app) = &app {
                let _ = app.emit_to(
                    "main",
                    "plugin-v3-fault",
                    serde_json::json!({ "pluginId": plugin_id, "status": status }),
                );
            }
        })
    }

    async fn runtime(&self, id: &str) -> crate::error::Result<tokio::sync::OwnedRwLockReadGuard<Option<RunningPlugin>, RunningPlugin>> {
        let missing = || crate::error::AppError::new("pluginNotRunning", "插件当前未运行。", true);
        let slot = self.running.lock().await.get(id).cloned().ok_or_else(missing)?;
        tokio::sync::OwnedRwLockReadGuard::try_map(slot.read_owned().await, Option::as_ref)
            .map_err(|_| missing())
    }

    pub async fn start_plugin(self: &Arc<Self>, plugin_id: &str) -> crate::error::Result<()> {
        let _lifecycle = self.lifecycle.lock().await;
        self.start_locked(plugin_id).await
    }

    async fn start_locked(self: &Arc<Self>, plugin_id: &str) -> crate::error::Result<()> {
        if self.shutting_down.load(Ordering::Acquire) {
            return Err(crate::error::AppError::new(
                "pluginHostShuttingDown",
                "插件宿主正在关闭。",
                false,
            ));
        }
        let entry = {
            let store = self.store.lock().unwrap();
            store
                .scan(&self.platform)
                .into_iter()
                .find(|e| e.record.id == plugin_id)
                .ok_or_else(|| crate::error::AppError::invalid("插件未安装或未挂载。"))?
        };
        if !entry.record.enabled {
            return Err(crate::error::AppError::new("PERMISSION_DENIED", "插件已停用。", false));
        }
        if let Some(err) = entry.compatibility_error {
            let se = store::PluginStoreError::from_compat(err);
            return Err(crate::error::AppError::new(&se.code, &se.message, false));
        }
        let manifest = entry
            .manifest
            .ok_or_else(|| crate::error::AppError::invalid("插件清单无效。"))?;

        // Tear down previous generation cleanly first (guaranteed EffectScope zero leaks + shadow cleanup).
        // NEVER wipe `mijia_bridge` grants here — grants persist across reload/restart and are
        // cleared only in `uninstall_plugin()` or isolated automatically by `account_scope`.
        self.stop_locked(plugin_id).await;
        self.faults.lock().unwrap().remove(plugin_id);
        self.registry
            .set_plugin_reload_epoch(plugin_id, entry.record.reload_epoch);

        let running_handle = match &manifest.runtime {
            manifest::RuntimeSpec::Js { .. } => {
                let handle = spawn_js_plugin(
                    manifest,
                    entry.root.clone(),
                    self.platform.clone(),
                    self.backend.clone(),
                    self.registry.clone(),
                    self.make_delta_sink(),
                    self.make_fault_sink(),
                )
                .await
                .map_err(|msg| crate::error::AppError::new("pluginStartFailed", &msg, true))?;
                RunningPlugin::Js(handle)
            }
            manifest::RuntimeSpec::Sidecar { .. } => {
                // Hard L3 high-risk approval gate (ADR-03 / Section 4.5):
                // Must match user-confirmed SHA-256 digest before spawning any native executable.
                let expected_digest =
                    compute_sidecar_approval_digest(&manifest, self.platform.target);
                let approved = expected_digest.is_some()
                    && entry
                        .record
                        .approved_sidecar_sha256
                        .as_deref()
                        .is_some_and(|saved| {
                            saved.eq_ignore_ascii_case(expected_digest.as_deref().unwrap_or(""))
                        });
                if !approved {
                    if entry.record.approved_sidecar_sha256.is_some() || entry.record.enabled {
                        let _ = self
                            .store
                            .lock()
                            .unwrap()
                            .revoke_sidecar_approval(plugin_id);
                    }
                    return Err(crate::error::AppError::new(
                        "PERMISSION_DENIED",
                        "L3 原生插件尚未完成高危授权确认，或可执行文件 SHA-256 已变更，请在「设置 → 插件」输入完整插件 ID 重新确认启用。",
                        false,
                    ));
                }

                let use_shadow = matches!(entry.record.source, PluginSource::Linked { .. });
                let res = spawn_sidecar_plugin(
                    manifest,
                    entry.root.clone(),
                    self.platform.clone(),
                    self.backend.clone(),
                    self.registry.clone(),
                    self.make_delta_sink(),
                    self.make_fault_sink(),
                    SidecarSpawnOptions {
                        use_shadow_copy: use_shadow,
                        data_dir: self.data_dir.clone(),
                        extra_env: Vec::new(),
                        binary_sink: None,
                    },
                )
                .await;
                match res {
                    Ok(handle) => RunningPlugin::Sidecar(handle),
                    Err(err) => {
                        if err.code == "sidecarBlockedBySecuritySoftware" {
                            let fault_status = PluginRuntimeStatus::Faulted {
                                code: protocol::PluginV3ErrorCode::SidecarBlockedBySecuritySoftware,
                                reason: err.message.clone(),
                                at_ms: now_ms(),
                            };
                            (self.make_fault_sink())(plugin_id.to_owned(), fault_status);
                        }
                        return Err(crate::error::AppError::new(&err.code, &err.message, false));
                    }
                }
            }
        };

        let rejected_handle = {
            let mut running = self.running.lock().await;
            if self.shutting_down.load(Ordering::Acquire) {
                Some(running_handle)
            } else {
                running.insert(plugin_id.to_owned(), Arc::new(tokio::sync::RwLock::new(Some(running_handle))));
                None
            }
        };
        if let Some(handle) = rejected_handle {
            let _ = handle.shutdown().await;
            self.stop_locked(plugin_id).await;
            return Err(crate::error::AppError::new(
                "pluginHostShuttingDown",
                "插件宿主正在关闭。",
                false,
            ));
        }

        #[cfg(feature = "desktop")]
        if self.app.is_some() && matches!(entry.record.source, PluginSource::Linked { .. }) {
            self.watch_linked_plugin(plugin_id.to_owned(), entry.root);
        }

        Ok(())
    }

    pub async fn stop_plugin(&self, plugin_id: &str) {
        let _lifecycle = self.lifecycle.lock().await;
        self.stop_locked(plugin_id).await;
    }

    async fn stop_locked(&self, plugin_id: &str) {
        #[cfg(feature = "desktop")]
        self.watchers.lock().unwrap().remove(plugin_id);

        let handle = self.running.lock().await.remove(plugin_id);
        if let Some(handle) = handle {
            retire(handle).await;
        }
        self.backend.service_seam().unregister_plugin(plugin_id);
        if let Some(delta) = self.registry.remove_plugin(plugin_id) {
            self.delta_buffer.lock().unwrap().push(delta);
            self.delta_notify.notify_one();
        }
    }

    pub async fn link_directory(
        self: &Arc<Self>,
        dir: PathBuf,
    ) -> crate::error::Result<PluginV3Summary> {
        let _lifecycle = self.lifecycle.lock().await;
        let (record, manifest) = self
            .store
            .lock()
            .unwrap()
            .link_directory(&dir, &self.platform)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;
        if record.enabled {
            self.start_locked(&record.id).await?;
        } else {
            self.stop_locked(&record.id).await;
        }
        let status = self
            .running
            .lock()
            .await
            .get(&record.id)
            .and_then(|slot| slot.try_read().ok()?.as_ref().map(RunningPlugin::status))
            .unwrap_or(PluginRuntimeStatus::Stopped);
        let sidecar = build_sidecar_security_info(
            &manifest,
            self.platform.target,
            record.approved_sidecar_sha256.as_deref(),
        );
        Ok(PluginV3Summary {
            id: record.id,
            source: record.source,
            enabled: record.enabled,
            reload_epoch: record.reload_epoch,
            manifest: Some(manifest),
            status,
            compatibility_error: None,
            sidecar,
        })
    }

    #[cfg(feature = "desktop")]
    pub async fn import_zip(
        self: &Arc<Self>,
        bytes: &[u8],
    ) -> crate::error::Result<PluginV3Summary> {
        self.import_zip_verified(bytes, None).await
    }

    #[cfg(feature = "desktop")]
    pub async fn import_zip_verified(
        self: &Arc<Self>,
        bytes: &[u8],
        expected_sha256: Option<&str>,
    ) -> crate::error::Result<PluginV3Summary> {
        let _lifecycle = self.lifecycle.lock().await;
        let (record, manifest) = self
            .store
            .lock()
            .unwrap()
            .import_zip_verified(bytes, &self.platform, expected_sha256)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;
        if record.enabled {
            self.start_locked(&record.id).await?;
        } else {
            self.stop_locked(&record.id).await;
        }
        let status = self
            .running
            .lock()
            .await
            .get(&record.id)
            .and_then(|slot| slot.try_read().ok()?.as_ref().map(RunningPlugin::status))
            .unwrap_or(PluginRuntimeStatus::Stopped);
        let sidecar = build_sidecar_security_info(
            &manifest,
            self.platform.target,
            record.approved_sidecar_sha256.as_deref(),
        );
        Ok(PluginV3Summary {
            id: record.id,
            source: record.source,
            enabled: record.enabled,
            reload_epoch: record.reload_epoch,
            manifest: Some(manifest),
            status,
            compatibility_error: None,
            sidecar,
        })
    }

    pub fn installed_versions(&self) -> BTreeMap<String, String> {
        let store = self.store.lock().unwrap();
        let mut versions = BTreeMap::new();
        for entry in store.scan(&self.platform) {
            if let Some(m) = entry.manifest {
                versions.insert(entry.record.id, m.version);
            }
        }
        versions
    }

    #[cfg(feature = "desktop")]
    pub async fn store_index(
        &self,
        registry_url: Option<String>,
    ) -> crate::error::Result<store::StoreCatalogView> {
        let url = registry_url
            .filter(|s| !s.trim().is_empty())
            .or_else(|| std::env::var("MIJIA_PLUGIN_V3_REGISTRY_URL").ok())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| store::DEFAULT_REGISTRY_V3_URL.to_owned());
        let installed = self.installed_versions();
        store::fetch_registry_v3_catalog(&url, &self.platform, &installed)
            .await
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))
    }

    #[cfg(feature = "desktop")]
    pub async fn store_preview_url(
        &self,
        url: String,
    ) -> crate::error::Result<store::StoreUrlPreview> {
        let (download_url, expected_sha) = store::resolve_preview_download_url(&url)
            .await
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))?;
        let bytes =
            store::fetch_https_bounded_bytes(&download_url, manifest::MAX_SIDECAR_ZIP_BYTES)
                .await
                .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))?;
        let installed = self.installed_versions();
        let preview =
            store::inspect_zip_for_preview(&bytes, &self.platform, &installed, download_url)
                .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;
        if let Some(expected) = expected_sha {
            if preview.sha256 != expected {
                return Err(crate::error::AppError::new(
                    "invalidPackage",
                    "下载的插件包 SHA-256 与 GitHub Release 摘要不一致。",
                    false,
                ));
            }
        }
        Ok(preview)
    }

    #[cfg(feature = "desktop")]
    pub async fn store_install_url(
        self: &Arc<Self>,
        download_url: String,
        expected_sha256: Option<String>,
    ) -> crate::error::Result<PluginV3Summary> {
        let bytes =
            store::fetch_https_bounded_bytes(&download_url, manifest::MAX_SIDECAR_ZIP_BYTES)
                .await
                .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))?;
        self.import_zip_verified(&bytes, expected_sha256.as_deref())
            .await
    }

    /// Explicit high-risk double confirmation for L3 Native Sidecar plugins (Section 4.5).
    /// Requires the caller to pass the exact `<pluginId>` and matching current approval digest,
    /// verifies on-disk executable + companion library SHA-256 digests, persists approval, and starts.
    pub async fn approve_sidecar(
        self: &Arc<Self>,
        plugin_id: &str,
        confirmed_plugin_id: &str,
        expected_sha256: &str,
    ) -> crate::error::Result<PluginV3Summary> {
        let _lifecycle = self.lifecycle.lock().await;
        if confirmed_plugin_id.trim() != plugin_id {
            return Err(crate::error::AppError::new(
                "PERMISSION_DENIED",
                "请输入完整的插件 ID 以完成 L3 原生插件高危确认。",
                false,
            ));
        }
        let entry = {
            let store = self.store.lock().unwrap();
            store
                .scan(&self.platform)
                .into_iter()
                .find(|e| e.record.id == plugin_id)
                .ok_or_else(|| crate::error::AppError::invalid("插件未安装或未挂载。"))?
        };
        if let Some(err) = entry.compatibility_error {
            let se = store::PluginStoreError::from_compat(err);
            return Err(crate::error::AppError::new(&se.code, &se.message, false));
        }
        let manifest = entry
            .manifest
            .ok_or_else(|| crate::error::AppError::invalid("插件清单无效。"))?;
        let (bin, _, _) = resolve_sidecar_binary(&manifest, self.platform.target)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;
        let current_digest = compute_sidecar_approval_digest(&manifest, self.platform.target)
            .ok_or_else(|| crate::error::AppError::invalid("无法计算 L3 插件摘要。"))?;
        if !expected_sha256.trim().eq_ignore_ascii_case(&current_digest) {
            return Err(crate::error::AppError::new(
                "DIGEST_MISMATCH",
                "待确认的 L3 插件 SHA-256 摘要已过期或不一致，请刷新插件列表后重新确认。",
                false,
            ));
        }
        // Verify on-disk executable & all companion libraries before persisting approval.
        verify_sidecar_package_digests(&entry.root, bin)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;

        self.store
            .lock()
            .unwrap()
            .approve_sidecar(plugin_id, current_digest.clone())
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;

        if let Err(err) = self.start_locked(plugin_id).await {
            // Keep approval persisted only when spawn didn't fail digest validation;
            // disable running flag so UI reflects actual stopped/faulted state.
            let _ = self.store.lock().unwrap().set_enabled(plugin_id, false);
            return Err(err);
        }

        let record = self
            .store
            .lock()
            .unwrap()
            .get_record(plugin_id)
            .cloned()
            .ok_or_else(|| crate::error::AppError::invalid("插件记录不存在。"))?;
        let status = self
            .running
            .lock()
            .await
            .get(plugin_id)
            .and_then(|slot| slot.try_read().ok()?.as_ref().map(RunningPlugin::status))
            .unwrap_or(PluginRuntimeStatus::Stopped);
        let sidecar = build_sidecar_security_info(
            &manifest,
            self.platform.target,
            record.approved_sidecar_sha256.as_deref(),
        );
        Ok(PluginV3Summary {
            id: record.id,
            source: record.source,
            enabled: record.enabled,
            reload_epoch: record.reload_epoch,
            manifest: Some(manifest),
            status,
            compatibility_error: None,
            sidecar,
        })
    }

    pub async fn reload_plugin(self: &Arc<Self>, plugin_id: &str) -> crate::error::Result<u64> {
        let _lifecycle = self.lifecycle.lock().await;
        let epoch = self
            .store
            .lock()
            .unwrap()
            .bump_reload_epoch(plugin_id)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;
        self.start_locked(plugin_id).await?;
        Ok(epoch)
    }

    pub async fn set_enabled(
        self: &Arc<Self>,
        plugin_id: &str,
        enabled: bool,
    ) -> crate::error::Result<()> {
        let _lifecycle = self.lifecycle.lock().await;
        if enabled {
            // Check L3 sidecar approval BEFORE marking enabled in store.
            let entry = {
                let store = self.store.lock().unwrap();
                store
                    .scan(&self.platform)
                    .into_iter()
                    .find(|e| e.record.id == plugin_id)
                    .ok_or_else(|| crate::error::AppError::invalid("插件未安装或未挂载。"))?
            };
            if let Some(manifest) = &entry.manifest {
                if matches!(manifest.runtime, manifest::RuntimeSpec::Sidecar { .. }) {
                    let expected = compute_sidecar_approval_digest(manifest, self.platform.target);
                    let ok = expected.is_some()
                        && entry
                            .record
                            .approved_sidecar_sha256
                            .as_deref()
                            .is_some_and(|saved| {
                                saved.eq_ignore_ascii_case(expected.as_deref().unwrap_or(""))
                            });
                    if !ok {
                        if entry.record.approved_sidecar_sha256.is_some() {
                            let _ = self
                                .store
                                .lock()
                                .unwrap()
                                .revoke_sidecar_approval(plugin_id);
                        }
                        return Err(crate::error::AppError::new(
                            "PERMISSION_DENIED",
                            "L3 原生插件尚未完成高危授权确认，或可执行文件 SHA-256 已变更，请在「设置 → 插件」输入完整插件 ID 重新确认启用。",
                            false,
                        ));
                    }
                }
            }
        }
        self.store
            .lock()
            .unwrap()
            .set_enabled(plugin_id, enabled)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;
        if enabled {
            if let Err(err) = self.start_locked(plugin_id).await {
                let _ = self.store.lock().unwrap().set_enabled(plugin_id, false);
                return Err(err);
            }
        } else {
            self.stop_locked(plugin_id).await;
        }
        Ok(())
    }

    pub async fn uninstall_plugin(&self, plugin_id: &str) -> crate::error::Result<()> {
        let _lifecycle = self.lifecycle.lock().await;
        self.stop_locked(plugin_id).await;
        self.faults.lock().unwrap().remove(plugin_id);
        self.backend.mijia_bridge().remove_plugin(plugin_id);
        self.backend.storage_clear_plugin(plugin_id).await;
        self.store
            .lock()
            .unwrap()
            .remove(plugin_id)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))
    }

    pub async fn logs_for(&self, plugin_id: &str) -> Vec<PluginLogEntry> {
        self.running
            .lock()
            .await
            .get(plugin_id)
            .and_then(|slot| slot.try_read().ok()?.as_ref().map(RunningPlugin::logs))
            .unwrap_or_default()
    }

    pub async fn dispatch_card_action(
        &self,
        card_id: &str,
        action: String,
        value: Option<Value>,
    ) -> crate::error::Result<()> {
        let rest = card_id
            .strip_prefix(crate::widget_layout::PLUGIN_CARD_PREFIX)
            .ok_or_else(|| crate::error::AppError::invalid("无效的插件卡片 ID。"))?;
        let (plugin_id, device_id) = rest
            .split_once(':')
            .ok_or_else(|| crate::error::AppError::invalid("无效的插件卡片 ID 格式。"))?;
        let handle = self.runtime(plugin_id).await?;
        handle
            .dispatch_card_action(CardActionPayload {
                device_id: device_id.to_owned(),
                action,
                value,
            })
            .await
            .map_err(|msg| crate::error::AppError::new("pluginActionFailed", &msg, true))
    }

    pub async fn render_detail(&self, card_id: &str) -> crate::error::Result<Vec<BlockNode>> {
        let rest = card_id
            .strip_prefix(crate::widget_layout::PLUGIN_CARD_PREFIX)
            .ok_or_else(|| crate::error::AppError::invalid("无效的插件卡片 ID。"))?;
        let (plugin_id, device_id) = rest
            .split_once(':')
            .ok_or_else(|| crate::error::AppError::invalid("无效的插件卡片 ID 格式。"))?;
        let raw = {
            let handle = self.runtime(plugin_id).await?;
            handle
                .render_detail(device_id.to_owned())
                .await
                .map_err(|msg| crate::error::AppError::new("pluginDetailFailed", &msg, true))?
        };
        let blocks: Vec<BlockNode> = serde_json::from_value(raw).map_err(|e| {
            crate::error::AppError::new(
                "pluginInvalidDetail",
                &format!("插件详情积木树格式无效：{e}"),
                false,
            )
        })?;
        if !blocks.is_empty() {
            return Ok(blocks);
        }
        // Clean read-only fallback when a card-only plugin does not implement `renderDetail`.
        let Some(view) = self.registry.device_view(card_id) else {
            return Ok(Vec::new());
        };
        let mut fallback = vec![BlockNode::Header {
            block_id: "auto-header".into(),
            title: view.descriptor.name.clone(),
            subtitle: view.snapshot.as_ref().map(|s| s.subtitle.clone()),
            artwork: view.snapshot.as_ref().and_then(|s| s.artwork.clone()),
            badge: None,
            connection: None,
            metrics: None,
            status: None,
        }];
        let items: Vec<ReadingBlockItem> = view
            .descriptor
            .properties
            .iter()
            .filter(|(_, schema)| schema.readable)
            .map(|(prop_key, schema)| ReadingBlockItem {
                id: prop_key.clone(),
                label: schema.label.clone(),
                value: format_card_property_value(
                    view.properties.get(prop_key),
                    Some(schema),
                    None,
                    None,
                ),
                unit: schema.unit.clone(),
                icon: None,
            })
            .collect();
        if !items.is_empty() {
            fallback.push(BlockNode::Readings {
                block_id: "auto-readings".into(),
                title: Some("设备状态".into()),
                items,
            });
        }
        Ok(fallback)
    }

    pub async fn dispatch_block_action(
        &self,
        card_id: &str,
        block_id: String,
        action: String,
        value: Option<Value>,
        file_handle: Option<backend::ScopedFileHandleMeta>,
    ) -> crate::error::Result<()> {
        let rest = card_id
            .strip_prefix(crate::widget_layout::PLUGIN_CARD_PREFIX)
            .ok_or_else(|| crate::error::AppError::invalid("无效的插件卡片 ID。"))?;
        let (plugin_id, device_id) = rest
            .split_once(':')
            .ok_or_else(|| crate::error::AppError::invalid("无效的插件卡片 ID 格式。"))?;
        let resolved_file_handle = file_handle.or_else(|| {
            value
                .as_ref()
                .and_then(|v| serde_json::from_value::<backend::ScopedFileHandleMeta>(v.clone()).ok())
        });
        let handle = self.runtime(plugin_id).await?;
        handle
            .dispatch_block_action(BlockActionPayload {
                device_id: device_id.to_owned(),
                block_id,
                action,
                value,
                file_handle: resolved_file_handle,
            })
            .await
            .map_err(|msg| crate::error::AppError::new("pluginActionFailed", &msg, true))
    }

    pub fn resolve_clamped_files_request(
        &self,
        card_id: &str,
        accept: &[String],
        max_bytes: u64,
    ) -> crate::error::Result<(String, Vec<String>, u64)> {
        let rest = card_id
            .strip_prefix(crate::widget_layout::PLUGIN_CARD_PREFIX)
            .ok_or_else(|| crate::error::AppError::invalid("无效的插件卡片 ID。"))?;
        let (plugin_id, _device_id) = rest
            .split_once(':')
            .ok_or_else(|| crate::error::AppError::invalid("无效的插件卡片 ID 格式。"))?;
        let manifest = {
            let store = self.store.lock().unwrap();
            let root = store
                .plugin_root_for(plugin_id)
                .ok_or_else(|| crate::error::AppError::new("pluginNotRunning", "插件未安装或未挂载。", false))?;
            store::read_manifest_from_dir(&root)
                .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?
        };
        let policy = manifest::resolve_files_policy(&manifest, backend::MAX_SCOPED_FILE_BYTES)
            .ok_or_else(|| {
                crate::error::AppError::new(
                    "PERMISSION_DENIED",
                    "插件未声明 permissions.files 权限，禁止打开文件选择器。",
                    false,
                )
            })?;
        let (clamped_accept, clamped_max) =
            manifest::clamp_files_request(&policy, accept, max_bytes)
                .map_err(|msg| crate::error::AppError::new("PERMISSION_DENIED", msg, false))?;
        Ok((plugin_id.to_owned(), clamped_accept, clamped_max))
    }

    pub async fn open_scoped_file(
        &self,
        card_id: &str,
        path: &Path,
        accept: &[String],
        max_bytes: u64,
    ) -> crate::error::Result<backend::ScopedFileHandleMeta> {
        let (plugin_id, clamped_accept, clamped_max) =
            self.resolve_clamped_files_request(card_id, accept, max_bytes)?;
        let handle = self.runtime(&plugin_id).await?;
        let meta = self
            .backend
            .file_open_scoped(&plugin_id, path, &clamped_accept, clamped_max)
            .map_err(|e| crate::error::AppError::new(&e.code, &e.message, false))?;
        if !handle.register_file_handle(meta.handle_id.clone()) {
            let _ = self.backend.file_close(&plugin_id, &meta.handle_id).await;
            return Err(crate::error::AppError::new(
                "TOO_MANY_INFLIGHT",
                "插件作用域已关闭或打开文件句柄数量已达上限。",
                false,
            ));
        }
        Ok(meta)
    }

    pub async fn shutdown(&self) {
        let _lifecycle = self.lifecycle.lock().await;
        self.shutting_down.store(true, Ordering::Release);
        #[cfg(feature = "desktop")]
        self.watchers.lock().unwrap().clear();

        let handles = std::mem::take(&mut *self.running.lock().await);
        for (pid, slot) in handles {
            retire(slot).await;
            self.backend.service_seam().unregister_plugin(&pid);
            let _ = self.registry.remove_plugin(&pid);
        }
        let _ = cleanup_orphan_shadow_dirs(&self.data_dir);
        self.backend.shutdown().await;
    }

    #[cfg(feature = "desktop")]
    fn watch_linked_plugin(self: &Arc<Self>, plugin_id: String, root: PathBuf) {
        use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
        let (tx, mut rx) = tokio::sync::mpsc::channel::<()>(16);
        let Ok(mut watcher) = RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                if let Ok(ev) = res {
                    if !matches!(ev.kind, notify::EventKind::Access(_)) {
                        let ignore = !ev.paths.is_empty()
                            && ev.paths.iter().all(|p| {
                                p.components().any(|c| {
                                    matches!(
                                        c.as_os_str().to_str(),
                                        Some("target" | ".shadow" | ".git")
                                    )
                                })
                            });
                        if !ignore {
                            let _ = tx.try_send(());
                        }
                    }
                }
            },
            Config::default(),
        ) else {
            return;
        };
        if watcher.watch(&root, RecursiveMode::Recursive).is_err() {
            return;
        }
        self.watchers
            .lock()
            .unwrap()
            .insert(plugin_id.clone(), watcher);

        let host = Arc::downgrade(self);
        tauri::async_runtime::spawn(async move {
            while rx.recv().await.is_some() {
                // 80ms debounce window (Architecture Plan Section 3.1)
                tokio::time::sleep(Duration::from_millis(80)).await;
                while rx.try_recv().is_ok() {}
                let Some(host) = host.upgrade() else { break };
                let still_linked = host
                    .store
                    .lock()
                    .unwrap()
                    .get_record(&plugin_id)
                    .is_some_and(|r| r.enabled && matches!(r.source, PluginSource::Linked { .. }));
                if !still_linked {
                    break;
                }
                let _ = host.reload_plugin(&plugin_id).await;
            }
        });
    }

    #[cfg(feature = "desktop")]
    pub fn install(app: &tauri::AppHandle) -> crate::error::Result<()> {
        let data_dir = app
            .path()
            .app_local_data_dir()
            .map(|dir| dir.join("plugins-v3"))
            .unwrap_or_else(|_| default_data_dir());
        let platform = HostPlatform::current();
        let app_for_port = app.clone();
        let port_blacklist = net_security::HostPortBlacklist::new(Arc::new(move || {
            app_for_port
                .try_state::<crate::app_runtime::Runtime>()
                .map(|rt| rt.settings.get().mcp.local_port)
                .unwrap_or(net_security::DEFAULT_MCP_PORT)
        }));
        let backend: Arc<dyn PluginBackend> = Arc::new(
            backend::NativePluginBackend::new_with_app(
                data_dir.clone(),
                platform.clone(),
                port_blacklist,
                Some(app.clone()),
            ),
        );
        let mut host = Self::new(platform, data_dir, backend)?;
        host.app = Some(app.clone());
        #[cfg(windows)]
        {
            host._power_signals = native_io::power::PowerSignals::register();
        }
        let host = Arc::new(host);
        app.manage(host.clone());

        // Spawn 10Hz (100ms trailing-edge) coalesced card delta emitter.
        let emitter_host = Arc::downgrade(&host);
        let app_handle = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let Some(h) = emitter_host.upgrade() else { break };
                h.delta_notify.notified().await;
                tokio::time::sleep(Duration::from_millis(100)).await;
                let delta = h.delta_buffer.lock().unwrap().drain();
                if let Some(delta) = delta {
                    let _ = app_handle.emit_to("main", "plugin-v3-card-delta", &delta);
                    if let Some(widgets) =
                        app_handle.try_state::<Arc<crate::desktop_widgets::Widgets>>()
                    {
                        widgets.publish_plugin_v3_delta(&delta);
                    }
                }
            }
        });

        // Boot enabled compatible plugins on startup (Gate 3 skips incompatible plugins safely;
        // L3 Sidecars additionally require persisted SHA-256 approval matching current manifest).
        let startup_host = host.clone();
        tauri::async_runtime::spawn(async move {
            let candidates: Vec<String> = {
                let store = startup_host.store.lock().unwrap();
                store
                    .scan(&startup_host.platform)
                    .into_iter()
                    .filter(|e| {
                        e.record.enabled
                            && e.compatibility_error.is_none()
                            && e.manifest.as_ref().is_some_and(|m| match &m.runtime {
                                manifest::RuntimeSpec::Js { .. } => true,
                                manifest::RuntimeSpec::Sidecar { .. } => {
                                    let expected = compute_sidecar_approval_digest(
                                        m,
                                        startup_host.platform.target,
                                    );
                                    expected.as_deref().is_some_and(|exp| {
                                        e.record
                                            .approved_sidecar_sha256
                                            .as_deref()
                                            .is_some_and(|saved| saved.eq_ignore_ascii_case(exp))
                                    })
                                }
                            })
                    })
                    .map(|e| e.record.id)
                    .collect()
            };
            for id in candidates {
                let _ = startup_host.start_plugin(&id).await;
            }
        });

        Ok(())
    }
}

#[cfg(feature = "desktop")]
fn ensure_main_window(window: &tauri::Window) -> crate::error::Result<()> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err(crate::error::AppError::new(
            "permissionDenied",
            "仅主窗口允许调用插件管理与详情接口。",
            false,
        ))
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_host_status(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
) -> crate::error::Result<PluginV3HostStatus> {
    ensure_main_window(&window)?;
    Ok(host.status().await)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_list(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
) -> crate::error::Result<Vec<PluginV3Summary>> {
    ensure_main_window(&window)?;
    Ok(host.list_plugins().await)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_link_dir(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    path: String,
) -> crate::error::Result<PluginV3Summary> {
    ensure_main_window(&window)?;
    host.inner().link_directory(PathBuf::from(path)).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_import_zip(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    bytes: Vec<u8>,
) -> crate::error::Result<PluginV3Summary> {
    ensure_main_window(&window)?;
    host.inner().import_zip(&bytes).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_reload(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    plugin_id: String,
) -> crate::error::Result<u64> {
    ensure_main_window(&window)?;
    host.inner().reload_plugin(&plugin_id).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_set_enabled(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    plugin_id: String,
    enabled: bool,
) -> crate::error::Result<()> {
    ensure_main_window(&window)?;
    host.inner().set_enabled(&plugin_id, enabled).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_approve_sidecar(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    plugin_id: String,
    confirmed_plugin_id: String,
    sha256: String,
) -> crate::error::Result<PluginV3Summary> {
    ensure_main_window(&window)?;
    host.inner()
        .approve_sidecar(&plugin_id, &confirmed_plugin_id, &sha256)
        .await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_uninstall(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    plugin_id: String,
) -> crate::error::Result<()> {
    ensure_main_window(&window)?;
    host.inner().uninstall_plugin(&plugin_id).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_logs(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    plugin_id: String,
) -> crate::error::Result<Vec<PluginLogEntry>> {
    ensure_main_window(&window)?;
    Ok(host.logs_for(&plugin_id).await)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) fn plugin_v3_standard_services(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
) -> crate::error::Result<Vec<service_seam::StandardServiceSummary>> {
    ensure_main_window(&window)?;
    Ok(host.list_standard_services())
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) fn plugin_v3_set_standard_service_provider(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    service_name: String,
    provider_plugin_id: String,
) -> crate::error::Result<Vec<service_seam::StandardServiceSummary>> {
    ensure_main_window(&window)?;
    host.set_standard_service_provider(&service_name, &provider_plugin_id)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_get_mijia_grant(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    state: tauri::State<'_, crate::state::AppState>,
    plugin_id: String,
) -> crate::error::Result<mijia_bridge::MijiaPluginGrant> {
    ensure_main_window(&window)?;
    let scope = state.account_scope().await.ok();
    host.sync_mijia_account_scope(scope.as_deref()).await;
    match scope.as_deref() {
        Some(acct) => Ok(host.mijia_grant_for_scope(Some(acct), &plugin_id)),
        None => Ok(mijia_bridge::MijiaPluginGrant::default()),
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_set_mijia_grant(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    state: tauri::State<'_, crate::state::AppState>,
    plugin_id: String,
    grant: mijia_bridge::MijiaPluginGrant,
) -> crate::error::Result<mijia_bridge::MijiaPluginGrant> {
    ensure_main_window(&window)?;
    let scope = state.account_scope().await.map_err(|_| {
        crate::error::AppError::new(
            "permissionDenied",
            "请先登录米家账号后再配置该插件的米家联动授权。",
            false,
        )
    })?;
    host.sync_mijia_account_scope(Some(&scope)).await;
    host.set_mijia_grant_for_scope(Some(&scope), &plugin_id, grant)
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_store_index(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    registry_url: Option<String>,
) -> crate::error::Result<store::StoreCatalogView> {
    ensure_main_window(&window)?;
    host.inner().store_index(registry_url).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_store_preview_url(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    url: String,
) -> crate::error::Result<store::StoreUrlPreview> {
    ensure_main_window(&window)?;
    host.inner().store_preview_url(url).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_store_install_url(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    download_url: String,
    expected_sha256: Option<String>,
) -> crate::error::Result<PluginV3Summary> {
    ensure_main_window(&window)?;
    host.inner()
        .store_install_url(download_url, expected_sha256)
        .await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) fn plugin_v3_cards_sync(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    last_revision: u64,
) -> crate::error::Result<CardSyncResponse> {
    ensure_main_window(&window)?;
    Ok(host.cards_sync(last_revision))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_card_action(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    card_id: String,
    action: String,
    value: Option<Value>,
) -> crate::error::Result<()> {
    ensure_main_window(&window)?;
    host.dispatch_card_action(&card_id, action, value).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_render_detail(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    card_id: String,
) -> crate::error::Result<Vec<BlockNode>> {
    ensure_main_window(&window)?;
    host.render_detail(&card_id).await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_block_action(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    card_id: String,
    block_id: String,
    action: String,
    value: Option<Value>,
    file_handle: Option<backend::ScopedFileHandleMeta>,
) -> crate::error::Result<()> {
    ensure_main_window(&window)?;
    host.dispatch_block_action(&card_id, block_id, action, value, file_handle)
        .await
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_pick_and_import_zip(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
) -> crate::error::Result<Option<PluginV3Summary>> {
    use tauri_plugin_dialog::DialogExt;
    ensure_main_window(&window)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .add_filter("插件压缩包", &["zip"])
        .pick_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(picked) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|_| crate::error::AppError::invalid("请选择本地插件压缩包（.zip）。"))?;
    let meta = std::fs::symlink_metadata(&path)
        .map_err(|_| crate::error::AppError::invalid("无法读取所选压缩包元数据。"))?;
    if assets::is_reparse_or_symlink(&meta) || !meta.is_file() {
        return Err(crate::error::AppError::new(
            "invalidPackage",
            "仅允许导入普通本地 ZIP 压缩包文件。",
            false,
        ));
    }
    if meta.len() == 0 || meta.len() > manifest::MAX_SIDECAR_ZIP_BYTES {
        return Err(crate::error::AppError::new(
            "invalidPackage",
            "插件压缩包大小超出允许范围。",
            false,
        ));
    }
    let bytes = std::fs::read(&path)
        .map_err(|_| crate::error::AppError::invalid("无法读取所选插件压缩包。"))?;
    let summary = host.inner().import_zip(&bytes).await?;
    Ok(Some(summary))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_pick_dir(
    window: tauri::Window,
) -> crate::error::Result<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    ensure_main_window(&window)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    window.dialog().file().pick_folder(move |path| {
        let _ = tx.send(path);
    });
    let Some(picked) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|_| crate::error::AppError::invalid("请选择本地文件系统目录。"))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_pick_file(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
    card_id: String,
    accept: Vec<String>,
    max_bytes: u64,
) -> crate::error::Result<Option<backend::ScopedFileHandleMeta>> {
    use tauri_plugin_dialog::DialogExt;
    ensure_main_window(&window)?;
    // Validate `permissions.files` and clamp `accept`/`max_bytes` BEFORE opening the OS dialog!
    let (_plugin_id, clamped_accept, clamped_max) =
        host.resolve_clamped_files_request(&card_id, &accept, max_bytes)?;
    let exts: Vec<String> = clamped_accept
        .iter()
        .filter_map(|raw| {
            let s = raw.trim().trim_start_matches('*').trim_start_matches('.');
            (!s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
                .then(|| s.to_ascii_lowercase())
        })
        .collect();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = window.dialog().file();
    if !exts.is_empty() {
        let refs: Vec<&str> = exts.iter().map(String::as_str).collect();
        builder = builder.add_filter("允许的文件", &refs);
    }
    builder.pick_file(move |path| {
        let _ = tx.send(path);
    });
    let Some(picked) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|_| crate::error::AppError::invalid("请选择本地文件。"))?;
    let meta = host
        .open_scoped_file(&card_id, &path, &clamped_accept, clamped_max)
        .await?;
    Ok(Some(meta))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_hardware_service_status(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
) -> crate::error::Result<hardware_l2::HardwareServiceStatus> {
    ensure_main_window(&window)?;
    host.backend
        .hardware_status("__host__")
        .await
        .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn plugin_v3_install_hardware_service(
    window: tauri::Window,
    host: tauri::State<'_, Arc<PluginV3Host>>,
) -> crate::error::Result<hardware_l2::HardwareServiceStatus> {
    ensure_main_window(&window)?;
    let platform = host.platform.clone();
    tokio::task::spawn_blocking(move || hardware_l2::install_hardware_service_via_uac(&platform))
        .await
        .map_err(|_| crate::error::AppError::new("hardwareServiceInstallFailed", "安装服务任务异常。", true))??;
    host.backend
        .hardware_status("__host__")
        .await
        .map_err(|e| crate::error::AppError::new(&e.code, &e.message, true))
}

#[cfg(test)]
mod golden_fixtures {
    use super::{
        manifest::{
            check_platform_compatibility, validate_manifest_cross_platform,
            validate_manifest_structure, CapabilityHintSeverity, CapabilityKey, HostPlatform,
            PackageKind, PluginManifestV3, TargetPlatform,
        },
        mcp_contract::{
            PluginControlDeviceArgs, PluginListDevicesArgs, PluginMcpJournalRecord,
            PluginMcpSettings, PluginReadDeviceArgs,
        },
        protocol::{
            derive_card_subtitle, BlockNode, CausalContext, DeviceCapabilityDescriptor,
            PluginCardDelta, PluginCardSnapshot, PluginV3ErrorCode, PublishStatePayload,
            ServiceCallMeta, ServiceHandleState, ServiceProvideParams, ServiceUseParams,
        },
        registry_schema::RegistryV3Index,
    };
    use serde::Deserialize;

    const FIXTURE_MANIFEST_JS: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/manifest-js-cross-platform.json");
    const FIXTURE_MANIFEST_PORTABLE: &str = include_str!(
        "../../../packages/plugin-sdk/fixtures/manifest-windows-portable-telemetry.json"
    );
    const FIXTURE_MANIFEST_SIDECAR: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/manifest-sidecar-multiarch.json");
    const FIXTURE_DEVICE_AND_CARD: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/device-and-card.json");
    const FIXTURE_BLOCKS_TREE: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/blocks-tree.json");
    const FIXTURE_SERVICE_CAUSAL: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/service-seam-and-causal.json");
    const FIXTURE_REGISTRY_V3: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/registry-v3.json");
    const FIXTURE_MCP_CONTRACT: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/mcp-contract.json");

    #[test]
    fn golden_manifests_roundtrip_and_pass_platform_gates() {
        let js: PluginManifestV3 = serde_json::from_str(FIXTURE_MANIFEST_JS).unwrap();
        validate_manifest_cross_platform(&js).unwrap();
        let mac = HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10");
        let report = check_platform_compatibility(&js, &mac).unwrap();
        assert!(report
            .unavailable_optional_capabilities
            .contains(&CapabilityKey::DesktopWidgets));

        let portable_manifest: PluginManifestV3 =
            serde_json::from_str(FIXTURE_MANIFEST_PORTABLE).unwrap();
        validate_manifest_cross_platform(&portable_manifest).unwrap();
        let win_portable =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let portable_report =
            check_platform_compatibility(&portable_manifest, &win_portable).unwrap();
        assert!(portable_report
            .active_capabilities
            .contains(&CapabilityKey::Telemetry));
        assert!(portable_report
            .unavailable_optional_capabilities
            .contains(&CapabilityKey::TelemetryService));
        assert!(portable_report.hints.iter().any(|h| {
            h.capability == CapabilityKey::Telemetry
                && h.severity == CapabilityHintSeverity::Info
                && h.code == "windowsPortableBasicTelemetry"
        }));
        assert!(portable_report.hints.iter().any(|h| {
            h.capability == CapabilityKey::TelemetryService
                && h.severity == CapabilityHintSeverity::Error
                && h.code == "telemetryServiceRequiresWindowsInstaller"
        }));

        let sidecar: PluginManifestV3 = serde_json::from_str(FIXTURE_MANIFEST_SIDECAR).unwrap();
        validate_manifest_cross_platform(&sidecar).unwrap();
        let win_arm =
            HostPlatform::new(TargetPlatform::WindowsArm64, PackageKind::Installer, "0.1.10");
        assert!(check_platform_compatibility(&sidecar, &win_arm).is_ok());
        assert!(check_platform_compatibility(&sidecar, &mac).is_err());

        let re_encoded = serde_json::to_string(&sidecar).unwrap();
        let re_parsed: PluginManifestV3 = serde_json::from_str(&re_encoded).unwrap();
        validate_manifest_structure(&re_parsed).unwrap();
        assert_eq!(sidecar, re_parsed);
    }

    #[test]
    fn golden_device_card_subtitle_decimals_and_enum_label_match() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct DeviceCardFixture {
            descriptor: DeviceCapabilityDescriptor,
            publish_state: PublishStatePayload,
            expected_subtitle: String,
            snapshot: PluginCardSnapshot,
            delta: PluginCardDelta,
        }

        let fixture: DeviceCardFixture =
            serde_json::from_str(FIXTURE_DEVICE_AND_CARD).unwrap();
        assert!(fixture
            .descriptor
            .actions
            .values()
            .all(|a| a.has_strict_object_schema()));
        let card = fixture.descriptor.card.as_ref().unwrap();
        let props = fixture.publish_state.properties.as_ref().unwrap();
        let derived = derive_card_subtitle(&card.subtitle, props, &fixture.descriptor.properties);
        assert_eq!(derived, fixture.expected_subtitle);
        assert_eq!(fixture.snapshot.subtitle, fixture.expected_subtitle);
        assert_eq!(fixture.delta.ops.len(), 3);
    }

    #[test]
    fn golden_blocks_service_registry_and_mcp_fixtures_roundtrip() {
        let blocks: Vec<BlockNode> = serde_json::from_str(FIXTURE_BLOCKS_TREE).unwrap();
        assert_eq!(blocks.len(), 13);
        let re_blocks: Vec<BlockNode> =
            serde_json::from_str(&serde_json::to_string(&blocks).unwrap()).unwrap();
        assert_eq!(blocks, re_blocks);

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct ServiceCausalFixture {
            provide: ServiceProvideParams,
            #[serde(rename = "use")]
            consume: ServiceUseParams,
            state: ServiceHandleState,
            meta: ServiceCallMeta,
            error_codes: Vec<PluginV3ErrorCode>,
        }
        let sc: ServiceCausalFixture = serde_json::from_str(FIXTURE_SERVICE_CAUSAL).unwrap();
        assert_eq!(sc.provide.name, "openrgb.lighting");
        assert_eq!(sc.consume.name, "standard.lighting");
        assert_eq!(sc.state, ServiceHandleState::Available);
        let next: CausalContext = sc.meta.causal.advance("flydigi.bs2-pro").unwrap();
        assert_eq!(next.hop, 2);
        assert_eq!(sc.error_codes.len(), 16);

        let registry: RegistryV3Index = serde_json::from_str(FIXTURE_REGISTRY_V3).unwrap();
        registry.validate().unwrap();
        assert_eq!(registry.plugins.len(), 2);

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct McpFixture {
            settings: PluginMcpSettings,
            list_args: PluginListDevicesArgs,
            read_args: PluginReadDeviceArgs,
            control_args: PluginControlDeviceArgs,
            journal_record: PluginMcpJournalRecord,
        }
        let mcp: McpFixture = serde_json::from_str(FIXTURE_MCP_CONTRACT).unwrap();
        assert!(mcp.settings.expose_plugins);
        assert_eq!(mcp.list_args.plugin_id.as_deref(), Some("flydigi.bs2-pro"));
        assert_eq!(mcp.read_args.card_id, "@plugin:flydigi.bs2-pro:bs2-pro-main");
        assert_eq!(mcp.control_args.target, "mode");
        assert!(!mcp.journal_record.can_replay());
    }

    #[test]
    fn default_data_dir_uses_client_identifier_directory() {
        let dir = super::default_data_dir();
        let text = dir.to_string_lossy().replace('\\', "/");
        assert!(
            text.ends_with("io.mijiadesktop.client/plugins-v3"),
            "unexpected data dir: {text}"
        );
    }

    #[test]
    fn coalesced_delta_buffer_merges_multi_plugin_and_multi_patch_with_revision_range() {
        use super::{
            protocol::{CardConnectionState, CardOp, DeviceCategory, PluginCardPatch},
            CoalescedDeltaBuffer,
        };

        let mut buf = CoalescedDeltaBuffer::default();
        buf.push(PluginCardDelta {
            from_revision: Some(2),
            revision: 2,
            plugin_id: "plugin.a".into(),
            ops: vec![CardOp::Patch {
                patch: PluginCardPatch {
                    card_id: "@plugin:plugin.a:dev1".into(),
                    name: Some("设备 A".into()),
                    ..Default::default()
                },
            }],
        });
        buf.push(PluginCardDelta {
            from_revision: Some(3),
            revision: 3,
            plugin_id: "plugin.a".into(),
            ops: vec![CardOp::Patch {
                patch: PluginCardPatch {
                    card_id: "@plugin:plugin.a:dev1".into(),
                    subtitle: Some("2400 rpm".into()),
                    ..Default::default()
                },
            }],
        });
        buf.push(PluginCardDelta {
            from_revision: Some(4),
            revision: 4,
            plugin_id: "plugin.b".into(),
            ops: vec![CardOp::Upsert {
                card: PluginCardSnapshot {
                    card_id: "@plugin:plugin.b:dev2".into(),
                    plugin_id: "plugin.b".into(),
                    device_id: "dev2".into(),
                    name: "设备 B".into(),
                    category: DeviceCategory::Other,
                    artwork: None,
                    connection: CardConnectionState::Connected,
                    subtitle: "在线".into(),
                    projection_parts: vec![],
                    active: true,
                    shortcut: None,
                    large_presentation: None,
                    large_state: None,
                    reload_epoch: 1,
                    revision: 4,
                },
            }],
        });

        let batch = buf.drain().expect("must emit one coalesced batch");
        assert_eq!(batch.from_revision, Some(2));
        assert_eq!(batch.revision, 4);
        assert_eq!(batch.plugin_id, "*");
        assert_eq!(batch.ops.len(), 2);

        // Patch + Patch on plugin.a must preserve BOTH `name` and `subtitle`.
        let op_a = batch
            .ops
            .iter()
            .find(|op| matches!(op, CardOp::Patch { patch } if patch.card_id == "@plugin:plugin.a:dev1"))
            .expect("plugin.a patch preserved");
        match op_a {
            CardOp::Patch { patch } => {
                assert_eq!(patch.name.as_deref(), Some("设备 A"));
                assert_eq!(patch.subtitle.as_deref(), Some("2400 rpm"));
            }
            _ => unreachable!(),
        }
        assert!(batch.ops.iter().any(|op| matches!(op, CardOp::Upsert { card } if card.card_id == "@plugin:plugin.b:dev2")));
        assert!(buf.drain().is_none());
    }

    #[tokio::test]
    async fn mijia_grant_persists_across_reload_and_restart_and_isolates_accounts() {
        use super::{
            backend::{MockFixtureData, MockPluginBackend},
            manifest::{HostPlatform, PackageKind, TargetPlatform},
            mijia_bridge::MijiaPluginGrant,
            PluginV3Host,
        };
        use serde_json::json;
        use std::{fs, sync::Arc};

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("plugins-v3");
        let plugin_dir = tmp.path().join("mijia-grant-plugin");
        fs::create_dir_all(plugin_dir.join("dist")).unwrap();
        fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_string_pretty(&json!({
                "apiVersion": 3,
                "id": "demo.mijia.persist",
                "name": "Mijia Persist Demo",
                "version": "1.0.0",
                "minHost": "0.1.10",
                "platforms": ["windows"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" },
                "permissions": { "mijia": { "read": true, "write": true, "scenes": true } }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            plugin_dir.join("dist/index.mjs"),
            r#"
            let ctxRef = null;
            export default {
              setup(ctx) {
                ctxRef = ctx;
                ctx.devices.register({
                  deviceId: 'bridge',
                  name: 'Bridge',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {
                    status: { label: '状态', valueType: 'string', readable: true, writable: false }
                  },
                  actions: {
                    ping: {
                      label: '测试写入',
                      description: '写入米家属性',
                      inputSchema: { type: 'object', properties: {}, additionalProperties: false },
                      riskTier: 'L1',
                      idempotent: true
                    }
                  },
                  card: { subtitle: [{ prop: 'status' }] }
                });
                ctx.devices.publishState('bridge', { connection: 'connected', properties: { status: 'ready' } });
              },
              async onCardAction({ action }) {
                if (action === 'ping') {
                  await ctxRef.mijia.setProperty('home-A', 'did-1', 2, 1, true);
                  ctxRef.devices.publishState('bridge', { properties: { status: 'ok' } });
                }
              }
            };
            "#,
        )
        .unwrap();

        let platform =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");

        // Session 1: default-open under acct-A works immediately; explicit restriction persists across reload & restart!
        let backend1 = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        let host1 = Arc::new(PluginV3Host::new(platform.clone(), data_dir.clone(), backend1).unwrap());
        host1.sync_mijia_account_scope(Some("acct-A")).await;
        host1.link_directory(plugin_dir.clone()).await.unwrap();
        assert!(host1
            .mijia_grant_for_scope(Some("acct-A"), "demo.mijia.persist")
            .allow_write);
        host1
            .dispatch_card_action("@plugin:demo.mijia.persist:bridge", "ping".into(), None)
            .await
            .unwrap();
        assert_eq!(
            host1
                .card_snapshot("@plugin:demo.mijia.persist:bridge")
                .unwrap()
                .subtitle,
            "ok"
        );

        // Explicitly restrict acct-A to read-only -> persists across reload & cold restart, while acct-B stays isolated!
        host1
            .set_mijia_grant_for_scope(
                Some("acct-A"),
                "demo.mijia.persist",
                MijiaPluginGrant {
                    allowed_homes: vec!["home-A".into()],
                    allow_read: true,
                    allow_write: false,
                    allow_scenes: false,
                },
            )
            .unwrap();

        host1.reload_plugin("demo.mijia.persist").await.unwrap();
        assert!(!host1
            .mijia_grant_for_scope(Some("acct-A"), "demo.mijia.persist")
            .allow_write);
        let denied_reload = host1
            .dispatch_card_action("@plugin:demo.mijia.persist:bridge", "ping".into(), None)
            .await
            .unwrap_err();
        assert!(
            denied_reload.message.contains("未") || denied_reload.message.contains("PERMISSION_DENIED"),
            "explicit acct-A restriction must survive reload, got: {denied_reload:?}"
        );
        host1.shutdown().await;

        // Session 2: cold restart (`PluginV3Host::new` + `start_plugin`) -> acct-A restriction STILL persists!
        let backend2 = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        let host2 = Arc::new(PluginV3Host::new(platform, data_dir, backend2).unwrap());
        host2.sync_mijia_account_scope(Some("acct-A")).await;
        host2.start_plugin("demo.mijia.persist").await.unwrap();
        assert!(!host2
            .mijia_grant_for_scope(Some("acct-A"), "demo.mijia.persist")
            .allow_write);
        let denied_restart = host2
            .dispatch_card_action("@plugin:demo.mijia.persist:bridge", "ping".into(), None)
            .await
            .unwrap_err();
        assert!(
            denied_restart.message.contains("未") || denied_restart.message.contains("PERMISSION_DENIED"),
            "explicit acct-A restriction must survive restart, got: {denied_restart:?}"
        );

        // Switch to acct-B -> acct-A's restriction MUST NOT leak to acct-B (default-open on acct-B)!
        host2.sync_mijia_account_scope(Some("acct-B")).await;
        assert!(host2
            .mijia_grant_for_scope(Some("acct-B"), "demo.mijia.persist")
            .allow_write);
        host2
            .dispatch_card_action("@plugin:demo.mijia.persist:bridge", "ping".into(), None)
            .await
            .unwrap();
        assert_eq!(
            host2
                .card_snapshot("@plugin:demo.mijia.persist:bridge")
                .unwrap()
                .subtitle,
            "ok"
        );
        let id = "demo.mijia.persist";
        host2.set_enabled(id, false).await.unwrap();
        let epoch = host2.store.lock().unwrap().get_record(id).unwrap().reload_epoch;
        assert!(host2.reload_plugin(id).await.is_err());
        assert!(host2.start_plugin(id).await.is_err());
        assert_eq!(host2.store.lock().unwrap().get_record(id).unwrap().reload_epoch, epoch);
        assert!(host2.runtime(id).await.is_err());
        assert!(host2.card_snapshot("@plugin:demo.mijia.persist:bridge").is_none());
        host2.shutdown().await;
    }

    #[tokio::test]
    async fn open_scoped_file_enforces_manifest_files_permission_and_uninstall_wipes_storage() {
        use super::{
            backend::{MockFixtureData, MockPluginBackend, PluginBackend},
            manifest::{HostPlatform, PackageKind, TargetPlatform},
            PluginV3Host,
        };
        use serde_json::json;
        use std::{fs, sync::Arc};

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("plugins-v3");
        let sample_png = tmp.path().join("ok.png");
        let sample_big = tmp.path().join("big.png");
        let sample_txt = tmp.path().join("bad.txt");
        fs::write(&sample_png, b"12345678").unwrap();
        fs::write(&sample_big, vec![0u8; 200]).unwrap();
        fs::write(&sample_txt, b"hello").unwrap();

        // Plugin A: NO permissions.files -> open_scoped_file MUST fail with PERMISSION_DENIED!
        let dir_a = tmp.path().join("no-files");
        fs::create_dir_all(dir_a.join("dist")).unwrap();
        fs::write(
            dir_a.join("plugin.json"),
            serde_json::to_string_pretty(&json!({
                "apiVersion": 3,
                "id": "demo.nofiles",
                "name": "No Files",
                "version": "1.0.0",
                "minHost": "0.1.10",
                "platforms": ["windows"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" },
                "permissions": { "storage": true }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            dir_a.join("dist/index.mjs"),
            r#"
            export default {
              async setup(ctx) {
                await ctx.storage.set('k', 'v');
                await ctx.storage.setSecret('sk', 'sv');
                ctx.devices.register({
                  deviceId: 'd1', name: 'D1', category: 'other', riskTier: 'L1',
                  properties: {}, actions: {}, card: { subtitle: [{ literal: 'ok' }] }
                });
              }
            };
            "#,
        )
        .unwrap();

        // Plugin B: scoped permissions.files (only .png, maxBytes: 64)
        let dir_b = tmp.path().join("scoped-files");
        fs::create_dir_all(dir_b.join("dist")).unwrap();
        fs::write(
            dir_b.join("plugin.json"),
            serde_json::to_string_pretty(&json!({
                "apiVersion": 3,
                "id": "demo.scopedfiles",
                "name": "Scoped Files",
                "version": "1.0.0",
                "minHost": "0.1.10",
                "platforms": ["windows"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" },
                "permissions": { "files": { "accept": [".png"], "maxBytes": 64 } }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            dir_b.join("dist/index.mjs"),
            r#"
            export default {
              setup(ctx) {
                ctx.devices.register({
                  deviceId: 'd1', name: 'D1', category: 'other', riskTier: 'L1',
                  properties: {}, actions: {}, card: { subtitle: [{ literal: 'ok' }] }
                });
              }
            };
            "#,
        )
        .unwrap();

        let platform =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        let host = Arc::new(PluginV3Host::new(platform, data_dir, backend.clone()).unwrap());
        host.link_directory(dir_a).await.unwrap();
        host.link_directory(dir_b).await.unwrap();

        // Undeclared plugin rejected
        let err_a = host
            .open_scoped_file("@plugin:demo.nofiles:d1", &sample_png, &[".png".into()], 1024)
            .await
            .unwrap_err();
        assert_eq!(err_a.kind, "PERMISSION_DENIED");

        // Scoped plugin: wrong ext rejected, oversized clamped to 64 rejected, valid 8-byte .png accepted!
        assert!(host
            .open_scoped_file("@plugin:demo.scopedfiles:d1", &sample_txt, &[".txt".into()], 1024)
            .await
            .is_err());
        assert!(host
            .open_scoped_file("@plugin:demo.scopedfiles:d1", &sample_big, &[".png".into()], 1024)
            .await
            .is_err());
        let ok = host
            .open_scoped_file("@plugin:demo.scopedfiles:d1", &sample_png, &[".png".into()], 1024)
            .await
            .unwrap();
        assert_eq!(ok.name, "ok.png");

        // Uninstall wipes KV + secrets for demo.nofiles!
        assert_eq!(
            backend.storage_get("demo.nofiles", "k").await.unwrap(),
            Some(json!("v"))
        );
        host.uninstall_plugin("demo.nofiles").await.unwrap();
        assert_eq!(backend.storage_get("demo.nofiles", "k").await.unwrap(), None);
        assert_eq!(
            backend.storage_get_secret("demo.nofiles", "sk").await.unwrap(),
            None
        );

        host.shutdown().await;
    }
}
