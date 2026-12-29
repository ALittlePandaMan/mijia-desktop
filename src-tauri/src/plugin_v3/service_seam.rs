//! Cross-Plugin Service Seam (`ctx.services`, Architecture Plan Section 2.1 & ADR-07).
//!
//! Guarantees:
//! - Anti-squatting namespace enforcement: private services must start with `<pluginId>.`,
//!   while `standard.*` services have at most one globally active provider at a time
//!   (additional providers are recorded as candidates and return `SERVICE_ALREADY_PROVIDED`).
//! - SemVer `Version` / `VersionReq` compatibility matching.
//! - Deterministic `Available` <-> `Suspended` consumer state machine: provider unload, disable,
//!   hot-reload, fault, or default-provider switch immediately cancels in-flight RPCs with
//!   `SERVICE_SUSPENDED` and notifies consumers via `onStateChange('suspended')` without crashing them.
//! - Cycle & depth enforcement: `call_stack` max depth 4, cycle or overflow -> `SERVICE_CYCLE_DETECTED`,
//!   plus unforgeable `CausalContext` propagation across cross-plugin chains.
use super::{
    backend::{BackendError, BoxFuture},
    protocol::{
        CausalContext, PluginV3ErrorCode, ServiceHandleState, ServiceNamespaceKind,
        MAX_SERVICE_CALL_DEPTH,
    },
};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub const DEFAULT_SERVICE_CALL_TIMEOUT_MS: u64 = 5_000;
pub const MAX_SERVICE_CALL_TIMEOUT_MS: u64 = 30_000;

#[derive(Clone, Debug)]
pub struct ServiceInvokeRequest {
    pub service_name: String,
    pub method: String,
    pub params: Value,
    pub caller_plugin_id: String,
    pub causal: CausalContext,
    pub call_stack: Vec<String>,
    pub timeout_ms: u64,
}

pub type ServiceInvoker = Arc<
    dyn Fn(ServiceInvokeRequest) -> BoxFuture<'static, Result<Value, BackendError>>
        + Send
        + Sync
        + 'static,
>;

pub type ServiceStateListener =
    Arc<dyn Fn(&str, ServiceHandleState, Option<String>) + Send + Sync + 'static>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceUseReceipt {
    pub handle_id: String,
    pub name: String,
    pub version_req: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_plugin_id: Option<String>,
    pub state: ServiceHandleState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardServiceCandidateSummary {
    pub plugin_id: String,
    pub version: String,
    pub methods: Vec<String>,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardServiceSummary {
    pub service_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_provider_id: Option<String>,
    pub candidates: Vec<StandardServiceCandidateSummary>,
}

/// Validates a service name against `<pluginId>.*` or `standard.*` anti-squatting rules.
pub fn validate_service_namespace(
    provider_plugin_id: &str,
    service_name: &str,
) -> Result<ServiceNamespaceKind, BackendError> {
    let trimmed = service_name.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(BackendError::new(
            "INVALID_SERVICE_NAMESPACE",
            "服务名称不能为空且不得超过 128 字符。",
        ));
    }
    let valid_chars = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && !s.ends_with('.')
            && !s.contains("..")
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
    };
    if let Some(rest) = trimmed.strip_prefix("standard.") {
        if valid_chars(rest) {
            return Ok(ServiceNamespaceKind::Standard);
        }
        return Err(BackendError::new(
            "INVALID_SERVICE_NAMESPACE",
            format!("标准服务名 '{trimmed}' 格式非法。"),
        ));
    }
    let prefix = format!("{provider_plugin_id}.");
    if let Some(rest) = trimmed.strip_prefix(&prefix) {
        if valid_chars(rest) {
            return Ok(ServiceNamespaceKind::PluginPrivate);
        }
    }
    Err(BackendError::new(
        "INVALID_SERVICE_NAMESPACE",
        format!(
            "服务名 '{trimmed}' 必须以本插件前缀 '{prefix}' 开头，或使用受控公共命名空间 'standard.*'。"
        ),
    ))
}

#[derive(Clone)]
struct ProvidedService {
    service_name: String,
    provider_plugin_id: String,
    version: Version,
    methods: BTreeSet<String>,
    invoker: ServiceInvoker,
    cancel: CancellationToken,
}

struct ConsumerHandle {
    handle_id: String,
    consumer_plugin_id: String,
    service_name: String,
    version_req: VersionReq,
    bound_provider_id: Option<String>,
    state: ServiceHandleState,
    listener: ServiceStateListener,
}

#[derive(Clone, Debug)]
struct ActiveInboundCall {
    token: u64,
    causal: CausalContext,
    call_stack: Vec<String>,
}

