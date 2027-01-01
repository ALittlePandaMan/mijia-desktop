//! PC hardware ecosystem global bus mutex guards, 5-strike contention backoff,
//! and host/broker exclusive `HardwareLease` arbitration (Architecture Plan Section 4.4).
//!
//! Interoperates with HWiNFO64, FanControl, LibreHardwareMonitor, OpenRGB, and MSI Afterburner
//! using the 4 standard Windows named mutexes in strict ascending lock order (1 -> 4):
//!   1. `Global\Access_PCI`
//!   2. `Global\Access_ISA`
//!   3. `Global\Access_EC`
//!   4. `Global\Access_SMBUS.HTP.Method`
//!
//! Safety invariants:
//! - Single acquisition timeout is 250ms (`BUS_MUTEX_TIMEOUT_MS`).
//! - `WAIT_ABANDONED` is safely taken over with an explicit warning flag (`abandoned = true`).
//! - On timeout, writes MUST NEVER bypass the mutex: immediately return `BUS_CONTENTION`.
//! - 5 consecutive contentions on one channel trigger a 2,000ms backoff + inline banner notice.
use crate::protocol::v3::{
    BrokerErrorCodeV3, GlobalBusMutex, HardwareBusKind, HardwareLeaseKey, BUS_MUTEX_TIMEOUT_MS,
};
use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};

pub const CONTENTION_STRIKE_THRESHOLD: u32 = 5;
pub const CONTENTION_BACKOFF_MS: u64 = 2_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BusLockError {
    BusContention {
        mutex: GlobalBusMutex,
        waited_ms: u32,
    },
    InvalidLockOrder,
    SystemError {
        mutex: GlobalBusMutex,
        code: u32,
    },
}

impl BusLockError {
    pub fn broker_error_code(&self) -> BrokerErrorCodeV3 {
        match self {
            Self::BusContention { .. } => BrokerErrorCodeV3::BusContention,
            Self::InvalidLockOrder => BrokerErrorCodeV3::InvalidTarget,
            Self::SystemError { .. } => BrokerErrorCodeV3::DriverUnavailable,
        }
    }
}

/// Result of acquiring one or more global bus mutexes in strict ascending order.
pub struct MultiBusLockGuard<G> {
    /// Stored in acquisition order; dropped in reverse order via Drop or Vec unwind.
    guards: Vec<G>,
    pub abandoned_locks: Vec<GlobalBusMutex>,
}

impl<G> MultiBusLockGuard<G> {
    pub fn has_abandoned(&self) -> bool {
        !self.abandoned_locks.is_empty()
    }

    pub fn count(&self) -> usize {
        self.guards.len()
    }
}

impl<G> Drop for MultiBusLockGuard<G> {
    fn drop(&mut self) {
        // Release in strict reverse order (4 -> 3 -> 2 -> 1).
        while let Some(g) = self.guards.pop() {
            drop(g);
        }
    }
}

