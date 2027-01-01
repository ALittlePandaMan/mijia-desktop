//! macOS and Linux desktop widget host layer.
//!
//! Uses Tauri's cross-platform window primitives (`always_on_bottom`,
//! `visible_on_all_workspaces`, `skip_taskbar`, `set_ignore_cursor_events`,
//! `available_monitors`, and `cursor_position`) without privileged global
//! input hooks. Empty desktop space stays click-through while cards and open
//! menus dynamically accept pointer events on hover or drag.
use super::*;
use crate::desktop_widgets::input_regions::Regions;
use crate::widget_layout::PixelRect;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tauri::{Manager, PhysicalPosition, PhysicalSize};

fn error(_: impl std::fmt::Display) -> AppError {
    AppError::new("desktopWidgetHost", "桌面组件宿主暂不可用。", true)
}

#[derive(Clone, Debug)]
pub struct Display {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f64,
    pub primary: bool,
    pub full: PixelRect,
}

impl Display {
    pub fn rect(&self) -> PixelRect {
        PixelRect {
            x: self.x as f64,
            y: self.y as f64,
            width: self.w as f64,
            height: self.h as f64,
        }
    }
}

#[derive(Clone)]
struct Target {
    widget_id: String,
    owner: String,
    rect: PixelRect,
    radius: f64,
    z: usize,
}

impl Target {
    fn contains(&self, x: f64, y: f64) -> bool {
        let r = self.rect;
        if x < r.x || x >= r.x + r.width || y < r.y || y >= r.y + r.height {
            return false;
        }
        let rad = self.radius.min(r.width / 2.).min(r.height / 2.);
        if rad <= 0. {
            return true;
        }
        let left = r.x + rad;
        let right = r.x + r.width - rad;
        let top = r.y + rad;
        let bottom = r.y + r.height - rad;
        let dx = if x < left {
            left - x
        } else if x > right {
            x - right
        } else {
            0.
        };
        let dy = if y < top {
            top - y
        } else if y > bottom {
            y - bottom
        } else {
            0.
        };
        dx * dx + dy * dy <= rad * rad
    }
}

struct SessionInner {
    token: u64,
    owner: String,
    widget_id: String,
    down: AtomicBool,
    cancel: AtomicBool,
    held: AtomicBool,
    point: Mutex<(f64, f64)>,
}

#[derive(Clone)]
pub struct PointerSession(Arc<SessionInner>);

impl PointerSession {
    pub fn token(&self) -> u64 {
        self.0.token
    }

    pub fn status(&self) -> (bool, bool, bool) {
        (
            self.0.down.load(Ordering::Acquire),
            self.0.cancel.load(Ordering::Acquire),
            self.0.held.load(Ordering::Acquire),
        )
    }

    fn point(&self) -> (f64, f64) {
        *self.0.point.lock().unwrap()
    }
}

struct State {
    app: Mutex<Option<tauri::AppHandle>>,
    stopped: AtomicBool,
    poller_running: AtomicBool,
    display_cache: Mutex<Option<(Instant, Vec<Display>)>>,
    targets: Mutex<HashMap<String, Vec<Target>>>,
    shown: Mutex<HashMap<String, bool>>,
    click_through: Mutex<HashMap<String, bool>>,
    hover: Mutex<Option<(String, String)>>,
    next_token: AtomicU64,
    session: Mutex<Option<PointerSession>>,
}

static STATE: OnceLock<State> = OnceLock::new();

fn state() -> &'static State {
    STATE.get_or_init(|| State {
        app: Mutex::new(None),
        stopped: AtomicBool::new(false),
        poller_running: AtomicBool::new(false),
        display_cache: Mutex::new(None),
        targets: Mutex::new(HashMap::new()),
        shown: Mutex::new(HashMap::new()),
        click_through: Mutex::new(HashMap::new()),
        hover: Mutex::new(None),
        next_token: AtomicU64::new(1),
        session: Mutex::new(None),
    })
}

pub fn supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux"))
}

