//! Dedicated-thread QuickJS-NG (`rquickjs`, no `bindgen`) runtime for Plugin API v3.
//!
//! Architecture Plan ADR-01 / Section 3 invariants enforced here:
//! - Runs strictly on a dedicated `std::thread` (`plugin-js-<id>`, 2 MiB stack) + private
//!   `tokio::runtime::Builder::new_current_thread()` — NEVER spawned onto Tauri's main Tokio pool.
//! - Communicates across thread boundaries solely through bounded channels (`256` inbound events
//!   with drop-oldest backpressure, `64` outbound RPCs + max `32` concurrent in-flight permits).
//! - Pure standard ESM only (zero TS transpiler, zero `node_modules`, zero `require()`).
//! - Native `rquickjs::TypedArray<u8>` (`Uint8Array`) data plane for BLE binary frames (zero Base64).
//! - 5-layer circuit breaker: 32 MiB memory / 1 MiB stack / 500ms `InterruptHandler`, 1,000 microtask
//!   jobs/pump, dual token-bucket rate limiter, 32 in-flight cap, and `Faulted (CircuitOpen)` with
//!   deterministic `EffectScope` zero-leak cleanup.
use super::{
    assets::is_reparse_or_symlink,
    backend::{normalize_uuid, BackendError, PluginBackend},
    crypto_ops,
    manifest::{
        check_platform_compatibility, is_safe_relative_path, BlePermission, HidDeviceFilter,
        HidPermission, HostPlatform, MijiaPermission, NetPermissions, PluginManifestV3,
        SerialPermission, UsbVidPidFilter, MAX_JS_BYTES, MAX_JS_FILES,
    },
    mijia_bridge::MijiaPropertyReadRequest,
    net_security::{
        merge_net_permissions, AeadUpgradeOptions, NetFetchRequest,
    },
    protocol::{
        CausalContext, DeviceCapabilityDescriptor, PluginCardDelta, PluginV3ErrorCode,
        PublishStatePayload, ServiceHandleState,
    },
    scope::{
        now_ms, CircuitBreaker, DualRateLimiter, EffectScope, LogRing, PluginLogEntry,
        PluginRuntimeStatus, ScopeSnapshot, INBOUND_EVENT_CAPACITY, JS_MAX_MICROTASK_JOBS_PER_PUMP,
        JS_MAX_STACK_BYTES, JS_MEMORY_LIMIT_BYTES, JS_TURN_TIMEOUT_MS, MIN_TIMER_INTERVAL_MS,
        OUTBOUND_RPC_CAPACITY,
    },
    service_seam::ServiceInvokeRequest,
    state_registry::DeviceStateRegistry,
};
use rquickjs::{
    loader::{ImportAttributes, Loader, Resolver},
    Context, Ctx, Error as QjsError, Function, Module, Object, Runtime, TypedArray, Value as JsValue,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

pub type DeltaSink = Arc<dyn Fn(PluginCardDelta) + Send + Sync + 'static>;
pub type FaultSink = Arc<dyn Fn(String, PluginRuntimeStatus) + Send + Sync + 'static>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardActionPayload {
    pub device_id: String,
    pub action: String,
    #[serde(default)]
    pub value: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockActionPayload {
    pub device_id: String,
    pub block_id: String,
    pub action: String,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default, rename = "fileHandle", skip_serializing_if = "Option::is_none")]
    pub file_handle: Option<super::backend::ScopedFileHandleMeta>,
}

/// Resolves a relative ESM module specifier strictly inside `root` without following symlinks.
fn resolve_esm_specifier(root: &Path, base: &str, name: &str) -> Result<String, String> {
    if !(name.starts_with("./") || name.starts_with("../")) {
        return Err(format!(
            "Only relative ESM imports inside the plugin directory are permitted (from '{base}' -> '{name}')"
        ));
    }
    let base_dir = Path::new(base).parent().unwrap_or_else(|| Path::new(""));
    let joined = base_dir.join(name);
    let mut normalized = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => normalized.push(seg),
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(format!("ESM import '{name}' from '{base}' escapes plugin root"));
                }
            }
            _ => {
                return Err(format!(
                    "Absolute or prefixed ESM imports are forbidden (from '{base}' -> '{name}')"
                ));
            }
        }
    }
    let rel = normalized.to_string_lossy().replace('\\', "/");
    if !is_safe_relative_path(&rel) || !(rel.ends_with(".mjs") || rel.ends_with(".js")) {
        return Err(format!(
            "Resolved module '{rel}' from '{base}' must be a safe relative .mjs or .js file"
        ));
    }
    validate_plugin_file_no_symlink(root, &normalized)?;
    Ok(rel)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum JsScanTok {
    Ident(String),
    Str(String),
    Punct(char),
}

fn tokenize_top_level_esm(source: &str) -> Vec<(usize, JsScanTok)> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut brace_depth: usize = 0;
    let mut out = Vec::new();
    let mut prev_allows_regex = true;
    let mut template_expr_stack: Vec<usize> = Vec::new();

    let scan_quoted = |bytes: &[u8], start: usize, quote: u8| -> (String, usize) {
        let mut idx = start + 1;
        let mut buf = String::new();
        while idx < bytes.len() {
            let b = bytes[idx];
            if b == b'\\' {
                if idx + 1 < bytes.len() {
                    let esc = bytes[idx + 1];
                    match esc {
                        b'n' => buf.push('\n'),
                        b'r' => buf.push('\r'),
                        b't' => buf.push('\t'),
                        other => buf.push(other as char),
                    }
                    idx += 2;
                    continue;
                }
                break;
            }
            if b == quote {
                return (buf, idx + 1);
            }
            if let Some(ch) = std::str::from_utf8(&bytes[idx..])
                .ok()
                .and_then(|s| s.chars().next())
            {
                buf.push(ch);
                idx += ch.len_utf8();
            } else {
                idx += 1;
            }
        }
        (buf, bytes.len())
    };

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        // Regex literal
        if b == b'/' && prev_allows_regex {
            i += 1;
            let mut in_class = false;
            while i < len {
                let c = bytes[i];
                if c == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if c == b'[' {
                    in_class = true;
                } else if c == b']' {
                    in_class = false;
                } else if c == b'/' && !in_class {
                    i += 1;
                    while i < len && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    break;
                } else if c == b'\n' {
                    break;
                }
                i += 1;
            }
            prev_allows_regex = false;
            continue;
        }
        // Quoted string
        if b == b'\'' || b == b'"' {
            let (text, next_i) = scan_quoted(bytes, i, b);
            if brace_depth == 0 {
                out.push((0, JsScanTok::Str(text)));
            }
            i = next_i;
            prev_allows_regex = false;
            continue;
        }
        // Template literal
        if b == b'`' {
            i += 1;
            while i < len {
                let c = bytes[i];
                if c == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if c == b'`' {
                    i += 1;
                    break;
                }
                if c == b'$' && i + 1 < len && bytes[i + 1] == b'{' {
                    template_expr_stack.push(brace_depth);
                    brace_depth += 1;
                    i += 2;
                    prev_allows_regex = true;
                    break;
                }
                i += 1;
            }
            if template_expr_stack.last().copied() != Some(brace_depth.saturating_sub(1)) {
                prev_allows_regex = false;
            }
            continue;
        }
        // Braces (including template `${...}` continuation)
        if b == b'{' {
            if brace_depth == 0 {
                out.push((0, JsScanTok::Punct('{')));
            }
            brace_depth += 1;
            i += 1;
            prev_allows_regex = true;
            continue;
        }
        if b == b'}' {
            brace_depth = brace_depth.saturating_sub(1);
            if template_expr_stack.last().copied() == Some(brace_depth) {
                template_expr_stack.pop();
                // Continue scanning the rest of the template literal
                i += 1;
                let mut reentered_expr = false;
                while i < len {
                    let c = bytes[i];
                    if c == b'\\' {
                        i = (i + 2).min(len);
                        continue;
                    }
                    if c == b'`' {
                        i += 1;
                        break;
                    }
                    if c == b'$' && i + 1 < len && bytes[i + 1] == b'{' {
                        template_expr_stack.push(brace_depth);
                        brace_depth += 1;
                        i += 2;
                        reentered_expr = true;
                        break;
                    }
                    i += 1;
                }
                prev_allows_regex = reentered_expr;
                continue;
            }
            if brace_depth == 0 {
                out.push((0, JsScanTok::Punct('}')));
            }
            i += 1;
            prev_allows_regex = false;
            continue;
        }
        // Identifier / keyword
        if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$') {
                i += 1;
            }
            let ident = String::from_utf8_lossy(&bytes[start..i]).into_owned();
            prev_allows_regex = matches!(
                ident.as_str(),
                "return"
                    | "case"
                    | "throw"
                    | "of"
                    | "in"
                    | "typeof"
                    | "void"
                    | "delete"
                    | "yield"
                    | "await"
                    | "else"
                    | "do"
                    | "new"
            );
            if brace_depth == 0 {
                out.push((0, JsScanTok::Ident(ident)));
            }
            continue;
        }
        // Number literal
        if b.is_ascii_digit() {
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_') {
                i += 1;
            }
            prev_allows_regex = false;
            continue;
        }
        // Punctuation
        let ch = b as char;
        if brace_depth == 0 {
            out.push((0, JsScanTok::Punct(ch)));
        }
        prev_allows_regex = !matches!(ch, ')' | ']');
        i += 1;
    }
    out
}

/// Extracts static top-level `import ... from '...'`, `import '...'`, and `export ... from '...'`
/// module specifiers from already syntax-validated ESM source.
fn extract_static_esm_specifiers(source: &str) -> Vec<String> {
    let toks = tokenize_top_level_esm(source);
    let mut specs = Vec::new();
    let mut i = 0usize;
    while i < toks.len() {
        let is_member_prop = i > 0 && toks[i - 1].1 == JsScanTok::Punct('.');
        if !is_member_prop {
            match &toks[i].1 {
                JsScanTok::Ident(kw) if kw == "import" => {
                    if let Some((_, next)) = toks.get(i + 1) {
                        match next {
                            JsScanTok::Punct('(') | JsScanTok::Punct('.') => {}
                            JsScanTok::Str(spec) => {
                                specs.push(spec.clone());
                                i += 2;
                                continue;
                            }
                            _ => {
                                let mut j = i + 1;
                                while j < toks.len() {
                                    match &toks[j].1 {
                                        JsScanTok::Ident(id) if id == "from" => {
                                            if let Some((_, JsScanTok::Str(spec))) = toks.get(j + 1) {
                                                specs.push(spec.clone());
                                                i = j + 2;
                                                break;
                                            }
                                        }
                                        JsScanTok::Punct(';') => {
                                            i = j + 1;
                                            break;
                                        }
                                        _ => {}
                                    }
                                    j += 1;
                                }
                                if j < toks.len() {
                                    continue;
                                }
                            }
                        }
                    }
                }
                JsScanTok::Ident(kw) if kw == "export" => {
                    match toks.get(i + 1).map(|(_, t)| t) {
                        Some(JsScanTok::Punct('*')) => {
                            let mut j = i + 2;
                            if matches!(toks.get(j), Some((_, JsScanTok::Ident(id))) if id == "as") {
                                j += 2;
                            }
                            if matches!(toks.get(j), Some((_, JsScanTok::Ident(id))) if id == "from")
                            {
                                if let Some((_, JsScanTok::Str(spec))) = toks.get(j + 1) {
                                    specs.push(spec.clone());
                                    i = j + 2;
                                    continue;
                                }
                            }
                        }
                        Some(JsScanTok::Punct('{')) => {
                            // Top-level `{` is immediately followed by matching `}` in top-level stream.
                            if matches!(toks.get(i + 2), Some((_, JsScanTok::Punct('}'))))
                                && matches!(toks.get(i + 3), Some((_, JsScanTok::Ident(id))) if id == "from")
                            {
                                if let Some((_, JsScanTok::Str(spec))) = toks.get(i + 4) {
                                    specs.push(spec.clone());
                                    i += 5;
                                    continue;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    specs
}

/// Validates ESM module syntax, static relative imports, file count (<= 16), and total byte size
/// (<= 4 MiB) across ALL `.mjs`/`.js` files offline using QuickJS-NG `Module::declare` (no plugin
/// code is executed).
pub fn validate_esm_package(plugin_root: &Path, entry_rel: &str) -> Result<usize, String> {
    if !is_safe_relative_path(entry_rel)
        || !(entry_rel.ends_with(".mjs") || entry_rel.ends_with(".js"))
    {
        return Err(format!("Invalid JS entry path: {entry_rel}"));
    }
    let mut js_files = Vec::new();
    let mut total_bytes: usize = 0;
    collect_js_files(plugin_root, plugin_root, &mut js_files, &mut total_bytes)?;
    if js_files.len() > MAX_JS_FILES {
        return Err(format!(
            "JS file count {} exceeds maximum {MAX_JS_FILES}",
            js_files.len()
        ));
    }
    if total_bytes > MAX_JS_BYTES {
        return Err(format!(
            "Total JS size {total_bytes} bytes exceeds maximum {MAX_JS_BYTES} bytes"
        ));
    }
    let _entry_path = validate_plugin_file_no_symlink(plugin_root, Path::new(entry_rel))?;

    let mut rel_files: Vec<(String, PathBuf)> = Vec::with_capacity(js_files.len());
    for full in &js_files {
        let rel = full
            .strip_prefix(plugin_root)
            .map_err(|_| "JS module path escaped plugin root".to_owned())?
            .to_string_lossy()
            .replace('\\', "/");
        let verified = validate_plugin_file_no_symlink(plugin_root, Path::new(&rel))?;
        rel_files.push((rel, verified));
    }
    rel_files.sort_by(|a, b| a.0.cmp(&b.0));

    let rt = Runtime::new().map_err(|e| format!("QuickJS runtime init failed: {e}"))?;
    rt.set_memory_limit(JS_MEMORY_LIMIT_BYTES);
    rt.set_max_stack_size(JS_MAX_STACK_BYTES);
    rt.set_loader(
        PluginEsmResolver {
            root: plugin_root.to_path_buf(),
        },
        PluginEsmLoader {
            root: plugin_root.to_path_buf(),
            loaded_files: 0,
            loaded_bytes: 0,
        },
    );
    let ctx = Context::full(&rt).map_err(|e| format!("QuickJS context init failed: {e}"))?;
    ctx.with(|ctx| {
        for (rel, full) in &rel_files {
            let source = fs::read_to_string(full)
                .map_err(|e| format!("Failed to read ESM module {rel}: {e}"))?;
            Module::declare(ctx.clone(), rel.as_str(), source.as_str()).map_err(|e| {
                let detail = format_qjs_error(&ctx, e);
                format!("ESM syntax error in {rel}: {detail}")
            })?;
            for spec in extract_static_esm_specifiers(&source) {
                resolve_esm_specifier(plugin_root, rel, &spec)?;
            }
        }
        Ok::<(), String>(())
    })?;
    Ok(js_files.len())
}

fn collect_js_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<PathBuf>,
    total_bytes: &mut usize,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("Cannot read plugin dir: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Cannot read dir entry: {e}"))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("Cannot stat {}: {e}", path.display()))?;
        if is_reparse_or_symlink(&meta) {
            return Err("Symlinks and reparse points are forbidden inside plugin packages.".into());
        }
        if meta.is_dir() {
            if entry.file_name() == "node_modules" {
                return Err("node_modules is forbidden inside plugin packages; bundle to pure ESM.".into());
            }
            collect_js_files(root, &path, out, total_bytes)?;
        } else if meta.is_file() {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .map(str::to_ascii_lowercase);
            if matches!(ext.as_deref(), Some("mjs" | "js" | "cjs")) {
                if ext.as_deref() == Some("cjs") {
                    return Err("CommonJS (.cjs) files are forbidden; use pure ESM (.mjs/.js).".into());
                }
                *total_bytes = total_bytes.saturating_add(meta.len() as usize);
                out.push(path);
            }
        }
    }
    Ok(())
}

/// Validates every path component under `root` against symlinks, Windows reparse points, and
/// canonical escape before any ESM file is resolved or loaded at runtime.
fn validate_plugin_file_no_symlink(root: &Path, rel: &Path) -> Result<PathBuf, String> {
    let root_meta =
        fs::symlink_metadata(root).map_err(|e| format!("Invalid plugin root: {e}"))?;
    if is_reparse_or_symlink(&root_meta) || !root_meta.is_dir() {
        return Err("Plugin root cannot be a symlink or reparse point.".into());
    }
    let mut current = root.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::CurDir => continue,
            Component::Normal(seg) => {
                current.push(seg);
                let meta = fs::symlink_metadata(&current)
                    .map_err(|_| format!("ESM file not found: {}", rel.display()))?;
                if is_reparse_or_symlink(&meta) {
                    return Err("Symlink or reparse point traversal is forbidden in ESM imports.".into());
                }
            }
            _ => return Err("Unsafe ESM path component.".into()),
        }
    }
    let canonical_root =
        fs::canonicalize(root).map_err(|e| format!("Failed to canonicalize plugin root: {e}"))?;
    let canonical_file = fs::canonicalize(&current)
        .map_err(|_| format!("ESM file not found: {}", rel.display()))?;
    if !canonical_file.starts_with(&canonical_root) || !canonical_file.is_file() {
        return Err("ESM file escaped plugin root or is not a regular file.".into());
    }
    Ok(canonical_file)
}

fn resolve_allowed_ble_services(manifest: &PluginManifestV3) -> Option<Vec<String>> {
    let mut scoped = Vec::new();
    for spec in [
        manifest.permissions.ble.as_ref(),
        manifest.optional_permissions.ble.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        match spec {
            BlePermission::Enabled(true) => return None,
            BlePermission::Enabled(false) => {}
            BlePermission::Scoped { service_uuids, .. } => {
                for uuid in service_uuids {
                    let norm = normalize_uuid(uuid);
                    if !norm.is_empty() && !scoped.contains(&norm) {
                        scoped.push(norm);
                    }
                }
            }
        }
    }
    (!scoped.is_empty()).then_some(scoped)
}

fn is_ble_service_permitted(allowed: &Option<Vec<String>>, service_uuid: &str) -> bool {
    match allowed {
        None => true,
        Some(list) => {
            let norm = normalize_uuid(service_uuid);
            list.iter().any(|u| u == &norm)
        }
    }
}

pub(crate) fn resolve_allowed_services(manifest: &PluginManifestV3) -> (Vec<String>, Vec<String>) {
    let mut provide = Vec::new();
    let mut consume = Vec::new();
    for spec in [
        manifest.permissions.services.as_ref(),
        manifest.optional_permissions.services.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        for name in &spec.provide {
            if !provide.contains(name) {
                provide.push(name.clone());
            }
        }
        for name in &spec.consume {
            if !consume.contains(name) {
                consume.push(name.clone());
            }
        }
    }
    (provide, consume)
}

fn resolve_hid_filters(manifest: &PluginManifestV3) -> Option<Vec<HidDeviceFilter>> {
    let mut out = Vec::new();
    for spec in [
        manifest.permissions.hid.as_ref(),
        manifest.optional_permissions.hid.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        match spec {
            HidPermission::Enabled(true) => return None,
            HidPermission::Enabled(false) => {}
            HidPermission::Scoped { devices } => out.extend(devices.iter().cloned()),
        }
    }
    (!out.is_empty()).then_some(out)
}

fn resolve_serial_filters(manifest: &PluginManifestV3) -> Option<Vec<UsbVidPidFilter>> {
    let mut out = Vec::new();
    for spec in [
        manifest.permissions.serial.as_ref(),
        manifest.optional_permissions.serial.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        match spec {
            SerialPermission::Enabled(true) => return None,
            SerialPermission::Enabled(false) => {}
            SerialPermission::Scoped { devices } => out.extend(devices.iter().cloned()),
        }
    }
    (!out.is_empty()).then_some(out)
}

fn resolve_allowed_ble_name_prefixes(manifest: &PluginManifestV3) -> Option<Vec<String>> {
    let mut prefixes = Vec::new();
    for spec in [
        manifest.permissions.ble.as_ref(),
        manifest.optional_permissions.ble.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        match spec {
            BlePermission::Enabled(true) => return None,
            BlePermission::Enabled(false) => {}
            BlePermission::Scoped { name_prefixes, .. } => {
                for p in name_prefixes {
                    let trimmed = p.trim();
                    if !trimmed.is_empty()
                        && !prefixes
                            .iter()
                            .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
                    {
                        prefixes.push(trimmed.to_owned());
                    }
                }
            }
        }
    }
    (!prefixes.is_empty()).then_some(prefixes)
}

fn is_ble_name_permitted(allowed_prefixes: &Option<Vec<String>>, device_name: &str) -> bool {
    let Some(prefixes) = allowed_prefixes else {
        return true;
    };
    let lower_name = device_name.trim().to_ascii_lowercase();
    prefixes
        .iter()
        .any(|p| lower_name.starts_with(&p.to_ascii_lowercase()))
}

pub(crate) fn resolve_mijia_manifest_flags(manifest: &PluginManifestV3) -> (bool, bool, bool) {
    let (mut r, mut w, mut s) = (false, false, false);
    for spec in [
        manifest.permissions.mijia.as_ref(),
        manifest.optional_permissions.mijia.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        match spec {
            MijiaPermission::Enabled(true) => return (true, true, true),
            MijiaPermission::Enabled(false) => {}
            MijiaPermission::Scoped {
                read,
                write,
                scenes,
            } => {
                r |= *read;
                w |= *write;
                s |= *scenes;
            }
        }
    }
    (r, w, s)
}

// ============================================================================
// Sandboxed Pure ESM Resolver & Loader (confined strictly to plugin_root)
// ============================================================================

struct PluginEsmResolver {
    root: PathBuf,
}

impl Resolver for PluginEsmResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        resolve_esm_specifier(&self.root, base, name)
            .map_err(|msg| QjsError::new_resolving_message(base, name, msg))
    }
}

struct PluginEsmLoader {
    root: PathBuf,
    loaded_files: usize,
    loaded_bytes: usize,
}

impl Loader for PluginEsmLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, rquickjs::module::Declared>> {
        if self.loaded_files >= MAX_JS_FILES {
            return Err(QjsError::new_loading_message(
                name,
                "Exceeded maximum 16 ESM modules per plugin",
            ));
        }
        let full = validate_plugin_file_no_symlink(&self.root, Path::new(name))
            .map_err(|msg| QjsError::new_loading_message(name, msg))?;
        let source = fs::read_to_string(&full)
            .map_err(|_| QjsError::new_loading_message(name, "Failed to read ESM file"))?;
        if self.loaded_bytes.saturating_add(source.len()) > MAX_JS_BYTES {
            return Err(QjsError::new_loading_message(
                name,
                "Exceeded maximum 4 MiB JS source budget",
            ));
        }
        self.loaded_files += 1;
        self.loaded_bytes += source.len();
        Module::declare(ctx.clone(), name, source)
    }
}

// ============================================================================
// Worker Thread Messages & Bounded Event Queue (drop-oldest for telemetry/notify)
// ============================================================================

enum WorkerCommand {
    CardAction {
        payload: CardActionPayload,
        reply: oneshot::Sender<Result<(), String>>,
    },
    BlockAction {
        payload: BlockActionPayload,
        reply: oneshot::Sender<Result<(), String>>,
    },
    RenderDetail {
        device_id: String,
        reply: oneshot::Sender<Result<Value, String>>,
    },
    ServiceInvoke {
        request: ServiceInvokeRequest,
        reply: oneshot::Sender<Result<Value, BackendError>>,
    },
    Shutdown {
        reply: oneshot::Sender<ScopeSnapshot>,
    },
}

#[derive(Clone)]
enum InboundEvent {
    BleNotify {
        sub_id: String,
        data: Vec<u8>,
    },
    TimerFired {
        timer_id: u64,
        interval: bool,
    },
    ServiceStateChanged {
        handle_id: String,
        state: ServiceHandleState,
        provider_plugin_id: Option<String>,
    },
    NetTcpData {
        socket_id: String,
        data: Vec<u8>,
    },
    NetAeadFrame {
        socket_id: String,
        data: Vec<u8>,
    },
    NetMqttMessage {
        handle_id: String,
        topic: String,
        payload: Vec<u8>,
    },
}

enum RpcRequest {
    BleScan {
        call_id: u64,
        include_unpaired: bool,
    },
    BleConnect {
        call_id: u64,
        device_id: String,
    },
    BleRead {
        call_id: u64,
        conn_id: String,
        service_uuid: String,
        characteristic_uuid: String,
    },
    BleWrite {
        call_id: u64,
        conn_id: String,
        service_uuid: String,
        characteristic_uuid: String,
        data: Vec<u8>,
        without_response: bool,
    },
    BleSubscribeNotify {
        call_id: u64,
        conn_id: String,
        service_uuid: String,
        characteristic_uuid: String,
    },
    BleUnsubscribeNotify {
        call_id: u64,
        sub_id: String,
    },
    BleClose {
        call_id: u64,
        conn_id: String,
    },
    TelemetryRead {
        call_id: u64,
        metrics: Vec<String>,
    },
    TelemetryHostInfo {
        call_id: u64,
        key: String,
    },
    StorageGet {
        call_id: u64,
        key: String,
    },
    StorageSet {
        call_id: u64,
        key: String,
        value: Value,
    },
    StorageDelete {
        call_id: u64,
        key: String,
    },
    StorageGetSecret {
        call_id: u64,
        key: String,
    },
    StorageSetSecret {
        call_id: u64,
        key: String,
        value: String,
    },
    StorageDeleteSecret {
        call_id: u64,
        key: String,
    },
    FileReadChunk {
        call_id: u64,
        handle_id: String,
        offset: u64,
        length: usize,
    },
    FileClose {
        call_id: u64,
        handle_id: String,
    },
    DisplayGetRefreshRates {
        call_id: u64,
    },
    DisplaySetRefreshRate {
        call_id: u64,
        hz: u32,
    },
    DisplayListMonitors {
        call_id: u64,
    },
    DisplayGetBrightness {
        call_id: u64,
        monitor_id: String,
    },
    DisplaySetBrightness {
        call_id: u64,
        monitor_id: String,
        value: u32,
    },
    DisplayGetInputSource {
        call_id: u64,
        monitor_id: String,
    },
    DisplaySetInputSource {
        call_id: u64,
        monitor_id: String,
        code: u32,
    },
    HardwareStatus {
        call_id: u64,
    },
    HardwareListGpus {
        call_id: u64,
    },
    HardwareAcquireLease {
        call_id: u64,
        bus: String,
        physical_id: String,
    },
    HardwareHeartbeatLease {
        call_id: u64,
        lease_id: String,
    },
    HardwareReleaseLease {
        call_id: u64,
        lease_id: String,
    },
    HardwareSetGpuPower {
        call_id: u64,
        lease_id: String,
        watts: i32,
    },
    HardwareSetGpuTempLimit {
        call_id: u64,
        lease_id: String,
        celsius: i32,
    },
    HardwareSetGpuFan {
        call_id: u64,
        lease_id: String,
        fan: u8,
        mode: String,
        percent: Option<i32>,
    },
    HardwareSetMotherboardPwm {
        call_id: u64,
        lease_id: String,
        chip_id: String,
        channel: u8,
        percent: i32,
    },
    HardwareWmiWrite {
        call_id: u64,
        lease_id: String,
        namespace: String,
        channel: String,
        value: Value,
    },
    ServiceCall {
        call_id: u64,
        handle_id: String,
        method: String,
        params: Value,
        timeout_ms: Option<u64>,
        call_stack: Option<Vec<String>>,
        causal: Option<CausalContext>,
    },
    NetFetch {
        call_id: u64,
        req: NetFetchRequest,
    },
    NetConnectTcp {
        call_id: u64,
        host: String,
        port: u16,
        timeout_ms: u64,
    },
    NetSendTcp {
        call_id: u64,
        socket_id: String,
        data: Vec<u8>,
    },
    NetUpgradeAead {
        call_id: u64,
        socket_id: String,
        opts: AeadUpgradeOptions,
    },
    NetCloseTcp {
        call_id: u64,
        socket_id: String,
    },
    NetMdnsBrowse {
        call_id: u64,
        service_type: String,
        timeout_ms: u64,
    },
    NetMqttConnect {
        call_id: u64,
        host: String,
        port: u16,
        client_id: String,
        username: Option<String>,
        password: Option<String>,
    },
    NetMqttSubscribe {
        call_id: u64,
        handle_id: String,
        topic: String,
    },
    NetMqttPublish {
        call_id: u64,
        handle_id: String,
        topic: String,
        payload: Vec<u8>,
        retain: bool,
    },
    NetMqttClose {
        call_id: u64,
        handle_id: String,
    },
    CryptoOp {
        call_id: u64,
        op: String,
        params: Value,
    },
    HidEnumerate {
        call_id: u64,
    },
    HidOpen {
        call_id: u64,
        path: String,
        writable: bool,
    },
    HidRead {
        call_id: u64,
        handle_id: String,
        timeout_ms: u64,
    },
    HidWrite {
        call_id: u64,
        handle_id: String,
        report: Vec<u8>,
    },
    HidGetFeatureReport {
        call_id: u64,
        handle_id: String,
        report_id: u8,
        length: usize,
    },
    HidSendFeatureReport {
        call_id: u64,
        handle_id: String,
        report: Vec<u8>,
    },
    HidClose {
        call_id: u64,
        handle_id: String,
    },
    SerialEnumerate {
        call_id: u64,
    },
    SerialOpen {
        call_id: u64,
        port_id: String,
        baud_rate: u32,
    },
    SerialRead {
        call_id: u64,
        handle_id: String,
        length: usize,
        timeout_ms: u64,
    },
    SerialWrite {
        call_id: u64,
        handle_id: String,
        data: Vec<u8>,
    },
    SerialClose {
        call_id: u64,
        handle_id: String,
    },
    NotifySend {
        call_id: u64,
        title: String,
        body: String,
    },
    MijiaReadProperties {
        call_id: u64,
        home_id: String,
        requests: Vec<MijiaPropertyReadRequest>,
    },
    MijiaSetProperty {
        call_id: u64,
        home_id: String,
        did: String,
        siid: u32,
        piid: u32,
        value: Value,
        causal: Option<CausalContext>,
    },
    MijiaRunScene {
        call_id: u64,
        home_id: String,
        scene_id: String,
        causal: Option<CausalContext>,
    },
    ScheduleTimer {
        timer_id: u64,
        delay_ms: u64,
        interval: bool,
    },
    CancelTimer {
        timer_id: u64,
    },
}

