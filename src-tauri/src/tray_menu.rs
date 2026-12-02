use crate::{
    app_runtime::Runtime,
    error::{AppError, Result},
};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Manager, WebviewWindow, Window, WindowEvent};

const PREFIX: &str = "tray-menu-";
static REQUEST: AtomicU64 = AtomicU64::new(0);

fn close_windows(app: &AppHandle) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(PREFIX) {
            let _ = window.destroy();
        }
    }
}

pub(crate) fn dismiss(app: &AppHandle) {
    REQUEST.fetch_add(1, Ordering::AcqRel);
    close_windows(app);
}

pub(crate) fn event(window: &Window, event: &WindowEvent) -> bool {
    if !window.label().starts_with(PREFIX) {
        return false;
    }
    if matches!(event, WindowEvent::Focused(false)) && window.is_visible().unwrap_or(false) {
        let _ = window.destroy();
    }
    true
}

pub(crate) fn guard(
    handler: impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    move |invoke| {
        if invoke.message.webview_ref().label().starts_with(PREFIX)
            && invoke.message.command() != "tray_menu_action"
        {
            invoke
                .resolver
                .reject(AppError::invalid("此窗口无法执行该操作。"));
            return true;
        }
        handler(invoke)
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Action {
    Open,
    Monitor,
    Settings,
    Exit,
    Dismiss,
}

#[tauri::command]
pub(crate) fn tray_menu_action(window: WebviewWindow, action: Action) -> Result<()> {
    let request = window
        .label()
        .strip_prefix(PREFIX)
        .and_then(|generation| generation.parse::<u64>().ok());
    if request != Some(REQUEST.load(Ordering::Acquire)) || !window.is_visible().unwrap_or(false) {
        return Err(AppError::stale());
    }
    let app = window.app_handle();
    dismiss(app);
    match action {
        Action::Open => Runtime::show(app, "open"),
        Action::Monitor => Runtime::show(app, "monitor"),
        Action::Settings => Runtime::show(app, "settings"),
        Action::Exit => Runtime::quit(app),
        Action::Dismiss => {}
    }
    Ok(())
}

#[cfg(windows)]
use tauri::{
    PhysicalPosition, PhysicalRect, PhysicalSize, WebviewUrl, WebviewWindowBuilder, menu::Menu,
    webview::PageLoadEvent,
};

#[cfg(windows)]
const WIDTH: f64 = 212.0;
#[cfg(windows)]
const HEIGHT: f64 = 175.0;
#[cfg(windows)]
static CREATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(windows)]
pub(crate) fn show(app: &AppHandle, cursor: PhysicalPosition<f64>, fallback: Menu<tauri::Wry>) {
    let request = REQUEST.fetch_add(1, Ordering::AcqRel) + 1;
    let app = app.clone();
    // WebView2 creation must be outside the native tray window procedure.
    tauri::async_runtime::spawn(async move {
        let _creation = CREATION.lock().await;
        if request != REQUEST.load(Ordering::Acquire) || app.state::<Runtime>().is_exiting() {
            return;
        }
        close_windows(&app);
        if open(&app, cursor, request, fallback.clone()).is_err() {
            show_fallback(&app, &fallback, request);
        }
    });
}

#[cfg(windows)]
fn show_fallback(app: &AppHandle, menu: &Menu<tauri::Wry>, request: u64) {
    if request == REQUEST.load(Ordering::Acquire) && !app.state::<Runtime>().is_exiting() {
        if let Some(main) = app.get_webview_window("main") {
            let _ = main.popup_menu(menu);
        }
    }
}

#[cfg(windows)]
fn open(
    app: &AppHandle,
    cursor: PhysicalPosition<f64>,
    request: u64,
    fallback: Menu<tauri::Wry>,
) -> Result<()> {
    let display = app
        .monitor_from_point(cursor.x, cursor.y)
        .map_err(crate::app_settings::storage)?
        .ok_or_else(AppError::stale)?;
    let (position, size) = placement(cursor, display.work_area(), display.scale_factor());
    WebviewWindowBuilder::new(
        app,
        format!("{PREFIX}{request}"),
        WebviewUrl::App("tray-menu.html".into()),
    )
    .title("米家 Desktop 托盘菜单")
    .inner_size(WIDTH, HEIGHT)
    .visible(false)
    .focused(false)
    .decorations(false)
    .transparent(true)
    .background_color(tauri::webview::Color(0, 0, 0, 0))
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .on_page_load(move |window, event| {
        if event.event() != PageLoadEvent::Finished {
            return;
        }
        let app = window.app_handle();
        if request != REQUEST.load(Ordering::Acquire) || app.state::<Runtime>().is_exiting() {
            let _ = window.destroy();
            return;
        }
        if window
            .set_position(position)
            .and_then(|_| window.set_size(size))
            .and_then(|_| window.show())
            .and_then(|_| window.set_focus())
            .is_err()
        {
            let _ = window.destroy();
            let app = app.clone();
            let fallback = fallback.clone();
            tauri::async_runtime::spawn(async move {
                show_fallback(&app, &fallback, request);
            });
        }
    })
    .build()
    .map_err(crate::app_settings::storage)?;
    Ok(())
}

#[cfg(windows)]
fn placement(
    cursor: PhysicalPosition<f64>,
    work: &PhysicalRect<i32, u32>,
    scale: f64,
) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
    let width = ((WIDTH * scale).round() as u32).clamp(1, work.size.width.max(1));
    let height = ((HEIGHT * scale).round() as u32).clamp(1, work.size.height.max(1));
    let left = work.position.x;
    let top = work.position.y;
    let max_x = left + (work.size.width.max(1) - width) as i32;
    let max_y = top + (work.size.height.max(1) - height) as i32;
    let gap = (4.0 * scale).round() as i32;
    let x =
        (cursor.x.round() as i32 - width as i32 + (8.0 * scale).round() as i32).clamp(left, max_x);
    let y = cursor.y.round() as i32;
    let above = y - height as i32 - gap;
    let below = y + gap;
    let y = if above >= top { above } else { below }.clamp(top, max_y);
    (
        PhysicalPosition::new(x, y),
        PhysicalSize::new(width, height),
    )
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn tray_menu_fits_taskbar_edges_and_negative_monitor_coordinates() {
        let work = PhysicalRect {
            position: PhysicalPosition::new(-1920, -100),
            size: PhysicalSize::new(1920, 1040),
        };
        let (bottom, size) = placement(PhysicalPosition::new(-10.0, 975.0), &work, 1.5);
        assert_eq!(size, PhysicalSize::new(318, 263));
        assert_eq!(bottom, PhysicalPosition::new(-318, 677));
        let (top, _) = placement(PhysicalPosition::new(-1914.0, -125.0), &work, 1.5);
        assert_eq!(top, PhysicalPosition::new(-1920, -100));
    }
}
