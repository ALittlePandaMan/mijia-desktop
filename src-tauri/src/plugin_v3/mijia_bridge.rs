//! Controlled Xiaomi Ecosystem Bridge (`ctx.mijia`, Architecture Plan Section 5.2).
//!
//! Security & Rate-Limiting Invariants:
//! 1. Default-open per-plugin authorization for plugins declaring `permissions.mijia` in their
//!    manifest: every plugin starts with `allow_read = true`, `allow_write = true`,
//!    `allow_scenes = true`, `allowed_homes = []` (empty = all homes of the signed-in account),
//!    while explicit account-scoped restrictions can still be stored and enforced.
//! 2. Account-scoped isolation: bound strictly to the signed-in `account_scope()`; logging out or
//!    switching accounts immediately invalidates forked home handles.
//! 3. Isolated home context via `AppState::fork_home(home_id)` — never mutates the main window's
//!    active home selection or `generation`. Writes are boxed through `AppState::with_control_intent`
//!    per `AGENTS.md`.
//! 4. Shared `Cloud.backoff` (`crate::cloud_backoff::Gate`) with `manual = false`: if the cloud is
//!    in `429 rateLimited` or `-127 clientWithdrawn` cooldown, fails fast with ZERO network requests
//!    and exposes `retryAfterSeconds` directly without retrying.
//! 5. Dual-layer sliding-window quotas:
//!    - Per plugin: max 20 reads/minute, max 10 writes/minute
//!    - Global across all plugins: max 30 cloud writes/minute
//! 6. Unforgeable `CausalContext { trace_id, origin_plugin_id, hop, visited }`:
//!    `hop >= 3` or node already in `visited` -> hard `CAUSAL_LOOP_DETECTED`.
use super::{
    backend::BackendError,
    protocol::{CausalContext, PluginV3ErrorCode, MAX_CAUSAL_HOPS},
};
use crate::cloud_backoff;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(feature = "desktop")]
use std::sync::Arc;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

pub const MIJIA_PLUGIN_READS_PER_MIN: usize = 20;
pub const MIJIA_PLUGIN_WRITES_PER_MIN: usize = 10;
pub const MIJIA_GLOBAL_WRITES_PER_MIN: usize = 30;
pub const MIJIA_MAX_READ_BATCH: usize = 20;

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MijiaPluginGrant {
    /// Optional home ID allowlist; empty means all homes of the signed-in account are allowed.
    #[serde(default)]
    pub allowed_homes: Vec<String>,
    #[serde(default = "default_true")]
    pub allow_read: bool,
    #[serde(default = "default_true")]
    pub allow_write: bool,
    #[serde(default = "default_true")]
    pub allow_scenes: bool,
}

impl Default for MijiaPluginGrant {
    fn default() -> Self {
        Self {
            allowed_homes: Vec::new(),
            allow_read: true,
            allow_write: true,
            allow_scenes: true,
        }
    }
}