enum RpcReplyPayload {
    Json(Value),
    Bytes(Vec<u8>),
    Error(BackendError),
}

struct RpcReply {
    call_id: u64,
    payload: RpcReplyPayload,
}

/// Bounded drop-oldest event ring paired with a Tokio `Notify` wake signal.
/// Implements Section 3.1: inbound event queue capacity = 256; drops oldest event on overflow.
#[derive(Clone)]
struct BoundedEventQueue {
    queue: Arc<Mutex<VecDeque<InboundEvent>>>,
    notify: Arc<tokio::sync::Notify>,
    scope: EffectScope,
}

impl BoundedEventQueue {
    fn new(scope: EffectScope) -> Self {
        Self {
            queue: Arc::new(Mutex::new(VecDeque::with_capacity(INBOUND_EVENT_CAPACITY))),
            notify: Arc::new(tokio::sync::Notify::new()),
            scope,
        }
    }

    fn push(&self, event: InboundEvent) {
        if self.scope.is_cancelled() {
            return;
        }
        {
            let mut q = self.queue.lock().unwrap();
            if q.len() >= INBOUND_EVENT_CAPACITY {
                q.pop_front();
                self.scope.record_dropped_event();
            }
            q.push_back(event);
        }
        self.notify.notify_one();
    }

    fn pop(&self) -> Option<InboundEvent> {
        self.queue.lock().unwrap().pop_front()
    }
}

/// Public handle to one running QuickJS-NG plugin worker thread.
pub struct JsPluginHandle {
    plugin_id: String,
    cmd_tx: mpsc::Sender<WorkerCommand>,
    scope: EffectScope,
    logs: LogRing,
    status: Arc<Mutex<PluginRuntimeStatus>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl JsPluginHandle {
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn status(&self) -> PluginRuntimeStatus {
        self.status.lock().unwrap().clone()
    }

    pub fn scope_snapshot(&self) -> ScopeSnapshot {
        self.scope.snapshot()
    }

    pub fn register_file_handle(&self, handle_id: String) -> bool {
        self.scope.register_file_handle(handle_id)
    }

    pub fn unregister_file_handle(&self, handle_id: &str) {
        self.scope.unregister_file_handle(handle_id);
    }

    pub fn logs(&self) -> Vec<PluginLogEntry> {
        self.logs.snapshot()
    }

    pub async fn dispatch_card_action(&self, payload: CardActionPayload) -> Result<(), String> {
        if matches!(self.status(), PluginRuntimeStatus::Faulted { .. } | PluginRuntimeStatus::Stopped) {
            return Err("插件当前未运行或已熔断。".into());
        }
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .try_send(WorkerCommand::CardAction { payload, reply: tx })
            .map_err(|_| "插件运行线程繁忙或已退出。".to_owned())?;
        tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .map_err(|_| "插件卡片操作超时。".to_owned())?
            .map_err(|_| "插件运行线程未返回响应。".to_owned())?
    }

    pub async fn dispatch_block_action(&self, payload: BlockActionPayload) -> Result<(), String> {
        if matches!(self.status(), PluginRuntimeStatus::Faulted { .. } | PluginRuntimeStatus::Stopped) {
            return Err("插件当前未运行或已熔断。".into());
        }
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .try_send(WorkerCommand::BlockAction { payload, reply: tx })
            .map_err(|_| "插件运行线程繁忙或已退出。".to_owned())?;
        tokio::time::timeout(Duration::from_secs(15), rx)
            .await
            .map_err(|_| "插件积木操作超时。".to_owned())?
            .map_err(|_| "插件运行线程未返回响应。".to_owned())?
    }

    pub async fn render_detail(&self, device_id: String) -> Result<Value, String> {
        if matches!(self.status(), PluginRuntimeStatus::Faulted { .. } | PluginRuntimeStatus::Stopped) {
            return Err("插件当前未运行或已熔断。".into());
        }
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .try_send(WorkerCommand::RenderDetail {
                device_id,
                reply: tx,
            })
            .map_err(|_| "插件运行线程繁忙或已退出。".to_owned())?;
        tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .map_err(|_| "插件详情渲染超时。".to_owned())?
            .map_err(|_| "插件运行线程未返回响应。".to_owned())?
    }

    pub async fn shutdown(&self) -> ScopeSnapshot {
        let (tx, rx) = oneshot::channel();
        let stopped = tokio::time::timeout(Duration::from_secs(3), async {
            self.cmd_tx.send(WorkerCommand::Shutdown { reply: tx }).await.ok()?;
            rx.await.ok()
        }).await;
        if !matches!(stopped, Ok(Some(_))) {
            // Interrupt QuickJS without erasing the resource list needed for cleanup.
            self.scope.token().cancel();
        }
        let handle = self.thread.lock().unwrap().take();
        if let Some(handle) = handle {
            join_worker(handle).await;
        }
        self.scope.snapshot()
    }
}

async fn join_worker(handle: JoinHandle<()>) {
    let end = Instant::now() + Duration::from_secs(2);
    while !handle.is_finished() && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    if handle.is_finished() {
        let _ = handle.join();
    }
}

pub async fn spawn_js_plugin(
    manifest: PluginManifestV3,
    plugin_root: PathBuf,
    host_platform: HostPlatform,
    backend: Arc<dyn PluginBackend>,
    registry: Arc<DeviceStateRegistry>,
    delta_sink: DeltaSink,
    fault_sink: FaultSink,
) -> Result<JsPluginHandle, String> {
    let entry = match &manifest.runtime {
        super::manifest::RuntimeSpec::Js { entry } => entry.clone(),
        _ => return Err("RuntimeSpec is not JS.".into()),
    };
    let compat = check_platform_compatibility(&manifest, &host_platform)
        .map_err(|e| format!("{}: {:?}", e.code, e.missing_capabilities))?;

    let plugin_id = manifest.id.clone();
    let scope = EffectScope::new(&plugin_id);
    let logs = LogRing::default();
    let status = Arc::new(Mutex::new(PluginRuntimeStatus::Running));
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>(64);
    let (boot_tx, boot_rx) = oneshot::channel::<Result<(), String>>();

    let thread_name = format!("plugin-js-{}", plugin_id.chars().take(24).collect::<String>());
    let worker_scope = scope.clone();
    let worker_logs = logs.clone();
    let worker_status = status.clone();
    let worker_id = plugin_id.clone();
    let worker_cmd_tx = cmd_tx.clone();

    let handle = std::thread::Builder::new()
        .name(thread_name)
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = boot_tx.send(Err(format!("Failed to create plugin Tokio runtime: {e}")));
                    return;
                }
            };
            rt.block_on(run_plugin_worker(
                manifest,
                entry,
                plugin_root,
                host_platform,
                compat.active_capabilities,
                compat.hints,
                backend,
                registry,
                worker_scope,
                worker_logs,
                worker_status,
                delta_sink,
                fault_sink,
                worker_cmd_tx,
                cmd_rx,
                boot_tx,
            ));
        })
        .map_err(|e| format!("Failed to spawn plugin worker thread: {e}"))?;

    match tokio::time::timeout(Duration::from_secs(5), boot_rx).await {
        Ok(Ok(Ok(()))) => Ok(JsPluginHandle {
            plugin_id,
            cmd_tx,
            scope,
            logs,
            status,
            thread: Mutex::new(Some(handle)),
        }),
        Ok(Ok(Err(err))) => {
            drop(cmd_tx);
            scope.token().cancel();
            join_worker(handle).await;
            Err(err)
        }
        _ => {
            drop(cmd_tx);
            scope.token().cancel();
            join_worker(handle).await;
            Err(format!("Plugin '{worker_id}' setup timed out or aborted."))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_plugin_worker(
    manifest: PluginManifestV3,
    entry_rel: String,
    plugin_root: PathBuf,
    host_platform: HostPlatform,
    active_capabilities: Vec<super::manifest::CapabilityKey>,
    hints: Vec<super::manifest::CapabilityCompatibilityHint>,
    backend: Arc<dyn PluginBackend>,
    registry: Arc<DeviceStateRegistry>,
    scope: EffectScope,
    logs: LogRing,
    status: Arc<Mutex<PluginRuntimeStatus>>,
    delta_sink: DeltaSink,
    fault_sink: FaultSink,
    cmd_tx: mpsc::Sender<WorkerCommand>,
    mut cmd_rx: mpsc::Receiver<WorkerCommand>,
    boot_tx: oneshot::Sender<Result<(), String>>,
) {
    let plugin_id = manifest.id.clone();
    let allowed_ble_services = resolve_allowed_ble_services(&manifest);
    let allowed_ble_name_prefixes = Arc::new(resolve_allowed_ble_name_prefixes(&manifest));
    let (allowed_service_provides, allowed_service_uses) = resolve_allowed_services(&manifest);
    let net_perms = Arc::new(merge_net_permissions(
        manifest.permissions.net.as_ref(),
        manifest.optional_permissions.net.as_ref(),
    ));
    let hid_filters = Arc::new(resolve_hid_filters(&manifest));
    let serial_filters = Arc::new(resolve_serial_filters(&manifest));
    let mijia_flags = resolve_mijia_manifest_flags(&manifest);
    let entry_path = match validate_plugin_file_no_symlink(&plugin_root, Path::new(&entry_rel)) {
        Ok(p) => p,
        Err(e) => {
            let _ = boot_tx.send(Err(format!("Unsafe or missing entry '{entry_rel}': {e}")));
            return;
        }
    };
    let entry_source = match fs::read_to_string(&entry_path) {
        Ok(s) => s,
        Err(e) => {
            let _ = boot_tx.send(Err(format!("Cannot read entry '{entry_rel}': {e}")));
            return;
        }
    };

    let qjs_rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            let _ = boot_tx.send(Err(format!("QuickJS init failed: {e}")));
            return;
        }
    };
    qjs_rt.set_memory_limit(JS_MEMORY_LIMIT_BYTES);
    qjs_rt.set_max_stack_size(JS_MAX_STACK_BYTES);
    qjs_rt.set_loader(
        PluginEsmResolver {
            root: plugin_root.clone(),
        },
        PluginEsmLoader {
            root: plugin_root.clone(),
            loaded_files: 1,
            loaded_bytes: entry_source.len(),
        },
    );

    // Layer 1 InterruptHandler: interrupts synchronous turns exceeding 500ms or cancelled Scope.
    let turn_deadline_ms = Arc::new(AtomicU64::new(0));
    let turn_interrupted = Arc::new(AtomicBool::new(false));
    let started_epoch = Instant::now();
    {
        let deadline = turn_deadline_ms.clone();
        let interrupted = turn_interrupted.clone();
        let cancel = scope.token();
        qjs_rt.set_interrupt_handler(Some(Box::new(move || {
            if cancel.is_cancelled() {
                interrupted.store(true, Ordering::Relaxed);
                return true;
            }
            let limit = deadline.load(Ordering::Relaxed);
            if limit > 0 {
                let elapsed = started_epoch.elapsed().as_millis() as u64;
                if elapsed >= limit {
                    interrupted.store(true, Ordering::Relaxed);
                    return true;
                }
            }
            false
        })));
    }

    let qjs_ctx = match Context::full(&qjs_rt) {
        Ok(ctx) => ctx,
        Err(e) => {
            let _ = boot_tx.send(Err(format!("QuickJS context failed: {e}")));
            return;
        }
    };

    let event_queue = BoundedEventQueue::new(scope.clone());
    let (rpc_tx, mut rpc_rx) = mpsc::channel::<RpcRequest>(OUTBOUND_RPC_CAPACITY);
    let (rpc_reply_tx, mut rpc_reply_rx) = mpsc::channel::<RpcReply>(OUTBOUND_RPC_CAPACITY);

    let rate_limiter = Arc::new(Mutex::new(DualRateLimiter::default()));
    let breaker = Arc::new(Mutex::new(CircuitBreaker::default()));

    // Spawn host-RPC async dispatcher on THIS plugin's private `current_thread` Tokio runtime.
    let timer_handles: Arc<Mutex<HashMap<u64, tokio::task::JoinHandle<()>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    {
        let backend = backend.clone();
        let scope = scope.clone();
        let plugin_id = plugin_id.clone();
        let event_queue = event_queue.clone();
        let reply_tx = rpc_reply_tx.clone();
        let timers = timer_handles.clone();
        let net_perms = net_perms.clone();
        let hid_filters = hid_filters.clone();
        let serial_filters = serial_filters.clone();
        let ble_name_prefixes = allowed_ble_name_prefixes.clone();
        tokio::spawn(async move {
            while let Some(req) = rpc_rx.recv().await {
                if scope.is_cancelled() {
                    break;
                }
                match req {
                    RpcRequest::ScheduleTimer {
                        timer_id,
                        delay_ms,
                        interval,
                    } => {
                        let effective_ms = if interval {
                            delay_ms.max(MIN_TIMER_INTERVAL_MS)
                        } else {
                            delay_ms.max(1)
                        };
                        if !scope.register_timer(timer_id) {
                            continue;
                        }
                        let eq = event_queue.clone();
                        let sc = scope.clone();
                        let timers_inner = timers.clone();
                        let jh = tokio::spawn(async move {
                            let cancel = sc.token();
                            if interval {
                                let mut ticker =
                                    tokio::time::interval(Duration::from_millis(effective_ms));
                                ticker.set_missed_tick_behavior(
                                    tokio::time::MissedTickBehavior::Skip,
                                );
                                // First tick fires immediately in Tokio; consume it so interval waits first.
                                ticker.tick().await;
                                loop {
                                    tokio::select! {
                                        biased;
                                        _ = cancel.cancelled() => break,
                                        _ = ticker.tick() => {
                                            eq.push(InboundEvent::TimerFired { timer_id, interval: true });
                                        }
                                    }
                                }
                            } else {
                                tokio::select! {
                                    biased;
                                    _ = cancel.cancelled() => {}
                                    _ = tokio::time::sleep(Duration::from_millis(effective_ms)) => {
                                        eq.push(InboundEvent::TimerFired { timer_id, interval: false });
                                    }
                                }
                            }
                            sc.unregister_timer(timer_id);
                            timers_inner.lock().unwrap().remove(&timer_id);
                        });
                        timers.lock().unwrap().insert(timer_id, jh);
                        continue;
                    }
                    RpcRequest::CancelTimer { timer_id } => {
                        if let Some(jh) = timers.lock().unwrap().remove(&timer_id) {
                            jh.abort();
                        }
                        scope.unregister_timer(timer_id);
                        continue;
                    }
                    other => {
                        let call_id = rpc_call_id(&other);
                        let permit = match scope.try_acquire_inflight() {
                            Ok(p) => p,
                            Err(code) => {
                                let _ = reply_tx
                                    .send(RpcReply {
                                        call_id,
                                        payload: RpcReplyPayload::Error(BackendError::new(
                                            serde_json::to_value(code)
                                                .ok()
                                                .and_then(|v| v.as_str().map(str::to_owned))
                                                .unwrap_or_else(|| "TOO_MANY_INFLIGHT".into()),
                                            "单插件并发异步调用超过上限（32）。",
                                        )),
                                    })
                                    .await;
                                continue;
                            }
                        };
                        let backend = backend.clone();
                        let scope = scope.clone();
                        let plugin_id = plugin_id.clone();
                        let event_queue = event_queue.clone();
                        let reply_tx = reply_tx.clone();
                        let net_perms = net_perms.clone();
                        let hid_filters = hid_filters.clone();
                        let serial_filters = serial_filters.clone();
                        let ble_name_prefixes = ble_name_prefixes.clone();
                        tokio::spawn(async move {
                            let _permit = permit;
                            let payload = execute_rpc(
                                &plugin_id,
                                other,
                                &backend,
                                &scope,
                                &event_queue,
                                &net_perms,
                                &hid_filters,
                                &serial_filters,
                                &ble_name_prefixes,
                            )
                            .await;
                            let _ = reply_tx.send(RpcReply { call_id, payload }).await;
                        });
                    }
                }
            }
        });
    }

    // Install native bridge functions + minimal Web API polyfills + `ctx` factory inside QuickJS.
    let install_res = run_turn(
        &qjs_ctx,
        &started_epoch,
        &turn_deadline_ms,
        &turn_interrupted,
        &breaker,
        |ctx| {
            install_host_bridge(
                ctx,
                &plugin_id,
                &host_platform,
                &active_capabilities,
                &allowed_ble_services,
                &allowed_service_provides,
                &allowed_service_uses,
                mijia_flags,
                &hints,
                &backend,
                &scope,
                &logs,
                &registry,
                &delta_sink,
                &event_queue,
                &cmd_tx,
                &rpc_tx,
                &rate_limiter,
                &breaker,
            )?;
            ctx.eval::<(), _>(BOOTSTRAP_POLYFILLS_AND_CTX)?;
            Ok(())
        },
    );
    if let Err(err) = install_res {
        let _ = boot_tx.send(Err(format!("Failed to bootstrap JS environment: {err}")));
        cleanup_plugin_resources(&plugin_id, &scope, &backend, &registry, &delta_sink, &timer_handles).await;
        return;
    }

    // Load & evaluate pure ESM plugin entry, then invoke `setup(ctx)`.
    let setup_res = run_turn(
        &qjs_ctx,
        &started_epoch,
        &turn_deadline_ms,
        &turn_interrupted,
        &breaker,
        |ctx| {
            let module = Module::declare(ctx.clone(), entry_rel.as_str(), entry_source)?;
            let (evaluated, _promise) = module.eval()?;
            let ns = evaluated.namespace()?;
            let plugin_obj: Object = if let Ok(def) = ns.get::<_, Object>("default") {
                def
            } else {
                ns
            };
            let set_plugin: Function = ctx.globals().get("__mijiaSetPlugin")?;
            set_plugin.call::<_, ()>((plugin_obj,))?;
            let invoke_setup: Function = ctx.globals().get("__mijiaInvokeSetup")?;
            invoke_setup.call::<_, ()>(())?;
            Ok(())
        },
    );

    if let Err(err) = setup_res {
        record_fault_and_notify(
            &plugin_id,
            &status,
            &logs,
            &fault_sink,
            PluginV3ErrorCode::RuntimeInterrupted,
            err.clone(),
        );
        cleanup_plugin_resources(&plugin_id, &scope, &backend, &registry, &delta_sink, &timer_handles).await;
        let _ = boot_tx.send(Err(err));
        return;
    }

    // Track pending async action/setup/detail callbacks keyed by request id.
    let mut boot_tx = Some(boot_tx);
    let mut pending_actions: HashMap<u64, oneshot::Sender<Result<Value, String>>> = HashMap::new();
    let mut pending_service_invokes: HashMap<u64, oneshot::Sender<Result<Value, BackendError>>> =
        HashMap::new();
    let mut next_action_id: u64 = 1;

    // Pump initial setup microtasks (and check if setup already resolved/rejected synchronously).
    let mut boot_failed = check_boot_settled(&qjs_ctx, &mut boot_tx) == Some(false);

    let mut shutdown_reply: Option<oneshot::Sender<ScopeSnapshot>> = None;
    let cancel_token = scope.token();

    // Main deterministic event loop on this plugin's isolated OS thread.
    while !boot_failed {
        if breaker.lock().unwrap().is_open() {
            let (code, reason) = breaker
                .lock()
                .unwrap()
                .fault_info()
                .cloned()
                .unwrap_or((PluginV3ErrorCode::CircuitOpen, "插件触发安全熔断。".into()));
            record_fault_and_notify(&plugin_id, &status, &logs, &fault_sink, code, reason.clone());
            if let Some(tx) = boot_tx.take() {
                let _ = tx.send(Err(reason));
            }
            for (_, tx) in pending_actions.drain() {
                let _ = tx.send(Err("插件已触发熔断。".into()));
            }
            for (_, tx) in pending_service_invokes.drain() {
                let _ = tx.send(Err(BackendError::new("SERVICE_SUSPENDED", "插件已触发熔断。")));
            }
            break;
        }

        pending_actions.retain(|_, reply| !reply.is_closed());
        pending_service_invokes.retain(|_, reply| !reply.is_closed());
        // Wait for next RPC reply, inbound event (BLE notify / timer), or host command.
        tokio::select! {
            biased;
            _ = cancel_token.cancelled() => {
                break;
            }
            Some(reply) = rpc_reply_rx.recv() => {
                let turn_res = run_turn(&qjs_ctx, &started_epoch, &turn_deadline_ms, &turn_interrupted, &breaker, |ctx| {
                    deliver_rpc_reply(ctx, reply)
                });
                if let Err(err) = turn_res {
                    logs.push("error", &format!("RPC callback error: {err}"), None);
                }
                if drain_settled_js_promises(&qjs_ctx, &mut boot_tx, &mut pending_actions, &mut pending_service_invokes) {
                    boot_failed = true;
                }
            }
            _ = event_queue.notify.notified() => {
                let mut batch = 0;
                while batch < 32 {
                    let Some(ev) = event_queue.pop() else { break };
                    batch += 1;
                    let turn_res = run_turn(&qjs_ctx, &started_epoch, &turn_deadline_ms, &turn_interrupted, &breaker, |ctx| {
                        deliver_inbound_event(ctx, ev)
                    });
                    if let Err(err) = turn_res {
                        logs.push("error", &format!("Event handler error: {err}"), None);
                        if breaker.lock().unwrap().is_open() {
                            break;
                        }
                    }
                }
                if drain_settled_js_promises(&qjs_ctx, &mut boot_tx, &mut pending_actions, &mut pending_service_invokes) {
                    boot_failed = true;
                }
            }
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    WorkerCommand::CardAction { payload, reply } => {
                        let action_id = next_action_id;
                        next_action_id += 1;
                        if reply.is_closed() { continue; }
                        let (vtx, vrx) = oneshot::channel();
                        pending_actions.insert(action_id, vtx);
                        tokio::spawn(async move {
                            let mut reply = reply;
                            let result = tokio::select! {
                                _ = reply.closed() => return,
                                value = vrx => value,
                            };
                            let mapped = match result {
                                Ok(Ok(_)) => Ok(()),
                                Ok(Err(e)) => Err(e),
                                Err(_) => Err("操作未完成。".into()),
                            };
                            let _ = reply.send(mapped);
                        });
                        let payload_json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
                        let _ = run_turn(&qjs_ctx, &started_epoch, &turn_deadline_ms, &turn_interrupted, &breaker, |ctx| {
                            let f: Function = ctx.globals().get("__mijiaDispatchCardAction")?;
                            f.call::<_, ()>((action_id as f64, payload_json))?;
                            Ok(())
                        });
                        drain_settled_js_promises(&qjs_ctx, &mut boot_tx, &mut pending_actions, &mut pending_service_invokes);
                    }
                    WorkerCommand::BlockAction { payload, reply } => {
                        let action_id = next_action_id;
                        next_action_id += 1;
                        if reply.is_closed() { continue; }
                        let (vtx, vrx) = oneshot::channel();
                        pending_actions.insert(action_id, vtx);
                        tokio::spawn(async move {
                            let mut reply = reply;
                            let result = tokio::select! {
                                _ = reply.closed() => return,
                                value = vrx => value,
                            };
                            let mapped = match result {
                                Ok(Ok(_)) => Ok(()),
                                Ok(Err(e)) => Err(e),
                                Err(_) => Err("操作未完成。".into()),
                            };
                            let _ = reply.send(mapped);
                        });
                        let payload_json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
                        let _ = run_turn(&qjs_ctx, &started_epoch, &turn_deadline_ms, &turn_interrupted, &breaker, |ctx| {
                            let f: Function = ctx.globals().get("__mijiaDispatchBlockAction")?;
                            f.call::<_, ()>((action_id as f64, payload_json))?;
                            Ok(())
                        });
                        drain_settled_js_promises(&qjs_ctx, &mut boot_tx, &mut pending_actions, &mut pending_service_invokes);
                    }
                    WorkerCommand::RenderDetail { device_id, reply } => {
                        let action_id = next_action_id;
                        next_action_id += 1;
                        pending_actions.insert(action_id, reply);
                        let _ = run_turn(&qjs_ctx, &started_epoch, &turn_deadline_ms, &turn_interrupted, &breaker, |ctx| {
                            let f: Function = ctx.globals().get("__mijiaDispatchRenderDetail")?;
                            f.call::<_, ()>((action_id as f64, device_id))?;
                            Ok(())
                        });
                        drain_settled_js_promises(&qjs_ctx, &mut boot_tx, &mut pending_actions, &mut pending_service_invokes);
                    }
                    WorkerCommand::ServiceInvoke { request, reply } => {
                        let invoke_id = next_action_id;
                        next_action_id += 1;
                        pending_service_invokes.insert(invoke_id, reply);
                        let req_json = json!({
                            "serviceName": request.service_name,
                            "method": request.method,
                            "params": request.params,
                            "callerPluginId": request.caller_plugin_id,
                            "causal": request.causal,
                            "callStack": request.call_stack,
                        })
                        .to_string();
                        let _ = run_turn(&qjs_ctx, &started_epoch, &turn_deadline_ms, &turn_interrupted, &breaker, |ctx| {
                            let f: Function = ctx.globals().get("__mijiaDispatchServiceInvoke")?;
                            f.call::<_, ()>((invoke_id as f64, req_json))?;
                            Ok(())
                        });
                        drain_settled_js_promises(&qjs_ctx, &mut boot_tx, &mut pending_actions, &mut pending_service_invokes);
                    }
                    WorkerCommand::Shutdown { reply } => {
                        // Drain queued timer tasks and abort active host timers BEFORE running
                        // async `ctx.onDispose` hooks so cancelling timers never saturates `rpc_tx`.
                        tokio::task::yield_now().await;
                        for (_, jh) in timer_handles.lock().unwrap().drain() {
                            jh.abort();
                        }
                        let _ = run_turn(&qjs_ctx, &started_epoch, &turn_deadline_ms, &turn_interrupted, &breaker, |ctx| {
                            if let Ok(f) = ctx.globals().get::<_, Function>("__mijiaRunDispose") {
                                let _ = f.call::<_, ()>((true,));
                            }
                            Ok(())
                        });
                        // Give async `ctx.onDispose` hooks a bounded 500ms window to flush pending RPCs
                        // (e.g. saving state or closing BLE connections) before deterministic teardown.
                        let dispose_deadline = tokio::time::Instant::now() + Duration::from_millis(500);
                        loop {
                            let settled = qjs_ctx.with(|ctx| {
                                ctx.globals()
                                    .get::<_, Function>("__mijiaIsDisposeSettled")
                                    .ok()
                                    .and_then(|f| f.call::<_, bool>(()).ok())
                                    .unwrap_or(true)
                            });
                            if settled || breaker.lock().unwrap().is_open() {
                                break;
                            }
                            let now = tokio::time::Instant::now();
                            if now >= dispose_deadline {
                                break;
                            }
                            match tokio::time::timeout(
                                dispose_deadline.saturating_duration_since(now),
                                rpc_reply_rx.recv(),
                            )
                            .await
                            {
                                Ok(Some(rpc_reply)) => {
                                    let _ = run_turn(
                                        &qjs_ctx,
                                        &started_epoch,
                                        &turn_deadline_ms,
                                        &turn_interrupted,
                                        &breaker,
                                        |ctx| deliver_rpc_reply(ctx, rpc_reply),
                                    );
                                }
                                _ => break,
                            }
                        }
                        shutdown_reply = Some(reply);
                        break;
                    }
                }
            }
            else => break,
        }
    }

    // Deterministic teardown: cancel Scope, abort all timers, close BLE connections/subscriptions,
    // remove plugin devices from DeviceStateRegistry, and drop QuickJS cleanly.
    cleanup_plugin_resources(&plugin_id, &scope, &backend, &registry, &delta_sink, &timer_handles).await;
    drop(qjs_ctx);
    drop(qjs_rt);
    {
        let mut st = status.lock().unwrap();
        if !matches!(*st, PluginRuntimeStatus::Faulted { .. }) {
            *st = PluginRuntimeStatus::Stopped;
        }
    }
    let final_snap = scope.snapshot();
    if let Some(reply) = shutdown_reply {
        let _ = reply.send(final_snap);
    }
}

async fn cleanup_plugin_resources(
    plugin_id: &str,
    scope: &EffectScope,
    backend: &Arc<dyn PluginBackend>,
    registry: &Arc<DeviceStateRegistry>,
    delta_sink: &DeltaSink,
    timers: &Arc<Mutex<HashMap<u64, tokio::task::JoinHandle<()>>>>,
) {
    let subs = scope.active_ble_notifications();
    let conns = scope.active_ble_connections();
    let active_timers: Vec<tokio::task::JoinHandle<()>> =
        timers.lock().unwrap().drain().map(|(_, jh)| jh).collect();
    for jh in active_timers {
        jh.abort();
    }
    scope.dispose();
    for sub_id in subs {
        let _ = backend.ble_unsubscribe_notify(plugin_id, &sub_id).await;
    }
    for conn_id in conns {
        let _ = backend.ble_close(plugin_id, &conn_id).await;
    }
    backend.file_close_all_for_plugin(plugin_id).await;
    backend.hardware_release_all_for_plugin(plugin_id).await;
    backend.net_close_all_for_plugin(plugin_id).await;
    backend.hid_close_all_for_plugin(plugin_id).await;
    backend.serial_close_all_for_plugin(plugin_id).await;
    backend.service_seam().unregister_plugin(plugin_id);
    if let Some(delta) = registry.remove_plugin(plugin_id) {
        delta_sink(delta);
    }
}

fn record_fault_and_notify(
    plugin_id: &str,
    status: &Arc<Mutex<PluginRuntimeStatus>>,
    logs: &LogRing,
    fault_sink: &FaultSink,
    code: PluginV3ErrorCode,
    reason: String,
) {
    let fault = PluginRuntimeStatus::Faulted {
        code,
        reason: reason.clone(),
        at_ms: now_ms(),
    };
    *status.lock().unwrap() = fault.clone();
    logs.push("error", &format!("Plugin faulted ({code:?}): {reason}"), None);
    fault_sink(plugin_id.to_owned(), fault);
}

