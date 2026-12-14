//! CN TUTK master discovery. The resolver only sees a fixed public service name.
//! No device, account, camera address or session data enters the resolver/cache.
use super::*;
use std::sync::{Condvar, Mutex, OnceLock};

const PORT: u16 = 10240;
// cn-c-master-xiaomi.kalay.net.cn CNAME cn-c-master-tutk.kalay.net.cn.
// Independently checked via two DNS resolvers on 2026-12-13. Do not reuse
// the SDK's older static master list when local DNS returns a proxy fake IP.
const SNAPSHOT: [Ipv4Addr; 2] = [
    Ipv4Addr::new(114, 67, 75, 42),
    Ipv4Addr::new(47, 107, 189, 8),
];

#[derive(Clone)]
pub(super) struct Masters {
    pub(super) nodes: Vec<SocketAddr>,
    pub(super) source: &'static str,
}

fn snapshot(source: &'static str) -> Masters {
    Masters {
        nodes: SNAPSHOT.map(|ip| SocketAddr::from((ip, PORT))).to_vec(),
        source,
    }
}

#[cfg(not(test))]
fn lookup() -> io::Result<Vec<SocketAddr>> {
    use std::net::ToSocketAddrs;
    // Absolute name: never use a corporate DNS search suffix.
    ("cn-c-master-xiaomi.kalay.net.cn.", PORT)
        .to_socket_addrs()
        .map(|addresses| addresses.take(32).collect())
}

#[cfg(test)]
fn lookup() -> io::Result<Vec<SocketAddr>> {
    // No system DNS in test builds.
    Err(io::ErrorKind::NotConnected.into())
}

fn checked(result: io::Result<Vec<SocketAddr>>) -> Masters {
    let Ok(addresses) = result else {
        return snapshot("dnsError");
    };
    let mut nodes = Vec::new();
    for address in addresses {
        let SocketAddr::V4(addr) = address else {
            continue;
        };
        if addr.port() == PORT && public_peer(*addr.ip()) && !nodes.contains(&address) {
            nodes.push(address);
            if nodes.len() == MAX_CANDIDATES {
                break;
            }
        }
    }
    if nodes.is_empty() {
        snapshot("dnsFiltered")
    } else {
        Masters {
            nodes,
            source: "dns",
        }
    }
}

#[derive(Default)]
struct Cache {
    pending: bool,
    entry: Option<(Instant, Masters)>,
}

type Resolver = (Mutex<Cache>, Condvar);

pub(super) fn resolve(stop: &AtomicBool) -> Result<Masters> {
    static RESOLVER: OnceLock<Resolver> = OnceLock::new();
    resolve_with(
        RESOLVER.get_or_init(Default::default),
        stop,
        Duration::from_millis(700),
        lookup,
    )
}

// getaddrinfo can block for many seconds. Coalesce concurrent monitor opens
// into one outstanding lookup, even after the individual waiters time out.
fn resolve_with(
    resolver: &'static Resolver,
    stop: &AtomicBool,
    budget: Duration,
    lookup: impl FnOnce() -> io::Result<Vec<SocketAddr>> + Send + 'static,
) -> Result<Masters> {
    let (lock, notify) = resolver;
    let deadline = Instant::now() + budget;
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    if stop.load(Ordering::Acquire) {
        return Err(AppError::stale());
    }
    if let Some((until, masters)) = &state.entry {
        if *until > Instant::now() {
            return Ok(masters.clone());
        }
    }
    if !state.pending {
        state.pending = true;
        state.entry = None;
        let started = std::thread::Builder::new()
            .name("camera-directory".into())
            .spawn(move || {
                let masters = checked(lookup());
                let ttl = if masters.source == "dns" { 60 } else { 10 };
                let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                state.entry = Some((Instant::now() + Duration::from_secs(ttl), masters));
                state.pending = false;
                notify.notify_all();
            });
        if started.is_err() {
            state.pending = false;
            return Ok(snapshot("dnsError"));
        }
    }
    loop {
        if stop.load(Ordering::Acquire) {
            return Err(AppError::stale());
        }
        if let Some((_, masters)) = &state.entry {
            return Ok(masters.clone());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(snapshot("dnsTimeout"));
        }
        state = notify
            .wait_timeout(state, remaining.min(Duration::from_millis(40)))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_host_dns_is_bounded_and_never_routes_to_local_or_proxy_ranges() {
        let bad = [
            "[::1]:10240",
            "192.168.0.6:10240",
            "127.0.0.1:10240",
            "198.18.42.5:10240",
            "100.64.0.1:10240",
            "8.8.8.8:53",
        ];
        let bad: Vec<SocketAddr> = bad.map(|s| s.parse().unwrap()).to_vec();
        assert_eq!(checked(Ok(bad.clone())).source, "dnsFiltered");
        let mut addresses = bad;
        for n in [1, 1, 2, 3, 4] {
            addresses.push((Ipv4Addr::new(8, 8, 4, n), PORT).into());
        }
        let fresh = checked(Ok(addresses));
        assert_eq!(fresh.source, "dns");
        assert_eq!(fresh.nodes.len(), 3);
        assert!(fresh.nodes.iter().all(|a| a.port() == PORT));
        assert_ne!(fresh.nodes[0], fresh.nodes[1]);
        assert_eq!(checked(lookup()).source, "dnsError");
    }

    #[test]
    fn late_dns_is_shared_and_no_canceled_waiter_sends_anything() {
        let stop = AtomicBool::new(false);
        let resolver: &'static Resolver = Box::leak(Box::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let slow = resolve_with(resolver, &stop, Duration::from_millis(25), move || {
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
            Ok(vec![(Ipv4Addr::new(8, 8, 8, 8), PORT).into()])
        })
        .unwrap();
        assert_eq!(slow.source, "dnsTimeout");
        assert_eq!(slow.nodes.len(), 2);
        stop.store(true, Ordering::Release);
        assert!(resolve_with(resolver, &stop, Duration::from_secs(1), lookup).is_err());
        stop.store(false, Ordering::Release);
        tx.send(()).unwrap();
        for _ in 0..2 {
            let fresh = resolve_with(resolver, &stop, Duration::from_secs(1), lookup).unwrap();
            assert_eq!(fresh.source, "dns");
        }
    }
}
