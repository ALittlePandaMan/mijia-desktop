//! The installation identity survives logout. It contains no account or hardware data.
use crate::error::{AppError, Result};
use sha2::{Digest, Sha256};
use std::sync::Mutex;

pub(crate) const PRODUCT: &str = concat!("mijia-desktop/", env!("CARGO_PKG_VERSION"));
const SERVICE: &str = "io.mijiadesktop.client.instance.v1";

pub(crate) fn user_agent(device_id: &str) -> String {
    let digest = Sha256::new()
        .chain_update(b"mijia-desktop/instance/v1\0")
        .chain_update(device_id)
        .finalize();
    let instance = format!("{digest:x}");
    format!(
        "{PRODUCT} ({}; instance/{instance:.24})",
        std::env::consts::OS
    )
}

fn storage_error() -> AppError {
    AppError::new(
        "credentialStore",
        "无法读取或保存客户端标识，请检查系统凭据存储。",
        true,
    )
}

fn valid(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|v| v.is_ascii_hexdigit())
}

fn resolve(
    saved: Option<String>,
    legacy: Option<&str>,
    persist: impl FnOnce(&str) -> Result<()>,
) -> Result<String> {
    if let Some(id) = saved {
        return valid(&id).then_some(id).ok_or_else(storage_error);
    }
    let id = legacy
        .filter(|id| valid(id))
        .map(str::to_owned)
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    persist(&id)?;
    Ok(id)
}

pub(crate) fn device_id(legacy: Option<&str>) -> Result<String> {
    // Serialize the first read/create across sign-in and assistant revalidation.
    static INIT: Mutex<()> = Mutex::new(());
    let _lock = INIT.lock().map_err(|_| storage_error())?;
    let entry = crate::login_store::entry(SERVICE, "desktop").map_err(|_| storage_error())?;
    let saved = match entry.get_password() {
        Ok(value) => Some(value),
        Err(keyring::Error::NoEntry) => None,
        Err(_) => return Err(storage_error()),
    };
    resolve(saved, legacy, |id| {
        entry.set_password(id).map_err(|_| storage_error())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installation_survives_rescan_logout_and_account_change() {
        let mut stored = None;
        let first = resolve(None, None, |id| {
            stored = Some(id.to_owned());
            Ok(())
        })
        .unwrap();
        assert!(valid(&first));
        let other = resolve(None, None, |_| Ok(())).unwrap();
        assert_ne!(first, other);
        for legacy in [None, Some(other.as_str())] {
            let next = resolve(stored.clone(), legacy, |_| panic!("must not rotate")).unwrap();
            assert_eq!(first, next);
            assert_eq!(user_agent(&first), user_agent(&next));
        }
        assert_ne!(user_agent(&first), user_agent(&other));
        assert!(!user_agent(&first).contains(&first));
        assert!(user_agent(&first).starts_with(PRODUCT));
        assert_eq!(resolve(None, Some(&first), |_| Ok(())).unwrap(), first);
    }

    #[test]
    fn failed_storage_never_silently_issues_a_new_identity() {
        assert!(resolve(None, None, |_| Err(storage_error())).is_err());
        assert!(resolve(Some("malformed".into()), None, |_| panic!()).is_err());
    }
}