#[cfg(windows)]
pub mod win32 {
    use super::*;
    use crate::peer::wide;
    use std::ptr;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    };

    /// RAII guard for a single Windows named kernel mutex.
    pub struct Win32MutexGuard {
        handle: HANDLE,
        name: String,
    }

    // SAFETY: Win32 mutex handles can only be released on the acquiring thread;
    // keeping `!Send` prevents accidentally moving ownership across threads before `ReleaseMutex`.
    impl Drop for Win32MutexGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = ReleaseMutex(self.handle);
                let _ = CloseHandle(self.handle);
            }
        }
    }

    impl Win32MutexGuard {
        pub fn name(&self) -> &str {
            &self.name
        }
    }

    /// Acquires a single named Windows mutex with a bounded timeout.
    /// Returns `(guard, abandoned)` where `abandoned == true` means `WAIT_ABANDONED` occurred
    /// and this process safely took ownership after another process crashed while holding the lock.
    pub fn acquire_named_mutex(
        name: &str,
        mutex_kind: GlobalBusMutex,
        timeout_ms: u32,
    ) -> Result<(Win32MutexGuard, bool), BusLockError> {
        let wide_name = wide(name);
        let handle = unsafe { CreateMutexW(ptr::null(), 0, wide_name.as_ptr()) };
        if handle.is_null() {
            return Err(BusLockError::SystemError {
                mutex: mutex_kind,
                code: unsafe { GetLastError() },
            });
        }
        let wait = unsafe { WaitForSingleObject(handle, timeout_ms) };
        match wait {
            WAIT_OBJECT_0 => Ok((
                Win32MutexGuard {
                    handle,
                    name: name.to_owned(),
                },
                false,
            )),
            WAIT_ABANDONED => Ok((
                Win32MutexGuard {
                    handle,
                    name: name.to_owned(),
                },
                true,
            )),
            WAIT_TIMEOUT => {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                Err(BusLockError::BusContention {
                    mutex: mutex_kind,
                    waited_ms: timeout_ms,
                })
            }
            _ => {
                let code = unsafe { GetLastError() };
                unsafe {
                    let _ = CloseHandle(handle);
                }
                Err(BusLockError::SystemError {
                    mutex: mutex_kind,
                    code,
                })
            }
        }
    }

    /// Acquires a strictly ordered list of ecosystem global bus mutexes (`1 -> 2 -> 3 -> 4`).
    /// Never bypasses a contended lock; releases any already-acquired locks on partial failure.
    pub fn acquire_ordered_global(
        locks: &[GlobalBusMutex],
        timeout_ms: u32,
    ) -> Result<MultiBusLockGuard<Win32MutexGuard>, BusLockError> {
        acquire_ordered_with_names(locks, timeout_ms, |m| m.win32_name().to_owned())
    }

    /// Same strict ordered lock acquisition with customizable Win32 kernel object names
    /// (used by offline multi-thread tests to isolate mutex names cleanly).
    pub fn acquire_ordered_with_names(
        locks: &[GlobalBusMutex],
        timeout_ms: u32,
        name_for: impl Fn(GlobalBusMutex) -> String,
    ) -> Result<MultiBusLockGuard<Win32MutexGuard>, BusLockError> {
        if locks.is_empty() || !GlobalBusMutex::validate_lock_order(locks) {
            return Err(BusLockError::InvalidLockOrder);
        }
        let mut guards = Vec::with_capacity(locks.len());
        let mut abandoned_locks = Vec::new();
        for &lock in locks {
            let name = name_for(lock);
            match acquire_named_mutex(&name, lock, timeout_ms) {
                Ok((guard, abandoned)) => {
                    if abandoned {
                        abandoned_locks.push(lock);
                    }
                    guards.push(guard);
                }
                Err(err) => {
                    // Release previously held locks in reverse order immediately.
                    while let Some(g) = guards.pop() {
                        drop(g);
                    }
                    return Err(err);
                }
            }
        }
        Ok(MultiBusLockGuard {
            guards,
            abandoned_locks,
        })
    }

    /// Convenience helper using the frozen 250ms timeout (`BUS_MUTEX_TIMEOUT_MS`).
    pub fn acquire_for_bus(
        bus: HardwareBusKind,
    ) -> Result<MultiBusLockGuard<Win32MutexGuard>, BusLockError> {
        let required = required_mutexes_for_bus(bus);
        acquire_ordered_global(required, BUS_MUTEX_TIMEOUT_MS)
    }
}

/// Returns the strictly ascending (`1 -> 4`) global bus mutex sequence required for a hardware bus.
pub fn required_mutexes_for_bus(bus: HardwareBusKind) -> &'static [GlobalBusMutex] {
    match bus {
        HardwareBusKind::Gpu => &[GlobalBusMutex::Pci],
        HardwareBusKind::MotherboardPwm => &[GlobalBusMutex::Isa, GlobalBusMutex::Ec],
        HardwareBusKind::Wmi => &[GlobalBusMutex::Ec],
        HardwareBusKind::Ec => &[GlobalBusMutex::Ec],
        HardwareBusKind::Smbus => &[GlobalBusMutex::Pci, GlobalBusMutex::Smbus],
    }
}

/// Tracks per-channel consecutive `BUS_CONTENTION` counts.
/// After 5 consecutive contentions, backs off for 2,000ms and exposes an inline banner message.
#[derive(Default)]
pub struct BusContentionTracker {
    channels: HashMap<String, ChannelContentionState>,
}

