//! A receipt is written before installation, and is shown only by the matching
//! new executable. An interrupted or rejected installation cannot report success.
use super::{cache_directory, issue, Result};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use tauri_plugin_updater::Update;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateResult {
    pub id: String,
    pub previous_version: String,
    pub version: String,
    pub notes: String,
}
fn path() -> Result<PathBuf> {
    Ok(cache_directory()?.join("pending-result.json"))
}
pub fn prepare(update: &Update) -> Result<()> {
    let result = UpdateResult {
        id: uuid::Uuid::new_v4().to_string(),
        previous_version: env!("CARGO_PKG_VERSION").into(),
        version: update.version.clone(),
        notes: update
            .body
            .clone()
            .unwrap_or_default()
            .chars()
            .take(16000)
            .collect(),
    };
    crate::app_settings::atomic_write(
        &path()?,
        &serde_json::to_vec(&result).map_err(|_| issue("无法保存更新结果。"))?,
    )
}
pub fn read() -> Result<Option<UpdateResult>> {
    if cfg!(debug_assertions) {
        return Ok(None);
    }
    let Some(result) = pending()? else {
        return Ok(None);
    };
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    Ok((outcome(&result, &current) == Some(true)).then_some(result))
}

fn pending() -> Result<Option<UpdateResult>> {
    let path = path()?;
    if fs::metadata(&path).is_ok_and(|m| m.len() > 128 * 1024) {
        return Err(issue("更新结果超出大小限制。"));
    }
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(issue("无法读取更新结果。")),
    };
    if bytes.len() > 128 * 1024 {
        return Err(issue("更新结果超出大小限制。"));
    }
    let result: UpdateResult =
        serde_json::from_slice(&bytes).map_err(|_| issue("更新结果格式无效。"))?;
    Ok(Some(result))
}

// Only the running binary can confirm installation. A successful handoff to
// NSIS says nothing about the version that actually starts next.
fn outcome(result: &UpdateResult, current: &semver::Version) -> Option<bool> {
    uuid::Uuid::parse_str(&result.id).ok()?;
    let previous = semver::Version::parse(&result.previous_version).ok()?;
    let target = semver::Version::parse(result.version.trim_start_matches('v')).ok()?;
    if target <= previous || (*current != target && *current != previous) {
        return None;
    }
    Some(*current == target)
}

pub(super) fn unchanged_version() -> Option<String> {
    let result = pending().ok()??;
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).ok()?;
    if outcome(&result, &current) != Some(false) {
        return None;
    }
    // Do not discard the receipt if the user reopened the old binary while
    // the installer was still working. Deduplicate the notice by attempt.
    let path = cache_directory().ok()?.join("last-unchanged-id");
    if fs::metadata(&path).is_ok_and(|m| m.len() <= 64)
        && fs::read_to_string(&path).ok().as_ref() == Some(&result.id)
    {
        return None;
    }
    let _ = crate::app_settings::atomic_write(&path, result.id.as_bytes());
    Some("上次更新后仍在运行旧版本，请检查安装结果或从发布页手动更新。".into())
}

#[test]
fn only_an_exact_new_binary_confirms_the_receipt() {
    let mut result = UpdateResult {
        id: uuid::Uuid::new_v4().to_string(),
        previous_version: "0.1.5".into(),
        version: "0.1.8".into(),
        notes: String::new(),
    };
    let check = |r: &UpdateResult, v| outcome(r, &semver::Version::parse(v).unwrap());
    assert_eq!(check(&result, "0.1.5"), Some(false));
    assert_eq!(check(&result, "0.1.8"), Some(true));
    assert_eq!(check(&result, "0.1.9"), None);
    result.version = "0.1.4".into();
    assert_eq!(check(&result, "0.1.5"), None);
    result.version = "0.1.8".into();
    result.id.clear();
    assert_eq!(check(&result, "0.1.8"), None);
}

pub fn acknowledge(id: &str) -> Result<()> {
    if read()?.is_some_and(|result| result.id == id) {
        fs::remove_file(path()?).map_err(|_| issue("无法保存已读状态，请重试。"))?;
    }
    Ok(())
}
pub fn clear_failed() {
    if let Ok(path) = path() {
        let _ = fs::remove_file(path);
    }
}

#[tauri::command]
pub fn app_update_result() -> Result<Option<UpdateResult>> {
    read()
}
#[tauri::command]
pub fn acknowledge_app_update(id: String) -> Result<()> {
    acknowledge(&id)
}
#[tauri::command]
pub fn open_app_release_notes() -> Result<()> {
    open_project_url("https://github.com/ALittlePandaMan/mijia-desktop/releases")
}
#[tauri::command]
pub fn open_app_project(page: String) -> Result<()> {
    open_project_url(match page.as_str() {
        "github" => "https://github.com/ALittlePandaMan/mijia-desktop",
        _ => return Err(issue("无效的项目链接。")),
    })
}
fn open_project_url(url: &str) -> Result<()> {
    crate::platform_paths::open_browser(url).map_err(|_| issue("无法打开更新日志。"))
}
