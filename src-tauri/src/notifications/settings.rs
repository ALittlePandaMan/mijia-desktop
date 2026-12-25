use super::catalog::{Kind, Signal};
use crate::{
    app_settings::{atomic_write, directory, storage},
    error::{AppError, Result},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};
const LIMIT: u64 = 2 * 1024 * 1024;
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    pub home: String,
    pub device: String,
    pub event: String,
    pub low: Option<f64>,
    pub high: Option<f64>,
}
impl Selection {
    pub fn validate(&self, s: &Signal) -> bool {
        if self.event != s.id {
            return false;
        }
        if !matches!(s.kind, Kind::Threshold(_)) {
            return self.low.is_none() && self.high.is_none();
        }
        let Some([min, max]) = s.range else {
            return false;
        };
        (self.low.is_some() || self.high.is_some())
            && (s.low.is_none() || self.high.is_none() && self.low.is_some())
            && self.low.is_none_or(|x| x >= min && x < max)
            && self.high.is_none_or(|x| x > min && x <= max)
            && !matches!((self.low,self.high),(Some(a),Some(b)) if a>=b)
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preferences {
    pub enabled: bool,
    pub background: bool,
    pub private: bool,
    pub rules: Vec<Selection>,
}
impl Preferences {
    pub fn active(&self) -> bool {
        self.enabled && !self.rules.is_empty()
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct File {
    pub version: u32,
    pub revision: u64,
    pub owner: PathBuf,
    #[serde(default)]
    pub portable: bool,
    pub paused: bool,
    pub active: String,
    pub accounts: BTreeMap<String, Preferences>,
}
impl Default for File {
    fn default() -> Self {
        Self {
            version: 1,
            revision: 0,
            portable: false,
            owner: Default::default(),
            paused: false,
            active: String::new(),
            accounts: Default::default(),
        }
    }
}
impl File {
    pub fn path() -> Result<PathBuf> {
        Ok(directory()?.join("notifications-v1.json"))
    }
    pub fn load() -> Result<Self> {
        Self::read(&Self::path()?)
    }
    pub fn read(path: &Path) -> Result<Self> {
        let mut data = vec![];
        match std::fs::File::open(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            f => f
                .map_err(storage)?
                .take(LIMIT + 1)
                .read_to_end(&mut data)
                .map_err(storage)?,
        };
        if data.len() as u64 > LIMIT {
            return Err(storage("size"));
        }
        let mut file: File = serde_json::from_slice(&data).map_err(storage)?;
        if file.version != 1 || file.accounts.values().any(|v| v.rules.len() > 4096) {
            return Err(storage("format"));
        }
        // This legacy ID was global. Numeric IDs are device-specific and must
        // be matched against the exact spec (e.g. 2.1.yes can be a door sensor).
        for preferences in file.accounts.values_mut() {
            preferences.rules.retain(|r| r.event != "online");
        }
        Ok(file)
    }
    pub fn save(&mut self, path: &Path) -> Result<()> {
        self.revision = self.revision.checked_add(1).ok_or_else(AppError::stale)?;
        let data = serde_json::to_vec(self).map_err(storage)?;
        if data.len() as u64 > LIMIT {
            return Err(storage("size"));
        }
        atomic_write(path, &data)
    }
    pub fn current(&self) -> Option<&Preferences> {
        self.accounts
            .get(&self.active)
            .filter(|p| p.active() && !self.paused)
    }
    pub fn editing(&self, account: &str) -> bool {
        self.owned()
            && self.active == account
            && self.accounts.get(account).is_some_and(|p| p.enabled)
    }
    pub fn owned(&self) -> bool {
        std::env::current_exe().is_ok_and(|p| self.owner == p)
    }
}
pub fn hash(data: impl Serialize) -> String {
    crate::mcp_core::fingerprint(&data)
}
pub fn scope(c: &crate::auth::Credentials) -> String {
    hash((&c.user_id, &c.region))
}
