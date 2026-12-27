use super::{
    baseline,
    coordinator::Shared,
    delivery::Outbox,
    directory::{self, Binding, Directory},
    mqtt::{Fault, NotificationTransport},
    rules::Engine,
    settings::*,
};
#[cfg(windows)]
use super::{coordinator, delivery, mqtt::Mqtt, native};
#[cfg(windows)]
use crate::auth::CredentialStore;
use crate::{
    cloud::Cloud,
    error::{AppError, Result},
};
use std::{
    collections::{HashMap, HashSet},
    sync::{atomic::Ordering, Arc},
    time::Duration,
};
use tokio::sync::mpsc;
#[cfg(windows)]
use tokio::time::sleep;
use tokio::time::Instant;
fn now() -> u64 {
    chrono::Utc::now().timestamp_millis() as u64
}
#[cfg(windows)]
pub fn allowed(f: &File, attached: bool) -> bool {
    f.owned() && f.current().is_some_and(|p| attached || p.background)
}
#[cfg(windows)]
pub fn boot(attached: bool) -> Result<()> {
    let _exclusive = coordinator::exclusive("worker").map_err(crate::app_settings::storage)?;
    let f = File::load()?;
    if !allowed(&f, attached) {
        return Ok(());
    }
    let _apartment = native::Apartment::enter().map_err(crate::app_settings::storage)?;
    if !attached {
        // Standalone startup may precede the first GUI launch after an update.
        let _ = native::refresh_icon();
    }
    let _ = rustls::crypto::ring::default_provider().install_default();
    let shared = Arc::new(Shared::new(&f));
    native::window(shared.cancel.clone()).map_err(crate::app_settings::storage)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(crate::app_settings::storage)?;
    rt.block_on(async {
        let mut socket = Mqtt::default();
        let (mut outbox, receiver) = Outbox::new();
        let (tx, mut routes) = mpsc::channel(1);
        tokio::select! {
            _ = shared.cancel.cancelled() => {},
            _ = coordinator::serve(shared.clone(),tx) => {},
            _ = delivery::deliver(shared.clone(), receiver, native::Windows, File::load) => {}
            _ = Box::pin(supervise(&shared, attached, &mut socket, &mut routes, &mut outbox)) => {}
        }
        shared.cancel.cancel();
        socket.close().await;
        native::visible(false);
    });
    rt.shutdown_timeout(Duration::from_secs(1));
    Ok(())
}

#[cfg(windows)]
async fn supervise(
    shared: &Shared,
    attached: bool,
    socket: &mut Mqtt,
    routes: &mut mpsc::Receiver<tokio::net::windows::named_pipe::NamedPipeServer>,
    outbox: &mut Outbox,
) {
    let until = Instant::now() + Duration::from_secs(if attached { 6 } else { 2 });
    while !shared.attached.load(Ordering::Acquire) && Instant::now() < until {
        sleep(Duration::from_millis(75)).await
    }
    if !shared.attached.load(Ordering::Acquire) {
        if !shared.background.load(Ordering::Acquire) {
            return;
        }
        shared.sync_tray()
    }
    loop {
        let Ok(file) = File::load() else { return };
        if !allowed(&file, shared.attached.load(Ordering::Acquire)) || file.active != shared.scope {
            return;
        }
        shared
            .background
            .store(file.current().unwrap().background, Ordering::Release);
        shared.lifetimes.lock().unwrap().update(&file);
        shared.revision.store(file.revision, Ordering::Release);
        shared.state("connecting");
        let session = async {
            let Some(c) = CredentialStore::production()?
                .load()?
                .filter(|c| scope(c) == file.active)
            else {
                shared.cancel.cancel();
                return Err(AppError::stale());
            };
            crate::network::reload_worker_route()?;
            let mut cloud = Cloud::new(c)?;
            {
                let mut b = shared.backoff.lock().unwrap();
                if let Some(g) = b.as_ref() {
                    cloud.backoff = g.clone()
                } else {
                    *b = Some(cloud.backoff.clone())
                }
            }
            Box::pin(run(
                shared,
                Arc::new(cloud),
                file.current().unwrap(),
                socket,
                outbox,
            ))
            .await
        };
        let (rejected, mut route) = tokio::select! {
            biased;
            Some(pipe) = routes.recv() => (false, Some(pipe)),
            _ = shared.reload.notified() => (false, None),
            _ = Box::pin(session) => (true, None),
        };
        socket.close().await;
        *shared.directory.lock().unwrap() = None;
        if rejected {
            shared.state("offline");
            tokio::select! {
                _ = shared.reload.notified() => {},
                _ = shared.changes.notified() => {}
                pipe = routes.recv() => route = pipe,
            }
        }
        if let Some(pipe) = route {
            shared.state("connecting");
            // Even on an interrupted handshake the next iteration reloads
            // from disk before creating any HTTP or MQTT transport.
            let _ = coordinator::route_barrier(pipe).await;
        }
    }
}

