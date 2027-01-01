//! Offline static validator (`check`) and QuickJS-NG Mock Runner (`test`) for Plugin API v3.
//!
//! Links the exact same `mijia_desktop::plugin_v3` manifest, protocol, Effect Scope,
//! DeviceStateRegistry, and QuickJS-NG worker implementation used by the host client.
use mijia_desktop::plugin_v3::{
    backend::{MockFixtureData, MockPluginBackend},
    manifest::{
        is_allowed_bitmap_asset_path, is_safe_relative_path, validate_manifest_cross_platform,
        HostPlatform, PackageKind, PluginManifestV3, RuntimeSpec, TargetPlatform, MAX_ASSET_BYTES,
        MAX_JS_ZIP_BYTES, MAX_SIDECAR_ZIP_BYTES,
    },
    protocol::{BlockNode, CardConnectionState, PluginCardSnapshot},
    runtime_js::{spawn_js_plugin, validate_esm_package, BlockActionPayload, CardActionPayload},
    scope::ScopeSnapshot,
    state_registry::DeviceStateRegistry,
    store::{parse_manifest_json, read_manifest_from_dir, validate_dir_assets},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckReport {
    pub ok: bool,
    pub plugin_id: String,
    pub version: String,
    pub runtime_kind: &'static str,
    pub expanded_targets: Vec<String>,
    pub js_files: usize,
}

/// Gate 4 static check for a local plugin directory or packaged `.zip` archive.
pub fn check_path(path: &Path) -> Result<CheckReport, String> {
    if path.is_dir() {
        check_directory(path)
    } else if path.is_file() {
        check_zip_file(path)
    } else {
        Err(format!("Target path does not exist: {}", path.display()))
    }
}

pub fn check_directory(dir: &Path) -> Result<CheckReport, String> {
    let manifest = read_manifest_from_dir(dir).map_err(|e| format!("{}: {}", e.code, e.message))?;
    validate_manifest_cross_platform(&manifest)
        .map_err(|e| format!("{} ({}): {}", e.code, e.field, e.message))?;
    validate_dir_assets(dir).map_err(|e| format!("{}: {}", e.code, e.message))?;

    let (runtime_kind, js_files) = match &manifest.runtime {
        RuntimeSpec::Js { entry } => ("js", validate_esm_package(dir, entry)?),
        RuntimeSpec::Sidecar { executable, .. } => {
            for (target, bin) in executable {
                verify_file_sha256(dir, &bin.path, &bin.sha256, target.as_str())?;
                for lib in &bin.libraries {
                    verify_file_sha256(dir, &lib.path, &lib.sha256, target.as_str())?;
                }
            }
            ("sidecar", 0)
        }
    };

    Ok(CheckReport {
        ok: true,
        plugin_id: manifest.id.clone(),
        version: manifest.version.clone(),
        runtime_kind,
        expanded_targets: manifest
            .expanded_targets()
            .into_iter()
            .map(|t| t.as_str().to_owned())
            .collect(),
        js_files,
    })
}

fn verify_file_sha256(
    root: &Path,
    rel_path: &str,
    expected_sha256: &str,
    target_label: &str,
) -> Result<(), String> {
    let full = root.join(rel_path);
    if !full.is_file() {
        return Err(format!(
            "Sidecar binary for '{target_label}' missing at '{rel_path}'"
        ));
    }
    let bytes =
        fs::read(&full).map_err(|e| format!("Cannot read sidecar file '{rel_path}': {e}"))?;
    let actual = format!("{:x}", Sha256::digest(&bytes));
    if actual != expected_sha256 {
        return Err(format!(
            "Sidecar SHA-256 mismatch for '{rel_path}': expected {expected_sha256}, got {actual}"
        ));
    }
    Ok(())
}

pub const MAX_JS_EXTRACTED_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_SIDECAR_EXTRACTED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_PLUGIN_JSON_BYTES: u64 = 256 * 1024;

fn read_zip_entry_bounded(
    entry: impl Read,
    limit: u64,
    too_large_msg: &str,
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    entry
        .take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Read ZIP entry failed: {e}"))?;
    if (buf.len() as u64) > limit {
        return Err(too_large_msg.to_owned());
    }
    Ok(buf)
}

pub fn check_zip_file(zip_path: &Path) -> Result<CheckReport, String> {
    let bytes = fs::read(zip_path).map_err(|e| format!("Failed to read zip: {e}"))?;
    if bytes.is_empty() || (bytes.len() as u64) > MAX_SIDECAR_ZIP_BYTES {
        return Err("ZIP archive size exceeds maximum 64 MiB budget.".into());
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
        .map_err(|e| format!("Invalid ZIP archive: {e}"))?;

    let manifest_text = {
        let mf = archive
            .by_name("plugin.json")
            .map_err(|_| "ZIP archive is missing root plugin.json.".to_owned())?;
        let raw = read_zip_entry_bounded(
            mf,
            MAX_PLUGIN_JSON_BYTES,
            "plugin.json exceeds 256 KiB limit.",
        )?;
        String::from_utf8(raw).map_err(|_| "plugin.json is not valid UTF-8.".to_owned())?
    };
    let manifest: PluginManifestV3 =
        parse_manifest_json(&manifest_text).map_err(|e| format!("{}: {}", e.code, e.message))?;
    let (max_zip, max_extracted) = match manifest.runtime {
        RuntimeSpec::Js { .. } => (MAX_JS_ZIP_BYTES, MAX_JS_EXTRACTED_BYTES),
        RuntimeSpec::Sidecar { .. } => (MAX_SIDECAR_ZIP_BYTES, MAX_SIDECAR_EXTRACTED_BYTES),
    };
    if (bytes.len() as u64) > max_zip {
        return Err(format!(
            "ZIP size {} bytes exceeds runtime limit {max_zip} bytes.",
            bytes.len()
        ));
    }

    let tmp = tempfile::tempdir().map_err(|e| format!("Failed to create temp dir: {e}"))?;
    let mut total_extracted: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Corrupt ZIP entry: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let rel = entry
            .name()
            .map_err(|e| format!("Invalid ZIP entry path: {e}"))?
            .replace('\\', "/");
        if !is_safe_relative_path(&rel) {
            return Err(format!("Unsafe path in ZIP archive: {rel}"));
        }
        let remaining = max_extracted.saturating_sub(total_extracted);
        let entry_limit = if rel.starts_with("assets/") {
            if !is_allowed_bitmap_asset_path(&rel) {
                return Err(format!("Forbidden non-bitmap asset in ZIP: {rel}"));
            }
            (MAX_ASSET_BYTES as u64).min(remaining)
        } else {
            remaining
        };
        let dest = tmp.path().join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        let content = read_zip_entry_bounded(
            entry,
            entry_limit,
            &format!("Decompressed ZIP entry exceeds size limit: {rel}"),
        )?;
        total_extracted = total_extracted.saturating_add(content.len() as u64);
        fs::write(&dest, content).map_err(|e| format!("Write temp entry failed: {e}"))?;
    }
    check_directory(tmp.path())
}

// ============================================================================
// Offline QuickJS-NG Fixture Test Runner (`mijia-plugin-cli test`)
// ============================================================================

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardExpectation {
    pub card_id: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub connection: Option<CardConnectionState>,
    #[serde(default)]
    pub active: Option<bool>,
    #[serde(default)]
    pub large_max: Option<f64>,
    #[serde(default)]
    pub has_shortcut: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionStep {
    pub kind: String,
    pub device_id: String,
    #[serde(default)]
    pub block_id: Option<String>,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub expect_error: Option<bool>,
    #[serde(default)]
    pub expect_card: Option<CardExpectation>,
    #[serde(default)]
    pub expect_min_blocks: Option<usize>,
    #[serde(default)]
    pub expect_block_types: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectedBleWrite {
    pub service_uuid: String,
    pub characteristic_uuid: String,
    pub payload_hex: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliTestFixture {
    #[serde(default)]
    pub host_platform: Option<HostPlatform>,
    #[serde(default)]
    pub mock: MockFixtureData,
    #[serde(default)]
    pub expect_min_cards: Option<usize>,
    #[serde(default)]
    pub expect_initial_card: Option<CardExpectation>,
    #[serde(default)]
    pub actions: Vec<ActionStep>,
    #[serde(default)]
    pub expect_writes: Vec<ExpectedBleWrite>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRunReport {
    pub ok: bool,
    pub plugin_id: String,
    pub peak_cards_registered: usize,
    pub deltas_emitted: usize,
    pub actions_executed: usize,
    pub ble_writes_recorded: usize,
    pub display_writes_recorded: usize,
    pub hardware_writes_recorded: usize,
    pub final_scope: ScopeSnapshot,
    pub active_ble_connections_after_shutdown: usize,
    pub active_ble_subscriptions_after_shutdown: usize,
    pub active_hardware_leases_after_shutdown: usize,
    pub remaining_cards_after_shutdown: usize,
}

pub async fn run_fixture_test(plugin_dir: &Path, fixture_path: &Path) -> Result<TestRunReport, String> {
    check_directory(plugin_dir)?;
    let manifest =
        read_manifest_from_dir(plugin_dir).map_err(|e| format!("{}: {}", e.code, e.message))?;
    let fixture_text = fs::read_to_string(fixture_path)
        .map_err(|e| format!("Failed to read fixture {}: {e}", fixture_path.display()))?;
    let fixture: CliTestFixture = serde_json::from_str(&fixture_text)
        .map_err(|e| format!("Invalid fixture JSON: {e}"))?;

    let host = fixture.host_platform.unwrap_or_else(|| {
        HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Installer, HostPlatform::current().host_version)
    });
    let backend = Arc::new(MockPluginBackend::from_fixture(fixture.mock));
    let registry = Arc::new(DeviceStateRegistry::new());
    let deltas = Arc::new(Mutex::new(Vec::new()));
    let delta_sink = {
        let d = deltas.clone();
        Arc::new(move |delta| d.lock().unwrap().push(delta))
    };

    let handle = spawn_js_plugin(
        manifest.clone(),
        plugin_dir.to_path_buf(),
        host,
        backend.clone(),
        registry.clone(),
        delta_sink,
        Arc::new(|_, _| {}),
    )
    .await?;

    if let Some(exp) = &fixture.expect_initial_card {
        wait_for_card_expectation(&registry, exp, Duration::from_secs(2)).await?;
    }
    let peak_cards_registered = registry.all_cards().len();
    if let Some(min_cards) = fixture.expect_min_cards {
        if peak_cards_registered < min_cards {
            return Err(format!(
                "Expected at least {min_cards} registered cards, got {peak_cards_registered}"
            ));
        }
    }

    let mut actions_executed = 0usize;
    for step in &fixture.actions {
        let expect_err = step.expect_error.unwrap_or(false);
        match step.kind.as_str() {
            "cardAction" => {
                let res = handle
                    .dispatch_card_action(CardActionPayload {
                        device_id: step.device_id.clone(),
                        action: step.action.clone(),
                        value: step.value.clone(),
                    })
                    .await;
                match (expect_err, res) {
                    (false, Ok(())) => {}
                    (false, Err(e)) => return Err(e),
                    (true, Ok(())) => {
                        return Err(format!(
                            "cardAction '{}' succeeded unexpectedly (expectError=true)",
                            step.action
                        ));
                    }
                    (true, Err(_)) => {}
                }
            }
            "blockAction" => {
                let res = handle
                    .dispatch_block_action(BlockActionPayload {
                        device_id: step.device_id.clone(),
                        block_id: step.block_id.clone().unwrap_or_default(),
                        action: step.action.clone(),
                        value: step.value.clone(),
                        file_handle: None,
                    })
                    .await;
                match (expect_err, res) {
                    (false, Ok(())) => {}
                    (false, Err(e)) => return Err(e),
                    (true, Ok(())) => {
                        return Err(format!(
                            "blockAction '{}' succeeded unexpectedly (expectError=true)",
                            step.action
                        ));
                    }
                    (true, Err(_)) => {}
                }
            }
            "renderDetail" => {
                let raw = handle.render_detail(step.device_id.clone()).await?;
                let blocks: Vec<BlockNode> = serde_json::from_value(raw.clone())
                    .map_err(|e| format!("renderDetail returned invalid BlockNode tree: {e}"))?;
                if let Some(min) = step.expect_min_blocks {
                    if blocks.len() < min {
                        return Err(format!(
                            "renderDetail returned {} blocks, expected at least {min}",
                            blocks.len()
                        ));
                    }
                }
                if let Some(expected_types) = &step.expect_block_types {
                    let rendered_types: Vec<String> = raw
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.get("type").and_then(Value::as_str).map(str::to_owned))
                        .collect();
                    for req in expected_types {
                        if !rendered_types.iter().any(|t| t == req) {
                            return Err(format!(
                                "renderDetail missing expected block type '{req}'; actual types: {rendered_types:?}"
                            ));
                        }
                    }
                }
            }
            other => return Err(format!("Unsupported fixture action kind: {other}")),
        }
        actions_executed += 1;
        if let Some(exp) = &step.expect_card {
            wait_for_card_expectation(&registry, exp, Duration::from_secs(2)).await?;
        }
    }

    let recorded = backend.recorded_writes();
    for expected in &fixture.expect_writes {
        let found = recorded.iter().any(|w| {
            w.service_uuid.eq_ignore_ascii_case(&expected.service_uuid)
                && w.characteristic_uuid
                    .eq_ignore_ascii_case(&expected.characteristic_uuid)
                && w.payload_hex.eq_ignore_ascii_case(&expected.payload_hex)
        });
        if !found {
            return Err(format!(
                "Expected BLE write {} on {}/{} not found in recorded writes: {:?}",
                expected.payload_hex, expected.service_uuid, expected.characteristic_uuid, recorded
            ));
        }
    }

    // Hard zero-leak EffectScope assertion on shutdown!
    let final_scope = handle.shutdown().await;
    let active_conns = backend.active_connection_count();
    let active_subs = backend.active_subscription_count();
    let active_hw_leases = backend.active_hardware_lease_count_for_plugin(&manifest.id);
    let remaining_cards = registry.all_cards().len();

    if !final_scope.is_zero_leaks()
        || active_conns != 0
        || active_subs != 0
        || active_hw_leases != 0
        || remaining_cards != 0
    {
        return Err(format!(
            "EffectScope leak detected after shutdown! scope={final_scope:?}, ble_conns={active_conns}, ble_subs={active_subs}, hw_leases={active_hw_leases}, cards={remaining_cards}"
        ));
    }

    let deltas_emitted = deltas.lock().unwrap().len();
    let display_writes_recorded = backend.recorded_display_writes().len();
    let hardware_writes_recorded = backend.recorded_hardware_writes().len();
    Ok(TestRunReport {
        ok: true,
        plugin_id: manifest.id,
        peak_cards_registered,
        deltas_emitted,
        actions_executed,
        ble_writes_recorded: recorded.len(),
        display_writes_recorded,
        hardware_writes_recorded,
        final_scope,
        active_ble_connections_after_shutdown: active_conns,
        active_ble_subscriptions_after_shutdown: active_subs,
        active_hardware_leases_after_shutdown: active_hw_leases,
        remaining_cards_after_shutdown: remaining_cards,
    })
}

async fn wait_for_card_expectation(
    registry: &DeviceStateRegistry,
    expected: &CardExpectation,
    timeout: Duration,
) -> Result<PluginCardSnapshot, String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Some(card) = registry.card_snapshot(&expected.card_id) {
            let sub_ok = expected
                .subtitle
                .as_deref()
                .is_none_or(|s| card.subtitle == s);
            let conn_ok = expected.connection.is_none_or(|c| card.connection == c);
            let active_ok = expected.active.is_none_or(|a| card.active == a);
            let large_max_ok = expected
                .large_max
                .is_none_or(|m| card.large_state.as_ref().and_then(|s| s.max) == Some(m));
            let shortcut_ok = expected
                .has_shortcut
                .is_none_or(|want| card.shortcut.is_some() == want);
            if sub_ok && conn_ok && active_ok && large_max_ok && shortcut_ok {
                return Ok(card);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            let actual = registry.card_snapshot(&expected.card_id);
            return Err(format!(
                "Timed out waiting for card '{}' expectation {:?}; actual={actual:?}",
                expected.card_id, expected
            ));
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

    #[test]
    fn cli_check_rejects_fake_cross_platform_missing_sidecar_and_svg() {
        // 1. Fake cross-platform: declares macOS + required BLE -> MUST FAIL!
        let fake = tempfile::tempdir().unwrap();
        fs::create_dir_all(fake.path().join("dist")).unwrap();
        fs::write(fake.path().join("dist/index.mjs"), "export default { setup() {} };").unwrap();
        fs::write(
            fake.path().join("plugin.json"),
            serde_json::to_string_pretty(&json!({
                "apiVersion": 3,
                "id": "fake.cross",
                "name": "Fake Cross",
                "version": "1.0.0",
                "minHost": "0.1.10",
                "platforms": ["windows", "macos"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" },
                "permissions": { "ble": true }
            }))
            .unwrap(),
        )
        .unwrap();
        let err = check_path(fake.path()).unwrap_err();
        assert!(err.contains("pluginCrossPlatformConflict"), "unexpected: {err}");

        // 2. Sidecar missing arm64 binary when platforms=["windows"] -> MUST FAIL!
        let sc = tempfile::tempdir().unwrap();
        fs::write(
            sc.path().join("plugin.json"),
            serde_json::to_string_pretty(&json!({
                "apiVersion": 3,
                "id": "bad.sidecar",
                "name": "Bad Sidecar",
                "version": "1.0.0",
                "minHost": "0.1.10",
                "platforms": ["windows"],
                "runtime": {
                    "kind": "sidecar",
                    "executable": {
                        "windows-x64": {
                            "path": "bin/app.exe",
                            "sha256": "a".repeat(64)
                        }
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let err = check_path(sc.path()).unwrap_err();
        assert!(err.contains("missingSidecarTarget"), "unexpected: {err}");

        // 3. SVG inside assets -> MUST FAIL!
        let svg_dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(svg_dir.path().join("dist")).unwrap();
        fs::create_dir_all(svg_dir.path().join("assets")).unwrap();
        fs::write(svg_dir.path().join("dist/index.mjs"), "export default { setup() {} };").unwrap();
        fs::write(svg_dir.path().join("assets/logo.svg"), "<svg/>").unwrap();
        fs::write(
            svg_dir.path().join("plugin.json"),
            serde_json::to_string_pretty(&json!({
                "apiVersion": 3,
                "id": "bad.svg",
                "name": "Bad SVG",
                "version": "1.0.0",
                "minHost": "0.1.10",
                "platforms": ["windows"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" }
            }))
            .unwrap(),
        )
        .unwrap();
        let err = check_path(svg_dir.path()).unwrap_err();
        assert!(err.contains("SVG"), "unexpected: {err}");
    }

    #[tokio::test]
    async fn cli_check_and_test_verify_flydigi_bs2_pro_v3_with_zero_leaks() {
        let plugin_dir = repo_root().join("plugins").join("flydigi-bs2-pro-v3");
        let fixture = plugin_dir.join("fixtures").join("offline-card.fixture.json");

        let check = check_path(&plugin_dir).unwrap();
        assert!(check.ok);
        assert_eq!(check.plugin_id, "flydigi.bs2-pro");
        assert_eq!(check.runtime_kind, "js");
        assert_eq!(check.js_files, 1);

        let report = run_fixture_test(&plugin_dir, &fixture).await.unwrap();
        assert!(report.ok);
        assert_eq!(report.plugin_id, "flydigi.bs2-pro");
        assert_eq!(report.actions_executed, 1);
        // 0x09 + 0x45 + 0x08 + 0x22 convergence poll = 4 writes
        assert_eq!(report.ble_writes_recorded, 4);
        assert!(report.final_scope.is_zero_leaks());
        assert_eq!(report.active_ble_connections_after_shutdown, 0);
        assert_eq!(report.active_ble_subscriptions_after_shutdown, 0);
        assert_eq!(report.remaining_cards_after_shutdown, 0);
    }

    #[tokio::test]
    async fn cli_test_verifies_flydigi_bs2_pro_v3_full_phase2_detail_and_rgb_streaming() {
        let plugin_dir = repo_root().join("plugins").join("flydigi-bs2-pro-v3");
        let fixture = plugin_dir.join("fixtures").join("offline-full.fixture.json");

        let report = run_fixture_test(&plugin_dir, &fixture).await.unwrap();
        assert!(report.ok);
        assert_eq!(report.plugin_id, "flydigi.bs2-pro");
        assert_eq!(report.actions_executed, 15);
        // Includes 0x09 + 0x45 + NAK 0x08 + 0x26 + 0x23 + 0x21 + 0x44 (on/off) + multiple 33-frame RGB streams + 0x46 + 0x0c + 0x48 + 0x0d
        assert!(
            report.ble_writes_recorded >= 100,
            "expected >= 100 BLE writes including multi-color RGB streams and ACK exchanges, got {}",
            report.ble_writes_recorded
        );
        assert!(report.final_scope.is_zero_leaks());
        assert_eq!(report.active_ble_connections_after_shutdown, 0);
        assert_eq!(report.active_ble_subscriptions_after_shutdown, 0);
        assert_eq!(report.active_hardware_leases_after_shutdown, 0);
        assert_eq!(report.remaining_cards_after_shutdown, 0);
    }

    #[tokio::test]
    async fn cli_check_and_test_verify_pc_hardware_control_v3_with_zero_leaks() {
        let plugin_dir = repo_root().join("plugins").join("pc-hardware-control-v3");
        let fixture = plugin_dir.join("fixtures").join("offline-full.fixture.json");

        let check = check_path(&plugin_dir).unwrap();
        assert!(check.ok);
        assert_eq!(check.plugin_id, "mijia.pc-hardware-control");
        assert_eq!(check.runtime_kind, "js");
        assert_eq!(check.expanded_targets, vec!["windows-x64", "windows-arm64"]);

        let report = run_fixture_test(&plugin_dir, &fixture).await.unwrap();
        assert!(report.ok);
        assert_eq!(report.plugin_id, "mijia.pc-hardware-control");
        assert_eq!(report.actions_executed, 16);
        assert_eq!(report.display_writes_recorded, 4);
        assert!(
            report.hardware_writes_recorded >= 6,
            "expected >= 6 L2 hardware writes (power/temp/fan/curve/auto), got {}",
            report.hardware_writes_recorded
        );
        assert!(report.final_scope.is_zero_leaks());
        assert_eq!(report.final_scope.hardware_leases, 0);
        assert_eq!(report.active_hardware_leases_after_shutdown, 0);
        assert_eq!(report.remaining_cards_after_shutdown, 0);
    }

    #[test]
    fn cli_check_verifies_sidecar_rgb_screen_v3_manifest_and_sha256() {
        let src_dir = repo_root().join("plugins").join("sidecar-rgb-screen-v3");
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("bin")).unwrap();
        fs::create_dir_all(tmp.path().join("assets")).unwrap();
        fs::copy(
            src_dir.join("assets").join("rgb-screen.png"),
            tmp.path().join("assets").join("rgb-screen.png"),
        )
        .unwrap();

        // Synthesize deterministic test executable bytes and pin its live SHA-256 into manifest
        // so cross-platform offline `cargo test` passes with zero compiled `.exe` committed to Git.
        let synthetic_bin = b"MZ-offline-synthetic-sidecar-rgb-screen-test-payload";
        let rel_exe = "bin/mijia-sidecar-rgb-screen-windows-x64.exe";
        fs::write(tmp.path().join(rel_exe), synthetic_bin).unwrap();
        let sha = format!("{:x}", Sha256::digest(synthetic_bin));

        let mut manifest_val: Value =
            serde_json::from_str(&fs::read_to_string(src_dir.join("plugin.json")).unwrap())
                .unwrap();
        manifest_val["runtime"]["executable"]["windows-x64"]["sha256"] = Value::String(sha);
        fs::write(
            tmp.path().join("plugin.json"),
            serde_json::to_string_pretty(&manifest_val).unwrap(),
        )
        .unwrap();

        let check = check_path(tmp.path()).unwrap();
        assert!(check.ok);
        assert_eq!(check.plugin_id, "mijia.sidecar-rgb-screen");
        assert_eq!(check.runtime_kind, "sidecar");
        assert_eq!(check.expanded_targets, vec!["windows-x64"]);
        assert_eq!(check.js_files, 0);

        // Tamper 1 byte -> Gate 4 check MUST reject with SHA-256 mismatch!
        let mut tampered = synthetic_bin.to_vec();
        tampered[0] ^= 0xFF;
        fs::write(tmp.path().join(rel_exe), tampered).unwrap();
        let err = check_path(tmp.path()).unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "unexpected error: {err}");
    }

    #[tokio::test]
    async fn cli_check_and_test_verify_home_assistant_v3_with_55_entities_on_macos_and_zero_leaks() {
        let plugin_dir = repo_root().join("plugins").join("home-assistant-v3");
        let fixture = plugin_dir
            .join("fixtures")
            .join("offline-50-devices.fixture.json");

        let check = check_path(&plugin_dir).unwrap();
        assert!(check.ok);
        assert_eq!(check.plugin_id, "mijia.home-assistant");
        assert_eq!(check.runtime_kind, "js");
        assert_eq!(check.expanded_targets.len(), 6);

        let report = run_fixture_test(&plugin_dir, &fixture).await.unwrap();
        assert!(report.ok);
        assert_eq!(report.plugin_id, "mijia.home-assistant");
        assert_eq!(report.peak_cards_registered, 56);
        assert_eq!(report.actions_executed, 5);
        assert!(report.final_scope.is_zero_leaks());
        assert_eq!(report.remaining_cards_after_shutdown, 0);
    }

    #[tokio::test]
    async fn cli_check_and_test_verify_openrgb_v3_on_linux_with_zero_leaks() {
        let plugin_dir = repo_root().join("plugins").join("openrgb-v3");
        let fixture = plugin_dir
            .join("fixtures")
            .join("offline-loopback.fixture.json");

        let check = check_path(&plugin_dir).unwrap();
        assert!(check.ok);
        assert_eq!(check.plugin_id, "mijia.openrgb");
        assert_eq!(check.runtime_kind, "js");
        assert_eq!(check.expanded_targets.len(), 6);

        let report = run_fixture_test(&plugin_dir, &fixture).await.unwrap();
        assert!(report.ok);
        assert_eq!(report.plugin_id, "mijia.openrgb");
        assert_eq!(report.peak_cards_registered, 1);
        assert_eq!(report.actions_executed, 5);
        assert!(report.final_scope.is_zero_leaks());
        assert_eq!(report.final_scope.service_provides, 0);
        assert_eq!(report.final_scope.net_handles, 0);
        assert_eq!(report.remaining_cards_after_shutdown, 0);
    }
}
