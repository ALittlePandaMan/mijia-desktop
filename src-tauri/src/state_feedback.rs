//! The only path from a local device to the feedback service. Never serialize
//! Device, DevicePanel, cloud errors, or user-provided metadata directly.
use super::*;
use serde_json::json;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const ENDPOINT: &str = "https://mijia.panda626.site/api/feedback/v1/reports";

pub(super) struct Preview {
    pub(super) device: Device,
    snapshot: Value,
    cancel: CancellationToken,
}

// A failed draft keeps its exact snapshot until edited or closed. Do not evict
// another device's pending retry or regenerate it under the same request ID.
fn reserve_preview(inner: &mut Inner, device: &Device, id: &str) -> Result<()> {
    if inner.feedback.contains_key(id) {
        return Err(AppError::stale());
    }
    // Bounded by the current inventory, with at most one entry per device.
    inner.feedback.retain(|_, p| p.device.did != device.did);
    inner.feedback.insert(
        id.to_owned(),
        Preview {
            device: device.clone(),
            snapshot: Value::Null,
            cancel: CancellationToken::new(),
        },
    );
    Ok(())
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn main_only(window: &tauri::WebviewWindow) -> Result<()> {
    if window.label() != "main" {
        return Err(AppError::stale());
    }
    Ok(())
}

fn same_device(inner: &Inner, device: &Device) -> bool {
    inner
        .devices
        .iter()
        .any(|d| d.did == device.did && observations::identity(d) == observations::identity(device))
}

#[path = "feedback/observations.rs"]
pub(crate) mod observations;
#[path = "feedback/snapshot.rs"]
mod snapshot;
pub(super) use observations::{capture_reads, track_panel_reads, History, Operation};
pub(crate) use observations::{note_batch, note_invalid, note_result};
use snapshot::snapshot;

#[tauri::command]
pub(crate) async fn preview_device_feedback(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    home_id: String,
    generation: u64,
    did: String,
    preview_id: String,
) -> Result<()> {
    main_only(&window)?;
    if Uuid::parse_str(&preview_id).is_err() {
        return Err(AppError::stale());
    }
    let (device, cached, context) = {
        let mut inner = state.inner.lock().await;
        inner.check(&home_id, generation)?;
        let device = inner
            .devices
            .iter()
            .find(|d| d.did == did)
            .ok_or_else(AppError::stale)?;
        let device = device.clone();
        let cached = inner
            .panels
            .get(&did)
            .filter(|p| panel_context_matches(&device, p))
            .cloned();
        // Reserve before the asynchronous cache lookup. Closing or superseding
        // a draft also invalidates an in-flight lookup, not just a submission.
        reserve_preview(&mut inner, &device, &preview_id)?;
        let context = snapshot::Context::from_inner(&inner, &device, &home_id, cached.is_some());
        (device, cached, context)
    };
    // Only peek at local metadata, including when a live panel needs URN provenance.
    let spec = state.specs.cached_instance(&device).await;
    let panel = cached.or_else(|| {
        spec.as_deref()
            .and_then(|s| spec::parse_panel(&device, s).ok())
    });
    let snapshot = snapshot(&device, panel.as_ref(), spec.as_deref(), context);
    let mut inner = state.inner.lock().await;
    inner.check(&home_id, generation)?;
    if !same_device(&inner, &device) {
        return Err(AppError::stale());
    }
    let entry = inner
        .feedback
        .get_mut(&preview_id)
        .ok_or_else(AppError::stale)?;
    entry.snapshot = snapshot;
    Ok(())
}

#[tauri::command]
pub(crate) async fn cancel_device_feedback(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    preview_id: String,
) -> Result<()> {
    main_only(&window)?;
    let mut inner = state.inner.lock().await;
    inner.feedback.remove(&preview_id);
    Ok(())
}

#[tauri::command]
pub(crate) async fn send_device_feedback(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    home_id: String,
    generation: u64,
    preview_id: String,
    request_id: String,
    category: String,
    description: String,
    images: Vec<String>,
) -> Result<String> {
    main_only(&window)?;
    if !matches!(
        category.as_str(),
        "connection" | "function" | "missing" | "other"
    ) || description.trim().is_empty()
        || description.chars().count() > 500
        || images.len() > 3
        || images
            .iter()
            .any(|s| s.len() > 2_800_000 || !s.starts_with("/9j/"))
        || Uuid::parse_str(&request_id).is_err()
    {
        return Err(AppError::invalid("请检查反馈内容。"));
    }
    let (snapshot, cancel) = {
        let inner = state.inner.lock().await;
        inner.check(&home_id, generation)?;
        let preview = inner
            .feedback
            .get(&preview_id)
            .filter(|p| !p.snapshot.is_null() && same_device(&inner, &p.device))
            .ok_or_else(AppError::stale)?;
        (preview.snapshot.clone(), preview.cancel.clone())
    };
    let submit = async {
        let http = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(|_| failure())?;
        let mut response=http.post(ENDPOINT).json(&json!({
            "requestId":request_id,"category":category,"description":description,"images":images,"snapshot":snapshot
        })).send().await.map_err(|_|failure())?;
        match response.status().as_u16() {
            200 | 201 => (),
            409 => {
                return Err(AppError::new(
                    "feedbackConflict",
                    "反馈内容与原请求不一致。",
                    false,
                ))
            }
            422 | 400 => return Err(AppError::invalid("请检查描述、图片及隐私信息。")),
            429 => {
                return Err(AppError::new(
                    "rateLimit",
                    "提交过于频繁，请稍后再试。",
                    true,
                ))
            }
            _ => return Err(failure()),
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| failure())? {
            if body.len() + chunk.len() > 1024 {
                return Err(failure());
            }
            body.extend_from_slice(&chunk);
        }
        let result: Value = serde_json::from_slice(&body).map_err(|_| failure())?;
        let id = result["number"]
            .as_str()
            .filter(|s| s.len() == 12 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(failure)?;
        Ok(id.to_string())
    };
    tokio::select! {biased; _=cancel.cancelled()=>Err(AppError::stale()), result=submit=>result}
}

fn failure() -> AppError {
    AppError::new("feedbackUnavailable", "提交失败，请稍后重试。", true)
}

#[cfg(test)]
#[path = "feedback/tests.rs"]
mod tests;
