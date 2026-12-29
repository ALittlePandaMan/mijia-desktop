use crate::{
    app_settings::{AppSettings, DesktopOption, Store},
    detached_monitor::DetachedMonitor,
    error::Result,
    mcp::transport,
    state::AppState,
};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tauri::{Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;

#[cfg(windows)]
pub(crate) mod startup_migration;
pub struct Runtime {
    pub settings: Arc<Store>,
    pub mcp: Arc<transport::Manager>,
    exiting: AtomicBool,
    pub monitor: AtomicBool,
    pub(crate) detached_monitor: DetachedMonitor,
    hidden: AtomicBool,
    silent_startup: bool,
    startup_monitor: Mutex<StartupMonitor>,
    power: Mutex<Option<PowerRequest>>,
}

#[derive(Default)]
struct StartupMonitor {
    first_document_seen: bool,
    cancelled: bool,
    pending: Option<String>,
    admitted: Option<String>,
}

impl StartupMonitor {
    fn bootstrap(&mut self, silent: bool) -> Value {
        let first = !std::mem::replace(&mut self.first_document_seen, true);
        if first && !silent && !self.cancelled {
            self.pending = Some(uuid::Uuid::new_v4().to_string());
        } else {
            self.cancel();
        }
        json!({"reveal": first && !silent, "startupMonitorTicket": self.pending.as_deref()})
    }

    fn claim(&mut self, ticket: &str) -> bool {
        if self.pending.as_deref() != Some(ticket) {
            return false;
        }
        self.admitted = self.pending.take();
        true
    }

    fn cancel(&mut self) {
        self.cancelled = true;
        self.pending = None;
        self.admitted = None;
    }
}
impl Runtime {
    pub fn install(app: &tauri::AppHandle) -> Result<()> {
        crate::desktop_idle::Idle::install(app);
        let settings = Arc::new(Store::new()?);
        let pending_update = crate::app_update::result::read().ok().flatten().is_some();
        let silent_startup =
            !pending_update && silent_startup(settings.desktop_options(), std::env::args_os().skip(1));
        let mcp = Self::manage(app, settings, silent_startup);
        crate::resources::Resources::install(app);
        let _ = rustls::crypto::ring::default_provider().install_default();
        if app.autolaunch().is_enabled().unwrap_or(false) {
            let _ = app.autolaunch().enable();
        }
        crate::notifications::startup(app);
        tray(app).map_err(crate::app_settings::storage)?;
        tauri::async_runtime::spawn(async move {
            mcp.apply().await;
        });
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            let mut previous: Option<NativeWindowState> = None;
            let mut previous_detached: Option<(String, NativeWindowState)> = None;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                let rt = handle.state::<Runtime>();
                if rt.exiting.load(Ordering::Acquire) {
                    // A rejected installer handoff returns to this same runtime.
                    continue;
                }
                rt.mcp.engine.watch_account().await;
                let mut monitor_awake = false;
                if let Some(window) = handle.get_webview_window("main") {
                    let (state, fullscreen_visible) = window_state(&window, rt.hidden.load(Ordering::Acquire));
                    if previous != Some(state) {
                        let _ = handle.emit_to("main", "desktop-native-state", &state);
                        previous = Some(state);
                    }
                    monitor_awake = fullscreen_visible && rt.monitor.load(Ordering::Acquire);
                }
                if let Some(window) = rt.detached_monitor.label().and_then(|label| handle.get_webview_window(&label)) {
                    let (state, fullscreen_visible) = window_state(&window, false);
                    let unchanged = previous_detached
                        .as_ref()
                        .is_some_and(|(label, prev)| label == window.label() && *prev == state);
                    if !unchanged {
                        let _ = handle.emit_to(window.label(), "desktop-native-state", &state);
                        previous_detached = Some((window.label().to_owned(), state));
                    }
                    monitor_awake |= fullscreen_visible;
                }
                let awake = monitor_awake && rt.settings.get().keep_awake && desktop_unlocked();
                let mut power = rt.power.lock().unwrap();
                if awake && power.is_none() {
                    *power = PowerRequest::new();
                } else if !awake {
                    *power = None;
                }
            }
        });
        Ok(())
    }
    pub(crate) fn manage(app: &tauri::AppHandle, settings: Arc<Store>, silent_startup: bool) -> Arc<transport::Manager> {
        let mcp = transport::Manager::new(app.clone(), settings.clone());
        app.manage(Self {
            settings,
            mcp: mcp.clone(),
            exiting: AtomicBool::new(false),
            monitor: AtomicBool::new(false),
            detached_monitor: DetachedMonitor::default(),
            hidden: AtomicBool::new(silent_startup),
            silent_startup,
            startup_monitor: Mutex::new(StartupMonitor::default()),
            power: Mutex::new(None),
        });
        mcp
    }
    pub(crate) fn is_exiting(&self) -> bool {
        self.exiting.load(Ordering::Acquire)
    }
    pub(crate) fn claim_startup_monitor(&self, ticket: &str) -> bool {
        self.settings.get().startup_monitor && self.startup_monitor.lock().unwrap().claim(ticket)
    }
    pub(crate) fn startup_monitor_current(&self, ticket: &str) -> bool {
        self.startup_monitor.lock().unwrap().admitted.as_deref() == Some(ticket)
    }
    pub(crate) fn cancel_startup_monitor(&self) {
        self.startup_monitor.lock().unwrap().cancel();
    }
    pub(crate) fn main_document_loading(&self) {
        let mut startup = self.startup_monitor.lock().unwrap();
        if startup.first_document_seen {
            startup.cancel();
        }
    }
    pub fn show(app: &tauri::AppHandle, action: &str) {
        // Activation may run inside a native single-instance/tray callback.
        // Defer it so WebView2 is never reentered from that window procedure.
        let app = app.clone();
        let action = action.to_owned();
        tauri::async_runtime::spawn(async move {
            let _ = Self::show_async(&app, &action).await;
        });
    }
    pub(crate) async fn show_async(app: &tauri::AppHandle, action: &str) -> Result<()> {
        for _ in 0..250 {
            if app.try_state::<Self>().is_some()
                && app.try_state::<crate::desktop_idle::Idle>().is_some()
            {
                let rt = app.state::<Self>();
                if rt.is_exiting() {
                    return Err(crate::error::AppError::stale());
                }
                if matches!(action, "open" | "settings" | "monitor" | "notification") {
                    rt.cancel_startup_monitor();
                }
                if action == "monitor" {
                    if rt.detached_monitor.focus(app).is_some() { return Ok(()); }
                    if rt.settings.desktop_options().monitor_separate_window {
                        let state = app.state::<AppState>();
                        if let Ok(target) = state.monitor_tray_target(rt.settings.get().startup_home).await {
                            if matches!(Box::pin(rt.detached_monitor.open(app, target)).await, Ok(Some(_))) {
                                return Ok(());
                            }
                        }
                    }
                }
                crate::desktop_idle::Idle::show(app, action);
                return crate::desktop_idle::Idle::wait_awake(app).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        Err(crate::error::AppError::new(
            "windowUnavailable",
            "主窗口尚未就绪。",
            true,
        ))
    }
    pub(crate) fn show_resumed(app: &tauri::AppHandle, action: &str) {
        let Some(rt) = app.try_state::<Self>() else {
            return;
        };
        rt.hidden.store(false, Ordering::Release);
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            if crate::window_state::take_pending_maximize() {
                let _ = w.maximize();
            }
            let _ = w.set_focus();
        }
        let _ = app.emit("desktop-action", action);
    }

    pub(crate) async fn restore_focused_main(app: &tauri::AppHandle) -> bool {
        let Some(rt) = app.try_state::<Self>() else { return false; };
        let Some(window) = app.get_webview_window("main") else { return false; };
        let state = || window_state(&window, rt.hidden.load(Ordering::Acquire)).0;
        let foreground = |state: NativeWindowState| {
            !rt.is_exiting() && state.visible && !state.minimized
                && window.is_focused().unwrap_or(false) && desktop_unlocked()
        };
        if !foreground(state()) || !crate::desktop_idle::Idle::restore_focus(app).await {
            return false;
        }
        let current = state();
        if !foreground(current) {
            return false;
        }
        let _ = app.emit_to("main", "desktop-native-state", current);
        true
    }

    pub fn quit(app: &tauri::AppHandle) {
        Self::shutdown(app, false);
    }
    pub fn quit_for_update(app: &tauri::AppHandle) {
        Self::shutdown(app, true);
    }
    fn shutdown(app: &tauri::AppHandle, install_update: bool) {
        let rt = app.state::<Self>();
        if rt.exiting.swap(true, Ordering::AcqRel) {
            return;
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let rt = app.state::<Self>();
            let updates = app.state::<Arc<crate::app_update::Updates>>();
            if install_update {
                if let Err(error) = crate::notifications::before_update().await {
                    rt.exiting.store(false, Ordering::Release);
                    updates.install_failed(&app, &error);
                    Self::show(&app,"open");
                    return;
                }
            }

            // Both packages must be accepted before tearing down live sessions.
            if install_update {
                let handle = app.clone();
                let updater = updates.inner().clone();
                let handoff = tauri::async_runtime::spawn_blocking(move || updater.apply(&handle, true))
                    .await
                    .unwrap_or_else(|_| Err(crate::error::AppError::new("appUpdate", "更新助手启动失败。", true)));
                if let Err(error) = handoff {
                    crate::notifications::update_cancelled().await;
                    rt.exiting.store(false, Ordering::Release);
                    updates.install_failed(&app, &error);
                    Self::show(&app, "open");
                    return;
                }
            }
            *rt.power.lock().unwrap() = None;
            crate::window_state::save_now(&app);
            if let Some(v3) = app.try_state::<Arc<crate::plugin_v3::PluginV3Host>>() {
                v3.shutdown().await;
            }
            rt.mcp.stop().await;
            crate::camera_mini::shutdown(&app).await;
            rt.detached_monitor.shutdown(&app).await;
            crate::camera_gallery::reset();
            app.state::<AppState>().finish_camera_sessions().await;
            if let Some(widgets) = app.try_state::<Arc<crate::desktop_widgets::Widgets>>() {
                widgets.shutdown();
            }
            app.state::<Arc<crate::resources::Resources>>().stop();
            #[cfg(not(windows))]
            crate::notifications::shutdown().await;
            #[cfg(not(windows))]
            if install_update {
                app.request_restart();
                return;
            }
            app.exit(0);
        });
    }
    pub fn event(window: &tauri::Window, event: &tauri::WindowEvent) {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            crate::touch_window::forget(window.label());
        }
        let app = window.app_handle();
        let Some(rt) = app.try_state::<Self>() else {
            return;
        };
        if matches!(event, tauri::WindowEvent::Focused(true)) {
            if let Some(resources) = app.try_state::<Arc<crate::resources::Resources>>() {
                if window.label() == "main" {
                    // This callback can run inside the Win32 window procedure.
                    // The resource worker checks the restored HWND and resumes COM later.
                    resources.main_focused(app);
                } else {
                    resources.wake_hint();
                }
            }
        }
        if crate::camera_mini::is_mini(window.label()) {
            crate::camera_mini::window_event(app,window.label(),event);
            return;
        }
        if DetachedMonitor::is_label(window.label()) {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                rt.cancel_startup_monitor();
                rt.detached_monitor.destroyed(app, window.label());
                if rt.hidden.load(Ordering::Acquire) && !rt.keep_background(app) {
                    Self::quit(app);
                }
            }
            return;
        }
        if window.label() != "main" {
            return;
        }
        match event {
            tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                crate::window_state::schedule_save(app);
            }
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                crate::window_state::save_now(app);
                rt.cancel_startup_monitor();
                if rt.exiting.load(Ordering::Acquire) {
                    return;
                }
                if !rt.keep_background(app) {
                    Self::quit(app);
                    return;
                }
                if rt.hidden.swap(true, Ordering::AcqRel) {
                    return;
                }
                if rt.detached_monitor.label().is_none() {
                    *rt.power.lock().unwrap() = None;
                }
                let _ = app.emit("desktop-action", "background");
                let _ = window.hide();
                app.state::<Arc<crate::resources::Resources>>().wake_hint();
            }
            tauri::WindowEvent::Destroyed => {
                rt.cancel_startup_monitor();
                crate::camera_gallery::reset();
                rt.monitor.store(false, Ordering::Release);
                crate::desktop_idle::Idle::destroyed(app);
                app.state::<Arc<crate::resources::Resources>>().forget("main");
                app.state::<AppState>().stop_camera_sessions();
            }
            _ => {}
        }
    }
    fn keep_background(&self, app: &tauri::AppHandle) -> bool {
        self.settings.get().close_to_tray || self.detached_monitor.label().is_some()
            || app.try_state::<Arc<crate::desktop_widgets::Widgets>>().is_some_and(|w| w.has_pins())
    }
}