pub fn install(app: tauri::AppHandle) {
    let s = state();
    s.stopped.store(false, Ordering::Release);
    *s.app.lock().unwrap() = Some(app);
}

pub fn stop() {
    let s = state();
    s.stopped.store(true, Ordering::Release);
    if let Some(session) = s.session.lock().unwrap().take() {
        session.0.cancel.store(true, Ordering::Release);
    }
    s.targets.lock().unwrap().clear();
    s.shown.lock().unwrap().clear();
    s.click_through.lock().unwrap().clear();
    *s.hover.lock().unwrap() = None;
}

fn app_handle() -> Option<tauri::AppHandle> {
    state().app.lock().unwrap().clone()
}

pub fn displays() -> Vec<Display> {
    let s = state();
    {
        let cache = s.display_cache.lock().unwrap();
        if let Some((at, screens)) = cache
            .as_ref()
            .filter(|(at, _)| at.elapsed() < Duration::from_millis(250))
        {
            return screens.clone();
        }
    }
    let screens = enumerate_displays();
    *s.display_cache.lock().unwrap() = Some((Instant::now(), screens.clone()));
    screens
}

fn enumerate_displays() -> Vec<Display> {
    let Some(app) = app_handle() else {
        return Vec::new();
    };
    let Ok(monitors) = app.available_monitors() else {
        return Vec::new();
    };
    let primary = app.primary_monitor().ok().flatten();
    let primary_key = primary.as_ref().map(|m| {
        (
            m.name().cloned(),
            m.position().x,
            m.position().y,
            m.size().width,
            m.size().height,
        )
    });
    monitors
        .into_iter()
        .enumerate()
        .filter_map(|(index, monitor)| {
            let pos = monitor.position();
            let size = monitor.size();
            let work = monitor.work_area();
            let scale = monitor.scale_factor();
            if size.width == 0 || size.height == 0 || !scale.is_finite() || scale <= 0. {
                return None;
            }
            let name = monitor
                .name()
                .cloned()
                .unwrap_or_else(|| format!("display-{index}"));
            let identity = format!(
                "{name}:{}x{}@{},{}",
                size.width, size.height, pos.x, pos.y
            );
            let id = format!("{:x}", Sha256::digest(identity.as_bytes()));
            let is_primary = primary_key.as_ref().is_some_and(|pk| {
                pk.0.as_ref() == monitor.name()
                    && pk.1 == pos.x
                    && pk.2 == pos.y
                    && pk.3 == size.width
                    && pk.4 == size.height
            }) || (primary_key.is_none() && index == 0);
            let wx = work.position.x;
            let wy = work.position.y;
            let ww = (work.size.width as i32).max(1);
            let wh = (work.size.height as i32).max(1);
            Some(Display {
                id,
                x: wx,
                y: wy,
                w: ww,
                h: wh,
                scale,
                primary: is_primary,
                full: PixelRect {
                    x: pos.x as f64,
                    y: pos.y as f64,
                    width: size.width as f64,
                    height: size.height as f64,
                },
            })
        })
        .collect()
}

pub fn topology() -> String {
    format!("{:?}", displays())
}

pub fn monitors() -> serde_json::Value {
    serde_json::Value::Array(
        displays()
            .into_iter()
            .map(|d| {
                serde_json::json!({
                    "id": d.id,
                    "x": d.x,
                    "y": d.y,
                    "width": d.w,
                    "height": d.h,
                    "scale": d.scale,
                    "primary": d.primary
                })
            })
            .collect(),
    )
}

pub fn diagnostics(window: &WebviewWindow) -> serde_json::Value {
    let session = if cfg!(target_os = "macos") {
        "macos"
    } else if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        "wayland"
    } else {
        "x11"
    };
    let s = state();
    let targets = s
        .targets
        .lock()
        .unwrap()
        .get(window.label())
        .map(|list| list.len())
        .unwrap_or(0);
    let ignore_cursor = s
        .click_through
        .lock()
        .unwrap()
        .get(window.label())
        .copied();
    serde_json::json!({
        "supported": supported(),
        "session": session,
        "targets": targets,
        "clickThrough": ignore_cursor,
        "bounds": window.outer_position().ok().zip(window.outer_size().ok()).map(|(p, sz)| {
            serde_json::json!({"x": p.x, "y": p.y, "width": sz.width, "height": sz.height})
        })
    })
}

