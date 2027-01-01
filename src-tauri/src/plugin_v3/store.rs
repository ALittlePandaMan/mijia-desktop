//! Plugin API v3 package store (`plugins-v3/`), ZIP/Link import, platform compatibility gates
//! (Gates 2 & 3), and 80ms debounced hot-reload support.
use super::{
    manifest::{
        check_platform_compatibility, compare_semver, format_platforms_zh,
        is_allowed_bitmap_asset_path, validate_manifest_structure, CapabilityKey, HostPlatform,
        PlatformCompatibilityError, PlatformSelector, PluginManifestV3, RuntimeSpec,
        TargetPlatform, MAX_ASSET_BYTES,
    },
    registry_schema::{RegistryV3Index, RegistryV3Release, RuntimeKind},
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
use sha2::{Digest, Sha256};
#[cfg(feature = "desktop")]
use std::io::Read;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[cfg(feature = "desktop")]
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub const DEFAULT_REGISTRY_V3_URL: &str =
    "https://raw.githubusercontent.com/ALittlePandaMan/mijia-desktop-plugin-registry/main/registry-v3.json";
pub const MAX_REGISTRY_V3_BYTES: u64 = 2 * 1024 * 1024;
#[cfg(feature = "desktop")]
const GITHUB_RELEASE_ASSET_NAME: &str = "mijia-plugin.zip";
#[cfg(feature = "desktop")]
const MAX_GITHUB_API_BYTES: u64 = 1024 * 1024;
#[cfg(feature = "desktop")]
const MAX_PLUGIN_JSON_BYTES: u64 = 256 * 1024;
#[cfg(feature = "desktop")]
const MAX_JS_EXTRACTED_BYTES: u64 = 32 * 1024 * 1024;
#[cfg(feature = "desktop")]
const MAX_SIDECAR_EXTRACTED_BYTES: u64 = 128 * 1024 * 1024;

#[cfg(feature = "desktop")]
fn read_zip_entry_bounded(
    entry: impl Read,
    limit: u64,
    code: &str,
    too_large_msg: &str,
) -> Result<Vec<u8>, PluginStoreError> {
    let mut buf = Vec::new();
    entry
        .take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|_| PluginStoreError::new("invalidPackage", "读取 ZIP 文件失败。"))?;
    if (buf.len() as u64) > limit {
        return Err(PluginStoreError::new(code, too_large_msg));
    }
    Ok(buf)
}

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
    /// Legacy unscoped per-plugin `ctx.mijia` grants (retained read-only for backward-compatible
    /// deserialization; never applied to a signed-in account scope).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    mijia_grants: BTreeMap<String, super::mijia_bridge::MijiaPluginGrant>,
    /// Persisted default-closed per-plugin `ctx.mijia` grants strictly isolated by `account_scope`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    mijia_grants_by_account:
        BTreeMap<String, BTreeMap<String, super::mijia_bridge::MijiaPluginGrant>>,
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
        let message = err.explain_zh();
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

    pub fn mijia_grants_by_account(
        &self,
    ) -> BTreeMap<String, BTreeMap<String, super::mijia_bridge::MijiaPluginGrant>> {
        let mut all = self.state.mijia_grants_by_account.clone();
        if !self.state.mijia_grants.is_empty() {
            let entry = all.entry(String::new()).or_default();
            for (pid, grant) in &self.state.mijia_grants {
                entry.entry(pid.clone()).or_insert_with(|| grant.clone());
            }
        }
        all
    }

    pub fn set_mijia_grant_for_scope(
        &mut self,
        scope: &str,
        plugin_id: &str,
        grant: super::mijia_bridge::MijiaPluginGrant,
    ) -> Result<(), PluginStoreError> {
        self.state
            .mijia_grants_by_account
            .entry(scope.to_owned())
            .or_default()
            .insert(plugin_id.to_owned(), grant);
        if scope.is_empty() {
            self.state.mijia_grants.remove(plugin_id);
        }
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
        check_platform_compatibility(&manifest, host).map_err(|compat_err| {
            let mut err = PluginStoreError::from_compat(compat_err);
            if self.state.plugins.contains_key(&manifest.id) {
                err.message = format!(
                    "新版本 v{} 与当前系统不兼容（{}），已阻止更新并保留原有版本。",
                    manifest.version, err.message
                );
            }
            err
        })?;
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
            let mf = archive.by_name("plugin.json").map_err(|_| {
                PluginStoreError::new("invalidManifest", "压缩包根目录缺少 plugin.json。")
            })?;
            let raw = read_zip_entry_bounded(
                mf,
                MAX_PLUGIN_JSON_BYTES,
                "invalidManifest",
                "plugin.json 过大。",
            )?;
            String::from_utf8(raw)
                .map_err(|_| PluginStoreError::new("invalidManifest", "无法读取 plugin.json。"))?
        };

        let manifest = parse_manifest_json(&manifest_text)?;
        validate_manifest_structure(&manifest)
            .map_err(|e| PluginStoreError::new(e.code, e.message))?;
        let (zip_limit, max_extracted_bytes) = match manifest.runtime {
            RuntimeSpec::Js { .. } => (MAX_JS_ZIP_BYTES, MAX_JS_EXTRACTED_BYTES),
            RuntimeSpec::Sidecar { .. } => (MAX_SIDECAR_ZIP_BYTES, MAX_SIDECAR_EXTRACTED_BYTES),
        };
        if (zip_bytes.len() as u64) > zip_limit {
            return Err(PluginStoreError::new(
                "invalidPackage",
                "插件压缩包超过对应运行时体积上限。",
            ));
        }
        check_platform_compatibility(&manifest, host).map_err(|compat_err| {
            let mut err = PluginStoreError::from_compat(compat_err);
            if self.state.plugins.contains_key(&manifest.id) {
                err.message = format!(
                    "新版本 v{} 与当前系统不兼容（{}），已阻止更新并保留原有版本。",
                    manifest.version, err.message
                );
            }
            err
        })?;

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
            let mut total_extracted: u64 = 0;
            for i in 0..archive.len() {
                let entry = archive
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
                let remaining_total = max_extracted_bytes.saturating_sub(total_extracted);
                let mut entry_limit = remaining_total;
                let mut limit_msg = "插件压缩包解压后总体积超过安全上限。".to_owned();
                if lower.starts_with("assets/") {
                    if !is_allowed_bitmap_asset_path(&raw_name) {
                        return Err(PluginStoreError::new(
                            "invalidPackage",
                            format!("assets/ 仅允许 PNG/WebP/JPEG 位图（禁 SVG）：{raw_name}"),
                        ));
                    }
                    entry_limit = entry_limit.min(MAX_ASSET_BYTES as u64);
                    limit_msg = format!("静态资源超过 2 MiB：{raw_name}");
                }
                if lower.ends_with(".mjs") || lower.ends_with(".js") {
                    js_count += 1;
                    if js_count > MAX_JS_FILES {
                        return Err(PluginStoreError::new(
                            "invalidPackage",
                            "插件 JS 文件数或总大小超出上限（16 文件 / 4 MiB）。",
                        ));
                    }
                    let remaining_js = (MAX_JS_BYTES.saturating_sub(js_bytes)) as u64;
                    entry_limit = entry_limit.min(remaining_js);
                    limit_msg = "插件 JS 文件数或总大小超出上限（16 文件 / 4 MiB）。".to_owned();
                }
                let bytes = read_zip_entry_bounded(entry, entry_limit, "invalidPackage", &limit_msg)?;
                total_extracted = total_extracted.saturating_add(bytes.len() as u64);
                if lower.ends_with(".mjs") || lower.ends_with(".js") {
                    js_bytes = js_bytes.saturating_add(bytes.len());
                }
                let dest = staging.join(&raw_name);
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|_| PluginStoreError::new("pluginStorage", "无法创建解压目录。"))?;
                }
                fs::write(&dest, bytes)
                    .map_err(|_| PluginStoreError::new("pluginStorage", "写入解压文件失败。"))?;
            }
            match &manifest.runtime {
                RuntimeSpec::Js { entry } => {
                    validate_esm_package(&staging, entry)
                        .map_err(|msg| PluginStoreError::new("invalidPackage", msg))?;
                }
                RuntimeSpec::Sidecar { executable, .. } => {
                    let (bin, _, _) = resolve_sidecar_binary(&manifest, host.target)
                        .map_err(|e| PluginStoreError::new(e.code, e.message))?;
                    verify_sidecar_package_digests(&staging, bin)
                        .map_err(|e| PluginStoreError::new(e.code, e.message))?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        for sc_bin in executable.values() {
                            let exe_path = staging.join(&sc_bin.path);
                            if exe_path.is_file() {
                                let _ = fs::set_permissions(
                                    &exe_path,
                                    fs::Permissions::from_mode(0o755),
                                );
                            }
                        }
                    }
                    #[cfg(not(unix))]
                    let _ = executable;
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

    /// Gate 2 verified ZIP install (optional SHA-256 verification before delegating to `import_zip`).
    #[cfg(feature = "desktop")]
    pub fn import_zip_verified(
        &mut self,
        zip_bytes: &[u8],
        host: &HostPlatform,
        expected_sha256: Option<&str>,
    ) -> Result<(StoredPluginRecord, PluginManifestV3), PluginStoreError> {
        if let Some(expected) = expected_sha256 {
            let actual = sha256_hex(zip_bytes);
            if !actual.eq_ignore_ascii_case(expected.trim()) {
                return Err(PluginStoreError::new(
                    "DIGEST_MISMATCH",
                    format!(
                        "插件安装包 SHA-256 校验失败（期望 {}，实际 {}）。",
                        expected.trim(),
                        actual
                    ),
                ));
            }
        }
        self.import_zip(zip_bytes, host)
    }

    pub fn bump_reload_epoch(&mut self, plugin_id: &str) -> Result<u64, PluginStoreError> {
        let Some(rec) = self.state.plugins.get_mut(plugin_id) else {
            return Err(PluginStoreError::new("DEVICE_NOT_FOUND", "插件未安装或未挂载。"));
        };
        if !rec.enabled {
            return Err(PluginStoreError::new("PERMISSION_DENIED", "插件已停用。"));
        }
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
        self.state.mijia_grants.remove(plugin_id);
        for grants in self.state.mijia_grants_by_account.values_mut() {
            grants.remove(plugin_id);
        }
        self.state
            .mijia_grants_by_account
            .retain(|_, grants| !grants.is_empty());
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorePluginEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
    pub runtime_kind: RuntimeKind,
    #[serde(default)]
    pub categories: Vec<String>,
    pub latest_version: String,
    pub platforms: Vec<PlatformSelector>,
    pub platforms_label: String,
    pub required_capabilities: Vec<CapabilityKey>,
    pub compatible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incompatible_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_release: Option<RegistryV3Release>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    pub update_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_blocked_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreCatalogView {
    pub host_platform: TargetPlatform,
    pub host_version: String,
    pub generated_at: String,
    pub plugins: Vec<StorePluginEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreUrlPreview {
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub manifest: PluginManifestV3,
    pub platforms_label: String,
    pub compatible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incompatible_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    pub update_blocked: bool,
}

/// Evaluates a validated `registry-v3.json` index against `host` and currently installed versions
/// (Gate 1 filtering + inline incompatibility messages + version-update downgrade protection).
pub fn evaluate_registry_v3(
    index: &RegistryV3Index,
    host: &HostPlatform,
    installed_versions: &BTreeMap<String, String>,
) -> StoreCatalogView {
    let mut plugins = Vec::with_capacity(index.plugins.len());
    for plugin in &index.plugins {
        let latest = plugin
            .releases
            .iter()
            .find(|r| r.version == plugin.latest)
            .or_else(|| plugin.releases.first());
        let Some(latest) = latest else {
            continue;
        };
        let installed_version = installed_versions.get(&plugin.id).cloned();
        let latest_reason = latest.explain_incompatibility(host);
        let latest_is_newer = installed_version.as_deref().is_some_and(|inst| {
            compare_semver(&latest.version, inst) == Some(std::cmp::Ordering::Greater)
        });

        let (compatible, incompatible_reason, install_release, update_available, update_blocked_reason) =
            match (installed_version.as_deref(), latest_reason) {
                (Some(inst), Some(reason)) if latest_is_newer => {
                    let blocked = format!(
                        "新版本 v{} 与当前系统不兼容（{}），已阻止更新并保留当前 v{}。",
                        latest.version, reason, inst
                    );
                    (false, Some(reason), None, false, Some(blocked))
                }
                (_, None) => {
                    let can_update = installed_version.is_none() || latest_is_newer;
                    (
                        true,
                        None,
                        Some(latest.clone()),
                        installed_version.is_some() && latest_is_newer,
                        None,
                    )
                    .pipe_when_installed_latest(can_update)
                }
                (_, Some(reason)) => (false, Some(reason), None, false, None),
            };

        plugins.push(StorePluginEntry {
            id: plugin.id.clone(),
            name: plugin.name.clone(),
            description: plugin.description.clone(),
            author: plugin.author.clone(),
            homepage: plugin.homepage.clone(),
            icon_url: plugin.icon_url.clone(),
            runtime_kind: plugin.runtime_kind,
            categories: plugin.categories.clone(),
            latest_version: latest.version.clone(),
            platforms: latest.platforms.clone(),
            platforms_label: format_platforms_zh(&latest.platforms),
            required_capabilities: latest.required_capabilities.clone(),
            compatible,
            incompatible_reason,
            install_release,
            installed_version,
            update_available,
            update_blocked_reason,
        });
    }
    StoreCatalogView {
        host_platform: host.target,
        host_version: host.host_version.clone(),
        generated_at: index.generated_at.clone(),
        plugins,
    }
}

trait TupleHelper {
    fn pipe_when_installed_latest(self, _keep_release: bool) -> Self;
}

impl TupleHelper
    for (
        bool,
        Option<String>,
        Option<RegistryV3Release>,
        bool,
        Option<String>,
    )
{
    fn pipe_when_installed_latest(self, keep_release: bool) -> Self {
        if keep_release {
            self
        } else {
            (self.0, self.1, None, self.3, self.4)
        }
    }
}

/// Gate 1 URL preview: inspects a downloaded plugin ZIP in memory without touching `plugins-v3/`.
#[cfg(feature = "desktop")]
pub fn inspect_zip_for_preview(
    zip_bytes: &[u8],
    host: &HostPlatform,
    installed_versions: &BTreeMap<String, String>,
    url: String,
) -> Result<StoreUrlPreview, PluginStoreError> {
    if zip_bytes.is_empty() || (zip_bytes.len() as u64) > MAX_SIDECAR_ZIP_BYTES {
        return Err(PluginStoreError::new(
            "invalidPackage",
            "插件压缩包大小超出允许范围。",
        ));
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
        .map_err(|_| PluginStoreError::new("invalidPackage", "无法解析插件 ZIP 压缩包。"))?;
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
        let mf = archive.by_name("plugin.json").map_err(|_| {
            PluginStoreError::new("invalidManifest", "压缩包根目录缺少 plugin.json。")
        })?;
        let raw = read_zip_entry_bounded(
            mf,
            MAX_PLUGIN_JSON_BYTES,
            "invalidManifest",
            "plugin.json 过大。",
        )?;
        String::from_utf8(raw)
            .map_err(|_| PluginStoreError::new("invalidManifest", "无法读取 plugin.json。"))?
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

    let sha256 = sha256_hex(zip_bytes);
    let installed_version = installed_versions.get(&manifest.id).cloned();
    let (compatible, incompatible_reason, update_blocked) =
        match check_platform_compatibility(&manifest, host) {
            Ok(_) => (true, None, false),
            Err(err) => {
                let reason = err.explain_zh();
                let is_update = installed_version.is_some();
                let msg = if let Some(inst) = &installed_version {
                    format!(
                        "新版本 v{} 与当前系统不兼容（{}），已阻止更新并保留当前 v{}。",
                        manifest.version, reason, inst
                    )
                } else {
                    reason
                };
                (false, Some(msg), is_update)
            }
        };
    Ok(StoreUrlPreview {
        url,
        sha256,
        size_bytes: zip_bytes.len() as u64,
        platforms_label: format_platforms_zh(&manifest.platforms),
        manifest,
        compatible,
        incompatible_reason,
        installed_version,
        update_blocked,
    })
}

#[cfg(feature = "desktop")]
fn is_github_path_component(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && !matches!(text, "." | "..")
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
}

/// Detects public GitHub repository or Release tag URLs (`https://github.com/OWNER/REPO`,
/// `.../releases`, `.../releases/latest`, `.../releases/tag/TAG`) so Store preview can resolve
/// the release's `mijia-plugin.zip` asset automatically, while leaving direct `.zip` URLs
/// (including `.../releases/download/.../mijia-plugin.zip`) untouched.
#[cfg(feature = "desktop")]
pub fn parse_github_release_link(
    url: &str,
) -> Result<Option<(String, Option<String>)>, PluginStoreError> {
    let trimmed = url.trim();
    if trimmed.len() > 512 {
        return Err(PluginStoreError::new("invalidUrl", "插件链接过长。"));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("\\")
        || lower.contains("%2e")
        || lower.contains("%2f")
        || lower.contains("%5c")
        || lower.split('/').any(|seg| seg == "." || seg == "..")
    {
        return Err(PluginStoreError::new(
            "invalidUrl",
            "插件链接包含不允许的路径段。",
        ));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| PluginStoreError::new("invalidUrl", "无效的插件下载地址。"))?;
    if parsed.scheme() != "https" {
        return Err(PluginStoreError::new(
            "invalidUrl",
            "插件商店与安装包下载地址必须使用 https://。",
        ));
    }
    if parsed.host_str() != Some("github.com") {
        return Ok(None);
    }
    let parts: Vec<&str> = parsed
        .path()
        .trim_end_matches('/')
        .split('/')
        .skip(1)
        .filter(|s| !s.is_empty())
        .collect();
    // Direct release asset download URLs (`.../releases/download/<tag>/<file.zip>`) are fetched directly.
    if parts.len() >= 5 && parts[2] == "releases" && parts[3] == "download" {
        return Ok(None);
    }
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(PluginStoreError::new(
            "invalidUrl",
            "请输入公开的 GitHub 仓库或 Release 链接。",
        ));
    }
    let (owner, raw_name, tag) = match parts.as_slice() {
        [owner, name] | [owner, name, "releases"] | [owner, name, "releases", "latest"] => {
            (*owner, *name, None)
        }
        [owner, name, "releases", "tag", tag] if is_github_path_component(tag, 96) => {
            (*owner, *name, Some((*tag).to_owned()))
        }
        _ => {
            return Err(PluginStoreError::new(
                "invalidUrl",
                "请输入公开的 GitHub 仓库链接、Release 标签链接或直接的 .zip 下载地址。",
            ));
        }
    };
    let name = raw_name.strip_suffix(".git").unwrap_or(raw_name);
    if !is_github_path_component(owner, 39)
        || !owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || !is_github_path_component(name, 100)
    {
        return Err(PluginStoreError::new("invalidUrl", "GitHub 仓库地址无效。"));
    }
    Ok(Some((
        format!("{}/{}", owner.to_ascii_lowercase(), name.to_ascii_lowercase()),
        tag,
    )))
}

#[cfg(feature = "desktop")]
#[derive(Deserialize)]
struct GitHubReleaseAsset {
    name: String,
    #[serde(default)]
    state: String,
    size: u64,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

#[cfg(feature = "desktop")]
#[derive(Deserialize)]
struct GitHubReleasePayload {
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GitHubReleaseAsset>,
}

/// Pure offline selector extracting the downloadable ZIP URL and optional SHA-256 digest from a
/// GitHub Releases API JSON response. Prefers `mijia-plugin.zip`; otherwise accepts a single `.zip`.
#[cfg(feature = "desktop")]
pub fn select_github_release_zip_asset(
    json_bytes: &[u8],
) -> Result<(String, Option<String>), PluginStoreError> {
    let release: GitHubReleasePayload = serde_json::from_slice(json_bytes).map_err(|_| {
        PluginStoreError::new("invalidPackage", "无法解析 GitHub Release 元数据。")
    })?;
    if release.draft {
        return Err(PluginStoreError::new(
            "invalidPackage",
            "无法安装草稿状态的 GitHub Release。",
        ));
    }
    let has_official = release
        .assets
        .iter()
        .any(|a| a.name == GITHUB_RELEASE_ASSET_NAME);
    let mut matching = release.assets.iter().filter(|a| {
        if has_official {
            a.name == GITHUB_RELEASE_ASSET_NAME
        } else {
            a.name
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("zip"))
        }
    });
    let asset = matching
        .next()
        .filter(|a| {
            (a.state.is_empty() || a.state == "uploaded")
                && a.size > 0
                && a.size <= MAX_SIDECAR_ZIP_BYTES
                && a.name.len() <= 255
                && !a
                    .name
                    .chars()
                    .any(|ch| ch.is_control() || matches!(ch, '/' | '\\'))
                && a.browser_download_url.starts_with("https://")
        })
        .ok_or_else(|| {
            PluginStoreError::new("invalidPackage", "此 Release 没有可安装的 ZIP 附件。")
        })?;
    if matching.next().is_some() {
        return Err(PluginStoreError::new(
            "invalidPackage",
            "此 Release 有多个 ZIP 附件，请将插件包命名为 mijia-plugin.zip。",
        ));
    }
    let digest = match asset.digest.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            let hex = raw.trim().strip_prefix("sha256:").unwrap_or(raw.trim());
            if super::manifest::is_valid_sha256_hex(hex) {
                Some(hex.to_owned())
            } else {
                return Err(PluginStoreError::new(
                    "invalidPackage",
                    "此 Release 资产的 SHA-256 摘要格式无效。",
                ));
            }
        }
        _ => None,
    };
    Ok((asset.browser_download_url.clone(), digest))
}

#[cfg(feature = "desktop")]
pub async fn resolve_preview_download_url(
    url: &str,
) -> Result<(String, Option<String>), PluginStoreError> {
    let trimmed = url.trim();
    if let Some((repo, tag)) = parse_github_release_link(trimmed)? {
        let api_url = match tag {
            Some(tag) => format!("https://api.github.com/repos/{repo}/releases/tags/{tag}"),
            None => format!("https://api.github.com/repos/{repo}/releases/latest"),
        };
        let meta_bytes = fetch_https_bounded_bytes_with_accept(
            &api_url,
            MAX_GITHUB_API_BYTES,
            Some("application/vnd.github+json"),
        )
        .await?;
        return select_github_release_zip_asset(&meta_bytes);
    }
    Ok((trimmed.to_owned(), None))
}

/// Downloads HTTPS store metadata or ZIP artifacts with strict public-IP anti-SSRF validation,
/// zero cookies, and streaming byte limits.
#[cfg(feature = "desktop")]
pub async fn fetch_https_bounded_bytes(
    url: &str,
    max_bytes: u64,
) -> Result<Vec<u8>, PluginStoreError> {
    fetch_https_bounded_bytes_with_accept(url, max_bytes, None).await
}

#[cfg(feature = "desktop")]
async fn fetch_https_bounded_bytes_with_accept(
    url: &str,
    max_bytes: u64,
    accept: Option<&str>,
) -> Result<Vec<u8>, PluginStoreError> {
    let trimmed = url.trim();
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| PluginStoreError::new("invalidUrl", "无效的插件下载地址。"))?;
    if parsed.scheme() != "https" {
        return Err(PluginStoreError::new(
            "invalidUrl",
            "插件商店与安装包下载地址必须使用 https://。",
        ));
    }

    let mut current_url = parsed;
    let client_builder = || {
        reqwest::Client::builder()
            .cookie_store(false)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(concat!("mijia-desktop/", env!("CARGO_PKG_VERSION")))
    };

    for _hop in 0..=5 {
        if current_url.scheme() != "https" {
            return Err(PluginStoreError::new(
                "invalidUrl",
                "下载跳转目标必须保持 https://。",
            ));
        }
        let host_str = current_url
            .host_str()
            .ok_or_else(|| PluginStoreError::new("invalidUrl", "下载地址缺少主机名。"))?
            .to_owned();
        let port = current_url.port_or_known_default().unwrap_or(443);
        let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host_str.as_str(), port))
            .await
            .map_err(|_| PluginStoreError::new("storeNetwork", "无法解析下载地址域名。"))?
            .collect();
        if addrs.is_empty() {
            return Err(PluginStoreError::new("storeNetwork", "域名未返回可用地址。"));
        }
        for addr in &addrs {
            if !super::net_security::is_public_routable_ip(addr.ip()) {
                return Err(PluginStoreError::new(
                    "FORBIDDEN_NET_TARGET",
                    "下载地址解析到本机或私网地址，已拒绝访问。",
                ));
            }
        }
        let client = client_builder()
            .resolve_to_addrs(&host_str, &addrs)
            .build()
            .map_err(|_| PluginStoreError::new("storeNetwork", "无法初始化安全下载客户端。"))?;
        let mut req = client.get(current_url.clone());
        if let Some(accept_header) = accept {
            req = req.header(reqwest::header::ACCEPT, accept_header);
        }
        let mut resp = req
            .send()
            .await
            .map_err(|e| PluginStoreError::new("storeNetwork", format!("下载失败：{e}")))?;

        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| PluginStoreError::new("storeNetwork", "下载重定向缺少目标地址。"))?;
            current_url = current_url
                .join(loc)
                .map_err(|_| PluginStoreError::new("invalidUrl", "无效的重定向地址。"))?;
            continue;
        }
        if !resp.status().is_success() {
            return Err(PluginStoreError::new(
                "storeNetwork",
                format!("远程返回 HTTP {}", resp.status().as_u16()),
            ));
        }
        if let Some(cl) = resp.content_length() {
            if cl > max_bytes {
                return Err(PluginStoreError::new(
                    "invalidPackage",
                    "远程文件体积超出安全上限。",
                ));
            }
        }
        let mut buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| PluginStoreError::new("storeNetwork", format!("读取响应流失败：{e}")))?
        {
            if (buf.len() as u64).saturating_add(chunk.len() as u64) > max_bytes {
                return Err(PluginStoreError::new(
                    "invalidPackage",
                    "远程文件体积超出安全上限。",
                ));
            }
            buf.extend_from_slice(&chunk);
        }
        return Ok(buf);
    }
    Err(PluginStoreError::new("storeNetwork", "下载重定向次数过多。"))
}

