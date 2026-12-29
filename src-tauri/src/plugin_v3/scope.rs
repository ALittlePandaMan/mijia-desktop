//! Plugin API v3 Effect Scope, structured log ring, dual token-bucket rate limiters,
//! and 5-layer circuit breaker state machine.
use super::protocol::PluginV3ErrorCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio_util::sync::CancellationToken;

pub const MAX_INFLIGHT_RPCS: usize = 32;
pub const MAX_TIMERS_PER_PLUGIN: usize = 64;
pub const MAX_FILE_HANDLES_PER_PLUGIN: usize = 8;
pub const MAX_FILE_READ_CHUNK_BYTES: usize = 512 * 1024;
pub const INBOUND_EVENT_CAPACITY: usize = 256;
pub const OUTBOUND_RPC_CAPACITY: usize = 64;
pub const MIN_TIMER_INTERVAL_MS: u64 = 50;
pub const JS_MEMORY_LIMIT_BYTES: usize = 32 * 1024 * 1024;
pub const JS_MAX_STACK_BYTES: usize = 1024 * 1024;
pub const JS_TURN_TIMEOUT_MS: u64 = 500;
pub const JS_MAX_MICROTASK_JOBS_PER_PUMP: usize = 1_000;
pub const CIRCUIT_MAX_RATE_LIMITS_10S: usize = 20;
pub const CIRCUIT_MAX_CONSECUTIVE_FAULTS: usize = 3;
pub const CIRCUIT_MAX_CONSECUTIVE_MICROTASK_STORMS: usize = 5;
pub const MAX_LOG_ENTRIES: usize = 512;
pub const MAX_LOG_MESSAGE_BYTES: usize = 4 * 1024;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeSnapshot {
    pub timers: usize,
    pub ble_connections: usize,
    pub ble_notifications: usize,
    pub file_handles: usize,
    pub hardware_leases: usize,
    #[serde(default)]
    pub service_provides: usize,
    #[serde(default)]
    pub service_uses: usize,
    #[serde(default)]
    pub net_handles: usize,
    #[serde(default)]
    pub hid_handles: usize,
    #[serde(default)]
    pub serial_handles: usize,
    pub inflight_rpcs: usize,
    pub devices: usize,
    pub dropped_events: u64,
    pub cancelled: bool,
}

impl ScopeSnapshot {
    pub const fn is_zero_leaks(&self) -> bool {
        self.timers == 0
            && self.ble_connections == 0
            && self.ble_notifications == 0
            && self.file_handles == 0
            && self.hardware_leases == 0
            && self.service_provides == 0
            && self.service_uses == 0
            && self.net_handles == 0
            && self.hid_handles == 0
            && self.serial_handles == 0
            && self.inflight_rpcs == 0
            && self.devices == 0
    }
}

type CleanupHook = Box<dyn FnOnce() + Send + 'static>;

#[derive(Default)]
struct ScopeInner {
    timers: BTreeSet<u64>,
    ble_connections: BTreeSet<String>,
    ble_notifications: BTreeSet<String>,
    file_handles: BTreeSet<String>,
    hardware_leases: BTreeSet<String>,
    service_provides: BTreeSet<String>,
    service_uses: BTreeSet<String>,
    net_handles: BTreeSet<String>,
    hid_handles: BTreeSet<String>,
    serial_handles: BTreeSet<String>,
    devices: BTreeSet<String>,
    inflight_rpcs: usize,
    cleanups: Vec<CleanupHook>,
}

/// Deterministic resource owner bound to one plugin lifecycle generation.
/// Calling `dispose()` cancels the token, drains all registered resources, and runs cleanup hooks.
#[derive(Clone)]
pub struct EffectScope {
    plugin_id: String,
    cancel: CancellationToken,
    dropped_events: Arc<AtomicU64>,
    inner: Arc<Mutex<ScopeInner>>,
}