#[derive(Default)]
struct SeamState {
    preferred_standard: BTreeMap<String, String>,
    active_providers: HashMap<String, ProvidedService>,
    /// All registered candidates for `standard.*` services, keyed by `service_name -> plugin_id`.
    standard_candidates: BTreeMap<String, BTreeMap<String, ProvidedService>>,
    consumers: HashMap<String, ConsumerHandle>,
    /// Host-authoritative active inbound service calls per provider plugin, held until each
    /// inbound call's async Future settles (immune to JS async loss & plugin forgery).
    active_inbound: HashMap<String, Vec<ActiveInboundCall>>,
}

struct InboundContextGuard<'a> {
    inner: &'a Mutex<SeamState>,
    plugin_id: String,
    token: u64,
}

impl Drop for InboundContextGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.inner.lock().unwrap();
        if let Some(list) = state.active_inbound.get_mut(&self.plugin_id) {
            list.retain(|entry| entry.token != self.token);
            if list.is_empty() {
                state.active_inbound.remove(&self.plugin_id);
            }
        }
    }
}

/// Host-wide cross-plugin Service Seam registry.
pub struct ServiceSeamRegistry {
    next_handle: AtomicU64,
    inner: Mutex<SeamState>,
}

impl Default for ServiceSeamRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ServiceSeamRegistry {
    pub fn new() -> Self {
        Self {
            next_handle: AtomicU64::new(1),
            inner: Mutex::new(SeamState::default()),
        }
    }

    pub fn load_preferred_standard_providers(&self, prefs: BTreeMap<String, String>) {
        let mut state = self.inner.lock().unwrap();
        state.preferred_standard = prefs;
    }

    pub fn preferred_standard_providers(&self) -> BTreeMap<String, String> {
        self.inner.lock().unwrap().preferred_standard.clone()
    }

