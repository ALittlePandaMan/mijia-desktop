//! Consumers share one scoped live transport and have separate bounded queues.
use super::{queue, AppError, Cloud, Device, Event, Result};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Instant;

pub(super) struct Scope {
    cloud: Arc<Cloud>,
    home: String,
    model: String,
    owner: Option<String>,
    target: String,
    read_only: bool,
}

impl Scope {
    pub(super) fn new(cloud: Arc<Cloud>, home: &str, device: &Device) -> Self {
        Self { cloud, home: home.into(), model: device.model.clone(), owner: device.owner_id.clone(),
            target: device.control_did().to_owned(), read_only: device.shared_read_only }
    }

    pub(super) fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cloud, &other.cloud) && self.home == other.home
            && self.model == other.model && self.owner == other.owner
            && self.target == other.target && self.read_only == other.read_only
    }
}

struct Mirror {
    tx: queue::Sender,
    terminal: Arc<Mutex<Option<Event>>>,
    keyframes: Mutex<[bool; 64]>,
}

#[derive(Default)]
struct Members {
    attached: usize,
    authenticated: Option<Event>,
    owner: Option<Event>,
    mirrors: Vec<Weak<Mirror>>,
}

pub(super) struct Stream {
    pub(super) scope: Scope,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) done: Arc<AtomicBool>,
    pub(super) poll: Arc<AtomicU64>,
    pub(super) started: Instant,
    members: Mutex<Members>,
    pub(super) protected: AtomicBool,
    // A handoff must never split publication of one frame to the two readers.
    pub(super) delivery: Mutex<()>,
}

pub(super) struct Viewer {
    stream: Arc<Stream>,
    mirror: Option<Arc<Mirror>>,
    attached: bool,
}

pub(super) struct Subscription {
    pub(super) viewer: Viewer,
    pub(super) queue: queue::Receiver,
    pub(super) terminal: Arc<Mutex<Option<Event>>>,
}

impl Stream {
    pub(super) fn new(scope: Scope, stop: Arc<AtomicBool>, done: Arc<AtomicBool>, poll: Arc<AtomicU64>, started: Instant) -> (Arc<Self>, Viewer) {
        let stream = Arc::new(Self {
            scope, stop, done, poll, started,
            protected: AtomicBool::new(false), delivery: Mutex::new(()),
            members: Mutex::new(Members { attached: 1, ..Members::default() }),
        });
        let owner = Viewer { stream: stream.clone(), mirror: None, attached: true };
        (stream, owner)
    }

    pub(super) fn add(self: &Arc<Self>) -> Result<Subscription> {
        let mut members = self.members.lock().map_err(|_| AppError::stale())?;
        if members.attached == 0 || members.attached >= 3
            || self.stop.load(Ordering::Acquire) || self.done.load(Ordering::Acquire) {
            return Err(AppError::stale());
        }
        let (tx, queue) = queue::channel();
        let terminal = Arc::new(Mutex::new(None));
        let mirror = Arc::new(Mirror { tx, terminal: terminal.clone(), keyframes: Mutex::new([false; 64]) });
        members.mirrors.retain(|mirror| mirror.strong_count() != 0);
        if let Some(event) = &members.authenticated { let _ = mirror.tx.try_send(event.clone()); }
        members.mirrors.push(Arc::downgrade(&mirror));
        members.attached += 1;
        Ok(Subscription { viewer: Viewer { stream: self.clone(), mirror:Some(mirror), attached:true }, queue, terminal })
    }

    pub(super) fn has_mirrors(&self) -> bool {
        self.members.lock().is_ok_and(|members| members.mirrors.iter().any(|mirror| mirror.strong_count() != 0))
    }

    pub(super) fn authenticated(&self, event: &Event) {
        let Ok(mut members) = self.members.lock() else { return };
        members.owner = Some(event.clone());
        // A mirror owns no command sender, including when it attaches after authentication.
        let mut event = event.clone();
        if let Some(evidence) = event.evidence.as_mut() {
            evidence.controls = None;
        }
        members.authenticated = Some(event.clone());
        for mirror in members.mirrors.iter().filter_map(Weak::upgrade) {
            let _ = mirror.tx.try_send(event.clone());
        }
    }

    pub(super) fn video(&self, event: &Event) {
        let Ok(members) = self.members.lock() else { return };
        for mirror in members.mirrors.iter().filter_map(Weak::upgrade) {
            let lens = event.lens_id.unwrap_or(0);
            let Ok(mut keyframes) = mirror.keyframes.lock() else { continue };
            let Some(ready) = keyframes.get_mut(usize::from(lens)) else { continue };
            if event.keyframe == Some(true) { *ready = true; }
            if *ready && mirror.tx.try_send_video(event.clone(), false).is_err() {
                mirror.tx.discard_live_lens(lens);
                *ready = false;
            }
        }
    }

    pub(super) fn finish(&self, event: &Event) {
        let Ok(members) = self.members.lock() else { return };
        for mirror in members.mirrors.iter().filter_map(Weak::upgrade) {
            if let Ok(mut terminal) = mirror.terminal.lock() {
                *terminal = Some(event.clone());
            }
        }
    }
}

impl Viewer {
    pub(super) fn stream(&self) -> &Arc<Stream> { &self.stream }
    pub(super) fn owner_notice(&self) -> Result<Event> {
        let mut event = self.stream.members.lock().ok().and_then(|m| m.owner.clone()).ok_or_else(AppError::stale)?;
        event.state = "live-owner";
        Ok(event)
    }
    pub(super) fn is_mirror(&self) -> bool { self.mirror.is_some() }

    pub(super) fn release(&mut self) -> bool {
        if !std::mem::take(&mut self.attached) { return false; }
        if let Ok(mut members) = self.stream.members.lock() {
            self.mirror = None;
            members.attached = members.attached.saturating_sub(1);
            if members.attached != 0 { return false; }
        }
        self.stream.stop.store(true, Ordering::Release);
        true
    }
}

impl Drop for Viewer {
    fn drop(&mut self) { self.release(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn viewers_share_lifetime_and_have_independent_keyframe_queues() {
        let cloud = Arc::new(super::super::tests::fixture_cloud(|_, _| panic!("offline media test")));
        let device: Device = serde_json::from_value(json!({
            "did":"test-device","model":"fixture.camera","name":"fixture","roomId":"","roomName":"","online":true
        })).unwrap();
        let scope = Scope::new(cloud, "fixture-home", &device);
        let stop = Arc::new(AtomicBool::new(false));
        let (stream, mut owner) = Stream::new(scope, stop.clone(), Arc::default(), Arc::default(), Instant::now());
        let mut left = stream.add().unwrap();
        let mut right = stream.add().unwrap();
        assert!(!owner.release());
        assert!(!stop.load(Ordering::Acquire));
        stream.video(&Event::state("media"));
        assert!(left.queue.try_recv().is_err());
        let mut keyframe = Event::state("media");
        keyframe.keyframe = Some(true);
        keyframe.data = Some("fixture".into());
        stream.video(&keyframe);
        assert!(left.queue.try_recv().is_ok());
        assert!(right.queue.try_recv().is_ok());
        assert!(!left.viewer.release());
        assert!(right.viewer.release());
        assert!(stop.load(Ordering::Acquire));
    }
}
