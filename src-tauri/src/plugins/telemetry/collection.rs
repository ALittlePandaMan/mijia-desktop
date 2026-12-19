use super::*;
use std::{
    collections::BTreeSet,
    sync::{Arc, Condvar, LazyLock, Mutex},
};
use tokio::sync::watch;

const FRESH_MS: i64 = 3000;
const FIRST_SERVICE_SAMPLE: Duration = Duration::from_secs(15);
const FIRST_USER_SAMPLE: Duration = Duration::from_secs(2);

#[derive(Default)]
struct State {
    recent: BTreeMap<Metric, Instant>,
    leases: BTreeMap<u64, Demand>,
    readings: Readings,
    power_epoch: u64,
    round: u64,
    attempt: Option<Attempt>,
}

struct Demand {
    metrics: BTreeSet<Metric>,
    cancel: CancellationToken,
}

struct Attempt {
    metrics: BTreeSet<Metric>,
    service_running: bool,
    complete: bool,
}

impl State {
    fn requested(&mut self, now: Instant) -> BTreeSet<Metric> {
        self.recent
            .retain(|_, request| now.saturating_duration_since(*request) < IDLE);
        self.leases
            .retain(|_, demand| !demand.cancel.is_cancelled());
        self.recent
            .keys()
            .copied()
            .chain(
                self.leases
                    .values()
                    .flat_map(|demand| demand.metrics.iter().copied()),
            )
            .collect()
    }

    fn enter_epoch(&mut self, epoch: u64) -> bool {
        if epoch == self.power_epoch {
            return false;
        }
        self.power_epoch = epoch;
        self.recent.clear();
        self.leases.clear();
        self.readings.clear();
        self.attempt = None;
        true
    }

    fn read(&self, metrics: impl Iterator<Item = Metric>, now: i64, since: i64) -> Readings {
        metrics
            .filter_map(|metric| {
                let sample = self.readings.get(&metric)?;
                (sample.sampled_at >= since
                    && (0..=FRESH_MS).contains(&now.checked_sub(sample.sampled_at)?))
                .then(|| (metric, sample.clone()))
            })
            .collect()
    }
}

struct Worker {
    state: Mutex<State>,
    wake: Condvar,
    changed: watch::Sender<()>,
    next_lease: std::sync::atomic::AtomicU64,
}

impl Worker {
    fn new() -> Self {
        Self {
            state: Mutex::default(),
            wake: Condvar::new(),
            changed: watch::channel(()).0,
            next_lease: 0.into(),
        }
    }
}

static WORKER: LazyLock<Option<Arc<Worker>>> = LazyLock::new(|| {
    let worker = Arc::new(Worker::new());
    let thread = Arc::clone(&worker);
    std::thread::Builder::new()
        .name("hardware-telemetry".into())
        .spawn(move || thread.run())
        .ok()?;
    Some(worker)
});

pub(super) fn snapshot(metrics: &[Metric]) -> Readings {
    let Some(worker) = WORKER.as_ref().filter(|_| !metrics.is_empty()) else {
        return Readings::new();
    };
    let Ok(mut state) = worker.state.lock() else {
        return Readings::new();
    };
    let power = super::super::automation::power_state();
    if power.suspended {
        return Readings::new();
    }
    state.enter_epoch(power.epoch);
    let now = Instant::now();
    state
        .recent
        .extend(metrics.iter().map(|&metric| (metric, now)));
    worker.wake.notify_one();
    state.read(
        metrics.iter().copied(),
        chrono::Utc::now().timestamp_millis(),
        power.since,
    )
}

pub(in crate::plugins) struct Lease {
    worker: Option<Arc<Worker>>,
    metrics: BTreeSet<Metric>,
    id: u64,
    epoch: u64,
    start_round: u64,
}

impl Lease {
    pub(in crate::plugins) fn new(metrics: &[Metric], cancel: &CancellationToken) -> Self {
        let power = super::super::automation::power_state();
        let mut lease = Self {
            worker: None,
            metrics: metrics.iter().copied().collect(),
            id: 0,
            epoch: power.epoch,
            start_round: 0,
        };
        if cancel.is_cancelled() || power.suspended || lease.metrics.is_empty() {
            return lease;
        }
        let Some(worker) = WORKER.as_ref() else {
            return lease;
        };
        let Ok(mut state) = worker.state.lock() else {
            return lease;
        };
        if super::super::automation::power_state() != power {
            return lease;
        }
        state.enter_epoch(power.epoch);
        lease.id = worker
            .next_lease
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        lease.start_round = state.round;
        lease.worker = Some(worker.clone());
        state.leases.insert(
            lease.id,
            Demand {
                metrics: lease.metrics.clone(),
                cancel: cancel.clone(),
            },
        );
        worker.wake.notify_one();
        lease
    }

