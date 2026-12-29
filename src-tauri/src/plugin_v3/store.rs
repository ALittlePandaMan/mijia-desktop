//! Plugin API v3 package store (`plugins-v3/`), ZIP/Link import, platform compatibility gates
//! (Gates 2 & 3), and 80ms debounced hot-reload support.
use super::{
    manifest::{
        check_platform_compatibility, is_allowed_bitmap_asset_path, validate_manifest_structure,
        HostPlatform, PlatformCompatibilityError, PluginManifestV3, RuntimeSpec, MAX_ASSET_BYTES,
    },
    runtime_js::validate_esm_package,
    runtime_sidecar::{
        compute_sidecar_approval_digest, resolve_sidecar_binary, verify_sidecar_package_digests,
    },
    scope::PluginRuntimeStatus,
};
#[cfg(feature = "desktop")]
use super::manifest::{
    is_safe_relative_path, MAX_JS_BYTES, MAX_JS_FILES, MAX_JS_ZIP_BYTES, MAX_SIDECAR_ZIP_BYTES,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(feature = "desktop")]
use std::io::Read;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum PluginSource {
    Installed,
    Linked { path: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoredPluginRecord {
    pub id: String,
    pub source: PluginSource,
    pub enabled: bool,
    #[serde(default)]
    pub reload_epoch: u64,
    /// SHA-256 digest explicitly approved by the user via the L3 high-risk confirmation dialog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_sidecar_sha256: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoreStateFile {
    #[serde(default)]
    plugins: BTreeMap<String, StoredPluginRecord>,
    /// Persisted user preference for `standard.*` Service Seam default providers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    standard_service_providers: BTreeMap<String, String>,
    /// Persisted default-closed per-plugin `ctx.mijia` home/read/write/scene grants.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    mijia_grants: BTreeMap<String, super::mijia_bridge::MijiaPluginGrant>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginStoreError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<PlatformCompatibilityError>,
}

impl PluginStoreError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            compatibility: None,
        }
    }

    pub fn from_compat(err: PlatformCompatibilityError) -> Self {
        let message = if err.host_too_old {
            format!(
                "当前客户端版本过低，该插件要求宿主版本 >= {}。",
                err.min_host.as_deref().unwrap_or("未知")
            )
        } else if let Some(hint) = err.hints.iter().find(|h| {
            h.severity == super::manifest::CapabilityHintSeverity::Error
        }) {
            hint.message.clone()
        } else {
            format!(
                "当前平台（{}）暂不支持该插件所需能力。",
                err.current_platform.as_str()
            )
        };
        Self {
            code: err.code.clone(),
            message,
            compatibility: Some(err),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedPluginEntry {
    pub record: StoredPluginRecord,
    pub root: PathBuf,
    pub manifest: Option<PluginManifestV3>,
    pub status: PluginRuntimeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility_error: Option<PlatformCompatibilityError>,
}

/// Manages `<app_local_data_dir>/plugins-v3/` state, installed archives, and linked dev directories.
pub struct PluginV3Store {
    root: PathBuf,
    state: StoreStateFile,
}

impl PluginV3Store {
    pub fn open(root: PathBuf) -> Result<Self, PluginStoreError> {
        let state_path = root.join("state.json");
        let state = match fs::read(&state_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| PluginStoreError::new("pluginStorage", "插件状态索引损坏。"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => StoreStateFile::default(),
            Err(_) => {
                return Err(PluginStoreError::new(
                    "pluginStorage",
                    "无法读取插件状态索引。",
                ))
            }
        };
        Ok(Self { root, state })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn installed_dir(&self) -> PathBuf {
        self.root.join("installed")
    }

    pub fn plugin_root_for(&self, plugin_id: &str) -> Option<PathBuf> {
        let rec = self.state.plugins.get(plugin_id)?;
        match &rec.source {
            PluginSource::Installed => Some(self.installed_dir().join(plugin_id)),
            PluginSource::Linked { path } => Some(PathBuf::from(path)),
        }
    }

    pub fn records(&self) -> impl Iterator<Item = &StoredPluginRecord> {
        self.state.plugins.values()
    }

    pub fn get_record(&self, plugin_id: &str) -> Option<&StoredPluginRecord> {
        self.state.plugins.get(plugin_id)
    }

    pub fn standard_service_providers(&self) -> BTreeMap<String, String> {
        self.state.standard_service_providers.clone()
    }

    pub fn set_standard_service_provider(
        &mut self,
        service_name: &str,
        provider_plugin_id: &str,
    ) -> Result<(), PluginStoreError> {
        self.state
            .standard_service_providers
            .insert(service_name.to_owned(), provider_plugin_id.to_owned());
        self.save()
    }

    pub fn mijia_grants(&self) -> BTreeMap<String, super::mijia_bridge::MijiaPluginGrant> {
        self.state.mijia_grants.clone()
    }

    pub fn set_mijia_grant(
        &mut self,
        plugin_id: &str,
        grant: super::mijia_bridge::MijiaPluginGrant,
    ) -> Result<(), PluginStoreError> {
        self.state.mijia_grants.insert(plugin_id.to_owned(), grant);
        self.save()
    }

    fn save(&self) -> Result<(), PluginStoreError> {
        fs::create_dir_all(&self.root)
            .map_err(|_| PluginStoreError::new("pluginStorage", "无法创建插件存储目录。"))?;
        let path = self.root.join("state.json");
        let tmp = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(&self.state)
            .map_err(|_| PluginStoreError::new("pluginStorage", "无法序列化插件状态。"))?;
        fs::write(&tmp, bytes)
            .map_err(|_| PluginStoreError::new("pluginStorage", "无法保存插件状态。"))?;
        fs::rename(&tmp, &path)
            .map_err(|_| PluginStoreError::new("pluginStorage", "无法提交插件状态。"))
    }

    /// Gate 3 cross-machine migration startup scan: re-evaluates every installed/linked plugin
    /// against `host`, marking incompatible ones `IncompatiblePlatform` without ever starting them.
    pub fn scan(&self, host: &HostPlatform) -> Vec<LoadedPluginEntry> {
        let mut entries = Vec::new();
        for rec in self.state.plugins.values() {
            let root = match &rec.source {
                PluginSource::Installed => self.installed_dir().join(&rec.id),
                PluginSource::Linked { path } => PathBuf::from(path),
            };
            match read_manifest_from_dir(&root) {
                Ok(manifest) => match check_platform_compatibility(&manifest, host) {
                    Ok(_) => entries.push(LoadedPluginEntry {
                        record: rec.clone(),
                        root,
                        manifest: Some(manifest),
                        status: PluginRuntimeStatus::Stopped,
                        compatibility_error: None,
                    }),
                    Err(err) => {
                        let reason = PluginStoreError::from_compat(err.clone()).message;
                        entries.push(LoadedPluginEntry {
                            record: rec.clone(),
                            root,
                            manifest: Some(manifest),
                            status: PluginRuntimeStatus::IncompatiblePlatform { reason },
                            compatibility_error: Some(err),
                        });
                    }
                },
                Err(err) => entries.push(LoadedPluginEntry {
                    record: rec.clone(),
                    root,
                    manifest: None,
                    status: PluginRuntimeStatus::IncompatiblePlatform {
                        reason: err.message,
                    },
                    compatibility_error: None,
                }),
            }
        }
        entries
    }

    /// Gate 2: validates and links a local plugin directory (for "加载本地插件目录").
    pub fn link_directory(
        &mut self,
        dir: &Path,
        host: &HostPlatform,
    ) -> Result<(StoredPluginRecord, PluginManifestV3), PluginStoreError> {
        if !dir.is_dir() {
            return Err(PluginStoreError::new("invalidManifest", "所选插件目录不存在。"));
        }
        let manifest = read_manifest_from_dir(dir)?;
        validate_manifest_structure(&manifest)
            .map_err(|e| PluginStoreError::new(e.code, e.message))?;
        check_platform_compatibility(&manifest, host).map_err(PluginStoreError::from_compat)?;
        match &manifest.runtime {
            RuntimeSpec::Js { entry } => {
                validate_esm_package(dir, entry)
                    .map_err(|msg| PluginStoreError::new("invalidPackage", msg))?;
            }
            RuntimeSpec::Sidecar { .. } => {
                let (bin, _, _) = resolve_sidecar_binary(&manifest, host.target)
                    .map_err(|e| PluginStoreError::new(e.code, e.message))?;
                verify_sidecar_package_digests(dir, bin)
                    .map_err(|e| PluginStoreError::new(e.code, e.message))?;
            }
        }
        validate_dir_assets(dir)?;

        let canonical = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let existing = self.state.plugins.get(&manifest.id);
        let prev_epoch = existing.map(|r| r.reload_epoch).unwrap_or(0);
        let (enabled, approved_sidecar_sha256) = match &manifest.runtime {
            RuntimeSpec::Js { .. } => (true, None),
            RuntimeSpec::Sidecar { .. } => {
                let current_digest = compute_sidecar_approval_digest(&manifest, host.target);
                let still_approved = existing.is_some_and(|prev| {
                    prev.enabled
                        && prev.approved_sidecar_sha256.is_some()
                        && prev.approved_sidecar_sha256 == current_digest
                });
                if still_approved {
                    (true, current_digest)
                } else {
                    // New L3 sidecar or changed SHA-256: disabled by default until double-confirmed!
                    (false, None)
                }
            }
        };
        let record = StoredPluginRecord {
            id: manifest.id.clone(),
            source: PluginSource::Linked {
                path: canonical.to_string_lossy().into_owned(),
            },
            enabled,
            reload_epoch: prev_epoch + 1,
            approved_sidecar_sha256,
        };
        self.state.plugins.insert(manifest.id.clone(), record.clone());
        self.save()?;
        Ok((record, manifest))
    }

    /// Gate 2: validates a plugin ZIP archive BEFORE writing any bytes to `plugins-v3/installed/`.
    /// Works for both fresh installs and version updates (preserving old version if validation fails).
    #[cfg(feature = "desktop")]
    pub fn import_zip(
        &mut self,
        zip_bytes: &[u8],
        host: &HostPlatform,
    ) -> Result<(StoredPluginRecord, PluginManifestV3), PluginStoreError> {
        if zip_bytes.is_empty() || (zip_bytes.len() as u64) > MAX_SIDECAR_ZIP_BYTES {
            return Err(PluginStoreError::new(
                "invalidPackage",
                "插件压缩包大小超出允许范围。",
            ));
        }
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
            .map_err(|_| PluginStoreError::new("invalidPackage", "无法解析插件 ZIP 压缩包。"))?;

        // Detect legacy v1/v2 `manifest.json` explicitly.
        if let Ok(legacy) = archive.by_name("manifest.json") {
            let mut buf = String::new();
            let _ = legacy.take(64 * 1024).read_to_string(&mut buf);
            if let Ok(val) = serde_json::from_str::<Value>(&buf) {
                if matches!(val.get("pluginApi").and_then(Value::as_u64), Some(1 | 2)) {
                    return Err(PluginStoreError::new(
                        "pluginLegacyApi",
                        "该插件基于已停用的旧版插件协议，请使用 Plugin API v3 版本。",
                    ));
                }
            }
        }

        let manifest_text = {
            let mut mf = archive.by_name("plugin.json").map_err(|_| {
                PluginStoreError::new("invalidManifest", "压缩包根目录缺少 plugin.json。")
            })?;
            if mf.size() > 256 * 1024 {
                return Err(PluginStoreError::new("invalidManifest", "plugin.json 过大。"));
            }
            let mut text = String::new();
            mf.read_to_string(&mut text)
                .map_err(|_| PluginStoreError::new("invalidManifest", "无法读取 plugin.json。"))?;
            text
        };

        let manifest = parse_manifest_json(&manifest_text)?;
        validate_manifest_structure(&manifest)
            .map_err(|e| PluginStoreError::new(e.code, e.message))?;
        let zip_limit = match manifest.runtime {
            RuntimeSpec::Js { .. } => MAX_JS_ZIP_BYTES,
            RuntimeSpec::Sidecar { .. } => MAX_SIDECAR_ZIP_BYTES,
        };
        if (zip_bytes.len() as u64) > zip_limit {
            return Err(PluginStoreError::new(
                "invalidPackage",
                "插件压缩包超过对应运行时体积上限。",
            ));
        }
        check_platform_compatibility(&manifest, host).map_err(PluginStoreError::from_compat)?;

        // Stage into an isolated sibling temp directory, validate all members & ESM syntax, then swap atomically.
        let staging = self
            .root
            .join(".staging")
            .join(format!("{}-{}", manifest.id, uuid::Uuid::new_v4()));
        fs::create_dir_all(&staging)
            .map_err(|_| PluginStoreError::new("pluginStorage", "无法创建临时校验目录。"))?;

        let extract_result = (|| -> Result<(), PluginStoreError> {
            let mut js_count = 0usize;
            let mut js_bytes = 0usize;
            for i in 0..archive.len() {
                let mut entry = archive
                    .by_index(i)
                    .map_err(|_| PluginStoreError::new("invalidPackage", "ZIP 条目损坏。"))?;
                if entry.is_dir() {
                    continue;
                }
                let raw_name = entry
                    .name()
                    .map_err(|_| PluginStoreError::new("invalidPackage", "ZIP 条目路径无效。"))?
                    .replace('\\', "/");
                if !is_safe_relative_path(&raw_name) {
                    return Err(PluginStoreError::new(
                        "invalidPackage",
                        format!("压缩包内包含不安全路径：{raw_name}"),
                    ));
                }
                if raw_name.starts_with("node_modules/") || raw_name.contains("/node_modules/") {
                    return Err(PluginStoreError::new(
                        "invalidPackage",
                        "禁止在插件包中包含 node_modules。",
                    ));
                }
                let lower = raw_name.to_ascii_lowercase();
                if lower.starts_with("assets/") {
                    if !is_allowed_bitmap_asset_path(&raw_name) {
                        return Err(PluginStoreError::new(
                            "invalidPackage",
                            format!("assets/ 仅允许 PNG/WebP/JPEG 位图（禁 SVG）：{raw_name}"),
                        ));
                    }
                    if entry.size() > MAX_ASSET_BYTES as u64 {
                        return Err(PluginStoreError::new(
                            "invalidPackage",
                            format!("静态资源超过 2 MiB：{raw_name}"),
                        ));
                    }
                }
                if lower.ends_with(".mjs") || lower.ends_with(".js") {
                    js_count += 1;
                    js_bytes = js_bytes.saturating_add(entry.size() as usize);
                    if js_count > MAX_JS_FILES || js_bytes > MAX_JS_BYTES {
                        return Err(PluginStoreError::new(
                            "invalidPackage",
                            "插件 JS 文件数或总大小超出上限（16 文件 / 4 MiB）。",
                        ));
                    }
                }
                let dest = staging.join(&raw_name);
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|_| PluginStoreError::new("pluginStorage", "无法创建解压目录。"))?;
                }
                let mut bytes = Vec::with_capacity(entry.size().min(1024 * 1024) as usize);
                entry
                    .read_to_end(&mut bytes)
                    .map_err(|_| PluginStoreError::new("invalidPackage", "读取 ZIP 文件失败。"))?;
                fs::write(&dest, bytes)
                    .map_err(|_| PluginStoreError::new("pluginStorage", "写入解压文件失败。"))?;
            }
            match &manifest.runtime {
                RuntimeSpec::Js { entry } => {
                    validate_esm_package(&staging, entry)
                        .map_err(|msg| PluginStoreError::new("invalidPackage", msg))?;
                }
                RuntimeSpec::Sidecar { .. } => {
                    let (bin, _, _) = resolve_sidecar_binary(&manifest, host.target)
                        .map_err(|e| PluginStoreError::new(e.code, e.message))?;
                    verify_sidecar_package_digests(&staging, bin)
                        .map_err(|e| PluginStoreError::new(e.code, e.message))?;
                }
            }
            validate_dir_assets(&staging)?;
            Ok(())
        })();

        if let Err(err) = extract_result {
            let _ = fs::remove_dir_all(&staging);
            return Err(err);
        }

        let target = self.installed_dir().join(&manifest.id);
        let backup = self
            .root
            .join(".staging")
            .join(format!("{}-backup-{}", manifest.id, uuid::Uuid::new_v4()));
        fs::create_dir_all(self.installed_dir())
            .map_err(|_| PluginStoreError::new("pluginStorage", "无法创建已安装插件目录。"))?;

        let had_existing = target.exists();
        if had_existing && fs::rename(&target, &backup).is_err() {
            let _ = fs::remove_dir_all(&staging);
            return Err(PluginStoreError::new("pluginStorage", "无法替换旧版插件目录。"));
        }
        if fs::rename(&staging, &target).is_err() {
            if had_existing {
                let _ = fs::rename(&backup, &target);
            }
            let _ = fs::remove_dir_all(&staging);
            return Err(PluginStoreError::new("pluginStorage", "无法发布新版插件目录。"));
        }
        if had_existing {
            let _ = fs::remove_dir_all(&backup);
        }

        let existing = self.state.plugins.get(&manifest.id);
        let prev_epoch = existing.map(|r| r.reload_epoch).unwrap_or(0);
        let (enabled, approved_sidecar_sha256) = match &manifest.runtime {
            RuntimeSpec::Js { .. } => (true, None),
            RuntimeSpec::Sidecar { .. } => {
                let current_digest = compute_sidecar_approval_digest(&manifest, host.target);
                let still_approved = existing.is_some_and(|prev| {
                    prev.enabled
                        && prev.approved_sidecar_sha256.is_some()
                        && prev.approved_sidecar_sha256 == current_digest
                });
                if still_approved {
                    (true, current_digest)
                } else {
                    (false, None)
                }
            }
        };
        let record = StoredPluginRecord {
            id: manifest.id.clone(),
            source: PluginSource::Installed,
            enabled,
            reload_epoch: prev_epoch + 1,
            approved_sidecar_sha256,
        };
        self.state.plugins.insert(manifest.id.clone(), record.clone());
        self.save()?;
        Ok((record, manifest))
    }

    pub fn bump_reload_epoch(&mut self, plugin_id: &str) -> Result<u64, PluginStoreError> {
        let Some(rec) = self.state.plugins.get_mut(plugin_id) else {
            return Err(PluginStoreError::new("DEVICE_NOT_FOUND", "插件未安装或未挂载。"));
        };
        rec.reload_epoch += 1;
        let epoch = rec.reload_epoch;
        self.save()?;
        Ok(epoch)
    }

    pub fn set_enabled(&mut self, plugin_id: &str, enabled: bool) -> Result<(), PluginStoreError> {
        let Some(rec) = self.state.plugins.get_mut(plugin_id) else {
            return Err(PluginStoreError::new("DEVICE_NOT_FOUND", "插件未安装或未挂载。"));
        };
        rec.enabled = enabled;
        self.save()
    }

    pub fn approve_sidecar(
        &mut self,
        plugin_id: &str,
        approval_digest: String,
    ) -> Result<(), PluginStoreError> {
        let Some(rec) = self.state.plugins.get_mut(plugin_id) else {
            return Err(PluginStoreError::new("DEVICE_NOT_FOUND", "插件未安装或未挂载。"));
        };
        rec.approved_sidecar_sha256 = Some(approval_digest);
        rec.enabled = true;
        self.save()
    }

    pub fn revoke_sidecar_approval(&mut self, plugin_id: &str) -> Result<(), PluginStoreError> {
        let Some(rec) = self.state.plugins.get_mut(plugin_id) else {
            return Err(PluginStoreError::new("DEVICE_NOT_FOUND", "插件未安装或未挂载。"));
        };
        rec.approved_sidecar_sha256 = None;
        rec.enabled = false;
        self.save()
    }

    pub fn remove(&mut self, plugin_id: &str) -> Result<(), PluginStoreError> {
        let removed = self.state.plugins.remove(plugin_id);
        if let Some(rec) = removed {
            if matches!(rec.source, PluginSource::Installed) {
                let dir = self.installed_dir().join(plugin_id);
                if dir.exists() {
                    let _ = fs::remove_dir_all(&dir);
                }
            }
            self.save()?;
        }
        Ok(())
    }
}

pub fn parse_manifest_json(text: &str) -> Result<PluginManifestV3, PluginStoreError> {
    let raw: Value = serde_json::from_str(text)
        .map_err(|e| PluginStoreError::new("invalidManifest", format!("plugin.json JSON 语法错误：{e}")))?;
    if matches!(raw.get("pluginApi").and_then(Value::as_u64), Some(1 | 2))
        || matches!(raw.get("apiVersion").and_then(Value::as_u64), Some(1 | 2))
    {
        return Err(PluginStoreError::new(
            "pluginLegacyApi",
            "该插件基于已停用的旧版插件协议，请使用 Plugin API v3 版本。",
        ));
    }
    serde_json::from_value(raw).map_err(|e| {
        PluginStoreError::new("invalidManifest", format!("plugin.json 字段不符合 v3 契约：{e}"))
    })
}

pub fn read_manifest_from_dir(dir: &Path) -> Result<PluginManifestV3, PluginStoreError> {
    let path = dir.join("plugin.json");
    if !path.is_file() {
        let legacy = dir.join("manifest.json");
        if legacy.is_file() {
            if let Ok(text) = fs::read_to_string(&legacy) {
                if let Ok(val) = serde_json::from_str::<Value>(&text) {
                    if matches!(val.get("pluginApi").and_then(Value::as_u64), Some(1 | 2)) {
                        return Err(PluginStoreError::new(
                            "pluginLegacyApi",
                            "该插件基于已停用的旧版插件协议，请使用 Plugin API v3 版本。",
                        ));
                    }
                }
            }
            return Err(PluginStoreError::new(
                "pluginLegacyApi",
                "该插件基于已停用的旧版插件协议，请使用 Plugin API v3 版本。",
            ));
        }
        return Err(PluginStoreError::new(
            "invalidManifest",
            "插件目录缺少 plugin.json。",
        ));
    }
    let text = fs::read_to_string(&path)
        .map_err(|_| PluginStoreError::new("invalidManifest", "无法读取 plugin.json。"))?;
    parse_manifest_json(&text)
}

pub fn validate_dir_assets(plugin_root: &Path) -> Result<(), PluginStoreError> {
    let assets_dir = plugin_root.join("assets");
    if !assets_dir.exists() {
        return Ok(());
    }
    validate_assets_recursive(plugin_root, &assets_dir)
}

fn validate_assets_recursive(plugin_root: &Path, dir: &Path) -> Result<(), PluginStoreError> {
    let entries = fs::read_dir(dir)
        .map_err(|_| PluginStoreError::new("invalidPackage", "无法读取 assets 目录。"))?;
    for entry in entries {
        let entry = entry
            .map_err(|_| PluginStoreError::new("invalidPackage", "无法遍历 assets 条目。"))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| PluginStoreError::new("invalidPackage", "无法检查资源元数据。"))?;
        if meta.file_type().is_symlink() {
            return Err(PluginStoreError::new(
                "invalidPackage",
                "assets 目录禁止包含符号链接。",
            ));
        }
        if meta.is_dir() {
            validate_assets_recursive(plugin_root, &path)?;
            continue;
        }
        let rel = path
            .strip_prefix(plugin_root)
            .map_err(|_| PluginStoreError::new("invalidPackage", "资源路径越界。"))?
            .to_string_lossy()
            .replace('\\', "/");
        if !is_allowed_bitmap_asset_path(&rel) {
            return Err(PluginStoreError::new(
                "invalidPackage",
                format!("assets 仅允许 PNG/WebP/JPEG 位图（禁 SVG）：{rel}"),
            ));
        }
        if meta.len() > MAX_ASSET_BYTES as u64 {
            return Err(PluginStoreError::new(
                "invalidPackage",
                format!("静态资源超过 2 MiB 上限：{rel}"),
            ));
        }
        let bytes = fs::read(&path)
            .map_err(|_| PluginStoreError::new("invalidPackage", "无法读取静态资源。"))?;
        let lower = rel.to_ascii_lowercase();
        let magic_ok = if lower.ends_with(".png") {
            bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
        } else if lower.ends_with(".webp") {
            bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
        } else {
            bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF
        };
        if !magic_ok {
            return Err(PluginStoreError::new(
                "invalidPackage",
                format!("位图魔数与扩展名不匹配：{rel}"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_v3::manifest::{PackageKind, TargetPlatform};
    use serde_json::json;

    fn write_sample_plugin(dir: &Path, manifest: Value, entry_js: &str) {
        fs::create_dir_all(dir.join("dist")).unwrap();
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(
            dir.join("plugin.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(dir.join("dist/index.mjs"), entry_js).unwrap();
        fs::write(
            dir.join("assets/icon.png"),
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0],
        )
        .unwrap();
    }

    #[test]
    fn link_gate_and_cross_machine_migration_enforce_platform_compatibility() {
        let store_dir = tempfile::tempdir().unwrap();
        let plugin_dir = tempfile::tempdir().unwrap();
        write_sample_plugin(
            plugin_dir.path(),
            json!({
                "apiVersion": 3,
                "id": "win.ble.demo",
                "name": "Win BLE",
                "version": "1.0.0",
                "minHost": "0.1.10",
                "icon": "assets/icon.png",
                "platforms": ["windows"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" },
                "permissions": { "ble": true, "telemetry": true }
            }),
            "export default { setup() {} };",
        );

        let win_portable =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let mac_arm = HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10");

        let mut store = PluginV3Store::open(store_dir.path().to_path_buf()).unwrap();
        // Gate 2 blocks linking Windows BLE plugin on macOS.
        let mac_err = store.link_directory(plugin_dir.path(), &mac_arm).unwrap_err();
        assert_eq!(mac_err.code, "pluginUnsupportedPlatform");
        assert!(store.plugin_root_for("win.ble.demo").is_none());

        // Succeeds on Windows portable (basic telemetry is allowed!).
        let (rec, _) = store
            .link_directory(plugin_dir.path(), &win_portable)
            .unwrap();
        assert_eq!(rec.id, "win.ble.demo");
        assert!(store.plugin_root_for("win.ble.demo").is_some());

        // Gate 3: migrating that store directory to macOS marks plugin IncompatiblePlatform!
        let migrated = store.scan(&mac_arm);
        assert_eq!(migrated.len(), 1);
        assert!(matches!(
            migrated[0].status,
            PluginRuntimeStatus::IncompatiblePlatform { .. }
        ));
    }

    #[test]
    fn link_rejects_svg_asset_and_old_host_version() {
        let store_dir = tempfile::tempdir().unwrap();
        let plugin_dir = tempfile::tempdir().unwrap();
        write_sample_plugin(
            plugin_dir.path(),
            json!({
                "apiVersion": 3,
                "id": "demo.minhost",
                "name": "MinHost",
                "version": "1.0.0",
                "minHost": "0.2.0",
                "platforms": ["windows"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" }
            }),
            "export default { setup() {} };",
        );

        let mut store = PluginV3Store::open(store_dir.path().to_path_buf()).unwrap();
        let old_host =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");
        let err = store.link_directory(plugin_dir.path(), &old_host).unwrap_err();
        assert_eq!(err.code, "pluginHostTooOld");

        // Now test SVG rejection with a newer host.
        fs::write(plugin_dir.path().join("assets/bad.svg"), "<svg/>").unwrap();
        let new_host =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.2.0");
        let svg_err = store.link_directory(plugin_dir.path(), &new_host).unwrap_err();
        assert_eq!(svg_err.code, "invalidPackage");
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn import_zip_and_link_dir_reject_legacy_v1_v2_with_plugin_legacy_api() {
        use std::io::Write;

        let store_dir = tempfile::tempdir().unwrap();
        let mut store = PluginV3Store::open(store_dir.path().to_path_buf()).unwrap();
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");

        // Legacy v2 ZIP with manifest.json (pluginApi: 2)
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("manifest.json", opts).unwrap();
            zip.write_all(br#"{"pluginApi":2,"id":"old.demo","name":"Old","version":"1.0.0"}"#)
                .unwrap();
            zip.finish().unwrap();
        }
        let zip_err = store.import_zip(&cursor.into_inner(), &host).unwrap_err();
        assert_eq!(zip_err.code, "pluginLegacyApi");
        assert_eq!(
            zip_err.message,
            "该插件基于已停用的旧版插件协议，请使用 Plugin API v3 版本。"
        );

        // Legacy v2 local directory
        let legacy_dir = tempfile::tempdir().unwrap();
        fs::write(
            legacy_dir.path().join("manifest.json"),
            r#"{"pluginApi":1,"id":"old.dir"}"#,
        )
        .unwrap();
        let dir_err = store.link_directory(legacy_dir.path(), &host).unwrap_err();
        assert_eq!(dir_err.code, "pluginLegacyApi");
        assert_eq!(
            dir_err.message,
            "该插件基于已停用的旧版插件协议，请使用 Plugin API v3 版本。"
        );
    }
}