pub(super) fn activate(
    active: &mut HashMap<String, (Binding, u64)>,
    bindings: &[Binding],
    enabled_at: u64,
) -> HashSet<String> {
    // A new rule on a long-lived socket must not inherit its connection time.
    // Keep the cutoff only for an unchanged, continuously authorized selection.
    let mut added = HashSet::new();
    *active = bindings
        .iter()
        .map(|b| {
            let key = b.key();
            let since = active
                .get(&key)
                .filter(|(old, _)| old.selection == b.selection && old.signal == b.signal)
                .map_or_else(
                    || {
                        added.insert(key.clone());
                        enabled_at
                    },
                    |(_, t)| *t,
                );
            (key, (b.clone(), since))
        })
        .collect();
    added
}

pub(super) async fn run<T: NotificationTransport>(
    shared: &Shared,
    cloud: Arc<Cloud>,
    p: &Preferences,
    io: &mut T,
    outbox: &mut Outbox,
) -> Result<()> {
    let session = shared.cancel.child_token();
    let _cancel = session.clone().drop_guard();
    let mut p = p.clone();
    let mut engine = Engine::default();
    let mut active = HashMap::<String, (Binding, u64)>::new();
    let (mut tx, mut rx) = mpsc::channel::<Directory>(3);
    let mut refresh = Instant::now();
    let mut retry = refresh;
    let mut connected = false;
    let mut failed = 0u32;
    let mut incomplete = false;
    let mut idle = false;
    let mut job: Option<DirectoryJob> = None;
    loop {
        // Directory changes may cancel reads, never a heartbeat write.
        if connected && io.heartbeat().await.is_err() {
            io.close().await;
            connected = false;
            shared.state("offline");
            retry = backoff(&mut failed);
        }
        tokio::select! {
            _ = shared.changes.notified() => {
                let file = File::load()?;
                if !file.owned() || file.active != shared.scope {
                    return Err(AppError::stale());
                }
                p = file.current().ok_or_else(AppError::stale)?.clone();
                shared.lifetimes.lock().unwrap().update(&file);
                shared.revision.store(file.revision, Ordering::Release);
                // Replace the receiver too. Late results of the previous selection cannot
                // overwrite permissions or re-add a removed subscription.
                job = None;
                idle = false;
                (tx, rx) = mpsc::channel(3);
                let cached = shared.directory.lock().unwrap().clone().unwrap_or_default();
                if p.rules.iter().any(|r| cached.find(r).is_none()) {
                    refresh = Instant::now()
                }
                let _ = tx.try_send(cached);
            }
            _ = sleep_until(refresh), if !idle && job.is_none() => {
                let (c, progress, rules) = (cloud.clone(), tx.clone(), p.clone());
                let partial = active.is_empty().then(|| progress.clone());
                let handle = tokio::spawn(Box::pin(async move {
                    let r = directory::read(c, directory::Filter::Subscribed(&rules), partial).await;
                    if let Ok(d) = &r {
                        let _ = progress.send(d.clone()).await;
                    }
                    r
                }));
                job = Some(DirectoryJob(handle));
            }
            result = async { (&mut job.as_mut().unwrap().0).await }, if job.is_some() => {
                job = None;
                match result.map_err(|_| AppError::stale())? {
                    Ok(d) => {
                        refresh = Instant::now() + Duration::from_secs(if d.incomplete { 60 } else { 300 });
                    }
                    Err(e) => {
                        shared.state("offline");
                        *shared.directory.lock().unwrap() = None;
                        active.clear();
                        engine = Engine::default();
                        io.close().await;
                        connected = false;
                        while rx.try_recv().is_ok() {}
                        if matches!(
                            e.kind.as_str(),
                            "authExpired" | "clientWithdrawn" | "permissionDenied"
                        ) {
                            return Err(e);
                        }
                        refresh =
                            Instant::now() + Duration::from_secs(e.retry_after_seconds.unwrap_or(60).max(1));
                    }
                }
            }
            Some(d) = rx.recv() => {
                let bindings = d.bindings(&p);
                incomplete = d.incomplete || p.rules.iter().any(|r| d.find(r).is_none());
                // Retired selections are resolved but have no subscription. A missing
                // device or partial directory must still be eligible for a retry.
                idle = bindings.is_empty() && !incomplete;
                let start = now();
                let added = activate(&mut active,&bindings,start);
                engine.retain(|k| active.contains_key(k) && !added.contains(k));
                *shared.directory.lock().unwrap() = Some(d);
                if active.is_empty() {
                    io.close().await;
                    connected = false;
                    shared.state(if idle { "disabled" } else { "offline" })
                } else if connected {
                    match io.change(&bindings).await {
                        Ok(()) => {
                            shared.state(io.status(incomplete));
                            if !added.is_empty() {
                                Box::pin(baseline::seed(&mut engine, &cloud, added.iter().map(|k| &active[k].0), start)).await;
                            }
                        }
                        Err(reason) => {
                            io.close().await;
                            connected = false;
                            shared.state("offline");
                            if reason == Fault::Denied {
                                return Err(AppError::stale());
                            }
                            retry = backoff(&mut failed);
                        }
                    }
                }
            }
            _ = sleep_until(retry), if !connected && !active.is_empty() => {
                shared.state("connecting");
                let start = now();
                for (_,time) in active.values_mut() {
                    *time = start;
                }
                engine.reconnect();
                let bindings = active.values().map(|(b,_)|b.clone()).collect::<Vec<_>>();
                let res = async {
                    io.open(&cloud.credentials).await?;
                    io.change(&bindings).await
                }
                .await;
                if let Err(reason) = res {
                    io.close().await;
                    shared.state("offline");
                    if reason == Fault::Denied {
                        return Err(AppError::stale());
                    }
                    retry = backoff(&mut failed);
                } else {
                    connected = true;
                    Box::pin(baseline::seed(&mut engine, &cloud, bindings.iter(), start)).await;
                }
            }
            got = io.next(), if connected => {
                match got {
                    Ok(messages) => {
                        if io.ready() {
                            failed = 0;
                            shared.state(io.status(incomplete))
                        }
                        for (key, msg) in messages {
                            let Some((b,start)) = active.get(&key) else { continue };
                            if let Some(message) =
                                engine.check(key, &b.signal, &b.selection, &msg, now(), *start)
                            {
                                outbox.enqueue(shared, &session, b, message, p.private);
                            }
                        }
                    }
                    Err(reason) => {
                        io.close().await;
                        connected = false;
                        shared.state("offline");
                        if reason == Fault::Denied {
                            return Err(AppError::stale());
                        }
                        retry = backoff(&mut failed);
                    }
                }
            }
        }
    }
}
use tokio::time::sleep_until;
struct DirectoryJob(tokio::task::JoinHandle<Result<Directory>>);
impl Drop for DirectoryJob {
    fn drop(&mut self) {
        self.0.abort()
    }
}
pub(super) fn backoff(n: &mut u32) -> Instant {
    let delay = 2u64.pow((*n).min(7));
    *n = (*n + 1).min(7);
    Instant::now() + Duration::from_millis(delay * 1000 + rand::random::<u64>() % 500)
}
