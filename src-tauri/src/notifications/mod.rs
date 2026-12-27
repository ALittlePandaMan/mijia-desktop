mod baseline;
mod catalog;
#[cfg(windows)]
mod coordinator;
#[cfg(not(windows))]
#[path = "unix_coordinator.rs"]
mod coordinator;
mod delivery;
mod directory;
mod mqtt;
#[cfg(windows)]
mod native;
#[cfg(not(windows))]
#[path = "unix_native.rs"]
mod native;
mod proxy;
mod rules;
mod settings;
#[cfg(all(test, windows))]
mod tests;
#[cfg(all(test, windows))]
mod wire_tests;
mod worker;
use crate::{
    app_settings::storage,
    error::{AppError, Result},
    state::AppState,
};
use coordinator::{query, Request};
use native::Platform;
#[cfg(windows)]
use native::Windows as NativePlatform;
#[cfg(not(windows))]
use native::Unix as NativePlatform;
use serde_json::{json, Value};
use settings::*;
use std::sync::{LazyLock, Mutex};
use tauri::Manager;

static UPDATING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CHANGE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static CACHE: LazyLock<directory::Cache> = LazyLock::new(Default::default);
static ACTION: Mutex<Option<String>> = Mutex::new(None);
fn main_only(w: &tauri::WebviewWindow) -> Result<()> {
    if w.label() == "main" {
        Ok(())
    } else {
        Err(AppError::stale())
    }
}
fn view(f: &File, account: &str) -> Value {
    let mut p = f.accounts.get(account).cloned().unwrap_or_default();
    if !f.owned() {
        p.enabled = false
    }
    json!({"scope":account,"revision":f.revision,"settings":p})
}
#[tauri::command]
async fn settings(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
) -> Result<Value> {
    main_only(&window)?;
    let (c, _) = state.assistant_identity().await?;
    Ok(view(&File::load()?, &scope(&c.credentials)))
}
#[tauri::command]
async fn catalog(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    home_id: String,
    account: String,
) -> Result<directory::Directory> {
    main_only(&window)?;
    let (cloud, epoch) = state.assistant_identity().await?;
    let file = File::load()?;
    if account != scope(&cloud.credentials) {
        return Err(AppError::stale());
    }
    let (owner, has_shared) = state
        .notification_home(&home_id, epoch, |devices| {
            devices.iter().any(|d| d.is_individually_shared())
        })
        .await?;
    if !file.owned() || !file.accounts.get(&account).is_some_and(|p| p.enabled) {
        return Ok(Default::default());
    }
    if file.owned() && file.current().is_some() {
        if let Ok(reply) = query(Request::Status).await {
            if reply.scope == account && (reply.withdrawn || reply.retry.is_some()) {
                return Err(AppError::new(
                    "rateLimited",
                    "米家暂时限制请求，请稍后重试",
                    false,
                ));
            }
        }
    }
    let mut keys =
        std::collections::BTreeSet::from([directory::home_key(&account, &home_id, &owner)]);
    if has_shared {
        keys.insert(directory::home_key(
            &account,
            crate::models::SHARED_DEVICES_HOME_ID,
            "",
        ));
    }
    let mut d = Box::pin(CACHE.get(cloud, epoch, keys)).await?;
    let (current_owner, ()) = state
        .notification_home(&home_id, epoch, |devices| d.apply_inventory(devices))
        .await?;
    if current_owner != owner {
        return Err(AppError::stale());
    }
    Ok(d)
}
#[tauri::command]
async fn status(window: tauri::WebviewWindow, state: tauri::State<'_, AppState>) -> Result<String> {
    main_only(&window)?;
    let (c, _) = state.assistant_identity().await?;
    let f = File::load()?;
    if !f.owned() || f.active != scope(&c.credentials) || f.current().is_none() {
        return Ok("disabled".into());
    }
    Ok(query(Request::Status)
        .await
        .ok()
        .filter(|r| r.scope == f.active && r.revision == f.revision)
        .map(|r| r.status)
        .unwrap_or_else(|| "offline".into()))
}
#[tauri::command]
async fn save(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    account: String,
    revision: u64,
    preferences: Preferences,
) -> Result<Value> {
    main_only(&window)?;
    let (cloud, epoch) = state.assistant_identity().await?;
    if scope(&cloud.credentials) != account || preferences.rules.len() > 4096 {
        return Err(AppError::stale());
    }
    let before = File::load()?;
    let old = before.accounts.get(&account).cloned().unwrap_or_default();
    let edits: Vec<_> = preferences
        .rules
        .iter()
        .filter(|r| !old.rules.contains(r))
        .collect();
    if !edits.is_empty() {
        // A final edit and disable can share one revision. Validate those
        // edits exactly as usual, only for the account already editing them.
        if !preferences.enabled && !before.editing(&account) {
            return Err(AppError::invalid("请先开启设备通知"));
        }
        let keys = edits.iter().map(|r| r.home.clone()).collect();
        let d = Box::pin(CACHE.get(cloud, epoch, keys)).await?;
        for rule in edits {
            if !d
                .find(rule)
                .is_some_and(|e| e.signals.iter().any(|s| rule.validate(s)))
            {
                return Err(AppError::invalid("请检查设备和通知阈值"));
            }
        }
    }
    // Take the account guard before the settings guard, as on sign-out.
    let session = state.notification_session(epoch).await?;
    let _change = CHANGE.lock().await;
    drop(session);
    if UPDATING.load(std::sync::atomic::Ordering::Acquire) {
        return Err(AppError::stale());
    }
    let _guard = coordinator::exclusive("settings").map_err(storage)?;
    let mut f = File::load()?;
    if f.revision != revision {
        return Err(AppError::stale());
    }
    let active = preferences.active();
    if !f.owned() && !preferences.enabled {
        return Err(AppError::stale());
    }
    if f.current().is_some() && (!active || !f.owned() || f.active != account) {
        coordinator::stop(f.owner.clone()).await?
    }
    f.paused = false;
    f.owner = std::env::current_exe().map_err(storage)?;
    f.portable = is_portable();
    f.active = account.clone();
    let bg = preferences.background;
    f.accounts.insert(account.clone(), preferences);
    if active || before.current().is_some() {
        if let Err(e) = NativePlatform.register(bg, active) {
            if let Some(old) = before.current().filter(|_| before.owned()) {
                let _ = NativePlatform.register(old.background, true);
                let _ = coordinator::ensure().await;
            }
            return Err(storage(e));
        }
    }
    if let Err(e) = f.save(&File::path()?) {
        if let Some(p) = before.current().filter(|_| before.owned()) {
            let _ = NativePlatform.register(p.background, true);
            let _ = coordinator::ensure().await;
        } else {
            let _ = NativePlatform.register(false, false);
        }
        return Err(e);
    }
    if active {
        coordinator::ensure().await?
    }
    Ok(view(&f, &account))
}