#[derive(Clone, Debug)]
struct ChannelContentionState {
    consecutive: u32,
    backoff_until: Option<Instant>,
    banner: Option<String>,
}

impl BusContentionTracker {
    pub fn check_backoff(&mut self, channel: &str, now: Instant) -> Result<(), (BrokerErrorCodeV3, Option<String>)> {
        if let Some(state) = self.channels.get_mut(channel) {
            if let Some(until) = state.backoff_until {
                if now < until {
                    return Err((BrokerErrorCodeV3::BusContention, state.banner.clone()));
                }
                // Backoff elapsed: allow probing again while keeping consecutive reset.
                state.backoff_until = None;
                state.consecutive = 0;
            }
        }
        Ok(())
    }

    pub fn record_contention(&mut self, channel: &str, mutex: GlobalBusMutex, now: Instant) -> Option<String> {
        let entry = self
            .channels
            .entry(channel.to_owned())
            .or_insert_with(|| ChannelContentionState {
                consecutive: 0,
                backoff_until: None,
                banner: None,
            });
        entry.consecutive = entry.consecutive.saturating_add(1);
        if entry.consecutive >= CONTENTION_STRIKE_THRESHOLD {
            entry.backoff_until = Some(now + Duration::from_millis(CONTENTION_BACKOFF_MS));
            let msg = format!(
                "硬件总线（{}）与外部监控软件（如 HWiNFO64 / FanControl / Afterburner）连续发生 {} 次冲突，已安全退避 2 秒并暂停写入。",
                mutex.win32_name(),
                entry.consecutive
            );
            entry.banner = Some(msg.clone());
            return Some(msg);
        }
        None
    }

    pub fn record_success(&mut self, channel: &str) {
        self.channels.remove(channel);
    }

    pub fn active_banner(&self, channel: &str) -> Option<&str> {
        self.channels
            .get(channel)
            .and_then(|s| s.banner.as_deref())
    }

    pub fn any_active_banner(&self, now: Instant) -> Option<String> {
        self.channels.values().find_map(|state| {
            if state.backoff_until.is_some_and(|until| now < until) {
                state.banner.clone()
            } else {
                None
            }
        })
    }
}

/// Exclusive hardware actuator lease registry preventing multiple plugins from fighting over
/// the same `(HardwareBusKind, physical_id)` simultaneously.
#[derive(Default)]
pub struct HardwareLeaseTable {
    /// Keyed by `(bus, physical_id)` -> `(lease_id, owner_lease_key, last_heartbeat, power_epoch)`.
    by_actuator: BTreeMap<(HardwareBusKind, String), ActiveLeaseRecord>,
    by_lease_id: HashMap<String, (HardwareBusKind, String)>,
}

#[derive(Clone, Debug)]
pub struct ActiveLeaseRecord {
    pub lease_id: String,
    pub key: HardwareLeaseKey,
    pub last_heartbeat: Instant,
    pub power_epoch: u64,
}

impl HardwareLeaseTable {
    pub fn acquire(
        &mut self,
        lease_id: String,
        key: HardwareLeaseKey,
        power_epoch: u64,
        now: Instant,
    ) -> Result<String, BrokerErrorCodeV3> {
        if !key.valid() {
            return Err(BrokerErrorCodeV3::InvalidTarget);
        }
        let actuator = (key.bus, key.physical_id.clone());
        if let Some(existing) = self.by_actuator.get_mut(&actuator) {
            if existing.key.plugin_id == key.plugin_id {
                existing.last_heartbeat = now;
                existing.power_epoch = power_epoch;
                return Ok(existing.lease_id.clone());
            }
            return Err(BrokerErrorCodeV3::LeaseConflict);
        }
        self.by_lease_id.insert(lease_id.clone(), actuator.clone());
        self.by_actuator.insert(
            actuator,
            ActiveLeaseRecord {
                lease_id: lease_id.clone(),
                key,
                last_heartbeat: now,
                power_epoch,
            },
        );
        Ok(lease_id)
    }

