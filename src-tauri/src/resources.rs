//! App-owned visibility policy. No device writes and no independent device cache.
use crate::{
    error::{AppError, Result},
    resource_policy::{keep_main_webview_awake, monitor_background, ResourceState},
    widget_layout::PixelRect,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::{Emitter, Manager, WebviewWindow};
#[cfg(windows)]
#[path = "resource_windows.rs"]
mod native;

fn window_events_ready() -> bool {
    #[cfg(windows)]
    return native::watch_ready();
    #[cfg(not(windows))]
    false
}

async fn debounce_resource_hint(immediate: &tokio::sync::Notify, delay: Duration) {
    tokio::select! {
        _ = immediate.notified() => {},
        _ = tokio::time::sleep(delay) => {},
    }
}

struct Entry {
    state: ResourceState,
    cards: HashSet<String>,
}

impl Entry {
    // A WorkerW host keeps its transparent WebView composited even when
    // covered. Visibility gates work only, never the controller or its HWND.
    fn update(
        &mut self,
        visible: bool,
        visible_cards: Option<Vec<String>>,
        background: Option<bool>,
        revision: &AtomicU64,
        newly_visible: &mut HashSet<String>,
    ) -> bool {
        let prev = &self.state;
        if prev.revision != 0 && prev.visible == visible
            && prev.visible_cards == visible_cards && prev.monitor_background == background
        {
            return false;
        }
        if let Some(ids) = &visible_cards {
            let old = prev.visible_cards.as_deref().unwrap_or_default();
            newly_visible.extend(ids.iter().filter(|id| !old.contains(id)).cloned());
        }
        self.state = ResourceState {
            visible_cards,
            monitor_background: background,
            ..ResourceState::new(revision.fetch_add(1, Ordering::AcqRel), visible)
        };
        true
    }
}

fn card_visible(entries: &HashMap<String, Entry>, id: &str) -> bool {
    let mut known = false;
    for entry in entries.values().filter(|e| e.cards.contains(id)) {
        known = true;
        if entry.state.visible && entry.state.visible_cards.as_ref()
            .is_none_or(|ids| ids.iter().any(|card| card == id))
        {
            return true;
        }
    }
    // Newly pinned cards may not have a placement until the first scan.
    !known
}

pub struct Resources {
    states: Mutex<HashMap<String, Entry>>,
    revision: AtomicU64,
    pub(crate) changed: tokio::sync::Notify,
    immediate: tokio::sync::Notify,
    main_activation: AtomicU64,
    #[cfg(windows)]
    desktop_locked: AtomicBool,
    scans: AtomicU64,
    transitions: AtomicU64,
    stopped: AtomicBool,
}
impl Resources {
    pub fn install(app: &tauri::AppHandle) {
        let this = Arc::new(Self {
            states: Mutex::new(HashMap::new()),
            revision: AtomicU64::new(1),
            changed: tokio::sync::Notify::new(),
            immediate: tokio::sync::Notify::new(),
            main_activation: AtomicU64::new(0),
            #[cfg(windows)]
            desktop_locked: AtomicBool::new(false),
            scans: AtomicU64::new(0),
            transitions: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
        });
        app.manage(this.clone());
        #[cfg(windows)]
        native::events(Arc::downgrade(&this));
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let timer = tokio::time::sleep(Duration::ZERO);
            tokio::pin!(timer);
            let mut needs_timer = true;
            let mut restored_focus = 0;
            loop {
                tokio::select! {
                    biased;
                    _ = this.immediate.notified() => {},
                    _ = &mut timer, if needs_timer || !window_events_ready() => {},
                    _ = this.changed.notified() => {
                        debounce_resource_hint(&this.immediate, Duration::from_millis(60)).await;
                        // A scan consumes the entire burst, including hints
                        // queued during the debounce window.
                        use std::future::Future;
                        let pending = this.changed.notified();
                        tokio::pin!(pending);
                        let _ = std::future::poll_fn(|cx| std::task::Poll::Ready(pending.as_mut().poll(cx))).await;
                    }
                }
                if this.stopped.load(Ordering::Acquire) {
                    break;
                }
                let activation = this.main_activation.load(Ordering::Acquire);
                if activation != restored_focus
                    && crate::app_runtime::Runtime::restore_focused_main(&app).await
                {
                    restored_focus = activation;
                }
                needs_timer = this.tick(&app);
                let interval = if needs_timer { Duration::from_secs(1) } else { Duration::from_secs(5) };
                timer.as_mut().reset(tokio::time::Instant::now() + interval);
            }
        });
    }
    pub fn visible(&self, label: &str) -> bool {
        self.states
            .lock()
            .unwrap()
            .get(label)
            .is_none_or(|e| e.state.visible)
    }
    pub fn forget(&self, label: &str) {
        self.states.lock().unwrap().remove(label);
        self.changed.notify_one();
    }
    pub fn card_visible(&self, id: &str) -> bool {
        card_visible(&self.states.lock().unwrap(), id)
    }
    pub fn state(&self, label: &str) -> ResourceState {
        self.states
            .lock()
            .unwrap()
            .get(label)
            .map(|e| e.state.clone())
            .unwrap_or_else(|| ResourceState::new(0, true))
    }
    pub fn diagnostics(&self) -> serde_json::Value {
        let entries = self.states.lock().unwrap();
        serde_json::json!({
            "scans": self.scans.load(Ordering::Relaxed),
            "transitions": self.transitions.load(Ordering::Relaxed),
            "windows": entries.iter().map(|(label,e)| serde_json::json!({
                "label": label, "inputReady": e.state.visible, "policy": e.state,
                "keepComposited": e.state.visible_cards.is_some(),
            })).collect::<Vec<_>>()
        })
    }
    pub fn prepare_widgets(self: &Arc<Self>, app: &tauri::AppHandle) {
        let _ = self.tick(app);
        self.changed.notify_one();
    }
    pub fn wake_hint(&self) {
        self.changed.notify_one();
    }
    pub(crate) fn main_focused(&self, app: &tauri::AppHandle) {
        self.main_activation.fetch_add(1, Ordering::AcqRel);
        crate::desktop_idle::Idle::request_focus(app);
        self.wake_immediately();
    }

    pub(crate) fn wake_immediately(&self) {
        self.immediate.notify_one();
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.changed.notify_one();
        #[cfg(windows)]
        native::stop();
    }
    fn tick(self: &Arc<Self>, app: &tauri::AppHandle) -> bool {
        let activation = self.main_activation.load(Ordering::Acquire);
        self.scans.fetch_add(1, Ordering::Relaxed);
        let widgets = app.try_state::<Arc<crate::desktop_widgets::Widgets>>();
        let mut targets = widgets
            .as_ref()
            .map(|w| w.resource_targets())
            .unwrap_or_default();
        let mut main = app.get_webview_window("main");
        if main.is_some() {
            targets.push(("main".into(), vec![], false));
        }
        let runtime = app.state::<crate::app_runtime::Runtime>();
        if let Some(label) = runtime.detached_monitor.label() {
            targets.push((label, vec![], false));
        }
        let labels: HashSet<_> = targets.iter().map(|(l, _, _)| l.clone()).collect();
        self.states
            .lock()
            .unwrap()
            .retain(|l, _| labels.contains(l));
        let windows: Vec<_> = targets
            .into_iter()
            .filter_map(|(label, rects, busy)| {
                let window = if label == "main" {
                    main.take()
                } else {
                    app.get_webview_window(&label)
                }?;
                Some((label, rects, busy, window))
            })
            .collect();
        // WorkerW can disappear during a desktop switch. Keep watching while
        // there are placements, even if the shell hides their ancestor.
        let watch_visibility = windows.iter().any(|(_, rects, _, window)| {
            !rects.is_empty()
                || (window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false))
        });
        #[cfg(windows)]
        native::set_watch_active(watch_visibility);
        #[cfg(windows)]
        let scene = if watch_visibility {
            let mut regions = Vec::new();
            for (_, rects, _, window) in &windows {
                if rects.is_empty() {
                    regions.extend(native::Scene::target(window));
                } else {
                    regions.extend(rects.iter().map(|(_, rect)| *rect));
                }
            }
            native::Scene::capture_for(&regions)
        } else {
            native::Scene::unknown()
        };
        #[cfg(windows)]
        if self.desktop_locked.swap(scene.locked(), Ordering::AcqRel) && !scene.locked() {
            if let Some(w) = widgets.as_ref() {
                w.check_after_unlock();
            }
        }
        #[cfg(windows)]
        let desktop_hover = widgets.as_ref().and_then(|w| w.desktop_hover_target());
        let mut newly_visible = HashSet::new();
        for (label, rects, busy, window) in windows {
            let detached = crate::detached_monitor::DetachedMonitor::is_label(&label);
            let host = label != "main" && !detached;
            #[cfg(windows)]
            let (visible, visible_cards) = if host {
                let hovered = desktop_hover.as_ref()
                    .filter(|(owner, _)| owner == &label).map(|(_, id)| id.as_str());
                let (visible, ids) = scene.widget_visibility(&rects, busy, hovered, &window);
                (visible, Some(ids))
            } else {
                (scene.visible(&window), None)
            };
            #[cfg(not(windows))]
            let (visible, visible_cards) = {
                let visible = window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false);
                (visible, host.then(|| rects.iter().filter(|_| visible).map(|(id, _)| id.clone()).collect()))
            };
            let monitor_background = (label == "main" || detached).then(|| {
                #[cfg(windows)]
                let locked = scene.locked();
                #[cfg(not(windows))]
                let locked = false;
                monitor_background(
                    window.is_visible().unwrap_or(true),
                    window.is_minimized().unwrap_or(false),
                    locked,
                )
            });
            if label == "main" {
                if activation != self.main_activation.load(Ordering::Acquire) {
                    continue;
                }
                crate::desktop_idle::Idle::observe(app, keep_main_webview_awake(monitor_background == Some(true)));
                // Publish an exposed main webview only after its controller can paint.
                if visible && !crate::desktop_idle::Idle::controller_ready(app) {
                    continue;
                }
            }
            let changed = {
                let mut states = self.states.lock().unwrap();
                if label == "main" && activation != self.main_activation.load(Ordering::Acquire) {
                    continue;
                }
                let entry = states.entry(label.clone()).or_insert_with(|| Entry {
                    state: ResourceState::new(0, true),
                    cards: HashSet::new(),
                });
                entry.cards = rects.into_iter().map(|(id, _)| id).collect();
                entry.update(visible, visible_cards, monitor_background, &self.revision, &mut newly_visible)
            };
            if let Some(background) = monitor_background {
                if detached {
                    runtime.detached_monitor.set_background(&label, background);
                } else if let Some(state) = app.try_state::<crate::state::AppState>() {
                    state.set_monitor_background(background);
                }
            }
            if changed {
                self.transitions.fetch_add(1, Ordering::Relaxed);
                let _ = app.emit_to(&label, "desktop-resource-state", self.state(&label));
            }
            if label == "main" && changed && visible {
                if let Some(w) = widgets.as_ref() {
                    w.main_resumed();
                }
            }
        }
        if !newly_visible.is_empty() {
            if let Some(w) = widgets.as_ref() {
                w.cards_exposed(&newly_visible);
            }
        }
        let monitoring = runtime.monitor.load(Ordering::Acquire) || runtime.detached_monitor.label().is_some();
        watch_visibility || monitoring || crate::desktop_idle::Idle::needs_periodic_poll(app)
    }
}

