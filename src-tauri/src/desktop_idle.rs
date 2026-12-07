//! Main WebView memory policy. Rust workers stay active; desktop hosts have their own policy.
use crate::{
    error::{AppError, Result},
    idle_policy::IdlePolicy,
};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use std::time::Instant;
use tauri::{Manager, WebviewWindow};
pub struct Idle {
    policy: Mutex<IdlePolicy>,
    started: Instant,
    waking: AtomicU64,
    next_wake: AtomicU64,
    awake: tokio::sync::Notify,
}
impl Idle {
    pub fn install(app: &tauri::AppHandle) {
        app.manage(Self {
            policy: Mutex::new(IdlePolicy::default()),
            started: Instant::now(),
            waking: AtomicU64::new(0),
            next_wake: AtomicU64::new(1),
            awake: tokio::sync::Notify::new(),
        });
    }
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
    pub fn observe(app: &tauri::AppHandle, visible: bool) {
        let idle = app.state::<Self>();
        if idle.waking.load(Ordering::Acquire) != 0 {
            return;
        }
        let (wake, attempt) = {
            let mut p = idle.policy.lock().unwrap();
            let wake = p.visibility(visible, idle.now());
            (wake, p.attempt(idle.now()))
        };
        if wake {
            resume(app, None);
        }
        if let Some(epoch) = attempt {
            suspend(app, epoch);
        }
    }
    pub(crate) fn needs_periodic_poll(app: &tauri::AppHandle) -> bool {
        let idle = app.state::<Self>();
        let p = idle.policy.lock().unwrap();
        p.hidden && !p.suspended && !p.unsupported
    }
    pub fn show(app: &tauri::AppHandle, action: &str) {
        let idle = app.state::<Self>();
        let ticket = idle.next_wake.fetch_add(1, Ordering::Relaxed);
        idle.waking.store(ticket, Ordering::Release);
        idle.policy.lock().unwrap().wake();
        if let Some(resources) = app.try_state::<std::sync::Arc<crate::resources::Resources>>() {
            resources.wake_hint();
        }
        resume(app, Some((ticket, action.into())));
    }
    pub fn status(&self) -> serde_json::Value {
        serde_json::to_value(&*self.policy.lock().unwrap()).unwrap_or_default()
    }
    pub async fn wait_awake(app: &tauri::AppHandle) -> Result<()> {
        let state = app.state::<Self>();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let notified = state.awake.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if state.waking.load(Ordering::Acquire) == 0 { break; }
                notified.await;
            }
        }).await.map_err(|_| AppError::new("windowUnavailable", "主窗口正在恢复。", true))?;
        if app.get_webview_window("main").is_none() {
            return Err(AppError::new("windowUnavailable", "主窗口不可用。", true));
        }
        Ok(())
    }
    pub(crate) fn destroyed(app: &tauri::AppHandle) {
        let state = app.state::<Self>();
        state.waking.store(0, Ordering::Release);
        state.policy.lock().unwrap().wake();
        state.awake.notify_waiters();
    }
}
#[tauri::command]
pub fn desktop_frontend_idle(
    window: WebviewWindow,
    app: tauri::AppHandle,
    idle: bool,
) -> Result<()> {
    if window.label() != "main" {
        return Err(AppError::new(
            "permissionDenied",
            "仅主窗口可更新空闲状态。",
            false,
        ));
    }
    let state = app.state::<Idle>();
    let changed = {
        let mut p = state.policy.lock().unwrap();
        let prev = p.idle;
        p.report(idle, state.now());
        prev != idle
    };
    if changed {
        if let Some(resources) = app.try_state::<std::sync::Arc<crate::resources::Resources>>() {
            resources.wake_hint();
        }
    }
    Ok(())
}
type Wake = Option<(u64, String)>;
fn finish_resume(app: &tauri::AppHandle, wake: Wake) {
    if let Some((ticket, action)) = wake {
        let state = app.state::<Idle>();
        if state.waking.load(Ordering::Acquire) != ticket { return; }
        crate::app_runtime::Runtime::show_resumed(app, &action);
        if state.waking.compare_exchange(ticket, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            state.awake.notify_waiters();
        }
    }
}
#[cfg(windows)]
fn resume(app: &tauri::AppHandle, action: Wake) {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use windows::core::Interface;
    let Some(window) = app.get_webview_window("main") else {
        finish_resume(app, action);
        return;
    };
    let (done, receive) = tokio::sync::oneshot::channel();
    if window
        .with_webview(move |native| unsafe {
            if let Ok(core) = native.controller().CoreWebView2() {
                if let Ok(memory) = core.cast::<ICoreWebView2_19>() {
                    let _ = memory
                        .SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
                }
                if let Ok(lifecycle) = core.cast::<ICoreWebView2_3>() {
                    let _ = lifecycle.Resume();
                }
            }
            let _ = native.controller().SetIsVisible(true);
            // Tauri holds the originating webview dispatcher while this
            // callback runs. Emitting to it here would reenter that mutex.
            let _ = done.send(());
        })
        .is_err()
    {
        finish_resume(app, action);
    } else {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(4), receive).await;
            finish_resume(&app, action);
        });
    }
}
#[cfg(not(windows))]
fn resume(app: &tauri::AppHandle, action: Wake) {
    finish_resume(app, action);
}
#[cfg(windows)]
fn suspend(app: &tauri::AppHandle, epoch: u64) {
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, TrySuspendCompletedHandler};
    use windows::core::Interface;
    let Some(window) = app.get_webview_window("main") else {
        Idle::destroyed(app);
        return;
    };
    let main_handle = window.hwnd().ok().map(|h| h.0 as isize);
    let app = app.clone();
    let dispatch = app.clone();
    if window.with_webview(move |native| unsafe {
        let state = app.state::<Idle>();
        if state.policy.lock().unwrap().epoch != epoch {
            return;
        }
        if app
            .state::<std::sync::Arc<crate::resources::Resources>>()
            .visible("main")
            || main_handle.is_some_and(|h| {
                use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
                let hwnd = windows::Win32::Foundation::HWND(h as *mut _);
                let background = crate::resource_policy::monitor_background(
                    IsWindowVisible(hwnd).as_bool(),
                    IsIconic(hwnd).as_bool(),
                    !crate::app_runtime::desktop_unlocked(),
                );
                let monitoring = app
                    .state::<crate::app_runtime::Runtime>()
                    .monitor
                    .load(Ordering::Acquire);
                !background
                    && (monitoring
                        || windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == hwnd)
            })
        {
            state.policy.lock().unwrap().wake();
            return;
        }
        let Ok(core) = native.controller().CoreWebView2() else {
            state
                .policy
                .lock()
                .unwrap()
                .complete(epoch, false, state.now());
            return;
        };
        if let Ok(memory) = core.cast::<ICoreWebView2_19>() {
            let _ = memory.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }
        let Ok(lifecycle) = core.cast::<ICoreWebView2_3>() else {
            let mut policy = state.policy.lock().unwrap();
            policy.complete(epoch, false, state.now());
            policy.unsupported = true;
            return;
        };
        // WebView2 requires the controller itself to be invisible. Hiding or
        // minimizing only its parent HWND does not establish that condition.
        let _ = native.controller().SetIsVisible(false);
        let callback_app = app.clone();
        let recovery = lifecycle.clone();
        let callback = TrySuspendCompletedHandler::create(Box::new(move |result, suspended| {
            let state = callback_app.state::<Idle>();
            let ok = result.is_ok() && suspended;
            let accepted = state.policy.lock().unwrap().complete(
                epoch,
                ok,
                state.now(),
            );
            if !accepted {
                let _ = recovery.Resume();
            } else if !ok {
                if let Some(resources) = callback_app.try_state::<std::sync::Arc<crate::resources::Resources>>() {
                    resources.wake_hint();
                }
            }
            Ok(())
        }));
        if lifecycle.TrySuspend(&callback).is_err() {
            state
                .policy
                .lock()
                .unwrap()
                .complete(epoch, false, state.now());
        }
    }).is_err() {
        let state = dispatch.state::<Idle>();
        state.policy.lock().unwrap().complete(epoch, false, state.now());
    }
}
#[cfg(not(windows))]
fn suspend(app: &tauri::AppHandle, _: u64) {
    app.state::<Idle>().policy.lock().unwrap().unsupported = true;
}