fn apply_click_through(window: &WebviewWindow, ignore: bool) -> Result<()> {
    let result = window.set_ignore_cursor_events(ignore);
    crate::desktop_widgets::record_click_through(
        &mut state().click_through.lock().unwrap(),
        window.label(),
        ignore,
        result,
    ).map_err(error)
}

pub fn attach(window: &WebviewWindow) -> Result<()> {
    let _ = window.set_always_on_bottom(true);
    let _ = window.set_visible_on_all_workspaces(true);
    let _ = window.set_skip_taskbar(true);
    // Do not expose a full-screen host until cursor pass-through is confirmed.
    apply_click_through(window, true)?;
    let s = state();
    s.shown
        .lock()
        .unwrap()
        .insert(window.label().to_owned(), false);
    Ok(())
}

pub fn apply_host(window: &WebviewWindow, bounds: &PixelRect) -> Result<()> {
    let x = bounds.x.round() as i32;
    let y = bounds.y.round() as i32;
    let w = bounds.width.round().max(1.) as u32;
    let h = bounds.height.round().max(1.) as u32;
    let _ = window.set_always_on_bottom(true);
    let _ = window.set_position(PhysicalPosition::new(x, y));
    window
        .set_size(PhysicalSize::new(w, h))
        .map_err(error)?;
    Ok(())
}

pub fn show(window: &WebviewWindow) -> Result<()> {
    let _ = window.set_always_on_bottom(true);
    let _ = window.set_visible_on_all_workspaces(true);
    let _ = window.set_skip_taskbar(true);
    window.show().map_err(error)?;
    state()
        .shown
        .lock()
        .unwrap()
        .insert(window.label().to_owned(), true);
    ensure_poller();
    Ok(())
}

pub fn hide(window: &WebviewWindow) {
    let _ = window.hide();
    state()
        .shown
        .lock()
        .unwrap()
        .insert(window.label().to_owned(), false);
}

pub fn set_targets(
    window: &WebviewWindow,
    items: Vec<(String, PixelRect, f64, f64, usize)>,
) {
    let label = window.label().to_owned();
    let targets: Vec<Target> = items
        .into_iter()
        .map(|(widget_id, rect, radius, _base_width, z)| Target {
            widget_id,
            owner: label.clone(),
            rect,
            radius,
            z,
        })
        .collect();
    // Serialize both transitions through the poller. An older hover sample
    // must never be the last OS update after the final card is removed.
    state().targets.lock().unwrap().insert(label, targets);
    ensure_poller();
}

pub fn set_regions(
    _owner: &str,
    _widget_id: &str,
    _regions: Regions,
    _presentation: Option<PixelRect>,
) -> Result<()> {
    Ok(())
}

pub fn forget_widget(id: &str) {
    let s = state();
    let mut session = s.session.lock().unwrap();
    if session
        .as_ref()
        .is_some_and(|active| active.0.widget_id == id)
    {
        if let Some(old) = session.take() {
            old.0.cancel.store(true, Ordering::Release);
        }
    }
}

pub fn unregister(label: &str) {
    let s = state();
    s.targets.lock().unwrap().remove(label);
    s.shown.lock().unwrap().remove(label);
    s.click_through.lock().unwrap().remove(label);
    let mut hover = s.hover.lock().unwrap();
    if hover.as_ref().is_some_and(|(owner, _)| owner == label) {
        *hover = None;
    }
}

