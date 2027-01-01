//! In-process MQTT notification supervisor for macOS and Linux.
//!
//! Reuses `worker::run` and `delivery::deliver` directly without a Windows
//! named pipe or standalone background daemon. Notifications run whenever the
//! desktop app is open or minimized to the system tray.
use super::{
    delivery::{self, Outbox},
    mqtt::{Mqtt, NotificationTransport},
    native,
    settings::{scope, File, Selection},
    worker,
};
use crate::{
    auth::CredentialStore,
    cloud::Cloud,
    error::{AppError, Result},
};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, LazyLock, Mutex,
    },
    time::Duration,
};
use tauri::async_runtime::JoinHandle;
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Deserialize)]
pub enum Request {
    Reload,
    Status,
    Consume(String),
}

#[derive(Default, Serialize, Deserialize)]
pub struct Reply {
    pub status: String,
    pub selection: Option<Selection>,
    pub scope: String,
    pub revision: u64,
    pub retry: Option<u64>,
    pub withdrawn: bool,
}

pub struct Shared {
    pub delivery_failed: AtomicU64,
    pub(super) lifetimes: Mutex<super::delivery::RuleLifetimes>,
    pub status: Mutex<&'static str>,
    pub tokens: Mutex<native::Tokens>,
    pub cancel: CancellationToken,
    pub reload: tokio::sync::Notify,
    pub changes: tokio::sync::Notify,
    pub directory: Mutex<Option<super::directory::Directory>>,
    pub backoff: Mutex<Option<Arc<crate::cloud_backoff::Gate>>>,
    pub scope: String,
    pub revision: AtomicU64,
}

impl Shared {
    pub fn new(file: &File) -> Self {
        let mut lifetimes = super::delivery::RuleLifetimes::default();
        lifetimes.update(file);
        Self {
            lifetimes: Mutex::new(lifetimes),
            delivery_failed: AtomicU64::new(0),
            status: Mutex::new("connecting"),
            tokens: Default::default(),
            cancel: CancellationToken::new(),
            reload: Default::default(),
            changes: Default::default(),
            directory: Default::default(),
            backoff: Default::default(),
            scope: file.active.clone(),
            revision: file.revision.into(),
        }
    }

    pub fn status(&self) -> &'static str {
        let state = *self.status.lock().unwrap();
        if self.delivery_failed.load(Ordering::Acquire) != 0
            && matches!(state, "connected" | "partial")
        {
            "deliveryFailed"
        } else {
            state
        }
    }

    pub fn state(&self, value: &'static str) {
        *self.status.lock().unwrap() = value;
    }
}

struct Running {
    shared: Arc<Shared>,
    handle: JoinHandle<()>,
}

static RUNNER: LazyLock<tokio::sync::Mutex<Option<Running>>> =
    LazyLock::new(|| tokio::sync::Mutex::new(None));

pub fn exclusive(_kind: &str) -> io::Result<()> {
    Ok(())
}

pub fn worker_exists() -> bool {
    RUNNER.try_lock().ok().is_some_and(|guard| {
        guard
            .as_ref()
            .is_some_and(|r| !r.handle.inner().is_finished())
    })
}

pub async fn query(request: Request) -> Result<Reply> {
    let guard = RUNNER.lock().await;
    let Some(running) = guard.as_ref().filter(|r| !r.handle.inner().is_finished()) else {
        return Err(AppError::stale());
    };
    let shared = &running.shared;
    match request {
        Request::Status => {
            let (retry, withdrawn) = shared
                .backoff
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|gate| gate.pause())
                .map(|error| (error.retry_after_seconds, error.kind == "clientWithdrawn"))
                .unwrap_or((None, false));
            Ok(Reply {
                status: shared.status().into(),
                scope: shared.scope.clone(),
                revision: shared.revision.load(Ordering::Acquire),
                retry,
                withdrawn,
                selection: None,
            })
        }
        Request::Reload => {
            shared.reload.notify_one();
            Ok(Reply::default())
        }
        Request::Consume(token) => Ok(Reply {
            selection: shared.tokens.lock().unwrap().take(&token),
            scope: shared.scope.clone(),
            revision: shared.revision.load(Ordering::Acquire),
            ..Default::default()
        }),
    }
}

pub async fn stop(_owner: PathBuf) -> Result<()> {
    let previous = RUNNER.lock().await.take();
    if let Some(running) = previous {
        running.shared.cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(3), running.handle).await;
    }
    Ok(())
}

pub async fn ensure() -> Result<()> {
    let file = File::load()?;
    if !file.owned() || file.current().is_none() {
        return stop(PathBuf::new()).await;
    }
    let mut guard = RUNNER.lock().await;
    if let Some(running) = guard.as_ref() {
        if !running.handle.inner().is_finished() && running.shared.scope == file.active {
            running.shared.changes.notify_one();
            return Ok(());
        }
    }
    if let Some(old) = guard.take() {
        old.shared.cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(3), old.handle).await;
    }
    let shared = Arc::new(Shared::new(&file));
    let task_shared = shared.clone();
    let handle = tauri::async_runtime::spawn(async move {
        let mut socket = Mqtt::default();
        let (mut outbox, receiver) = Outbox::new();
        tokio::select! {
            _ = task_shared.cancel.cancelled() => {},
            _ = delivery::deliver(task_shared.clone(), receiver, native::Unix, File::load) => {},
            _ = Box::pin(supervise(&task_shared, &mut socket, &mut outbox)) => {},
        }
        task_shared.cancel.cancel();
        socket.close().await;
    });
    *guard = Some(Running { shared, handle });
    Ok(())
}

pub async fn save_route<T>(save: impl FnOnce() -> Result<T>) -> Result<T> {
    let had_runner = {
        let guard = RUNNER.lock().await;
        guard
            .as_ref()
            .is_some_and(|r| !r.handle.inner().is_finished())
    };
    if had_runner {
        let _ = stop(PathBuf::new()).await;
    }
    let outcome = save();
    if had_runner {
        let _ = ensure().await;
    }
    outcome
}

async fn supervise(shared: &Shared, socket: &mut Mqtt, outbox: &mut Outbox) {
    loop {
        let Ok(file) = File::load() else { return };
        if !file.owned() || file.current().is_none() || file.active != shared.scope {
            return;
        }
        shared.lifetimes.lock().unwrap().update(&file);
        shared.revision.store(file.revision, Ordering::Release);
        shared.state("connecting");
        let session = async {
            let Some(credentials) = CredentialStore::production()?
                .load()?
                .filter(|c| scope(c) == file.active)
            else {
                shared.cancel.cancel();
                return Err(AppError::stale());
            };
            let mut cloud = Cloud::new(credentials)?;
            {
                let mut b = shared.backoff.lock().unwrap();
                if let Some(g) = b.as_ref() {
                    cloud.backoff = g.clone();
                } else {
                    *b = Some(cloud.backoff.clone());
                }
            }
            Box::pin(worker::run(
                shared,
                Arc::new(cloud),
                file.current().unwrap(),
                socket,
                outbox,
            ))
            .await
        };
        let rejected = tokio::select! {
            biased;
            _ = shared.cancel.cancelled() => return,
            _ = shared.reload.notified() => false,
            _ = Box::pin(session) => true,
        };
        socket.close().await;
        *shared.directory.lock().unwrap() = None;
        if rejected {
            shared.state("offline");
            tokio::select! {
                _ = shared.cancel.cancelled() => return,
                _ = shared.reload.notified() => {},
                _ = shared.changes.notified() => {},
            }
        }
    }
}