impl EffectScope {
    pub fn new(plugin_id: impl Into<String>) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            cancel: CancellationToken::new(),
            dropped_events: Arc::new(AtomicU64::new(0)),
            inner: Arc::new(Mutex::new(ScopeInner::default())),
        }
    }

    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn record_dropped_event(&self) -> u64 {
        self.dropped_events.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn register_timer(&self, id: u64) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        let mut inner = self.inner.lock().unwrap();
        if inner.timers.len() >= MAX_TIMERS_PER_PLUGIN && !inner.timers.contains(&id) {
            return false;
        }
        inner.timers.insert(id);
        true
    }

    pub fn timer_count(&self) -> usize {
        self.inner.lock().unwrap().timers.len()
    }

    pub fn unregister_timer(&self, id: u64) {
        self.inner.lock().unwrap().timers.remove(&id);
    }

    pub fn register_ble_connection(&self, conn_id: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.inner.lock().unwrap().ble_connections.insert(conn_id);
        true
    }

    pub fn unregister_ble_connection(&self, conn_id: &str) {
        self.inner.lock().unwrap().ble_connections.remove(conn_id);
    }

    pub fn register_ble_notification(&self, sub_id: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.inner.lock().unwrap().ble_notifications.insert(sub_id);
        true
    }

    pub fn unregister_ble_notification(&self, sub_id: &str) {
        self.inner.lock().unwrap().ble_notifications.remove(sub_id);
    }

    pub fn register_file_handle(&self, handle_id: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        let mut inner = self.inner.lock().unwrap();
        if inner.file_handles.len() >= MAX_FILE_HANDLES_PER_PLUGIN {
            return false;
        }
        inner.file_handles.insert(handle_id);
        true
    }

    pub fn unregister_file_handle(&self, handle_id: &str) {
        self.inner.lock().unwrap().file_handles.remove(handle_id);
    }

    pub fn active_file_handles(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .file_handles
            .iter()
            .cloned()
            .collect()
    }

    pub fn register_hardware_lease(&self, lease_id: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.inner.lock().unwrap().hardware_leases.insert(lease_id);
        true
    }

    pub fn unregister_hardware_lease(&self, lease_id: &str) {
        self.inner.lock().unwrap().hardware_leases.remove(lease_id);
    }

    pub fn register_service_provide(&self, service_name: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.inner
            .lock()
            .unwrap()
            .service_provides
            .insert(service_name);
        true
    }

    pub fn unregister_service_provide(&self, service_name: &str) {
        self.inner
            .lock()
            .unwrap()
            .service_provides
            .remove(service_name);
    }

    pub fn register_service_use(&self, handle_id: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.inner.lock().unwrap().service_uses.insert(handle_id);
        true
    }

    pub fn unregister_service_use(&self, handle_id: &str) {
        self.inner.lock().unwrap().service_uses.remove(handle_id);
    }

    pub fn register_net_handle(&self, handle_id: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.inner.lock().unwrap().net_handles.insert(handle_id);
        true
    }

    pub fn unregister_net_handle(&self, handle_id: &str) {
        self.inner.lock().unwrap().net_handles.remove(handle_id);
    }

    pub fn active_net_handles(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .net_handles
            .iter()
            .cloned()
            .collect()
    }

    pub fn register_hid_handle(&self, handle_id: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.inner.lock().unwrap().hid_handles.insert(handle_id);
        true
    }

    pub fn unregister_hid_handle(&self, handle_id: &str) {
        self.inner.lock().unwrap().hid_handles.remove(handle_id);
    }

    pub fn active_hid_handles(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .hid_handles
            .iter()
            .cloned()
            .collect()
    }

    pub fn register_serial_handle(&self, handle_id: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.inner.lock().unwrap().serial_handles.insert(handle_id);
        true
    }

    pub fn unregister_serial_handle(&self, handle_id: &str) {
        self.inner.lock().unwrap().serial_handles.remove(handle_id);
    }

    pub fn active_serial_handles(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .serial_handles
            .iter()
            .cloned()
            .collect()
    }

    pub fn active_hardware_leases(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .hardware_leases
            .iter()
            .cloned()
            .collect()
    }

    pub fn register_device(&self, device_id: String) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.inner.lock().unwrap().devices.insert(device_id);
        true
    }

    pub fn unregister_device(&self, device_id: &str) {
        self.inner.lock().unwrap().devices.remove(device_id);
    }

    pub fn try_acquire_inflight(&self) -> Result<InflightPermit, PluginV3ErrorCode> {
        if self.cancel.is_cancelled() {
            return Err(PluginV3ErrorCode::CircuitOpen);
        }
        let mut inner = self.inner.lock().unwrap();
        if inner.inflight_rpcs >= MAX_INFLIGHT_RPCS {
            return Err(PluginV3ErrorCode::TooManyInflight);
        }
        inner.inflight_rpcs += 1;
        Ok(InflightPermit {
            inner: self.inner.clone(),
        })
    }

    pub fn on_dispose(&self, hook: CleanupHook) {
        if self.cancel.is_cancelled() {
            hook();
            return;
        }
        self.inner.lock().unwrap().cleanups.push(hook);
    }

    pub fn active_ble_connections(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .ble_connections
            .iter()
            .cloned()
            .collect()
    }

    pub fn active_ble_notifications(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .ble_notifications
            .iter()
            .cloned()
            .collect()
    }

    pub fn dispose(&self) -> ScopeSnapshot {
        self.cancel.cancel();
        let cleanups = {
            let mut inner = self.inner.lock().unwrap();
            inner.timers.clear();
            inner.ble_connections.clear();
            inner.ble_notifications.clear();
            inner.file_handles.clear();
            inner.hardware_leases.clear();
            inner.service_provides.clear();
            inner.service_uses.clear();
            inner.net_handles.clear();
            inner.hid_handles.clear();
            inner.serial_handles.clear();
            inner.devices.clear();
            std::mem::take(&mut inner.cleanups)
        };
        for hook in cleanups.into_iter().rev() {
            hook();
        }
        self.snapshot()
    }

    pub fn snapshot(&self) -> ScopeSnapshot {
        let inner = self.inner.lock().unwrap();
        ScopeSnapshot {
            timers: inner.timers.len(),
            ble_connections: inner.ble_connections.len(),
            ble_notifications: inner.ble_notifications.len(),
            file_handles: inner.file_handles.len(),
            hardware_leases: inner.hardware_leases.len(),
            service_provides: inner.service_provides.len(),
            service_uses: inner.service_uses.len(),
            net_handles: inner.net_handles.len(),
            hid_handles: inner.hid_handles.len(),
            serial_handles: inner.serial_handles.len(),
            inflight_rpcs: inner.inflight_rpcs,
            devices: inner.devices.len(),
            dropped_events: self.dropped_events.load(Ordering::Relaxed),
            cancelled: self.cancel.is_cancelled(),
        }
    }
}

