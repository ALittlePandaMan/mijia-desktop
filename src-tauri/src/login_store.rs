//! Only the four account login paths use this store. Never redirect plugin secrets,
//! proxy passwords, the MCP access key, or the platform keyring's default builder.
use keyring::{Entry, Result};

#[cfg(target_os = "macos")]
static TEMPORARY: std::sync::OnceLock<memory::Vault> = std::sync::OnceLock::new();

pub(crate) fn entry(service: &str, account: &str) -> Result<Entry> {
    #[cfg(target_os = "macos")]
    if let Some(vault) = TEMPORARY.get() {
        return Ok(vault.entry(service, account));
    }
    Entry::new(service, account)
}

pub(crate) fn temporary() -> bool {
    #[cfg(target_os = "macos")]
    return TEMPORARY.get().is_some();
    #[cfg(not(target_os = "macos"))]
    false
}

// One-way for this app process. A late refresh or logout must never write to
// or delete the user's persistent session after a temporary QR scan.
#[cfg(target_os = "macos")]
pub(crate) fn begin_temporary() {
    TEMPORARY.get_or_init(memory::Vault::default);
}

#[cfg(target_os = "macos")]
pub(crate) fn clear_temporary() {
    if let Some(vault) = TEMPORARY.get() {
        vault.clear();
    }
}

#[cfg(any(target_os = "macos", test))]
mod memory {
    use keyring::{credential::CredentialApi, Entry, Error, Result};
    use std::{
        any::Any,
        collections::HashMap,
        sync::{Arc, Mutex},
    };
    use zeroize::Zeroizing;

    type Key = (String, String);
    type Values = HashMap<Key, Zeroizing<Vec<u8>>>;

    #[derive(Clone, Default)]
    pub(super) struct Vault(Arc<Mutex<Values>>);

    impl Vault {
        pub(super) fn entry(&self, service: &str, account: &str) -> Entry {
            Entry::new_with_credential(Box::new(Item {
                vault: self.clone(),
                key: (service.to_owned(), account.to_owned()),
            }))
        }

        fn values(&self) -> std::sync::MutexGuard<'_, Values> {
            self.0.lock().unwrap_or_else(|error| error.into_inner())
        }

        pub(super) fn clear(&self) {
            self.values().clear();
        }
    }

    struct Item {
        vault: Vault,
        key: Key,
    }

    impl CredentialApi for Item {
        fn set_secret(&self, value: &[u8]) -> Result<()> {
            self.vault
                .values()
                .insert(self.key.clone(), Zeroizing::new(value.to_vec()));
            Ok(())
        }
        fn get_secret(&self) -> Result<Vec<u8>> {
            self.vault
                .values()
                .get(&self.key)
                .map(|value| value.to_vec())
                .ok_or(Error::NoEntry)
        }
        fn delete_credential(&self) -> Result<()> {
            self.vault
                .values()
                .remove(&self.key)
                .map(drop)
                .ok_or(Error::NoEntry)
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn fresh_process_accounts_and_services_are_isolated() {
            let first = Vault::default();
            let saved = first.entry("session", "active");
            saved.set_password("mock-session").unwrap();
            assert_eq!(
                first.entry("session", "active").get_password().unwrap(),
                "mock-session"
            );
            for entry in [
                first.entry("session", "other"),
                first.entry("assistant", "active"),
                Vault::default().entry("session", "active"),
            ] {
                assert!(matches!(entry.get_password(), Err(Error::NoEntry)));
            }
            saved.delete_credential().unwrap();
            assert!(matches!(saved.get_password(), Err(Error::NoEntry)));
            saved.set_password("replacement").unwrap();
            first.clear();
            assert!(matches!(saved.get_password(), Err(Error::NoEntry)));
        }
    }
}