fn ensure_poller() {
    let s = state();
    if s.stopped.load(Ordering::Acquire) || s.poller_running.swap(true, Ordering::AcqRel) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(33));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut retries = HashMap::<String, (bool, Instant)>::new();
        loop {
            tick.tick().await;
            if s.stopped.load(Ordering::Acquire) {
                break;
            }
            let active_hosts: HashMap<String, Vec<Target>> = {
                let shown = s.shown.lock().unwrap();
                let targets = s.targets.lock().unwrap();
                targets
                    .iter()
                    .filter(|(label, _)| {
                        shown.get(*label).copied().unwrap_or(false)
                    })
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            };
            let active_session = s.session.lock().unwrap().clone();
            if active_hosts.is_empty() && active_session.is_none() {
                break;
            }
            let Some(app) = app_handle() else {
                break;
            };
            let pos = app.cursor_position().ok();
            if let (Some(session), Some(pos)) = (&active_session, &pos) {
                *session.0.point.lock().unwrap() = (pos.x, pos.y);
            }
            let mut hovered: Option<(String, String)> = None;
            let drag_owner = active_session.as_ref().map(|q| q.0.owner.as_str());
            for (label, list) in &active_hosts {
                let top_hit = list
                    .iter()
                    .filter(|target| pos.as_ref().is_some_and(|pos| target.contains(pos.x, pos.y)))
                    .max_by_key(|target| target.z);
                if let Some(hit) = top_hit {
                    if hit.widget_id != "menu" {
                        hovered = Some((hit.owner.clone(), hit.widget_id.clone()));
                    }
                }
                let should_ignore = top_hit.is_none() && drag_owner != Some(label.as_str());
                if s.click_through.lock().unwrap().get(label) != Some(&should_ignore) {
                    if retries.get(label).is_some_and(|(wanted, until)| *wanted == should_ignore && Instant::now() < *until) {
                        continue;
                    }
                    let applied = app.get_webview_window(label)
                        .is_some_and(|w| apply_click_through(&w, should_ignore).is_ok());
                    if !applied {
                        retries.insert(label.clone(), (should_ignore, Instant::now() + Duration::from_millis(150)));
                        continue;
                    }
                }
                retries.remove(label);
                if list.is_empty() && should_ignore {
                    let mut targets = s.targets.lock().unwrap();
                    if targets.get(label).is_some_and(Vec::is_empty) { targets.remove(label); }
                }
            }
            retries.retain(|id, _| active_hosts.contains_key(id));
            *s.hover.lock().unwrap() = hovered;
        }
        s.poller_running.store(false, Ordering::Release);
        let still_needed = {
            let shown = s.shown.lock().unwrap();
            let targets = s.targets.lock().unwrap();
            !s.stopped.load(Ordering::Acquire)
                && targets
                    .iter()
                    .any(|(label, _)| shown.get(label).copied().unwrap_or(false))
        };
        if still_needed {
            ensure_poller();
        }
    });
}

pub fn hover_target() -> Option<(String, String)> {
    state().hover.lock().unwrap().clone()
}

pub fn candidate(owner: &str) -> bool {
    state()
        .session
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|session| {
            session.0.owner == owner
                && session.0.down.load(Ordering::Acquire)
                && !session.0.cancel.load(Ordering::Acquire)
        })
}

pub fn begin_pointer(owner: &str, widget_id: &str) -> Option<PointerSession> {
    let app = app_handle()?;
    let pos = app.cursor_position().ok()?;
    let s = state();
    let token = s.next_token.fetch_add(1, Ordering::AcqRel);
    let session = PointerSession(Arc::new(SessionInner {
        token,
        owner: owner.to_owned(),
        widget_id: widget_id.to_owned(),
        down: AtomicBool::new(true),
        cancel: AtomicBool::new(false),
        held: AtomicBool::new(true),
        point: Mutex::new((pos.x, pos.y)),
    }));
    let mut slot = s.session.lock().unwrap();
    if let Some(old) = slot.replace(session.clone()) {
        old.0.cancel.store(true, Ordering::Release);
    }
    drop(slot);
    if let Some(window) = app.get_webview_window(owner) {
        let _ = apply_click_through(&window, false);
    }
    ensure_poller();
    Some(session)
}

