use super::{cancelled, PluginHost};
use crate::error::Result;
use serde::Deserialize;
use serde_json::Value;
use tauri::{State, WebviewWindow};
use uuid::Uuid;

#[cfg(windows)]
mod windows;

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct Bounds { left: f64, top: f64, width: f64, height: f64 }

#[tauri::command]
pub(crate) async fn plugin_detail_open(
    window: WebviewWindow, host: State<'_, PluginHost>, session: Uuid, endpoint: Uuid,
    view: Uuid, bounds: Bounds,
) -> Result<bool> {
    if window.label() != "main" { return Err(cancelled()); }
    #[cfg(windows)]
    return windows::open(window, &host, session, endpoint, view, bounds).await;
    #[cfg(not(windows))]
    { let _ = (host, session, endpoint, view, bounds); Ok(false) }
}

#[tauri::command]
pub(crate) fn plugin_detail_update(window: WebviewWindow, view: Uuid, bounds: Bounds, snapshot: Value) -> Result<()> {
    if window.label() != "main" { return Err(cancelled()); }
    #[cfg(windows)]
    windows::update(window, view, bounds, snapshot)?;
    #[cfg(not(windows))]
    let _ = (window, view, bounds, snapshot);
    Ok(())
}

#[tauri::command]
pub(crate) fn plugin_detail_close(window: WebviewWindow, view: Uuid) -> Result<()> {
    if window.label() != "main" { return Err(cancelled()); }
    #[cfg(windows)]
    windows::close(window, view)?;
    #[cfg(not(windows))]
    let _ = (window, view);
    Ok(())
}
