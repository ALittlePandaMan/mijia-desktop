//! Only account sign-in uses this provider. Plugin, proxy and MCP secrets keep
//! their own stores. macOS never queries or migrates old Keychain entries here.
use keyring::{Entry, Result};

#[cfg(target_os = "macos")]
mod disk;
#[cfg(target_os = "macos")]
static LOGIN: std::sync::OnceLock<vault::Vault> = std::sync::OnceLock::new();

#[cfg(target_os = "macos")]
fn current() -> &'static vault::Vault {
    LOGIN.get_or_init(|| {
        #[cfg(not(test))]
        if let Ok((disk, records)) = disk::Disk::current() {
            return vault::Vault::local(disk, records);
        }
        vault::Vault::default()
    })
}

pub(crate) fn entry(service: &str, account: &str) -> Result<Entry> {
    #[cfg(target_os = "macos")]
    return Ok(current().entry(service, account));
    #[cfg(not(target_os = "macos"))]
    Entry::new(service, account)
}

pub(crate) fn temporary() -> bool {
    #[cfg(target_os = "macos")]
    return current().temporary();
    #[cfg(not(target_os = "macos"))]
    false
}

#[cfg(target_os = "macos")]
pub(crate) fn begin_temporary() {
    current().begin_temporary();
}

#[cfg(target_os = "macos")]
pub(crate) fn shutdown() {
    if let Some(vault) = LOGIN.get() {
        vault.clear();
    }
}

#[cfg(any(target_os = "macos", test))]
mod vault {
    use keyring::{credential::CredentialApi, Entry, Error, Result};
    use serde::{Deserialize, Serialize};
    use std::{
        any::Any,
        sync::{Arc, Mutex},
    };
    use zeroize::Zeroize;

    #[derive(Serialize, Deserialize)]
    pub(super) struct Record {
        service: String,
        account: String,
        value: Vec<u8>,
    }
    impl Drop for Record {
        fn drop(&mut self) {
            self.value.zeroize();
        }
    }

    #[derive(Default)]
    struct State {
        records: Vec<Record>,
        #[cfg(target_os = "macos")]
        disk: Option<super::disk::Disk>,
    }

    impl State {
        fn sync(&mut self) -> Result<()> {
            #[cfg(target_os = "macos")]
            if let Some(disk) = &self.disk {
                // No durable client ID or auxiliary login until a successful scan.
                if self
                    .records
                    .iter()
                    .any(|r| r.service == crate::auth::CREDENTIAL_SERVICE)
                    && disk.save(&self.records).is_err()
                {
                    // Never restore a stale token after a failed update or revocation.
                    disk.forget()
                        .map_err(|e| Error::NoStorageAccess(e.into()))?;
                    self.disk = None;
                }
            }
            Ok(())
        }
    }

    #[derive(Clone, Default)]
    pub(super) struct Vault(Arc<Mutex<State>>);

    impl Vault {
        #[cfg(target_os = "macos")]
        pub(super) fn local(disk: super::disk::Disk, records: Vec<Record>) -> Self {
            Self(Arc::new(Mutex::new(State {
                records,
                disk: Some(disk),
            })))
        }

        pub(super) fn entry(&self, service: &str, account: &str) -> Entry {
            Entry::new_with_credential(Box::new(Item {
                vault: self.clone(),
                service: service.into(),
                account: account.into(),
            }))
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, State> {
            self.0.lock().unwrap_or_else(|error| error.into_inner())
        }

        #[cfg(target_os = "macos")]
        pub(super) fn temporary(&self) -> bool {
            self.lock().disk.is_none()
        }

        #[cfg(target_os = "macos")]
        pub(super) fn begin_temporary(&self) {
            // An explicit temporary scan stays temporary for the rest of this process.
            let mut state = self.lock();
            if state.disk.take().is_some() {
                state.records.clear();
            }
        }

        pub(super) fn clear(&self) {
            *self.lock() = State::default();
        }
    }

    struct Item {
        vault: Vault,
        service: String,
        account: String,
    }

    impl Item {
        fn matches(&self, r: &Record) -> bool {
            r.service == self.service && r.account == self.account
        }
    }

    impl CredentialApi for Item {
        fn set_secret(&self, value: &[u8]) -> Result<()> {
            let mut state = self.vault.lock();
            state.records.retain(|r| !self.matches(r));
            state.records.push(Record {
                service: self.service.clone(),
                account: self.account.clone(),
                value: value.to_vec(),
            });
            state.sync()
        }
        fn get_secret(&self) -> Result<Vec<u8>> {
            self.vault
                .lock()
                .records
                .iter()
                .find(|r| self.matches(r))
                .map(|r| r.value.clone())
                .ok_or(Error::NoEntry)
        }
        fn delete_credential(&self) -> Result<()> {
            let mut state = self.vault.lock();
            #[cfg(target_os = "macos")]
            if self.service == crate::auth::CREDENTIAL_SERVICE {
                // Forget the whole account, including SSO, even when the assistant
                // has not been opened since a restart.
                state.records.clear();
                if let Some(disk) = &state.disk {
                    disk.forget()
                        .map_err(|e| Error::NoStorageAccess(e.into()))?;
                }
                return Ok(());
            }
            let index = state
                .records
                .iter()
                .position(|r| self.matches(r))
                .ok_or(Error::NoEntry)?;
            state.records.remove(index);
            state.sync()
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::vault::Vault;
    use keyring::Error;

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