#[tauri::command]
pub fn desktop_resource_snapshot(
    window: WebviewWindow,
    app: tauri::AppHandle,
) -> Result<ResourceState> {
    if window.label() != "main"
        && app.state::<crate::app_runtime::Runtime>().detached_monitor.viewer(window.label()).is_err()
        && !app
            .state::<Arc<crate::desktop_widgets::Widgets>>()
            .owns_host(window.label())
    {
        return Err(AppError::new(
            "permissionDenied",
            "窗口不可访问资源策略。",
            false,
        ));
    }
    Ok(app.state::<Arc<Resources>>().state(window.label()))
}
#[cfg(windows)]
pub fn visibility_diagnostics(window: &WebviewWindow) -> serde_json::Value {
    native::Scene::capture().diagnostics(window)
}
#[cfg(not(windows))]
pub fn visibility_diagnostics(_: &WebviewWindow) -> serde_json::Value {
    serde_json::json!({"nativeOcclusion":false})
}

#[cfg(test)]
mod focus_tests {
    use super::*;

    #[test]
    fn covered_widget_only_gates_work_and_wakes_newly_exposed_cards_once() {
        let revision = AtomicU64::new(1);
        let mut entries = HashMap::from([("host".to_string(), Entry {
            state: ResourceState::new(0, true),
            cards: HashSet::from(["a".into(), "b".into()]),
        })]);
        let mut wake = HashSet::new();
        let scan = |entries: &mut HashMap<String, Entry>, ids: &[&str], wake: &mut HashSet<String>| {
            entries.get_mut("host").unwrap().update(
                !ids.is_empty(), Some(ids.iter().map(|id| id.to_string()).collect()),
                None, &revision, wake,
            )
        };
        assert!(scan(&mut entries, &["a", "b"], &mut wake));
        wake.clear();
        assert!(scan(&mut entries, &["a"], &mut wake));
        assert!(wake.is_empty());
        assert!(card_visible(&entries, "a"));
        assert!(!card_visible(&entries, "b"));
        assert!(scan(&mut entries, &[], &mut wake));
        for _ in 0..120 {
            assert!(!scan(&mut entries, &[], &mut wake));
            assert!(!card_visible(&entries, "a"));
            assert_eq!(entries["host"].state.refresh_ms, 0);
        }
        assert!(wake.is_empty());
        assert!(scan(&mut entries, &["b"], &mut wake));
        assert_eq!(wake.drain().collect::<Vec<_>>(), ["b"]);
        assert!(card_visible(&entries, "b"));
        assert!(!scan(&mut entries, &["b"], &mut wake));
        assert!(wake.is_empty());
        assert!(entries["host"].state.refresh_ms > 0);
    }

    #[tokio::test]
    async fn an_immediate_hint_interrupts_an_active_debounce() {
        use std::{future::Future, task::Poll};
        let immediate = tokio::sync::Notify::new();
        let waiting = debounce_resource_hint(&immediate, Duration::from_secs(60));
        tokio::pin!(waiting);
        let first = std::future::poll_fn(|cx| Poll::Ready(waiting.as_mut().poll(cx))).await;
        assert!(first.is_pending());
        immediate.notify_one();
        tokio::time::timeout(Duration::from_secs(1), waiting).await.unwrap();
    }
}