impl MijiaPluginGrant {
    pub fn home_allowed(&self, home_id: &str) -> bool {
        !home_id.is_empty()
            && (self.allowed_homes.is_empty() || self.allowed_homes.iter().any(|h| h == home_id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MijiaPropertyReadRequest {
    pub did: String,
    pub siid: u32,
    pub piid: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MijiaPropertyReadResult {
    pub did: String,
    pub siid: u32,
    pub piid: u32,
    pub value: Value,
    pub code: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MijiaWriteOutcome {
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub causal: Option<CausalContext>,
}

/// Sliding-window quota enforcer (20 reads/min/plugin, 10 writes/min/plugin, 30 writes/min global).
#[derive(Default)]
struct QuotaState {
    plugin_reads: HashMap<String, VecDeque<Instant>>,
    plugin_writes: HashMap<String, VecDeque<Instant>>,
    global_writes: VecDeque<Instant>,
}

impl QuotaState {
    fn prune(q: &mut VecDeque<Instant>, now: Instant) {
        let cutoff = now - Duration::from_secs(60);
        while q.front().is_some_and(|&t| t < cutoff) {
            q.pop_front();
        }
    }

    fn check_and_record_read(&mut self, plugin_id: &str) -> Result<(), BackendError> {
        let now = Instant::now();
        let q = self.plugin_reads.entry(plugin_id.to_owned()).or_default();
        Self::prune(q, now);
        if q.len() >= MIJIA_PLUGIN_READS_PER_MIN {
            return Err(BackendError::new(
                "RATE_LIMITED",
                format!("单插件米家云端读取配额已满（每分钟最多 {MIJIA_PLUGIN_READS_PER_MIN} 次）。"),
            ));
        }
        q.push_back(now);
        Ok(())
    }

    fn check_and_record_write(&mut self, plugin_id: &str) -> Result<(), BackendError> {
        let now = Instant::now();
        Self::prune(&mut self.global_writes, now);
        if self.global_writes.len() >= MIJIA_GLOBAL_WRITES_PER_MIN {
            return Err(BackendError::new(
                "RATE_LIMITED",
                format!(
                    "全部插件米家云端写入总配额已满（每分钟最多 {MIJIA_GLOBAL_WRITES_PER_MIN} 次）。"
                ),
            ));
        }
        let q = self.plugin_writes.entry(plugin_id.to_owned()).or_default();
        Self::prune(q, now);
        if q.len() >= MIJIA_PLUGIN_WRITES_PER_MIN {
            return Err(BackendError::new(
                "RATE_LIMITED",
                format!(
                    "单插件米家云端写入配额已满（每分钟最多 {MIJIA_PLUGIN_WRITES_PER_MIN} 次）。"
                ),
            ));
        }
        q.push_back(now);
        self.global_writes.push_back(now);
        Ok(())
    }
}

/// Validates and advances the unforgeable `CausalContext` for a `ctx.mijia` write/scene call.
pub fn advance_mijia_causal(
    plugin_id: &str,
    target_node: &str,
    incoming: Option<CausalContext>,
) -> Result<CausalContext, BackendError> {
    let base = incoming.unwrap_or_else(|| {
        CausalContext::root(
            format!("tr_{}", uuid::Uuid::new_v4().simple()),
            plugin_id,
        )
    });
    if base.hop >= MAX_CAUSAL_HOPS {
        return Err(BackendError::new(
            "CAUSAL_LOOP_DETECTED",
            format!("米家跨生态联动链路跳数达到上限（{MAX_CAUSAL_HOPS} 跳），已阻断防止死循环。"),
        ));
    }
    base.advance(target_node).map_err(|code| match code {
        PluginV3ErrorCode::CausalLoopDetected => BackendError::new(
            "CAUSAL_LOOP_DETECTED",
            format!("检测到米家联动因果环路（节点 '{target_node}' 已在访问链中或跳数超限）。"),
        ),
        _ => BackendError::new("CAUSAL_LOOP_DETECTED", "检测到因果环路。"),
    })
}

/// Checks a `cloud_backoff::Gate` with `manual = false`, returning structured `retryAfterSeconds`
/// immediately with ZERO network touches whenever the cloud is in 429/-127 cooldown.
pub(crate) fn check_backoff_non_manual(gate: &cloud_backoff::Gate) -> Result<(), BackendError> {
    match gate.enter(false) {
        Ok(permit) => {
            drop(permit);
            Ok(())
        }
        Err(err) => {
            let secs = err.retry_after_seconds.unwrap_or(60);
            Err(BackendError::new(
                "RATE_LIMITED",
                serde_json::json!({
                    "kind": err.kind,
                    "message": err.message,
                    "retryAfterSeconds": secs,
                })
                .to_string(),
            ))
        }
    }
}

/// Per-plugin grant table (strictly isolated by `account_scope`) + sliding-window quota coordinator
/// shared by Mock & Native backends.
#[derive(Default)]
pub struct MijiaBridgeGuard {
    /// Keyed by `account_scope` (`""` for unscoped offline mock mode; real Xiaomi account scope when signed in).
    grants_by_scope: Mutex<BTreeMap<String, BTreeMap<String, MijiaPluginGrant>>>,
    quotas: Mutex<QuotaState>,
    active_account_scope: Mutex<Option<String>>,
    /// Tracks forked `AppState` home contexts bound to `account_scope` (invalidated on logout/switch).
    #[cfg(feature = "desktop")]
    forked_homes: tokio::sync::Mutex<HashMap<(String, String), Arc<crate::state::AppState>>>,
}

impl MijiaBridgeGuard {
    pub fn load_scoped_grants(
        &self,
        grants: BTreeMap<String, BTreeMap<String, MijiaPluginGrant>>,
    ) {
        *self.grants_by_scope.lock().unwrap() = grants;
    }

    pub fn load_grants(&self, grants: BTreeMap<String, MijiaPluginGrant>) {
        let mut by_scope = self.grants_by_scope.lock().unwrap();
        by_scope.insert(String::new(), grants);
    }

    pub fn all_scoped_grants(&self) -> BTreeMap<String, BTreeMap<String, MijiaPluginGrant>> {
        self.grants_by_scope.lock().unwrap().clone()
    }

    pub fn active_scope(&self) -> Option<String> {
        self.active_account_scope.lock().unwrap().clone()
    }

    fn normalize_grant(mut grant: MijiaPluginGrant) -> MijiaPluginGrant {
        let dedup: BTreeSet<String> = grant
            .allowed_homes
            .into_iter()
            .map(|h| h.trim().to_owned())
            .filter(|h| !h.is_empty() && h.len() <= 256)
            .collect();
        grant.allowed_homes = dedup.into_iter().collect();
        grant
    }

    pub fn grant_for_scope(&self, scope: Option<&str>, plugin_id: &str) -> MijiaPluginGrant {
        let key = scope.unwrap_or("");
        self.grants_by_scope
            .lock()
            .unwrap()
            .get(key)
            .and_then(|m| m.get(plugin_id))
            .cloned()
            .unwrap_or_default()
    }

    pub fn grant_for(&self, plugin_id: &str) -> MijiaPluginGrant {
        let scope = self.active_account_scope.lock().unwrap().clone();
        self.grant_for_scope(scope.as_deref(), plugin_id)
    }

    pub fn set_grant_for_scope(
        &self,
        scope: Option<&str>,
        plugin_id: &str,
        grant: MijiaPluginGrant,
    ) -> MijiaPluginGrant {
        let normalized = Self::normalize_grant(grant);
        let key = scope.unwrap_or("").to_owned();
        self.grants_by_scope
            .lock()
            .unwrap()
            .entry(key)
            .or_default()
            .insert(plugin_id.to_owned(), normalized.clone());
        normalized
    }

    pub fn set_grant(&self, plugin_id: &str, grant: MijiaPluginGrant) {
        let scope = self.active_account_scope.lock().unwrap().clone();
        let _ = self.set_grant_for_scope(scope.as_deref(), plugin_id, grant);
    }

    pub fn remove_plugin(&self, plugin_id: &str) {
        let mut by_scope = self.grants_by_scope.lock().unwrap();
        for map in by_scope.values_mut() {
            map.remove(plugin_id);
        }
        by_scope.retain(|_, map| !map.is_empty());
    }

    /// Detects account changes/logout and immediately revokes all cached forked home handles.
    pub async fn sync_account_scope(&self, current_scope: Option<&str>) {
        let changed = {
            let mut prev = self.active_account_scope.lock().unwrap();
            let diff = prev.as_deref() != current_scope;
            if diff {
                *prev = current_scope.map(str::to_owned);
            }
            diff
        };
        if changed {
            #[cfg(feature = "desktop")]
            {
                self.forked_homes.lock().await.clear();
            }
        }
    }

    pub fn authorize_read_for_scope(
        &self,
        scope: Option<&str>,
        plugin_id: &str,
        home_id: &str,
    ) -> Result<(), BackendError> {
        let grant = self.grant_for_scope(scope, plugin_id);
        if !grant.allow_read || !grant.home_allowed(home_id) {
            return Err(BackendError::new(
                "PERMISSION_DENIED",
                "该插件未被当前登录账号在设置中授权读取此家庭的米家设备。",
            ));
        }
        self.quotas.lock().unwrap().check_and_record_read(plugin_id)
    }

    pub fn authorize_read(&self, plugin_id: &str, home_id: &str) -> Result<(), BackendError> {
        let scope = self.active_account_scope.lock().unwrap().clone();
        self.authorize_read_for_scope(scope.as_deref(), plugin_id, home_id)
    }

    pub fn authorize_write_for_scope(
        &self,
        scope: Option<&str>,
        plugin_id: &str,
        home_id: &str,
        target_node: &str,
        causal: Option<CausalContext>,
    ) -> Result<CausalContext, BackendError> {
        let grant = self.grant_for_scope(scope, plugin_id);
        if !grant.allow_write || !grant.home_allowed(home_id) {
            return Err(BackendError::new(
                "PERMISSION_DENIED",
                "该插件未被当前登录账号在设置中授权写入此家庭的米家设备。",
            ));
        }
        let next_causal = advance_mijia_causal(plugin_id, target_node, causal)?;
        self.quotas.lock().unwrap().check_and_record_write(plugin_id)?;
        Ok(next_causal)
    }

    pub fn authorize_write(
        &self,
        plugin_id: &str,
        home_id: &str,
        target_node: &str,
        causal: Option<CausalContext>,
    ) -> Result<CausalContext, BackendError> {
        let scope = self.active_account_scope.lock().unwrap().clone();
        self.authorize_write_for_scope(scope.as_deref(), plugin_id, home_id, target_node, causal)
    }

    pub fn authorize_scene_for_scope(
        &self,
        scope: Option<&str>,
        plugin_id: &str,
        home_id: &str,
        scene_id: &str,
        causal: Option<CausalContext>,
    ) -> Result<CausalContext, BackendError> {
        let grant = self.grant_for_scope(scope, plugin_id);
        if !grant.allow_scenes || !grant.home_allowed(home_id) {
            return Err(BackendError::new(
                "PERMISSION_DENIED",
                "该插件未被当前登录账号在设置中授权执行此家庭的米家场景。",
            ));
        }
        let next_causal =
            advance_mijia_causal(plugin_id, &format!("mijia:scene:{home_id}:{scene_id}"), causal)?;
        self.quotas.lock().unwrap().check_and_record_write(plugin_id)?;
        Ok(next_causal)
    }

    pub fn authorize_scene(
        &self,
        plugin_id: &str,
        home_id: &str,
        scene_id: &str,
        causal: Option<CausalContext>,
    ) -> Result<CausalContext, BackendError> {
        let scope = self.active_account_scope.lock().unwrap().clone();
        self.authorize_scene_for_scope(scope.as_deref(), plugin_id, home_id, scene_id, causal)
    }

    #[cfg(feature = "desktop")]
    async fn forked_home(
        &self,
        state: &crate::state::AppState,
        home_id: &str,
        scope: &str,
        cloud: &Arc<crate::cloud::Cloud>,
    ) -> Result<(Arc<crate::state::AppState>, u64), BackendError> {
        state.check_plugin_session(cloud).await.map_err(map_app_err)?;
        let key = (scope.to_owned(), home_id.to_owned());
        let cached = self.forked_homes.lock().await.get(&key).cloned();
        if let Some(existing) = cached {
            if existing.check_plugin_session(cloud).await.is_ok() {
                if let Ok((h, generation)) = existing.context_identity().await {
                    if h == home_id { return Ok((existing, generation)); }
                }
            }
        }
        let fork = Arc::new(
            state
                .fork_session_home(home_id.to_owned(), Some(cloud))
                .await
                .map_err(map_app_err)?,
        );
        let (_, generation) = fork
            .context_identity()
            .await
            .map_err(map_app_err)?;
        state.check_plugin_session(cloud).await.map_err(map_app_err)?;
        fork.check_plugin_session(cloud).await.map_err(map_app_err)?;
        self.forked_homes.lock().await.insert(key, fork.clone());
        Ok((fork, generation))
    }

    /// Executes a controlled MIoT property read via `AppState::fork_home(home_id)` & `Cloud.backoff (manual=false)`.
    #[cfg(feature = "desktop")]
    pub async fn native_read_properties(
        &self,
        state: &crate::state::AppState,
        plugin_id: &str,
        home_id: &str,
        requests: Vec<MijiaPropertyReadRequest>,
    ) -> Result<Vec<MijiaPropertyReadResult>, BackendError> {
        if requests.is_empty() || requests.len() > MIJIA_MAX_READ_BATCH {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                format!("单次读取属性数量必须在 1–{MIJIA_MAX_READ_BATCH} 之间。"),
            ));
        }
        let cloud = state.cloud().await.map_err(map_app_err)?;
        let scope = state.account_scope().await.map_err(map_app_err)?;
        state.check_plugin_session(&cloud).await.map_err(map_app_err)?;
        self.sync_account_scope(Some(&scope)).await;
        self.authorize_read_for_scope(Some(&scope), plugin_id, home_id)?;

        // Fast-fail BEFORE touching the network if Cloud.backoff is cooling down (`manual = false`)!
        check_backoff_non_manual(&cloud.backoff)?;

        let (fork, _) = self.forked_home(state, home_id, &scope, &cloud).await?;
        let devices = fork.context_devices().await.map_err(map_app_err)?;
        let mut params = Vec::with_capacity(requests.len());
        let mut expected = BTreeSet::new();
        for req in &requests {
            let dev = devices
                .iter()
                .find(|d| d.did == req.did || d.control_did() == req.did)
                .ok_or_else(|| {
                    BackendError::new(
                        "DEVICE_NOT_FOUND",
                        format!("家庭 {home_id} 中未找到设备 {}。", req.did),
                    )
                })?;
            expected.insert((dev.control_did(), req.siid, req.piid));
            params.push(serde_json::json!({
                "did": dev.control_did(),
                "siid": req.siid,
                "piid": req.piid,
            }));
        }
        state.check_plugin_session(&cloud).await.map_err(map_app_err)?;
        let grant = self.grant_for_scope(Some(&scope), plugin_id);
        if !grant.allow_read || !grant.home_allowed(home_id) {
            return Err(BackendError::new("PERMISSION_DENIED", "家庭授权已更改。"));
        }
        let raw_rows = Box::pin(cloud.read(params)).await.map_err(map_app_err)?;
        state.check_plugin_session(&cloud).await.map_err(map_app_err)?;

        let grant = self.grant_for_scope(Some(&scope), plugin_id);
        if !grant.allow_read || !grant.home_allowed(home_id) {
            return Err(BackendError::new("PERMISSION_DENIED", "家庭授权已更改。"));
        }
        Ok(requested_properties(raw_rows, &expected))
    }

    /// Executes a controlled MIoT property write via `AppState::fork_home(home_id)` and a boxed
    /// future inside `AppState::with_control_intent`, honoring `Cloud.backoff (manual=false)`.
    #[cfg(feature = "desktop")]
    pub async fn native_set_property(
        &self,
        state: &crate::state::AppState,
        plugin_id: &str,
        home_id: &str,
        did: &str,
        siid: u32,
        piid: u32,
        value: Value,
        causal: Option<CausalContext>,
    ) -> Result<MijiaWriteOutcome, BackendError> {
        let target_node = format!("mijia:prop:{home_id}:{did}:{siid}.{piid}");
        let cloud = state.cloud().await.map_err(map_app_err)?;
        let scope = state.account_scope().await.map_err(map_app_err)?;
        state.check_plugin_session(&cloud).await.map_err(map_app_err)?;
        self.sync_account_scope(Some(&scope)).await;
        let next_causal =
            self.authorize_write_for_scope(Some(&scope), plugin_id, home_id, &target_node, causal)?;

        if let Err(err) = check_backoff_non_manual(&cloud.backoff) {
            return Err(err);
        }

        let (fork, generation) = self.forked_home(state, home_id, &scope, &cloud).await?;
        state.check_plugin_session(&cloud).await.map_err(map_app_err)?;
        let grant = self.grant_for_scope(Some(&scope), plugin_id);
        if !grant.allow_write || !grant.home_allowed(home_id) {
            return Err(BackendError::new("PERMISSION_DENIED", "家庭授权已更改。"));
        }
        let home_owned = home_id.to_owned();
        let did_owned = did.to_owned();
        let fork_inner = fork.clone();
        let session = &cloud;
        // Boxed future into `AppState::with_control_intent` per AGENTS.md Windows stack discipline!
        let res = fork
            .with_control_intent(
                home_id,
                generation,
                did,
                Box::pin(async move {
                    state.check_plugin_session(session).await?;
                    let grant = self.grant_for_scope(Some(&scope), plugin_id);
                    if !grant.allow_write || !grant.home_allowed(&home_owned) {
                        return Err(crate::error::AppError::new("permissionDenied", "家庭授权已更改。", false));
                    }
                    fork_inner
                        .set_property(home_owned, generation, did_owned, siid, piid, value)
                        .await
                }),
            )
            .await;

        state.check_plugin_session(&cloud).await.map_err(map_app_err)?;
        match res {
            Ok(_) => Ok(MijiaWriteOutcome {
                accepted: true,
                retry_after_seconds: None,
                causal: Some(next_causal),
            }),
            Err(err) if cloud_backoff::limited(&err) => Ok(MijiaWriteOutcome {
                accepted: false,
                retry_after_seconds: err.retry_after_seconds.or(Some(60)),
                causal: Some(next_causal),
            }),
            Err(err) => Err(map_app_err(err)),
        }
    }

    /// Executes a manual Xiaomi Home scene via `AppState::fork_home(home_id)` & `Cloud.backoff (manual=false)`.
    #[cfg(feature = "desktop")]
    pub async fn native_run_scene(
        &self,
        state: &crate::state::AppState,
        plugin_id: &str,
        home_id: &str,
        scene_id: &str,
        causal: Option<CausalContext>,
    ) -> Result<MijiaWriteOutcome, BackendError> {
        let cloud = state.cloud().await.map_err(map_app_err)?;
        let scope = state.account_scope().await.map_err(map_app_err)?;
        state.check_plugin_session(&cloud).await.map_err(map_app_err)?;
        self.sync_account_scope(Some(&scope)).await;
        let next_causal =
            self.authorize_scene_for_scope(Some(&scope), plugin_id, home_id, scene_id, causal)?;

        check_backoff_non_manual(&cloud.backoff)?;

        let (fork, generation) = self.forked_home(state, home_id, &scope, &cloud).await?;
        state.check_plugin_session(&cloud).await.map_err(map_app_err)?;
        let grant = self.grant_for_scope(Some(&scope), plugin_id);
        if !grant.allow_scenes || !grant.home_allowed(home_id) {
            return Err(BackendError::new("PERMISSION_DENIED", "家庭授权已更改。"));
        }
        let request_id = scene_request_id();
        let res = Box::pin(fork.run_home_scene(
            home_id.to_owned(),
            generation,
            scene_id.to_owned(),
            request_id,
        ))
        .await;

        state.check_plugin_session(&cloud).await.map_err(map_app_err)?;
        match res {
            Ok(()) => Ok(MijiaWriteOutcome {
                accepted: true,
                retry_after_seconds: None,
                causal: Some(next_causal),
            }),
            Err(err) if cloud_backoff::limited(&err) => Ok(MijiaWriteOutcome {
                accepted: false,
                retry_after_seconds: err.retry_after_seconds.or(Some(60)),
                causal: Some(next_causal),
            }),
            Err(err) => Err(map_app_err(err)),
        }
    }
}

#[cfg(any(feature = "desktop", test))]
fn requested_properties(
    rows: Vec<Value>,
    expected: &BTreeSet<(&str, u32, u32)>,
) -> Vec<MijiaPropertyReadResult> {
    rows.into_iter().filter_map(|row| {
        let did = row["did"].as_str()?;
        let siid = u32::try_from(row["siid"].as_u64()?).ok()?;
        let piid = u32::try_from(row["piid"].as_u64()?).ok()?;
        if !expected.contains(&(did, siid, piid)) {
            return None;
        }
        Some(MijiaPropertyReadResult {
            did: did.to_owned(),
            siid,
            piid,
            value: row.get("value").cloned().unwrap_or(Value::Null),
            code: row["code"].as_i64().unwrap_or(-1),
        })
    }).collect()
}

#[cfg(any(feature = "desktop", test))]
fn scene_request_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(feature = "desktop")]
fn map_app_err(err: crate::error::AppError) -> BackendError {
    if cloud_backoff::limited(&err) {
        return BackendError::new(
            "RATE_LIMITED",
            serde_json::json!({
                "kind": err.kind,
                "message": err.message,
                "retryAfterSeconds": err.retry_after_seconds.unwrap_or(60),
            })
            .to_string(),
        );
    }
    BackendError::new(err.kind, err.message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AppError;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn read_results_stay_within_requested_properties() {
        let rows = vec![
            serde_json::json!({"did":"other","siid":2,"piid":1}),
            serde_json::json!({"did":"a","siid":2,"piid":2}),
            serde_json::json!({"did":"a","siid":4294967298u64,"piid":1}),
            serde_json::json!({"did":"a","siid":2,"piid":1,"code":0,"value":0}),
        ];
        let result = requested_properties(rows, &BTreeSet::from([("a", 2, 1)]));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].value, 0);
    }

    #[test]
    fn plugin_scene_identity_passes_scene_queue_once() {
        let id = scene_request_id();
        let mut seen = VecDeque::new();
        crate::home_scenes::take_request(&mut seen, &id).unwrap();
        assert!(crate::home_scenes::take_request(&mut seen, &id).is_err());
        assert_eq!(seen.len(), 1);
    }

    #[test]
    fn red_team_backoff_client_withdrawn_fails_fast_with_zero_network_calls_and_quotas_enforced() {
        // 1. Trigger `-127 clientWithdrawn` on a real `cloud_backoff::Gate`.
        let gate = cloud_backoff::Gate::default();
        let permit = gate.enter(false).unwrap();
        let mut withdrawn = AppError::new("clientWithdrawn", "拒绝请求", false);
        withdrawn.retry_after_seconds = Some(120);
        withdrawn.cloud_business_code = Some(-127);
        let _: Result<(), AppError> = permit.finish(Err(withdrawn));

        let network_calls = AtomicUsize::new(0);
        let err = match check_backoff_non_manual(&gate) {
            Ok(()) => {
                network_calls.fetch_add(1, Ordering::Relaxed);
                panic!("must not touch network during -127 cooldown");
            }
            Err(e) => e,
        };
        assert_eq!(network_calls.load(Ordering::Relaxed), 0);
        assert_eq!(err.code, "RATE_LIMITED");
        let parsed: Value = serde_json::from_str(&err.message).unwrap();
        assert_eq!(parsed["kind"], "clientWithdrawn");
        assert!(parsed["retryAfterSeconds"].as_u64().unwrap_or(0) >= 1);

        // 2. Per-plugin write quota (10/min) & global write quota (30/min) + default-open & explicit restriction!
        let guard = MijiaBridgeGuard::default();
        // Default open for enabled plugins with manifest permission; explicit restriction denies writes!
        assert!(guard.grant_for("plug.1").allow_write);
        guard.set_grant(
            "plug.blocked",
            MijiaPluginGrant {
                allowed_homes: vec!["home-1".into()],
                allow_read: true,
                allow_write: false,
                allow_scenes: false,
            },
        );
        let denied = guard
            .authorize_write("plug.blocked", "home-1", "mijia:prop:home-1:d1:2.1", None)
            .unwrap_err();
        assert_eq!(denied.code, "PERMISSION_DENIED");

        for i in 1..=4 {
            guard.set_grant(
                &format!("plug.{i}"),
                MijiaPluginGrant {
                    allowed_homes: vec!["home-1".into()],
                    allow_read: true,
                    allow_write: true,
                    allow_scenes: true,
                },
            );
        }

        // Plugin 1: 10 writes succeed, 11th hits per-plugin write quota!
        for n in 0..MIJIA_PLUGIN_WRITES_PER_MIN {
            guard
                .authorize_write("plug.1", "home-1", &format!("mijia:prop:h:d:{n}"), None)
                .unwrap();
        }
        let p1_limit = guard
            .authorize_write("plug.1", "home-1", "mijia:prop:h:d:extra", None)
            .unwrap_err();
        assert_eq!(p1_limit.code, "RATE_LIMITED");

        // Plugins 2 and 3 consume 20 more writes -> total global = 30.
        for p in ["plug.2", "plug.3"] {
            for n in 0..MIJIA_PLUGIN_WRITES_PER_MIN {
                guard
                    .authorize_write(p, "home-1", &format!("mijia:prop:h:d:{n}"), None)
                    .unwrap();
            }
        }
        // Plugin 4 has 0 writes of its own, yet hits the 30/min GLOBAL write ceiling!
        let global_limit = guard
            .authorize_write("plug.4", "home-1", "mijia:prop:h:d:0", None)
            .unwrap_err();
        assert_eq!(global_limit.code, "RATE_LIMITED");
        assert!(global_limit.message.contains("30"));

        // Per-plugin read quota (20/min)
        for _ in 0..MIJIA_PLUGIN_READS_PER_MIN {
            guard.authorize_read("plug.1", "home-1").unwrap();
        }
        let read_limit = guard.authorize_read("plug.1", "home-1").unwrap_err();
        assert_eq!(read_limit.code, "RATE_LIMITED");
    }

    #[test]
    fn red_team_three_hop_causal_loop_rejected_on_third_hop() {
        let c0 = CausalContext::root("trace-loop-1", "plugin.alpha");
        let c1 = advance_mijia_causal("plugin.alpha", "mijia:prop:h1:d1:2.1", Some(c0)).unwrap();
        assert_eq!(c1.hop, 1);
        let c2 = advance_mijia_causal("plugin.beta", "plugin.gamma", Some(c1)).unwrap();
        assert_eq!(c2.hop, 2);
        let c3 = advance_mijia_causal("plugin.gamma", "mijia:scene:h1:s1", Some(c2)).unwrap();
        assert_eq!(c3.hop, 3);
        // Hop 3 -> next call (4th transition / hop >= 3) MUST fail with CAUSAL_LOOP_DETECTED!
        let loop_err =
            advance_mijia_causal("plugin.delta", "mijia:prop:h1:d2:2.1", Some(c3)).unwrap_err();
        assert_eq!(loop_err.code, "CAUSAL_LOOP_DETECTED");

        // Direct ping-pong revisit on hop 1 also blocked immediately!
        let ping = CausalContext::root("trace-pp", "plugin.alpha");
        let pong = advance_mijia_causal("plugin.alpha", "plugin.beta", Some(ping)).unwrap();
        let revisit_err =
            advance_mijia_causal("plugin.beta", "plugin.alpha", Some(pong)).unwrap_err();
        assert_eq!(revisit_err.code, "CAUSAL_LOOP_DETECTED");
    }
}