pub struct InflightPermit {
    inner: Arc<Mutex<ScopeInner>>,
}

impl Drop for InflightPermit {
    fn drop(&mut self) {
        let mut inner = self.inner.lock().unwrap();
        inner.inflight_rpcs = inner.inflight_rpcs.saturating_sub(1);
    }
}

// ============================================================================
// Dual Token-Bucket RPC Rate Limiter (Layer 3) & Circuit Breaker (Layer 5)
// ============================================================================

#[derive(Clone, Debug)]
pub struct TokenBucket {
    capacity: f64,
    tokens: f64,
    refill_per_sec: f64,
    last_refill: Instant,
}

impl TokenBucket {
    pub fn new(capacity: f64, refill_per_sec: f64) -> Self {
        Self {
            capacity,
            tokens: capacity,
            refill_per_sec,
            last_refill: Instant::now(),
        }
    }

    pub fn try_take(&mut self, cost: f64) -> bool {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last_refill).as_secs_f64();
        self.last_refill = now;
        self.tokens = (self.tokens + elapsed * self.refill_per_sec).min(self.capacity);
        if self.tokens >= cost {
            self.tokens -= cost;
            true
        } else {
            false
        }
    }
}

pub struct DualRateLimiter {
    control: TokenBucket,
    binary: TokenBucket,
    timer: TokenBucket,
}

impl Default for DualRateLimiter {
    fn default() -> Self {
        Self {
            control: TokenBucket::new(60.0, 30.0),
            binary: TokenBucket::new(240.0, 120.0),
            timer: TokenBucket::new(240.0, 120.0),
        }
    }
}

impl DualRateLimiter {
    pub fn take_control(&mut self) -> Result<(), PluginV3ErrorCode> {
        if self.control.try_take(1.0) {
            Ok(())
        } else {
            Err(PluginV3ErrorCode::RateLimited)
        }
    }

    pub fn take_timer(&mut self) -> Result<(), PluginV3ErrorCode> {
        if self.timer.try_take(1.0) {
            Ok(())
        } else {
            Err(PluginV3ErrorCode::RateLimited)
        }
    }

