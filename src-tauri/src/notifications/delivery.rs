//! Serial WinRT delivery with no backpressure on the MQTT reader.
use super::{
    coordinator::Shared,
    directory::Binding,
    native::Platform,
    settings::{File, Selection},
};
use crate::error::Result;
use std::sync::{atomic::Ordering, Arc};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const CAPACITY: usize = 64;

pub(super) struct Notice {
    sequence: u64,
    session: CancellationToken,
    revision: u64,
    binding: Binding,
    message: String,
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
    ) {
        self.sequence += 1;
        let notice = Notice {
            sequence: self.sequence,
            session: session.clone(),
            revision: shared.revision.load(Ordering::Acquire),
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
        let Ok(file) = load() else { return Some(false) };
        let p = file.current()?;
        let b = &self.binding;
        if !file.owned()
            || file.active != shared.scope
            || self.revision != file.revision
            || !p.rules.contains(&b.selection)
        {
            return None;
        }
        let name = {
            let guard = shared.directory.lock().unwrap();
            let entry = guard.as_ref()?.find(&b.selection)?;
            if entry.did != b.did || !entry.signals.contains(&b.signal) {
                return None;
            }
            entry.name.clone()
        };
        if self.session.is_cancelled()
            || shared.cancel.is_cancelled()
            || self.revision != shared.revision.load(Ordering::Acquire)
        {
            return None;
        }
        Some(send_notice(
            shared,
            platform,
            &b.selection,
            &name,
            &self.message,
            p.private,
        ))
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
        let revision = notice.revision;
        let state = shared.clone();
        let backend = backend.clone();
        let result =
            tokio::task::spawn_blocking(move || notice.send(&state, &backend.0, &backend.1)).await;
        if !session.is_cancelled() && revision == shared.revision.load(Ordering::Acquire) {
            if let Some(sent) = result.unwrap_or(Some(false)) {
                record(&shared, sequence, sent);
            }
        }
    }
}