#[cfg(feature = "desktop")]
pub async fn fetch_registry_v3_catalog(
    url: &str,
    host: &HostPlatform,
    installed_versions: &BTreeMap<String, String>,
) -> Result<StoreCatalogView, PluginStoreError> {
    let bytes = fetch_https_bounded_bytes(url, MAX_REGISTRY_V3_BYTES).await?;
    let index: RegistryV3Index = serde_json::from_slice(&bytes)
        .map_err(|e| PluginStoreError::new("invalidRegistry", format!("商店索引解析失败：{e}")))?;
    index
        .validate()
        .map_err(|e| PluginStoreError::new("invalidRegistry", format!("商店索引校验失败：{e}")))?;
    Ok(evaluate_registry_v3(&index, host, installed_versions))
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

    #[cfg(feature = "desktop")]
    fn build_zip_from_dir(dir: &Path) -> Vec<u8> {
        use std::io::Write;
        fn walk(base: &Path, cur: &Path, zip: &mut zip::ZipWriter<&mut std::io::Cursor<Vec<u8>>>) {
            let opts = zip::write::SimpleFileOptions::default();
            for entry in fs::read_dir(cur).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if path.is_dir() {
                    walk(base, &path, zip);
                } else {
                    let rel = path
                        .strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    zip.start_file(rel, opts).unwrap();
                    zip.write_all(&fs::read(&path).unwrap()).unwrap();
                }
            }
        }
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cursor);
            walk(dir, dir, &mut zip);
            zip.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn store_registry_evaluation_filters_platforms_and_blocks_update_downgrade() {
        use crate::plugin_v3::registry_schema::{RegistryV3Index, RegistryV3Plugin, RegistryV3Release, RuntimeKind};
        let index = RegistryV3Index {
            schema_version: 3,
            api_version: 3,
            generated_at: "2026-12-29T00:00:00Z".into(),
            plugins: vec![
                RegistryV3Plugin {
                    id: "flydigi.bs2-pro".into(),
                    name: "飞智 BS2 Pro".into(),
                    description: "BLE 散热器".into(),
                    author: "community".into(),
                    homepage: None,
                    icon_url: None,
                    runtime_kind: RuntimeKind::Js,
                    categories: vec!["cooler".into()],
                    latest: "3.0.0".into(),
                    releases: vec![RegistryV3Release {
                        version: "3.0.0".into(),
                        min_host: "0.1.10".into(),
                        runtime_kind: RuntimeKind::Js,
                        platforms: vec![PlatformSelector::Windows],
                        required_capabilities: vec![CapabilityKey::Ble, CapabilityKey::Telemetry],
                        optional_capabilities: vec![CapabilityKey::TelemetryService],
                        download_url: "https://example.invalid/flydigi-3.0.0.zip".into(),
                        sha256: "a".repeat(64),
                        size_bytes: 64_000,
                        release_notes: None,
                        sidecar_targets: Vec::new(),
                    }],
                },
                RegistryV3Plugin {
                    id: "cross.downgrade".into(),
                    name: "跨平台演进插件".into(),
                    description: "v2 移除了 macOS".into(),
                    author: "community".into(),
                    homepage: None,
                    icon_url: None,
                    runtime_kind: RuntimeKind::Js,
                    categories: vec!["other".into()],
                    latest: "2.0.0".into(),
                    releases: vec![RegistryV3Release {
                        version: "2.0.0".into(),
                        min_host: "0.1.10".into(),
                        runtime_kind: RuntimeKind::Js,
                        platforms: vec![PlatformSelector::Windows],
                        required_capabilities: vec![CapabilityKey::NetLan],
                        optional_capabilities: Vec::new(),
                        download_url: "https://example.invalid/cross-2.0.0.zip".into(),
                        sha256: "b".repeat(64),
                        size_bytes: 32_000,
                        release_notes: None,
                        sidecar_targets: Vec::new(),
                    }],
                },
            ],
        };
        index.validate().unwrap();

        let mac_arm = HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10");
        let mut installed = BTreeMap::new();
        installed.insert("cross.downgrade".to_owned(), "1.0.0".to_owned());
        let catalog = evaluate_registry_v3(&index, &mac_arm, &installed);
        assert_eq!(catalog.plugins.len(), 2);

        let flydigi = catalog.plugins.iter().find(|p| p.id == "flydigi.bs2-pro").unwrap();
        assert!(!flydigi.compatible);
        assert!(flydigi.install_release.is_none());
        assert!(
            flydigi.incompatible_reason.as_deref().unwrap().contains("Windows")
                || flydigi.incompatible_reason.as_deref().unwrap().contains("蓝牙 BLE"),
            "unexpected reason: {:?}",
            flydigi.incompatible_reason
        );

        let downgrade = catalog.plugins.iter().find(|p| p.id == "cross.downgrade").unwrap();
        assert!(!downgrade.compatible);
        assert!(!downgrade.update_available);
        assert!(downgrade.install_release.is_none());
        let blocked = downgrade.update_blocked_reason.as_deref().unwrap();
        assert!(blocked.contains("v2.0.0") && blocked.contains("v1.0.0") && blocked.contains("阻止更新"));
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn import_zip_update_platform_downgrade_preserves_existing_installed_version() {
        let store_dir = tempfile::tempdir().unwrap();
        let mac_arm = HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10");
        let mut store = PluginV3Store::open(store_dir.path().to_path_buf()).unwrap();

        let v1_dir = tempfile::tempdir().unwrap();
        write_sample_plugin(
            v1_dir.path(),
            json!({
                "apiVersion": 3,
                "id": "demo.upgradable",
                "name": "跨平台测试",
                "version": "1.0.0",
                "minHost": "0.1.10",
                "icon": "assets/icon.png",
                "platforms": ["windows", "macos", "linux"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" },
                "permissions": { "net": { "lan": true } }
            }),
            "export default { setup() {} }; // v1-sentinel",
        );
        let v1_zip = build_zip_from_dir(v1_dir.path());
        let (_, m1) = store.import_zip(&v1_zip, &mac_arm).unwrap();
        assert_eq!(m1.version, "1.0.0");

        // v2 removes macOS and adds Windows-only BLE permission.
        let v2_dir = tempfile::tempdir().unwrap();
        write_sample_plugin(
            v2_dir.path(),
            json!({
                "apiVersion": 3,
                "id": "demo.upgradable",
                "name": "跨平台测试",
                "version": "2.0.0",
                "minHost": "0.1.10",
                "icon": "assets/icon.png",
                "platforms": ["windows"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" },
                "permissions": { "ble": true }
            }),
            "export default { setup() {} }; // v2-should-never-land",
        );
        let v2_zip = build_zip_from_dir(v2_dir.path());
        let err = store.import_zip(&v2_zip, &mac_arm).unwrap_err();
        assert_eq!(err.code, "pluginUnsupportedPlatform");
        assert!(err.message.contains("已阻止更新并保留原有版本"));

        // Verify v1.0.0 on disk is 100% intact.
        let installed_root = store.plugin_root_for("demo.upgradable").unwrap();
        let disk_manifest = read_manifest_from_dir(&installed_root).unwrap();
        assert_eq!(disk_manifest.version, "1.0.0");
        let disk_js = fs::read_to_string(installed_root.join("dist/index.mjs")).unwrap();
        assert!(disk_js.contains("v1-sentinel"));

        // Previewing v2 ZIP also flags update_blocked without touching disk.
        let mut versions = BTreeMap::new();
        versions.insert("demo.upgradable".into(), "1.0.0".into());
        let preview = inspect_zip_for_preview(
            &v2_zip,
            &mac_arm,
            &versions,
            "https://github.com/example/demo/releases/download/v2.0.0/demo.zip".into(),
        )
        .unwrap();
        assert!(!preview.compatible);
        assert!(preview.update_blocked);
        assert!(preview.incompatible_reason.as_deref().unwrap().contains("阻止更新"));
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn red_team_macos_and_linux_block_real_windows_only_plugins_across_all_gates() {
        use crate::plugin_v3::registry_schema::{RegistryV3Index, RegistryV3Plugin, RegistryV3Release, RuntimeKind};

        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let real_plugins = [
            repo_root.join("plugins/flydigi-bs2-pro-v3"),
            repo_root.join("plugins/pc-hardware-control-v3"),
        ];
        let win_host =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");
        let targets = [
            HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10"),
            HostPlatform::new(TargetPlatform::LinuxX64, PackageKind::Deb, "0.1.10"),
        ];

        for plugin_dir in &real_plugins {
            let manifest = read_manifest_from_dir(plugin_dir).unwrap();
            let zip_bytes = build_zip_from_dir(plugin_dir);
            let zip_sha = sha256_hex(&zip_bytes);

            let index = RegistryV3Index {
                schema_version: 3,
                api_version: 3,
                generated_at: "2026-12-29T00:00:00Z".into(),
                plugins: vec![RegistryV3Plugin {
                    id: manifest.id.clone(),
                    name: manifest.name.clone(),
                    description: manifest.description.clone().unwrap_or_default(),
                    author: manifest.author.clone().unwrap_or_else(|| "test".into()),
                    homepage: None,
                    icon_url: None,
                    runtime_kind: RuntimeKind::Js,
                    categories: vec!["hardware".into()],
                    latest: manifest.version.clone(),
                    releases: vec![RegistryV3Release {
                        version: manifest.version.clone(),
                        min_host: manifest.min_host.clone(),
                        runtime_kind: RuntimeKind::Js,
                        platforms: manifest.platforms.clone(),
                        required_capabilities: manifest.required_capabilities(),
                        optional_capabilities: manifest.optional_capabilities(),
                        download_url: format!("https://example.invalid/{}.zip", manifest.id),
                        sha256: zip_sha,
                        size_bytes: zip_bytes.len() as u64,
                        release_notes: None,
                        sidecar_targets: Vec::new(),
                    }],
                }],
            };

            for host in &targets {
                // Gate 1 (Store index filter & URL preview)
                let cat = evaluate_registry_v3(&index, host, &BTreeMap::new());
                assert_eq!(cat.plugins.len(), 1);
                assert!(!cat.plugins[0].compatible);
                assert!(cat.plugins[0].incompatible_reason.is_some());

                let preview = inspect_zip_for_preview(
                    &zip_bytes,
                    host,
                    &BTreeMap::new(),
                    format!("https://github.com/example/releases/{}.zip", manifest.id),
                )
                .unwrap();
                assert!(!preview.compatible);
                assert!(preview.incompatible_reason.is_some());

                // Gate 2 (ZIP import & Link dir) — zero files written to plugins-v3/
                let empty_store_dir = tempfile::tempdir().unwrap();
                let mut store =
                    PluginV3Store::open(empty_store_dir.path().to_path_buf()).unwrap();
                let zip_err = store.import_zip(&zip_bytes, host).unwrap_err();
                assert_eq!(zip_err.code, "pluginUnsupportedPlatform");
                assert!(!store.installed_dir().join(&manifest.id).exists());
                assert!(store.records().next().is_none());

                let link_err = store.link_directory(plugin_dir, host).unwrap_err();
                assert_eq!(link_err.code, "pluginUnsupportedPlatform");
                assert!(store.records().next().is_none());
            }

            // Gate 3 (Cross-machine migration from Windows -> macOS/Linux)
            let migrated_dir = tempfile::tempdir().unwrap();
            let mut win_store =
                PluginV3Store::open(migrated_dir.path().to_path_buf()).unwrap();
            win_store.import_zip(&zip_bytes, &win_host).unwrap();
            for host in &targets {
                let entries = win_store.scan(host);
                assert_eq!(entries.len(), 1);
                assert!(matches!(
                    entries[0].status,
                    PluginRuntimeStatus::IncompatiblePlatform { .. }
                ));
                assert_eq!(
                    entries[0]
                        .compatibility_error
                        .as_ref()
                        .unwrap()
                        .code,
                    "pluginUnsupportedPlatform"
                );
            }
        }
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn github_release_link_parser_and_asset_selector_handle_repo_tag_and_direct_zip() {
        assert_eq!(
            DEFAULT_REGISTRY_V3_URL,
            "https://raw.githubusercontent.com/ALittlePandaMan/mijia-desktop-plugin-registry/main/registry-v3.json"
        );

        assert_eq!(
            parse_github_release_link("https://github.com/ALittlePandaMan/mijia-desktop-plugin-MCHOSE-HUB")
                .unwrap(),
            Some((
                "alittlepandaman/mijia-desktop-plugin-mchose-hub".into(),
                None
            ))
        );
        assert_eq!(
            parse_github_release_link("https://github.com/Owner/Repo/releases/latest").unwrap(),
            Some(("owner/repo".into(), None))
        );
        assert_eq!(
            parse_github_release_link("https://github.com/Owner/Repo/releases/tag/v1.2.3").unwrap(),
            Some(("owner/repo".into(), Some("v1.2.3".into())))
        );
        // Direct download URLs pass through unchanged.
        assert_eq!(
            parse_github_release_link(
                "https://github.com/Owner/Repo/releases/download/v1.2.3/mijia-plugin.zip"
            )
            .unwrap(),
            None
        );
        assert_eq!(
            parse_github_release_link("https://example.com/pkg/mijia-plugin.zip").unwrap(),
            None
        );
        for bad in [
            "http://github.com/a/b",
            "https://github.com/a/b/blob/main/plugin.json",
            "https://github.com/a/b?foo=1",
            "https://github.com/a/b/releases/tag/..",
        ] {
            assert!(parse_github_release_link(bad).is_err(), "expected err for {bad}");
        }

        let sha = "a".repeat(64);
        let release_json = serde_json::to_vec(&json!({
            "draft": false,
            "assets": [
                {
                    "name": "other.zip",
                    "state": "uploaded",
                    "size": 1234,
                    "browser_download_url": "https://github.com/o/r/releases/download/v1/other.zip"
                },
                {
                    "name": "mijia-plugin.zip",
                    "state": "uploaded",
                    "size": 4096,
                    "browser_download_url": "https://github.com/o/r/releases/download/v1/mijia-plugin.zip",
                    "digest": format!("sha256:{sha}")
                }
            ]
        }))
        .unwrap();
        let (dl, digest) = select_github_release_zip_asset(&release_json).unwrap();
        assert_eq!(
            dl,
            "https://github.com/o/r/releases/download/v1/mijia-plugin.zip"
        );
        assert_eq!(digest.as_deref(), Some(sha.as_str()));

        // Ambiguous multiple non-standard ZIPs without mijia-plugin.zip are rejected.
        let ambiguous = serde_json::to_vec(&json!({
            "draft": false,
            "assets": [
                { "name": "a.zip", "state": "uploaded", "size": 100, "browser_download_url": "https://github.com/o/r/releases/download/v1/a.zip" },
                { "name": "b.zip", "state": "uploaded", "size": 100, "browser_download_url": "https://github.com/o/r/releases/download/v1/b.zip" }
            ]
        }))
        .unwrap();
        assert!(select_github_release_zip_asset(&ambiguous).is_err());
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn import_zip_blocks_decompression_zip_bomb_exceeding_cumulative_limit() {
        use std::io::Write;

        let store_dir = tempfile::tempdir().unwrap();
        let mut store = PluginV3Store::open(store_dir.path().to_path_buf()).unwrap();
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");

        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("plugin.json", opts).unwrap();
            zip.write_all(
                serde_json::to_string(&json!({
                    "apiVersion": 3,
                    "id": "demo.zipbomb",
                    "name": "Zip Bomb Test",
                    "version": "1.0.0",
                    "minHost": "0.1.10",
                    "platforms": ["windows"],
                    "runtime": { "kind": "js", "entry": "dist/index.mjs" }
                }))
                .unwrap()
                .as_bytes(),
            )
            .unwrap();
            zip.start_file("dist/index.mjs", opts).unwrap();
            zip.write_all(b"export default { setup() {} };").unwrap();
            // Add a tiny compressed (~35 KiB) deflated entry that expands to 34 MiB (> 32 MiB JS cap)!
            zip.start_file("data/bomb.bin", opts).unwrap();
            let zeros = vec![0u8; 1024 * 1024];
            for _ in 0..34 {
                zip.write_all(&zeros).unwrap();
            }
            zip.finish().unwrap();
        }
        let zip_bytes = cursor.into_inner();
        assert!(
            (zip_bytes.len() as u64) < MAX_JS_ZIP_BYTES,
            "compressed bomb should be tiny (< 16 MiB), got {} bytes",
            zip_bytes.len()
        );
        let err = store.import_zip(&zip_bytes, &host).unwrap_err();
        assert_eq!(err.code, "invalidPackage");
        assert!(!store.installed_dir().join("demo.zipbomb").exists());
    }
}