    pub fn take_binary(&mut self) -> Result<(), PluginV3ErrorCode> {
        if self.binary.try_take(1.0) {
            Ok(())
        } else {
            Err(PluginV3ErrorCode::RateLimited)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum PluginRuntimeStatus {
    Stopped,
    Running,
    Faulted {
        code: PluginV3ErrorCode,
        reason: String,
        #[serde(rename = "atMs")]
        at_ms: u64,
    },
    IncompatiblePlatform {
        reason: String,
    },
}

#[derive(Default)]
pub struct CircuitBreaker {
    rate_limit_hits: VecDeque<Instant>,
    consecutive_faults: usize,
    consecutive_microtask_storms: usize,
    tripped: Option<(PluginV3ErrorCode, String)>,
}

impl CircuitBreaker {
    pub fn is_open(&self) -> bool {
        self.tripped.is_some()
    }

    pub fn fault_info(&self) -> Option<&(PluginV3ErrorCode, String)> {
        self.tripped.as_ref()
    }

    pub fn record_turn_ok(&mut self) {
        self.consecutive_faults = 0;
        self.consecutive_microtask_storms = 0;
    }

    pub fn record_rate_limit(&mut self) -> bool {
        let now = Instant::now();
        let cutoff = now.checked_sub(Duration::from_secs(10)).unwrap_or(now);
        while self.rate_limit_hits.front().is_some_and(|t| *t < cutoff) {
            self.rate_limit_hits.pop_front();
        }
        self.rate_limit_hits.push_back(now);
        if self.rate_limit_hits.len() >= CIRCUIT_MAX_RATE_LIMITS_10S {
            self.trip(
                PluginV3ErrorCode::CircuitOpen,
                "10 秒内触发限流超过 20 次，已自动熔断并释放资源。",
            );
            return true;
        }
        false
    }

    pub fn record_microtask_storm(&mut self) -> bool {
        self.consecutive_microtask_storms += 1;
        if self.consecutive_microtask_storms >= CIRCUIT_MAX_CONSECUTIVE_MICROTASK_STORMS {
            self.trip(
                PluginV3ErrorCode::CircuitOpen,
                "连续 5 次触发微任务风暴上限（1,000 jobs/turn），已自动熔断。",
            );
            return true;
        }
        false
    }

    pub fn record_fault(&mut self, code: PluginV3ErrorCode, reason: impl Into<String>) -> bool {
        self.consecutive_faults += 1;
        if self.consecutive_faults >= CIRCUIT_MAX_CONSECUTIVE_FAULTS
            || matches!(code, PluginV3ErrorCode::OutOfMemory)
        {
            self.trip(code, reason);
            return true;
        }
        false
    }

    pub fn trip(&mut self, code: PluginV3ErrorCode, reason: impl Into<String>) {
        if self.tripped.is_none() {
            self.tripped = Some((code, reason.into()));
        }
    }
}

// ============================================================================
// Structured Log Ring (<= 4 KiB per line)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginLogEntry {
    pub timestamp_ms: u64,
    pub level: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Value>,
}

#[derive(Clone, Default)]
pub struct LogRing {
    entries: Arc<Mutex<VecDeque<PluginLogEntry>>>,
}

impl LogRing {
    pub fn push(&self, level: &str, message: &str, fields: Option<Value>) {
        let truncated = truncate_utf8(message, MAX_LOG_MESSAGE_BYTES);
        let mut entries = self.entries.lock().unwrap();
        if entries.len() >= MAX_LOG_ENTRIES {
            entries.pop_front();
        }
        entries.push_back(PluginLogEntry {
            timestamp_ms: now_ms(),
            level: level.to_owned(),
            message: truncated,
            fields,
        });
    }

    pub fn snapshot(&self) -> Vec<PluginLogEntry> {
        self.entries.lock().unwrap().iter().cloned().collect()
    }

    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }
}

fn truncate_utf8(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    input[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn effect_scope_tracks_and_disposes_to_zero_leaks() {
        let scope = EffectScope::new("demo.plugin");
        let cleaned = Arc::new(AtomicUsize::new(0));
        let c = cleaned.clone();
        scope.on_dispose(Box::new(move || {
            c.fetch_add(1, Ordering::SeqCst);
        }));
        assert!(scope.register_timer(1));
        assert!(scope.register_ble_connection("conn-1".into()));
        assert!(scope.register_ble_notification("sub-1".into()));
        assert!(scope.register_device("dev-1".into()));

        let permit = scope.try_acquire_inflight().unwrap();
        assert_eq!(scope.snapshot().inflight_rpcs, 1);
        drop(permit);

        let after = scope.dispose();
        assert!(after.cancelled);
        assert!(after.is_zero_leaks());
        assert_eq!(cleaned.load(Ordering::SeqCst), 1);
        assert!(!scope.register_timer(2));
    }

    #[test]
    fn inflight_cap_and_circuit_breaker_thresholds_match_spec() {
        let scope = EffectScope::new("demo.plugin");
        let mut permits = Vec::new();
        for _ in 0..MAX_INFLIGHT_RPCS {
            permits.push(scope.try_acquire_inflight().unwrap());
        }
        assert_eq!(
            scope.try_acquire_inflight().err(),
            Some(PluginV3ErrorCode::TooManyInflight)
        );
        drop(permits);

        let mut breaker = CircuitBreaker::default();
        for _ in 0..19 {
            assert!(!breaker.record_rate_limit());
        }
        assert!(breaker.record_rate_limit());
        assert!(breaker.is_open());

        let mut storm = CircuitBreaker::default();
        for _ in 0..4 {
            assert!(!storm.record_microtask_storm());
        }
        assert!(storm.record_microtask_storm());

        let mut faults = CircuitBreaker::default();
        assert!(!faults.record_fault(PluginV3ErrorCode::RuntimeInterrupted, "t1"));
        assert!(!faults.record_fault(PluginV3ErrorCode::RuntimeInterrupted, "t2"));
        assert!(faults.record_fault(PluginV3ErrorCode::RuntimeInterrupted, "t3"));
    }
}