    pub fn heartbeat(
        &mut self,
        plugin_id: &str,
        lease_id: &str,
        current_power_epoch: u64,
        now: Instant,
    ) -> Result<HardwareLeaseKey, BrokerErrorCodeV3> {
        let Some(actuator) = self.by_lease_id.get(lease_id).cloned() else {
            return Err(BrokerErrorCodeV3::InvalidTarget);
        };
        let Some(rec) = self.by_actuator.get_mut(&actuator) else {
            return Err(BrokerErrorCodeV3::InvalidTarget);
        };
        if rec.key.plugin_id != plugin_id {
            return Err(BrokerErrorCodeV3::LeaseConflict);
        }
        if rec.power_epoch != current_power_epoch {
            return Err(BrokerErrorCodeV3::PowerSuspended);
        }
        rec.last_heartbeat = now;
        Ok(rec.key.clone())
    }

    pub fn verify_owner(
        &self,
        plugin_id: &str,
        lease_id: &str,
        current_power_epoch: u64,
    ) -> Result<HardwareLeaseKey, BrokerErrorCodeV3> {
        let Some(actuator) = self.by_lease_id.get(lease_id) else {
            return Err(BrokerErrorCodeV3::InvalidTarget);
        };
        let Some(rec) = self.by_actuator.get(actuator) else {
            return Err(BrokerErrorCodeV3::InvalidTarget);
        };
        if rec.key.plugin_id != plugin_id {
            return Err(BrokerErrorCodeV3::LeaseConflict);
        }
        if rec.power_epoch != current_power_epoch {
            return Err(BrokerErrorCodeV3::PowerSuspended);
        }
        Ok(rec.key.clone())
    }

    pub fn release(&mut self, plugin_id: &str, lease_id: &str) -> Result<HardwareLeaseKey, BrokerErrorCodeV3> {
        let Some(actuator) = self.by_lease_id.get(lease_id).cloned() else {
            return Err(BrokerErrorCodeV3::InvalidTarget);
        };
        let owned = self
            .by_actuator
            .get(&actuator)
            .is_some_and(|rec| rec.key.plugin_id == plugin_id);
        if !owned {
            return Err(BrokerErrorCodeV3::LeaseConflict);
        }
        self.by_lease_id.remove(lease_id);
        Ok(self.by_actuator.remove(&actuator).unwrap().key)
    }

    pub fn release_key(&mut self, key: &HardwareLeaseKey) {
        let actuator = (key.bus, key.physical_id.clone());
        if self.by_actuator.get(&actuator).is_some_and(|r| &r.key == key) {
            if let Some(rec) = self.by_actuator.remove(&actuator) {
                self.by_lease_id.remove(&rec.lease_id);
            }
        }
    }

    pub fn release_all_for_plugin(&mut self, plugin_id: &str) -> Vec<ActiveLeaseRecord> {
        let keys: Vec<(HardwareBusKind, String)> = self
            .by_actuator
            .iter()
            .filter(|(_, rec)| rec.key.plugin_id == plugin_id)
            .map(|(k, _)| k.clone())
            .collect();
        let mut removed = Vec::with_capacity(keys.len());
        for k in keys {
            if let Some(rec) = self.by_actuator.remove(&k) {
                self.by_lease_id.remove(&rec.lease_id);
                removed.push(rec);
            }
        }
        removed
    }

    pub fn release_all(&mut self) -> Vec<ActiveLeaseRecord> {
        self.by_lease_id.clear();
        std::mem::take(&mut self.by_actuator).into_values().collect()
    }

    pub fn expired_leases(&self, now: Instant, timeout: Duration) -> Vec<ActiveLeaseRecord> {
        self.by_actuator
            .values()
            .filter(|rec| now.saturating_duration_since(rec.last_heartbeat) > timeout)
            .cloned()
            .collect()
    }

    pub fn active_count(&self) -> usize {
        self.by_actuator.len()
    }