    pub(in crate::plugins) fn snapshot(&self) -> Readings {
        let Some(worker) = &self.worker else {
            return Readings::new();
        };
        let Ok(state) = worker.state.lock() else {
            return Readings::new();
        };
        let power = super::super::automation::power_state();
        if power.suspended || power.epoch != self.epoch || state.power_epoch != self.epoch {
            return Readings::new();
        }
        state.read(
            self.metrics.iter().copied(),
            chrono::Utc::now().timestamp_millis(),
            power.since,
        )
    }

    pub(in crate::plugins) async fn wait_for_first(&self, cancel: &CancellationToken) {
        let Some(worker) = &self.worker else {
            return;
        };
        let mut changes = worker.changed.subscribe();
        let start = tokio::time::Instant::now();
        let mut deadline = start + FIRST_SERVICE_SAMPLE;
        loop {
            changes.borrow_and_update();
            let power = super::super::automation::power_state();
            if power.suspended || power.epoch != self.epoch || !self.snapshot().is_empty() {
                return;
            }
            {
                let Ok(state) = worker.state.lock() else {
                    return;
                };
                if state.round != self.start_round
                    && state.power_epoch == self.epoch
                    && state.attempt.as_ref().is_some_and(|attempt| {
                        first_user_sample(&self.metrics, attempt, &mut deadline, start)
                    })
                {
                    return;
                }
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep_until(deadline) => return,
                _ = changes.changed() => {},
            }
        }
    }
}

fn first_user_sample(
    metrics: &BTreeSet<Metric>,
    attempt: &Attempt,
    deadline: &mut tokio::time::Instant,
    start: tokio::time::Instant,
) -> bool {
    if attempt.service_running || !metrics.is_subset(&attempt.metrics) {
        return false;
    }
    *deadline = (*deadline).min(start + FIRST_USER_SAMPLE);
    attempt.complete
}

impl Drop for Lease {
    fn drop(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        let Ok(mut state) = worker.state.lock() else {
            return;
        };
        state.leases.remove(&self.id);
        worker.wake.notify_one();
    }
}

impl Worker {
    fn run(&self) {
        let mut native_cache = Cache::default();
        let mut native_epoch = None;
        let mut next_sample = Instant::now();
        loop {
            let power = super::super::automation::power_state();
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if super::super::automation::power_state() != power {
                continue;
            }
            state.enter_epoch(power.epoch);
            if native_epoch != Some(power.epoch) {
                native_epoch = Some(power.epoch);
                native_cache = Cache::default();
                next_sample = Instant::now();
            }
            let now = Instant::now();
            let metrics = state.requested(now);
            if power.suspended || metrics.is_empty() {
                if self.wake.wait(state).is_err() {
                    return;
                }
                continue;
            }
            if now < next_sample {
                if self.wake.wait_timeout(state, next_sample - now).is_err() {
                    return;
                }
                continue;
            }
            drop(state);
            next_sample = now + SAMPLE_INTERVAL;
            #[cfg(windows)]
            let (service_running, mut primary) = pipe::read();
            #[cfg(windows)]
            primary.retain(|_, (_, _, sampled_at)| *sampled_at >= power.since);
            #[cfg(windows)]
            {
                let Ok(mut state) = self.state.lock() else {
                    return;
                };
                if super::super::automation::power_state() != power {
                    continue;
                }
                state.round = state.round.wrapping_add(1);
                state.attempt = Some(Attempt {
                    metrics: metrics.clone(),
                    service_running,
                    complete: false,
                });
                // Publish verified service readings before running any slower fallback queries.
                for (&metric, &(value, source, sampled_at)) in &primary {
                    if metrics.contains(&metric) {
                        state.readings.insert(
                            metric,
                            Sample {
                                value,
                                source,
                                sampled_at,
                                unit: metric.unit(),
                            },
                        );
                    }
                }
                self.changed.send_replace(());
            }
            #[cfg(windows)]
            let readings = collect(&metrics, &mut native_cache, primary);
            #[cfg(target_os = "macos")]
            let readings = macos::collect(&metrics, &mut native_cache);
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if super::super::automation::power_state() != power {
                continue;
            }
            #[cfg(target_os = "macos")]
            {
                state.round = state.round.wrapping_add(1);
                state.attempt = Some(Attempt {
                    metrics: metrics.clone(),
                    service_running: false,
                    complete: true,
                });
            }
            for metric in &metrics {
                state.readings.remove(metric);
            }
            state.readings.extend(readings);
            if let Some(attempt) = &mut state.attempt {
                attempt.complete = true;
            }
            self.changed.send_replace(());
        }
    }
}