pub fn update_pointer(widget_id: &str) {
    let Some(app) = app_handle() else { return };
    let Ok(pos) = app.cursor_position() else { return };
    let s = state();
    if let Some(session) = s.session.lock().unwrap().as_ref() {
        if session.0.widget_id == widget_id {
            *session.0.point.lock().unwrap() = (pos.x, pos.y);
        }
    }
}

pub fn finish_pointer(widget_id: &str, commit: bool) {
    let s = state();
    if let Some(session) = s.session.lock().unwrap().as_ref() {
        if session.0.widget_id == widget_id {
            if let Some(app) = app_handle() {
                if let Ok(pos) = app.cursor_position() {
                    *session.0.point.lock().unwrap() = (pos.x, pos.y);
                }
            }
            if !commit {
                session.0.cancel.store(true, Ordering::Release);
            }
            session.0.down.store(false, Ordering::Release);
        }
    }
}

pub fn project(g: &Geometry, fit: bool) -> Option<(Display, PixelRect)> {
    project_on(g, fit, &displays())
}

pub fn project_on(g: &Geometry, fit: bool, screens: &[Display]) -> Option<(Display, PixelRect)> {
    let screen = screens.iter().find(|s| s.id == g.monitor)?.clone();
    let actual = if fit {
        g.fit(
            screen.w as f64 / screen.scale,
            screen.h as f64 / screen.scale,
        )
    } else {
        g.clone()
    };
    let r = PixelRect {
        x: screen.x as f64 + actual.x * screen.scale,
        y: screen.y as f64 + actual.y * screen.scale,
        width: actual.actual_width() * screen.scale,
        height: actual.height() * screen.scale,
    };
    Some((screen, r))
}

pub fn fit_geometry(g: &Geometry) -> Result<Geometry> {
    g.validate()?;
    let (s, r) = project(g, true).ok_or_else(|| error("display"))?;
    Ok(Geometry {
        grid: g.grid.clone(),
        size: g.size,
        monitor: s.id,
        x: (r.x - s.x as f64) / s.scale,
        y: (r.y - s.y as f64) / s.scale,
        width: if g.grid.is_some() {
            g.width
        } else if g.size == crate::preferences::CardSize::Large {
            (r.width / s.scale - 12.) / 2.
        } else {
            r.width / s.scale
        },
    })
}

#[derive(Clone)]
pub struct Gesture {
    base_width: f64,
    start: (f64, f64),
    rect: PixelRect,
    scale: f64,
    size: crate::preferences::CardSize,
    session: Option<PointerSession>,
    preview: Option<PixelRect>,
    topology: String,
    monitor: String,
}

pub fn begin(geometry: &Geometry, kind: &str) -> Result<Gesture> {
    if kind != "move" {
        return Err(AppError::invalid("无效的组件手势。"));
    }
    let start = app_handle()
        .and_then(|app| app.cursor_position().ok())
        .map(|p| (p.x, p.y))
        .ok_or_else(|| error("cursor"))?;
    let (screen, rect) = project(geometry, true).ok_or_else(|| error("display"))?;
    Ok(Gesture {
        base_width: geometry.width,
        start,
        rect,
        scale: screen.scale,
        size: geometry.size,
        session: None,
        preview: None,
        topology: topology(),
        monitor: geometry.monitor.clone(),
    })
}

pub fn activate_native(g: &mut Gesture, session: &PointerSession) -> bool {
    g.start = session.point();
    g.session = Some(session.clone());
    !session.0.cancel.load(Ordering::Acquire)
}

pub fn cancel_native(token: u64) {
    let s = state();
    let mut slot = s.session.lock().unwrap();
    if slot.as_ref().is_some_and(|active| active.0.token == token) {
        if let Some(old) = slot.take() {
            old.0.cancel.store(true, Ordering::Release);
            old.0.down.store(false, Ordering::Release);
        }
    }
}

pub fn gesture_base_width(g: &Gesture) -> f64 {
    g.base_width
}

pub fn gesture_scale(g: &Gesture) -> f64 {
    g.scale
}

pub fn gesture_sequence(g: &Gesture) -> u64 {
    g.session.as_ref().map(|s| s.token()).unwrap_or(0)
}