fn silent_startup(options: crate::app_settings::DesktopOptions, args: impl IntoIterator<Item = std::ffi::OsString>) -> bool {
    options.silent_autostart && args.into_iter().any(|arg| arg == "--autostart")
}

#[tauri::command]
pub fn desktop_bootstrap(window: tauri::WebviewWindow) -> Result<Value> {
    let runtime = main_runtime(&window)?;
    let mut start = runtime.startup_monitor.lock().unwrap().bootstrap(runtime.silent_startup);
    if start["reveal"] == true && crate::window_state::take_pending_maximize() {
        start["maximize"] = json!(true);
    }
    Ok(start)
}

#[tauri::command]
pub fn desktop_claim_startup_monitor(window: tauri::WebviewWindow, ticket: String) -> Result<bool> {
    Ok(main_runtime(&window)?.claim_startup_monitor(&ticket))
}

#[tauri::command]
pub fn desktop_cancel_startup_monitor(window: tauri::WebviewWindow) -> Result<()> {
    main_runtime(&window)?.cancel_startup_monitor();
    Ok(())
}

fn main_runtime(window: &tauri::WebviewWindow) -> Result<tauri::State<'_, Runtime>> {
    if window.label() != "main" {
        return Err(crate::error::AppError::stale());
    }
    Ok(window.state())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_monitor_is_admitted_once_and_reload_invalidates_old_work() {
        let mut startup = StartupMonitor::default();
        let boot = startup.bootstrap(false);
        let ticket = boot["startupMonitorTicket"].as_str().unwrap();
        assert_eq!(boot["reveal"], true);
        assert!(startup.claim(ticket));
        assert!(!startup.claim(ticket));
        assert_eq!(startup.bootstrap(false), json!({"reveal":false,"startupMonitorTicket":null}));
        assert!(startup.admitted.is_none());
    }

    #[test]
    fn silent_start_and_explicit_cancellation_cannot_grant_a_ticket() {
        let mut silent = StartupMonitor::default();
        assert_eq!(silent.bootstrap(true), json!({"reveal":false,"startupMonitorTicket":null}));
        let mut startup = StartupMonitor::default();
        let boot = startup.bootstrap(false);
        startup.cancel();
        assert!(!startup.claim(boot["startupMonitorTicket"].as_str().unwrap()));
        assert!(startup.bootstrap(false)["startupMonitorTicket"].is_null());
    }

    #[test]
    fn silent_startup_requires_both_the_login_launch_flag_and_preference() {
        let enabled = crate::app_settings::DesktopOptions {
            silent_autostart: true,
            ..Default::default()
        };
        assert!(silent_startup(enabled, ["--autostart".into()]));
        assert!(!silent_startup(enabled, ["--manual".into()]));
        assert!(!silent_startup(Default::default(), ["--autostart".into()]));
        assert!(!silent_startup(enabled, ["--autostart=1".into()]));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
struct NativeWindowState {
    fullscreen: bool,
    minimized: bool,
    visible: bool,
}

fn window_state(window: &tauri::WebviewWindow, hidden: bool) -> (NativeWindowState, bool) {
    let fullscreen = window.is_fullscreen().unwrap_or(false);
    let minimized = window.is_minimized().unwrap_or(true);
    let visible = window.is_visible().unwrap_or(false) && !hidden;
    (
        NativeWindowState {
            fullscreen,
            minimized,
            visible,
        },
        fullscreen && visible && !minimized,
    )
}
fn tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::{
        menu::{Menu, MenuItem},
        tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    };
    let open = MenuItem::with_id(app, "open", "打开软件", true, None::<&str>)?;
    let monitor = MenuItem::with_id(app, "monitor", "进入监控", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "设置", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "exit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &monitor, &settings, &exit])?;
    let mut builder = TrayIconBuilder::with_id("mijia-main")
        .tooltip("米家Desktop")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "exit" => Runtime::quit(app),
            action @ ("open" | "monitor" | "settings") => Runtime::show(app, action),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } => Runtime::show(tray.app_handle(), "open"),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}