#[cfg(windows)]
fn collect(metrics: &BTreeSet<Metric>, cache: &mut Cache, mut primary: pipe::Readings) -> Readings {
    use Metric::*;
    let mut shared = if metrics.iter().any(|metric| !primary.contains_key(metric)) {
        aida::read()
    } else {
        BTreeMap::new()
    };
    let missing = |metric: Metric| !primary.contains_key(&metric) && !shared.contains_key(&metric);
    let gpu_metrics = [
        GpuTemperature,
        GpuUtilization,
        GpuPower,
        GpuFanSpeed,
        GpuFrequency,
        GpuFanRpm,
    ];
    let gpu_mask = gpu_metrics.map(|metric| missing(metric) && metrics.contains(&metric));
    let mut gpu: BTreeMap<_, _> = if gpu_mask.iter().any(|enabled| *enabled) {
        gpu_metrics
            .into_iter()
            .zip(platform_gpu(gpu_mask))
            .collect()
    } else {
        BTreeMap::new()
    };
    metrics
        .iter()
        .filter_map(|&metric| {
            let (value, source, sampled_at) = if let Some(sample) = primary.remove(&metric) {
                sample
            } else {
                let platform = if let Some(value) = shared.remove(&metric) {
                    Some((value, "aida64"))
                } else {
                    match metric {
                        CpuTemperature | CpuUtilization | MemoryUtilization => {
                            platform_cpu(metric, cache)
                        }
                        CpuPower | CpuFrequency => {
                            native::processor_counter(metric).map(|value| (value, "windowsPdh"))
                        }
                        DiskTemperature => inventory::disk_temperature()
                            .map(|value| (value, "windowsStorageTemperature")),
                        _ => gpu.remove(&metric).flatten(),
                    }
                }?;
                (
                    platform.0,
                    platform.1,
                    chrono::Utc::now().timestamp_millis(),
                )
            };
            metric.accepts(value).then_some((
                metric,
                Sample {
                    value,
                    source,
                    sampled_at,
                    unit: metric.unit(),
                },
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Metric::{CpuTemperature, GpuTemperature};

    #[test]
    fn long_period_leases_keep_sampling_after_recent_requests_expire() {
        let start = Instant::now();
        for period in [500, 5000, 5001, 10000, 60000] {
            let cancel = CancellationToken::new();
            let mut state = State::default();
            state.leases.insert(
                0,
                Demand {
                    metrics: BTreeSet::from([CpuTemperature]),
                    cancel: cancel.clone(),
                },
            );
            state.recent.insert(GpuTemperature, start);
            let ticks = (0..=3).map(|cycle| cycle * period);
            let timeline: BTreeSet<_> = (0..=(3 * period).max(10000))
                .step_by(1000)
                .chain(ticks)
                .collect();
            let mut service_contact = None;
            let mut service_starts = 0;
            for elapsed in timeline {
                let wanted = state.requested(start + Duration::from_millis(elapsed));
                if elapsed % 1000 == 0 && wanted.contains(&CpuTemperature) {
                    if service_contact.is_none_or(|last| elapsed - last > 5000) {
                        service_starts += 1;
                    }
                    service_contact = Some(elapsed);
                    state.readings.insert(
                        CpuTemperature,
                        Sample {
                            value: 70,
                            source: "mock",
                            unit: "°C",
                            sampled_at: elapsed as i64,
                        },
                    );
                }
                if elapsed % period == 0 {
                    let sampled = state.read([CpuTemperature].into_iter(), elapsed as i64, 0);
                    assert_eq!(
                        sampled.get(&CpuTemperature).map(|sample| sample.value),
                        Some(70),
                        "{period} ms tick at {elapsed} ms"
                    );
                }
                assert_eq!(wanted.contains(&GpuTemperature), elapsed < 5000);
            }
            assert_eq!(service_starts, 1);
            cancel.cancel();
            assert!(state.requested(start + Duration::from_secs(181)).is_empty());
        }
    }

    #[test]
    fn renewing_one_task_does_not_prolong_or_cancel_another_task() {
        let mut state = State::default();
        let first = CancellationToken::new();
        let second = CancellationToken::new();
        state.leases.insert(
            0,
            Demand {
                metrics: BTreeSet::from([CpuTemperature, GpuTemperature]),
                cancel: first.clone(),
            },
        );
        state.leases.insert(
            1,
            Demand {
                metrics: BTreeSet::from([GpuTemperature]),
                cancel: second,
            },
        );
        let now = Instant::now();
        assert_eq!(
            state.requested(now),
            BTreeSet::from([CpuTemperature, GpuTemperature])
        );
        first.cancel();
        assert_eq!(state.requested(now), BTreeSet::from([GpuTemperature]));
        assert!(state.enter_epoch(1));
        assert!(state.requested(now).is_empty());
    }

    #[test]
    fn sample_freshness_requires_both_a_current_epoch_and_recent_timestamp() {
        let mut state = State::default();
        state.readings.insert(
            CpuTemperature,
            Sample {
                value: 70,
                unit: "°C",
                source: "mock",
                sampled_at: 4000,
            },
        );
        assert_eq!(
            state.read([CpuTemperature].into_iter(), 7000, 4000).len(),
            1
        );
        assert!(state
            .read([CpuTemperature].into_iter(), 7001, 4000)
            .is_empty());
        assert!(state
            .read([CpuTemperature].into_iter(), 5000, 4001)
            .is_empty());
        assert!(state.enter_epoch(1));
        assert!(state.read([CpuTemperature].into_iter(), 5000, 0).is_empty());
    }

    #[tokio::test]
    async fn first_user_sample_releases_wait_with_partial_or_missing_values() {
        let epoch = super::super::super::automation::power_state().epoch;
        for available in [false, true] {
            let worker = Arc::new(Worker::new());
            let metrics = BTreeSet::from([CpuTemperature, GpuTemperature]);
            let lease = Lease {
                worker: Some(worker.clone()),
                metrics: metrics.clone(),
                id: 0,
                epoch,
                start_round: 0,
            };
            let publish = async {
                tokio::task::yield_now().await;
                let mut state = worker.state.lock().unwrap();
                state.power_epoch = epoch;
                state.round = 1;
                state.attempt = Some(Attempt {
                    metrics,
                    service_running: false,
                    complete: true,
                });
                if available {
                    state.readings.insert(
                        GpuTemperature,
                        Sample {
                            value: 63,
                            unit: "°C",
                            source: "mock",
                            sampled_at: chrono::Utc::now().timestamp_millis(),
                        },
                    );
                }
                worker.changed.send_replace(());
            };
            let cancel = CancellationToken::new();
            tokio::time::timeout(Duration::from_secs(1), async {
                tokio::join!(lease.wait_for_first(&cancel), publish);
            })
            .await
            .unwrap();
            let readings = lease.snapshot();
            assert_eq!(
                readings.get(&GpuTemperature).map(|sample| sample.value),
                available.then_some(63)
            );
            assert!(!readings.contains_key(&CpuTemperature));
        }
    }

    #[tokio::test]
    async fn service_wait_ends_on_sample_or_cancellation() {
        let epoch = super::super::super::automation::power_state().epoch;
        let worker = Arc::new(Worker::new());
        let lease = Lease {
            worker: Some(worker.clone()),
            metrics: BTreeSet::from([CpuTemperature]),
            id: 0,
            epoch,
            start_round: 0,
        };
        let cancel = CancellationToken::new();
        {
            let mut state = worker.state.lock().unwrap();
            state.power_epoch = epoch;
            state.round = 1;
            state.attempt = Some(Attempt {
                metrics: lease.metrics.clone(),
                service_running: true,
                complete: false,
            });
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(10), lease.wait_for_first(&cancel))
                .await
                .is_err()
        );
        worker.state.lock().unwrap().readings.insert(
            CpuTemperature,
            Sample {
                value: 72,
                unit: "°C",
                source: "mock",
                sampled_at: chrono::Utc::now().timestamp_millis(),
            },
        );
        tokio::time::timeout(Duration::from_secs(1), lease.wait_for_first(&cancel))
            .await
            .unwrap();
        worker.state.lock().unwrap().readings.clear();
        cancel.cancel();
        tokio::time::timeout(Duration::from_secs(1), lease.wait_for_first(&cancel))
            .await
            .unwrap();
    }
}