    /// Registers a service provided by `provider_plugin_id`.
    ///
    /// - Private services (`<pluginId>.*`) are bound directly to the owning plugin.
    /// - Public `standard.*` services enforce global uniqueness: if another provider is already
    ///   active (and the caller is not the user-preferred provider), the caller is still recorded
    ///   as a switchable candidate and `SERVICE_ALREADY_PROVIDED` is returned.
    pub fn provide(
        &self,
        provider_plugin_id: &str,
        service_name: &str,
        version_str: &str,
        methods: Vec<String>,
        invoker: ServiceInvoker,
    ) -> Result<(), BackendError> {
        let kind = validate_service_namespace(provider_plugin_id, service_name)?;
        let version = Version::parse(version_str.trim()).map_err(|e| {
            BackendError::new("INVALID_PARAMS", format!("服务版本 '{version_str}' 非法：{e}"))
        })?;
        let method_set: BTreeSet<String> = methods
            .into_iter()
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty() && m.len() <= 64)
            .collect();
        if method_set.is_empty() {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                "服务至少必须声明一个可调用方法。",
            ));
        }

        let entry = ProvidedService {
            service_name: service_name.to_owned(),
            provider_plugin_id: provider_plugin_id.to_owned(),
            version,
            methods: method_set,
            invoker,
            cancel: CancellationToken::new(),
        };

        let mut notifications: Vec<(ServiceStateListener, String, ServiceHandleState, Option<String>)> =
            Vec::new();
        let mut return_conflict: Option<String> = None;

        {
            let mut state = self.inner.lock().unwrap();
            match kind {
                ServiceNamespaceKind::PluginPrivate => {
                    if let Some(prev) = state.active_providers.remove(service_name) {
                        prev.cancel.cancel();
                    }
                    state
                        .active_providers
                        .insert(service_name.to_owned(), entry.clone());
                    Self::rebind_consumers_locked(&mut state, service_name, &mut notifications);
                }
                ServiceNamespaceKind::Standard => {
                    state
                        .standard_candidates
                        .entry(service_name.to_owned())
                        .or_default()
                        .insert(provider_plugin_id.to_owned(), entry.clone());

                    let preferred = state.preferred_standard.get(service_name).cloned();
                    match state.active_providers.get(service_name) {
                        None => {
                            state
                                .active_providers
                                .insert(service_name.to_owned(), entry.clone());
                            Self::rebind_consumers_locked(
                                &mut state,
                                service_name,
                                &mut notifications,
                            );
                        }
                        Some(existing) if existing.provider_plugin_id == provider_plugin_id => {
                            let old = state.active_providers.remove(service_name).unwrap();
                            old.cancel.cancel();
                            state
                                .active_providers
                                .insert(service_name.to_owned(), entry.clone());
                            Self::rebind_consumers_locked(
                                &mut state,
                                service_name,
                                &mut notifications,
                            );
                        }
                        Some(existing) => {
                            let existing_id = existing.provider_plugin_id.clone();
                            if preferred.as_deref() == Some(provider_plugin_id) {
                                // Preferred provider just booted — atomically hand off from non-preferred.
                                Self::suspend_service_consumers_locked(
                                    &mut state,
                                    service_name,
                                    &mut notifications,
                                );
                                if let Some(old) = state.active_providers.remove(service_name) {
                                    old.cancel.cancel();
                                }
                                state
                                    .active_providers
                                    .insert(service_name.to_owned(), entry.clone());
                                Self::rebind_consumers_locked(
                                    &mut state,
                                    service_name,
                                    &mut notifications,
                                );
                            } else {
                                return_conflict = Some(existing_id);
                            }
                        }
                    }
                }
            }
        }

        for (listener, handle_id, next_state, provider) in notifications {
            listener(&handle_id, next_state, provider);
        }

        if let Some(existing_id) = return_conflict {
            return Err(BackendError::new(
                "SERVICE_ALREADY_PROVIDED",
                format!(
                    "标准服务 '{service_name}' 当前已由插件 '{existing_id}' 提供；本插件已登记为候选提供方，用户可在「设置 → 插件」中切换默认提供方。"
                ),
            ));
        }
        Ok(())
    }

    /// Unregisters a specific service provided by `provider_plugin_id`.
    pub fn unprovide(&self, provider_plugin_id: &str, service_name: &str) {
        let mut notifications = Vec::new();
        {
            let mut state = self.inner.lock().unwrap();
            if let Some(cands) = state.standard_candidates.get_mut(service_name) {
                cands.remove(provider_plugin_id);
                if cands.is_empty() {
                    state.standard_candidates.remove(service_name);
                }
            }
            let is_active = state
                .active_providers
                .get(service_name)
                .is_some_and(|p| p.provider_plugin_id == provider_plugin_id);
            if is_active {
                if let Some(old) = state.active_providers.remove(service_name) {
                    old.cancel.cancel();
                }
                Self::suspend_service_consumers_locked(&mut state, service_name, &mut notifications);
            }
        }
        for (listener, handle_id, next_state, provider) in notifications {
            listener(&handle_id, next_state, provider);
        }
    }

    /// Creates a consumer handle for `service_name` matching SemVer `version_req`.
    pub fn use_service(
        &self,
        consumer_plugin_id: &str,
        service_name: &str,
        version_req_str: &str,
        listener: ServiceStateListener,
    ) -> Result<ServiceUseReceipt, BackendError> {
        let trimmed = service_name.trim();
        if trimmed.is_empty() || trimmed.len() > 128 {
            return Err(BackendError::new("INVALID_PARAMS", "服务名称无效。"));
        }
        let version_req = VersionReq::parse(version_req_str.trim()).map_err(|e| {
            BackendError::new(
                "INVALID_PARAMS",
                format!("服务版本约束 '{version_req_str}' 非法：{e}"),
            )
        })?;
        let id_num = self.next_handle.fetch_add(1, Ordering::Relaxed);
        let handle_id = format!("svc_{id_num}");

        let (provider_plugin_id, handle_state) = {
            let mut state = self.inner.lock().unwrap();
            let matched_provider = state
                .active_providers
                .get(trimmed)
                .filter(|p| version_req.matches(&p.version))
                .map(|p| p.provider_plugin_id.clone());
            let initial_state = if matched_provider.is_some() {
                ServiceHandleState::Available
            } else {
                ServiceHandleState::Suspended
            };
            state.consumers.insert(
                handle_id.clone(),
                ConsumerHandle {
                    handle_id: handle_id.clone(),
                    consumer_plugin_id: consumer_plugin_id.to_owned(),
                    service_name: trimmed.to_owned(),
                    version_req,
                    bound_provider_id: matched_provider.clone(),
                    state: initial_state,
                    listener,
                },
            );
            (matched_provider, initial_state)
        };

        Ok(ServiceUseReceipt {
            handle_id,
            name: trimmed.to_owned(),
            version_req: version_req_str.trim().to_owned(),
            provider_plugin_id,
            state: handle_state,
        })
    }

    /// Releases a consumer handle owned by `consumer_plugin_id`.
    pub fn release_handle(&self, consumer_plugin_id: &str, handle_id: &str) {
        let mut state = self.inner.lock().unwrap();
        if state
            .consumers
            .get(handle_id)
            .is_some_and(|c| c.consumer_plugin_id == consumer_plugin_id)
        {
            state.consumers.remove(handle_id);
        }
    }

    /// Tears down ALL provided services AND consumer handles owned by `plugin_id`
    /// (called on plugin disable, uninstall, hot-reload, or circuit breaker trip).
    /// Downstream consumers transition cleanly to `Suspended` and in-flight calls abort with
    /// `SERVICE_SUSPENDED`.
    pub fn unregister_plugin(&self, plugin_id: &str) {
        let mut notifications = Vec::new();
        {
            let mut state = self.inner.lock().unwrap();
            state
                .consumers
                .retain(|_, handle| handle.consumer_plugin_id != plugin_id);
            state.active_inbound.remove(plugin_id);

            let mut empty_standard = Vec::new();
            for (svc, cands) in &mut state.standard_candidates {
                cands.remove(plugin_id);
                if cands.is_empty() {
                    empty_standard.push(svc.clone());
                }
            }
            for svc in empty_standard {
                state.standard_candidates.remove(&svc);
            }

            let owned_services: Vec<String> = state
                .active_providers
                .iter()
                .filter(|(_, p)| p.provider_plugin_id == plugin_id)
                .map(|(name, _)| name.clone())
                .collect();
            for svc in owned_services {
                if let Some(old) = state.active_providers.remove(&svc) {
                    old.cancel.cancel();
                }
                Self::suspend_service_consumers_locked(&mut state, &svc, &mut notifications);
            }
        }
        for (listener, handle_id, next_state, provider) in notifications {
            listener(&handle_id, next_state, provider);
        }
    }

    /// Atomically switches the default provider for a `standard.*` service:
    /// 1. Suspends all bound consumers & cancels in-flight RPCs on the old provider.
    /// 2. Unbinds the old provider and binds the selected candidate (if registered).
    /// 3. Rebinds SemVer-compatible consumers to the new provider (`Available`).
    pub fn set_standard_provider(
        &self,
        service_name: &str,
        provider_plugin_id: &str,
    ) -> Result<(), BackendError> {
        if !service_name.starts_with("standard.") {
            return Err(BackendError::new(
                "INVALID_SERVICE_NAMESPACE",
                "仅支持切换 standard.* 公共标准服务的默认提供方。",
            ));
        }
        let mut notifications = Vec::new();
        {
            let mut state = self.inner.lock().unwrap();
            let candidate = state
                .standard_candidates
                .get(service_name)
                .and_then(|map| map.get(provider_plugin_id))
                .cloned();
            if candidate.is_none()
                && state
                    .standard_candidates
                    .get(service_name)
                    .is_some_and(|m| !m.is_empty())
            {
                return Err(BackendError::new(
                    "INVALID_PARAMS",
                    format!("插件 '{provider_plugin_id}' 不是 '{service_name}' 的候选提供方。"),
                ));
            }
            state
                .preferred_standard
                .insert(service_name.to_owned(), provider_plugin_id.to_owned());

            // Atomic step 1: suspend existing consumers & cancel old provider in-flight RPCs.
            Self::suspend_service_consumers_locked(&mut state, service_name, &mut notifications);
            if let Some(old) = state.active_providers.remove(service_name) {
                old.cancel.cancel();
            }

            // Atomic step 2: activate target candidate with a fresh cancellation token.
            if let Some(mut next_provider) = candidate {
                next_provider.cancel = CancellationToken::new();
                state
                    .active_providers
                    .insert(service_name.to_owned(), next_provider);
                // Atomic step 3: rebind compatible consumers (`Available`).
                Self::rebind_consumers_locked(&mut state, service_name, &mut notifications);
            }
        }
        for (listener, handle_id, next_state, provider) in notifications {
            listener(&handle_id, next_state, provider);
        }
        Ok(())
    }

    pub fn list_standard_services(&self) -> Vec<StandardServiceSummary> {
        let state = self.inner.lock().unwrap();
        let mut names = BTreeSet::new();
        for name in state.standard_candidates.keys() {
            names.insert(name.clone());
        }
        for name in state.preferred_standard.keys() {
            names.insert(name.clone());
        }
        names
            .into_iter()
            .map(|service_name| {
                let active_provider_id = state
                    .active_providers
                    .get(&service_name)
                    .map(|p| p.provider_plugin_id.clone());
                let preferred_provider_id = state.preferred_standard.get(&service_name).cloned();
                let candidates = state
                    .standard_candidates
                    .get(&service_name)
                    .map(|map| {
                        map.values()
                            .map(|p| StandardServiceCandidateSummary {
                                plugin_id: p.provider_plugin_id.clone(),
                                version: p.version.to_string(),
                                methods: p.methods.iter().cloned().collect(),
                                active: active_provider_id.as_deref()
                                    == Some(p.provider_plugin_id.as_str()),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                StandardServiceSummary {
                    service_name,
                    active_provider_id,
                    preferred_provider_id,
                    candidates,
                }
            })
            .collect()
    }

    /// Monotonically merges plugin-supplied `call_stack` & `causal` with the host-authoritative
    /// floor of any unfinished inbound service calls for `plugin_id`.
    ///
    /// Security invariant:
    /// - Survives arbitrary `async`/`await` suspension inside JS or Sidecar handlers.
    /// - Prevents malicious plugins from resetting `hop` to 0 or truncating `visited` / `call_stack`.
    pub fn enforce_monotonic_call_context(
        &self,
        plugin_id: &str,
        supplied_stack: Option<Vec<String>>,
        supplied_causal: Option<CausalContext>,
    ) -> (Vec<String>, CausalContext) {
        let active: Vec<ActiveInboundCall> = {
            let state = self.inner.lock().unwrap();
            state
                .active_inbound
                .get(plugin_id)
                .cloned()
                .unwrap_or_default()
        };

        let mut merged_stack = Vec::new();
        for ctx in &active {
            for node in &ctx.call_stack {
                if !merged_stack.iter().any(|n| n == node) {
                    merged_stack.push(node.clone());
                }
            }
        }
        if let Some(supplied) = supplied_stack {
            for node in supplied {
                if !node.is_empty() && !merged_stack.iter().any(|n| n == &node) {
                    merged_stack.push(node);
                }
            }
        }
        if merged_stack.is_empty() || !merged_stack.iter().any(|n| n == plugin_id) {
            merged_stack.push(plugin_id.to_owned());
        }

        let merged_causal = if let Some(deepest) = active.iter().max_by_key(|c| c.causal.hop) {
            let mut visited = Vec::new();
            for ctx in &active {
                for node in &ctx.causal.visited {
                    if !visited.iter().any(|n| n == node) {
                        visited.push(node.clone());
                    }
                }
            }
            let mut max_hop = deepest.causal.hop;
            if let Some(sup) = supplied_causal {
                max_hop = max_hop.max(sup.hop);
                for node in sup.visited {
                    if !node.is_empty() && !visited.iter().any(|n| n == &node) {
                        visited.push(node);
                    }
                }
            }
            if !visited.iter().any(|n| n == plugin_id) {
                visited.push(plugin_id.to_owned());
            }
            CausalContext {
                trace_id: deepest.causal.trace_id.clone(),
                origin_plugin_id: deepest.causal.origin_plugin_id.clone(),
                hop: max_hop,
                visited,
            }
        } else {
            supplied_causal.unwrap_or_else(|| {
                CausalContext::root(
                    format!("tr_{}", uuid::Uuid::new_v4().simple()),
                    plugin_id,
                )
            })
        };

        (merged_stack, merged_causal)
    }

    /// Monotonically enforces host-tracked `CausalContext` on outbound `ctx.mijia` writes/scenes.
    pub fn enforce_monotonic_causal(
        &self,
        plugin_id: &str,
        supplied_causal: Option<CausalContext>,
    ) -> Option<CausalContext> {
        let has_active = {
            let state = self.inner.lock().unwrap();
            state
                .active_inbound
                .get(plugin_id)
                .is_some_and(|v| !v.is_empty())
        };
        if has_active {
            let (_, merged) = self.enforce_monotonic_call_context(plugin_id, None, supplied_causal);
            Some(merged)
        } else {
            supplied_causal
        }
    }

    /// Invokes a method through a consumer handle with full cycle/depth detection,
    /// host-enforced monotonic `CausalContext` propagation, and provider-disconnect cancellation (`SERVICE_SUSPENDED`).
    pub async fn call(
        &self,
        caller_plugin_id: &str,
        handle_id: &str,
        method: &str,
        params: Value,
        timeout_ms: Option<u64>,
        incoming_call_stack: Option<Vec<String>>,
        incoming_causal: Option<CausalContext>,
    ) -> Result<Value, BackendError> {
        let (service_name, provider) = {
            let state = self.inner.lock().unwrap();
            let handle = state.consumers.get(handle_id).ok_or_else(|| {
                BackendError::new("SERVICE_SUSPENDED", "服务消费句柄不存在或已释放。")
            })?;
            if handle.consumer_plugin_id != caller_plugin_id {
                return Err(BackendError::new(
                    "PERMISSION_DENIED",
                    "无权使用其他插件的服务消费句柄。",
                ));
            }
            if handle.state != ServiceHandleState::Available {
                return Err(BackendError::new(
                    "SERVICE_SUSPENDED",
                    format!("服务 '{}' 当前已挂起，提供方不可用。", handle.service_name),
                ));
            }
            let provider = state
                .active_providers
                .get(&handle.service_name)
                .filter(|p| {
                    handle.bound_provider_id.as_deref() == Some(p.provider_plugin_id.as_str())
                        && handle.version_req.matches(&p.version)
                })
                .cloned()
                .ok_or_else(|| {
                    BackendError::new(
                        "SERVICE_SUSPENDED",
                        format!("服务 '{}' 当前无可用提供方。", handle.service_name),
                    )
                })?;
            (handle.service_name.clone(), provider)
        };

        if !provider.methods.contains(method) {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                format!("服务 '{service_name}' 未声明方法 '{method}'。"),
            ));
        }

        // Enforce host-authoritative monotonic call_stack & CausalContext (immune to async loss & forgery).
        let (mut next_stack, base_causal) =
            self.enforce_monotonic_call_context(caller_plugin_id, incoming_call_stack, incoming_causal);

        if next_stack.iter().any(|p| p == &provider.provider_plugin_id)
            || next_stack.len() >= MAX_SERVICE_CALL_DEPTH
        {
            return Err(BackendError::new(
                "SERVICE_CYCLE_DETECTED",
                format!(
                    "检测到跨插件服务循环调用或调用链深度超限（最大 {} 层）：{} -> {}",
                    MAX_SERVICE_CALL_DEPTH,
                    next_stack.join(" -> "),
                    provider.provider_plugin_id
                ),
            ));
        }
        next_stack.push(provider.provider_plugin_id.clone());

        let next_causal = match base_causal.advance(&provider.provider_plugin_id) {
            Ok(c) => c,
            Err(PluginV3ErrorCode::CausalLoopDetected) => {
                // Keep exact hop progression if a 4-layer pure service chain already passed call_stack check,
                // while ensuring `hop >= MAX_CAUSAL_HOPS` so any downstream `ctx.mijia` call rejects immediately.
                let mut visited = base_causal.visited.clone();
                if !visited.iter().any(|v| v == &provider.provider_plugin_id) {
                    visited.push(provider.provider_plugin_id.clone());
                }
                CausalContext {
                    trace_id: base_causal.trace_id,
                    origin_plugin_id: base_causal.origin_plugin_id,
                    hop: base_causal.hop.saturating_add(1),
                    visited,
                }
            }
            Err(_) => unreachable!(),
        };

        // Track this active inbound invocation on the Rust host until the Future settles or cancels.
        let invoke_token = self.next_handle.fetch_add(1, Ordering::Relaxed);
        {
            let mut state = self.inner.lock().unwrap();
            state
                .active_inbound
                .entry(provider.provider_plugin_id.clone())
                .or_default()
                .push(ActiveInboundCall {
                    token: invoke_token,
                    causal: next_causal.clone(),
                    call_stack: next_stack.clone(),
                });
        }
        let _inbound_guard = InboundContextGuard {
            inner: &self.inner,
            plugin_id: provider.provider_plugin_id.clone(),
            token: invoke_token,
        };

        let effective_timeout = timeout_ms
            .unwrap_or(DEFAULT_SERVICE_CALL_TIMEOUT_MS)
            .clamp(50, MAX_SERVICE_CALL_TIMEOUT_MS);
        let cancel = provider.cancel.clone();
        let fut = (provider.invoker)(ServiceInvokeRequest {
            service_name: service_name.clone(),
            method: method.to_owned(),
            params,
            caller_plugin_id: caller_plugin_id.to_owned(),
            causal: next_causal,
            call_stack: next_stack,
            timeout_ms: effective_timeout,
        });

        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(BackendError::new(
                "SERVICE_SUSPENDED",
                format!("服务 '{service_name}' 提供方已停止或切换，在途调用已取消。"),
            )),
            res = tokio::time::timeout(Duration::from_millis(effective_timeout), fut) => match res {
                Ok(inner) => inner,
                Err(_) => Err(BackendError::new(
                    "TIMEOUT",
                    format!("调用服务 '{service_name}.{method}' 超时（{effective_timeout}ms）。"),
                )),
            }
        }
    }

    pub fn active_counts_for_plugin(&self, plugin_id: &str) -> (usize, usize) {
        let state = self.inner.lock().unwrap();
        let provided = state
            .active_providers
            .values()
            .filter(|p| p.provider_plugin_id == plugin_id)
            .count()
            + state
                .standard_candidates
                .values()
                .filter(|cands| {
                    cands.contains_key(plugin_id)
                        && !state
                            .active_providers
                            .values()
                            .any(|a| a.provider_plugin_id == plugin_id && cands.values().any(|c| c.service_name == a.service_name))
                })
                .count();
        let consumed = state
            .consumers
            .values()
            .filter(|c| c.consumer_plugin_id == plugin_id)
            .count();
        (provided, consumed)
    }

    fn suspend_service_consumers_locked(
        state: &mut SeamState,
        service_name: &str,
        out: &mut Vec<(ServiceStateListener, String, ServiceHandleState, Option<String>)>,
    ) {
        for handle in state.consumers.values_mut() {
            if handle.service_name == service_name {
                let changed =
                    handle.state != ServiceHandleState::Suspended || handle.bound_provider_id.is_some();
                handle.state = ServiceHandleState::Suspended;
                handle.bound_provider_id = None;
                if changed {
                    out.push((
                        handle.listener.clone(),
                        handle.handle_id.clone(),
                        ServiceHandleState::Suspended,
                        None,
                    ));
                }
            }
        }
    }

    fn rebind_consumers_locked(
        state: &mut SeamState,
        service_name: &str,
        out: &mut Vec<(ServiceStateListener, String, ServiceHandleState, Option<String>)>,
    ) {
        let active = state.active_providers.get(service_name).cloned();
        for handle in state.consumers.values_mut() {
            if handle.service_name != service_name {
                continue;
            }
            match &active {
                Some(provider) if handle.version_req.matches(&provider.version) => {
                    let changed = handle.state != ServiceHandleState::Available
                        || handle.bound_provider_id.as_deref()
                            != Some(provider.provider_plugin_id.as_str());
                    handle.state = ServiceHandleState::Available;
                    handle.bound_provider_id = Some(provider.provider_plugin_id.clone());
                    if changed {
                        out.push((
                            handle.listener.clone(),
                            handle.handle_id.clone(),
                            ServiceHandleState::Available,
                            Some(provider.provider_plugin_id.clone()),
                        ));
                    }
                }
                _ => {
                    let changed = handle.state != ServiceHandleState::Suspended
                        || handle.bound_provider_id.is_some();
                    handle.state = ServiceHandleState::Suspended;
                    handle.bound_provider_id = None;
                    if changed {
                        out.push((
                            handle.listener.clone(),
                            handle.handle_id.clone(),
                            ServiceHandleState::Suspended,
                            None,
                        ));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::AtomicUsize;

    fn echo_invoker(tag: &'static str) -> ServiceInvoker {
        Arc::new(move |req| {
            Box::pin(async move {
                Ok(json!({
                    "provider": tag,
                    "method": req.method,
                    "params": req.params,
                    "caller": req.caller_plugin_id,
                    "hop": req.causal.hop,
                    "stack": req.call_stack,
                }))
            })
        })
    }

    #[test]
    fn enforces_namespace_anti_squatting() {
        assert_eq!(
            validate_service_namespace("openrgb.bridge", "openrgb.bridge.effects").unwrap(),
            ServiceNamespaceKind::PluginPrivate
        );
        assert_eq!(
            validate_service_namespace("openrgb.bridge", "standard.lighting").unwrap(),
            ServiceNamespaceKind::Standard
        );
        let err = validate_service_namespace("evil.plugin", "openrgb.bridge.effects").unwrap_err();
        assert_eq!(err.code, "INVALID_SERVICE_NAMESPACE");
        let err2 = validate_service_namespace("evil.plugin", "other.svc").unwrap_err();
        assert_eq!(err2.code, "INVALID_SERVICE_NAMESPACE");
    }

    #[tokio::test]
    async fn standard_service_uniqueness_candidate_switching_and_suspension() {
        let seam = Arc::new(ServiceSeamRegistry::new());
        let events: Arc<Mutex<Vec<(ServiceHandleState, Option<String>)>>> =
            Arc::new(Mutex::new(Vec::new()));
        let ev_clone = events.clone();

        // Consumer subscribes before any provider exists -> initially Suspended.
        let receipt = seam
            .use_service(
                "consumer.app",
                "standard.lighting",
                "^1.0.0",
                Arc::new(move |_hid, st, prov| {
                    ev_clone.lock().unwrap().push((st, prov));
                }),
            )
            .unwrap();
        assert_eq!(receipt.state, ServiceHandleState::Suspended);

        let err = seam
            .call("consumer.app", &receipt.handle_id, "setColor", json!({}), None, None, None)
            .await
            .unwrap_err();
        assert_eq!(err.code, "SERVICE_SUSPENDED");

        // Provider A registers -> consumer wakes to Available.
        seam.provide(
            "openrgb.bridge",
            "standard.lighting",
            "1.2.0",
            vec!["setColor".into()],
            echo_invoker("openrgb"),
        )
        .unwrap();
        assert_eq!(
            *events.lock().unwrap(),
            vec![(ServiceHandleState::Available, Some("openrgb.bridge".into()))]
        );

        let res = seam
            .call(
                "consumer.app",
                &receipt.handle_id,
                "setColor",
                json!({"hex": "#ff0000"}),
                None,
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(res["provider"], "openrgb");

        // Provider B tries to register same standard.* -> SERVICE_ALREADY_PROVIDED, recorded as candidate.
        let dup = seam
            .provide(
                "razer.chroma",
                "standard.lighting",
                "1.3.0",
                vec!["setColor".into()],
                echo_invoker("razer"),
            )
            .unwrap_err();
        assert_eq!(dup.code, "SERVICE_ALREADY_PROVIDED");

        let list = seam.list_standard_services();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].candidates.len(), 2);

        // User switches default provider to Provider B -> atomic Suspend -> Available(B).
        events.lock().unwrap().clear();
        seam.set_standard_provider("standard.lighting", "razer.chroma")
            .unwrap();
        assert_eq!(
            *events.lock().unwrap(),
            vec![
                (ServiceHandleState::Suspended, None),
                (ServiceHandleState::Available, Some("razer.chroma".into())),
            ]
        );

        let res2 = seam
            .call(
                "consumer.app",
                &receipt.handle_id,
                "setColor",
                json!({"hex": "#00ff00"}),
                None,
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(res2["provider"], "razer");

        // Provider B unregisters -> consumer transitions to Suspended (never crashes).
        events.lock().unwrap().clear();
        seam.unregister_plugin("razer.chroma");
        assert_eq!(
            *events.lock().unwrap(),
            vec![(ServiceHandleState::Suspended, None)]
        );
    }

    #[tokio::test]
    async fn inflight_call_aborts_with_service_suspended_when_provider_unloads() {
        let seam = Arc::new(ServiceSeamRegistry::new());
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_c = entered.clone();
        seam.provide(
            "slow.provider",
            "slow.provider.work",
            "1.0.0",
            vec!["hang".into()],
            Arc::new(move |_| {
                let entered = entered_c.clone();
                Box::pin(async move {
                    entered.notify_one();
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    Ok(json!({"ok": true}))
                })
            }),
        )
        .unwrap();

        let receipt = seam
            .use_service(
                "fast.consumer",
                "slow.provider.work",
                "^1.0.0",
                Arc::new(|_, _, _| {}),
            )
            .unwrap();

        let seam_call = seam.clone();
        let hid = receipt.handle_id.clone();
        let task = tokio::spawn(async move {
            seam_call
                .call("fast.consumer", &hid, "hang", json!({}), Some(5000), None, None)
                .await
        });

        entered.notified().await;
        seam.unregister_plugin("slow.provider");

        let err = task.await.unwrap().unwrap_err();
        assert_eq!(err.code, "SERVICE_SUSPENDED");
    }

    #[tokio::test]
    async fn detects_cycle_and_max_depth_4() {
        let seam = Arc::new(ServiceSeamRegistry::new());
        let count = Arc::new(AtomicUsize::new(0));
        let c1 = count.clone();
        seam.provide(
            "plug.b",
            "plug.b.op",
            "1.0.0",
            vec!["go".into()],
            Arc::new(move |req| {
                c1.fetch_add(1, Ordering::Relaxed);
                Box::pin(async move { Ok(json!({ "stack": req.call_stack })) })
            }),
        )
        .unwrap();
        let receipt = seam
            .use_service("plug.a", "plug.b.op", "^1.0.0", Arc::new(|_, _, _| {}))
            .unwrap();

        // Direct cycle: stack already contains plug.b
        let err = seam
            .call(
                "plug.a",
                &receipt.handle_id,
                "go",
                json!({}),
                None,
                Some(vec!["plug.b".into(), "plug.a".into()]),
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, "SERVICE_CYCLE_DETECTED");

        // Depth limit 4: 4 items already on stack -> 5th hop rejected
        let err2 = seam
            .call(
                "plug.a",
                &receipt.handle_id,
                "go",
                json!({}),
                None,
                Some(vec![
                    "p1".into(),
                    "p2".into(),
                    "p3".into(),
                    "plug.a".into(),
                ]),
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(err2.code, "SERVICE_CYCLE_DETECTED");
        assert_eq!(count.load(Ordering::Relaxed), 0);
    }
}