pub fn gesture_preview(g: &Gesture) -> Option<PixelRect> {
    g.preview
}

fn gesture_point(g: &Gesture) -> Option<(f64, f64)> {
    if let Some(session) = &g.session {
        if session.0.down.load(Ordering::Acquire) {
            if let Some(pos) = app_handle().and_then(|app| app.cursor_position().ok()) {
                let point = (pos.x, pos.y);
                *session.0.point.lock().unwrap() = point;
                return Some(point);
            }
        }
        return Some(session.point());
    }
    app_handle()?
        .cursor_position()
        .ok()
        .map(|p| (p.x, p.y))
}

pub fn grid_movement(
    g: &mut Gesture,
    layout: &crate::widget_layout::Layout,
    screens: &[Display],
) -> Result<Geometry> {
    let (px, py) = gesture_point(g).ok_or_else(AppError::stale)?;
    if format!("{:?}", screens) != g.topology {
        return Err(AppError::new(
            "desktopTopologyChanged",
            "显示配置已变化，已取消本次拖动。",
            false,
        ));
    }
    let pointed = screens.iter().find(|s| {
        let r = s.full;
        px >= r.x
            && px < r.x + r.width
            && py >= r.y
            && py < r.y + r.height
            && layout.display(&s.id).enabled
    });
    let screen = pointed
        .or_else(|| screens.iter().find(|s| s.id == g.monitor))
        .filter(|s| layout.display(&s.id).enabled)
        .ok_or_else(AppError::stale)?;
    g.monitor = screen.id.clone();
    let grid = super::super::Widgets::grid_for(layout, screen)?;
    let mut physical = PixelRect {
        x: px - (g.start.0 - g.rect.x),
        y: py - (g.start.1 - g.rect.y),
        ..g.rect
    };
    if pointed.is_none() {
        let r = screen.rect();
        physical.x = physical
            .x
            .clamp(r.x, r.x + (r.width - physical.width).max(0.));
        physical.y = physical
            .y
            .clamp(r.y, r.y + (r.height - physical.height).max(0.));
    } else {
        let work = screen.rect();
        let full = screen.full;
        let neighbors: Vec<_> = screens
            .iter()
            .filter(|s| s.id != screen.id && layout.display(&s.id).enabled)
            .collect();
        let vertical_overlap = |s: &&Display| {
            physical.y < s.full.y + s.full.height && physical.y + physical.height > s.full.y
        };
        let left = neighbors
            .iter()
            .filter(|s| vertical_overlap(s))
            .any(|s| (s.full.x + s.full.width - full.x).abs() <= 1.);
        let right = neighbors
            .iter()
            .filter(|s| vertical_overlap(s))
            .any(|s| (s.full.x - full.x - full.width).abs() <= 1.);
        if !left {
            physical.x = physical.x.max(work.x);
        }
        if !right {
            physical.x = physical
                .x
                .min(work.x + (work.width - physical.width).max(0.));
        }
        let horizontal_overlap = |s: &&Display| {
            physical.x < s.full.x + s.full.width && physical.x + physical.width > s.full.x
        };
        let top = neighbors
            .iter()
            .filter(|s| horizontal_overlap(s))
            .any(|s| (s.full.y + s.full.height - full.y).abs() <= 1.);
        let bottom = neighbors
            .iter()
            .filter(|s| horizontal_overlap(s))
            .any(|s| (s.full.y - full.y - full.height).abs() <= 1.);
        if !top {
            physical.y = physical.y.max(work.y);
        }
        if !bottom {
            physical.y = physical
                .y
                .min(work.y + (work.height - physical.height).max(0.));
        }
    }
    let mut next = grid.geometry(&screen.id, grid.nearest(g.size, 0., 0.));
    next.x = (physical.x - screen.x as f64) / screen.scale;
    next.y = (physical.y - screen.y as f64) / screen.scale;
    g.preview = Some(physical);
    Ok(next)
}

pub fn drop_allowed(g: &Gesture) -> bool {
    gesture_point(g).is_some()
}
