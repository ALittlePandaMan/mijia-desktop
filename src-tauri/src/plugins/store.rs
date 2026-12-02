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
    pub current: Origin,
    pub previous: Option<Origin>,
    pub enabled: bool,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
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
                serde_json::from_slice(&read_limited(&path, 256 * 1024)?).map_err(|_| storage())?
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

    pub fn list(&self) -> InstalledList {
        let mut list = InstalledList {
            installed: Vec::new(),
            broken: Vec::new(),
        };
        for (id, slot) in &self.slots {
            match self.manifests.get(id) {
                Some(manifest) => list.installed.push(Installed {
                    manifest: manifest.clone(),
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
        crate::app_settings::atomic_write(&self.root.join("installed.json"), &data)
            .map_err(|_| storage())?;
        self.slots = next;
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
        slots.insert(
            id.clone(),
            Slot {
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