#[tauri::command]
async fn take_activation(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
) -> Result<Value> {
    main_only(&window)?;
    let Some(token) = ACTION.lock().unwrap().take() else {
        return Ok(Value::Null);
    };
    if token == "settings" {
        return Ok(json!({"settings":true}));
    }
    if token.is_empty() {
        return Ok(json!({"home":true}));
    }
    let home = json!({"home":true});
    let Ok((cloud, epoch)) = state.assistant_identity().await else {
        return Ok(home);
    };
    let f = File::load()?;
    let Some(p) = f
        .current()
        .filter(|_| f.owned() && scope(&cloud.credentials) == f.active)
    else {
        return Ok(home);
    };
    let Ok(reply) = query(Request::Consume(token)).await else {
        return Ok(home);
    };
    let Some(r) = reply
        .selection
        .filter(|r| reply.scope == f.active && reply.revision == f.revision && p.rules.contains(r))
    else {
        return Ok(home);
    };
    let Ok(d) = Box::pin(directory::read(
        cloud,
        directory::Filter::Subscribed(&Preferences {
            rules: vec![r.clone()],
            ..Default::default()
        }),
        None,
    ))
    .await
    else {
        return Ok(home);
    };
    let Some(entry) = d
        .find(&r)
        .filter(|e| e.signals.iter().any(|s| r.validate(s)))
    else {
        return Ok(home);
    };
    if !state
        .assistant_identity()
        .await
        .is_ok_and(|(_, n)| n == epoch)
        || File::load()?.revision != f.revision
    {
        return Ok(home);
    }
    Ok(
        json!({"homeId":entry.home,"did":entry.target,"shared":entry.home==crate::models::SHARED_DEVICES_HOME_ID}),
    )
}
pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("device-notifications")
        .invoke_handler(tauri::generate_handler![
            catalog,
            settings,
            save,
            status,
            take_activation
        ])
        .build()
}
pub fn activation(args: &[String]) -> bool {
    let action = match args.get(1).map(String::as_str) {
        Some("--notification-settings") => String::from("settings"),
        Some("--notification-activation") => args
            .get(2)
            .and_then(|s| native::token(s))
            .unwrap_or_default(),
        _ => return false,
    };
    *ACTION.lock().unwrap() = Some(action);
    true
}
#[cfg(windows)]
pub fn worker_argument() -> Option<i32> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.get(1)?.to_str()? != "--notification-worker" {
        return None;
    }
    Some(
        if worker::boot(args.get(2).is_some_and(|v| v == "--attached")).is_ok() {
            0
        } else {
            1
        },
    )
}
pub fn startup(app: &tauri::AppHandle) {
    let args = std::env::args().collect::<Vec<_>>();
    if activation(&args) {
        app.state::<crate::app_runtime::Runtime>()
            .cancel_startup_monitor()
    }
    if !File::path().is_ok_and(|p| p.exists()) {
        return;
    }
    let manual = !args
        .iter()
        .any(|arg| matches!(arg.as_str(), "--autostart" | "--notification-activation"));
    let existing = coordinator::worker_exists();
    let app = app.clone();
    let restore = async move {
        let state = app.state::<AppState>();
        if let Ok((c, epoch)) = state.assistant_identity().await {
            if let Ok(guard) = state.notification_session(epoch).await {
                resume(&scope(&c.credentials), manual, guard).await
            }
        }
    };
    // When converting a background tray to the main tray, complete the local
    // pipe handshake before installing the main icon. Never wait for the broker.
    if existing {
        tauri::async_runtime::block_on(restore)
    } else {
        tauri::async_runtime::spawn(restore);
    }
}
fn is_portable() -> bool {
    !cfg!(debug_assertions) && crate::app_update::package_kind() == "portable"
}
pub(crate) async fn resume(account: &str, manual: bool, session: impl Send) {
    // Serialize with logout before releasing the verified login generation.
    let _change = CHANGE.lock().await;
    drop(session);
    if UPDATING.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    let Ok(mut f) = File::load() else { return };
    let moved = manual && f.portable && is_portable() && !f.owned() && !f.owner.exists();
    if moved {
        let Ok(path) = std::env::current_exe() else {
            return;
        };
        f.owner = path
    }
    if !f.owned()
        || !f.accounts.get(account).is_some_and(Preferences::active)
        || f.paused && !manual
    {
        return;
    }
    if f.active != account || f.paused || moved {
        let Ok(_lock) = coordinator::exclusive("settings") else {
            return;
        };
        if !File::load().is_ok_and(|latest| latest.revision == f.revision) {
            return;
        }
        if f.active != account
            && !moved
            && f.current().is_some()
            && coordinator::stop(f.owner.clone()).await.is_err()
        {
            return;
        }
        f.active = account.to_owned();
        f.paused = false;
        if File::path().and_then(|p| f.save(&p)).is_err() {
            return;
        }
    }
    let _ = coordinator::ensure().await;
}
pub async fn revoked() {
    let _change = CHANGE.lock().await;
    if let Ok(mut f) = File::load() {
        if f.current().is_some() {
            let _ = coordinator::stop(f.owner.clone()).await;
            f.active.clear();
            if let Ok(path) = File::path() {
                let _ = f.save(&path);
            }
            let _ = NativePlatform.register(false, false);
        }
    }
    CACHE.clear();
}
#[cfg(not(windows))]
pub async fn shutdown() {
    let _change = CHANGE.lock().await;
    let _ = coordinator::stop(std::path::PathBuf::new()).await;
}
pub(crate) async fn change_route<T>(save: impl FnOnce() -> Result<T>) -> Result<T> {
    let _guard = CHANGE.lock().await;
    coordinator::save_route(save).await
}
pub fn network_changed() {
    if File::load().is_ok_and(|f| f.owned() && f.current().is_some()) {
        tauri::async_runtime::spawn(async {
            let _ = query(Request::Reload).await;
        });
    }
}
pub async fn before_update() -> Result<()> {
    let _change = CHANGE.lock().await;
    if let Ok(f) = File::load() {
        if f.owned() && coordinator::worker_exists() {
            coordinator::stop(f.owner).await?
        }
    }
    UPDATING.store(true, std::sync::atomic::Ordering::Release);
    Ok(())
}

pub async fn update_cancelled() {
    let _change = CHANGE.lock().await;
    UPDATING.store(false, std::sync::atomic::Ordering::Release);
    let _ = coordinator::ensure().await;
}
