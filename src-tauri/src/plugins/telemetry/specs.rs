use super::*;
use std::sync::{LazyLock, Mutex};
use tokio::sync::watch;

const TTL: Duration = Duration::from_secs(300);
const DETAIL_WAIT: Duration = Duration::from_millis(800);

struct Inventory {
    epoch: u64,
    at: Instant,
    values: BTreeMap<HostInfo, String>,
}

#[derive(Default)]
struct State {
    cached: Option<Inventory>,
    started: Option<Instant>,
}

enum Lookup {
    Ready(Option<String>),
    Loading(Instant),
}

static STATE: Mutex<State> = Mutex::new(State {
    cached: None,
    started: None,
});
static CHANGED: LazyLock<watch::Sender<()>> = LazyLock::new(|| watch::channel(()).0);

impl State {
    fn cached(&self, info: HostInfo, epoch: u64, now: Instant) -> Option<Lookup> {
        self.cached
            .as_ref()
            .filter(|cache| cache.epoch == epoch && now - cache.at < TTL)
            .map(|cache| Lookup::Ready(cache.values.get(&info).cloned()))
    }
}

fn request(info: HostInfo) -> Lookup {
    let Ok(mut state) = STATE.lock() else {
        return Lookup::Ready(None);
    };
    let power = super::super::automation::power_state();
    if power.suspended {
        return Lookup::Ready(None);
    }
    let now = Instant::now();
    if let Some(lookup) = state.cached(info, power.epoch, now) {
        return lookup;
    }
    if let Some(start) = state.started {
        return Lookup::Loading(start + DETAIL_WAIT);
    }
    state.started = Some(now);
    if std::thread::Builder::new()
        .name("hardware-inventory".into())
        .spawn(move || {
            let values = inventory::read();
            if let Ok(mut state) = STATE.lock() {
                state.started = None;
                if super::super::automation::power_state() == power {
                    state.cached = Some(Inventory {
                        epoch: power.epoch,
                        at: Instant::now(),
                        values,
                    });
                }
                CHANGED.send_replace(());
            }
        })
        .is_err()
    {
        state.started = None;
        return Lookup::Ready(None);
    }
    Lookup::Loading(now + DETAIL_WAIT)
}

pub(super) fn get(info: HostInfo) -> Option<String> {
    match request(info) {
        Lookup::Ready(value) => value,
        Lookup::Loading(_) => None,
    }
}

pub(super) async fn wait(info: HostInfo, cancel: &CancellationToken) -> Option<String> {
    let mut changed = CHANGED.subscribe();
    let power = super::super::automation::power_state();
    let mut deadline = Instant::now() + DETAIL_WAIT;
    loop {
        changed.borrow_and_update();
        if cancel.is_cancelled() || super::super::automation::power_state() != power {
            return None;
        }
        match request(info) {
            Lookup::Ready(value) => return value,
            Lookup::Loading(until) => deadline = deadline.min(until),
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return None,
            _ = tokio::time::sleep_until(deadline.into()) => return None,
            _ = changed.changed() => {},
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_inventory_distinguishes_missing_fields_from_an_unready_cache() {
        let now = Instant::now();
        let mut state = State::default();
        assert!(state.cached(HostInfo::BatterySummary, 0, now).is_none());
        state.cached = Some(Inventory {
            epoch: 0,
            at: now,
            values: BTreeMap::from([(HostInfo::CpuName, "Example CPU".into())]),
        });
        assert!(matches!(
            state.cached(HostInfo::BatterySummary, 0, now),
            Some(Lookup::Ready(None))
        ));
        assert!(matches!(
            state.cached(HostInfo::CpuName, 0, now),
            Some(Lookup::Ready(Some(_)))
        ));
        assert!(state.cached(HostInfo::CpuName, 1, now).is_none());
        assert!(state.cached(HostInfo::CpuName, 0, now + TTL).is_none());
    }
}
