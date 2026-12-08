//! Short-lived single-camera contexts for manual playback outside the selected home.
use crate::{
    detached_monitor::{media_state, MediaState},
    error::{AppError, Result},
    state::AppState,
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager, WebviewWindow};

struct Member {
    state: Arc<AppState>,
    alive: Arc<AtomicBool>,
}
#[derive(Default)]
struct Registry {
    generation: u64,
    members: HashMap<String, Member>,
}
fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

pub(crate) async fn camera_state<'a>(
    app: &'a AppHandle,
    owner: &str,
    gallery_id: Option<&str>,
) -> Result<MediaState<'a>> {
    let Some(id) = gallery_id else {
        return media_state(app, owner).await;
    };
    if owner != "main" {
        return Err(AppError::stale());
    }
    let state = registry()
        .lock()
        .unwrap()
        .members
        .get(id)
        .map(|member| member.state.clone())
        .ok_or_else(AppError::stale)?;
    state.sync_detached_monitor_login().await?;
    Ok(MediaState::Detached(state))
}

async fn finish(id: String, member: Member) {
    member.alive.store(false, Ordering::Release);
    crate::camera_decode::close_for_gallery(&id);
    crate::camera_card_preview::release_gallery(&id).await;
    member.state.finish_camera_sessions().await;
}
async fn close(id: &str) {
    let member = registry().lock().unwrap().members.remove(id);
    if let Some(member) = member {
        finish(id.to_owned(), member).await;
    }
}
pub(crate) fn reset() {
    let old = {
        let mut registry = registry().lock().unwrap();
        registry.generation = registry.generation.wrapping_add(1);
        std::mem::take(&mut registry.members)
    };
    for (id, member) in old {
        member.alive.store(false, Ordering::Release);
        tauri::async_runtime::spawn(finish(id, member));
    }
}

#[tauri::command]
pub(crate) async fn camera_gallery_open(
    window: WebviewWindow,
    scope: String,
    generation: u64,
    home_id: String,
    did: String,
) -> Result<String> {
    if window.label() != "main" {
        return Err(AppError::stale());
    }
    let app = window.app_handle().clone();
    let root = app.state::<AppState>();
    let window_generation = registry().lock().unwrap().generation;
    let alive = Arc::new(AtomicBool::new(true));
    let state = Arc::new(
        root.gallery_camera_context(&scope, generation, &home_id, &did, alive.clone())
            .await?,
    );
    let original = state
        .context_devices()
        .await?
        .into_iter()
        .next()
        .ok_or_else(AppError::stale)?;
    let id = uuid::Uuid::new_v4().to_string();
    {
        let mut active = registry().lock().unwrap();
        if active.generation != window_generation {
            return Err(AppError::stale());
        }
        // Four previews, with headroom for a detail handoff and asynchronous cleanup.
        if active.members.len() >= 8 {
            return Err(AppError::new(
                "cameraPreviewCapacity",
                "摄像机预览已满。",
                true,
            ));
        }
        active.members.insert(
            id.clone(),
            Member {
                state: state.clone(),
                alive: alive.clone(),
            },
        );
    }
    let key = id.clone();
    tauri::async_runtime::spawn(async move {
        let mut last_check = std::time::Instant::now();
        while alive.load(Ordering::Acquire) {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if !alive.load(Ordering::Acquire) {
                break;
            }
            if state.sync_detached_monitor_login().await.is_err() {
                break;
            }
            if home_id == crate::models::SHARED_DEVICES_HOME_ID {
                if last_check.elapsed() >= Duration::from_secs(30) {
                    match app.state::<AppState>().check_shared_gallery_member(generation, &original).await {
                        Ok(()) => {}
                        Err(error) if error.retryable && error.kind != "authExpired" => {}
                        Err(_) => break,
                    }
                    last_check = std::time::Instant::now();
                }
            } else if last_check.elapsed() >= Duration::from_secs(300) {
                let catalog = app.state::<AppState>().monitor_catalog_view(false).await;
                if !catalog.as_ref().is_ok_and(|view| {
                    view.camera_member(&scope, generation, &home_id, &did)
                        .is_ok_and(|(_, d)| {
                            d.model == original.model
                                && d.shared_read_only == original.shared_read_only
                        })
                }) {
                    break;
                }
                last_check = std::time::Instant::now();
            }
        }
        close(&key).await;
    });
    Ok(id)
}

#[tauri::command]
pub(crate) async fn camera_gallery_close(window: WebviewWindow, gallery_id: String) -> Result<()> {
    if window.label() != "main" {
        return Err(AppError::stale());
    }
    close(&gallery_id).await;
    Ok(())
}

#[tauri::command]
pub(crate) async fn camera_gallery_lens(
    window: WebviewWindow,
    gallery_id: String,
    home_id: String,
    generation: u64,
    did: String,
    lens_id: Option<u8>,
) -> Result<Option<u8>> {
    let state = camera_state(window.app_handle(), window.label(), Some(&gallery_id)).await?;
    if !state
        .context_devices()
        .await?
        .iter()
        .any(|device| device.did == did)
    {
        return Err(AppError::stale());
    }
    let change =
        lens_id.map(
            |lens_id| crate::preferences::PreferenceChange::SetCameraPrimaryLens {
                did: did.clone(),
                lens_id,
            },
        );
    let view = state.home_preferences(home_id, generation, change).await?;
    Ok(view.camera_primary_lenses.get(&did).copied())
}
