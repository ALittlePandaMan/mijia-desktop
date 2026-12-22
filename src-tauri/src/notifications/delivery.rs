//! Serial WinRT delivery with no backpressure on the MQTT reader.
use super::{
    coordinator::Shared,
    directory::Binding,
    native::Platform,
    settings::{File, Selection},
};
use crate::error::Result;
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const CAPACITY: usize = 64;

// Track continuous opt-in, even if the worker coalesces several settings
// changes before its next read. Unrelated edits keep the original start.
#[derive(Default)]
pub(super) struct RuleLifetimes {
    revision: Option<u64>,
    since: HashMap<String, u64>,
}

impl RuleLifetimes {
    pub fn update(&mut self, file: &File) {
        if self.revision.is_some_and(|r| r >= file.revision) {
            return;
        }
        self.since = file
            .current()
            .into_iter()
            .flat_map(|p| &p.rules)
            .map(|r| {
                let key = super::hash(r);
                let start = self.since.get(&key).copied().unwrap_or(file.revision);
                (key, start)
            })
            .collect();
        self.revision = Some(file.revision);
    }

    fn accepts(&self, selection: &Selection, queued: u64) -> bool {
        self.since
            .get(&super::hash(selection))
            .is_some_and(|&r| r <= queued)
    }
}

pub(super) struct Notice {
    sequence: u64,
    session: CancellationToken,
    revision: u64,
    private: bool,
    binding: Binding,
    message: String,
}

#[cfg(test)]
#[test]
fn reselecting_an_alert_does_not_revive_old_messages() {
    let mut f = File {
        active: "test".into(),
        ..Default::default()
    };
    let r = Selection {
        event: "ring".into(),
        ..Default::default()
    };
    let remaining = Selection {
        home: "other".into(),
        ..r.clone()
    };
    let mut lifetimes = RuleLifetimes::default();
    for (revision, enabled) in [(1, true), (2, false), (3, true)] {
        f.revision = revision;
        let pref = f.accounts.entry(f.active.clone()).or_default();
        pref.enabled = true;
        pref.rules = vec![remaining.clone()];
        if enabled {
            pref.rules.push(r.clone())
        }
        lifetimes.update(&f);
        assert!(lifetimes.accepts(&remaining, 1));
        assert_eq!(lifetimes.accepts(&r, 1), revision == 1);
    }
    assert!(lifetimes.accepts(&r, 3));
}

pub(super) struct Outbox {
    sequence: u64,
    tx: mpsc::Sender<Notice>,
}

impl Outbox {
    pub fn new() -> (Self, mpsc::Receiver<Notice>) {
        let (tx, rx) = mpsc::channel(CAPACITY);
        (Self { sequence: 0, tx }, rx)
    }

    pub fn enqueue(
        &mut self,
        shared: &Shared,
        session: &CancellationToken,
        b: &Binding,
        message: String,
        private: bool,
    ) {
        self.sequence += 1;
        let notice = Notice {
            sequence: self.sequence,
            session: session.clone(),
            revision: shared.revision.load(Ordering::Acquire),
            private,
            binding: b.clone(),
            message,
        };
        if self.tx.try_send(notice).is_err() {
            record(shared, self.sequence, false);
        }
    }
}

pub(super) fn record(shared: &Shared, sequence: u64, sent: bool) {
    if sent {
        // Older, already queued successes cannot clear a later overflow.
        let _ =
            shared
                .delivery_failed
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |failure| {
                    (failure != 0 && failure < sequence).then_some(0)
                });
    } else {
        shared.delivery_failed.fetch_max(sequence, Ordering::AcqRel);
    }
}

pub(super) fn send_notice(
    shared: &Shared,
    platform: &impl Platform,
    selection: &Selection,
    name: &str,
    message: &str,
    private: bool,
) -> bool {
    let (id, xml) = shared
        .tokens
        .lock()
        .unwrap()
        .prepare(selection, name, message, private);
    // A click may arrive while Show is still executing.
    if platform.send(&xml).is_err() {
        shared.tokens.lock().unwrap().take(&id);
        return false;
    }
    true
}

impl Notice {
    fn send(
        &self,
        shared: &Shared,
        platform: &impl Platform,
        load: &impl Fn() -> Result<File>,
    ) -> Option<bool> {
        if self.session.is_cancelled() {
            return None;
        }
        let b = &self.binding;
        let name = {
            let guard = shared.directory.lock().unwrap();
            let entry = guard.as_ref()?.find(&b.selection)?;
            if entry.did != b.did || !entry.signals.contains(&b.signal) {
                return None;
            }
            entry.name.clone()
        };
        // Read privacy and permissions at delivery time. A concurrent IPC
        // update may supersede this disk snapshot before we acquire the lock.
        for _ in 0..3 {
            let Ok(file) = load() else { return Some(false) };
            let p = file.current()?;
            if !file.owned() || file.active != shared.scope || !p.rules.contains(&b.selection) {
                return None;
            }
            let mut rules = shared.lifetimes.lock().unwrap();
            if rules.revision.is_some_and(|r| r > file.revision) {
                continue;
            }
            rules.update(&file);
            if !rules.accepts(&b.selection, self.revision)
                || self.session.is_cancelled()
                || shared.cancel.is_cancelled()
            {
                return None;
            }
            drop(rules);
            return Some(send_notice(
                shared,
                platform,
                &b.selection,
                &name,
                &self.message,
                self.private || p.private,
            ));
        }
        Some(false)
    }
}

pub(super) async fn deliver(
    shared: Arc<Shared>,
    mut rx: mpsc::Receiver<Notice>,
    platform: impl Platform + Send + Sync + 'static,
    load: impl Fn() -> Result<File> + Send + Sync + 'static,
) {
    let backend = Arc::new((platform, load));
    while let Some(notice) = rx.recv().await {
        let sequence = notice.sequence;
        let session = notice.session.clone();
        let state = shared.clone();
        let backend = backend.clone();
        let result =
            tokio::task::spawn_blocking(move || notice.send(&state, &backend.0, &backend.1)).await;
        if !session.is_cancelled() && !shared.cancel.is_cancelled() {
            if let Some(sent) = result.unwrap_or(Some(false)) {
                record(&shared, sequence, sent);
            }
        }
    }
}
