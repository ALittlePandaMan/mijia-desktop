use super::{
    github::{sha256, Source},
    invalid,
    package::{digest_valid, identifier, Manifest, Package, MAX_ZIP},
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
    File { digest: String },
}
impl Origin {
    pub fn digest(&self) -> &str {
        match self {
            Self::GitHub { source } => &source.digest,
            Self::File { digest } => digest,
        }
    }
    fn valid(&self) -> bool {
        match self {
            Self::GitHub { source } => source.valid(),
            Self::File { digest } => digest_valid(digest),
        }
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
}
#[derive(Clone, Copy)]
pub(super) enum InstallMode {
    Default,
    Release { history: bool, verified_file: bool },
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
        };
        for (id, slot) in &store.slots {
            if let Ok(package) = store.load(id, &slot.current) {
                store.manifests.insert(id.clone(), package.manifest);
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
        let package = Package::decode(&bytes)?;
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
    pub fn settings(&self, id: &str) -> BTreeMap<String, serde_json::Value> {
        let mut out = BTreeMap::new();
        if let (Some(ext), Some(slot)) = (self.manifest(id).and_then(|m|m.extensions.as_ref()), self.slot(id)) {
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
        let field = self.manifest(id).and_then(|m|m.extensions.as_ref()).and_then(|e|e.settings.iter().find(|f|f.id==key))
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
        let action=self.manifest(id).and_then(|m|m.extensions.as_ref())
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
                    rollback: slot.previous.is_some(),
                }),
                None => list.broken.push(Broken { id: id.clone() }),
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
            let Some(digest) = name.to_str().and_then(|name| name.strip_suffix(".zip")) else {
                continue;
            };
            if digest_valid(digest) && !live.contains(digest) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
    pub fn validate_install(&self, manifest: &Manifest, origin: &Origin, mode: InstallMode) -> Result<()> {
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
        crate::app_settings::atomic_write(&self.blob(origin.digest()), bytes)
            .map_err(|_| storage())?;
        let mut slots = self.slots.clone();
        let previous = slots.get(&id).map(|slot| slot.current.clone());
        // Upgrades always require a fresh enable. Only ordinary compatible preferences migrate.
        let mut values=slots.get(&id).map(|s|s.values.clone()).unwrap_or_default();
        values.retain(|key,value| package.manifest.extensions.as_ref().is_some_and(|e|e.settings.iter().any(|s|s.id==*key && s.spec.accepts(value))));
        slots.insert(
            id.clone(),
            Slot {
                values, secret_keys: BTreeMap::new(),
                current: origin,
                previous,
                enabled: false,
            },
        );
        self.save(slots)?;
        self.manifests.insert(id, package.manifest);
        Ok(())
    }
    pub fn enable(&mut self, id: &str, enabled: bool) -> Result<()> {
        if enabled && !self.manifests.contains_key(id) {
            return Err(storage());
        }
        let mut slots = self.slots.clone();
        slots.get_mut(id).ok_or_else(storage)?.enabled = enabled;
        self.save(slots)
    }
    pub fn rollback(&mut self, id: &str) -> Result<()> {
        let mut slots = self.slots.clone();
        let slot = slots.get_mut(id).ok_or_else(storage)?;
        let previous = slot
            .previous
            .take()
            .ok_or_else(|| invalid("没有可回退的版本。"))?;
        let package = self.load(id, &previous)?;
        super::package::Guest::new(&package.adapter)?;
        slot.secret_keys.clear();
        slot.current = previous;
        slot.enabled = false;
        self.save(slots)?;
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
        Ok(())
    }
}
