//! Persist main window monitor, position, size and maximized state across restarts,
//! and place secondary windows on the active monitor's work area without going offscreen.
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow};

const FILE_NAME: &str = "main-window-state-v1.json";
const MIN_WIDTH: f64 = 480.0;
const MIN_HEIGHT: f64 = 420.0;
const DEFAULT_WIDTH: f64 = 1280.0;
const DEFAULT_HEIGHT: f64 = 720.0;
const MAX_FILE_BYTES: u64 = 64 * 1024;
const SAVE_DEBOUNCE_MS: u64 = 350;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MainWindowPlacement {
    pub display: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor_x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor_y: Option<i32>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MonitorRect {
    pub name: String,
    pub origin_x: i32,
    pub origin_y: i32,
    pub work_width: i32,
    pub work_height: i32,
    pub scale: f64,
    pub primary: bool,
}

impl MonitorRect {
    pub(crate) fn from_tauri(monitor: &Monitor, primary: bool) -> Self {
        let work = monitor.work_area();
        Self {
            name: monitor.name().cloned().unwrap_or_default(),
            origin_x: work.position.x,
            origin_y: work.position.y,
            work_width: work.size.width as i32,
            work_height: work.size.height as i32,
            scale: monitor.scale_factor(),
            primary,
        }
    }
}

#[derive(Default)]
struct Tracker {
    last_normal: Option<MainWindowPlacement>,
    pending_maximize: bool,
}

static TRACKER: OnceLock<Mutex<Tracker>> = OnceLock::new();
static SAVE_PENDING: AtomicBool = AtomicBool::new(false);
static SAVE_REVISION: AtomicU64 = AtomicU64::new(0);
static FILE_LOCK: Mutex<()> = Mutex::new(());

fn tracker() -> &'static Mutex<Tracker> {
    TRACKER.get_or_init(Default::default)
}

fn storage_path() -> Option<PathBuf> {
    Some(crate::app_settings::directory().ok()?.join(FILE_NAME))
}

