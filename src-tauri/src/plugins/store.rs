use super::{
    github::{sha256, Source},
    extensions::{ActionKind, Field},
    invalid,
    package::{self, digest_valid, identifier, Manifest, Package, MAX_ZIP},
    AppError, Result,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_INSTALLED: usize = 64;

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub(super) enum Origin {
    GitHub { source: Source },
    File {
        digest: String,
        #[serde(default, rename = "verifiedRepo", skip_serializing_if = "Option::is_none")]
        verified_repo: Option<String>,
    },
}
impl Origin {
    pub fn digest(&self) -> &str {
        match self {
            Self::GitHub { source } => &source.digest,
            Self::File { digest, .. } => digest,
        }
    }
    fn valid(&self) -> bool {
        match self {
            Self::GitHub { source } => source.valid(),
            Self::File { digest, verified_repo } => {
                digest_valid(digest)
                    && verified_repo.as_deref().is_none_or(|repo| super::github::parse_repository(repo).is_ok())
            }
        }
    }
    pub(super) fn verified_repo(&self) -> Option<&str> {
        match self {
            Self::GitHub { source } => Some(&source.repo),
            Self::File { verified_repo, .. } => verified_repo.as_deref(),
        }
    }

    fn has_verified_publisher(&self, candidate: &Self, mode: InstallMode) -> bool {
        if matches!(mode, InstallMode::Release { verified_file: true, .. })
            && matches!(self, Self::File { .. })
            && matches!(candidate, Self::GitHub { .. })
        {
            // The version target checked the old ZIP's exact release digest for the candidate repository.
            return self.verified_repo().is_none_or(|old| candidate.verified_repo().is_some_and(|new| old.eq_ignore_ascii_case(new)));
        }
        self.verified_repo().zip(candidate.verified_repo()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    }

    fn same_publisher(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::GitHub { source: a }, Self::GitHub { source: b }) => {
                a.repo.eq_ignore_ascii_case(&b.repo) && (!a.follows_catalog() || b.follows_catalog())
            }
            (Self::File { .. }, Self::File { .. }) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Slot {
    #[serde(default)]
    pub values: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    secret_keys: BTreeMap<String, uuid::Uuid>,
    pub current: Origin,
    pub previous: Option<Origin>,
    pub enabled: bool,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    settings: BTreeMap<String, serde_json::Value>,
    manifest: Manifest,
    origin: Origin,
    enabled: bool,
    rollback: bool,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Broken {
    pub id: String,
    pub issue: AppError,
}
#[derive(Serialize)]
pub struct InstalledList {
    pub installed: Vec<Installed>,
    pub broken: Vec<Broken>,
}

pub(super) struct Store {
    root: PathBuf,
    slots: BTreeMap<String, Slot>,
    manifests: BTreeMap<String, Manifest>,
    issues: BTreeMap<String, AppError>,
    rollback_versions: HashSet<String>,
}
#[derive(Clone, Copy)]
pub(super) enum InstallMode {
    Default,
    Release { history: bool, verified_file: bool },
}
fn retained_secrets(
    slot: &Slot,
    old: &Manifest,
    next: &Manifest,
    origin: &Origin,
    mode: InstallMode,
) -> BTreeMap<String, uuid::Uuid> {
    let forward = semver::Version::parse(&next.version).ok().zip(semver::Version::parse(&old.version).ok())
        .is_some_and(|(next, old)| next > old);
    if !forward || !slot.current.has_verified_publisher(origin, mode)
        || !next.extensions.permissions.is_subset(&old.extensions.permissions)
    {
        return BTreeMap::new();
    }

    let is_secret = |manifest: &Manifest, key: &str| {
        manifest.extensions.settings.iter().any(|setting| setting.id == key && matches!(setting.spec, Field::Secret {}))
    };
    slot.secret_keys.iter().filter(|(key, _)| {
        is_secret(old, key) && is_secret(next, key)
            && next.extensions.actions.iter().all(|action| {
                let ActionKind::Http { url, method, bearer: Some(bearer) } = &action.operation else {
                    return true;
                };
                if bearer != *key {
                    return true;
                }
                let target = url::Url::parse(url);
                target.is_ok() && old.extensions.actions.iter().any(|old_action| {
                    matches!(&old_action.operation, ActionKind::Http { url: old_url, method: old_method, bearer: Some(old_bearer) }
                        if old_bearer == *key && old_method == method && url::Url::parse(old_url) == target)
                })
            })
    }).map(|(name, handle)| (name.clone(), *handle)).collect()
}

fn storage() -> AppError {
    AppError::new("pluginStorage", "无法读取或保存插件。", true)
}
pub(super) fn read_limited(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = fs::File::open(path).map_err(|_| storage())?;
    let meta = file.metadata().map_err(|_| storage())?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err(invalid("插件文件大小或类型无效。"));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| storage())?;
    if bytes.len() > limit {
        return Err(invalid("插件文件过大。"));
    }
    Ok(bytes)
}
impl Store {
    pub fn open(root: PathBuf) -> Result<Self> {
        let path = root.join("installed.json");
        let slots: BTreeMap<String, Slot> = match fs::metadata(&path) {
            Ok(_) => {
                serde_json::from_slice(&read_limited(&path, 2 * 1024 * 1024)?).map_err(|_| storage())?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(_) => return Err(storage()),
        };
        if slots.len() > MAX_INSTALLED
            || slots.iter().any(|(id, slot)| {
                !identifier(id)
                    || !slot.current.valid()
                    || slot.previous.as_ref().is_some_and(|source| !source.valid())
            })
        {
            return Err(storage());
        }
        let mut store = Self {
            root,
            slots,
            manifests: BTreeMap::new(),
            issues: BTreeMap::new(),
            rollback_versions: HashSet::new(),
        };
        for (id, slot) in &store.slots {
            match store.load(id, &slot.current) {
                Ok(package) => {
                    store.manifests.insert(id.clone(), package.manifest);
                    if slot.previous.as_ref().is_some_and(|origin| store.load(id, origin).is_ok()) {
                        store.rollback_versions.insert(id.clone());
                    }
                }
                Err(mut issue) => {
                    if issue.kind == "pluginLegacyApi" {
                        issue.message = "此插件使用旧版接口。请先卸载，再从插件商店或本地 ZIP 安装新版。".into();
                    }
                    store.issues.insert(id.clone(), issue);
                }
            }
        }
        store.collect_credentials();
        store.remove_unused();
        Ok(store)
    }
    fn blob(&self, digest: &str) -> PathBuf {
        self.root.join(format!("{digest}.zip"))
    }

    pub fn load(&self, id: &str, origin: &Origin) -> Result<Package> {
        Self::load_at(&self.root, id, origin)
    }
    pub fn load_at(root: &Path, id: &str, origin: &Origin) -> Result<Package> {
        let bytes = read_limited(&root.join(format!("{}.zip", origin.digest())), MAX_ZIP)?;
        if sha256(&bytes) != origin.digest() {
            return Err(storage());
        }
        let package = package::decode(&bytes)?;
        if package.manifest.id != id {
            return Err(storage());
        }
        Ok(package)
    }
    pub fn slot(&self, id: &str) -> Option<&Slot> {
        self.slots.get(id)
    }
    pub fn manifest(&self, id: &str) -> Option<&Manifest> {
        self.manifests.get(id)
    }
    pub fn installed_packages(&self) -> impl Iterator<Item = (&Manifest, &Origin)> {
        self.slots.iter().filter_map(|(id, slot)| Some((self.manifests.get(id)?, &slot.current)))
    }
    pub fn enabled(&self) -> impl Iterator<Item = (&Manifest, &Origin)> {
        self.slots
            .iter()
            .filter(|(_, slot)| slot.enabled)
            .filter_map(|(id, slot)| Some((self.manifests.get(id)?, &slot.current)))
    }

    fn secret(key: uuid::Uuid) -> Result<keyring::Entry> {
        keyring::Entry::new("mijia.desktop.plugin.v2", &key.to_string()).map_err(|_| storage())
    }
    // Record the handle before creating the OS credential. A crash at either side of
    // installing the new slot leaves enough information to collect the unused handle.
    fn credential_marker(&self, key: uuid::Uuid) -> PathBuf {
        self.root.join("credentials").join(key.to_string())
    }
    fn collect_credentials(&self) {
        let Ok(entries) = fs::read_dir(self.root.join("credentials")) else { return };
        let live: HashSet<_> = self.slots.values().flat_map(|s| s.secret_keys.values().copied()).collect();
        for entry in entries.flatten() {
            let Some(key) = entry.file_name().to_str().and_then(|name| uuid::Uuid::parse_str(name).ok()) else { continue };
            if live.contains(&key) { continue; }
            if let Ok(secret) = Self::secret(key) {
                if matches!(secret.delete_credential(), Ok(()) | Err(keyring::Error::NoEntry)) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
    pub fn local_value(&self, plugin: &str, card: &str, control: &package::Control) -> Option<serde_json::Value> {
        let fallback = control.local_default.as_ref()?;
        let key = format!("{card}/{}", control.id);
        Some(self.slot(plugin)?.values.get(&key).filter(|value| control.accepts(value)).unwrap_or(fallback).clone())
    }

    pub fn set_local_value(&mut self, plugin: &str, digest: &str, card: &str, control: &package::Control, value: serde_json::Value) -> Result<()> {
        if control.local_default.is_none() || !control.accepts(&value) {
            return Err(invalid("外设配置值超出声明范围。"));
        }
        let mut slots = self.slots.clone();
        let slot = slots.get_mut(plugin).filter(|slot| slot.enabled && slot.current.digest() == digest).ok_or_else(storage)?;
        let key = format!("{card}/{}", control.id);
        if !slot.values.contains_key(&key)
            && slot.values.keys().filter(|key| key.starts_with(super::PERIPHERAL_CARD_PREFIX)).count() >= 256 {
            return Err(invalid("插件的外设配置数量已达上限。"));
        }
        slot.values.insert(key, value);
        self.save(slots)
    }

    pub fn settings(&self, id: &str) -> BTreeMap<String, serde_json::Value> {
        let mut out = BTreeMap::new();
        if let (Some(ext), Some(slot)) = (self.manifest(id).map(|m| &m.extensions), self.slot(id)) {
            for field in &ext.settings {
                let value = match field.spec {
                    super::extensions::Field::Secret {} => serde_json::Value::Bool(slot.secret_keys.contains_key(&field.id)),
                    _ => slot.values.get(&field.id).filter(|v|field.spec.accepts(v)).cloned().unwrap_or_else(||field.spec.default_value()),
                };
                out.insert(field.id.clone(),value);
            }
        }
        out
    }
    pub fn configure(&mut self, id:&str, digest:&str, key:&str, value:serde_json::Value) -> Result<()> {
        let field = self.manifest(id).map(|m| &m.extensions).and_then(|e|e.settings.iter().find(|f|f.id==key))
            .ok_or_else(||invalid("未声明的配置项。"))?;
        let mut slots = self.slots.clone();
        let slot = slots.get_mut(id).filter(|s|s.current.digest()==digest).ok_or_else(storage)?;
        if matches!(field.spec, super::extensions::Field::Secret {}) {
            let text=value.as_str().filter(|s|s.len()<=1024 && !s.chars().any(char::is_control)).ok_or_else(||invalid("密钥格式无效。"))?;
            if text.is_empty() {
                slot.secret_keys.remove(key);
            } else {
                let token = uuid::Uuid::new_v4();
                let entry = Self::secret(token)?;
                crate::app_settings::atomic_write(&self.credential_marker(token), b"").map_err(|_| storage())?;
                if entry.set_password(text).is_err() {
                    self.collect_credentials();
                    return Err(storage());
                }
                slot.secret_keys.insert(key.to_owned(), token);
                let result = self.save(slots);
                if result.is_err() { self.collect_credentials(); }
                return result;
            }
        } else {
            if !field.spec.accepts(&value) {return Err(invalid("配置值超出声明范围。"));}
            slot.values.insert(key.to_owned(),value);
        }
        self.save(slots)
    }
    pub fn admitted_action(&self, id:&str, digest:&str, name:&str) -> Result<(&Origin, &super::extensions::ActionKind)> {
        let slot=self.slot(id).filter(|s|s.enabled && s.current.digest()==digest).ok_or_else(super::cancelled)?;
        let action=self.manifest(id).map(|m| &m.extensions)
            .and_then(|ext|ext.actions.iter().find(|action|action.id==name)).ok_or_else(super::cancelled)?;
        Ok((&slot.current,&action.operation))
    }
    pub fn credential(&self,id:&str,key:&str)->Result<String>{
        let token=self.slot(id).and_then(|s|s.secret_keys.get(key)).ok_or_else(||invalid("尚未设置插件密钥。"))?;
        Self::secret(*token)?.get_password().map_err(|_|storage())
    }
    pub fn list(&self) -> InstalledList {
        let mut list = InstalledList {
            installed: Vec::new(),
            broken: Vec::new(),
        };
        for (id, slot) in &self.slots {
            match self.manifests.get(id) {
                Some(manifest) => list.installed.push(Installed {
                    manifest: manifest.clone(),
                    settings: self.settings(id),
                    origin: slot.current.clone(),
                    enabled: slot.enabled,
                    rollback: self.rollback_versions.contains(id),
                }),
                None => list.broken.push(Broken {
                    id: id.clone(),
                    issue: self.issues.get(id).cloned().unwrap_or_else(storage),
                }),
            }
        }
        list
    }
    fn save(&mut self, next: BTreeMap<String, Slot>) -> Result<()> {
        let data = serde_json::to_vec_pretty(&next).map_err(|_| storage())?;
        if data.len() > 2 * 1024 * 1024 { return Err(storage()); }
        crate::app_settings::atomic_write(&self.root.join("installed.json"), &data)
            .map_err(|_| storage())?;
        self.slots = next;
        self.collect_credentials();
        self.remove_unused();
        Ok(())
    }
    fn remove_unused(&self) {
        let live: HashSet<_> = self
            .slots
            .values()
            .flat_map(|slot| {
                std::iter::once(slot.current.digest())
                    .chain(slot.previous.iter().map(Origin::digest))
            })
            .collect();
        let Ok(files) = fs::read_dir(&self.root) else {
            return;
        };
        for file in files.flatten() {
            let name = file.file_name();
            let Some(name) = name.to_str() else { continue; };
            let expired_archive = name.strip_suffix(".zip")
                .is_some_and(|digest| digest_valid(digest) && !live.contains(digest));
            let retired_profile = name.strip_suffix(".system-review").is_some_and(digest_valid);
            if expired_archive || retired_profile {
                let _ = fs::remove_file(file.path());
            }
        }
    }
    pub fn validate_install(&self, manifest: &Manifest, origin: &Origin, mode: InstallMode) -> Result<()> {
        if let Some(issue) = self.issues.get(&manifest.id).filter(|e| e.kind == "pluginLegacyApi") {
            return Err(issue.clone());
        }
        if let Some(old) = self.slot(&manifest.id) {
            let verified_file = matches!(mode, InstallMode::Release { verified_file: true, .. })
                && matches!(&old.current, Origin::File { .. })
                && matches!(origin, Origin::GitHub { source } if source.follows_catalog());
            if !old.current.same_publisher(origin) && !verified_file {
                return Err(invalid("此插件 ID 已绑定到其他来源。"));
            }
            if let Some(installed) = self.manifest(&manifest.id) {
                let current = semver::Version::parse(&installed.version).map_err(|_| storage())?;
                let candidate = semver::Version::parse(&manifest.version).map_err(|_| storage())?;
                let history = matches!(mode, InstallMode::Release { history: true, .. });
                if origin.digest() != old.current.digest()
                    && (candidate == current || (!history && candidate < current))
                {
                    return Err(invalid("新插件的版本须高于已安装版本。"));
                }
            }
        } else if self.slots.len() >= MAX_INSTALLED {
            return Err(invalid("已达到插件安装数量上限。"));
        }
        Ok(())
    }
    pub fn install(&mut self, package: Package, origin: Origin, bytes: &[u8]) -> Result<()> {
        self.install_version(package, origin, bytes, InstallMode::Default)
    }
    pub fn install_version(&mut self, package: Package, origin: Origin, bytes: &[u8], mode: InstallMode) -> Result<()> {
        let id = package.manifest.id.clone();
        self.validate_install(&package.manifest, &origin, mode)?;
        if self
            .slots
            .get(&id)
            .is_some_and(|slot| slot.current == origin)
        {
            return Ok(());
        }
        if sha256(bytes) != origin.digest() {
            return Err(invalid("插件包 SHA-256 校验失败。"));
        }
        if let (Some(old), Origin::File { digest, verified_repo: Some(_) }) = (self.slot(&id), &origin) {
            if matches!(&old.current, Origin::File { digest: current, verified_repo: None } if current == digest) {
                let mut slots = self.slots.clone();
                slots.get_mut(&id).ok_or_else(storage)?.current = origin;
                return self.save(slots);
            }
        }
        if self.slot(&id).is_some_and(|slot| {
            matches!((&slot.current, &origin),
                (Origin::File { digest: a, .. }, Origin::File { digest: b, .. }) if a == b)
        }) {
            return Ok(());
        }
        crate::app_settings::atomic_write(&self.blob(origin.digest()), bytes)
            .map_err(|_| storage())?;
        let mut slots = self.slots.clone();
        let previous = slots.get(&id).filter(|_| self.manifests.contains_key(&id)).map(|slot| slot.current.clone());
        // Upgrades always require a fresh enable.
        let mut values = slots.get(&id).map(|slot| slot.values.clone()).unwrap_or_default();
        values.retain(|key, value| {
            // A binding authorizes an endpoint described by this exact installed package.
            !package.manifest.devices.iter().any(|model| {
                model.local_http.as_ref().is_some_and(|http| http.address_setting == *key)
            }) && package.manifest.extensions.settings.iter().any(|setting| {
                setting.id == *key && setting.spec.accepts(value)
            })
        });
        let secret_keys = slots.get(&id).zip(self.manifest(&id)).map_or_else(BTreeMap::new, |(slot, old)| {
            retained_secrets(slot, old, &package.manifest, &origin, mode)
        });
        let can_rollback = previous.is_some();
        slots.insert(
            id.clone(),
            Slot {
                values, secret_keys,
                current: origin,
                previous,
                enabled: false,
            },
        );
        self.save(slots)?;
        if can_rollback {
            self.rollback_versions.insert(id.clone());
        } else {
            self.rollback_versions.remove(&id);
        }
        self.issues.remove(&id);
        self.manifests.insert(id, package.manifest);
        Ok(())
    }
    pub fn enable(&mut self, id: &str, enabled: bool) -> Result<()> {
        if let Some(issue) = self.issues.get(id) {
            return Err(issue.clone());
        }
        let mut slots = self.slots.clone();
        slots.get_mut(id).ok_or_else(storage)?.enabled = enabled;
        self.save(slots)
    }
    pub fn rollback(&mut self, id: &str) -> Result<()> {
        if let Some(issue) = self.issues.get(id) {
            return Err(issue.clone());
        }
        if !self.rollback_versions.contains(id) {
            return Err(invalid("没有可回退的兼容版本。"));
        }
        let mut slots = self.slots.clone();
        let slot = slots.get_mut(id).ok_or_else(storage)?;
        let previous = slot
            .previous
            .take()
            .ok_or_else(|| invalid("没有可回退的版本。"))?;
        let package = self.load(id, &previous)?;
        super::package::Guest::new(&package.adapter)?;
        slot.secret_keys.clear();
        for model in &package.manifest.devices {
            if let Some(http) = &model.local_http {
                slot.values.remove(&http.address_setting);
            }
        }
        slot.current = previous;
        slot.enabled = false;
        self.save(slots)?;
        self.rollback_versions.remove(id);
        self.manifests.insert(id.to_owned(), package.manifest);
        Ok(())
    }
    pub fn uninstall(&mut self, id: &str) -> Result<()> {
        let mut slots = self.slots.clone();
        if slots.remove(id).is_none() {
            return Ok(());
        }
        self.save(slots)?;
        self.manifests.remove(id);
        self.issues.remove(id);
        self.rollback_versions.remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Cursor, Write};

    fn tool_manifest(version: &str) -> serde_json::Value {
        json!({
            "pluginApi": 2, "id": "demo.credentials", "name": "Example", "version": version,
            "description": "Offline test", "host": "*",
            "extensions": {
                "permissions": ["https"],
                "settings": [{"id": "token", "label": "Token", "kind": "secret"}],
                "actions": [{"id": "fetch", "label": "Fetch", "kind": "http", "method": "GET",
                    "url": "https://example.org/info", "bearer": "token"}]
            }
        })
    }

    fn module_zip(value: &serde_json::Value) -> (Package, Vec<u8>) {
        let wasm = wat::parse_str(r#"(module (memory (export "memory") 1)
            (func (export "plugin_buffer_v1") (result i32) i32.const 32768)
            (func (export "plugin_step_v1") (param i32) (result i32) i32.const 0))"#).unwrap();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(value.to_string().as_bytes()).unwrap();
        zip.start_file("adapter.wasm", options).unwrap();
        zip.write_all(&wasm).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        (package::parse(&bytes).unwrap(), bytes)
    }

    fn release(repo: &str, bytes: &[u8]) -> Origin {
        Origin::GitHub { source: Source {
            repo: repo.into(), tag: "v1".into(), digest: sha256(bytes), asset_id: 1,
            curated: true, catalog_history: false,
        }}
    }

    #[test]
    fn requires_verified_publisher_and_unchanged_bearer_destinations() {
        let old: Manifest = serde_json::from_value(tool_manifest("0.1.0")).unwrap();
        let key = uuid::Uuid::new_v4();
        let mut slot = Slot {
            values: BTreeMap::new(), secret_keys: BTreeMap::from([("token".into(), key)]),
            current: release("example/plugin", b"first"), previous: None, enabled: true,
        };
        let new = release("EXAMPLE/plugin", b"second");
        let candidate = tool_manifest("0.1.1");
        let retain = |slot: &Slot, value: &serde_json::Value, origin: &Origin, mode| {
            retained_secrets(slot, &old, &serde_json::from_value(value.clone()).unwrap(), origin, mode)
        };
        assert_eq!(retain(&slot, &candidate, &new, InstallMode::Default)["token"], key);
        assert!(retain(&slot, &candidate, &release("other/plugin", b"second"), InstallMode::Default).is_empty());
        assert!(retain(&slot, &tool_manifest("0.0.9"), &new, InstallMode::Default).is_empty());
        for (key, value) in [("url", json!("https://example.org/new")), ("method", json!("POST"))] {
            let mut expanded = candidate.clone();
            expanded["extensions"]["actions"][0][key] = value;
            assert!(retain(&slot, &expanded, &new, InstallMode::Default).is_empty());
        }
        let mut expanded = candidate.clone();
        expanded["extensions"]["permissions"] = json!(["https", "hid"]);
        assert!(retain(&slot, &expanded, &new, InstallMode::Default).is_empty());
        let mut removed = candidate.clone();
        removed["extensions"]["settings"] = json!([]);
        removed["extensions"]["actions"] = json!([]);
        assert!(retain(&slot, &removed, &new, InstallMode::Default).is_empty());
        slot.current = Origin::File { digest: "1".repeat(64), verified_repo: None };
        let verified = Origin::File { digest: "2".repeat(64), verified_repo: Some("example/plugin".into()) };
        assert!(retain(&slot, &candidate, &verified, InstallMode::Default).is_empty());
        let verified_release = InstallMode::Release { history: false, verified_file: true };
        assert_eq!(retain(&slot, &candidate, &new, verified_release)["token"], key);
        slot.current = Origin::File { digest: "1".repeat(64), verified_repo: Some("example/plugin".into()) };
        assert_eq!(retain(&slot, &candidate, &verified, InstallMode::Default)["token"], key);
    }

    #[test]
    fn preserves_a_secret_reference_through_commit_and_leaves_it_live_on_save_failure() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().into()).unwrap();
        let id = "demo.credentials";
        let (old, old_bytes) = module_zip(&tool_manifest("0.1.0"));
        store.install(old, release("example/plugin", &old_bytes), &old_bytes).unwrap();
        let key = uuid::Uuid::new_v4();
        let mut slots = store.slots.clone();
        slots.get_mut(id).unwrap().secret_keys.insert("token".into(), key);
        store.save(slots).unwrap();

        // UUIDs are only test references, with no credential marker or system entry.
        let installed = dir.path().join("installed.json");
        let backup = dir.path().join("test-backup.json");
        let (next, next_bytes) = module_zip(&tool_manifest("0.1.1"));
        std::fs::rename(&installed, &backup).unwrap();
        std::fs::create_dir(&installed).unwrap();
        assert!(store.install(next, release("example/plugin", &next_bytes), &next_bytes).is_err());
        assert_eq!(store.slot(id).unwrap().secret_keys["token"], key);
        assert_eq!(store.manifest(id).unwrap().version, "0.1.0");

        std::fs::remove_dir(installed.clone()).unwrap();
        std::fs::rename(backup, installed).unwrap();
        store.install(package::parse(&next_bytes).unwrap(), release("example/plugin", &next_bytes), &next_bytes).unwrap();
        let mut reopened = Store::open(dir.path().into()).unwrap();
        assert_eq!(reopened.slot(id).unwrap().secret_keys["token"], key);
        assert_eq!(reopened.settings(id)["token"], true);
        assert!(!reopened.slot(id).unwrap().enabled);
        reopened.rollback(id).unwrap();
        assert!(reopened.slot(id).unwrap().secret_keys.is_empty());
    }
}