#[tauri::command]
pub async fn application_settings(app: tauri::AppHandle) -> Result<Value> {
    let rt = app.state::<Runtime>();
    Ok(
        json!({"settings":rt.settings.get(),"desktopOptions":rt.settings.desktop_options(),"autostart":app.autolaunch().is_enabled().map_err(crate::app_settings::storage)?,"scope":app.state::<AppState>().account_scope().await.ok(),"mcpStatus":rt.mcp.status(),"update":app.state::<Arc<crate::app_update::Updates>>().status()}),
    )
}
#[tauri::command]
pub async fn change_desktop_option(app: tauri::AppHandle, option: DesktopOption, enabled: bool) -> Result<Value> {
    let runtime = app.state::<Runtime>();
    runtime.settings.change_desktop_option(option, enabled)?;
    if matches!(option, DesktopOption::MonitorSplitLenses) {
        if let Some(label) = runtime.detached_monitor.label() {
            let _ = app.emit_to(label.as_str(), "desktop-monitor-split-lenses", enabled);
        }
    }
    application_settings(app).await
}
#[tauri::command]
pub async fn change_application_settings(
    app: tauri::AppHandle,
    value: AppSettings,
    autostart: Option<bool>,
) -> Result<Value> {
    value.validate()?;
    let rt = app.state::<Runtime>();
    let before = rt.settings.get();
    rt.mcp.engine.validate_settings(&before, &value).await?;
    let previous_autostart = app
        .autolaunch()
        .is_enabled()
        .map_err(crate::app_settings::storage)?;
    if let Some(enabled) = autostart {
        if enabled {
            app.autolaunch().enable()
        } else {
            app.autolaunch().disable()
        }
        .map_err(crate::app_settings::storage)?;
    }
    if let Err(error) = rt.settings.save(value.clone()) {
        if autostart.is_some() {
            let _ = if previous_autostart {
                app.autolaunch().enable()
            } else {
                app.autolaunch().disable()
            };
        }
        return Err(error);
    }
    if before.mcp.excluded_homes != value.mcp.excluded_homes { rt.mcp.engine.stop().await; }
    if before.mcp.enabled != value.mcp.enabled || before.mcp.local_port != value.mcp.local_port {
        rt.mcp.apply().await;
    }
    application_settings(app.clone()).await
}
#[tauri::command]
pub async fn mcp_connection_config(app: tauri::AppHandle) -> Result<String> {
    let settings = app.state::<Runtime>().settings.get().mcp;
    let url = format!("http://127.0.0.1:{}/mcp", settings.local_port);
    serde_json::to_string_pretty(&json!({"mcpServers":{"mijia-desktop":{"url":url,"headers":{"Authorization":format!("Bearer {}",crate::local_secret::access_key()?)}}}})).map_err(crate::app_settings::storage)
}
#[tauri::command]
pub async fn mcp_rotate_key(app: tauri::AppHandle) -> Result<Value> {
    crate::local_secret::rotate_key()?;
    app.state::<Runtime>()
        .mcp
        .engine
        .key_epoch
        .fetch_add(1, Ordering::AcqRel);
    app.state::<Runtime>().mcp.apply().await;
    application_settings(app.clone()).await
}
#[cfg(windows)]
struct PowerRequest(usize);
#[cfg(windows)]
impl PowerRequest {
    fn new() -> Option<Self> {
        unsafe {
            use windows_sys::Win32::System::{Power::*, Threading::*};
            let mut reason = "米家Desktop 全屏监控\0".encode_utf16().collect::<Vec<_>>();
            let context = REASON_CONTEXT {
                Version: 0,
                Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                Reason: REASON_CONTEXT_0 {
                    SimpleReasonString: reason.as_mut_ptr(),
                },
            };
            let handle = PowerCreateRequest(&context);
            if handle.is_null() || handle as isize == -1 {
                return None;
            }
            if PowerSetRequest(handle, PowerRequestDisplayRequired) == 0
                || PowerSetRequest(handle, PowerRequestSystemRequired) == 0
            {
                windows_sys::Win32::Foundation::CloseHandle(handle);
                return None;
            }
            Some(Self(handle as usize))
        }
    }
}
#[cfg(windows)]
impl Drop for PowerRequest {
    fn drop(&mut self) {
        unsafe {
            use windows_sys::Win32::System::Power::*;
            PowerClearRequest(self.0 as _, PowerRequestDisplayRequired);
            PowerClearRequest(self.0 as _, PowerRequestSystemRequired);
            windows_sys::Win32::Foundation::CloseHandle(self.0 as _);
        }
    }
}
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn keep_awake_command(os: &str, pid: u32) -> Option<(&'static str, Vec<String>)> {
    match os {
        "macos" => Some((
            "/usr/bin/caffeinate",
            vec!["-d".into(), "-i".into(), "-w".into(), pid.to_string()],
        )),
        "linux" => Some((
            "systemd-inhibit",
            vec![
                "--what=idle".into(),
                "--who=mijia-desktop".into(),
                "--why=fullscreen-monitor".into(),
                "--mode=block".into(),
                "cat".into(),
            ],
        )),
        _ => None,
    }
}
#[cfg(target_os = "macos")]
struct PowerRequest(std::process::Child);
#[cfg(target_os = "macos")]
impl PowerRequest {
    fn new() -> Option<Self> {
        let (program, args) = keep_awake_command("macos", std::process::id())?;
        std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()
            .map(Self)
    }
}
#[cfg(target_os = "macos")]
impl Drop for PowerRequest {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[cfg(target_os = "linux")]
struct PowerRequest {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
}
#[cfg(target_os = "linux")]
impl PowerRequest {
    fn new() -> Option<Self> {
        let (program, args) = keep_awake_command("linux", std::process::id())?;
        let mut child = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take();
        Some(Self { child, stdin })
    }
}
#[cfg(target_os = "linux")]
impl Drop for PowerRequest {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
struct PowerRequest;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
impl PowerRequest {
    fn new() -> Option<Self> {
        None
    }
}
#[cfg(test)]
#[test]
fn unix_keep_awake_commands_bind_session_lifetime() {
    let (mac_prog, mac_args) = keep_awake_command("macos", 4242).unwrap();
    assert_eq!(mac_prog, "/usr/bin/caffeinate");
    assert_eq!(mac_args, vec!["-d", "-i", "-w", "4242"]);

    let (linux_prog, linux_args) = keep_awake_command("linux", 4242).unwrap();
    assert_eq!(linux_prog, "systemd-inhibit");
    assert!(linux_args.contains(&"--what=idle".to_string()));
    assert!(linux_args.contains(&"--mode=block".to_string()));
    assert_eq!(linux_args.last().map(String::as_str), Some("cat"));

    assert_eq!(keep_awake_command("windows", 1), None);
}
#[cfg(windows)]
pub(crate) fn desktop_unlocked() -> bool {
    unsafe {
        use windows_sys::Win32::System::StationsAndDesktops::*;
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            false
        } else {
            CloseDesktop(desktop);
            true
        }
    }
}
#[cfg(not(windows))]
pub(crate) fn desktop_unlocked() -> bool {
    true
}