fn load_saved() -> Option<MainWindowPlacement> {
    let path = storage_path()?;
    let meta = std::fs::metadata(&path).ok()?;
    if meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn persist_saved(placement: &MainWindowPlacement, revision: u64) {
    let Ok(_guard) = FILE_LOCK.lock() else { return };
    // A delayed background write must not undo a more recent close or move.
    if SAVE_REVISION.load(Ordering::Acquire) != revision {
        return;
    }
    let Some(path) = storage_path() else { return };
    if let Ok(bytes) = serde_json::to_vec(placement) {
        let _ = crate::app_settings::atomic_write(&path, &bytes);
    }
}

fn distance(a: (i32, i32), b: (i32, i32)) -> i64 {
    (i64::from(a.0) - i64::from(b.0)).abs() + (i64::from(a.1) - i64::from(b.1)).abs()
}

fn contains_point(monitor: &MonitorRect, x: i32, y: i32) -> bool {
    x >= monitor.origin_x
        && x < monitor.origin_x.saturating_add(monitor.work_width.max(1))
        && y >= monitor.origin_y
        && y < monitor.origin_y.saturating_add(monitor.work_height.max(1))
}

pub(crate) fn select_monitor(
    monitors: &[MonitorRect],
    saved: &MainWindowPlacement,
) -> Option<usize> {
    if monitors.is_empty() {
        return None;
    }
    if !saved.display.is_empty() {
        let matches: Vec<usize> = monitors
            .iter()
            .enumerate()
            .filter(|(_, m)| m.name == saved.display)
            .map(|(i, _)| i)
            .collect();
        if matches.len() == 1 {
            return Some(matches[0]);
        }
        if matches.len() > 1 {
            if let (Some(mx), Some(my)) = (saved.monitor_x, saved.monitor_y) {
                return matches
                    .into_iter()
                    .min_by_key(|&i| distance((monitors[i].origin_x, monitors[i].origin_y), (mx, my)));
            }
            return Some(matches[0]);
        }
    }
    if let (Some(mx), Some(my)) = (saved.monitor_x, saved.monitor_y) {
        if let Some(index) = monitors
            .iter()
            .position(|m| m.origin_x == mx && m.origin_y == my)
        {
            return Some(index);
        }
        if let Some(index) = monitors.iter().position(|m| contains_point(m, mx, my)) {
            return Some(index);
        }
    }
    monitors
        .iter()
        .position(|m| m.primary)
        .or(Some(0))
}

pub(crate) fn fit_main_bounds(
    saved: &MainWindowPlacement,
    monitor: &MonitorRect,
) -> (i32, i32, u32, u32) {
    let scale = if monitor.scale.is_finite() && monitor.scale >= 0.5 {
        monitor.scale
    } else {
        1.0
    };
    let max_w = monitor.work_width.max(1);
    let max_h = monitor.work_height.max(1);
    let min_w = ((MIN_WIDTH * scale).round() as i32).clamp(1, max_w);
    let min_h = ((MIN_HEIGHT * scale).round() as i32).clamp(1, max_h);
    let raw_w = if saved.width.is_finite() && saved.width > 0.0 {
        saved.width
    } else {
        DEFAULT_WIDTH
    };
    let raw_h = if saved.height.is_finite() && saved.height > 0.0 {
        saved.height
    } else {
        DEFAULT_HEIGHT
    };
    let width = ((raw_w * scale).round() as i32).clamp(min_w, max_w);
    let height = ((raw_h * scale).round() as i32).clamp(min_h, max_h);
    let rel_x = if saved.x.is_finite() {
        (saved.x * scale).round() as i32
    } else {
        (max_w - width) / 2
    };
    let rel_y = if saved.y.is_finite() {
        (saved.y * scale).round() as i32
    } else {
        (max_h - height) / 2
    };
    let x = monitor.origin_x.saturating_add(rel_x.clamp(0, (max_w - width).max(0)));
    let y = monitor.origin_y.saturating_add(rel_y.clamp(0, (max_h - height).max(0)));
    (x, y, width as u32, height as u32)
}

pub(crate) fn center_on_monitor(
    width_logical: f64,
    height_logical: f64,
    monitor: &MonitorRect,
) -> (i32, i32, u32, u32) {
    let scale = if monitor.scale.is_finite() && monitor.scale >= 0.5 {
        monitor.scale
    } else {
        1.0
    };
    let max_w = monitor.work_width.max(1);
    let max_h = monitor.work_height.max(1);
    let width = ((width_logical * scale).round() as i32).clamp(1, max_w);
    let height = ((height_logical * scale).round() as i32).clamp(1, max_h);
    let x = monitor.origin_x.saturating_add(((max_w - width) / 2).max(0));
    let y = monitor.origin_y.saturating_add(((max_h - height) / 2).max(0));
    (x, y, width as u32, height as u32)
}

fn collect_monitors(window: &WebviewWindow) -> Vec<MonitorRect> {
    let primary = window.primary_monitor().ok().flatten();
    let Ok(monitors) = window.available_monitors() else {
        return Vec::new();
    };
    monitors
        .iter()
        .map(|monitor| {
            let is_primary = primary.as_ref().is_some_and(|p| {
                p.position() == monitor.position()
                    && p.size() == monitor.size()
                    && p.name() == monitor.name()
            });
            MonitorRect::from_tauri(monitor, is_primary)
        })
        .collect()
}

/// Restore saved monitor, size and position for `"main"` while it is still hidden.
/// Maximized state is deferred until the window is actually revealed so silent startup
/// stays hidden and Windows never flashes a visible frame prematurely.
pub(crate) fn restore_main(window: &WebviewWindow) {
    let Some(saved) = load_saved() else { return };
    let monitors = collect_monitors(window);
    let Some(index) = select_monitor(&monitors, &saved) else { return };
    let target = &monitors[index];
    let (x, y, width, height) = fit_main_bounds(&saved, target);

    if let Ok(mut guard) = tracker().lock() {
        guard.last_normal = Some(MainWindowPlacement {
            maximized: false,
            ..saved.clone()
        });
        guard.pending_maximize = saved.maximized;
    }

    // Move first so mixed-DPI monitors adopt the target scale factor before sizing,
    // then re-apply position in case WM_DPICHANGED nudged the window origin.
    let _ = window.set_position(PhysicalPosition::new(x, y));
    let _ = window.set_size(PhysicalSize::new(width, height));
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

pub(crate) fn take_pending_maximize() -> bool {
    let Ok(mut guard) = tracker().lock() else {
        return false;
    };
    std::mem::take(&mut guard.pending_maximize)
}

fn capture_main(window: &WebviewWindow) -> Option<MainWindowPlacement> {
    if !window.is_visible().unwrap_or(false)
        || window.is_minimized().unwrap_or(true)
        || window.is_fullscreen().unwrap_or(true)
    {
        return None;
    }
    let monitor = window.current_monitor().ok().flatten()?;
    let scale = monitor.scale_factor();
    if !scale.is_finite() || scale < 0.5 {
        return None;
    }
    let work = monitor.work_area();
    let display = monitor.name().cloned().unwrap_or_default();
    if window.is_maximized().ok()? {
        let guard = tracker().lock().ok()?;
        // Keep the last non-maximized normal bounds so unmaximizing after restart
        // restores the user's preferred window size instead of full work area.
        let mut normal = guard.last_normal.clone().unwrap_or(MainWindowPlacement {
            display: display.clone(),
            monitor_x: Some(work.position.x),
            monitor_y: Some(work.position.y),
            x: 0.0,
            y: 0.0,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            maximized: false,
        });
        normal.display = display;
        normal.monitor_x = Some(work.position.x);
        normal.monitor_y = Some(work.position.y);
        normal.maximized = true;
        return Some(normal);
    }
    let pos = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    if size.width == 0 || size.height == 0 {
        return None;
    }
    let placement = MainWindowPlacement {
        display,
        monitor_x: Some(work.position.x),
        monitor_y: Some(work.position.y),
        x: (f64::from(pos.x) - f64::from(work.position.x)) / scale,
        y: (f64::from(pos.y) - f64::from(work.position.y)) / scale,
        width: size.width as f64 / scale,
        height: size.height as f64 / scale,
        maximized: false,
    };
    // A Tauri geometry getter can wait for the window thread. Never hold the
    // tracker during a query: CloseRequested also captures on that thread.
    tracker().lock().ok()?.last_normal = Some(placement.clone());
    Some(placement)
}

pub(crate) fn save_now(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    if let Some(placement) = capture_main(&window) {
        let revision = SAVE_REVISION.fetch_add(1, Ordering::AcqRel) + 1;
        persist_saved(&placement, revision);
    }
}

pub(crate) fn schedule_save(app: &AppHandle) {
    if SAVE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(SAVE_DEBOUNCE_MS)).await;
        // Capture on the event loop, ordered with moves and CloseRequested.
        // Keep periodic file writes off the event loop.
        let handle = app.clone();
        if app.run_on_main_thread(move || {
            SAVE_PENDING.store(false, Ordering::Release);
            let Some(window) = handle.get_webview_window("main") else { return };
            if let Some(placement) = capture_main(&window) {
                let revision = SAVE_REVISION.fetch_add(1, Ordering::AcqRel) + 1;
                tauri::async_runtime::spawn_blocking(move || persist_saved(&placement, revision));
            }
        }).is_err() {
            SAVE_PENDING.store(false, Ordering::Release);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(name: &str, x: i32, y: i32, w: i32, h: i32, scale: f64, primary: bool) -> MonitorRect {
        MonitorRect {
            name: name.into(),
            origin_x: x,
            origin_y: y,
            work_width: w,
            work_height: h,
            scale,
            primary,
        }
    }

    #[test]
    fn startup_can_explicitly_restore_maximized_main_without_toggling() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        assert_eq!(config["windows"], serde_json::json!(["main"]));
        assert!(config["permissions"].as_array().unwrap().iter()
            .any(|permission| permission == "core:window:allow-maximize"));
    }

    #[test]
    fn selects_exact_monitor_by_name_or_position_and_falls_back_to_primary() {
        let primary = monitor("DISPLAY1", 0, 0, 1920, 1040, 1.0, true);
        let side = monitor("DISPLAY2", 1920, 0, 2560, 1400, 1.25, false);
        let left = monitor("DISPLAY3", -1920, 0, 1920, 1040, 1.0, false);
        let all = [primary.clone(), side.clone(), left.clone()];

        let saved_side = MainWindowPlacement {
            display: "DISPLAY2".into(),
            monitor_x: Some(1920),
            monitor_y: Some(0),
            x: 120.0,
            y: 80.0,
            width: 1280.0,
            height: 720.0,
            maximized: false,
        };
        assert_eq!(select_monitor(&all, &saved_side), Some(1));

        // Disconnected DISPLAY2 falls back cleanly to primary monitor (index 0).
        let disconnected = [left.clone(), primary.clone()];
        let fallback_saved = MainWindowPlacement {
            display: "DISPLAY2".into(),
            monitor_x: Some(1920),
            monitor_y: Some(0),
            ..saved_side.clone()
        };
        assert_eq!(select_monitor(&disconnected, &fallback_saved), Some(1));

        // Duplicate monitor names disambiguate using saved monitor origin.
        let dup_a = monitor("DP-1", 0, 0, 1920, 1040, 1.0, true);
        let dup_b = monitor("DP-1", 1920, 0, 1920, 1040, 1.0, false);
        let saved_dup = MainWindowPlacement {
            display: "DP-1".into(),
            monitor_x: Some(1920),
            monitor_y: Some(0),
            ..saved_side
        };
        assert_eq!(select_monitor(&[dup_a, dup_b], &saved_dup), Some(1));
    }

    #[test]
    fn clamps_restored_bounds_and_handles_negative_coordinates_and_mixed_dpi() {
        let left_hidpi = monitor("DISPLAY3", -2560, 0, 2560, 1400, 1.5, false);
        let saved = MainWindowPlacement {
            display: "DISPLAY3".into(),
            monitor_x: Some(-2560),
            monitor_y: Some(0),
            x: 100.0,
            y: 60.0,
            width: 1200.0,
            height: 800.0,
            maximized: false,
        };
        assert_eq!(fit_main_bounds(&saved, &left_hidpi), (-2410, 90, 1800, 1200));

        // Oversized or offscreen placement is clamped safely inside the work area.
        let small = monitor("LAPTOP", 0, 0, 1366, 728, 1.0, true);
        let offscreen = MainWindowPlacement {
            display: "LAPTOP".into(),
            monitor_x: Some(0),
            monitor_y: Some(0),
            x: 5000.0,
            y: -400.0,
            width: 3000.0,
            height: 2000.0,
            maximized: false,
        };
        assert_eq!(fit_main_bounds(&offscreen, &small), (0, 0, 1366, 728));

        // Tiny or corrupt sizes respect the minimum logical bounds.
        let tiny = MainWindowPlacement {
            display: "LAPTOP".into(),
            monitor_x: None,
            monitor_y: None,
            x: f64::NAN,
            y: f64::INFINITY,
            width: 100.0,
            height: 50.0,
            maximized: true,
        };
        assert_eq!(fit_main_bounds(&tiny, &small), (443, 154, 480, 420));
    }

    #[test]
    fn centers_detached_monitor_inside_the_active_monitors_work_area() {
        let side = monitor("DISPLAY2", 1920, 40, 2560, 1400, 1.25, false);
        let (x, y, w, h) = center_on_monitor(1120.0, 670.0, &side);
        assert_eq!((w, h), (1400, 838));
        assert_eq!(x, 1920 + (2560 - 1400) / 2);
        assert_eq!(y, 40 + (1400 - 838) / 2);
    }
}
