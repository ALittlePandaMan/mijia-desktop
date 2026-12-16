use crate::{
    app_settings,
    error::{AppError, Result},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    sync::Mutex,
};

const NAME: &str = "onboarding-v1.json";
const MAX_BYTES: u64 = 4096;
static ACCESS: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Onboarding {
    version: u32,
    feedback_guide_completed: bool,
}

fn path() -> Result<PathBuf> {
    Ok(app_settings::directory()?.join(NAME))
}

fn read_completed(path: &Path) -> Result<bool> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(app_settings::storage(error)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(app_settings::storage)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(app_settings::storage("onboarding file too large"));
    }
    let record: Onboarding = serde_json::from_slice(&bytes).map_err(app_settings::storage)?;
    if record.version != 1 {
        return Err(app_settings::storage("unknown onboarding version"));
    }
    Ok(record.feedback_guide_completed)
}

fn complete(path: &Path) -> Result<()> {
    if read_completed(path)? {
        return Ok(());
    }
    let record = Onboarding {
        version: 1,
        feedback_guide_completed: true,
    };
    let bytes = serde_json::to_vec(&record).map_err(app_settings::storage)?;
    app_settings::atomic_write(path, &bytes)
}

fn require_main(label: &str) -> Result<()> {
    if label == "main" {
        Ok(())
    } else {
        Err(AppError::stale())
    }
}

#[tauri::command]
pub(crate) fn feedback_guide_status(window: tauri::WebviewWindow) -> Result<bool> {
    require_main(window.label())?;
    let _lock = ACCESS.lock().map_err(app_settings::storage)?;
    read_completed(&path()?)
}

#[tauri::command]
pub(crate) fn complete_feedback_guide(window: tauri::WebviewWindow) -> Result<()> {
    require_main(window.label())?;
    let _lock = ACCESS.lock().map_err(app_settings::storage)?;
    complete(&path()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn completion_is_idempotent_and_leaves_old_settings_untouched() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let path = root.join(NAME);
        assert!(!read_completed(&path).unwrap());
        assert!(!path.exists());
        let settings = root.join("app-settings-v1.json");
        let desktop = root.join("desktop-options-v1.json");
        let original_settings = br#"{"version":1,"closeToTray":false}"#;
        let original_desktop = br#"{"silentAutostart":true}"#;
        fs::write(&settings, original_settings).unwrap();
        fs::write(&desktop, original_desktop).unwrap();
        fs::write(&path, br#"{"version":1,"feedbackGuideCompleted":false}"#).unwrap();
        assert!(!read_completed(&path).unwrap());
        complete(&path).unwrap();
        complete(&path).unwrap();
        assert!(read_completed(&root.join(NAME)).unwrap());
        assert_eq!(
            fs::read(&path).unwrap(),
            br#"{"version":1,"feedbackGuideCompleted":true}"#
        );
        assert_eq!(fs::read(settings).unwrap(), original_settings);
        assert_eq!(fs::read(desktop).unwrap(), original_desktop);
        assert_eq!(fs::read_dir(root).unwrap().count(), 3);
    }

    #[test]
    fn invalid_storage_is_neither_trusted_nor_overwritten() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(NAME);
        for invalid in [
            b"{".to_vec(),
            br#"{"version":2,"feedbackGuideCompleted":false}"#.to_vec(),
            br#"{"version":1,"feedbackGuideCompleted":true,"account":"canary"}"#.to_vec(),
            vec![b' '; MAX_BYTES as usize + 1],
        ] {
            fs::write(&path, &invalid).unwrap();
            assert!(read_completed(&path).is_err());
            assert!(complete(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), invalid);
        }
        let blocked = folder.path().join("parent-is-file");
        fs::write(&blocked, b"file").unwrap();
        assert!(complete(&blocked.join(NAME)).is_err());
    }

    #[test]
    fn only_main_can_access_onboarding() {
        assert!(require_main("main").is_ok());
        for label in ["widget-1", "monitor-2", "preview", ""] {
            assert!(require_main(label).is_err());
        }
    }
}