    pub fn active_count_for_plugin(&self, plugin_id: &str) -> usize {
        self.by_actuator
            .values()
            .filter(|rec| rec.key.plugin_id == plugin_id)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    #[test]
    fn required_bus_locks_always_follow_strict_ascending_order() {
        for bus in [
            HardwareBusKind::Gpu,
            HardwareBusKind::MotherboardPwm,
            HardwareBusKind::Wmi,
            HardwareBusKind::Ec,
            HardwareBusKind::Smbus,
        ] {
            let seq = required_mutexes_for_bus(bus);
            assert!(!seq.is_empty());
            assert!(GlobalBusMutex::validate_lock_order(seq));
        }
    }

    #[test]
    fn contention_tracker_backs_off_2000ms_after_5_strikes() {
        let mut tracker = BusContentionTracker::default();
        let t0 = Instant::now();
        for strike in 1..=4 {
            let banner = tracker.record_contention("smbus:0", GlobalBusMutex::Smbus, t0);
            assert!(banner.is_none(), "strike {strike} should not trigger backoff yet");
            assert!(tracker.check_backoff("smbus:0", t0).is_ok());
        }
        // 5th consecutive contention triggers 2000ms backoff + inline banner.
        let banner = tracker.record_contention("smbus:0", GlobalBusMutex::Smbus, t0);
        assert!(banner.as_deref().unwrap().contains(r"Global\Access_SMBUS.HTP.Method"));
        let err = tracker
            .check_backoff("smbus:0", t0 + Duration::from_millis(500))
            .unwrap_err();
        assert_eq!(err.0, BrokerErrorCodeV3::BusContention);
        assert!(err.1.is_some());

        // After 2000ms, channel is eligible again and success resets state.
        assert!(tracker
            .check_backoff("smbus:0", t0 + Duration::from_millis(2001))
            .is_ok());
        tracker.record_success("smbus:0");
        assert!(tracker.active_banner("smbus:0").is_none());
    }

    #[test]
    fn lease_table_enforces_exclusive_ownership_and_power_epoch() {
        let mut table = HardwareLeaseTable::default();
        let now = Instant::now();
        let key_a = HardwareLeaseKey {
            plugin_id: "plugin.a".into(),
            bus: HardwareBusKind::Gpu,
            physical_id: "pci:0000:01:00.0:fan:0".into(),
        };
        let key_b = HardwareLeaseKey {
            plugin_id: "plugin.b".into(),
            bus: HardwareBusKind::Gpu,
            physical_id: "pci:0000:01:00.0:fan:0".into(),
        };

        let lease_a = table.acquire("lease-1".into(), key_a.clone(), 1, now).unwrap();
        assert_eq!(lease_a, "lease-1");
        // Second plugin attempting the same actuator gets LEASE_CONFLICT.
        assert_eq!(
            table.acquire("lease-2".into(), key_b.clone(), 1, now),
            Err(BrokerErrorCodeV3::LeaseConflict)
        );
        // Same plugin re-acquiring is idempotent and returns existing lease.
        assert_eq!(
            table.acquire("lease-3".into(), key_a, 1, now).unwrap(),
            "lease-1"
        );
        // Heartbeat with changed power_epoch fails with POWER_SUSPENDED.
        assert_eq!(
            table.heartbeat("plugin.a", "lease-1", 2, now),
            Err(BrokerErrorCodeV3::PowerSuspended)
        );
        // Releasing plugin.a allows plugin.b to acquire cleanly.
        assert_eq!(table.release_all_for_plugin("plugin.a").len(), 1);
        assert!(table.acquire("lease-2".into(), key_b, 2, now).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn win32_external_thread_holding_smbus_mutex_triggers_250ms_bus_contention_without_bypass() {
        let unique_prefix = format!("Local\\MijiaBusTest.{}.", crate::peer::random_uuid().simple());
        // Try acquiring the real Global\Access_SMBUS.HTP.Method when permitted, and always run
        // the deterministic isolated Win32 contention test so non-elevated runners verify exact timing.
        let use_global = win32::acquire_named_mutex(
            GlobalBusMutex::Smbus.win32_name(),
            GlobalBusMutex::Smbus,
            10,
        )
        .is_ok();
        let smbus_name = if use_global {
            GlobalBusMutex::Smbus.win32_name().to_owned()
        } else {
            format!("{unique_prefix}Access_SMBUS.HTP.Method")
        };

        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let holder_entered = entered.clone();
        let holder_release = release.clone();
        let holder_name = smbus_name.clone();

        let holder = std::thread::spawn(move || {
            let _guard = win32::acquire_named_mutex(&holder_name, GlobalBusMutex::Smbus, 250)
                .expect("external thread acquires SMBUS mutex");
            holder_entered.wait();
            holder_release.wait();
        });

        entered.wait();
        let start = Instant::now();
        let err = win32::acquire_ordered_with_names(
            &[GlobalBusMutex::Pci, GlobalBusMutex::Smbus],
            BUS_MUTEX_TIMEOUT_MS,
            |m| match m {
                GlobalBusMutex::Smbus => smbus_name.clone(),
                other => format!("{unique_prefix}{:?}", other),
            },
        )
        .err()
        .expect("must fail with BUS_CONTENTION while external thread holds SMBUS mutex");
        let elapsed = start.elapsed();

        assert_eq!(
            err,
            BusLockError::BusContention {
                mutex: GlobalBusMutex::Smbus,
                waited_ms: BUS_MUTEX_TIMEOUT_MS,
            }
        );
        assert_eq!(err.broker_error_code(), BrokerErrorCodeV3::BusContention);
        assert!(
            elapsed >= Duration::from_millis(200),
            "expected ~250ms wait, got {elapsed:?}"
        );

        // Verify PCI lock was released on partial failure and never deadlocks.
        release.wait();
        holder.join().unwrap();

        let acquired = win32::acquire_ordered_with_names(
            &[
                GlobalBusMutex::Pci,
                GlobalBusMutex::Isa,
                GlobalBusMutex::Ec,
                GlobalBusMutex::Smbus,
            ],
            BUS_MUTEX_TIMEOUT_MS,
            |m| match m {
                GlobalBusMutex::Smbus => smbus_name.clone(),
                other => format!("{unique_prefix}{:?}", other),
            },
        )
        .expect("ordered 1->4 acquisition succeeds once holder releases");
        assert_eq!(acquired.count(), 4);
        assert!(!acquired.has_abandoned());
    }

    #[cfg(windows)]
    #[test]
    fn win32_mutex_rejects_out_of_order_and_takes_over_wait_abandoned() {
        let unique = format!("Local\\MijiaAbandoned.{}", crate::peer::random_uuid().simple());

        // Reject reverse order (4 -> 1) before touching OS handles.
        assert_eq!(
            win32::acquire_ordered_with_names(
                &[GlobalBusMutex::Smbus, GlobalBusMutex::Pci],
                BUS_MUTEX_TIMEOUT_MS,
                |m| format!("{unique}.{m:?}"),
            )
            .err(),
            Some(BusLockError::InvalidLockOrder)
        );

        // Spawn a thread that locks a Win32 mutex and exits WITHOUT releasing it -> OS raises WAIT_ABANDONED.
        let crash_name = format!("{unique}.EC");
        let t = std::thread::spawn({
            let name = crash_name.clone();
            move || {
                use crate::peer::wide;
                use windows_sys::Win32::{
                    Foundation::WAIT_OBJECT_0,
                    System::Threading::{CreateMutexW, WaitForSingleObject},
                };
                let w = wide(&name);
                let h = unsafe { CreateMutexW(std::ptr::null(), 0, w.as_ptr()) };
                assert!(!h.is_null());
                let r = unsafe { WaitForSingleObject(h, 500) };
                assert_eq!(r, WAIT_OBJECT_0);
                // Intentionally omit CloseHandle/ReleaseMutex and exit thread to simulate crashed monitor!
                let _ = h;
            }
        });
        t.join().unwrap();

        let (guard, abandoned) =
            win32::acquire_named_mutex(&crash_name, GlobalBusMutex::Ec, BUS_MUTEX_TIMEOUT_MS)
                .expect("WAIT_ABANDONED must be safely taken over");
        assert!(abandoned, "expected WAIT_ABANDONED takeover flag");
        drop(guard);

        // Subsequent acquisition after clean drop is no longer abandoned.
        let (_guard2, abandoned2) =
            win32::acquire_named_mutex(&crash_name, GlobalBusMutex::Ec, BUS_MUTEX_TIMEOUT_MS)
                .expect("subsequent acquire clean");
        assert!(!abandoned2);
    }
}