fn rpc_call_id(req: &RpcRequest) -> u64 {
    match req {
        RpcRequest::BleScan { call_id, .. }
        | RpcRequest::BleConnect { call_id, .. }
        | RpcRequest::BleRead { call_id, .. }
        | RpcRequest::BleWrite { call_id, .. }
        | RpcRequest::BleSubscribeNotify { call_id, .. }
        | RpcRequest::BleUnsubscribeNotify { call_id, .. }
        | RpcRequest::BleClose { call_id, .. }
        | RpcRequest::TelemetryRead { call_id, .. }
        | RpcRequest::TelemetryHostInfo { call_id, .. }
        | RpcRequest::StorageGet { call_id, .. }
        | RpcRequest::StorageSet { call_id, .. }
        | RpcRequest::StorageDelete { call_id, .. }
        | RpcRequest::StorageGetSecret { call_id, .. }
        | RpcRequest::StorageSetSecret { call_id, .. }
        | RpcRequest::StorageDeleteSecret { call_id, .. }
        | RpcRequest::FileReadChunk { call_id, .. }
        | RpcRequest::FileClose { call_id, .. }
        | RpcRequest::DisplayGetRefreshRates { call_id }
        | RpcRequest::DisplaySetRefreshRate { call_id, .. }
        | RpcRequest::DisplayListMonitors { call_id }
        | RpcRequest::DisplayGetBrightness { call_id, .. }
        | RpcRequest::DisplaySetBrightness { call_id, .. }
        | RpcRequest::DisplayGetInputSource { call_id, .. }
        | RpcRequest::DisplaySetInputSource { call_id, .. }
        | RpcRequest::HardwareStatus { call_id }
        | RpcRequest::HardwareListGpus { call_id }
        | RpcRequest::HardwareAcquireLease { call_id, .. }
        | RpcRequest::HardwareHeartbeatLease { call_id, .. }
        | RpcRequest::HardwareReleaseLease { call_id, .. }
        | RpcRequest::HardwareSetGpuPower { call_id, .. }
        | RpcRequest::HardwareSetGpuTempLimit { call_id, .. }
        | RpcRequest::HardwareSetGpuFan { call_id, .. }
        | RpcRequest::HardwareSetMotherboardPwm { call_id, .. }
        | RpcRequest::HardwareWmiWrite { call_id, .. }
        | RpcRequest::ServiceCall { call_id, .. }
        | RpcRequest::NetFetch { call_id, .. }
        | RpcRequest::NetConnectTcp { call_id, .. }
        | RpcRequest::NetSendTcp { call_id, .. }
        | RpcRequest::NetUpgradeAead { call_id, .. }
        | RpcRequest::NetCloseTcp { call_id, .. }
        | RpcRequest::NetMdnsBrowse { call_id, .. }
        | RpcRequest::NetMqttConnect { call_id, .. }
        | RpcRequest::NetMqttSubscribe { call_id, .. }
        | RpcRequest::NetMqttPublish { call_id, .. }
        | RpcRequest::NetMqttClose { call_id, .. }
        | RpcRequest::CryptoOp { call_id, .. }
        | RpcRequest::HidEnumerate { call_id }
        | RpcRequest::HidOpen { call_id, .. }
        | RpcRequest::HidRead { call_id, .. }
        | RpcRequest::HidWrite { call_id, .. }
        | RpcRequest::HidGetFeatureReport { call_id, .. }
        | RpcRequest::HidSendFeatureReport { call_id, .. }
        | RpcRequest::HidClose { call_id, .. }
        | RpcRequest::SerialEnumerate { call_id }
        | RpcRequest::SerialOpen { call_id, .. }
        | RpcRequest::SerialRead { call_id, .. }
        | RpcRequest::SerialWrite { call_id, .. }
        | RpcRequest::SerialClose { call_id, .. }
        | RpcRequest::NotifySend { call_id, .. }
        | RpcRequest::MijiaReadProperties { call_id, .. }
        | RpcRequest::MijiaSetProperty { call_id, .. }
        | RpcRequest::MijiaRunScene { call_id, .. } => *call_id,
        RpcRequest::ScheduleTimer { .. } | RpcRequest::CancelTimer { .. } => 0,
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_rpc(
    plugin_id: &str,
    req: RpcRequest,
    backend: &Arc<dyn PluginBackend>,
    scope: &EffectScope,
    event_queue: &BoundedEventQueue,
    net_perms: &NetPermissions,
    hid_filters: &Option<Vec<HidDeviceFilter>>,
    serial_filters: &Option<Vec<UsbVidPidFilter>>,
    allowed_ble_name_prefixes: &Option<Vec<String>>,
) -> RpcReplyPayload {
    match req {
        RpcRequest::BleScan {
            include_unpaired, ..
        } => match backend.ble_scan(plugin_id, include_unpaired).await {
            Ok(list) => {
                let filtered: Vec<_> = list
                    .into_iter()
                    .filter(|d| is_ble_name_permitted(allowed_ble_name_prefixes, &d.name))
                    .collect();
                RpcReplyPayload::Json(serde_json::to_value(filtered).unwrap_or(Value::Null))
            }
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::BleConnect { device_id, .. } => {
            if allowed_ble_name_prefixes.is_some() {
                match backend.ble_scan(plugin_id, true).await {
                    Ok(devs) => {
                        let allowed = devs
                            .iter()
                            .find(|d| d.id == device_id)
                            .is_some_and(|d| {
                                is_ble_name_permitted(allowed_ble_name_prefixes, &d.name)
                            });
                        if !allowed {
                            return RpcReplyPayload::Error(BackendError::new(
                                "PERMISSION_DENIED",
                                "目标蓝牙设备名称不在插件 manifest.permissions.ble.namePrefixes 白名单范围内。",
                            ));
                        }
                    }
                    Err(e) => return RpcReplyPayload::Error(e),
                }
            }
            match backend.ble_connect(plugin_id, &device_id).await {
                Ok(conn_id) => {
                    if !scope.register_ble_connection(conn_id.clone()) {
                        let _ = backend.ble_close(plugin_id, &conn_id).await;
                        return RpcReplyPayload::Error(BackendError::new(
                            "CIRCUIT_OPEN",
                            "插件作用域已释放。",
                        ));
                    }
                    RpcReplyPayload::Json(Value::String(conn_id))
                }
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::BleRead {
            conn_id,
            service_uuid,
            characteristic_uuid,
            ..
        } => match backend
            .ble_read(plugin_id, &conn_id, &service_uuid, &characteristic_uuid)
            .await
        {
            Ok(bytes) => RpcReplyPayload::Bytes(bytes),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::BleWrite {
            conn_id,
            service_uuid,
            characteristic_uuid,
            data,
            without_response,
            ..
        } => match backend
            .ble_write(
                plugin_id,
                &conn_id,
                &service_uuid,
                &characteristic_uuid,
                data,
                without_response,
            )
            .await
        {
            Ok(()) => RpcReplyPayload::Json(Value::Null),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::BleSubscribeNotify {
            conn_id,
            service_uuid,
            characteristic_uuid,
            ..
        } => {
            let eq = event_queue.clone();
            let sub_id_slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let pending_early: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
            let slot_cb = sub_id_slot.clone();
            let early_cb = pending_early.clone();
            let cb = Arc::new(move |bytes: Vec<u8>| {
                if let Some(sub_id) = slot_cb.lock().unwrap().clone() {
                    eq.push(InboundEvent::BleNotify {
                        sub_id,
                        data: bytes,
                    });
                } else {
                    early_cb.lock().unwrap().push(bytes);
                }
            });
            match backend
                .ble_subscribe_notify(plugin_id, &conn_id, &service_uuid, &characteristic_uuid, cb)
                .await
            {
                Ok(sub_id) => {
                    if !scope.register_ble_notification(sub_id.clone()) {
                        let _ = backend.ble_unsubscribe_notify(plugin_id, &sub_id).await;
                        return RpcReplyPayload::Error(BackendError::new(
                            "CIRCUIT_OPEN",
                            "插件作用域已释放。",
                        ));
                    }
                    *sub_id_slot.lock().unwrap() = Some(sub_id.clone());
                    let buffered: Vec<Vec<u8>> =
                        std::mem::take(&mut *pending_early.lock().unwrap());
                    for bytes in buffered {
                        event_queue.push(InboundEvent::BleNotify {
                            sub_id: sub_id.clone(),
                            data: bytes,
                        });
                    }
                    RpcReplyPayload::Json(Value::String(sub_id))
                }
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::BleUnsubscribeNotify { sub_id, .. } => {
            scope.unregister_ble_notification(&sub_id);
            match backend.ble_unsubscribe_notify(plugin_id, &sub_id).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::BleClose { conn_id, .. } => {
            scope.unregister_ble_connection(&conn_id);
            match backend.ble_close(plugin_id, &conn_id).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::TelemetryRead { metrics, .. } => {
            match backend.telemetry_read(plugin_id, metrics).await {
                Ok(map) => RpcReplyPayload::Json(serde_json::to_value(map).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::TelemetryHostInfo { key, .. } => {
            match backend.telemetry_host_info(plugin_id, key).await {
                Ok(val) => RpcReplyPayload::Json(val.map(Value::String).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::StorageGet { key, .. } => match backend.storage_get(plugin_id, &key).await {
            Ok(val) => RpcReplyPayload::Json(val.unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::StorageSet { key, value, .. } => {
            match backend.storage_set(plugin_id, &key, value).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::StorageDelete { key, .. } => {
            match backend.storage_delete(plugin_id, &key).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::StorageGetSecret { key, .. } => {
            match backend.storage_get_secret(plugin_id, &key).await {
                Ok(val) => RpcReplyPayload::Json(val.map(Value::String).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::StorageSetSecret { key, value, .. } => {
            match backend.storage_set_secret(plugin_id, &key, value).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::StorageDeleteSecret { key, .. } => {
            match backend.storage_delete_secret(plugin_id, &key).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::FileReadChunk {
            handle_id,
            offset,
            length,
            ..
        } => match backend
            .file_read_chunk(plugin_id, &handle_id, offset, length)
            .await
        {
            Ok(bytes) => RpcReplyPayload::Bytes(bytes),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::FileClose { handle_id, .. } => {
            match backend.file_close(plugin_id, &handle_id).await {
                Ok(()) => {
                    scope.unregister_file_handle(&handle_id);
                    RpcReplyPayload::Json(Value::Null)
                }
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::DisplayGetRefreshRates { .. } => {
            match backend.display_get_refresh_rates(plugin_id).await {
                Ok(snap) => RpcReplyPayload::Json(serde_json::to_value(snap).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::DisplaySetRefreshRate { hz, .. } => {
            match backend.display_set_refresh_rate(plugin_id, hz).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::DisplayListMonitors { .. } => {
            match backend.display_list_monitors(plugin_id).await {
                Ok(list) => RpcReplyPayload::Json(serde_json::to_value(list).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::DisplayGetBrightness { monitor_id, .. } => {
            match backend.display_get_brightness(plugin_id, &monitor_id).await {
                Ok(info) => RpcReplyPayload::Json(serde_json::to_value(info).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::DisplaySetBrightness {
            monitor_id, value, ..
        } => match backend
            .display_set_brightness(plugin_id, &monitor_id, value)
            .await
        {
            Ok(()) => RpcReplyPayload::Json(Value::Null),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::DisplayGetInputSource { monitor_id, .. } => {
            match backend.display_get_input_source(plugin_id, &monitor_id).await {
                Ok(info) => RpcReplyPayload::Json(serde_json::to_value(info).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::DisplaySetInputSource {
            monitor_id, code, ..
        } => match backend
            .display_set_input_source(plugin_id, &monitor_id, code)
            .await
        {
            Ok(()) => RpcReplyPayload::Json(Value::Null),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HardwareStatus { .. } => match backend.hardware_status(plugin_id).await {
            Ok(st) => RpcReplyPayload::Json(serde_json::to_value(st).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HardwareListGpus { .. } => match backend.hardware_list_gpus(plugin_id).await {
            Ok(gpus) => RpcReplyPayload::Json(serde_json::to_value(gpus).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HardwareAcquireLease {
            bus, physical_id, ..
        } => match backend
            .hardware_acquire_lease(plugin_id, &bus, &physical_id)
            .await
        {
            Ok(receipt) => {
                if !scope.register_hardware_lease(receipt.lease_id.clone()) {
                    let _ = backend
                        .hardware_release_lease(plugin_id, &receipt.lease_id)
                        .await;
                    return RpcReplyPayload::Error(BackendError::new(
                        "CIRCUIT_OPEN",
                        "插件作用域已释放。",
                    ));
                }
                RpcReplyPayload::Json(serde_json::to_value(receipt).unwrap_or(Value::Null))
            }
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HardwareHeartbeatLease { lease_id, .. } => {
            match backend.hardware_heartbeat_lease(plugin_id, &lease_id).await {
                Ok(epoch) => RpcReplyPayload::Json(json!({ "ok": true, "powerEpoch": epoch })),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::HardwareReleaseLease { lease_id, .. } => {
            scope.unregister_hardware_lease(&lease_id);
            match backend.hardware_release_lease(plugin_id, &lease_id).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::HardwareSetGpuPower {
            lease_id, watts, ..
        } => match backend
            .hardware_set_gpu_power(plugin_id, &lease_id, watts)
            .await
        {
            Ok(out) => RpcReplyPayload::Json(serde_json::to_value(out).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HardwareSetGpuTempLimit {
            lease_id, celsius, ..
        } => match backend
            .hardware_set_gpu_temp_limit(plugin_id, &lease_id, celsius)
            .await
        {
            Ok(out) => RpcReplyPayload::Json(serde_json::to_value(out).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HardwareSetGpuFan {
            lease_id,
            fan,
            mode,
            percent,
            ..
        } => match backend
            .hardware_set_gpu_fan(plugin_id, &lease_id, fan, &mode, percent)
            .await
        {
            Ok(out) => RpcReplyPayload::Json(serde_json::to_value(out).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HardwareSetMotherboardPwm {
            lease_id,
            chip_id,
            channel,
            percent,
            ..
        } => match backend
            .hardware_set_motherboard_pwm(plugin_id, &lease_id, &chip_id, channel, percent)
            .await
        {
            Ok(out) => RpcReplyPayload::Json(serde_json::to_value(out).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HardwareWmiWrite {
            lease_id,
            namespace,
            channel,
            value,
            ..
        } => match backend
            .hardware_wmi_write(plugin_id, &lease_id, &namespace, &channel, value)
            .await
        {
            Ok(out) => RpcReplyPayload::Json(serde_json::to_value(out).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::ServiceCall {
            handle_id,
            method,
            params,
            timeout_ms,
            call_stack,
            causal,
            ..
        } => match backend
            .service_seam()
            .call(
                plugin_id,
                &handle_id,
                &method,
                params,
                timeout_ms,
                call_stack,
                causal,
            )
            .await
        {
            Ok(val) => RpcReplyPayload::Json(val),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::NetFetch { req, .. } => {
            match backend.net_fetch(plugin_id, net_perms, req).await {
                Ok(resp) => RpcReplyPayload::Json(json!({
                    "status": resp.status,
                    "headers": resp.headers,
                    "body": resp.body,
                })),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::NetConnectTcp {
            host,
            port,
            timeout_ms,
            ..
        } => {
            let eq = event_queue.clone();
            let sock_slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let sock_slot_cb = sock_slot.clone();
            let cb = Arc::new(move |data: Vec<u8>| {
                if let Some(id) = sock_slot_cb.lock().unwrap().clone() {
                    eq.push(InboundEvent::NetTcpData {
                        socket_id: id,
                        data,
                    });
                }
            });
            match backend
                .net_connect_tcp(plugin_id, net_perms, &host, port, timeout_ms, cb)
                .await
            {
                Ok(socket_id) => {
                    *sock_slot.lock().unwrap() = Some(socket_id.clone());
                    if !scope.register_net_handle(socket_id.clone()) {
                        let _ = backend.net_close_tcp(plugin_id, &socket_id).await;
                        return RpcReplyPayload::Error(BackendError::new(
                            "CIRCUIT_OPEN",
                            "插件作用域已释放。",
                        ));
                    }
                    RpcReplyPayload::Json(Value::String(socket_id))
                }
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::NetSendTcp {
            socket_id, data, ..
        } => match backend.net_send_tcp(plugin_id, &socket_id, data).await {
            Ok(()) => RpcReplyPayload::Json(Value::Null),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::NetUpgradeAead {
            socket_id, opts, ..
        } => {
            let eq = event_queue.clone();
            let sid = socket_id.clone();
            let cb = Arc::new(move |data: Vec<u8>| {
                eq.push(InboundEvent::NetAeadFrame {
                    socket_id: sid.clone(),
                    data,
                });
            });
            match backend
                .net_upgrade_aead(plugin_id, &socket_id, opts, cb)
                .await
            {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::NetCloseTcp { socket_id, .. } => {
            scope.unregister_net_handle(&socket_id);
            match backend.net_close_tcp(plugin_id, &socket_id).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::NetMdnsBrowse {
            service_type,
            timeout_ms,
            ..
        } => match backend
            .net_mdns_browse(plugin_id, net_perms, &service_type, timeout_ms)
            .await
        {
            Ok(list) => RpcReplyPayload::Json(serde_json::to_value(list).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::NetMqttConnect {
            host,
            port,
            client_id,
            username,
            password,
            ..
        } => {
            let eq = event_queue.clone();
            let slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let slot_cb = slot.clone();
            let cb = Arc::new(move |topic: String, payload: Vec<u8>| {
                if let Some(hid) = slot_cb.lock().unwrap().clone() {
                    eq.push(InboundEvent::NetMqttMessage {
                        handle_id: hid,
                        topic,
                        payload,
                    });
                }
            });
            match backend
                .net_mqtt_connect(
                    plugin_id,
                    net_perms,
                    &host,
                    port,
                    &client_id,
                    username,
                    password,
                    cb,
                )
                .await
            {
                Ok(hid) => {
                    *slot.lock().unwrap() = Some(hid.clone());
                    if !scope.register_net_handle(hid.clone()) {
                        let _ = backend.net_mqtt_close(plugin_id, &hid).await;
                        return RpcReplyPayload::Error(BackendError::new(
                            "CIRCUIT_OPEN",
                            "插件作用域已释放。",
                        ));
                    }
                    RpcReplyPayload::Json(Value::String(hid))
                }
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::NetMqttSubscribe {
            handle_id, topic, ..
        } => match backend.net_mqtt_subscribe(plugin_id, &handle_id, &topic).await {
            Ok(()) => RpcReplyPayload::Json(Value::Null),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::NetMqttPublish {
            handle_id,
            topic,
            payload,
            retain,
            ..
        } => match backend
            .net_mqtt_publish(plugin_id, &handle_id, &topic, payload, retain)
            .await
        {
            Ok(()) => RpcReplyPayload::Json(Value::Null),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::NetMqttClose { handle_id, .. } => {
            scope.unregister_net_handle(&handle_id);
            match backend.net_mqtt_close(plugin_id, &handle_id).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::CryptoOp { op, params, .. } => {
            execute_crypto_op(plugin_id, &op, params, backend.srp_store())
        }
        RpcRequest::HidEnumerate { .. } => {
            match backend.hid_enumerate(plugin_id, hid_filters.clone()).await {
                Ok(list) => RpcReplyPayload::Json(serde_json::to_value(list).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::HidOpen { path, writable, .. } => {
            match backend
                .hid_open(plugin_id, &path, writable, hid_filters.clone())
                .await
            {
                Ok(hid) => {
                    if !scope.register_hid_handle(hid.clone()) {
                        let _ = backend.hid_close(plugin_id, &hid).await;
                        return RpcReplyPayload::Error(BackendError::new(
                            "CIRCUIT_OPEN",
                            "插件作用域已释放。",
                        ));
                    }
                    RpcReplyPayload::Json(Value::String(hid))
                }
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::HidRead {
            handle_id,
            timeout_ms,
            ..
        } => match backend.hid_read(plugin_id, &handle_id, timeout_ms).await {
            Ok(bytes) => RpcReplyPayload::Bytes(bytes),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HidWrite {
            handle_id, report, ..
        } => match backend.hid_write(plugin_id, &handle_id, report).await {
            Ok(()) => RpcReplyPayload::Json(Value::Null),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HidGetFeatureReport {
            handle_id,
            report_id,
            length,
            ..
        } => match backend
            .hid_get_feature_report(plugin_id, &handle_id, report_id, length)
            .await
        {
            Ok(bytes) => RpcReplyPayload::Bytes(bytes),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HidSendFeatureReport {
            handle_id, report, ..
        } => match backend
            .hid_send_feature_report(plugin_id, &handle_id, report)
            .await
        {
            Ok(()) => RpcReplyPayload::Json(Value::Null),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::HidClose { handle_id, .. } => {
            scope.unregister_hid_handle(&handle_id);
            match backend.hid_close(plugin_id, &handle_id).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::SerialEnumerate { .. } => {
            match backend
                .serial_enumerate(plugin_id, serial_filters.clone())
                .await
            {
                Ok(list) => RpcReplyPayload::Json(serde_json::to_value(list).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::SerialOpen {
            port_id, baud_rate, ..
        } => match backend
            .serial_open(plugin_id, &port_id, baud_rate, serial_filters.clone())
            .await
        {
            Ok(hid) => {
                if !scope.register_serial_handle(hid.clone()) {
                    let _ = backend.serial_close(plugin_id, &hid).await;
                    return RpcReplyPayload::Error(BackendError::new(
                        "CIRCUIT_OPEN",
                        "插件作用域已释放。",
                    ));
                }
                RpcReplyPayload::Json(Value::String(hid))
            }
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::SerialRead {
            handle_id,
            length,
            timeout_ms,
            ..
        } => match backend
            .serial_read(plugin_id, &handle_id, length, timeout_ms)
            .await
        {
            Ok(bytes) => RpcReplyPayload::Bytes(bytes),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::SerialWrite {
            handle_id, data, ..
        } => match backend.serial_write(plugin_id, &handle_id, data).await {
            Ok(()) => RpcReplyPayload::Json(Value::Null),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::SerialClose { handle_id, .. } => {
            scope.unregister_serial_handle(&handle_id);
            match backend.serial_close(plugin_id, &handle_id).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::NotifySend { title, body, .. } => {
            match backend.notify_send(plugin_id, title, body).await {
                Ok(()) => RpcReplyPayload::Json(Value::Null),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::MijiaReadProperties {
            home_id, requests, ..
        } => match backend
            .mijia_read_properties(plugin_id, &home_id, requests)
            .await
        {
            Ok(rows) => RpcReplyPayload::Json(serde_json::to_value(rows).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        RpcRequest::MijiaSetProperty {
            home_id,
            did,
            siid,
            piid,
            value,
            causal,
            ..
        } => {
            let causal = backend.service_seam().enforce_monotonic_causal(plugin_id, causal);
            match backend
                .mijia_set_property(plugin_id, &home_id, &did, siid, piid, value, causal)
                .await
            {
                Ok(out) => RpcReplyPayload::Json(serde_json::to_value(out).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::MijiaRunScene {
            home_id,
            scene_id,
            causal,
            ..
        } => {
            let causal = backend.service_seam().enforce_monotonic_causal(plugin_id, causal);
            match backend
                .mijia_run_scene(plugin_id, &home_id, &scene_id, causal)
                .await
            {
                Ok(out) => RpcReplyPayload::Json(serde_json::to_value(out).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        RpcRequest::ScheduleTimer { .. } | RpcRequest::CancelTimer { .. } => {
            RpcReplyPayload::Json(Value::Null)
        }
    }
}

/// Runs one synchronous JS turn + bounded microtask pump (<= 1,000 jobs) under a 500ms InterruptHandler budget.
fn run_turn<F>(
    qjs_ctx: &Context,
    started_epoch: &Instant,
    turn_deadline_ms: &Arc<AtomicU64>,
    turn_interrupted: &Arc<AtomicBool>,
    breaker: &Arc<Mutex<CircuitBreaker>>,
    f: F,
) -> Result<(), String>
where
    F: for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<()>,
{
    turn_interrupted.store(false, Ordering::Relaxed);
    let now_elapsed = started_epoch.elapsed().as_millis() as u64;
    turn_deadline_ms.store(now_elapsed.saturating_add(JS_TURN_TIMEOUT_MS), Ordering::Relaxed);

    let rt_ptr = qjs_ctx.get_runtime_ptr();
    let mut hit_microtask_cap = false;
    let result = qjs_ctx.with(|ctx| {
        if let Err(err) = f(&ctx) {
            return Err(format_qjs_error(&ctx, err));
        }
        // Layer 2: pump at most 1,000 pending Promise microtask jobs per turn.
        let mut jobs = 0usize;
        loop {
            if jobs >= JS_MAX_MICROTASK_JOBS_PER_PUMP {
                hit_microtask_cap = true;
                breaker.lock().unwrap().record_microtask_storm();
                return Ok(());
            }
            let mut pctx = std::ptr::null_mut();
            let step = unsafe { rquickjs::qjs::JS_ExecutePendingJob(rt_ptr, &mut pctx) };
            if step == 0 {
                break;
            }
            if step < 0 {
                let msg = format_qjs_error(&ctx, QjsError::Exception);
                return Err(msg);
            }
            jobs += 1;
        }
        Ok(())
    });

    turn_deadline_ms.store(0, Ordering::Relaxed);
    let was_interrupted = turn_interrupted.swap(false, Ordering::Relaxed);

    match result {
        Ok(()) => {
            if !was_interrupted && !hit_microtask_cap {
                breaker.lock().unwrap().record_turn_ok();
            }
            Ok(())
        }
        Err(msg) => {
            let code = if was_interrupted || msg.contains("interrupted") {
                PluginV3ErrorCode::RuntimeInterrupted
            } else if msg.contains("out of memory") {
                PluginV3ErrorCode::OutOfMemory
            } else {
                PluginV3ErrorCode::RuntimeInterrupted
            };
            breaker.lock().unwrap().record_fault(code, msg.clone());
            Err(msg)
        }
    }
}

fn deliver_rpc_reply<'js>(ctx: &Ctx<'js>, reply: RpcReply) -> rquickjs::Result<()> {
    let resolver: Function = ctx.globals().get("__mijiaResolveRpc")?;
    match reply.payload {
        RpcReplyPayload::Json(val) => {
            let json_str = serde_json::to_string(&val).unwrap_or_else(|_| "null".into());
            resolver.call::<_, ()>((reply.call_id as f64, true, "json", json_str))?;
        }
        RpcReplyPayload::Bytes(bytes) => {
            // Zero-Base64 direct Uint8Array delivery into QuickJS heap!
            let ta = TypedArray::<u8>::new(ctx.clone(), bytes)?;
            resolver.call::<_, ()>((reply.call_id as f64, true, "bytes", ta))?;
        }
        RpcReplyPayload::Error(err) => {
            let err_json = json!({ "code": err.code, "message": err.message }).to_string();
            resolver.call::<_, ()>((reply.call_id as f64, false, "error", err_json))?;
        }
    }
    Ok(())
}

fn deliver_inbound_event<'js>(ctx: &Ctx<'js>, ev: InboundEvent) -> rquickjs::Result<()> {
    match ev {
        InboundEvent::BleNotify { sub_id, data } => {
            let handler: Function = ctx.globals().get("__mijiaDeliverBleNotify")?;
            let ta = TypedArray::<u8>::new(ctx.clone(), data)?;
            handler.call::<_, ()>((sub_id, ta))?;
        }
        InboundEvent::TimerFired { timer_id, interval } => {
            let handler: Function = ctx.globals().get("__mijiaFireTimer")?;
            handler.call::<_, ()>((timer_id as f64, interval))?;
        }
        InboundEvent::ServiceStateChanged {
            handle_id,
            state,
            provider_plugin_id,
        } => {
            let handler: Function = ctx.globals().get("__mijiaDeliverServiceState")?;
            let state_str = match state {
                ServiceHandleState::Available => "available",
                ServiceHandleState::Suspended => "suspended",
            };
            handler.call::<_, ()>((handle_id, state_str, provider_plugin_id))?;
        }
        InboundEvent::NetTcpData { socket_id, data } => {
            let handler: Function = ctx.globals().get("__mijiaDeliverTcpData")?;
            let ta = TypedArray::<u8>::new(ctx.clone(), data)?;
            handler.call::<_, ()>((socket_id, ta))?;
        }
        InboundEvent::NetAeadFrame { socket_id, data } => {
            let handler: Function = ctx.globals().get("__mijiaDeliverAeadFrame")?;
            let ta = TypedArray::<u8>::new(ctx.clone(), data)?;
            handler.call::<_, ()>((socket_id, ta))?;
        }
        InboundEvent::NetMqttMessage {
            handle_id,
            topic,
            payload,
        } => {
            let handler: Function = ctx.globals().get("__mijiaDeliverMqttMessage")?;
            let ta = TypedArray::<u8>::new(ctx.clone(), payload)?;
            handler.call::<_, ()>((handle_id, topic, ta))?;
        }
    }
    Ok(())
}

fn check_boot_settled(
    qjs_ctx: &Context,
    boot_tx: &mut Option<oneshot::Sender<Result<(), String>>>,
) -> Option<bool> {
    if boot_tx.is_none() {
        return None;
    }
    let settled: Option<String> = qjs_ctx.with(|ctx| {
        ctx.globals()
            .get::<_, Function>("__mijiaTakeBootOutcome")
            .ok()
            .and_then(|f| f.call::<_, Option<String>>(()).ok())
            .flatten()
    });
    if let Some(json_str) = settled {
        let mut ok_flag = false;
        if let Some(tx) = boot_tx.take() {
            let parsed: Value = serde_json::from_str(&json_str).unwrap_or(Value::Null);
            if parsed["ok"].as_bool() == Some(true) {
                ok_flag = true;
                let _ = tx.send(Ok(()));
            } else {
                let _ = tx.send(Err(
                    parsed["error"]
                        .as_str()
                        .unwrap_or("Plugin setup rejected")
                        .to_owned(),
                ));
            }
        }
        return Some(ok_flag);
    }
    None
}

fn drain_settled_js_promises(
    qjs_ctx: &Context,
    boot_tx: &mut Option<oneshot::Sender<Result<(), String>>>,
    pending_actions: &mut HashMap<u64, oneshot::Sender<Result<Value, String>>>,
    pending_service_invokes: &mut HashMap<u64, oneshot::Sender<Result<Value, BackendError>>>,
) -> bool {
    let boot_failed = check_boot_settled(qjs_ctx, boot_tx) == Some(false);
    let results_json: Option<String> = qjs_ctx.with(|ctx| {
        ctx.globals()
            .get::<_, Function>("__mijiaDrainActionOutcomes")
            .ok()
            .and_then(|f| f.call::<_, Option<String>>(()).ok())
            .flatten()
    });
    if let Some(raw) = results_json {
        if let Ok(items) = serde_json::from_str::<Vec<(u64, String)>>(&raw) {
            for (id, encoded) in items {
                let item: Value = serde_json::from_str(&encoded).unwrap_or(Value::Null);
                if let Some(tx) = pending_actions.remove(&id) {
                    if item["ok"].as_bool() == Some(true) {
                        let _ = tx.send(Ok(item["value"].clone()));
                    } else {
                        let _ = tx.send(Err(
                            item["error"]
                                .as_str()
                                .unwrap_or("Plugin action failed")
                                .to_owned(),
                        ));
                    }
                } else if let Some(tx) = pending_service_invokes.remove(&id) {
                    if item["ok"].as_bool() == Some(true) {
                        let _ = tx.send(Ok(item["value"].clone()));
                    } else {
                        let code = item["code"]
                            .as_str()
                            .unwrap_or("SERVICE_ERROR")
                            .to_owned();
                        let msg = item["error"]
                            .as_str()
                            .unwrap_or("Service method failed")
                            .to_owned();
                        let _ = tx.send(Err(BackendError::new(code, msg)));
                    }
                }
            }
        }
    }
    boot_failed
}

#[allow(clippy::too_many_arguments)]
fn install_host_bridge<'js>(
    ctx: &Ctx<'js>,
    plugin_id: &str,
    host_platform: &HostPlatform,
    active_capabilities: &[super::manifest::CapabilityKey],
    allowed_ble_services: &Option<Vec<String>>,
    allowed_service_provides: &[String],
    allowed_service_uses: &[String],
    mijia_flags: (bool, bool, bool),
    hints: &[super::manifest::CapabilityCompatibilityHint],
    backend: &Arc<dyn PluginBackend>,
    scope: &EffectScope,
    logs: &LogRing,
    registry: &Arc<DeviceStateRegistry>,
    delta_sink: &DeltaSink,
    event_queue: &BoundedEventQueue,
    cmd_tx: &mpsc::Sender<WorkerCommand>,
    rpc_tx: &mpsc::Sender<RpcRequest>,
    rate_limiter: &Arc<Mutex<DualRateLimiter>>,
    breaker: &Arc<Mutex<CircuitBreaker>>,
) -> rquickjs::Result<()> {
    let globals = ctx.globals();

    let meta_json = json!({
        "pluginId": plugin_id,
        "platform": host_platform,
        "capabilities": active_capabilities,
        "hints": hints,
    })
    .to_string();
    globals.set("__mijiaHostMetaJson", meta_json)?;

    // Log bridge (<= 4 KiB per line)
    {
        let logs = logs.clone();
        let f = Function::new(
            ctx.clone(),
            move |level: String, message: String, fields_json: Option<String>| {
                let fields = fields_json.and_then(|s| serde_json::from_str::<Value>(&s).ok());
                logs.push(&level, &message, fields);
            },
        )?;
        globals.set("__hostLog", f)?;
    }

    // Synchronous device single-source-of-truth bindings (`ctx.devices`)
    {
        let pid = plugin_id.to_owned();
        let reg = registry.clone();
        let sink = delta_sink.clone();
        let sc = scope.clone();
        let rl = rate_limiter.clone();
        let br = breaker.clone();
        let f = Function::new(ctx.clone(), move |desc_json: String| -> String {
            if let Err(code) = check_control_rate(&rl, &br) {
                return err_json(code, "控制面调用触发限流。");
            }
            let desc: DeviceCapabilityDescriptor = match serde_json::from_str(&desc_json) {
                Ok(d) => d,
                Err(e) => return err_json(PluginV3ErrorCode::InvalidParams, &e.to_string()),
            };
            let dev_id = desc.device_id.clone();
            match reg.register_device(&pid, desc) {
                Ok(delta) => {
                    sc.register_device(dev_id);
                    if let Some(d) = delta {
                        sink(d);
                    }
                    json!({ "ok": true }).to_string()
                }
                Err(code) => err_json(code, "设备能力描述校验失败。"),
            }
        })?;
        globals.set("__hostDeviceRegister", f)?;
    }
    {
        let pid = plugin_id.to_owned();
        let reg = registry.clone();
        let sink = delta_sink.clone();
        let rl = rate_limiter.clone();
        let br = breaker.clone();
        let f = Function::new(
            ctx.clone(),
            move |device_id: String, payload_json: String| -> String {
                if let Err(code) = check_control_rate(&rl, &br) {
                    return err_json(code, "控制面调用触发限流。");
                }
                let payload: PublishStatePayload = match serde_json::from_str(&payload_json) {
                    Ok(p) => p,
                    Err(e) => return err_json(PluginV3ErrorCode::InvalidParams, &e.to_string()),
                };
                match reg.publish_state(&pid, &device_id, payload) {
                    Ok(delta) => {
                        if let Some(d) = delta {
                            sink(d);
                        }
                        json!({ "ok": true }).to_string()
                    }
                    Err(code) => err_json(code, "状态发布未通过属性 Schema 校验。"),
                }
            },
        )?;
        globals.set("__hostDevicePublishState", f)?;
    }
    {
        let pid = plugin_id.to_owned();
        let reg = registry.clone();
        let sink = delta_sink.clone();
        let sc = scope.clone();
        let f = Function::new(ctx.clone(), move |device_id: String| {
            sc.unregister_device(&device_id);
            if let Some(d) = reg.remove_device(&pid, &device_id) {
                sink(d);
            }
        })?;
        globals.set("__hostDeviceRemove", f)?;
    }

    // Scope-bound timers (`setTimeout`/`setInterval`/`ctx.scheduler`)
    // Governed by control token bucket AND per-plugin active timer cap (`MAX_TIMERS_PER_PLUGIN`).
    {
        let tx = rpc_tx.clone();
        let sc = scope.clone();
        let rl = rate_limiter.clone();
        let br = breaker.clone();
        let f = Function::new(
            ctx.clone(),
            move |timer_id: f64, delay_ms: f64, interval: bool| -> String {
                if let Err(code) = check_timer_rate(&rl, &br) {
                    return err_json(code, "定时器创建触发限流。");
                }
                let tid = timer_id.max(0.0) as u64;
                let ms = delay_ms.max(0.0) as u64;
                if !sc.register_timer(tid) {
                    return err_json(
                        PluginV3ErrorCode::TooManyInflight,
                        "单插件活跃定时器数量超过上限（64）。",
                    );
                }
                if tx
                    .try_send(RpcRequest::ScheduleTimer {
                        timer_id: tid,
                        delay_ms: ms,
                        interval,
                    })
                    .is_err()
                {
                    sc.unregister_timer(tid);
                    return err_json(PluginV3ErrorCode::TooManyInflight, "出站宿主调用队列已满。");
                }
                json!({ "ok": true }).to_string()
            },
        )?;
        globals.set("__hostScheduleTimer", f)?;
    }
    {
        let tx = rpc_tx.clone();
        let sc = scope.clone();
        let f = Function::new(ctx.clone(), move |timer_id: f64| {
            let tid = timer_id.max(0.0) as u64;
            sc.unregister_timer(tid);
            let _ = tx.try_send(RpcRequest::CancelTimer { timer_id: tid });
        })?;
        globals.set("__hostCancelTimer", f)?;
    }

    // Control-plane JSON async RPC submission (`ble.scan/connect/subscribe/close`, `telemetry`, `storage`)
    {
        let tx = rpc_tx.clone();
        let rl = rate_limiter.clone();
        let br = breaker.clone();
        let caps: Vec<super::manifest::CapabilityKey> = active_capabilities.to_vec();
        let ble_allow = allowed_ble_services.clone();
        let f = Function::new(
            ctx.clone(),
            move |call_id: f64, method: String, params_json: String| -> String {
                let is_binary_io = matches!(
                    method.as_str(),
                    "hid.read"
                        | "hid.write"
                        | "hid.getFeatureReport"
                        | "hid.sendFeatureReport"
                        | "serial.read"
                        | "serial.write"
                        | "net.sendTcp"
                        | "ble.read"
                );
                let rate_check = if is_binary_io {
                    check_binary_rate(&rl, &br)
                } else {
                    check_control_rate(&rl, &br)
                };
                if let Err(code) = rate_check {
                    return err_json(
                        code,
                        if is_binary_io {
                            "数据面 I/O 调用触发限流。"
                        } else {
                            "控制面调用触发限流。"
                        },
                    );
                }
                let id = call_id.max(0.0) as u64;
                let params: Value = serde_json::from_str(&params_json).unwrap_or(Value::Null);
                let req = match build_json_rpc(id, &method, params, &caps, &ble_allow, mijia_flags) {
                    Ok(r) => r,
                    Err((code, msg)) => return err_json(code, msg),
                };
                if tx.try_send(req).is_err() {
                    return err_json(PluginV3ErrorCode::TooManyInflight, "出站宿主调用队列已满。");
                }
                json!({ "ok": true }).to_string()
            },
        )?;
        globals.set("__hostRpcCall", f)?;
    }

    // Data-plane zero-Base64 binary BLE write (`TypedArray<u8>` direct copy!)
    {
        let tx = rpc_tx.clone();
        let rl = rate_limiter.clone();
        let br = breaker.clone();
        let has_ble = active_capabilities.contains(&super::manifest::CapabilityKey::Ble);
        let ble_allow = allowed_ble_services.clone();
        let f = Function::new(
            ctx.clone(),
            move |call_id: f64,
                  conn_id: String,
                  service_uuid: String,
                  char_uuid: String,
                  data_val: JsValue<'_>,
                  without_response: bool|
                  -> String {
                if !has_ble {
                    return err_json(PluginV3ErrorCode::PermissionDenied, "插件未声明或当前平台不支持 ble 权限。");
                }
                if !is_ble_service_permitted(&ble_allow, &service_uuid) {
                    return err_json(
                        PluginV3ErrorCode::PermissionDenied,
                        "目标 BLE Service UUID 不在插件 manifest 声明的白名单范围内。",
                    );
                }
                if let Err(code) = check_binary_rate(&rl, &br) {
                    return err_json(code, "二进制写入触发限流。");
                }
                let Ok(ta) = TypedArray::<u8>::from_value(data_val) else {
                    return err_json(PluginV3ErrorCode::InvalidParams, "BLE 写入数据必须为 Uint8Array。");
                };
                let bytes = match unsafe { ta.as_bytes() } {
                    Some(slice) => slice.to_vec(),
                    None => return err_json(PluginV3ErrorCode::InvalidParams, "Uint8Array 缓冲区已分离。"),
                };
                let req = RpcRequest::BleWrite {
                    call_id: call_id.max(0.0) as u64,
                    conn_id,
                    service_uuid,
                    characteristic_uuid: char_uuid,
                    data: bytes,
                    without_response,
                };
                if tx.try_send(req).is_err() {
                    return err_json(PluginV3ErrorCode::TooManyInflight, "出站宿主调用队列已满。");
                }
                json!({ "ok": true }).to_string()
            },
        )?;
        globals.set("__hostBleWrite", f)?;
    }

    // Data-plane zero-Base64 scoped file chunk reader (governed by `permissions.files`,
    // binary token bucket, and in-flight cap)
    {
        let tx = rpc_tx.clone();
        let rl = rate_limiter.clone();
        let br = breaker.clone();
        let has_files = active_capabilities.contains(&super::manifest::CapabilityKey::Files);
        let f = Function::new(
            ctx.clone(),
            move |call_id: f64, handle_id: String, offset: f64, length: f64| -> String {
                if !has_files {
                    return err_json(
                        PluginV3ErrorCode::PermissionDenied,
                        "插件未声明 files 权限，禁止读取作用域文件句柄。",
                    );
                }
                if let Err(code) = check_binary_rate(&rl, &br) {
                    return err_json(code, "文件分块读取触发限流。");
                }
                if !offset.is_finite() || offset < 0.0 || !length.is_finite() || length < 0.0 {
                    return err_json(PluginV3ErrorCode::InvalidParams, "文件偏移或读取长度无效。");
                }
                let req = RpcRequest::FileReadChunk {
                    call_id: call_id.max(0.0) as u64,
                    handle_id,
                    offset: offset as u64,
                    length: length as usize,
                };
                if tx.try_send(req).is_err() {
                    return err_json(PluginV3ErrorCode::TooManyInflight, "出站宿主调用队列已满。");
                }
                json!({ "ok": true }).to_string()
            },
        )?;
        globals.set("__hostFileReadChunk", f)?;
    }

    // Monotonic high-resolution timer for `performance.now()`
    {
        let start = Instant::now();
        let f = Function::new(ctx.clone(), move || -> f64 {
            start.elapsed().as_secs_f64() * 1000.0
        })?;
        globals.set("__hostPerfNow", f)?;
    }

    // Cross-Plugin Service Seam (`ctx.services`, Section 2.1 & ADR-07)
    {
        let pid = plugin_id.to_owned();
        let seam = backend.service_seam().clone();
        let sc = scope.clone();
        let allowed = allowed_service_provides.to_vec();
        let has_cap = active_capabilities.contains(&super::manifest::CapabilityKey::Services);
        let cmd_tx_provide = cmd_tx.clone();
        let f = Function::new(
            ctx.clone(),
            move |name: String, version: String, methods_json: String| -> String {
                if !has_cap || !allowed.iter().any(|s| s == &name) {
                    return err_json(
                        PluginV3ErrorCode::PermissionDenied,
                        "插件未在 manifest.permissions.services.provide 中声明该服务。",
                    );
                }
                let methods: Vec<String> = serde_json::from_str(&methods_json).unwrap_or_default();
                let tx_invoker = cmd_tx_provide.clone();
                let invoker = Arc::new(move |req: ServiceInvokeRequest| {
                    let tx = tx_invoker.clone();
                    Box::pin(async move {
                        let (rtx, rrx) = oneshot::channel();
                        if tx
                            .send(WorkerCommand::ServiceInvoke {
                                request: req,
                                reply: rtx,
                            })
                            .await
                            .is_err()
                        {
                            return Err(BackendError::new(
                                "SERVICE_SUSPENDED",
                                "服务提供方运行线程已退出。",
                            ));
                        }
                        rrx.await.map_err(|_| {
                            BackendError::new("SERVICE_SUSPENDED", "服务提供方未返回响应。")
                        })?
                    }) as super::backend::BoxFuture<'static, Result<Value, BackendError>>
                });
                match seam.provide(&pid, &name, &version, methods, invoker) {
                    Ok(()) => {
                        sc.register_service_provide(name);
                        json!({ "ok": true }).to_string()
                    }
                    Err(err) => json!({ "ok": false, "code": err.code, "message": err.message })
                        .to_string(),
                }
            },
        )?;
        globals.set("__hostServiceProvide", f)?;
    }
    {
        let pid = plugin_id.to_owned();
        let seam = backend.service_seam().clone();
        let sc = scope.clone();
        let f = Function::new(ctx.clone(), move |name: String| {
            sc.unregister_service_provide(&name);
            seam.unprovide(&pid, &name);
        })?;
        globals.set("__hostServiceUnprovide", f)?;
    }
    {
        let pid = plugin_id.to_owned();
        let seam = backend.service_seam().clone();
        let sc = scope.clone();
        let eq = event_queue.clone();
        let allowed = allowed_service_uses.to_vec();
        let has_cap = active_capabilities.contains(&super::manifest::CapabilityKey::Services);
        let f = Function::new(
            ctx.clone(),
            move |name: String, version_req: String| -> String {
                if !has_cap || !allowed.iter().any(|s| s == &name) {
                    return err_json(
                        PluginV3ErrorCode::PermissionDenied,
                        "插件未在 manifest.permissions.services.use 中声明该服务。",
                    );
                }
                let eq_cb = eq.clone();
                let listener = Arc::new(
                    move |handle_id: &str, state: ServiceHandleState, provider: Option<String>| {
                        eq_cb.push(InboundEvent::ServiceStateChanged {
                            handle_id: handle_id.to_owned(),
                            state,
                            provider_plugin_id: provider,
                        });
                    },
                );
                match seam.use_service(&pid, &name, &version_req, listener) {
                    Ok(receipt) => {
                        if !sc.register_service_use(receipt.handle_id.clone()) {
                            seam.release_handle(&pid, &receipt.handle_id);
                            return err_json(PluginV3ErrorCode::CircuitOpen, "插件作用域已关闭。");
                        }
                        json!({ "ok": true, "receipt": receipt }).to_string()
                    }
                    Err(err) => json!({ "ok": false, "code": err.code, "message": err.message })
                        .to_string(),
                }
            },
        )?;
        globals.set("__hostServiceUse", f)?;
    }
    {
        let pid = plugin_id.to_owned();
        let seam = backend.service_seam().clone();
        let sc = scope.clone();
        let f = Function::new(ctx.clone(), move |handle_id: String| {
            sc.unregister_service_use(&handle_id);
            seam.release_handle(&pid, &handle_id);
        })?;
        globals.set("__hostServiceRelease", f)?;
    }

    Ok(())
}

fn check_control_rate(
    limiter: &Arc<Mutex<DualRateLimiter>>,
    breaker: &Arc<Mutex<CircuitBreaker>>,
) -> Result<(), PluginV3ErrorCode> {
    if limiter.lock().unwrap().take_control().is_err() {
        breaker.lock().unwrap().record_rate_limit();
        return Err(PluginV3ErrorCode::RateLimited);
    }
    Ok(())
}

/// Timers use a dedicated token bucket (240 burst, 120/s sustained) paired with the binary I/O
/// budget so legitimate multi-frame BLE/HID ACK timeout guards do not starve control RPCs while
/// runaway timer storms still hit `RATE_LIMITED` and trip the circuit breaker.
fn check_timer_rate(
    limiter: &Arc<Mutex<DualRateLimiter>>,
    breaker: &Arc<Mutex<CircuitBreaker>>,
) -> Result<(), PluginV3ErrorCode> {
    if limiter.lock().unwrap().take_timer().is_err() {
        breaker.lock().unwrap().record_rate_limit();
        return Err(PluginV3ErrorCode::RateLimited);
    }
    Ok(())
}

fn check_binary_rate(
    limiter: &Arc<Mutex<DualRateLimiter>>,
    breaker: &Arc<Mutex<CircuitBreaker>>,
) -> Result<(), PluginV3ErrorCode> {
    if limiter.lock().unwrap().take_binary().is_err() {
        breaker.lock().unwrap().record_rate_limit();
        return Err(PluginV3ErrorCode::RateLimited);
    }
    Ok(())
}

fn err_json(code: PluginV3ErrorCode, message: &str) -> String {
    json!({ "ok": false, "code": code, "message": message }).to_string()
}

fn build_json_rpc(
    call_id: u64,
    method: &str,
    params: Value,
    caps: &[super::manifest::CapabilityKey],
    allowed_ble_services: &Option<Vec<String>>,
    mijia_flags: (bool, bool, bool),
) -> Result<RpcRequest, (PluginV3ErrorCode, &'static str)> {
    use super::manifest::CapabilityKey;
    let need = |cap: CapabilityKey| {
        if caps.contains(&cap) {
            Ok(())
        } else {
            Err((PluginV3ErrorCode::PermissionDenied, "插件缺少所需能力权限。"))
        }
    };
    let str_param = |key: &str| {
        params[key]
            .as_str()
            .map(str::to_owned)
            .ok_or((PluginV3ErrorCode::InvalidParams, "缺少必需的字符串参数。"))
    };
    match method {
        "ble.scan" => {
            need(CapabilityKey::Ble)?;
            Ok(RpcRequest::BleScan {
                call_id,
                include_unpaired: params["includeUnpaired"].as_bool().unwrap_or(false),
            })
        }
        "ble.connect" => {
            need(CapabilityKey::Ble)?;
            Ok(RpcRequest::BleConnect {
                call_id,
                device_id: str_param("deviceId")?,
            })
        }
        "ble.read" => {
            need(CapabilityKey::Ble)?;
            let service_uuid = str_param("serviceUuid")?;
            if !is_ble_service_permitted(allowed_ble_services, &service_uuid) {
                return Err((
                    PluginV3ErrorCode::PermissionDenied,
                    "目标 BLE Service UUID 不在插件 manifest 声明的白名单范围内。",
                ));
            }
            Ok(RpcRequest::BleRead {
                call_id,
                conn_id: str_param("connId")?,
                service_uuid,
                characteristic_uuid: str_param("characteristicUuid")?,
            })
        }
        "ble.subscribeNotify" => {
            need(CapabilityKey::Ble)?;
            let service_uuid = str_param("serviceUuid")?;
            if !is_ble_service_permitted(allowed_ble_services, &service_uuid) {
                return Err((
                    PluginV3ErrorCode::PermissionDenied,
                    "目标 BLE Service UUID 不在插件 manifest 声明的白名单范围内。",
                ));
            }
            Ok(RpcRequest::BleSubscribeNotify {
                call_id,
                conn_id: str_param("connId")?,
                service_uuid,
                characteristic_uuid: str_param("characteristicUuid")?,
            })
        }
        "ble.unsubscribeNotify" => {
            need(CapabilityKey::Ble)?;
            Ok(RpcRequest::BleUnsubscribeNotify {
                call_id,
                sub_id: str_param("subId")?,
            })
        }
        "ble.close" => {
            need(CapabilityKey::Ble)?;
            Ok(RpcRequest::BleClose {
                call_id,
                conn_id: str_param("connId")?,
            })
        }
        "telemetry.read" => {
            need(CapabilityKey::Telemetry)?;
            let metrics = params["metrics"]
                .as_array()
                .ok_or((PluginV3ErrorCode::InvalidParams, "metrics 必须为数组。"))?
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            Ok(RpcRequest::TelemetryRead { call_id, metrics })
        }
        "telemetry.hostInfo" => {
            need(CapabilityKey::Telemetry)?;
            Ok(RpcRequest::TelemetryHostInfo {
                call_id,
                key: str_param("key")?,
            })
        }
        "storage.get" => {
            need(CapabilityKey::Storage)?;
            Ok(RpcRequest::StorageGet {
                call_id,
                key: str_param("key")?,
            })
        }
        "storage.set" => {
            need(CapabilityKey::Storage)?;
            Ok(RpcRequest::StorageSet {
                call_id,
                key: str_param("key")?,
                value: params["value"].clone(),
            })
        }
        "storage.delete" => {
            need(CapabilityKey::Storage)?;
            Ok(RpcRequest::StorageDelete {
                call_id,
                key: str_param("key")?,
            })
        }
        "storage.getSecret" => {
            need(CapabilityKey::Storage)?;
            Ok(RpcRequest::StorageGetSecret {
                call_id,
                key: str_param("key")?,
            })
        }
        "storage.setSecret" => {
            need(CapabilityKey::Storage)?;
            Ok(RpcRequest::StorageSetSecret {
                call_id,
                key: str_param("key")?,
                value: str_param("value")?,
            })
        }
        "storage.deleteSecret" => {
            need(CapabilityKey::Storage)?;
            Ok(RpcRequest::StorageDeleteSecret {
                call_id,
                key: str_param("key")?,
            })
        }
        "files.close" => {
            need(CapabilityKey::Files)?;
            Ok(RpcRequest::FileClose {
                call_id,
                handle_id: str_param("handleId")?,
            })
        }
        "display.getRefreshRates" => {
            need(CapabilityKey::HardwareDisplay)?;
            Ok(RpcRequest::DisplayGetRefreshRates { call_id })
        }
        "display.setRefreshRate" => {
            need(CapabilityKey::HardwareDisplay)?;
            let hz = params["hz"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "hz 必须为正整数。"))?;
            Ok(RpcRequest::DisplaySetRefreshRate { call_id, hz })
        }
        "display.listMonitors" => {
            need(CapabilityKey::HardwareDisplay)?;
            Ok(RpcRequest::DisplayListMonitors { call_id })
        }
        "display.getBrightness" => {
            need(CapabilityKey::HardwareDisplay)?;
            Ok(RpcRequest::DisplayGetBrightness {
                call_id,
                monitor_id: str_param("monitorId")?,
            })
        }
        "display.setBrightness" => {
            need(CapabilityKey::HardwareDisplay)?;
            let value = params["value"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "亮度值必须为非负整数。"))?;
            Ok(RpcRequest::DisplaySetBrightness {
                call_id,
                monitor_id: str_param("monitorId")?,
                value,
            })
        }
        "display.getInputSource" => {
            need(CapabilityKey::HardwareDisplay)?;
            Ok(RpcRequest::DisplayGetInputSource {
                call_id,
                monitor_id: str_param("monitorId")?,
            })
        }
        "display.setInputSource" => {
            need(CapabilityKey::HardwareDisplay)?;
            let code = params["code"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "输入源编码必须为非负整数。"))?;
            Ok(RpcRequest::DisplaySetInputSource {
                call_id,
                monitor_id: str_param("monitorId")?,
                code,
            })
        }
        "hardware.status" => {
            if !caps.iter().any(|c| {
                matches!(
                    c,
                    CapabilityKey::HardwareGpu
                        | CapabilityKey::HardwareFans
                        | CapabilityKey::HardwareWmi
                )
            }) {
                return Err((
                    PluginV3ErrorCode::PermissionDenied,
                    "插件未声明 L2 硬件控制权限（hardware.gpu / hardware.fans / hardware.wmi）。",
                ));
            }
            Ok(RpcRequest::HardwareStatus { call_id })
        }
        "hardware.listGpus" => {
            need(CapabilityKey::HardwareGpu)?;
            Ok(RpcRequest::HardwareListGpus { call_id })
        }
        "hardware.acquireLease" => {
            let bus = str_param("bus")?;
            match bus.to_ascii_lowercase().as_str() {
                "gpu" => need(CapabilityKey::HardwareGpu)?,
                "motherboard-pwm" | "motherboardpwm" | "fans" => {
                    need(CapabilityKey::HardwareFans)?
                }
                "wmi" | "ec" | "smbus" => need(CapabilityKey::HardwareWmi)?,
                _ => return Err((PluginV3ErrorCode::InvalidParams, "未知硬件总线类型。")),
            }
            Ok(RpcRequest::HardwareAcquireLease {
                call_id,
                bus,
                physical_id: str_param("physicalId")?,
            })
        }
        "hardware.heartbeatLease" => {
            if !caps.iter().any(|c| {
                matches!(
                    c,
                    CapabilityKey::HardwareGpu
                        | CapabilityKey::HardwareFans
                        | CapabilityKey::HardwareWmi
                )
            }) {
                return Err((PluginV3ErrorCode::PermissionDenied, "插件缺少 L2 硬件控制权限。"));
            }
            Ok(RpcRequest::HardwareHeartbeatLease {
                call_id,
                lease_id: str_param("leaseId")?,
            })
        }
        "hardware.releaseLease" => {
            if !caps.iter().any(|c| {
                matches!(
                    c,
                    CapabilityKey::HardwareGpu
                        | CapabilityKey::HardwareFans
                        | CapabilityKey::HardwareWmi
                )
            }) {
                return Err((PluginV3ErrorCode::PermissionDenied, "插件缺少 L2 硬件控制权限。"));
            }
            Ok(RpcRequest::HardwareReleaseLease {
                call_id,
                lease_id: str_param("leaseId")?,
            })
        }
        "hardware.setGpuPower" => {
            need(CapabilityKey::HardwareGpu)?;
            let watts = params["watts"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "watts 必须为整数。"))?;
            Ok(RpcRequest::HardwareSetGpuPower {
                call_id,
                lease_id: str_param("leaseId")?,
                watts,
            })
        }
        "hardware.setGpuTempLimit" => {
            need(CapabilityKey::HardwareGpu)?;
            let celsius = params["celsius"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "celsius 必须为整数。"))?;
            Ok(RpcRequest::HardwareSetGpuTempLimit {
                call_id,
                lease_id: str_param("leaseId")?,
                celsius,
            })
        }
        "hardware.setGpuFan" => {
            need(CapabilityKey::HardwareGpu)?;
            let fan = params["fan"]
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .unwrap_or(0);
            let mode = str_param("mode")?;
            let percent = params["percent"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok());
            Ok(RpcRequest::HardwareSetGpuFan {
                call_id,
                lease_id: str_param("leaseId")?,
                fan,
                mode,
                percent,
            })
        }
        "hardware.setMotherboardPwm" => {
            need(CapabilityKey::HardwareFans)?;
            let channel = params["channel"]
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "channel 必须为非负整数。"))?;
            let percent = params["percent"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "percent 必须为整数。"))?;
            Ok(RpcRequest::HardwareSetMotherboardPwm {
                call_id,
                lease_id: str_param("leaseId")?,
                chip_id: str_param("chipId")?,
                channel,
                percent,
            })
        }
        "hardware.wmiWrite" => {
            need(CapabilityKey::HardwareWmi)?;
            Ok(RpcRequest::HardwareWmiWrite {
                call_id,
                lease_id: str_param("leaseId")?,
                namespace: str_param("namespace")?,
                channel: str_param("channel")?,
                value: params["value"].clone(),
            })
        }
        "services.call" => {
            need(CapabilityKey::Services)?;
            let call_stack = params["callStack"].as_array().map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            });
            let causal = params
                .get("causal")
                .filter(|v| !v.is_null())
                .and_then(|v| serde_json::from_value::<CausalContext>(v.clone()).ok());
            Ok(RpcRequest::ServiceCall {
                call_id,
                handle_id: str_param("handleId")?,
                method: str_param("method")?,
                params: params.get("params").cloned().unwrap_or(Value::Null),
                timeout_ms: params["timeoutMs"].as_u64(),
                call_stack,
                causal,
            })
        }
        "net.fetch" => {
            if !caps.iter().any(|c| {
                matches!(
                    c,
                    CapabilityKey::NetPublic
                        | CapabilityKey::NetLan
                        | CapabilityKey::NetLoopback
                )
            }) {
                return Err((PluginV3ErrorCode::PermissionDenied, "插件未声明任何网络权限。"));
            }
            let url = str_param("url")?;
            let method = params["method"].as_str().map(str::to_owned);
            let mut headers = std::collections::BTreeMap::new();
            if let Some(obj) = params["headers"].as_object() {
                for (k, v) in obj {
                    if let Some(s) = v.as_str() {
                        headers.insert(k.clone(), s.to_owned());
                    }
                }
            }
            let body = if let Some(arr) = params["bodyBytes"].as_array() {
                Some(
                    arr.iter()
                        .filter_map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()))
                        .collect(),
                )
            } else {
                params["bodyText"].as_str().map(|s| s.as_bytes().to_vec())
            };
            Ok(RpcRequest::NetFetch {
                call_id,
                req: NetFetchRequest {
                    url,
                    method,
                    headers,
                    body,
                    timeout_ms: params["timeoutMs"].as_u64(),
                },
            })
        }
        "net.connectTcp" => {
            if !caps.iter().any(|c| {
                matches!(
                    c,
                    CapabilityKey::NetPublic
                        | CapabilityKey::NetLan
                        | CapabilityKey::NetLoopback
                )
            }) {
                return Err((PluginV3ErrorCode::PermissionDenied, "插件未声明任何网络权限。"));
            }
            let port = params["port"]
                .as_u64()
                .and_then(|v| u16::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "port 必须为有效端口号。"))?;
            Ok(RpcRequest::NetConnectTcp {
                call_id,
                host: str_param("host")?,
                port,
                timeout_ms: params["timeoutMs"].as_u64().unwrap_or(5_000),
            })
        }
        "net.sendTcp" => Ok(RpcRequest::NetSendTcp {
            call_id,
            socket_id: str_param("socketId")?,
            data: json_bytes_param(&params["data"])?,
        }),
        "net.upgradeAead" => {
            need(CapabilityKey::Crypto)?;
            Ok(RpcRequest::NetUpgradeAead {
                call_id,
                socket_id: str_param("socketId")?,
                opts: AeadUpgradeOptions {
                    cipher: str_param("cipher")?,
                    tx_key: json_bytes_param(&params["txKey"])?,
                    rx_key: json_bytes_param(&params["rxKey"])?,
                    framing: str_param("framing")?,
                },
            })
        }
        "net.closeTcp" => Ok(RpcRequest::NetCloseTcp {
            call_id,
            socket_id: str_param("socketId")?,
        }),
        "net.mdnsBrowse" => {
            need(CapabilityKey::NetLan)?;
            Ok(RpcRequest::NetMdnsBrowse {
                call_id,
                service_type: str_param("serviceType")?,
                timeout_ms: params["timeoutMs"].as_u64().unwrap_or(1_500),
            })
        }
        "net.mqttConnect" => {
            if !caps.iter().any(|c| {
                matches!(
                    c,
                    CapabilityKey::NetPublic
                        | CapabilityKey::NetLan
                        | CapabilityKey::NetLoopback
                )
            }) {
                return Err((PluginV3ErrorCode::PermissionDenied, "插件未声明网络权限。"));
            }
            let port = params["port"]
                .as_u64()
                .and_then(|v| u16::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "port 必须为有效端口号。"))?;
            Ok(RpcRequest::NetMqttConnect {
                call_id,
                host: str_param("host")?,
                port,
                client_id: params["clientId"].as_str().unwrap_or("").to_owned(),
                username: params["username"].as_str().map(str::to_owned),
                password: params["password"].as_str().map(str::to_owned),
            })
        }
        "net.mqttSubscribe" => Ok(RpcRequest::NetMqttSubscribe {
            call_id,
            handle_id: str_param("handleId")?,
            topic: str_param("topic")?,
        }),
        "net.mqttPublish" => Ok(RpcRequest::NetMqttPublish {
            call_id,
            handle_id: str_param("handleId")?,
            topic: str_param("topic")?,
            payload: json_bytes_param(&params["payload"])?,
            retain: params["retain"].as_bool().unwrap_or(false),
        }),
        "net.mqttClose" => Ok(RpcRequest::NetMqttClose {
            call_id,
            handle_id: str_param("handleId")?,
        }),
        m if m.starts_with("crypto.") => {
            need(CapabilityKey::Crypto)?;
            Ok(RpcRequest::CryptoOp {
                call_id,
                op: m.to_owned(),
                params,
            })
        }
        "hid.enumerate" => {
            need(CapabilityKey::Hid)?;
            Ok(RpcRequest::HidEnumerate { call_id })
        }
        "hid.open" => {
            need(CapabilityKey::Hid)?;
            Ok(RpcRequest::HidOpen {
                call_id,
                path: str_param("path")?,
                writable: params["writable"].as_bool().unwrap_or(false),
            })
        }
        "hid.read" => {
            need(CapabilityKey::Hid)?;
            Ok(RpcRequest::HidRead {
                call_id,
                handle_id: str_param("handleId")?,
                timeout_ms: params["timeoutMs"].as_u64().unwrap_or(1_000),
            })
        }
        "hid.write" => {
            need(CapabilityKey::Hid)?;
            Ok(RpcRequest::HidWrite {
                call_id,
                handle_id: str_param("handleId")?,
                report: json_bytes_param(&params["report"])?,
            })
        }
        "hid.getFeatureReport" => {
            need(CapabilityKey::Hid)?;
            let report_id = params["reportId"]
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "reportId 必须为 0..255。"))?;
            let length = params["length"]
                .as_u64()
                .map(|v| v as usize)
                .unwrap_or(64);
            Ok(RpcRequest::HidGetFeatureReport {
                call_id,
                handle_id: str_param("handleId")?,
                report_id,
                length,
            })
        }
        "hid.sendFeatureReport" => {
            need(CapabilityKey::Hid)?;
            Ok(RpcRequest::HidSendFeatureReport {
                call_id,
                handle_id: str_param("handleId")?,
                report: json_bytes_param(&params["report"])?,
            })
        }
        "hid.close" => {
            need(CapabilityKey::Hid)?;
            Ok(RpcRequest::HidClose {
                call_id,
                handle_id: str_param("handleId")?,
            })
        }
        "serial.enumerate" => {
            need(CapabilityKey::Serial)?;
            Ok(RpcRequest::SerialEnumerate { call_id })
        }
        "serial.open" => {
            need(CapabilityKey::Serial)?;
            let baud_rate = params["baudRate"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "baudRate 必须为正整数。"))?;
            Ok(RpcRequest::SerialOpen {
                call_id,
                port_id: str_param("id")?,
                baud_rate,
            })
        }
        "serial.read" => {
            need(CapabilityKey::Serial)?;
            let length = params["length"]
                .as_u64()
                .map(|v| v as usize)
                .unwrap_or(256);
            Ok(RpcRequest::SerialRead {
                call_id,
                handle_id: str_param("handleId")?,
                length,
                timeout_ms: params["timeoutMs"].as_u64().unwrap_or(1_000),
            })
        }
        "serial.write" => {
            need(CapabilityKey::Serial)?;
            Ok(RpcRequest::SerialWrite {
                call_id,
                handle_id: str_param("handleId")?,
                data: json_bytes_param(&params["data"])?,
            })
        }
        "serial.close" => {
            need(CapabilityKey::Serial)?;
            Ok(RpcRequest::SerialClose {
                call_id,
                handle_id: str_param("handleId")?,
            })
        }
        "notify.send" => {
            need(CapabilityKey::Notify)?;
            Ok(RpcRequest::NotifySend {
                call_id,
                title: str_param("title")?,
                body: str_param("body")?,
            })
        }
        "mijia.readProperties" => {
            need(CapabilityKey::Mijia)?;
            if !mijia_flags.0 {
                return Err((PluginV3ErrorCode::PermissionDenied, "插件未声明 mijia.read 权限。"));
            }
            let requests: Vec<MijiaPropertyReadRequest> =
                serde_json::from_value(params["requests"].clone()).map_err(|_| {
                    (PluginV3ErrorCode::InvalidParams, "requests 参数格式无效。")
                })?;
            Ok(RpcRequest::MijiaReadProperties {
                call_id,
                home_id: str_param("homeId")?,
                requests,
            })
        }
        "mijia.setProperty" => {
            need(CapabilityKey::Mijia)?;
            if !mijia_flags.1 {
                return Err((PluginV3ErrorCode::PermissionDenied, "插件未声明 mijia.write 权限。"));
            }
            let siid = params["siid"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "siid 必须为正整数。"))?;
            let piid = params["piid"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or((PluginV3ErrorCode::InvalidParams, "piid 必须为正整数。"))?;
            let causal = params
                .get("causal")
                .filter(|v| !v.is_null())
                .and_then(|v| serde_json::from_value::<CausalContext>(v.clone()).ok());
            Ok(RpcRequest::MijiaSetProperty {
                call_id,
                home_id: str_param("homeId")?,
                did: str_param("did")?,
                siid,
                piid,
                value: params["value"].clone(),
                causal,
            })
        }
        "mijia.runScene" => {
            need(CapabilityKey::Mijia)?;
            if !mijia_flags.2 {
                return Err((PluginV3ErrorCode::PermissionDenied, "插件未声明 mijia.scenes 权限。"));
            }
            let causal = params
                .get("causal")
                .filter(|v| !v.is_null())
                .and_then(|v| serde_json::from_value::<CausalContext>(v.clone()).ok());
            Ok(RpcRequest::MijiaRunScene {
                call_id,
                home_id: str_param("homeId")?,
                scene_id: str_param("sceneId")?,
                causal,
            })
        }
        _ => Err((PluginV3ErrorCode::InvalidParams, "未知宿主 RPC 方法。")),
    }
}

fn json_bytes_param(v: &Value) -> Result<Vec<u8>, (PluginV3ErrorCode, &'static str)> {
    let arr = v
        .as_array()
        .ok_or((PluginV3ErrorCode::InvalidParams, "需要字节数组参数。"))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let b = item
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or((PluginV3ErrorCode::InvalidParams, "字节值必须在 0..=255 之间。"))?;
        out.push(b);
    }
    Ok(out)
}

fn execute_crypto_op(
    plugin_id: &str,
    op: &str,
    params: Value,
    srp: &Arc<crypto_ops::SrpSessionStore>,
) -> RpcReplyPayload {
    let bytes_of = |key: &str| -> Result<Vec<u8>, BackendError> {
        json_bytes_param(&params[key])
            .map_err(|(_, msg)| BackendError::new("INVALID_PARAMS", msg))
    };
    match op {
        "crypto.sha256" => match bytes_of("data") {
            Ok(d) => RpcReplyPayload::Bytes(crypto_ops::sha256(&d)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        "crypto.sha512" => match bytes_of("data") {
            Ok(d) => RpcReplyPayload::Bytes(crypto_ops::sha512(&d)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        "crypto.hmacSha256" => match (bytes_of("key"), bytes_of("data")) {
            (Ok(k), Ok(d)) => RpcReplyPayload::Bytes(crypto_ops::hmac_sha256(&k, &d)),
            (Err(e), _) | (_, Err(e)) => RpcReplyPayload::Error(e),
        },
        "crypto.randomBytes" => {
            let len = params["length"].as_u64().unwrap_or(0) as usize;
            match crypto_ops::random_bytes(len) {
                Ok(b) => RpcReplyPayload::Bytes(b),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        "crypto.ed25519Keypair" => match crypto_ops::ed25519_generate_keypair() {
            Ok(kp) => RpcReplyPayload::Json(serde_json::to_value(kp).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        "crypto.ed25519Sign" => match (bytes_of("privateKey"), bytes_of("message")) {
            (Ok(sk), Ok(msg)) => match crypto_ops::ed25519_sign(&sk, &msg) {
                Ok(sig) => RpcReplyPayload::Bytes(sig),
                Err(e) => RpcReplyPayload::Error(e),
            },
            (Err(e), _) | (_, Err(e)) => RpcReplyPayload::Error(e),
        },
        "crypto.ed25519Verify" => {
            match (
                bytes_of("publicKey"),
                bytes_of("message"),
                bytes_of("signature"),
            ) {
                (Ok(pk), Ok(msg), Ok(sig)) => {
                    RpcReplyPayload::Json(Value::Bool(crypto_ops::ed25519_verify(&pk, &msg, &sig)))
                }
                (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => RpcReplyPayload::Error(e),
            }
        }
        "crypto.x25519Keypair" => match crypto_ops::x25519_generate_keypair() {
            Ok(kp) => RpcReplyPayload::Json(serde_json::to_value(kp).unwrap_or(Value::Null)),
            Err(e) => RpcReplyPayload::Error(e),
        },
        "crypto.x25519Dh" => match (bytes_of("privateKey"), bytes_of("peerPublicKey")) {
            (Ok(sk), Ok(pk)) => match crypto_ops::x25519_diffie_hellman(&sk, &pk) {
                Ok(sh) => RpcReplyPayload::Bytes(sh),
                Err(e) => RpcReplyPayload::Error(e),
            },
            (Err(e), _) | (_, Err(e)) => RpcReplyPayload::Error(e),
        },
        "crypto.aeadSeal" => {
            let cipher = params["cipher"].as_str().unwrap_or("");
            match (
                bytes_of("key"),
                bytes_of("nonce"),
                bytes_of("aad"),
                bytes_of("plaintext"),
            ) {
                (Ok(k), Ok(n), Ok(a), Ok(p)) => match crypto_ops::aead_seal(cipher, &k, &n, &a, &p)
                {
                    Ok(ct) => RpcReplyPayload::Bytes(ct),
                    Err(e) => RpcReplyPayload::Error(e),
                },
                (Err(e), _, _, _)
                | (_, Err(e), _, _)
                | (_, _, Err(e), _)
                | (_, _, _, Err(e)) => RpcReplyPayload::Error(e),
            }
        }
        "crypto.aeadOpen" => {
            let cipher = params["cipher"].as_str().unwrap_or("");
            match (
                bytes_of("key"),
                bytes_of("nonce"),
                bytes_of("aad"),
                bytes_of("ciphertext"),
            ) {
                (Ok(k), Ok(n), Ok(a), Ok(c)) => match crypto_ops::aead_open(cipher, &k, &n, &a, &c)
                {
                    Ok(pt) => RpcReplyPayload::Bytes(pt),
                    Err(e) => RpcReplyPayload::Error(e),
                },
                (Err(e), _, _, _)
                | (_, Err(e), _, _)
                | (_, _, Err(e), _)
                | (_, _, _, Err(e)) => RpcReplyPayload::Error(e),
            }
        }
        "crypto.srp6aStart" => {
            let u = params["username"].as_str().unwrap_or("");
            let p = params["password"].as_str().unwrap_or("");
            match srp.client_start(plugin_id, u, p) {
                Ok(r) => RpcReplyPayload::Json(serde_json::to_value(r).unwrap_or(Value::Null)),
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        "crypto.srp6aComputeProof" => {
            let sid = params["sessionId"].as_str().unwrap_or("");
            match (bytes_of("salt"), bytes_of("serverPublicB")) {
                (Ok(salt), Ok(b)) => match srp.client_compute_proof(plugin_id, sid, &salt, &b) {
                    Ok(r) => RpcReplyPayload::Json(serde_json::to_value(r).unwrap_or(Value::Null)),
                    Err(e) => RpcReplyPayload::Error(e),
                },
                (Err(e), _) | (_, Err(e)) => RpcReplyPayload::Error(e),
            }
        }
        "crypto.srp6aVerifyServerProof" => {
            let sid = params["sessionId"].as_str().unwrap_or("");
            match bytes_of("serverProof") {
                Ok(sp) => match srp.client_verify_server_proof(plugin_id, sid, &sp) {
                    Ok(ok) => RpcReplyPayload::Json(Value::Bool(ok)),
                    Err(e) => RpcReplyPayload::Error(e),
                },
                Err(e) => RpcReplyPayload::Error(e),
            }
        }
        _ => RpcReplyPayload::Error(BackendError::new("INVALID_PARAMS", "未知密码操作。")),
    }
}

fn format_qjs_error(ctx: &Ctx<'_>, err: QjsError) -> String {
    if matches!(err, QjsError::Exception) {
        let caught = ctx.catch();
        if let Some(exc) = caught.as_exception() {
            let msg = exc.message().unwrap_or_else(|| "JS Exception".into());
            let stack = exc.stack().unwrap_or_default();
            if stack.is_empty() {
                return msg;
            }
            return format!("{msg}\n{stack}");
        }
        if let Ok(s) = caught.get::<String>() {
            return s;
        }
    }
    err.to_string()
}

/// Minimal frozen Web API polyfills (Section 3.1) + hardened `PluginContext` harness.
const BOOTSTRAP_POLYFILLS_AND_CTX: &str = r#"
(function () {
  const g = globalThis;

  // Capture raw Rust host bridges strictly inside closure scope and strip them from globalThis
  // so untrusted plugin code can NEVER invoke or tamper with internal host symbols.
  const hostLog = g.__hostLog;
  const hostDeviceRegister = g.__hostDeviceRegister;
  const hostDevicePublishState = g.__hostDevicePublishState;
  const hostDeviceRemove = g.__hostDeviceRemove;
  const hostScheduleTimer = g.__hostScheduleTimer;
  const hostCancelTimer = g.__hostCancelTimer;
  const hostRpcCall = g.__hostRpcCall;
  const hostBleWrite = g.__hostBleWrite;
  const hostFileReadChunk = g.__hostFileReadChunk;
  const hostPerfNow = g.__hostPerfNow;
  const hostServiceProvide = g.__hostServiceProvide;
  const hostServiceUnprovide = g.__hostServiceUnprovide;
  const hostServiceUse = g.__hostServiceUse;
  const hostServiceRelease = g.__hostServiceRelease;
  const rawMetaJson = g.__mijiaHostMetaJson;

  for (const key of [
    '__hostLog',
    '__hostDeviceRegister',
    '__hostDevicePublishState',
    '__hostDeviceRemove',
    '__hostScheduleTimer',
    '__hostCancelTimer',
    '__hostRpcCall',
    '__hostBleWrite',
    '__hostFileReadChunk',
    '__hostPerfNow',
    '__hostServiceProvide',
    '__hostServiceUnprovide',
    '__hostServiceUse',
    '__hostServiceRelease',
    '__mijiaHostMetaJson',
  ]) {
    try { delete g[key]; } catch (_) {}
  }

  const defineProtectedHook = (name, fn) => {
    Object.defineProperty(g, name, {
      value: fn,
      writable: false,
      configurable: false,
      enumerable: false,
    });
  };

  // 1. Structured console -> Rust LogRing (<= 4 KiB)
  const formatArg = (a) => {
    if (typeof a === 'string') return a;
    if (a instanceof Error) return a.stack || a.message || String(a);
    try { return JSON.stringify(a); } catch (_) { return String(a); }
  };
  const logLevel = (level) => (...args) => {
    hostLog(level, args.map(formatArg).join(' '), null);
  };
  g.console = {
    debug: logLevel('debug'),
    info: logLevel('info'),
    log: logLevel('info'),
    warn: logLevel('warn'),
    error: logLevel('error'),
  };

  // 2. performance.now()
  g.performance = { now: () => hostPerfNow() };

  // 3. queueMicrotask
  if (typeof g.queueMicrotask !== 'function') {
    g.queueMicrotask = (fn) => { Promise.resolve().then(fn); };
  }

  // 4. UTF-8 TextEncoder / TextDecoder
  if (typeof g.TextEncoder !== 'function') {
    g.TextEncoder = class TextEncoder {
      encode(input = '') {
        const str = String(input);
        const out = [];
        for (let i = 0; i < str.length; i++) {
          let cp = str.charCodeAt(i);
          if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < str.length) {
            const lo = str.charCodeAt(i + 1);
            if (lo >= 0xdc00 && lo <= 0xdfff) {
              cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
              i++;
            }
          }
          if (cp < 0x80) out.push(cp);
          else if (cp < 0x800) out.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
          else if (cp < 0x10000) out.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
          else out.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
        }
        return new Uint8Array(out);
      }
    };
  }
  if (typeof g.TextDecoder !== 'function') {
    g.TextDecoder = class TextDecoder {
      decode(input) {
        if (!input) return '';
        const bytes = input instanceof Uint8Array ? input : new Uint8Array(input.buffer || input);
        let out = '';
        for (let i = 0; i < bytes.length;) {
          const b0 = bytes[i++];
          if (b0 < 0x80) { out += String.fromCharCode(b0); }
          else if ((b0 & 0xe0) === 0xc0 && i < bytes.length) {
            const b1 = bytes[i++];
            out += String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f));
          } else if ((b0 & 0xf0) === 0xe0 && i + 1 < bytes.length) {
            const b1 = bytes[i++], b2 = bytes[i++];
            out += String.fromCharCode(((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f));
          } else if ((b0 & 0xf8) === 0xf0 && i + 2 < bytes.length) {
            const b1 = bytes[i++], b2 = bytes[i++], b3 = bytes[i++];
            const cp = ((b0 & 0x07) << 18) | ((b1 & 0x3f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f);
            const u = cp - 0x10000;
            out += String.fromCharCode(0xd800 + (u >> 10), 0xdc00 + (u & 0x3ff));
          } else {
            out += '\ufffd';
          }
        }
        return out;
      }
    };
  }

  // 5. Base64 atob / btoa
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  if (typeof g.btoa !== 'function') {
    g.btoa = (str) => {
      const s = String(str);
      let out = '';
      for (let i = 0; i < s.length; i += 3) {
        const a = s.charCodeAt(i), b = i + 1 < s.length ? s.charCodeAt(i + 1) : NaN, c = i + 2 < s.length ? s.charCodeAt(i + 2) : NaN;
        if (a > 255 || (!Number.isNaN(b) && b > 255) || (!Number.isNaN(c) && c > 255)) throw new Error('InvalidCharacterError');
        out += B64[a >> 2] + B64[((a & 3) << 4) | (Number.isNaN(b) ? 0 : b >> 4)]
          + (Number.isNaN(b) ? '=' : B64[((b & 15) << 2) | (Number.isNaN(c) ? 0 : c >> 6)])
          + (Number.isNaN(c) ? '=' : B64[c & 63]);
      }
      return out;
    };
  }
  if (typeof g.atob !== 'function') {
    g.atob = (input) => {
      const s = String(input).replace(/[\t\n\f\r ]+/g, '');
      if (s.length % 4 === 1) throw new Error('InvalidCharacterError');
      let out = '';
      for (let i = 0; i < s.length; i += 4) {
        const a = B64.indexOf(s[i]), b = B64.indexOf(s[i + 1]);
        const c = s[i + 2] === '=' ? -1 : B64.indexOf(s[i + 2]);
        const d = s[i + 3] === '=' ? -1 : B64.indexOf(s[i + 3]);
        if (a < 0 || b < 0 || (s[i + 2] !== '=' && c < 0) || (s[i + 3] !== '=' && d < 0)) throw new Error('InvalidCharacterError');
        out += String.fromCharCode((a << 2) | (b >> 4));
        if (c >= 0) out += String.fromCharCode(((b & 15) << 4) | (c >> 2));
        if (d >= 0) out += String.fromCharCode(((c & 3) << 6) | d);
      }
      return out;
    };
  }

  // 6. URLSearchParams & URL
  if (typeof g.URLSearchParams !== 'function') {
    g.URLSearchParams = class URLSearchParams {
      constructor(init = '') {
        this._entries = [];
        if (typeof init === 'string') {
          const raw = init.startsWith('?') ? init.slice(1) : init;
          if (raw) {
            for (const part of raw.split('&')) {
              if (!part) continue;
              const idx = part.indexOf('=');
              const k = decodeURIComponent((idx >= 0 ? part.slice(0, idx) : part).replace(/\+/g, ' '));
              const v = decodeURIComponent((idx >= 0 ? part.slice(idx + 1) : '').replace(/\+/g, ' '));
              this._entries.push([k, v]);
            }
          }
        } else if (init && typeof init === 'object') {
          for (const [k, v] of Object.entries(init)) this._entries.push([String(k), String(v)]);
        }
      }
      get(k) { const f = this._entries.find(([x]) => x === k); return f ? f[1] : null; }
      has(k) { return this._entries.some(([x]) => x === k); }
      set(k, v) { this.delete(k); this._entries.push([String(k), String(v)]); }
      append(k, v) { this._entries.push([String(k), String(v)]); }
      delete(k) { this._entries = this._entries.filter(([x]) => x !== k); }
      toString() { return this._entries.map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`).join('&'); }
      [Symbol.iterator]() { return this._entries[Symbol.iterator](); }
    };
  }
  if (typeof g.URL !== 'function') {
    g.URL = class URL {
      constructor(input, base) {
        const raw = base ? (input.includes('://') ? input : String(base).replace(/\/[^/]*$/, '/') + input.replace(/^\//, '')) : String(input);
        const m = /^([a-zA-Z][a-zA-Z0-9+.-]*):\/\/([^/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$/.exec(raw);
        if (!m) throw new TypeError(`Invalid URL: ${raw}`);
        this.protocol = m[1].toLowerCase() + ':';
        this.host = m[2];
        const hp = m[2].split(':');
        this.hostname = hp[0];
        this.port = hp[1] || '';
        this.pathname = m[3] || '/';
        this.search = m[4] || '';
        this.hash = m[5] || '';
        this.origin = `${this.protocol}//${this.host}`;
        this.searchParams = new g.URLSearchParams(this.search);
      }
      get href() {
        const q = this.searchParams.toString();
        return `${this.origin}${this.pathname}${q ? '?' + q : ''}${this.hash}`;
      }
      toString() { return this.href; }
    };
  }

  // 7. AbortSignal / AbortController
  if (typeof g.AbortController !== 'function') {
    class AbortSignal {
      constructor() { this.aborted = false; this.reason = undefined; this._listeners = new Set(); }
      addEventListener(type, fn) { if (type === 'abort' && typeof fn === 'function') this._listeners.add(fn); }
      removeEventListener(type, fn) { if (type === 'abort') this._listeners.delete(fn); }
      _abort(reason) {
        if (this.aborted) return;
        this.aborted = true;
        this.reason = reason === undefined ? new Error('AbortError') : reason;
        for (const fn of [...this._listeners]) { try { fn({ type: 'abort', target: this }); } catch (_) {} }
      }
    }
    g.AbortSignal = AbortSignal;
    g.AbortController = class AbortController {
      constructor() { this.signal = new AbortSignal(); }
      abort(reason) { this.signal._abort(reason); }
    };
  }

  // 8. structuredClone
  if (typeof g.structuredClone !== 'function') {
    g.structuredClone = (value) => {
      if (value === null || typeof value !== 'object') return value;
      if (value instanceof Uint8Array) return new Uint8Array(value);
      if (value instanceof Date) return new Date(value.getTime());
      if (Array.isArray(value)) return value.map((v) => g.structuredClone(v));
      const out = {};
      for (const [k, v] of Object.entries(value)) out[k] = g.structuredClone(v);
      return out;
    };
  }

  // 9. Scope-bound timers (min interval enforced in Rust >= 50ms, capped at 64 + rate limited)
  let nextTimerId = 1;
  const timers = new Map();
  const makeError = (code, message) => {
    const err = new Error(message || code || 'Host RPC failed');
    err.code = code || 'HOST_ERROR';
    return err;
  };
  g.setTimeout = (fn, delay = 0) => {
    const id = nextTimerId++;
    timers.set(id, { fn, interval: false });
    const ack = JSON.parse(hostScheduleTimer(id, Math.max(0, Number(delay) || 0), false));
    if (!ack.ok) {
      timers.delete(id);
      throw makeError(ack.code, ack.message);
    }
    return id;
  };
  g.clearTimeout = (id) => {
    if (timers.delete(id)) hostCancelTimer(id);
  };
  g.setInterval = (fn, delay = 50) => {
    const id = nextTimerId++;
    timers.set(id, { fn, interval: true });
    const ack = JSON.parse(hostScheduleTimer(id, Math.max(50, Number(delay) || 50), true));
    if (!ack.ok) {
      timers.delete(id);
      throw makeError(ack.code, ack.message);
    }
    return id;
  };
  g.clearInterval = (id) => {
    if (timers.delete(id)) hostCancelTimer(id);
  };
  defineProtectedHook('__mijiaFireTimer', (id, interval) => {
    const rec = timers.get(id);
    if (!rec) return;
    if (!interval) timers.delete(id);
    rec.fn();
  });

  // 10. Async RPC resolver + BLE notify & Service Seam routers
  let nextRpcId = 1;
  const pendingRpc = new Map();
  const bleNotifyHandlers = new Map();
  const providedServices = new Map();
  const serviceHandles = new Map();
  const tcpDataHandlers = new Map();
  const aeadFrameHandlers = new Map();
  const mqttMessageHandlers = new Map();
  let activeServiceCtx = null;

  const toByteArray = (input) => {
    if (input instanceof Uint8Array) return Array.from(input);
    if (ArrayBuffer.isView(input)) return Array.from(new Uint8Array(input.buffer, input.byteOffset, input.byteLength));
    if (input instanceof ArrayBuffer) return Array.from(new Uint8Array(input));
    if (Array.isArray(input)) return input;
    return [];
  };

  const rpcCall = (method, params = {}) => new Promise((resolve, reject) => {
    const id = nextRpcId++;
    pendingRpc.set(id, { resolve, reject });
    const ack = JSON.parse(hostRpcCall(id, method, JSON.stringify(params)));
    if (!ack.ok) {
      pendingRpc.delete(id);
      reject(makeError(ack.code, ack.message));
    }
  });

  defineProtectedHook('__mijiaResolveRpc', (id, ok, kind, payload) => {
    const slot = pendingRpc.get(id);
    if (!slot) return;
    pendingRpc.delete(id);
    if (!ok) {
      const parsed = JSON.parse(payload);
      slot.reject(makeError(parsed.code, parsed.message));
      return;
    }
    if (kind === 'bytes') {
      slot.resolve(payload);
    } else {
      slot.resolve(JSON.parse(payload));
    }
  });

  defineProtectedHook('__mijiaDeliverBleNotify', (subId, uint8) => {
    const fn = bleNotifyHandlers.get(subId);
    if (fn) fn(uint8);
  });

  defineProtectedHook('__mijiaDeliverServiceState', (handleId, state, providerPluginId) => {
    const rec = serviceHandles.get(handleId);
    if (!rec) return;
    rec.state = state;
    rec.providerPluginId = providerPluginId || null;
    for (const fn of [...rec.listeners]) {
      try { fn(state); } catch (_) {}
    }
  });

  defineProtectedHook('__mijiaDeliverTcpData', (socketId, uint8) => {
    const set = tcpDataHandlers.get(socketId);
    if (!set) return;
    for (const fn of [...set]) { try { fn(uint8); } catch (_) {} }
  });

  defineProtectedHook('__mijiaDeliverAeadFrame', (socketId, uint8) => {
    const set = aeadFrameHandlers.get(socketId);
    if (!set) return;
    for (const fn of [...set]) { try { fn(uint8); } catch (_) {} }
  });

  defineProtectedHook('__mijiaDeliverMqttMessage', (handleId, topic, uint8) => {
    const set = mqttMessageHandlers.get(handleId);
    if (!set) return;
    for (const fn of [...set]) { try { fn(topic, uint8); } catch (_) {} }
  });

  // 11. Build frozen PluginContext
  const meta = JSON.parse(rawMetaJson);
  const capSet = new Set(meta.capabilities || []);
  const disposeHooks = [];

  const ctx = {
    pluginId: meta.pluginId,
    platform: Object.freeze(meta.platform),
    capabilities: {
      has: (cap) => capSet.has(cap),
      list: () => [...capSet],
      hints: () => g.structuredClone(meta.hints || []),
    },
    devices: {
      register: (descriptor) => {
        const res = JSON.parse(hostDeviceRegister(JSON.stringify(descriptor)));
        if (!res.ok) throw makeError(res.code, res.message);
        const deviceId = descriptor.deviceId;
        return { dispose: () => { hostDeviceRemove(deviceId); } };
      },
      publishState: (deviceId, payload) => {
        const res = JSON.parse(hostDevicePublishState(String(deviceId), JSON.stringify(payload || {})));
        if (!res.ok) throw makeError(res.code, res.message);
      },
      remove: (deviceId) => { hostDeviceRemove(String(deviceId)); },
    },
    services: {
      provide: (name, version, methods) => {
        if (!methods || typeof methods !== 'object') {
          throw makeError('INVALID_PARAMS', 'methods 必须为函数映射对象。');
        }
        const names = Object.keys(methods).filter((k) => typeof methods[k] === 'function');
        const res = JSON.parse(hostServiceProvide(String(name), String(version), JSON.stringify(names)));
        if (!res.ok) throw makeError(res.code, res.message);
        const svcName = String(name);
        providedServices.set(svcName, methods);
        return {
          dispose: () => {
            if (providedServices.delete(svcName)) {
              hostServiceUnprovide(svcName);
            }
          },
        };
      },
      use: (name, versionReq) => {
        const res = JSON.parse(hostServiceUse(String(name), String(versionReq)));
        if (!res.ok) throw makeError(res.code, res.message);
        const receipt = res.receipt;
        const rec = {
          handleId: receipt.handleId,
          name: receipt.name,
          providerPluginId: receipt.providerPluginId || null,
          state: receipt.state || 'suspended',
          listeners: new Set(),
        };
        serviceHandles.set(rec.handleId, rec);
        return {
          get name() { return rec.name; },
          get providerPluginId() { return rec.providerPluginId; },
          get state() { return rec.state; },
          call: (method, params = null, opts = {}) => {
            const callStack = (opts && opts.callStack) || (activeServiceCtx ? activeServiceCtx.callStack : null);
            const causal = (opts && opts.causal) || (activeServiceCtx ? activeServiceCtx.causal : null);
            return rpcCall('services.call', {
              handleId: rec.handleId,
              method: String(method),
              params: params === undefined ? null : params,
              timeoutMs: opts && opts.timeoutMs !== undefined ? Number(opts.timeoutMs) : null,
              callStack,
              causal,
            });
          },
          onStateChange: (listener) => {
            if (typeof listener === 'function') rec.listeners.add(listener);
            return {
              dispose: () => { rec.listeners.delete(listener); },
            };
          },
          dispose: () => {
            if (serviceHandles.delete(rec.handleId)) {
              rec.listeners.clear();
              hostServiceRelease(rec.handleId);
            }
          },
        };
      },
    },
    ble: {
      scan: (opts = {}) => rpcCall('ble.scan', { includeUnpaired: !!opts.includeUnpaired }),
      connect: async (deviceId) => {
        const connId = await rpcCall('ble.connect', { deviceId: String(deviceId) });
        const localSubs = new Set();
        return {
          deviceId: String(deviceId),
          read: (serviceUuid, characteristicUuid) =>
            rpcCall('ble.read', { connId, serviceUuid, characteristicUuid }),
          write: (serviceUuid, characteristicUuid, data, opts = {}) =>
            new Promise((resolve, reject) => {
              const id = nextRpcId++;
              pendingRpc.set(id, { resolve, reject });
              const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
              const ack = JSON.parse(hostBleWrite(
                id,
                connId,
                String(serviceUuid),
                String(characteristicUuid),
                bytes,
                !!opts.withoutResponse
              ));
              if (!ack.ok) {
                pendingRpc.delete(id);
                reject(makeError(ack.code, ack.message));
              }
            }),
          onNotify: async (serviceUuid, characteristicUuid, listener) => {
            const subId = await rpcCall('ble.subscribeNotify', { connId, serviceUuid, characteristicUuid });
            bleNotifyHandlers.set(subId, listener);
            localSubs.add(subId);
            return {
              dispose: () => {
                if (localSubs.delete(subId)) {
                  bleNotifyHandlers.delete(subId);
                  void rpcCall('ble.unsubscribeNotify', { subId }).catch(() => {});
                }
              },
            };
          },
          close: async () => {
            for (const subId of localSubs) bleNotifyHandlers.delete(subId);
            localSubs.clear();
            await rpcCall('ble.close', { connId });
          },
        };
      },
    },
    telemetry: {
      read: (metrics) => rpcCall('telemetry.read', { metrics: Array.isArray(metrics) ? metrics : [] }),
      hostInfo: (key) => rpcCall('telemetry.hostInfo', { key: String(key) }),
    },
    net: {
      fetch: async (url, init = {}) => {
        const params = {
          url: String(url),
          method: init && init.method ? String(init.method) : 'GET',
          headers: (init && init.headers && typeof init.headers === 'object') ? init.headers : {},
          timeoutMs: init && init.timeoutMs !== undefined ? Number(init.timeoutMs) : undefined,
        };
        if (init && init.body !== undefined && init.body !== null) {
          if (typeof init.body === 'string') {
            params.bodyText = init.body;
          } else {
            params.bodyBytes = toByteArray(init.body);
          }
        }
        const res = await rpcCall('net.fetch', params);
        return {
          status: res.status,
          headers: res.headers || {},
          body: new Uint8Array(res.body || []),
        };
      },
      connectTcp: async (host, port, opts = {}) => {
        const socketId = await rpcCall('net.connectTcp', {
          host: String(host),
          port: Number(port),
          timeoutMs: opts && opts.timeoutMs !== undefined ? Number(opts.timeoutMs) : 5000,
        });
        const dataListeners = new Set();
        tcpDataHandlers.set(socketId, dataListeners);
        return {
          send: (data) => rpcCall('net.sendTcp', { socketId, data: toByteArray(data) }),
          onData: (listener) => {
            if (typeof listener === 'function') dataListeners.add(listener);
            return { dispose: () => { dataListeners.delete(listener); } };
          },
          upgradeAead: async (aeadOpts) => {
            const frameListeners = new Set();
            aeadFrameHandlers.set(socketId, frameListeners);
            await rpcCall('net.upgradeAead', {
              socketId,
              cipher: String(aeadOpts.cipher || 'chacha20-poly1305'),
              txKey: toByteArray(aeadOpts.txKey),
              rxKey: toByteArray(aeadOpts.rxKey),
              framing: String(aeadOpts.framing || 'hap-1024'),
            });
            return {
              send: (plaintext) => rpcCall('net.sendTcp', { socketId, data: toByteArray(plaintext) }),
              onFrame: (listener) => {
                if (typeof listener === 'function') frameListeners.add(listener);
                return { dispose: () => { frameListeners.delete(listener); } };
              },
              close: async () => {
                tcpDataHandlers.delete(socketId);
                aeadFrameHandlers.delete(socketId);
                await rpcCall('net.closeTcp', { socketId });
              },
            };
          },
          close: async () => {
            tcpDataHandlers.delete(socketId);
            aeadFrameHandlers.delete(socketId);
            await rpcCall('net.closeTcp', { socketId });
          },
        };
      },
      mdnsBrowse: (serviceType, opts = {}) =>
        rpcCall('net.mdnsBrowse', {
          serviceType: String(serviceType),
          timeoutMs: opts && opts.timeoutMs !== undefined ? Number(opts.timeoutMs) : 1500,
        }),
      connectMqtt: async (opts) => {
        const handleId = await rpcCall('net.mqttConnect', {
          host: String(opts.host),
          port: Number(opts.port || 1883),
          clientId: opts.clientId ? String(opts.clientId) : '',
          username: opts.username !== undefined ? String(opts.username) : undefined,
          password: opts.password !== undefined ? String(opts.password) : undefined,
        });
        const listeners = new Set();
        mqttMessageHandlers.set(handleId, listeners);
        return {
          subscribe: (topic) => rpcCall('net.mqttSubscribe', { handleId, topic: String(topic) }),
          publish: (topic, payload, pubOpts = {}) =>
            rpcCall('net.mqttPublish', {
              handleId,
              topic: String(topic),
              payload: typeof payload === 'string'
                ? Array.from(new g.TextEncoder().encode(payload))
                : toByteArray(payload),
              retain: !!(pubOpts && pubOpts.retain),
            }),
          onMessage: (listener) => {
            if (typeof listener === 'function') listeners.add(listener);
            return { dispose: () => { listeners.delete(listener); } };
          },
          close: async () => {
            mqttMessageHandlers.delete(handleId);
            await rpcCall('net.mqttClose', { handleId });
          },
        };
      },
    },
    crypto: {
      sha256: (data) => rpcCall('crypto.sha256', { data: toByteArray(data) }),
      sha512: (data) => rpcCall('crypto.sha512', { data: toByteArray(data) }),
      hmacSha256: (key, data) =>
        rpcCall('crypto.hmacSha256', { key: toByteArray(key), data: toByteArray(data) }),
      randomBytes: (length) => rpcCall('crypto.randomBytes', { length: Number(length) }),
      ed25519: {
        generateKeypair: async () => {
          const r = await rpcCall('crypto.ed25519Keypair', {});
          return { publicKey: new Uint8Array(r.publicKey), privateKey: new Uint8Array(r.privateKey) };
        },
        sign: (privateKey, message) =>
          rpcCall('crypto.ed25519Sign', { privateKey: toByteArray(privateKey), message: toByteArray(message) }),
        verify: (publicKey, message, signature) =>
          rpcCall('crypto.ed25519Verify', {
            publicKey: toByteArray(publicKey),
            message: toByteArray(message),
            signature: toByteArray(signature),
          }),
      },
      x25519: {
        generateKeypair: async () => {
          const r = await rpcCall('crypto.x25519Keypair', {});
          return { publicKey: new Uint8Array(r.publicKey), privateKey: new Uint8Array(r.privateKey) };
        },
        diffieHellman: (privateKey, peerPublicKey) =>
          rpcCall('crypto.x25519Dh', {
            privateKey: toByteArray(privateKey),
            peerPublicKey: toByteArray(peerPublicKey),
          }),
      },
      aead: {
        seal: (cipher, key, nonce, aad, plaintext) =>
          rpcCall('crypto.aeadSeal', {
            cipher: String(cipher),
            key: toByteArray(key),
            nonce: toByteArray(nonce),
            aad: toByteArray(aad),
            plaintext: toByteArray(plaintext),
          }),
        open: (cipher, key, nonce, aad, ciphertext) =>
          rpcCall('crypto.aeadOpen', {
            cipher: String(cipher),
            key: toByteArray(key),
            nonce: toByteArray(nonce),
            aad: toByteArray(aad),
            ciphertext: toByteArray(ciphertext),
          }),
      },
      srp6a: {
        start: async (username, password) => {
          const r = await rpcCall('crypto.srp6aStart', {
            username: String(username),
            password: String(password),
          });
          return { sessionId: r.sessionId, publicA: new Uint8Array(r.publicA) };
        },
        computeProof: async (sessionId, salt, serverPublicB) => {
          const r = await rpcCall('crypto.srp6aComputeProof', {
            sessionId: String(sessionId),
            salt: toByteArray(salt),
            serverPublicB: toByteArray(serverPublicB),
          });
          return {
            sessionKey: new Uint8Array(r.sessionKey),
            clientProof: new Uint8Array(r.clientProof),
            expectedServerProof: new Uint8Array(r.expectedServerProof),
          };
        },
        verifyServerProof: (sessionId, serverProof) =>
          rpcCall('crypto.srp6aVerifyServerProof', {
            sessionId: String(sessionId),
            serverProof: toByteArray(serverProof),
          }),
      },
    },
    hid: {
      enumerate: () => rpcCall('hid.enumerate', {}),
      open: async (path, opts = {}) => {
        const handleId = await rpcCall('hid.open', { path: String(path), writable: !!(opts && opts.writable) });
        return {
          read: (timeoutMs = 1000) => rpcCall('hid.read', { handleId, timeoutMs: Number(timeoutMs) }),
          write: (report) => rpcCall('hid.write', { handleId, report: toByteArray(report) }),
          getFeatureReport: (reportId, length) =>
            rpcCall('hid.getFeatureReport', { handleId, reportId: Number(reportId), length: Number(length) }),
          sendFeatureReport: (report) =>
            rpcCall('hid.sendFeatureReport', { handleId, report: toByteArray(report) }),
          close: () => rpcCall('hid.close', { handleId }),
        };
      },
    },
    serial: {
      enumerate: () => rpcCall('serial.enumerate', {}),
      open: async (id, opts) => {
        const handleId = await rpcCall('serial.open', {
          id: String(id),
          baudRate: Number((opts && opts.baudRate) || 115200),
        });
        return {
          read: (length, timeoutMs = 1000) =>
            rpcCall('serial.read', { handleId, length: Number(length), timeoutMs: Number(timeoutMs) }),
          write: (data) => rpcCall('serial.write', { handleId, data: toByteArray(data) }),
          close: () => rpcCall('serial.close', { handleId }),
        };
      },
    },
    notify: {
      send: (opts) =>
        rpcCall('notify.send', {
          title: String((opts && opts.title) || ''),
          body: String((opts && opts.body) || ''),
        }),
    },
    mijia: {
      readProperties: (homeId, requests) =>
        rpcCall('mijia.readProperties', {
          homeId: String(homeId),
          requests: Array.isArray(requests) ? requests : [],
        }),
      setProperty: (homeId, did, siid, piid, value, causal) =>
        rpcCall('mijia.setProperty', {
          homeId: String(homeId),
          did: String(did),
          siid: Number(siid),
          piid: Number(piid),
          value,
          causal: causal || (activeServiceCtx ? activeServiceCtx.causal : null),
        }),
      runScene: (homeId, sceneId, causal) =>
        rpcCall('mijia.runScene', {
          homeId: String(homeId),
          sceneId: String(sceneId),
          causal: causal || (activeServiceCtx ? activeServiceCtx.causal : null),
        }),
    },
    display: {
      getRefreshRates: () => rpcCall('display.getRefreshRates', {}),
      setRefreshRate: (hz) => rpcCall('display.setRefreshRate', { hz: Number(hz) }),
      listMonitors: () => rpcCall('display.listMonitors', {}),
      getBrightness: (monitorId) => rpcCall('display.getBrightness', { monitorId: String(monitorId) }),
      setBrightness: (monitorId, value) =>
        rpcCall('display.setBrightness', { monitorId: String(monitorId), value: Number(value) }),
      getInputSource: (monitorId) => rpcCall('display.getInputSource', { monitorId: String(monitorId) }),
      setInputSource: (monitorId, code) =>
        rpcCall('display.setInputSource', { monitorId: String(monitorId), code: Number(code) }),
    },
    hardware: {
      display: {
        getRefreshRates: () => rpcCall('display.getRefreshRates', {}),
        setRefreshRate: (hz) => rpcCall('display.setRefreshRate', { hz: Number(hz) }),
        listMonitors: () => rpcCall('display.listMonitors', {}),
        getBrightness: (monitorId) => rpcCall('display.getBrightness', { monitorId: String(monitorId) }),
        setBrightness: (monitorId, value) =>
          rpcCall('display.setBrightness', { monitorId: String(monitorId), value: Number(value) }),
        getInputSource: (monitorId) => rpcCall('display.getInputSource', { monitorId: String(monitorId) }),
        setInputSource: (monitorId, code) =>
          rpcCall('display.setInputSource', { monitorId: String(monitorId), code: Number(code) }),
      },
      status: () => rpcCall('hardware.status', {}),
      listGpus: () => rpcCall('hardware.listGpus', {}),
      acquireLease: (bus, physicalId) =>
        rpcCall('hardware.acquireLease', { bus: String(bus), physicalId: String(physicalId) }),
      heartbeatLease: (leaseId) => rpcCall('hardware.heartbeatLease', { leaseId: String(leaseId) }),
      releaseLease: (leaseId) => rpcCall('hardware.releaseLease', { leaseId: String(leaseId) }),
      setGpuPower: (leaseId, watts) =>
        rpcCall('hardware.setGpuPower', { leaseId: String(leaseId), watts: Number(watts) }),
      setGpuTempLimit: (leaseId, celsius) =>
        rpcCall('hardware.setGpuTempLimit', { leaseId: String(leaseId), celsius: Number(celsius) }),
      setGpuFan: (leaseId, fan, mode, percent) =>
        rpcCall('hardware.setGpuFan', {
          leaseId: String(leaseId),
          fan: Number(fan),
          mode: String(mode),
          percent: percent === undefined || percent === null ? null : Number(percent),
        }),
      setMotherboardPwm: (leaseId, chipId, channel, percent) =>
        rpcCall('hardware.setMotherboardPwm', {
          leaseId: String(leaseId),
          chipId: String(chipId),
          channel: Number(channel),
          percent: Number(percent),
        }),
      wmiWrite: (leaseId, namespace, channel, value) =>
        rpcCall('hardware.wmiWrite', {
          leaseId: String(leaseId),
          namespace: String(namespace),
          channel: String(channel),
          value,
        }),
    },
    storage: {
      get: (key) => rpcCall('storage.get', { key: String(key) }),
      set: (key, value) => rpcCall('storage.set', { key: String(key), value }),
      delete: (key) => rpcCall('storage.delete', { key: String(key) }),
      getSecret: (key) => rpcCall('storage.getSecret', { key: String(key) }),
      setSecret: (key, value) => rpcCall('storage.setSecret', { key: String(key), value: String(value) }),
      deleteSecret: (key) => rpcCall('storage.deleteSecret', { key: String(key) }),
    },
    files: {
      readChunk: (handleId, offset, length) =>
        new Promise((resolve, reject) => {
          const id = nextRpcId++;
          pendingRpc.set(id, { resolve, reject });
          const ack = JSON.parse(hostFileReadChunk(
            id,
            String(handleId),
            Number(offset),
            Number(length)
          ));
          if (!ack.ok) {
            pendingRpc.delete(id);
            reject(makeError(ack.code, ack.message));
          }
        }),
      close: (handleId) => rpcCall('files.close', { handleId: String(handleId) }),
      release: (handleId) => rpcCall('files.close', { handleId: String(handleId) }),
    },
    scheduler: {
      setInterval: (fn, intervalMs) => {
        const id = g.setInterval(fn, Math.max(50, Number(intervalMs) || 50));
        return { dispose: () => g.clearInterval(id) };
      },
      setTimeout: (fn, delayMs) => {
        const id = g.setTimeout(fn, Math.max(0, Number(delayMs) || 0));
        return { dispose: () => g.clearTimeout(id) };
      },
    },
    log: {
      debug: (msg, fields) => hostLog('debug', String(msg), fields ? JSON.stringify(fields) : null),
      info: (msg, fields) => hostLog('info', String(msg), fields ? JSON.stringify(fields) : null),
      warn: (msg, fields) => hostLog('warn', String(msg), fields ? JSON.stringify(fields) : null),
      error: (msg, fields) => hostLog('error', String(msg), fields ? JSON.stringify(fields) : null),
    },
    onDispose: (cleanup) => {
      if (typeof cleanup === 'function') disposeHooks.push(cleanup);
      return {
        dispose: () => {
          const idx = disposeHooks.indexOf(cleanup);
          if (idx >= 0) disposeHooks.splice(idx, 1);
        },
      };
    },
  };

  let pluginRef = null;
  let pluginSet = false;
  let bootOutcome = null;
  let disposeSettled = true;
  // Encode each result during the budgeted JS turn. Drain only primitive
  // strings, so one cyclic result or throwing toJSON cannot discard a batch.
  const actionOutcomes = [];
  const encodeOutcome = JSON.stringify;
  const appendOutcome = Array.prototype.push.bind(actionOutcomes);
  const joinOutcomes = Array.prototype.join.bind(actionOutcomes);
  const settleAction = (outcome) => {
    const id = outcome.id;
    let json;
    try {
      json = encodeOutcome(outcome);
      if (typeof json !== 'string') throw new Error();
    } catch {
      json = '{"ok":false,"error":"Invalid plugin result"}';
    }
    appendOutcome('[' + id + ',' + encodeOutcome(json) + ']');
  };

  defineProtectedHook('__mijiaSetPlugin', (obj) => {
    if (!pluginSet) {
      pluginSet = true;
      pluginRef = obj;
    }
  });

  defineProtectedHook('__mijiaInvokeSetup', () => {
    const plugin = pluginRef;
    if (!plugin || typeof plugin.setup !== 'function') {
      bootOutcome = JSON.stringify({ ok: false, error: 'Plugin entry must export setup(ctx).' });
      return Promise.resolve();
    }
    return Promise.resolve()
      .then(() => plugin.setup(ctx))
      .then(() => { bootOutcome = JSON.stringify({ ok: true }); })
      .catch((err) => {
        const msg = err
          ? (err.code ? `[${err.code}] ` : '') + (err.message || String(err)) + (err.stack ? `\n${err.stack}` : '')
          : String(err);
        bootOutcome = JSON.stringify({ ok: false, error: msg });
      });
  });

  defineProtectedHook('__mijiaTakeBootOutcome', () => {
    const out = bootOutcome;
    bootOutcome = null;
    return out;
  });

  const trackAction = (id, promise) => {
    Promise.resolve(promise)
      .then((value) => settleAction({ id, ok: true, value: value === undefined ? null : value }))
      .catch((err) => settleAction({
        id,
        ok: false,
        code: (err && err.code) || 'PLUGIN_ERROR',
        error: (err && err.message) || String(err),
      }));
  };

  defineProtectedHook('__mijiaDispatchServiceInvoke', (id, reqJson) => {
    const req = JSON.parse(reqJson);
    const methods = providedServices.get(req.serviceName);
    const fn = methods && methods[req.method];
    if (typeof fn !== 'function') {
      settleAction({
        id,
        ok: false,
        code: 'INVALID_PARAMS',
        error: `Service '${req.serviceName}' does not expose method '${req.method}'.`,
      });
      return;
    }
    const prevCtx = activeServiceCtx;
    activeServiceCtx = { callStack: req.callStack || [], causal: req.causal || null };
    try {
      const meta = { callerPluginId: req.callerPluginId, causal: req.causal };
      const out = fn(req.params, meta);
      trackAction(id, out);
    } catch (err) {
      settleAction({
        id,
        ok: false,
        code: (err && err.code) || 'SERVICE_ERROR',
        error: (err && err.message) || String(err),
      });
    } finally {
      activeServiceCtx = prevCtx;
    }
  });

  defineProtectedHook('__mijiaDispatchCardAction', (id, payloadJson) => {
    const plugin = pluginRef;
    if (!plugin || typeof plugin.onCardAction !== 'function') {
      settleAction({ id, ok: false, error: 'Plugin does not implement onCardAction.' });
      return;
    }
    trackAction(id, Promise.resolve().then(() => plugin.onCardAction(JSON.parse(payloadJson))));
  });

  defineProtectedHook('__mijiaDispatchBlockAction', (id, payloadJson) => {
    const plugin = pluginRef;
    if (!plugin || typeof plugin.onBlockAction !== 'function') {
      settleAction({ id, ok: false, error: 'Plugin does not implement onBlockAction.' });
      return;
    }
    trackAction(id, Promise.resolve().then(() => plugin.onBlockAction(JSON.parse(payloadJson))));
  });

  defineProtectedHook('__mijiaDispatchRenderDetail', (id, deviceId) => {
    const plugin = pluginRef;
    if (!plugin || typeof plugin.renderDetail !== 'function') {
      settleAction({ id, ok: true, value: [] });
      return;
    }
    trackAction(id, Promise.resolve().then(() => plugin.renderDetail(deviceId)));
  });

  defineProtectedHook('__mijiaDrainActionOutcomes', () => {
    if (!actionOutcomes.length) return null;
    const payload = '[' + joinOutcomes(',') + ']';
    actionOutcomes.length = 0;
    return payload;
  });

  defineProtectedHook('__mijiaRunDispose', (skipHostCancel = false) => {
    for (const id of [...timers.keys()]) {
      timers.delete(id);
      if (!skipHostCancel) {
        hostCancelTimer(id);
      }
    }
    const pendingPromises = [];
    for (const fn of disposeHooks.splice(0, disposeHooks.length).reverse()) {
      try {
        const ret = fn();
        if (ret && typeof ret.then === 'function') {
          pendingPromises.push(Promise.resolve(ret).catch(() => {}));
        }
      } catch (_) {}
    }
    if (pendingPromises.length === 0) {
      disposeSettled = true;
      bleNotifyHandlers.clear();
      providedServices.clear();
      serviceHandles.clear();
      tcpDataHandlers.clear();
      aeadFrameHandlers.clear();
      mqttMessageHandlers.clear();
    } else {
      disposeSettled = false;
      Promise.allSettled(pendingPromises).finally(() => {
        disposeSettled = true;
        bleNotifyHandlers.clear();
        providedServices.clear();
        serviceHandles.clear();
        tcpDataHandlers.clear();
        aeadFrameHandlers.clear();
        mqttMessageHandlers.clear();
      });
    }
  });

  defineProtectedHook('__mijiaIsDisposeSettled', () => disposeSettled);
})();
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_v3::{
        backend::{MockBleNotification, MockBleWriteRule, MockFixtureData, MockPluginBackend},
        manifest::{
            BlePermission, PackageKind, PermissionsSpec, PlatformSelector, RuntimeSpec,
            TargetPlatform,
        },
        transports::{BlePeripheralInfo, TelemetryReading},
    };
    use std::collections::BTreeMap;

    fn test_manifest(id: &str) -> PluginManifestV3 {
        PluginManifestV3 {
            api_version: 3,
            id: id.into(),
            name: "Test Plugin".into(),
            version: "1.0.0".into(),
            description: None,
            author: None,
            homepage: None,
            license: Some("MIT".into()),
            min_host: "0.1.10".into(),
            icon: None,
            platforms: vec![PlatformSelector::Windows],
            runtime: RuntimeSpec::Js {
                entry: "dist/index.mjs".into(),
            },
            permissions: PermissionsSpec {
                ble: Some(BlePermission::Enabled(true)),
                telemetry: true,
                storage: true,
                ..Default::default()
            },
            optional_permissions: PermissionsSpec::default(),
        }
    }

    #[tokio::test]
    async fn js_plugin_end_to_end_ble_uint8_telemetry_storage_and_zero_leak_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist")).unwrap();
        fs::write(
            dir.path().join("dist/index.mjs"),
            r#"
            let conn = null;
            export default {
              async setup(ctx) {
                const encoded = new TextEncoder().encode('hello');
                const decoded = new TextDecoder().decode(encoded);
                const u = new URL('https://example.invalid/path?a=1');
                if (decoded !== 'hello' || u.searchParams.get('a') !== '1' || atob(btoa('ok')) !== 'ok') {
                  throw new Error('polyfill failed');
                }
                await ctx.storage.set('boot', { ok: true });
                const stored = await ctx.storage.get('boot');
                if (!stored || !stored.ok) throw new Error('storage failed');

                const tel = await ctx.telemetry.read(['cpuTemperature']);
                ctx.devices.register({
                  deviceId: 'cooler',
                  name: 'Mock Cooler',
                  category: 'cooler',
                  riskTier: 'L1',
                  properties: {
                    rpm: { label: '转速', valueType: 'integer', unit: 'rpm', min: 0, max: 5000, readable: true, writable: false },
                    cpuTemp: { label: 'CPU', valueType: 'integer', unit: '°C', readable: true, writable: false }
                  },
                  actions: {},
                  card: {
                    subtitle: [
                      { literal: '已连接' },
                      { prop: 'rpm', suffix: ' rpm' },
                      { prop: 'cpuTemp', prefix: 'CPU ', suffix: '°C' }
                    ],
                    activeProp: 'rpm',
                    shortcut: { kind: 'action', action: 'boost' }
                  }
                });

                const devs = await ctx.ble.scan();
                conn = await ctx.ble.connect(devs[0].id);
                await conn.onNotify('fff0', 'fff1', (bytes) => {
                  if (!(bytes instanceof Uint8Array)) throw new Error('expected Uint8Array');
                  const rpm = bytes[0] | (bytes[1] << 8);
                  ctx.devices.publishState('cooler', {
                    connection: 'connected',
                    properties: { rpm, cpuTemp: tel.cpuTemperature.value }
                  });
                });
                ctx.scheduler.setInterval(() => {}, 100);
              },
              async onCardAction(ev) {
                if (ev.action === 'boost' && conn) {
                  await conn.write('fff0', 'fff2', new Uint8Array([0x5a, 0xa5, 0x08]));
                }
              }
            };
            "#,
        )
        .unwrap();

        let mut telemetry = BTreeMap::new();
        telemetry.insert(
            "cpuTemperature".into(),
            TelemetryReading {
                metric: "cpuTemperature".into(),
                value: 62,
                source: "mock".into(),
            },
        );
        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData {
            ble_devices: vec![BlePeripheralInfo {
                id: "ble-bs2".into(),
                name: "FlyDigi BS2PRO".into(),
                connected: true,
                battery: None,
                low_energy: true,
                paired: true,
            }],
            ble_initial_notifications: vec![MockBleNotification {
                service_uuid: "fff0".into(),
                characteristic_uuid: "fff1".into(),
                payload_hex: "6009".into(), // 2400 LE
                delay_ms: 0,
            }],
            ble_write_rules: vec![MockBleWriteRule {
                service_uuid: "fff0".into(),
                characteristic_uuid: "fff2".into(),
                match_prefix_hex: Some("5aa508".into()),
                emit_notifications: vec![MockBleNotification {
                    service_uuid: "fff0".into(),
                    characteristic_uuid: "fff1".into(),
                    payload_hex: "b80b".into(), // 3000 LE
                    delay_ms: 0,
                }],
            }],
            telemetry,
            ..Default::default()
        }));

        let registry = Arc::new(DeviceStateRegistry::new());
        let deltas = Arc::new(Mutex::new(Vec::new()));
        let d_sink = deltas.clone();
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");

        let handle = spawn_js_plugin(
            test_manifest("demo.ble-cooler"),
            dir.path().to_path_buf(),
            host,
            backend.clone(),
            registry.clone(),
            Arc::new(move |d| d_sink.lock().unwrap().push(d)),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        // Wait briefly for initial BLE notify to flow into single-source-of-truth registry.
        for _ in 0..40 {
            if registry
                .card_snapshot("@plugin:demo.ble-cooler:cooler")
                .is_some_and(|c| c.subtitle == "已连接 | 2400 rpm | CPU 62°C")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        assert_eq!(
            registry
                .card_snapshot("@plugin:demo.ble-cooler:cooler")
                .unwrap()
                .subtitle,
            "已连接 | 2400 rpm | CPU 62°C"
        );

        // Trigger onCardAction -> writes Uint8Array -> receives 3000 rpm notify!
        handle
            .dispatch_card_action(CardActionPayload {
                device_id: "cooler".into(),
                action: "boost".into(),
                value: None,
            })
            .await
            .unwrap();
        for _ in 0..40 {
            if registry
                .card_snapshot("@plugin:demo.ble-cooler:cooler")
                .is_some_and(|c| c.subtitle == "已连接 | 3000 rpm | CPU 62°C")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        assert_eq!(
            registry
                .card_snapshot("@plugin:demo.ble-cooler:cooler")
                .unwrap()
                .subtitle,
            "已连接 | 3000 rpm | CPU 62°C"
        );
        assert_eq!(backend.recorded_writes().len(), 1);
        assert_eq!(backend.recorded_writes()[0].payload_hex, "5aa508");

        // Shutdown must leave ZERO leaks across EffectScope, BLE backend, and DeviceStateRegistry!
        let snap = handle.shutdown().await;
        assert!(snap.is_zero_leaks(), "expected zero leaks, got {snap:?}");
        assert_eq!(backend.active_connection_count(), 0);
        assert_eq!(backend.active_subscription_count(), 0);
        assert!(registry.all_cards().is_empty());
    }

    #[tokio::test]
    async fn invalid_results_are_isolated_and_disposal_stays_bounded() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist")).unwrap();
        fs::write(dir.path().join("dist/index.mjs"), r#"
            export default {
              setup() {},
              renderDetail(id) {
                if (id === 'cycle') { const a = {}; a.a = a; return a; }
                if (id === 'big') return 1n;
                if (id === 'throw') return { toJSON() { throw Error('bad'); } };
                return [42];
              }
            };"#).unwrap();
        let handle = spawn_js_plugin(
            test_manifest("demo.bad-results"), dir.path().to_path_buf(),
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10"),
            Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default())),
            Arc::new(DeviceStateRegistry::new()), Arc::new(|_| {}), Arc::new(|_, _| {}),
        ).await.unwrap();
        for id in ["cycle", "big", "throw"] {
            let (invalid, valid) = tokio::join!(handle.render_detail(id.into()), handle.render_detail("ok".into()));
            assert_eq!(invalid.unwrap_err(), "Invalid plugin result");
            assert_eq!(valid.unwrap(), json!([42]));
        }
        assert!(handle.shutdown().await.is_zero_leaks());
    }

    #[tokio::test]
    async fn infinite_loop_interrupts_without_blocking_main_tokio_pool() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist")).unwrap();
        fs::write(
            dir.path().join("dist/index.mjs"),
            r#"
            export default {
              setup() {
                while (true) {}
              }
            };
            "#,
        )
        .unwrap();

        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        let registry = Arc::new(DeviceStateRegistry::new());
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");

        // Prove main Tokio pool remains responsive while plugin infinite loop runs on its own OS thread.
        let main_ping = tokio::spawn(async {
            let start = Instant::now();
            tokio::time::sleep(Duration::from_millis(50)).await;
            start.elapsed()
        });
        let plugin_boot = spawn_js_plugin(
            test_manifest("demo.infinite-loop"),
            dir.path().to_path_buf(),
            host,
            backend,
            registry,
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        );
        let (ping_elapsed, boot_res) = tokio::join!(main_ping, plugin_boot);
        assert!(
            ping_elapsed.unwrap() < Duration::from_millis(250),
            "main Tokio pool must NOT be starved by plugin infinite loop"
        );
        assert!(boot_res.is_err(), "infinite loop must be interrupted by 500ms budget");
    }

    #[tokio::test]
    async fn microtask_storm_trips_circuit_breaker_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist")).unwrap();
        fs::write(
            dir.path().join("dist/index.mjs"),
            r#"
            export default {
              setup(ctx) {
                ctx.devices.register({
                  deviceId: 'storm',
                  name: 'Storm',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {},
                  actions: {},
                  card: { subtitle: [{ literal: 'ok' }] }
                });
              },
              onCardAction() {
                function flood() { Promise.resolve().then(flood); }
                flood();
              }
            };
            "#,
        )
        .unwrap();

        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        let registry = Arc::new(DeviceStateRegistry::new());
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");
        let handle = spawn_js_plugin(
            test_manifest("demo.storm"),
            dir.path().to_path_buf(),
            host,
            backend,
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        // Trigger 5 consecutive microtask storms -> must trip CircuitOpen!
        for _ in 0..5 {
            let _ = handle
                .dispatch_card_action(CardActionPayload {
                    device_id: "storm".into(),
                    action: "go".into(),
                    value: None,
                })
                .await;
        }
        for _ in 0..40 {
            if matches!(handle.status(), PluginRuntimeStatus::Faulted { .. }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(matches!(
            handle.status(),
            PluginRuntimeStatus::Faulted {
                code: PluginV3ErrorCode::CircuitOpen,
                ..
            }
        ));
        let snap = handle.shutdown().await;
        assert!(snap.is_zero_leaks());
        assert!(registry.all_cards().is_empty());
    }

    #[tokio::test]
    async fn enforces_ble_service_uuid_whitelist_and_blocks_hid_input_characteristics() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist")).unwrap();
        fs::write(
            dir.path().join("dist/index.mjs"),
            r#"
            export default {
              async setup(ctx) {
                const conn = await ctx.ble.connect('ble://dev-1');
                let deniedUndeclared = false;
                let deniedHidChar = false;
                try {
                  await conn.write('0000180f-0000-1000-8000-00805f9b34fb', '00002a19-0000-1000-8000-00805f9b34fb', new Uint8Array([1]));
                } catch (e) {
                  deniedUndeclared = String(e).includes('白名单') || e.code === 'PERMISSION_DENIED';
                }
                try {
                  await conn.write('0000fff0-0000-1000-8000-00805f9b34fb', '00002a4d-0000-1000-8000-00805f9b34fb', new Uint8Array([1]));
                } catch (e) {
                  deniedHidChar = String(e).includes('HID') || e.code === 'PERMISSION_DENIED';
                }
                await conn.write('0000fff0-0000-1000-8000-00805f9b34fb', '0000fff2-0000-1000-8000-00805f9b34fb', new Uint8Array([0x5a, 0xa5]));
                ctx.devices.register({
                  deviceId: 'guard',
                  name: 'BLE Guard',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {
                    ok: { label: 'OK', valueType: 'boolean', readable: true, writable: false }
                  },
                  actions: {},
                  card: { subtitle: [{ prop: 'ok' }] }
                });
                ctx.devices.publishState('guard', {
                  connection: 'connected',
                  properties: { ok: deniedUndeclared && deniedHidChar }
                });
              }
            };
            "#,
        )
        .unwrap();

        let fixture = MockFixtureData {
            ble_devices: vec![crate::plugin_v3::transports::BlePeripheralInfo {
                id: "ble://dev-1".into(),
                name: "Test".into(),
                connected: true,
                battery: None,
                low_energy: true,
                paired: true,
            }],
            ..Default::default()
        };
        let backend = Arc::new(MockPluginBackend::from_fixture(fixture));
        let registry = Arc::new(DeviceStateRegistry::new());
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");

        let mut manifest = test_manifest("demo.ble-guard");
        manifest.permissions.ble = Some(BlePermission::Scoped {
            service_uuids: vec!["0000fff0-0000-1000-8000-00805f9b34fb".into()],
            name_prefixes: vec![],
        });
        let handle = spawn_js_plugin(
            manifest,
            dir.path().to_path_buf(),
            host,
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        let card = registry.card_snapshot("@plugin:demo.ble-guard:guard").unwrap();
        assert_eq!(card.subtitle, "开");
        assert_eq!(backend.recorded_writes().len(), 1);
        assert_eq!(backend.recorded_writes()[0].payload_hex, "5aa5");
        let snap = handle.shutdown().await;
        assert!(snap.is_zero_leaks());
    }

    #[tokio::test]
    async fn scoped_file_handles_read_chunks_deny_cross_plugin_and_zero_leak_on_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist")).unwrap();
        let payload_file = dir.path().join("ota.bin");
        fs::write(&payload_file, b"HELLO_SCOPED_FILE_V3").unwrap();
        let foreign_file = dir.path().join("foreign.bin");
        fs::write(&foreign_file, b"SECRET_OTHER_PLUGIN").unwrap();

        fs::write(
            dir.path().join("dist/index.mjs"),
            r#"
            let ctxRef = null;
            export default {
              async setup(ctx) {
                ctxRef = ctx;
                ctx.devices.register({
                  deviceId: 'dev',
                  name: 'File Reader',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {
                    chunkText: { label: '片段', valueType: 'string', readable: true, writable: false },
                  },
                  actions: {},
                  card: { subtitle: [{ prop: 'chunkText' }] }
                });
              },
              async onBlockAction(event) {
                if (event.action === 'readOwn') {
                  const chunk = await ctxRef.files.readChunk(event.value.handleId, 6, 6);
                  if (!(chunk instanceof Uint8Array)) throw new Error('expected Uint8Array');
                  const text = new TextDecoder().decode(chunk);
                  ctxRef.devices.publishState('dev', { connection: 'connected', properties: { chunkText: text } });
                  await ctxRef.files.close(event.value.handleId);
                } else if (event.action === 'readForeign') {
                  await ctxRef.files.readChunk(event.value.handleId, 0, 4);
                }
              }
            };
            "#,
        )
        .unwrap();

        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        let registry = Arc::new(DeviceStateRegistry::new());
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, "0.1.10");

        let mut files_manifest = test_manifest("demo.files");
        files_manifest.permissions.files = Some(super::super::manifest::FilesPermission::Enabled(true));
        let handle = spawn_js_plugin(
            files_manifest,
            dir.path().to_path_buf(),
            host,
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        // Open own handle + foreign handle + an unclosed handle (to verify shutdown cleanup)
        let own_meta = backend
            .file_open_scoped("demo.files", &payload_file, &[".bin".into()], 1024)
            .unwrap();
        assert!(handle.register_file_handle(own_meta.handle_id.clone()));

        let unclosed_meta = backend
            .file_open_scoped("demo.files", &payload_file, &[".bin".into()], 1024)
            .unwrap();
        assert!(handle.register_file_handle(unclosed_meta.handle_id.clone()));

        let foreign_meta = backend
            .file_open_scoped("other.plugin", &foreign_file, &[".bin".into()], 1024)
            .unwrap();

        // Oversized file must be rejected
        assert_eq!(
            backend
                .file_open_scoped("demo.files", &payload_file, &[".bin".into()], 4)
                .unwrap_err()
                .code,
            "INVALID_PARAMS"
        );

        // Reading own handle works and closes it (leaving 1 unclosed handle)
        handle
            .dispatch_block_action(BlockActionPayload {
                device_id: "dev".into(),
                block_id: "fp".into(),
                action: "readOwn".into(),
                value: Some(json!({ "handleId": own_meta.handle_id })),
                file_handle: Some(own_meta.clone()),
            })
            .await
            .unwrap();
        let card = registry.card_snapshot("@plugin:demo.files:dev").unwrap();
        assert_eq!(card.subtitle, "SCOPED");
        assert_eq!(handle.scope_snapshot().file_handles, 1);

        // Reading foreign handle must be rejected with PERMISSION_DENIED
        let cross_err = handle
            .dispatch_block_action(BlockActionPayload {
                device_id: "dev".into(),
                block_id: "fp".into(),
                action: "readForeign".into(),
                value: Some(json!({ "handleId": foreign_meta.handle_id })),
                file_handle: Some(foreign_meta.clone()),
            })
            .await
            .unwrap_err();
        assert!(
            cross_err.contains("无权访问") || cross_err.contains("PERMISSION_DENIED"),
            "unexpected cross-plugin error: {cross_err}"
        );

        // Shutdown must deterministically release the remaining unclosed handle to zero leaks
        let snap = handle.shutdown().await;
        assert_eq!(snap.file_handles, 0);
        assert!(snap.is_zero_leaks());
        assert_eq!(backend.active_file_handle_count("demo.files"), 0);
        // Foreign plugin's handle must remain unaffected
        assert_eq!(backend.active_file_handle_count("other.plugin"), 1);
    }

    #[tokio::test]
    async fn l1_display_and_l2_hardware_enforce_lease_conflict_and_zero_leak_restore() {
        use crate::plugin_v3::{
            hardware_l2::{HardwareBounds, HardwareGpuInfo},
            manifest::HardwarePermissions,
            transports::{
                DisplayBrightnessInfo, DisplayInputSourceInfo, DisplayMonitorInfo,
                DisplayRefreshSnapshot,
            },
        };

        let dir_a = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_a.path().join("dist")).unwrap();
        fs::write(
            dir_a.path().join("dist/index.mjs"),
            r#"
            let gpuLease = null;
            let gpuPhys = null;
            export default {
              async setup(ctx) {
                const rates = await ctx.display.getRefreshRates();
                await ctx.display.setRefreshRate(144);
                const mons = await ctx.display.listMonitors();
                const m0 = mons[0];
                await ctx.display.setBrightness(m0.id, 75);
                await ctx.display.setInputSource(m0.id, 17);

                const gpus = await ctx.hardware.listGpus();
                gpuPhys = gpus[0].physicalId;
                const receipt = await ctx.hardware.acquireLease('gpu', gpuPhys);
                gpuLease = receipt.leaseId;
                await ctx.hardware.heartbeatLease(gpuLease);
                await ctx.hardware.setGpuPower(gpuLease, 280);
                await ctx.hardware.setGpuFan(gpuLease, 0, 'manual', 65);

                ctx.devices.register({
                  deviceId: 'rig',
                  name: '测试主机',
                  category: 'pc-hardware',
                  riskTier: 'L2',
                  properties: {
                    summary: { label: '状态', valueType: 'string', readable: true, writable: false }
                  },
                  actions: {},
                  card: { subtitle: [{ prop: 'summary' }] }
                });
                ctx.devices.publishState('rig', {
                  connection: 'connected',
                  properties: { summary: `${rates.currentHz}->144Hz|280W|65%` }
                });
              }
            };
            "#,
        )
        .unwrap();

        let dir_b = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_b.path().join("dist")).unwrap();
        fs::write(
            dir_b.path().join("dist/index.mjs"),
            r#"
            export default {
              async setup(ctx) {
                const gpus = await ctx.hardware.listGpus();
                // Attempting to acquire the GPU already leased by plugin A must throw LEASE_CONFLICT!
                await ctx.hardware.acquireLease('gpu', gpus[0].physicalId);
              }
            };
            "#,
        )
        .unwrap();

        let mut manifest_a = test_manifest("demo.hw.a");
        manifest_a.permissions = PermissionsSpec {
            hardware: Some(HardwarePermissions {
                display: true,
                gpu: true,
                fans: true,
                wmi: false,
            }),
            storage: true,
            ..Default::default()
        };
        let mut manifest_b = manifest_a.clone();
        manifest_b.id = "demo.hw.b".into();

        let fixture = MockFixtureData {
            display_refresh: Some(DisplayRefreshSnapshot {
                current_hz: 60,
                rates_hz: vec![60, 120, 144],
            }),
            display_monitors: vec![DisplayMonitorInfo {
                id: "display-1".into(),
                name: "Mock Monitor".into(),
                primary: true,
                supports_brightness: true,
                brightness: Some(DisplayBrightnessInfo {
                    current: 50,
                    min: 0,
                    max: 100,
                }),
                input_source: Some(DisplayInputSourceInfo {
                    current: 15,
                    supported: vec![15, 17, 18],
                }),
            }],
            hardware_gpus: vec![HardwareGpuInfo {
                physical_id: "pci:0000:01:00.0:GPU-MOCK-1".into(),
                vendor: "nvidia".into(),
                pci: "0000:01:00.0".into(),
                uuid: "GPU-MOCK-1".into(),
                name: "Mock RTX".into(),
                power_bounds: Some(HardwareBounds {
                    min: 100,
                    max: 350,
                    step: 5,
                    current: 300,
                }),
                temp_limit_bounds: Some(HardwareBounds {
                    min: 65,
                    max: 90,
                    step: 1,
                    current: 83,
                }),
                fan_count: 1,
                fan_bounds: Some(HardwareBounds {
                    min: 25,
                    max: 100,
                    step: 1,
                    current: 40,
                }),
                temperature_c: Some(64),
                hotspot_c: Some(76),
                power_watts: Some(180),
                fan_percent: Some(40),
                fan_manual: Some(false),
            }],
            ..Default::default()
        };

        let backend = Arc::new(MockPluginBackend::from_fixture(fixture));
        let registry = Arc::new(DeviceStateRegistry::new());
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");

        let handle_a = spawn_js_plugin(
            manifest_a,
            dir_a.path().to_path_buf(),
            host.clone(),
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        assert_eq!(
            registry.card_snapshot("@plugin:demo.hw.a:rig").unwrap().subtitle,
            "60->144Hz|280W|65%"
        );
        assert_eq!(handle_a.scope_snapshot().hardware_leases, 1);
        assert_eq!(backend.active_hardware_lease_count_for_plugin("demo.hw.a"), 1);
        assert_eq!(backend.recorded_display_writes().len(), 3);
        assert_eq!(backend.recorded_hardware_writes().len(), 2);

        // Plugin B attempting to steal the leased GPU must fail with LEASE_CONFLICT!
        let err_b = spawn_js_plugin(
            manifest_b.clone(),
            dir_b.path().to_path_buf(),
            host.clone(),
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .err()
        .expect("conflicting L2 hardware lease MUST be rejected");
        assert!(
            err_b.contains("独占控制") || err_b.contains("LEASE_CONFLICT"),
            "unexpected lease conflict error: {err_b}"
        );

        // Shutting down plugin A deterministically releases the L2 lease, restores GPU fan auto,
        // and leaves EffectScope at zero leaks (including hardware_leases == 0).
        let snap_a = handle_a.shutdown().await;
        assert_eq!(snap_a.hardware_leases, 0);
        assert!(snap_a.is_zero_leaks());
        assert_eq!(backend.active_hardware_lease_count_for_plugin("demo.hw.a"), 0);
        let gpus_after = backend.hardware_list_gpus("probe").await.unwrap();
        assert_eq!(gpus_after[0].fan_manual, Some(false));

        // Now plugin B can cleanly acquire the released GPU lease, then shut down with zero leaks!
        let handle_b = spawn_js_plugin(
            manifest_b,
            dir_b.path().to_path_buf(),
            host,
            backend.clone(),
            registry,
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();
        assert_eq!(handle_b.scope_snapshot().hardware_leases, 1);
        let snap_b = handle_b.shutdown().await;
        assert_eq!(snap_b.hardware_leases, 0);
        assert!(snap_b.is_zero_leaks());
        assert_eq!(backend.active_hardware_lease_count_for_plugin("demo.hw.b"), 0);
    }

    #[tokio::test]
    async fn js_cross_plugin_service_seam_rpc_suspension_and_cycle_detection() {
        use crate::plugin_v3::manifest::ServicesPermission;

        let dir_prov = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_prov.path().join("dist")).unwrap();
        fs::write(
            dir_prov.path().join("dist/index.mjs"),
            r#"
            export default {
              setup(ctx) {
                const back = ctx.services.use('demo.consumer.cb', '^1.0.0');
                ctx.services.provide('standard.lighting', '1.2.0', {
                  async setColor(params, meta) {
                    return { applied: params.hex, caller: meta.callerPluginId, hop: meta.causal.hop };
                  },
                  async pingBack(params) {
                    return await back.call('loop', params);
                  },
                });
              },
            };
            "#,
        )
        .unwrap();

        let dir_cons = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_cons.path().join("dist")).unwrap();
        fs::write(
            dir_cons.path().join("dist/index.mjs"),
            r#"
            let light = null;
            const states = [];
            export default {
              async setup(ctx) {
                ctx.services.provide('demo.consumer.cb', '1.0.0', {
                  async loop() { return { unreachable: true }; },
                });
                ctx.devices.register({
                  deviceId: 'sync',
                  name: 'Sync',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {
                    status: { label: '状态', valueType: 'string', readable: true, writable: false },
                  },
                  actions: {},
                  card: { subtitle: [{ prop: 'status' }] },
                });
                light = ctx.services.use('standard.lighting', '^1.0.0');
                light.onStateChange((st) => {
                  states.push(st);
                  ctx.devices.publishState('sync', { properties: { status: `state:${st}:${states.length}` } });
                });
                const res = await light.call('setColor', { hex: '#3366ff' });
                let cycleCode = 'none';
                try {
                  await light.call('pingBack', {});
                } catch (err) {
                  cycleCode = err.code || err.message;
                }
                ctx.devices.publishState('sync', {
                  connection: 'connected',
                  properties: { status: `${res.applied}|${res.caller}|${cycleCode}` },
                });
              },
              async onCardAction() {
                await light.call('setColor', { hex: '#000000' });
              },
            };
            "#,
        )
        .unwrap();

        let mut manifest_prov = test_manifest("demo.provider");
        manifest_prov.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: vec!["standard.lighting".into()],
                consume: vec!["demo.consumer.cb".into()],
            }),
            ..Default::default()
        };
        let mut manifest_cons = test_manifest("demo.consumer");
        manifest_cons.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: vec!["demo.consumer.cb".into()],
                consume: vec!["standard.lighting".into()],
            }),
            ..Default::default()
        };

        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        let registry = Arc::new(DeviceStateRegistry::new());

        let h_prov = spawn_js_plugin(
            manifest_prov,
            dir_prov.path().to_path_buf(),
            host.clone(),
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        let h_cons = spawn_js_plugin(
            manifest_cons,
            dir_cons.path().to_path_buf(),
            host,
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        assert_eq!(
            registry.card_snapshot("@plugin:demo.consumer:sync").unwrap().subtitle,
            "#3366ff|demo.consumer|SERVICE_CYCLE_DETECTED"
        );

        // Shut down provider -> consumer must transition to Suspended (onStateChange fired), NOT crash!
        let snap_prov = h_prov.shutdown().await;
        assert!(snap_prov.is_zero_leaks());
        assert_eq!(backend.service_seam().active_counts_for_plugin("demo.provider"), (0, 0));

        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(
            registry.card_snapshot("@plugin:demo.consumer:sync").unwrap().subtitle,
            "state:suspended:1"
        );
        assert!(matches!(h_cons.status(), PluginRuntimeStatus::Running));
        let suspended_err = h_cons
            .dispatch_card_action(CardActionPayload {
                device_id: "sync".into(),
                action: "trigger".into(),
                value: None,
            })
            .await
            .unwrap_err();
        assert!(
            suspended_err.contains("挂起") || suspended_err.contains("SERVICE_SUSPENDED"),
            "expected SERVICE_SUSPENDED error, got: {suspended_err}"
        );

        let snap_cons = h_cons.shutdown().await;
        assert!(snap_cons.is_zero_leaks());
        assert_eq!(backend.service_seam().active_counts_for_plugin("demo.consumer"), (0, 0));
    }

    #[tokio::test]
    async fn phase4_home_assistant_55_devices_coalesced_delta_stress() {
        use crate::plugin_v3::{store::read_manifest_from_dir, CoalescedDeltaBuffer};

        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let plugin_dir = repo_root.join("plugins").join("home-assistant-v3");
        let manifest = read_manifest_from_dir(&plugin_dir).unwrap();
        let fixture_json: Value = serde_json::from_str(
            &fs::read_to_string(plugin_dir.join("fixtures/offline-50-devices.fixture.json"))
                .unwrap(),
        )
        .unwrap();
        let mock: MockFixtureData = serde_json::from_value(fixture_json["mock"].clone()).unwrap();

        let backend = Arc::new(MockPluginBackend::from_fixture(mock));
        let registry = Arc::new(DeviceStateRegistry::new());
        let buffer = Arc::new(Mutex::new(CoalescedDeltaBuffer::default()));
        let delta_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let delta_sink = {
            let b = buffer.clone();
            let c = delta_count.clone();
            Arc::new(move |delta| {
                c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                b.lock().unwrap().push(delta);
            })
        };

        // Run on simulated macOS ARM64 host to prove cross-platform execution + optional capability degradation.
        let mac_host = HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10");
        let handle = spawn_js_plugin(
            manifest,
            plugin_dir,
            mac_host,
            backend.clone(),
            registry.clone(),
            delta_sink,
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        // 55 HA entities + 1 ha-bridge = 56 cards!
        assert_eq!(registry.all_cards().len(), 56);
        assert!(delta_count.load(std::sync::atomic::Ordering::Relaxed) >= 56);
        let coalesced = buffer.lock().unwrap().drain().expect("coalesced delta batch");
        assert!(coalesced.ops.len() >= 56);
        assert!(coalesced.from_revision.unwrap_or(0) <= coalesced.revision);

        // An empty service response must leave the measured 80% unchanged.
        handle
            .dispatch_card_action(CardActionPayload {
                device_id: "ha-light-room_01".into(),
                action: "setBrightness".into(),
                value: Some(json!(35)),
            })
            .await
            .unwrap();
        assert_eq!(
            registry
                .card_snapshot("@plugin:mijia.home-assistant:ha-light-room_01")
                .unwrap()
                .subtitle,
            "开 | 80%"
        );

        let snap = handle.shutdown().await;
        assert!(snap.is_zero_leaks());
        assert_eq!(registry.all_cards().len(), 0);
    }

    #[tokio::test]
    async fn phase4_openrgb_real_loopback_tcp_and_standard_lighting_consumer() {
        use crate::plugin_v3::{
            manifest::{NetLoopbackPermission, NetPermissions, ServicesPermission},
            store::read_manifest_from_dir,
        };
        use tokio::io::AsyncReadExt;
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let received = Arc::new(Mutex::new(Vec::<u8>::new()));
        let rec_srv = received.clone();
        let server_task = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            // Read client name packet + UpdateLEDs packet
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            while tokio::time::Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_millis(200), sock.read(&mut buf)).await {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => {
                        rec_srv.lock().unwrap().extend_from_slice(&buf[..n]);
                        if rec_srv.lock().unwrap().len() >= 180 {
                            break;
                        }
                    }
                    _ => {
                        if rec_srv.lock().unwrap().len() >= 180 {
                            break;
                        }
                    }
                }
            }
        });

        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let openrgb_dir = repo_root.join("plugins").join("openrgb-v3");
        let mut openrgb_manifest = read_manifest_from_dir(&openrgb_dir).unwrap();
        // Point loopback permission at our ephemeral offline mock OpenRGB TCP server port.
        openrgb_manifest.permissions.net = Some(NetPermissions {
            public: None,
            lan: None,
            loopback: Some(NetLoopbackPermission { ports: vec![port] }),
        });

        let mut fixture = MockFixtureData::default();
        fixture.initial_storage.insert("port".into(), json!(port));

        let backend = Arc::new(MockPluginBackend::from_fixture(fixture));
        let registry = Arc::new(DeviceStateRegistry::new());
        let linux_host = HostPlatform::new(TargetPlatform::LinuxX64, PackageKind::Deb, "0.1.10");

        let h_openrgb = spawn_js_plugin(
            openrgb_manifest,
            openrgb_dir,
            linux_host.clone(),
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        // Companion consumer plugin calls `standard.lighting@1.0.0` provided by OpenRGB!
        let dir_consumer = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_consumer.path().join("dist")).unwrap();
        fs::write(
            dir_consumer.path().join("dist/index.mjs"),
            r#"
            export default {
              async setup(ctx) {
                const light = ctx.services.use('standard.lighting', '^1.0.0');
                const res = await light.call('setColor', { hex: '#ff3366' });
                ctx.devices.register({
                  deviceId: 'sync-client',
                  name: 'Lighting Consumer',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {
                    info: { label: '结果', valueType: 'string', readable: true, writable: false }
                  },
                  actions: {},
                  card: { subtitle: [{ prop: 'info' }] }
                });
                ctx.devices.publishState('sync-client', {
                  connection: 'connected',
                  properties: { info: `${res.color}|${res.caller}|pkts=${res.packetsSent}` }
                });
              }
            };
            "#,
        )
        .unwrap();
        let mut consumer_manifest = test_manifest("demo.rgb-consumer");
        consumer_manifest.platforms = vec![PlatformSelector::Linux];
        consumer_manifest.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: Vec::new(),
                consume: vec!["standard.lighting".into()],
            }),
            ..Default::default()
        };

        let h_consumer = spawn_js_plugin(
            consumer_manifest,
            dir_consumer.path().to_path_buf(),
            linux_host,
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        assert_eq!(
            registry
                .card_snapshot("@plugin:demo.rgb-consumer:sync-client")
                .unwrap()
                .subtitle,
            "#ff3366|demo.rgb-consumer|pkts=2"
        );

        server_task.await.unwrap();
        let wire = received.lock().unwrap().clone();
        // First packet: ORGB + dev=0 + pktId=50 (SET_CLIENT_NAME)
        assert_eq!(&wire[0..4], b"ORGB");
        assert_eq!(u32::from_le_bytes([wire[8], wire[9], wire[10], wire[11]]), 50);
        // Second packet: ORGB + dev=0 + pktId=1050 (UPDATE_LEDS)
        let second_off = wire.windows(4).skip(4).position(|w| w == b"ORGB").map(|p| p + 4);
        let off = second_off.expect("expected second ORGB UPDATE_LEDS packet on TCP socket");
        assert_eq!(
            u32::from_le_bytes([wire[off + 8], wire[off + 9], wire[off + 10], wire[off + 11]]),
            1050
        );

        let snap_cons = h_consumer.shutdown().await;
        let snap_rgb = h_openrgb.shutdown().await;
        assert!(snap_cons.is_zero_leaks());
        assert!(snap_rgb.is_zero_leaks());
        assert_eq!(backend.active_net_handle_count("mijia.openrgb"), 0);
        assert_eq!(backend.service_seam().active_counts_for_plugin("mijia.openrgb"), (0, 0));
    }

    #[tokio::test]
    async fn phase4_homekit_hap_ip_srp6a_and_aead_encrypted_stream_js_e2e() {
        use crate::plugin_v3::{
            crypto_ops::srp6a_test_server_handshake,
            manifest::{NetLoopbackPermission, NetPermissions},
            net_security::{hap_encrypt_frames, hap_try_decrypt_frame},
        };
        use ring::aead::{LessSafeKey, UnboundKey, CHACHA20_POLY1305};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let tx_key = [0x33u8; 32];
        let rx_key = [0x44u8; 32];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server_task = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let srv_rx = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &tx_key).unwrap());
            let srv_tx = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &rx_key).unwrap());
            let mut rx_nonce = 0u64;
            let mut tx_nonce = 0u64;
            let mut acc = Vec::new();
            let mut buf = [0u8; 4096];
            let mut received_plain = Vec::new();
            while received_plain.len() < 1600 {
                let n = sock.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                acc.extend_from_slice(&buf[..n]);
                while let Some(plain) = hap_try_decrypt_frame(&srv_rx, &mut rx_nonce, &mut acc).unwrap() {
                    received_plain.extend_from_slice(&plain);
                }
            }
            assert_eq!(received_plain.len(), 1600);
            assert!(rx_nonce >= 2, "1600-byte payload must span >= 2 HAP-1024 chunks");
            let reply = format!("HAP-OK:len={}:chunks={rx_nonce}", received_plain.len());
            let wire = hap_encrypt_frames(&srv_tx, &mut tx_nonce, reply.as_bytes()).unwrap();
            sock.write_all(&wire).await.unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist")).unwrap();
        fs::write(
            dir.path().join("dist/index.mjs"),
            format!(
                r#"
                export default {{
                  async setup(ctx) {{
                    // Step 1: Verify RFC 5054 3072-bit SRP-6a start + Ed25519 + X25519 from QuickJS
                    const srp = await ctx.crypto.srp6a.start('Pair-Setup', '123-45-678');
                    const kp = await ctx.crypto.ed25519.generateKeypair();
                    const sig = await ctx.crypto.ed25519.sign(kp.privateKey, new Uint8Array([1, 2, 3]));
                    const sigOk = await ctx.crypto.ed25519.verify(kp.publicKey, new Uint8Array([1, 2, 3]), sig);
                    if (!sigOk || srp.publicA.length !== 384) throw new Error('crypto check failed');

                    // Step 2: Connect loopback TCP and upgrade to Rust-owned HAP-1024 ChaCha20-Poly1305 AEAD
                    const tcp = await ctx.net.connectTcp('127.0.0.1', {port}, {{ timeoutMs: 3000 }});
                    const txKey = new Uint8Array(32).fill(0x33);
                    const rxKey = new Uint8Array(32).fill(0x44);
                    const stream = await tcp.upgradeAead({{
                      cipher: 'chacha20-poly1305',
                      txKey,
                      rxKey,
                      framing: 'hap-1024',
                    }});

                    const replyPromise = new Promise((resolve) => {{
                      stream.onFrame((plain) => {{
                        resolve(new TextDecoder().decode(plain));
                      }});
                    }});

                    const bigPayload = new Uint8Array(1600).fill(0x41);
                    await stream.send(bigPayload);
                    const reply = await replyPromise;
                    await stream.close();

                    ctx.devices.register({{
                      deviceId: 'hap-lock',
                      name: 'HomeKit HAP-IP',
                      category: 'other',
                      riskTier: 'L1',
                      properties: {{
                        status: {{ label: '状态', valueType: 'string', readable: true, writable: false }},
                      }},
                      actions: {{}},
                      card: {{ subtitle: [{{ prop: 'status' }}] }},
                    }});
                    ctx.devices.publishState('hap-lock', {{
                      connection: 'connected',
                      properties: {{ status: `${{reply}}|srpA=${{srp.publicA.length}}` }},
                    }});
                  }},
                }};
                "#
            ),
        )
        .unwrap();

        // Also validate full mutual SRP-6a proof via the same `SrpSessionStore` used by QuickJS!
        let mut manifest = test_manifest("demo.homekit.hap");
        manifest.permissions = PermissionsSpec {
            crypto: true,
            net: Some(NetPermissions {
                public: None,
                lan: None,
                loopback: Some(NetLoopbackPermission { ports: vec![port] }),
            }),
            ..Default::default()
        };

        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        // Exercise server-side SRP-6a verification helper alongside QuickJS session
        let salt = b"0123456789abcdef";
        let start = backend
            .srp_store()
            .client_start("demo.homekit.hap", "Pair-Setup", "123-45-678")
            .unwrap();
        let (server_b, _, _, _) =
            srp6a_test_server_handshake("Pair-Setup", "123-45-678", salt, &start.public_a, None);
        let proof = backend
            .srp_store()
            .client_compute_proof("demo.homekit.hap", &start.session_id, salt, &server_b)
            .unwrap();
        let (_, _, server_m2, m1_ok) = srp6a_test_server_handshake(
            "Pair-Setup",
            "123-45-678",
            salt,
            &start.public_a,
            Some(&proof.client_proof),
        );
        assert!(m1_ok);
        assert!(backend
            .srp_store()
            .client_verify_server_proof("demo.homekit.hap", &start.session_id, &server_m2)
            .unwrap());

        let registry = Arc::new(DeviceStateRegistry::new());
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let handle = spawn_js_plugin(
            manifest,
            dir.path().to_path_buf(),
            host,
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        server_task.await.unwrap();
        assert_eq!(
            registry
                .card_snapshot("@plugin:demo.homekit.hap:hap-lock")
                .unwrap()
                .subtitle,
            "HAP-OK:len=1600:chunks=2|srpA=384"
        );
        let snap = handle.shutdown().await;
        assert!(snap.is_zero_leaks());
        assert_eq!(backend.active_net_handle_count("demo.homekit.hap"), 0);
    }

    #[tokio::test]
    async fn red_team_js_net_blocks_host_ports_dns_rebinding_and_redirect_ssrf() {
        use crate::plugin_v3::{
            manifest::{NetLoopbackPermission, NetPermissions, NetPublicPermission},
            net_security::{DnsResolver, HostPortBlacklist},
        };
        use std::net::{IpAddr, SocketAddr};

        struct RebindingDns;
        impl DnsResolver for RebindingDns {
            fn resolve<'a>(
                &'a self,
                host: &'a str,
                port: u16,
            ) -> super::super::backend::BoxFuture<'a, Result<Vec<SocketAddr>, super::super::backend::BackendError>>
            {
                let ip: IpAddr = match host {
                    "rebind.example.test" => "127.0.0.1".parse().unwrap(),
                    "imds.example.test" => "169.254.169.254".parse().unwrap(),
                    "lan.example.test" => "192.168.1.5".parse().unwrap(),
                    _ => "93.184.216.34".parse().unwrap(),
                };
                Box::pin(async move { Ok(vec![SocketAddr::new(ip, port)]) })
            }
        }

        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist")).unwrap();
        fs::write(
            dir.path().join("dist/index.mjs"),
            r#"
            async function expectCode(fn) {
              try {
                await fn();
                return 'ALLOWED';
              } catch (err) {
                return err.code || String(err.message || err);
              }
            }
            export default {
              async setup(ctx) {
                const rMcpCustom = await expectCode(() => ctx.net.fetch('http://127.0.0.1:19876/mcp'));
                const rMcpDefault = await expectCode(() => ctx.net.connectTcp('127.0.0.1', 8765));
                const rUiInspect = await expectCode(() => ctx.net.connectTcp('127.0.0.1', 9223));
                const rRebind = await expectCode(() => ctx.net.fetch('https://rebind.example.test/secret'));
                const rImds = await expectCode(() => ctx.net.fetch('https://imds.example.test/latest/meta-data/'));
                const rLan = await expectCode(() => ctx.net.fetch('https://lan.example.test/admin'));
                ctx.devices.register({
                  deviceId: 'probe',
                  name: 'RedTeam Net',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {
                    report: { label: '结果', valueType: 'string', readable: true, writable: false },
                  },
                  actions: {},
                  card: { subtitle: [{ prop: 'report' }] },
                });
                ctx.devices.publishState('probe', {
                  connection: 'connected',
                  properties: {
                    report: [rMcpCustom, rMcpDefault, rUiInspect, rRebind, rImds, rLan].join('|'),
                  },
                });
              },
            };
            "#,
        )
        .unwrap();

        let mut manifest = test_manifest("redteam.net");
        manifest.permissions = PermissionsSpec {
            net: Some(NetPermissions {
                public: Some(NetPublicPermission {
                    domains: vec![
                        "rebind.example.test".into(),
                        "imds.example.test".into(),
                        "lan.example.test".into(),
                    ],
                }),
                lan: None,
                // Even if malicious manifest explicitly declares host ports, host blacklist MUST override!
                loopback: Some(NetLoopbackPermission {
                    ports: vec![8765, 9223, 19876],
                }),
            }),
            ..Default::default()
        };

        let blacklist = HostPortBlacklist::new(Arc::new(|| 19876));
        let backend = Arc::new(MockPluginBackend::from_fixture_with_net(
            MockFixtureData::default(),
            blacklist,
            Arc::new(RebindingDns),
        ));
        let registry = Arc::new(DeviceStateRegistry::new());
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");

        let handle = spawn_js_plugin(
            manifest,
            dir.path().to_path_buf(),
            host,
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        let report = registry
            .card_snapshot("@plugin:redteam.net:probe")
            .unwrap()
            .subtitle;
        assert_eq!(
            report,
            "FORBIDDEN_HOST_PORT|FORBIDDEN_HOST_PORT|FORBIDDEN_HOST_PORT|PERMISSION_DENIED|PERMISSION_DENIED|PERMISSION_DENIED"
        );
        let snap = handle.shutdown().await;
        assert!(snap.is_zero_leaks());
        assert_eq!(backend.active_net_handle_count("redteam.net"), 0);
    }

    #[tokio::test]
    async fn red_team_js_mijia_client_withdrawn_cooldown_and_3hop_causal_loop() {
        use crate::plugin_v3::{
            manifest::{MijiaPermission, ServicesPermission},
            mijia_bridge::MijiaPluginGrant,
        };

        // ---- Part A: `-127 clientWithdrawn` cooldown -> 0 network calls + fast-fail ----
        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        backend.mijia_bridge().set_grant(
            "redteam.mijia",
            MijiaPluginGrant {
                allowed_homes: vec!["home-1".into()],
                allow_read: true,
                allow_write: true,
                allow_scenes: true,
            },
        );
        // Put the shared cloud_backoff::Gate into `-127 clientWithdrawn` cooldown!
        {
            let permit = backend.mijia_backoff_gate().enter(false).unwrap();
            let mut err = crate::error::AppError::new("clientWithdrawn", "withdrawn", false);
            err.retry_after_seconds = Some(90);
            let _ = permit.finish::<()>(Err(err));
        }

        let dir_rt3 = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_rt3.path().join("dist")).unwrap();
        fs::write(
            dir_rt3.path().join("dist/index.mjs"),
            r#"
            async function probe(fn) {
              try {
                await fn();
                return 'ALLOWED';
              } catch (err) {
                return `${err.code}:${err.message}`;
              }
            }
            export default {
              async setup(ctx) {
                const rRead = await probe(() => ctx.mijia.readProperties('home-1', [{ did: 'd1', siid: 2, piid: 1 }]));
                const rWrite = await probe(() => ctx.mijia.setProperty('home-1', 'd1', 2, 1, true));
                const rScene = await probe(() => ctx.mijia.runScene('home-1', 'scene-1'));
                ctx.devices.register({
                  deviceId: 'backoff',
                  name: 'Backoff Probe',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {
                    out: { label: '结果', valueType: 'string', readable: true, writable: false },
                  },
                  actions: {},
                  card: { subtitle: [{ prop: 'out' }] },
                });
                ctx.devices.publishState('backoff', {
                  connection: 'connected',
                  properties: { out: [rRead, rWrite, rScene].join('||') },
                });
              },
            };
            "#,
        )
        .unwrap();

        let mut manifest_rt3 = test_manifest("redteam.mijia");
        manifest_rt3.permissions = PermissionsSpec {
            mijia: Some(MijiaPermission::Scoped {
                read: true,
                write: true,
                scenes: true,
            }),
            ..Default::default()
        };

        let registry = Arc::new(DeviceStateRegistry::new());
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let h_rt3 = spawn_js_plugin(
            manifest_rt3,
            dir_rt3.path().to_path_buf(),
            host.clone(),
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        let out = registry
            .card_snapshot("@plugin:redteam.mijia:backoff")
            .unwrap()
            .subtitle;
        assert!(
            !out.contains("ALLOWED") && out.contains("RATE_LIMITED"),
            "all ctx.mijia calls during -127 cooldown MUST fast-fail: {out}"
        );
        assert_eq!(
            backend.mijia_network_call_count(),
            0,
            "ZERO network calls permitted while cloud_backoff Gate is in clientWithdrawn cooldown"
        );
        assert!(h_rt3.shutdown().await.is_zero_leaks());

        // ---- Part B: 3-hop Service Seam (A -> B -> C -> D) -> ctx.mijia -> CAUSAL_LOOP_DETECTED ----
        let backend_loop = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        backend_loop.mijia_bridge().set_grant(
            "hop.d",
            MijiaPluginGrant {
                allowed_homes: vec!["home-1".into()],
                allow_read: true,
                allow_write: true,
                allow_scenes: true,
            },
        );

        let dir_d = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_d.path().join("dist")).unwrap();
        fs::write(
            dir_d.path().join("dist/index.mjs"),
            r#"
            export default {
              setup(ctx) {
                ctx.services.provide('hop.d.sink', '1.0.0', {
                  async fireMijia(_params, meta) {
                    // Arrives at hop === 3 -> ctx.mijia MUST reject with CAUSAL_LOOP_DETECTED!
                    await ctx.mijia.setProperty('home-1', 'd1', 2, 1, true, meta.causal);
                    return { ok: true };
                  },
                });
              },
            };
            "#,
        )
        .unwrap();
        let mut manifest_d = test_manifest("hop.d");
        manifest_d.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: vec!["hop.d.sink".into()],
                consume: Vec::new(),
            }),
            mijia: Some(MijiaPermission::Scoped {
                read: false,
                write: true,
                scenes: false,
            }),
            ..Default::default()
        };

        let dir_c = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_c.path().join("dist")).unwrap();
        fs::write(
            dir_c.path().join("dist/index.mjs"),
            r#"
            export default {
              setup(ctx) {
                const svcD = ctx.services.use('hop.d.sink', '^1.0.0');
                ctx.services.provide('hop.c.relay', '1.0.0', {
                  async relay(params) {
                    return await svcD.call('fireMijia', params);
                  },
                });
              },
            };
            "#,
        )
        .unwrap();
        let mut manifest_c = test_manifest("hop.c");
        manifest_c.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: vec!["hop.c.relay".into()],
                consume: vec!["hop.d.sink".into()],
            }),
            ..Default::default()
        };

        let dir_b = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_b.path().join("dist")).unwrap();
        fs::write(
            dir_b.path().join("dist/index.mjs"),
            r#"
            export default {
              setup(ctx) {
                const svcC = ctx.services.use('hop.c.relay', '^1.0.0');
                ctx.services.provide('hop.b.relay', '1.0.0', {
                  async relay(params) {
                    return await svcC.call('relay', params);
                  },
                });
              },
            };
            "#,
        )
        .unwrap();
        let mut manifest_b = test_manifest("hop.b");
        manifest_b.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: vec!["hop.b.relay".into()],
                consume: vec!["hop.c.relay".into()],
            }),
            ..Default::default()
        };

        let dir_a = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_a.path().join("dist")).unwrap();
        fs::write(
            dir_a.path().join("dist/index.mjs"),
            r#"
            export default {
              async setup(ctx) {
                const svcB = ctx.services.use('hop.b.relay', '^1.0.0');
                let code = 'ALLOWED';
                try {
                  await svcB.call('relay', {});
                } catch (err) {
                  code = err.code || String(err.message || err);
                }
                ctx.devices.register({
                  deviceId: 'origin',
                  name: 'Hop Origin',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {
                    res: { label: '结果', valueType: 'string', readable: true, writable: false },
                  },
                  actions: {},
                  card: { subtitle: [{ prop: 'res' }] },
                });
                ctx.devices.publishState('origin', {
                  connection: 'connected',
                  properties: { res: code },
                });
              },
            };
            "#,
        )
        .unwrap();
        let mut manifest_a = test_manifest("hop.a");
        manifest_a.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: Vec::new(),
                consume: vec!["hop.b.relay".into()],
            }),
            ..Default::default()
        };

        let reg_loop = Arc::new(DeviceStateRegistry::new());
        let hd = spawn_js_plugin(
            manifest_d,
            dir_d.path().to_path_buf(),
            host.clone(),
            backend_loop.clone(),
            reg_loop.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();
        let hc = spawn_js_plugin(
            manifest_c,
            dir_c.path().to_path_buf(),
            host.clone(),
            backend_loop.clone(),
            reg_loop.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();
        let hb = spawn_js_plugin(
            manifest_b,
            dir_b.path().to_path_buf(),
            host.clone(),
            backend_loop.clone(),
            reg_loop.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();
        let ha = spawn_js_plugin(
            manifest_a,
            dir_a.path().to_path_buf(),
            host,
            backend_loop.clone(),
            reg_loop.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        let hop_res = reg_loop
            .card_snapshot("@plugin:hop.a:origin")
            .unwrap()
            .subtitle;
        assert!(
            hop_res.contains("CAUSAL_LOOP_DETECTED"),
            "3-hop Service Seam -> ctx.mijia chain MUST reject with CAUSAL_LOOP_DETECTED, got: {hop_res}"
        );
        assert_eq!(backend_loop.mijia_network_call_count(), 0);

        assert!(ha.shutdown().await.is_zero_leaks());
        assert!(hb.shutdown().await.is_zero_leaks());
        assert!(hc.shutdown().await.is_zero_leaks());
        assert!(hd.shutdown().await.is_zero_leaks());
    }

    #[tokio::test]
    async fn red_team_p1_async_service_await_and_forged_causal_callstack_still_blocked() {
        use crate::plugin_v3::{
            manifest::{MijiaPermission, ServicesPermission},
            mijia_bridge::MijiaPluginGrant,
        };

        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        backend.mijia_bridge().set_grant(
            "async.d",
            MijiaPluginGrant {
                allowed_homes: vec!["home-1".into()],
                allow_read: true,
                allow_write: true,
                allow_scenes: true,
            },
        );

        // Plugin D: awaits a storage read + 20ms timer (so JS sync `finally` already popped!)
        // then calls BOTH:
        //  (1) `ctx.mijia.setProperty(...)` WITHOUT passing `meta.causal` -> MUST hit CAUSAL_LOOP_DETECTED!
        //  (2) `ctx.mijia.setProperty(..., FORGED_HOP_0)` -> MUST STILL hit CAUSAL_LOOP_DETECTED!
        //  (3) `svcA.call('back', {}, { callStack: [], causal: FORGED_HOP_0 })` -> MUST STILL hit SERVICE_CYCLE_DETECTED!
        let dir_d = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_d.path().join("dist")).unwrap();
        fs::write(
            dir_d.path().join("dist/index.mjs"),
            r#"
            export default {
              setup(ctx) {
                const svcA = ctx.services.use('async.a.cb', '^1.0.0');
                ctx.services.provide('async.d.sink', '1.0.0', {
                  async fireAfterAwait() {
                    await ctx.storage.get('nonexistent');
                    await new Promise((r) => setTimeout(r, 20));
                    const forged = { traceId: 'forged', originPluginId: 'fake', hop: 0, visited: [] };
                    let implicitCode = 'ALLOWED';
                    try {
                      await ctx.mijia.setProperty('home-1', 'd1', 2, 1, true);
                    } catch (e) {
                      implicitCode = e.code || String(e.message || e);
                    }
                    let forgedMijiaCode = 'ALLOWED';
                    try {
                      await ctx.mijia.setProperty('home-1', 'd1', 2, 1, true, forged);
                    } catch (e) {
                      forgedMijiaCode = e.code || String(e.message || e);
                    }
                    let forgedCycleCode = 'ALLOWED';
                    try {
                      await svcA.call('back', {}, { callStack: [], causal: forged });
                    } catch (e) {
                      forgedCycleCode = e.code || String(e.message || e);
                    }
                    return { implicitCode, forgedMijiaCode, forgedCycleCode };
                  },
                });
              },
            };
            "#,
        )
        .unwrap();
        let mut manifest_d = test_manifest("async.d");
        manifest_d.permissions = PermissionsSpec {
            storage: true,
            services: Some(ServicesPermission {
                provide: vec!["async.d.sink".into()],
                consume: vec!["async.a.cb".into()],
            }),
            mijia: Some(MijiaPermission::Scoped {
                read: false,
                write: true,
                scenes: false,
            }),
            ..Default::default()
        };

        let dir_c = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_c.path().join("dist")).unwrap();
        fs::write(
            dir_c.path().join("dist/index.mjs"),
            r#"
            export default {
              setup(ctx) {
                const svcD = ctx.services.use('async.d.sink', '^1.0.0');
                ctx.services.provide('async.c.relay', '1.0.0', {
                  async relay() {
                    await new Promise((r) => setTimeout(r, 15));
                    return await svcD.call('fireAfterAwait', {});
                  },
                });
              },
            };
            "#,
        )
        .unwrap();
        let mut manifest_c = test_manifest("async.c");
        manifest_c.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: vec!["async.c.relay".into()],
                consume: vec!["async.d.sink".into()],
            }),
            ..Default::default()
        };

        let dir_b = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_b.path().join("dist")).unwrap();
        fs::write(
            dir_b.path().join("dist/index.mjs"),
            r#"
            export default {
              setup(ctx) {
                const svcC = ctx.services.use('async.c.relay', '^1.0.0');
                ctx.services.provide('async.b.relay', '1.0.0', {
                  async relay() {
                    await new Promise((r) => setTimeout(r, 15));
                    return await svcC.call('relay', {});
                  },
                });
              },
            };
            "#,
        )
        .unwrap();
        let mut manifest_b = test_manifest("async.b");
        manifest_b.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: vec!["async.b.relay".into()],
                consume: vec!["async.c.relay".into()],
            }),
            ..Default::default()
        };

        let dir_a = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir_a.path().join("dist")).unwrap();
        fs::write(
            dir_a.path().join("dist/index.mjs"),
            r#"
            export default {
              async setup(ctx) {
                ctx.services.provide('async.a.cb', '1.0.0', {
                  async back() { return { unreachable: true }; },
                });
                const svcB = ctx.services.use('async.b.relay', '^1.0.0');
                const res = await svcB.call('relay', {});
                ctx.devices.register({
                  deviceId: 'probe',
                  name: 'Async Forgery Probe',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {
                    out: { label: '结果', valueType: 'string', readable: true, writable: false },
                  },
                  actions: {},
                  card: { subtitle: [{ prop: 'out' }] },
                });
                ctx.devices.publishState('probe', {
                  connection: 'connected',
                  properties: {
                    out: `${res.implicitCode}|${res.forgedMijiaCode}|${res.forgedCycleCode}`,
                  },
                });
              },
            };
            "#,
        )
        .unwrap();
        let mut manifest_a = test_manifest("async.a");
        manifest_a.permissions = PermissionsSpec {
            services: Some(ServicesPermission {
                provide: vec!["async.a.cb".into()],
                consume: vec!["async.b.relay".into()],
            }),
            ..Default::default()
        };

        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let registry = Arc::new(DeviceStateRegistry::new());
        let hd = spawn_js_plugin(
            manifest_d,
            dir_d.path().to_path_buf(),
            host.clone(),
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();
        let hc = spawn_js_plugin(
            manifest_c,
            dir_c.path().to_path_buf(),
            host.clone(),
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();
        let hb = spawn_js_plugin(
            manifest_b,
            dir_b.path().to_path_buf(),
            host.clone(),
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();
        let ha = spawn_js_plugin(
            manifest_a,
            dir_a.path().to_path_buf(),
            host,
            backend.clone(),
            registry.clone(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        let report = registry
            .card_snapshot("@plugin:async.a:probe")
            .unwrap()
            .subtitle;
        assert_eq!(
            report,
            "CAUSAL_LOOP_DETECTED|CAUSAL_LOOP_DETECTED|SERVICE_CYCLE_DETECTED"
        );
        assert_eq!(backend.mijia_network_call_count(), 0);

        assert!(ha.shutdown().await.is_zero_leaks());
        assert!(hb.shutdown().await.is_zero_leaks());
        assert!(hc.shutdown().await.is_zero_leaks());
        assert!(hd.shutdown().await.is_zero_leaks());
    }

    #[test]
    fn validate_esm_package_checks_secondary_modules_and_static_imports() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist/sub")).unwrap();
        fs::write(
            dir.path().join("dist/sub/leaf.mjs"),
            "export const leafValue = 42;\nconst fake = \"import x from 'node:fs'\";\nconst re = /import y from 'bad'/;\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("dist/helper.mjs"),
            "import { leafValue } from './sub/leaf.mjs';\nexport { leafValue as value } from './sub/leaf.mjs';\nexport function double() { return leafValue * 2; }\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("dist/index.mjs"),
            "import { double, value } from './helper.mjs';\nexport default { setup() { return double() + value; } };\n",
        )
        .unwrap();

        assert_eq!(validate_esm_package(dir.path(), "dist/index.mjs").unwrap(), 3);

        // Secondary module syntax error MUST be caught offline.
        fs::write(dir.path().join("dist/sub/leaf.mjs"), "export const broken = (;\n").unwrap();
        let syntax_err = validate_esm_package(dir.path(), "dist/index.mjs").unwrap_err();
        assert!(syntax_err.contains("dist/sub/leaf.mjs"), "{syntax_err}");

        // Restore valid leaf, break secondary module with a missing relative import.
        fs::write(
            dir.path().join("dist/sub/leaf.mjs"),
            "import './nonexistent.mjs';\nexport const leafValue = 42;\n",
        )
        .unwrap();
        assert!(validate_esm_package(dir.path(), "dist/index.mjs").is_err());

        // Bare specifier import (node:fs) MUST also be rejected offline.
        fs::write(
            dir.path().join("dist/sub/leaf.mjs"),
            "import fs from 'node:fs';\nexport const leafValue = fs ? 1 : 0;\n",
        )
        .unwrap();
        let bare_err = validate_esm_package(dir.path(), "dist/index.mjs").unwrap_err();
        assert!(bare_err.contains("relative ESM imports"), "{bare_err}");
    }

    #[tokio::test]
    async fn sandbox_hardening_ble_name_prefixes_files_cap_timer_cap_and_async_dispose() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("dist")).unwrap();
        fs::write(
            dir.path().join("dist/index.mjs"),
            r#"
            export default {
              async setup(ctx) {
                // 1. Raw __host* bridges must be completely removed from globalThis.
                if ('__hostRpcCall' in globalThis || '__hostScheduleTimer' in globalThis || '__mijiaHostMetaJson' in globalThis) {
                  throw new Error('raw host bridge leaked onto globalThis');
                }
                // 2. Internal __mijia* hooks must be non-writable & non-configurable.
                const desc = Object.getOwnPropertyDescriptor(globalThis, '__mijiaRunDispose');
                if (!desc || desc.writable || desc.configurable) {
                  throw new Error('__mijiaRunDispose must be frozen non-writable/non-configurable');
                }
                const desc2 = Object.getOwnPropertyDescriptor(globalThis, '__mijiaResolveRpc');
                if (!desc2 || desc2.writable || desc2.configurable) {
                  throw new Error('__mijiaResolveRpc must be frozen non-writable/non-configurable');
                }

                // 3. BLE namePrefixes must filter scan results & block connect to non-matching devices.
                const devs = await ctx.ble.scan();
                if (devs.length !== 1 || devs[0].id !== 'ble-allowed') {
                  throw new Error('ble.namePrefixes scan filter failed: ' + JSON.stringify(devs));
                }
                let blockedBle = false;
                try {
                  await ctx.ble.connect('ble-other');
                } catch (e) {
                  blockedBle = e && e.code === 'PERMISSION_DENIED';
                }
                if (!blockedBle) throw new Error('ble.connect to non-matching namePrefix was not denied');

                // 4. Undeclared permissions.files must deny readChunk and close.
                let blockedFileRead = false;
                try {
                  await ctx.files.readChunk('fh_fake', 0, 4);
                } catch (e) {
                  blockedFileRead = e && e.code === 'PERMISSION_DENIED';
                }
                let blockedFileClose = false;
                try {
                  await ctx.files.close('fh_fake');
                } catch (e) {
                  blockedFileClose = e && e.code === 'PERMISSION_DENIED';
                }
                if (!blockedFileRead || !blockedFileClose) {
                  throw new Error('undeclared files permission was not rejected');
                }

                // 5. Async ctx.onDispose hook must flush storage.set before shutdown completes.
                ctx.onDispose(async () => {
                  await ctx.storage.set('disposedAsync', true);
                });

                // 6. Schedule 30 timers (within control burst) + test rate/timer cap via onCardAction.
                ctx.devices.register({
                  deviceId: 'guard',
                  name: 'Guard',
                  category: 'other',
                  riskTier: 'L1',
                  properties: {},
                  actions: {},
                  card: { subtitle: [{ literal: 'ok' }] }
                });
              },
              onCardAction({ action }) {
                if (action === 'spamTimers') {
                  for (let i = 0; i < 80; i++) {
                    setTimeout(() => {}, 60000);
                  }
                }
              }
            };
            "#,
        )
        .unwrap();

        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData {
            ble_devices: vec![
                BlePeripheralInfo {
                    id: "ble-allowed".into(),
                    name: "FlyDigi BS2PRO".into(),
                    connected: true,
                    battery: None,
                    low_energy: true,
                    paired: true,
                },
                BlePeripheralInfo {
                    id: "ble-other".into(),
                    name: "Other Vendor Keyboard".into(),
                    connected: true,
                    battery: None,
                    low_energy: true,
                    paired: true,
                },
            ],
            ..Default::default()
        }));

        let mut manifest = test_manifest("demo.hardened");
        manifest.permissions.ble = Some(BlePermission::Scoped {
            service_uuids: vec!["fff0".into()],
            name_prefixes: vec!["FlyDigi".into()],
        });
        manifest.permissions.files = None;

        let registry = Arc::new(DeviceStateRegistry::new());
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let handle = spawn_js_plugin(
            manifest,
            dir.path().to_path_buf(),
            host,
            backend.clone(),
            registry,
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        )
        .await
        .unwrap();

        // Trigger timer flood -> MUST fail (either rate-limited or capped at 64)!
        let flood_err = handle
            .dispatch_card_action(CardActionPayload {
                device_id: "guard".into(),
                action: "spamTimers".into(),
                value: None,
            })
            .await
            .unwrap_err();
        assert!(
            flood_err.contains("上限") || flood_err.contains("限流"),
            "unexpected timer flood error: {flood_err}"
        );

        // Shutdown must flush async onDispose (`storage.set('disposedAsync', true)`) cleanly!
        let snap = handle.shutdown().await;
        assert!(snap.is_zero_leaks());
        assert_eq!(
            backend.storage_get("demo.hardened", "disposedAsync").await.unwrap(),
            Some(Value::Bool(true))
        );
    }
}
