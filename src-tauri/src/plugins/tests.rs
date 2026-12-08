use super::*;
use device::{Observed, Transport};
use package::{Direction, Guest};
use serde_json::json;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;

const SAMPLE: &str = include_str!("../../../plugins/example/manifest.json");

fn guest(steps: &[&str], extra: &str) -> Vec<u8> {
    let mut source = format!(
        r#"(module {extra} (memory (export "memory") 1)
        (global $step (mut i32) (i32.const 0))
        (func (export "plugin_buffer_v1") (result i32) i32.const 32768)"#
    );
    for (i, step) in steps.iter().enumerate() {
        let data = step
            .bytes()
            .map(|b| format!("\\{b:02x}"))
            .collect::<String>();
        source.push_str(&format!("(data (i32.const {}) \"{data}\")", i * 1024));
    }
    source.push_str(r#"(func (export "plugin_step_v1") (param i32) (result i32)"#);
    for (i, step) in steps.iter().enumerate() {
        source.push_str(&format!(
            "global.get $step i32.const {i} i32.eq if
            i32.const 32768 i32.const {} i32.const {} memory.copy
            i32.const {} global.set $step i32.const {} return end
            ",
            i * 1024,
            step.len(),
            i + 1,
            step.len()
        ));
    }
    source.push_str(" i32.const 0))");
    wat::parse_str(source).unwrap()
}
fn archive(manifest: &str, wasm: &[u8], wasm_name: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("manifest.json", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(manifest.as_bytes()).unwrap();
    zip.start_file(wasm_name, SimpleFileOptions::default())
        .unwrap();
    zip.write_all(wasm).unwrap();
    zip.finish().unwrap().into_inner()
}
fn local(bytes: &[u8]) -> Origin {
    Origin::File {
        digest: github::sha256(bytes),
        verified_repo: None,
    }
}

#[test]
#[ignore = "requires the local Flydigi and MCHOSE legacy and preset ZIPs"]
fn legacy_detail_packages_can_upgrade_to_presets_and_roll_back() {
    let open = |name| std::fs::read(std::env::var_os(name).unwrap()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path().into()).unwrap();
    for (id, old, new) in [
        ("flydigi-cooler", "MIJIA_TEST_FLYDIGI_DETAIL", "MIJIA_TEST_FLYDIGI_PRESET"),
        ("mchose.hub", "MIJIA_TEST_MCHOSE_DETAIL", "MIJIA_TEST_MCHOSE_PRESET"),
    ] {
        let legacy_bytes = open(old);
        let legacy = package::parse(&legacy_bytes).unwrap();
        let preset_bytes = open(new);
        let preset = package::parse(&preset_bytes).unwrap();
        let legacy_version = legacy.manifest.version.clone();
        assert_eq!(legacy.adapter, preset.adapter);
        for (model, legacy_view) in &legacy.manifest.extensions.views {
            let preset_view = &preset.manifest.extensions.views[model];
            assert_eq!(legacy_view.image, preset_view.image);
            if legacy_view.detail_page.is_some() {
                assert!(!preset_view.sections.is_empty());
            }
            assert!(preset_view.detail_page.is_none());
        }
        store.install(legacy, local(&legacy_bytes), &legacy_bytes).unwrap();
        store.enable(id, true).unwrap();
        assert!(store.manifest(id).unwrap().extensions.views.values().any(|view| view.detail_page.is_some()));
        let preset_version = preset.manifest.version.clone();
        store.install(preset, local(&preset_bytes), &preset_bytes).unwrap();
        assert_eq!(store.manifest(id).unwrap().version, preset_version);
        store.rollback(id).unwrap();
        assert_eq!(store.manifest(id).unwrap().version, legacy_version);
    }
}

#[test]
fn grouped_header_requires_bound_readings_and_a_compatible_client() {
    let mut manifest: Value = serde_json::from_str(SAMPLE).unwrap();
    let controls = manifest["devices"][0]["controls"].as_array_mut().unwrap();
    controls.push(json!({"id":"temperature","label":"温度","kind":"reading","unit":"°C"}));
    controls.push(json!({"id":"speed","label":"转速","kind":"reading","unit":"rpm"}));
    let view = json!({
        "summary":["temperature","speed"],
        "headerLayout":{"metrics":["temperature"],"status":["speed"],"icons":{"speed":"fan"}}
    });
    let check = |manifest: &Value, version: &str| Package::read_manifest(
        &serde_json::to_vec(manifest).unwrap(), Some(&semver::Version::parse(version).unwrap()),
    );
    manifest["extensions"]["views"] = json!({"demo":view});
    manifest["host"] = json!(">=0.1.5");
    assert!(check(&manifest, "0.1.5").unwrap().extensions.views["demo"].header_layout.is_some());
    assert_eq!(check(&manifest, "0.1.4").unwrap_err().kind, "pluginHostVersion");
    manifest["host"] = json!(">=0.1.4");
    assert!(check(&manifest, "0.1.5").unwrap_err().message.contains("0.1.5"));
    manifest["host"] = json!(">=0.2.0");
    assert_eq!(check(&manifest, "0.1.5").unwrap_err().kind, "pluginHostVersion");
    assert!(check(&manifest, "0.2.0").unwrap().extensions.views["demo"].header_layout.is_some());
    manifest["host"] = json!(">=0.1.5");
    let valid = manifest["extensions"]["views"]["demo"].clone();
    for invalid_view in [
        json!({"summary":["temperature","speed"],"headerLayout":{"metrics":["speed"],"status":["speed"],"icons":{}}}),
        json!({"summary":["temperature"],"headerLayout":{"metrics":["temperature"],"status":[],"icons":{"temperature":"fan"}}}),
        json!({"summary":["led"],"headerLayout":{"metrics":["led"],"status":[],"icons":{}}}),
        json!({"summary":[],"headerLayout":{"metrics":[],"status":[],"icons":{}}}),
    ] {
        manifest["extensions"]["views"]["demo"] = invalid_view;
        assert!(check(&manifest, "0.1.5").unwrap_err().message.contains("headerLayout"));
    }
    manifest["extensions"]["views"]["demo"] = valid.clone();
    manifest["extensions"]["views"]["demo"]["productHeader"] = valid["headerLayout"].clone();
    assert!(check(&manifest, "0.1.5").unwrap_err().message.contains("headerLayout"));
    manifest["extensions"]["views"]["demo"].as_object_mut().unwrap().remove("headerLayout");
    manifest["host"] = json!(">=0.1.4");
    assert!(check(&manifest, "0.1.4").unwrap().extensions.views["demo"].product_header.is_some());
}

#[test]
fn accepts_manifests_up_to_one_mib_and_rejects_larger_members() {
    const LIMIT: usize = 1024 * 1024;
    let wasm = guest(&[], "");
    let mut manifest = SAMPLE.to_owned();
    manifest.extend(std::iter::repeat_n(' ', LIMIT - SAMPLE.len()));
    assert_eq!(manifest.len(), LIMIT);
    assert!(package::parse(&archive(&manifest, &wasm, "adapter.wasm")).is_ok());
    let oversized = archive(&(manifest + " "), &wasm, "adapter.wasm");
    assert!(package::parse(&oversized).is_err());
}

#[tokio::test]
#[ignore = "requires downloaded MCHOSE HUB GitHub Release fixture"]
async fn published_mchose_package_installs_with_its_catalog_pin() {
    let path = std::env::var_os("MIJIA_TEST_MCHOSE_RELEASE").unwrap();
    let bytes = std::fs::read(path).unwrap();
    let manifest = package::decode(&bytes).unwrap().manifest;
    let entry = github::bundled_catalog().into_iter().find(|entry|
        entry.id == manifest.id && entry.version == manifest.version
    ).unwrap();
    assert_eq!(github::sha256(&bytes), entry.digest);
    let directory = tempfile::tempdir().unwrap();
    let host = PluginHost {
        root: directory.path().into(),
        client: OnceLock::new(),
        inner: Mutex::new(Inner { store: None, page: None }),
        workers: Semaphore::new(1),
        #[cfg(windows)]
        device_changes: OnceLock::new(),
    };
    let session = Uuid::new_v4();
    host.open(session).unwrap();
    let ticket = host.reserve_preview(session).unwrap();
    let origin = Origin::GitHub { source: github::Source {
        repo: entry.repo.clone(), tag: entry.tag.clone(), digest: entry.digest.clone(),
        asset_id: 1, curated: true, catalog_history: false,
    }};
    let view = host.preview(session, ticket, bytes, origin, PreviewPolicy::Catalog(entry)).await.unwrap();
    assert!(view["confirmation"].is_null());
    let id = serde_json::from_value(view["id"].clone()).unwrap();
    let mut inner = host.state().unwrap();
    let (page, store) = scoped(&mut inner, session).unwrap();
    pending_candidate(page, id).unwrap().verify_confirmation(None).unwrap();
    let candidate = page.candidate.take().unwrap();
    store.install(candidate.package, candidate.origin, &candidate.bytes).unwrap();
    assert_eq!(store.manifest(&manifest.id).unwrap().version, manifest.version);
    assert!(!store.slot(&manifest.id).unwrap().enabled);
}

#[test]
fn untrusted_install_requires_acknowledgement_and_exact_candidate_text() {
    let wasm = guest(&[], "");
    let bytes = archive(SAMPLE, &wasm, "adapter.wasm");
    let package = package::parse(&bytes).unwrap();
    let origin = Origin::GitHub { source: github::Source {
        repo: "community/plugin".into(), tag: "v0.1.0".into(), digest: github::sha256(&bytes),
        asset_id: 1, curated: true, catalog_history: false,
    }};
    let mut entry = github::bundled_catalog().remove(0);
    entry.id = package.manifest.id.clone();
    entry.version = package.manifest.version.clone();
    entry.tag = "v0.1.0".into();
    entry.digest = github::sha256(&bytes);
    entry.repo = "community/plugin".into();
    assert_eq!(installation_confirmation(&package.manifest, &origin, [&entry].into_iter()), None);
    let confirmation = installation_confirmation(&package.manifest, &origin, std::iter::empty());
    assert_eq!(confirmation.as_deref(), Some("community/plugin"));
    // Matching the plugin ID and version alone cannot vouch for a local ZIP.
    entry.repo = "ALittlePandaMan/plugin".into();
    let changed_bytes = Origin::File { digest: "1".repeat(64), verified_repo: None };
    assert_eq!(installation_confirmation(&package.manifest, &changed_bytes, [&entry].into_iter()).as_deref(),
        Some(package.manifest.id.as_str()));

    let mut page = Page::new(Uuid::new_v4());
    let id = Uuid::new_v4();
    page.candidate = Some(Candidate {
        id, created: Instant::now(), origin, package, bytes, update: None,
        confirmation, risk_acknowledged: false,
    });
    let candidate = pending_candidate(&mut page, id).unwrap();
    assert!(candidate.verify_confirmation(Some("community/plugin")).is_err());
    candidate.risk_acknowledged = true;
    assert!(candidate.verify_confirmation(Some("community/plugin ")).is_err());
    assert!(candidate.verify_confirmation(None).is_err());
    assert!(candidate.verify_confirmation(Some("community/plugin")).is_ok());
    assert!(pending_candidate(&mut page, Uuid::new_v4()).is_err());
}

#[test]
fn rejects_path_traversal_unknown_imports_and_unbounded_guest() {
    let good = guest(&[r#"{"type":"value","value":true}"#], "");
    assert!(package::parse(&archive(SAMPLE, &good, "../adapter.wasm")).is_err());
    assert!(package::parse(&archive(SAMPLE, &good, "adapter.wasm")).is_ok());
    let imports = guest(&[], r#"(import "wasi" "open" (func))"#);
    assert!(package::parse(&archive(SAMPLE, &imports, "adapter.wasm")).is_err());
    let busy = wat::parse_str(
        r#"(module (memory (export "memory") 1)
        (func (export "plugin_buffer_v1") (result i32) i32.const 32768)
        (func (export "plugin_step_v1") (param i32) (result i32)
        (loop $forever br $forever) i32.const 0))"#,
    )
    .unwrap();
    assert!(Guest::new(&busy).unwrap().step(&Value::Null).is_err());
}

#[test]
fn plugin_install_reopen_update_reject_rollback_and_remove() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let wasm = guest(&[r#"{"type":"value","value":true}"#], "");
    let first = archive(SAMPLE, &wasm, "adapter.wasm");
    let second = archive(&SAMPLE.replace("0.1.0", "0.2.0"), &wasm, "adapter.wasm");
    let mut store = Store::open(root.into()).unwrap();
    let id = "demo.mock.hid";
    assert!(store
        .install(package::parse(&first).unwrap(), local(&second), &first)
        .is_err());
    assert!(store.list().installed.is_empty());
    store
        .install(package::parse(&first).unwrap(), local(&first), &first)
        .unwrap();
    assert!(!store.slot(id).unwrap().enabled);
    store.enable(id, true).unwrap();
    let mut reopened = Store::open(root.into()).unwrap();
    assert!(reopened.slot(id).unwrap().enabled);
    assert!(package::parse(&archive(SAMPLE, &[], "adapter.wasm")).is_err());
    assert_eq!(reopened.manifest(id).unwrap().version, "0.1.0");
    reopened
        .install(package::parse(&second).unwrap(), local(&second), &second)
        .unwrap();
    assert!(!reopened.slot(id).unwrap().enabled);
    assert_eq!(reopened.manifest(id).unwrap().version, "0.2.0");
    reopened.rollback(id).unwrap();
    assert_eq!(reopened.manifest(id).unwrap().version, "0.1.0");
    reopened.uninstall(id).unwrap();
    assert!(Store::open(root.into())
        .unwrap()
        .list()
        .installed
        .is_empty());
}

#[test]
fn historical_release_requires_explicit_selection_and_preserves_catalog_source() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path().into()).unwrap();
    let wasm = guest(&[r#"{"type":"value","value":true}"#], "");
    let first = archive(SAMPLE, &wasm, "adapter.wasm");
    let second = archive(&SAMPLE.replace("0.1.0", "0.2.0"), &wasm, "adapter.wasm");
    let origin = |bytes: &[u8], tag: &str, curated, catalog_history| Origin::GitHub {
        source: github::Source {
            repo: "demo/adapter".into(),
            tag: tag.into(),
            digest: github::sha256(bytes),
            asset_id: 1,
            curated,
            catalog_history,
        },
    };
    let latest = origin(&second, "v0.2.0", true, false);
    let history = origin(&first, "v0.1.0", false, true);
    let id = "demo.mock.hid";
    store.install(package::parse(&first).unwrap(), local(&first), &first).unwrap();
    assert!(store.install(package::parse(&second).unwrap(), latest.clone(), &second).is_err());
    store.install_version(package::parse(&second).unwrap(), latest.clone(), &second,
        InstallMode::Release { history: false, verified_file: true }).unwrap();
    assert!(store.install(package::parse(&first).unwrap(), history.clone(), &first).is_err());
    let mode = InstallMode::Release { history: true, verified_file: false };
    let wrong_source = origin(&first, "v0.1.0", false, false);
    assert!(store.install_version(package::parse(&first).unwrap(), wrong_source, &first, mode).is_err());
    assert_eq!(store.slot(id).unwrap().current, latest);
    store.install_version(package::parse(&first).unwrap(), history.clone(), &first, mode).unwrap();
    let reopened = Store::open(directory.path().into()).unwrap();
    assert_eq!(reopened.slot(id).unwrap().current, history);
    assert_eq!(reopened.slot(id).unwrap().previous, Some(latest));
}

#[test]
fn auto_connect_matches_enabled_interfaces_and_cancels_removed_devices() {
    let directory = tempfile::tempdir().unwrap();
    let wasm = guest(&[r#"{"type":"value","value":true}"#], "");
    let zip = archive(SAMPLE, &wasm, "adapter.wasm");
    let package = package::parse(&zip).unwrap();
    let plugin_id = package.manifest.id.clone();
    let selector = package.manifest.devices[0].interfaces[0].clone();
    let hardware = [
        Device {
            path: "matching".into(),
            selector: selector.clone(),
        },
        Device {
            path: "ordinary".into(),
            selector: package::Selector {
                usage: selector.usage + 1,
                ..selector
            },
        },
    ]
    .map(ConnectedDevice::Hid);
    let mut store = Store::open(directory.path().into()).unwrap();
    store.install(package, local(&zip), &zip).unwrap();
    let mut page = Page::new(Uuid::new_v4());
    assert!(page
        .reconcile(&store, &hardware, &ProbeResults::new())
        .is_empty());

    store.enable(&plugin_id, true).unwrap();
    let matches = page.reconcile(&store, &hardware, &ProbeResults::new());
    assert_eq!(matches.len(), 1);
    let id = matches[0].id;
    let endpoint = &page.endpoints[&id];
    assert_eq!(endpoint.device.path(), "matching");
    assert!(endpoint.send);
    let lifetime = endpoint.cancel.clone();
    assert_eq!(
        page.reconcile(&store, &hardware, &ProbeResults::new())[0].id,
        id
    );

    assert!(page
        .reconcile(&store, &hardware[1..], &ProbeResults::new())
        .is_empty());
    assert!(lifetime.is_cancelled());
    let reconnected = page.reconcile(&store, &hardware, &ProbeResults::new());
    let replugged = reconnected[0].id;
    assert_eq!(reconnected[0].card_id, matches[0].card_id);
    assert_ne!(reconnected[0].card_id, peripheral_card_id(&plugin_id, &matches[0].model_id, &hardware[1]));
    assert_ne!(id, replugged);

    let lifetime = page.endpoints[&replugged].cancel.clone();
    store.enable(&plugin_id, false).unwrap();
    page.forget_plugin(&plugin_id);
    assert!(lifetime.is_cancelled());
    assert!(page
        .reconcile(&store, &hardware, &ProbeResults::new())
        .is_empty());
}

#[derive(Default)]
struct Fixture {
    value: u8,
    count: usize,
}

#[test]
fn shared_receiver_uses_one_probe_and_rebinds_on_new_identity() {
    let directory = tempfile::tempdir().unwrap();
    let mut manifest: Value = serde_json::from_str(SAMPLE).unwrap();
    let mut first = manifest["devices"][0].clone();
    let mut second = first.clone();
    first["probe"] = "receiver".into();
    second["probe"] = "receiver".into();
    second["id"] = "second".into();
    manifest["devices"] = serde_json::json!([first, second]);
    manifest["probes"] = serde_json::json!([{"id":"receiver","reports":[
        {"direction":"input","id":7,"length":3,"operations":["read"]}
    ]}]);
    let wasm = guest(&[r#"{"type":"value","value":true}"#], "");
    let invalid = archive(
        &manifest
            .to_string()
            .replace("\"probe\":\"receiver\"", "\"probe\":\"missing\""),
        &wasm,
        "adapter.wasm",
    );
    assert!(package::parse(&invalid).is_err());
    let zip = archive(&manifest.to_string(), &wasm, "adapter.wasm");
    let package = package::parse(&zip).unwrap();
    let plugin = package.manifest.id.clone();
    let hardware = [Device {
        path: "shared".into(),
        selector: package.manifest.devices[0].interfaces[0].clone(),
    }];
    let first_id = package.manifest.devices[0].id.clone();
    let mut store = Store::open(directory.path().into()).unwrap();
    let source = local(&zip);
    let digest = source.digest().to_owned();
    store.install(package, source, &zip).unwrap();
    let mut page = Page::new(Uuid::new_v4());
    let detected = hardware.clone().map(ConnectedDevice::Hid);
    assert!(page.probe_jobs(&store, &hardware).is_empty());
    store.enable(&plugin, true).unwrap();
    assert_eq!(page.probe_jobs(&store, &hardware).len(), 1);
    let key = (plugin.clone(), "shared".into());
    let mut results = ProbeResults::from([(key.clone(), (digest.clone(), None))]);
    assert!(page.reconcile(&store, &detected, &results).is_empty());
    results.get_mut(&key).unwrap().1 = Some(first_id.clone());
    let first = &page.reconcile(&store, &detected, &results)[0];
    assert_eq!(first.model_id, first_id);
    let cancel = page.endpoints[&first.id].cancel.clone();
    let lock = page.endpoints[&first.id].lock.clone();
    results.get_mut(&key).unwrap().1 = None;
    assert_eq!(page.reconcile(&store, &detected, &results)[0].id, first.id);
    results.get_mut(&key).unwrap().1 = Some("second".into());
    let matched = &page.reconcile(&store, &detected, &results)[0];
    assert!(cancel.is_cancelled());
    assert_eq!(matched.model_id, "second");
    assert!(Arc::ptr_eq(&lock, &page.endpoints[&matched.id].lock));
    results.get_mut(&key).unwrap().1 = Some("unknown".into());
    assert!(page.reconcile(&store, &detected, &results).is_empty());
}
impl Transport for Fixture {
    fn exchange(
        &mut self,
        direction: Direction,
        id: u8,
        _: usize,
        data: &[u8],
        _: Instant,
        _: &CancellationToken,
    ) -> Result<Vec<u8>> {
        self.count += 1;
        match direction {
            Direction::SetFeature => {
                self.value = data[1];
                Ok(Vec::new())
            }
            Direction::GetFeature => Ok(vec![id, self.value]),
            _ => Err(offline()),
        }
    }
}

#[test]
#[ignore = "requires the locally packaged MCHOSE release asset"]
fn packaged_mchose_rebinds_and_confirms_a_write_with_mock_hid() {
    struct Scripted(std::collections::VecDeque<(Direction, Vec<u8>)>);
    impl Transport for Scripted {
        fn exchange(
            &mut self,
            direction: Direction,
            id: u8,
            length: usize,
            data: &[u8],
            _: Instant,
            _: &CancellationToken,
        ) -> Result<Vec<u8>> {
            let (expected, report) = self.0.pop_front().expect("unexpected HID exchange");
            assert_eq!((direction, id, length), (expected, report[0], report.len()));
            if direction.sends() {
                assert_eq!(data, report);
                Ok(Vec::new())
            } else {
                assert!(data.is_empty());
                Ok(report)
            }
        }
    }
    fn report(command: u8, count: u8, payload: &[u8]) -> Vec<u8> {
        let mut frame = vec![0; 17];
        frame[..6].copy_from_slice(&[8, command, 0, 0, 0, count]);
        frame[6..6 + payload.len()].copy_from_slice(payload);
        frame[16] = 85i32.wrapping_sub(frame.iter().map(|&byte| i32::from(byte)).sum()) as u8;
        frame
    }
    fn identify(model: u8) -> [(Direction, Vec<u8>); 2] {
        [
            (Direction::Output, report(1, 8, &[10, 11, 12, 13])),
            (
                Direction::Input,
                report(1, 8, &[0, 0, 0, 0, 0x15, model, 0, 0]),
            ),
        ]
    }
    fn connected(model: u8) -> Scripted {
        Scripted(
            [
                (Direction::Output, report(3, 0, &[])),
                (Direction::Input, report(3, 1, &[1])),
            ]
            .into_iter()
            .chain(identify(model))
            .collect(),
        )
    }
    fn input_frame(command: u16, payload: &[u8]) -> Vec<u8> {
        let mut frame = vec![0; 64];
        let [low, high] = command.to_le_bytes();
        frame[..8].copy_from_slice(&[0x4d, 1, 1, payload.len() as u8, low, high, 0, 0]);
        let end = 8 + payload.len();
        frame[8..end].copy_from_slice(payload);
        frame[end] = frame[2..end]
            .iter()
            .fold(0, |checksum, byte| checksum ^ byte);
        frame
    }
    struct Receiver {
        product_id: u16,
        reports: Scripted,
    }
    impl Transport for Receiver {
        fn hid_product_id(&self) -> Option<u16> {
            Some(self.product_id)
        }
        fn exchange(&mut self, direction: Direction, id: u8, length: usize, data: &[u8], deadline: Instant, cancel: &CancellationToken) -> Result<Vec<u8>> {
            self.reports.exchange(direction, id, length, data, deadline, cancel)
        }
    }
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(|| {
            let path = std::env::var_os("MIJIA_MCHOSE_TEST_ZIP").expect("MIJIA_MCHOSE_TEST_ZIP");
            let bytes = std::fs::read(path).unwrap();
            let package = package::parse(&bytes).unwrap();
            assert!(package
                .manifest
                .devices
                .iter()
                .all(|model| model.bluetooth_names.is_empty()));

            let m7 = package.manifest.devices.iter().find(|model| model.id == "m7").unwrap();
            let rate = m7.controls.iter().find(|control| control.id == "polling-rate").unwrap();
            let feature = |id: u8, command: u8, payload: &[u8], length: usize| {
                let mut report = vec![255; length];
                report[0] = id;
                report[1] = !command;
                for (index, byte) in payload.iter().enumerate() { report[index + 2] = !byte; }
                report
            };
            let info = [0x37, 0x38, 0x20, 0, 5, 0, 0, 0, 0x30, 61, 0];
            let mut profile = [0; 63];
            profile[2] = 0x50; // The hardware can still report an old rate from another receiver.
            profile[16] = 1;
            for (product_id, top) in [(0x1021, 1000), (0x1020, 8000)] {
                let mut receiver = Receiver { product_id, reports: Scripted([
                    (Direction::SetFeature, feature(17, 6, &[], 21)),
                    (Direction::GetFeature, feature(17, 6, &info, 21)),
                    (Direction::SetFeature, feature(18, 0x67, &[], 65)),
                    (Direction::GetFeature, feature(18, 0x67, &profile, 65)),
                ].into()) };
                let observed = device::run(&mut receiver, &package.adapter, m7, rate, Operation::Read, None, true, &CancellationToken::new())
                    .unwrap().unwrap().into_observed().unwrap();
                assert_eq!(observed.value, 8000);
                assert_eq!(observed.options.and_then(|values| values.last().copied()), Some(top));
                assert!(receiver.reports.0.is_empty());
            }

            let modern = package
                .manifest
                .devices
                .iter()
                .filter(|model| model.probe.as_deref() == Some("hub-input-mouse"))
                .collect::<Vec<_>>();
            assert_eq!(modern.len(), 23);
            for model in modern {
                let dpi = model
                    .controls
                    .iter()
                    .find(|control| control.id == "dpi")
                    .unwrap();
                assert!(dpi.kind == Kind::Range);
                let battery = model
                    .controls
                    .iter()
                    .find(|control| control.id == "battery")
                    .unwrap();
                assert!(device::run(
                    &mut Scripted(Default::default()),
                    &package.adapter,
                    model,
                    battery,
                    Operation::Write,
                    Some(1600.into()),
                    true,
                    &CancellationToken::new()
                )
                .is_err());
            }

            let model = package.manifest.devices.iter().find(|model| model.id == "a5-v3-pro").unwrap();
            let rate = model.controls.iter().find(|control| control.id == "polling-rate").unwrap();
            let cancel = CancellationToken::new();
            for (mode, rate_offset, transport) in [(1, 1, "usb"), (2, 2, "radio")] {
                let info = [0x37, 0x38, 0x35, 0x40, 3, 0, 0, 0, 0, 0, mode, 0, 55, 0];
                let query = |command, payload: &[u8]| [
                    (Direction::Output, input_frame(command, &[])),
                    (Direction::Input, input_frame(command, payload)),
                ];
                let mut profile = [1, 0x31, 0x41, 5, 0, 0x20, 0, 8, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                let original = profile;
                let rate_for = |profile: &[u8]| if profile[rate_offset] == 0x21 { 500 } else if mode == 1 { 1000 } else { 2000 };
                let transactions = |profile: &[u8]| query(0x900, &info).into_iter().chain(query(2, profile));
                let scope = format!("a5-v3-pro-{}-1", transport);
                let observed_rate = |profile: &[u8]| {
                    let mut wire = Scripted(transactions(profile).collect());
                    let value = device::run(&mut wire, &package.adapter, model, rate, Operation::Read,
                        None, true, &cancel).unwrap().unwrap().into_observed().unwrap();
                    assert!(wire.0.is_empty());
                    assert_eq!(value.value, rate_for(profile));
                    assert_eq!(value.scope.as_deref(), Some(scope.as_str()));
                };
                observed_rate(&profile);
                for next in [0x21, original[rate_offset]] {
                    let mut updated = profile;
                    updated[rate_offset] = next;
                    let mut wire = Scripted(transactions(&profile)
                        .chain(query(2, &profile)).chain(query(0x900, &info))
                        .chain([
                            (Direction::Output, input_frame(0x102, &updated)),
                            (Direction::Input, input_frame(0x900, &info)),
                            (Direction::Input, input_frame(0x102, &updated)),
                        ]).collect());
                    let receipt = device::run(&mut wire, &package.adapter, model, rate, Operation::Write,
                        Some(rate_for(&updated).into()), true, &cancel).unwrap().unwrap();
                    assert!(matches!(receipt, device::ControlResult::Submitted { scope: sent } if sent == scope));
                    assert!(wire.0.is_empty());
                    profile = updated;
                    observed_rate(&profile);
                }
                assert_eq!(profile, original);
            }

            let directory = tempfile::tempdir().unwrap();
            let mut store = Store::open(directory.path().into()).unwrap();
            let origin = local(&bytes);
            let plugin = package.manifest.id.clone();
            let receiver = Device {
                path: "mock-a5".into(),
                selector: package
                    .manifest
                    .devices
                    .iter()
                    .find(|model| model.id == "a5-pro-max-24g")
                    .unwrap()
                    .interfaces[0]
                    .clone(),
            };
            let wasm = package.adapter.clone();
            store.install(package, origin.clone(), &bytes).unwrap();
            let mut page = Page::new(Uuid::new_v4());
            assert!(page
                .probe_jobs(&store, std::slice::from_ref(&receiver))
                .is_empty());
            store.enable(&plugin, true).unwrap();
            drop(store);
            let mut store = Store::open(directory.path().into()).unwrap();
            let detected = [
                ConnectedDevice::Hid(receiver.clone()),
                ConnectedDevice::Bluetooth(bluetooth::Peripheral {
                    id: "mock-paired-g87".into(),
                    name: "MCHOSE G87 5.0".into(),
                    connected: true,
                    battery: Some(76),
                    low_energy: true,
        paired: true,
                }),
            ];
            let mut mapped = ProbeResults::new();
            for (number, model_id) in [(3, "a5-pro-max-24g"), (2, "a5-pro-24g")] {
                let mut jobs = page.probe_jobs(&store, std::slice::from_ref(&receiver));
                assert_eq!(jobs.len(), 1);
                let job = jobs.pop().unwrap();
                let mut script = Scripted(identify(number).into());
                let identity =
                    device::identify(&mut script, &wasm, &job.rule, &job.cancel).unwrap();
                assert!(script.0.is_empty());
                assert_eq!(identity, model_id);
                mapped.insert(
                    (plugin.clone(), receiver.path.clone()),
                    (origin.digest().into(), Some(identity)),
                );
                let endpoint = page.reconcile(&store, &detected, &mapped);
                assert_eq!(endpoint.len(), 1);
                assert!(!endpoint[0].bluetooth);
                assert_eq!(endpoint[0].model_id, model_id);
            }
            let model = store
                .manifest(&plugin)
                .unwrap()
                .devices
                .iter()
                .find(|model| model.id == "a5-pro-24g")
                .unwrap();
            let rate = model
                .controls
                .iter()
                .find(|control| control.id == "polling-rate")
                .unwrap();
            let cancel = CancellationToken::new();
            let mut write = connected(2);
            let setting = report(7, 2, &[2, 83]);
            write.0.extend([
                (Direction::Output, setting.clone()),
                (Direction::Input, setting),
            ]);
            device::run(
                &mut write,
                &wasm,
                model,
                rate,
                Operation::Write,
                Some(500.into()),
                true,
                &cancel,
            )
            .unwrap();
            assert!(write.0.is_empty());
            let mut confirm = connected(2);
            confirm.0.extend([
                (Direction::Output, report(8, 1, &[])),
                (Direction::Input, report(8, 1, &[2])),
            ]);
            let value = device::run(
                &mut confirm,
                &wasm,
                model,
                rate,
                Operation::Read,
                None,
                true,
                &cancel,
            )
            .unwrap()
            .unwrap();
            assert_eq!(value.into_observed().unwrap().value, 500);
            assert!(confirm.0.is_empty());

            let installed = store.manifest(&plugin).unwrap();
            let g7 = installed
                .devices
                .iter()
                .find(|model| model.id == "g7-max-24g")
                .unwrap();
            let bytes64 = |data: &[u8]| {
                let mut result = vec![0; 64];
                result[..data.len()].copy_from_slice(data);
                result
            };
            let mut identity = bytes64(&[3, 0, 0, 0, 2]);
            identity[8..14].copy_from_slice(&9895604650004u64.to_be_bytes()[2..]);
            let mut status = Scripted(
                [
                    (
                        Direction::SetFeature,
                        bytes64(&[3, 0x21, 0x50, 0, 2, 0x4f, 0x80]),
                    ),
                    (Direction::GetFeature, identity),
                    (Direction::SetFeature, bytes64(&[3, 0x98, 0x50, 0, 1, 0x47])),
                    (Direction::GetFeature, bytes64(&[3, 0, 0, 0, 1, 0, 1])),
                    (
                        Direction::SetFeature,
                        bytes64(&[3, 0x22, 0x50, 0, 2, 0x4f, 0x81]),
                    ),
                    (Direction::GetFeature, bytes64(&[3, 0, 0, 0, 2, 0, 46])),
                ]
                .into(),
            );
            let battery = g7
                .controls
                .iter()
                .find(|control| control.id == "battery")
                .unwrap();
            let observed = device::run(
                &mut status,
                &wasm,
                g7,
                battery,
                Operation::Read,
                None,
                true,
                &cancel,
            )
            .unwrap()
            .unwrap();
            assert_eq!(observed.into_observed().unwrap().value, 46);
            assert!(status.0.is_empty());
            store.uninstall(&plugin).unwrap();
            assert!(page
                .reconcile(&store, &[ConnectedDevice::Hid(receiver)], &mapped)
                .is_empty());
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn writes_and_live_reads_are_bounded_on_a_windows_worker_stack() {
    std::thread::Builder::new().stack_size(1024 * 1024).spawn(|| {
        let write = guest(&[r#"{"type":"exchange","direction":"setFeature","id":1,"length":2,"data":[1,1]}"#,
            r#"{"type":"submitted"}"#], "");
        let read = guest(&[r#"{"type":"exchange","direction":"getFeature","id":1,"length":2}"#,
            r#"{"type":"value","value":true}"#], "");
        let package = package::parse(&archive(SAMPLE, &write, "adapter.wasm")).unwrap();
        let model = &package.manifest.devices[0];
        let control = &model.controls[0];
        let cancel = CancellationToken::new();
        let mut fake = Fixture::default();
        let change = Some(Value::Bool(true));
        assert!(device::run(&mut fake, &write, model, control, Operation::Write, change.clone(), false, &cancel).is_err());
        let wrong = guest(&[r#"{"type":"exchange","direction":"setFeature","id":2,"length":2,"data":[2,1]}"#], "");
        assert!(device::run(&mut fake, &wrong, model, control, Operation::Write, change.clone(), true, &cancel).is_err());
        assert_eq!(fake.count, 0);
        assert!(device::run(&mut fake, &write, model, control, Operation::Write, change, true, &cancel).unwrap().is_none());
        assert_eq!(fake.value, 1);
        let Observed { value, .. } = device::run(&mut fake, &read, model, control, Operation::Read, None, false, &cancel).unwrap().unwrap().into_observed().unwrap();
        assert_eq!(value, Value::Bool(true));
        cancel.cancel();
        assert!(device::run(&mut fake, &read, model, control, Operation::Read, None, false, &cancel).is_err());
        assert_eq!(fake.count, 2);
    }).unwrap().join().unwrap();
}

#[test]
fn paired_bluetooth_is_status_only_and_same_model_endpoints_keep_their_identity() {
    let directory = tempfile::tempdir().unwrap();
    let mut manifest: Value = serde_json::from_str(SAMPLE).unwrap();
    manifest["devices"][0]["bluetoothNames"] = serde_json::json!(["MCHOSE Example 5.0"]);
    let wasm = guest(&[r#"{"type":"value","value":true}"#], "");
    manifest["extensions"]["permissions"] = serde_json::json!(["hid", "bluetoothStatus"]);
    let bytes = archive(&manifest.to_string(), &wasm, "adapter.wasm");
    let package = package::parse(&bytes).unwrap();
    let plugin = package.manifest.id.clone();
    let mut store = Store::open(directory.path().into()).unwrap();
    store.install(package, local(&bytes), &bytes).unwrap();
    store.enable(&plugin, true).unwrap();
    let mut page = Page::new(Uuid::new_v4());
    let mock = |id: &str, name: &str, connected| {
        ConnectedDevice::Bluetooth(bluetooth::Peripheral {
            id: id.into(),
            name: name.into(),
            connected,
            battery: Some(0),
            low_energy: true,
        paired: true,
        })
    };
    let devices = [
        mock("one", "mchose example 5.0", true),
        mock("two", "MCHOSE Example 5.0", true),
        mock("three", "MCHOSE Example 5.0 SE", true),
    ];
    let endpoints = page.reconcile(&store, &devices, &ProbeResults::new());
    assert_eq!(endpoints.len(), 2);
    assert!(endpoints
        .iter()
        .all(|endpoint| endpoint.bluetooth && !page.endpoints[&endpoint.id].send));
    let first = endpoints[0].id;
    let second = endpoints[1].id;
    assert_ne!(first, second);
    let updated = [mock("one", "mchose example 5.0", false), devices[1].clone()];
    let endpoints = page.reconcile(&store, &updated, &ProbeResults::new());
    assert_eq!((endpoints[0].id, endpoints[1].id), (first, second));
    assert!(
        matches!(&page.endpoints[&first].device, ConnectedDevice::Bluetooth(device) if !device.connected)
    );
}

#[test]
#[ignore = "requires the locally packaged MCHOSE release asset"]
fn packaged_qhw_round_trips_polling_rate_on_usb_and_radio() {
    struct Keyboard {
        profile: [u8; 11],
        pending: Option<Vec<u8>>,
        wireless: bool,
        pid: u16,
        refuse: bool,
        writes: usize,
    }
    impl Transport for Keyboard {
        fn exchange(
            &mut self,
            direction: Direction,
            id: u8,
            length: usize,
            data: &[u8],
            _: Instant,
            _: &CancellationToken,
        ) -> Result<Vec<u8>> {
            assert_eq!((id, length), (77, 32));
            if direction == Direction::Output {
                assert!(self.pending.replace(data.to_vec()).is_none());
                return Ok(Vec::new());
            }
            assert_eq!(direction, Direction::Input);
            let request = self.pending.take().expect("reply without a request");
            let command = u16::from_le_bytes([request[4], request[5]]);
            let body = match command {
                0x0900 => {
                    let mut bytes = vec![0; 20];
                    bytes[..2].copy_from_slice(&[0x37, 0x38]);
                    bytes[2..4].copy_from_slice(&self.pid.to_le_bytes());
                    bytes[10] = if self.wireless { 2 } else { 1 };
                    bytes[14] = 8;
                    bytes[15] = 0xe5; // slot zero is remapped to profile one
                    bytes
                }
                0x0205 => {
                    assert_eq!(&request[8..9], &[1]);
                    self.profile.to_vec()
                }
                0x030b => {
                    self.writes += 1;
                    if self.refuse {
                        vec![1]
                    } else {
                        assert_eq!(request[3], 11);
                        assert_eq!(&request[8..18], &self.profile[..10]);
                        self.profile[10] = request[18];
                        vec![0]
                    }
                }
                _ => panic!("unexpected command {command:#x}"),
            };
            let mut reply = request;
            reply[3] = body.len() as u8;
            reply[8..].fill(0);
            let end = 8 + body.len();
            reply[8..end].copy_from_slice(&body);
            reply[end] = reply[2..end]
                .iter()
                .fold(0, |checksum, byte| checksum ^ byte);
            Ok(reply)
        }
    }

    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(|| {
            let path = std::env::var_os("MIJIA_MCHOSE_TEST_ZIP").unwrap();
            let package = package::parse(&std::fs::read(path).unwrap()).unwrap();
            let cancel = CancellationToken::new();
            let models = package
                .manifest
                .devices
                .iter()
                .filter(|model| {
                    matches!(
                        model.id.as_str(),
                        "k87-v3-usb"
                            | "k87-v3-24g"
                            | "g87-v3-usb"
                            | "g87-v3-24g"
                            | "g98-v3-usb"
                            | "g98-v3-24g"
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(models.len(), 6);
            for model in models {
                let pid = if model.id.starts_with("k87") {
                    0x2023
                } else if model.id.starts_with("g87") {
                    0x2029
                } else {
                    0x2025
                };
                let control = model
                    .controls
                    .iter()
                    .find(|control| control.id == "polling-rate")
                    .unwrap();
                let original = [1, 4, 10, 0, 5, 17, 19, 2, 0, 0x70, 4];
                let mut keyboard = Keyboard {
                    profile: original,
                    pending: None,
                    wireless: model.id.ends_with("-24g"),
                    pid,
                    refuse: false,
                    writes: 0,
                };
                let run = |transport: &mut Keyboard, operation, value| {
                    device::run(
                        transport,
                        &package.adapter,
                        model,
                        control,
                        operation,
                        value,
                        true,
                        &cancel,
                    )
                };
                let read = |transport: &mut Keyboard| {
                    run(transport, Operation::Read, None)
                        .unwrap()
                        .unwrap()
                        .into_observed()
                        .unwrap()
                };
                assert_eq!(read(&mut keyboard).value, 1000);
                for target in [8000, 4000, 2000, 1000] {
                    let receipt = run(&mut keyboard, Operation::Write, Some(target.into()))
                        .unwrap()
                        .unwrap();
                    let device::ControlResult::Submitted { scope } = receipt else {
                        panic!("missing submission scope")
                    };
                    let confirmed = read(&mut keyboard);
                    assert_eq!(confirmed.value, target);
                    assert_eq!(confirmed.scope.as_deref(), Some(scope.as_str()));
                }
                assert_eq!(keyboard.profile, original);
                keyboard.refuse = true;
                assert!(run(&mut keyboard, Operation::Write, Some(8000.into())).is_err());
                assert_eq!(keyboard.writes, 5);
                assert_eq!(read(&mut keyboard).value, 1000);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn unknown_v2_plugin_roundtrips_settings_and_rejects_undeclared_access() {
    let wasm=guest(&[r#""hello""#],"");
    let manifest=include_str!("../../../plugins/example-tool/manifest.json");
    let bytes=archive(manifest,&wasm,"adapter.wasm");
    let package=package::parse(&bytes).unwrap();
    let id=package.manifest.id.clone();
    let digest=github::sha256(&bytes);
    let root=tempfile::tempdir().unwrap();
    let mut store=Store::open(root.path().into()).unwrap();
    store.install(package,local(&bytes),&bytes).unwrap();
    assert!(!store.slot(&id).unwrap().enabled);
    let action=store.manifest(&id).unwrap().extensions.actions[0].id.clone();
    assert!(store.admitted_action(&id,&digest,&action).is_err());
    store.enable(&id,true).unwrap();
    assert!(store.admitted_action(&id,&digest,&action).is_ok());
    assert!(store.admitted_action(&id,"stale",&action).is_err());
    assert!(store.admitted_action(&id,&digest,"other").is_err());
    assert!(store.configure(&id,&digest,"name",Value::from("测试")).is_ok());
    assert!(store.configure(&id,&digest,"punctuation",Value::from("unknown")).is_err());
    assert!(store.configure(&id,&digest,"undeclared",Value::Null).is_err());
    let mut reopened=Store::open(root.path().into()).unwrap();
    assert_eq!(reopened.settings(&id)["name"],"测试");
    assert!(reopened.configure(&id,"stale","name",Value::from("覆盖")).is_err());
    let mut data:Value=serde_json::from_str(manifest).unwrap();
    data["extensions"]["actions"][0]["kind"]="homeRead".into();
    assert!(package::parse(&archive(&data.to_string(),&wasm,"adapter.wasm")).is_err());
    data["extensions"]["actions"][0]["kind"]="local".into();
    data["extensions"]["settings"][0]["unexpected"]=true.into();
    assert!(package::parse(&archive(&data.to_string(),&wasm,"adapter.wasm")).is_err());
    reopened.uninstall(&id).unwrap();
    let cleared=Store::open(root.path().into()).unwrap();
    assert!(cleared.slot(&id).is_none());
    assert!(!root.path().join(format!("{digest}.zip")).exists());
}

#[test]
#[ignore="set MIJIA_TEST_PLUGIN_ZIP to a separately built local plugin"]
fn independent_tool_zip_runs_without_host_registration(){
 let bytes=std::fs::read(std::env::var_os("MIJIA_TEST_PLUGIN_ZIP").unwrap()).unwrap();
 let package=package::parse(&bytes).unwrap();
 let id=package.manifest.id.clone();
 let root=tempfile::tempdir().unwrap();
 let mut store=Store::open(root.path().into()).unwrap();
 store.install(package,local(&bytes),&bytes).unwrap();
 store.enable(&id,true).unwrap();
 let action=&store.manifest(&id).unwrap().extensions.actions[0].id;
 let origin=&store.slot(&id).unwrap().current;
 let module=super::package::adapter_at(root.path(),origin).unwrap();
 let output:Value=Guest::new(&module).unwrap().invoke(&serde_json::json!({"action":action,"settings":store.settings(&id)})).unwrap();
 assert_eq!(output,"你好，访客！");
}

#[test]
fn disabling_a_plugin_and_replacing_the_page_cancel_only_the_owned_operations() {
    let mut page=Page::new(Uuid::new_v4());
    let first=page.cancel.child_token();
    let second=page.cancel.child_token();
    page.probe_scopes.insert("fixture.first".into(),first.clone());
    page.probe_scopes.insert("fixture.second".into(),second.clone());
    page.forget_plugin("fixture.first");
    assert!(first.is_cancelled());
    assert!(!second.is_cancelled());
    page.replace_session(Uuid::new_v4());
    assert!(second.is_cancelled());
    assert!(!page.cancel.is_cancelled());
}

#[test]
fn installed_v1_can_only_be_uninstalled_before_installing_v2() {
    let root = tempfile::tempdir().unwrap();
    let wasm = guest(&[], "");
    let legacy = archive(r#"{"pluginApi":1}"#, &wasm, "adapter.wasm");
    let origin = local(&legacy);
    let id = "demo.mock.hid";
    let path = root.path().join("installed.json");
    let blob = root.path().join(format!("{}.zip", origin.digest()));
    let saved = serde_json::json!({id: {"current": origin, "enabled": true}});
    std::fs::write(&path, saved.to_string()).unwrap();
    std::fs::write(&blob, &legacy).unwrap();
    let mut store = Store::open(root.path().into()).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved.to_string());
    assert!(blob.is_file());
    assert!(store.list().installed.is_empty());
    let list = store.list();
    assert_eq!(list.broken[0].issue.kind, "pluginLegacyApi");
    assert!(list.broken[0].issue.message.contains("请先卸载"));
    assert_eq!(store.enable(id, true).unwrap_err().kind, "pluginLegacyApi");
    assert!(store.rollback(id).is_err());
    let current = archive(SAMPLE, &wasm, "adapter.wasm");
    let install = |store: &mut Store| {
        store.install(package::parse(&current).unwrap(), local(&current), &current)
    };
    assert_eq!(install(&mut store).unwrap_err().kind, "pluginLegacyApi");
    store.uninstall(id).unwrap();
    assert!(!blob.exists());
    install(&mut store).unwrap();
    assert!(store.list().broken.is_empty());
    assert!(store.rollback(id).is_err());

    // A v1 rollback copy left by an earlier client is never offered or loaded.
    std::fs::write(&blob, &legacy).unwrap();
    let saved = serde_json::json!({id: {"current": local(&current), "previous": origin, "enabled": true}});
    std::fs::write(&path, saved.to_string()).unwrap();
    let mut reopened = Store::open(root.path().into()).unwrap();
    let installed = serde_json::to_value(reopened.list()).unwrap();
    assert_eq!(installed["installed"][0]["rollback"], false);
    assert!(reopened.rollback(id).is_err());
    assert!(reopened.slot(id).unwrap().enabled);
}

#[test]
fn rejects_incompatible_interfaces_and_names_the_required_host_range() {
    let wasm = guest(&[], "");
    let failed = |manifest: &str| match package::parse(&archive(manifest, &wasm, "adapter.wasm")) {
        Ok(_) => panic!("incompatible manifest accepted"),
        Err(error) => error,
    };
    assert_eq!(failed(r#"{"pluginApi":1,"oldField":true}"#).kind, "pluginLegacyApi");
    let newer_api = failed(r#"{"pluginApi":3}"#);
    assert_eq!(newer_api.kind, "pluginUnsupportedApi");
    assert!(newer_api.message.contains("API v3"));
    let newer_host = failed(&SAMPLE.replace(">=0.1.4", ">=1.0.0"));
    assert_eq!(newer_host.kind, "pluginHostVersion");
    assert!(newer_host.message.contains(">=1.0.0"));
    assert!(newer_host.message.contains(env!("CARGO_PKG_VERSION")));
}

#[tokio::test]
async fn restricted_hid_installation_uses_the_same_digest_pinning_for_both_sources() {
    let mut manifest: Value = serde_json::from_str(SAMPLE).unwrap();
    manifest["devices"][0]["interfaces"][0]["usagePage"] = 0x0c.into();
    manifest["devices"][0]["reports"][1]["prefix"] = serde_json::json!([9]);
    let bytes = archive(&manifest.to_string(), &guest(&[], ""), "adapter.wasm");
    let directory = tempfile::tempdir().unwrap();
    let host = PluginHost {
        root: directory.path().into(),
        client: OnceLock::new(),
        inner: Mutex::new(Inner { store: None, page: None }),
        workers: Semaphore::new(1),
        #[cfg(windows)]
        device_changes: OnceLock::new(),
    };
    let session = Uuid::new_v4();
    host.open(session).unwrap();
    let id = "demo.mock.hid";
    let digest = github::sha256(&bytes);
    let mut entry = github::bundled_catalog().remove(0);
    entry.id = id.into();
    entry.repo = "ALittlePandaMan/demo".into();
    entry.version = "0.1.0".into();
    entry.tag = "v0.1.0".into();
    entry.digest = digest.clone();
    let ticket = host.reserve_preview(session).unwrap();
    let preview = host.preview(session, ticket, bytes.clone(), local(&bytes), PreviewPolicy::Direct).await.unwrap();
    assert_eq!(preview["confirmation"], id);
    {
        let mut inner = host.state().unwrap();
        let (page, store) = scoped(&mut inner, session).unwrap();
        let preview_id = serde_json::from_value(preview["id"].clone()).unwrap();
        let candidate = pending_candidate(page, preview_id).unwrap();
        assert!(candidate.verify_confirmation(Some(id)).is_err());
        candidate.risk_acknowledged = true;
        assert!(candidate.verify_confirmation(Some("other")).is_err());
        candidate.verify_confirmation(Some(id)).unwrap();
        let candidate = page.candidate.take().unwrap();
        assert_eq!(candidate.origin.verified_repo(), None);
        store.install(candidate.package, candidate.origin, &candidate.bytes).unwrap();
        assert!(!store.slot(id).unwrap().enabled);
        store.uninstall(id).unwrap();
    }
    let online = |repo: &str| Origin::GitHub { source: github::Source {
        repo: repo.into(), tag: "v0.1.0".into(), digest: digest.clone(),
        asset_id: 1, curated: false, catalog_history: false,
    }};
    {
        let mut inner = host.state().unwrap();
        let (page, _) = scoped(&mut inner, session).unwrap();
        page.catalog = vec![entry.clone()];
    }
    let ticket = host.reserve_preview(session).unwrap();
    let preview = host.preview(session, ticket, bytes.clone(), online("other/demo"), PreviewPolicy::Direct).await.unwrap();
    assert_eq!(preview["confirmation"], "other/demo");
    let ticket = host.reserve_preview(session).unwrap();
    let preview = host.preview(session, ticket, bytes.clone(), online(&entry.repo), PreviewPolicy::Direct).await.unwrap();
    assert!(preview["confirmation"].is_null());
    let ticket = host.reserve_preview(session).unwrap();
    let preview = host.preview(session, ticket, bytes.clone(), local(&bytes), PreviewPolicy::Direct).await.unwrap();
    assert!(preview["confirmation"].is_null());
}

#[test]
fn plugin_invoke_cannot_accept_a_household_target() {
    assert!(serde_json::from_value::<Action>(serde_json::json!({
        "type":"invoke","id":"demo","digest":"fixture","name":"run","target":{"homeId":"test"}
    })).is_err());
}

#[test]
fn schema_matches_the_pinned_hid_pages_and_device_categories() {
    let schema: Value = serde_json::from_str(include_str!("../../../plugins/manifest-v2.schema.json")).unwrap();
    let pages: Vec<u16> = serde_json::from_str(include_str!("../../../plugins/contract/data/hid-usage-pages.json")).unwrap();
    let declared = &schema["$defs"]["selector"]["oneOf"][2]["properties"]["usagePage"]["enum"];
    assert_eq!(declared, &serde_json::json!(&pages[1..]));
    let device = &schema["$defs"]["device"]["properties"];
    for item in device["deviceType"]["enum"].as_array().unwrap() {
        assert!(serde_json::from_value::<package::DeviceType>(item.clone()).is_ok());
    }
    for item in device["connection"]["enum"].as_array().unwrap() {
        assert!(serde_json::from_value::<package::Connection>(item.clone()).is_ok());
    }
    let allowed = &schema["$defs"]["widget"]["properties"]["icons"]["additionalProperties"]["enum"];
    let mut icons: Vec<String> = serde_json::from_str(include_str!("../../../plugins/contract/data/widget-icons.json")).unwrap();
    icons.sort();
    assert_eq!(allowed, &serde_json::json!(icons));
}

#[test]
fn gatt_runtime_requires_declared_channels_and_fresh_matching_readback() {
    struct MockGatt(usize);
    impl Transport for MockGatt {
        fn is_gatt(&self) -> bool { true }
        fn exchange(&mut self, _: Direction, _: u8, _: usize, _: &[u8], _: Instant, _: &CancellationToken)
            -> Result<Vec<u8>> {
            panic!("no HID transport for this endpoint");
        }
        fn gatt(&mut self, channel: &mijia_plugin_contract::gatt::Channel, data: &[u8],
            after_write: bool, _: Instant, _: &CancellationToken) -> Result<Vec<u8>> {
            self.0 += 1;
            match channel.id.as_str() {
                "query" => {
                    assert_eq!(data, [42, 1]);
                    assert!(!after_write);
                    Ok(vec![])
                }
                "notify" => {
                    assert!(data.is_empty() && after_write);
                    Ok(vec![33, 7])
                }
                _ => panic!("unknown channel must be rejected before I/O"),
            }
        }
    }

    let mut manifest: Value = serde_json::from_str(SAMPLE).unwrap();
    manifest["extensions"]["permissions"] = serde_json::json!(["bleGatt"]);
    let model = manifest["devices"][0].as_object_mut().unwrap();
    model.remove("interfaces");
    model.remove("reports");
    model.insert("bleGatt".into(), serde_json::json!({
        "pairedOnly":true, "name":"Example BLE Peripheral", "serviceUuid":"12345678-1234-5678-9876-123456789abc",
        "channels":[
            {"id":"query","characteristicUuid":"12345678-0001-5678-9876-123456789abc",
             "direction":"writeWithResponse","maxLength":2,"operations":["read"],"prefix":[42,1]},
            {"id":"notify","characteristicUuid":"12345678-0002-5678-9876-123456789abc",
             "direction":"notify","maxLength":2,"operations":["read"],"prefix":[33]}
        ]
    }));
    let parse = |manifest: &Value| mijia_plugin_contract::package::Package::read_manifest(
        manifest.to_string().as_bytes(), None);
    let parsed = parse(&manifest).unwrap();
    let model = &parsed.devices[0];
    let control = &model.controls[0];
    let mut transport = MockGatt(0);
    let cancel = CancellationToken::new();
    let steps = [
        r#"{"type":"gattExchange","channel":"query","data":[42,1],"afterWrite":false}"#,
        r#"{"type":"gattExchange","channel":"notify","data":[],"afterWrite":true}"#,
        r#"{"type":"value","value":true}"#,
    ];
    let result = device::run(&mut transport, &guest(&steps, ""), model, control,
        Operation::Read, None, true, &cancel).unwrap();
    assert!(result.unwrap().into_observed().unwrap().value == true);
    assert_eq!(transport.0, 2);

    for malformed in [
        r#"{"type":"gattExchange","channel":"query","data":[42,9],"afterWrite":false}"#,
        r#"{"type":"gattExchange","channel":"undeclared","data":[],"afterWrite":false}"#,
        r#"{"type":"value","value":true}"#,
    ] {
        assert!(device::run(&mut transport, &guest(&[malformed], ""), model, control,
            Operation::Read, None, true, &cancel).is_err());
    }
    assert_eq!(transport.0, 2);
    manifest["devices"][0]["bleGatt"]["serviceUuid"] = Value::from("00001812-0000-1000-8000-00805f9b34fb");
    assert!(parse(&manifest).is_err());
}

#[tokio::test]
#[ignore = "requires the independently built Flydigi ZIP"]
async fn packaged_gatt_adapter_installs_after_confirmation_and_reads_mock_pulse() {
    struct Notification;
    impl Transport for Notification {
        fn is_gatt(&self) -> bool { true }
        fn exchange(&mut self, _: Direction, _: u8, _: usize, _: &[u8], _: Instant, _: &CancellationToken)
            -> Result<Vec<u8>> {
            panic!("GATT package must not use HID");
        }
        fn gatt(&mut self, channel: &mijia_plugin_contract::gatt::Channel, data: &[u8],
            after_write: bool, _: Instant, _: &CancellationToken) -> Result<Vec<u8>> {
            assert_eq!(channel.id, "pulse");
            assert!(data.is_empty() && !after_write);
            Ok(vec![0x5a, 0xa5, 0xef, 9, 0x61, 1, 0, 0, 0, 0x34, 8, 0x96])
        }
    }
    let bytes = std::fs::read(std::env::var_os("MIJIA_TEST_GATT_PACKAGE").unwrap()).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let host = PluginHost {
        root: temp.path().into(),
        client: OnceLock::new(),
        inner: Mutex::new(Inner { store: None, page: None }),
        workers: Semaphore::new(1),
        #[cfg(windows)]
        device_changes: OnceLock::new(),
    };
    let session = Uuid::new_v4();
    host.open(session).unwrap();
    let ticket = host.reserve_preview(session).unwrap();
    let preview = host.preview(session, ticket, bytes.clone(), local(&bytes), PreviewPolicy::Direct)
        .await.unwrap();
    assert_eq!(preview["confirmation"], "flydigi-cooler");
    assert_eq!(preview["bleGattWrite"], true);
    let id = serde_json::from_value(preview["id"].clone()).unwrap();
    let mut inner = host.state().unwrap();
    let (page, store) = scoped(&mut inner, session).unwrap();
    let candidate = pending_candidate(page, id).unwrap();
    assert!(candidate.verify_confirmation(Some("flydigi-cooler")).is_err());
    candidate.risk_acknowledged = true;
    assert!(candidate.verify_confirmation(Some("other")).is_err());
    candidate.verify_confirmation(Some("flydigi-cooler")).unwrap();
    let candidate = page.candidate.take().unwrap();
    let adapter = candidate.package.adapter.clone();
    store.install(candidate.package, candidate.origin, &candidate.bytes).unwrap();
    let manifest = store.manifest("flydigi-cooler").unwrap();
    for model in &manifest.devices {
        let control = model.controls.iter().find(|c| c.id == "target-rpm").unwrap();
        let result = device::run(&mut Notification, &adapter, model, control, Operation::Read,
            None, true, &CancellationToken::new()).unwrap().unwrap().into_observed().unwrap();
        assert_eq!(result.value, 2100);
    }
}

#[tokio::test]
#[ignore = "requires the independently built Legion Zone validation ZIP"]
async fn installs_legion_fixture_and_controls_all_channels_offline() {
    struct Fixture {
        state: BTreeMap<String, Value>,
        writes: usize,
    }
    impl Transport for Fixture {
        fn is_system(&self) -> bool { true }
        fn exchange(&mut self, _: Direction, _: u8, _: usize, _: &[u8], _: Instant, _: &CancellationToken)
            -> Result<Vec<u8>> {
            panic!("system endpoints have no HID transport");
        }
        fn system(&mut self, channel: &str, binding: &mijia_plugin_contract::system::Channel, value: &Value,
            _: Instant, cancel: &CancellationToken) -> Result<Value> {
            assert!(!cancel.is_cancelled());
            assert_eq!(channel, format!("{}-{}", binding.control, if binding.operation == Operation::Read { "read" } else { "write" }));
            let current = self.state.get_mut(&binding.control).expect("declared fixture control");
            if binding.operation == Operation::Write {
                *current = value.clone();
                self.writes += 1;
                return Ok(Value::Null);
            }
            if binding.control == "refresh-rate" {
                return Ok(serde_json::json!({"current":current,"rates":[60,120,165]}));
            }
            Ok(current.clone())
        }
    }
    let bytes = std::fs::read(std::env::var_os("MIJIA_TEST_LEGION_PACKAGE").unwrap()).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let host = PluginHost {
        root: temp.path().into(),
        client: OnceLock::new(),
        inner: Mutex::new(Inner { store: None, page: None }),
        workers: Semaphore::new(1),
        #[cfg(windows)]
        device_changes: OnceLock::new(),
    };
    let session = Uuid::new_v4();
    host.open(session).unwrap();
    let preview = host.preview(session, host.reserve_preview(session).unwrap(), bytes.clone(), local(&bytes), PreviewPolicy::Direct).await.unwrap();
    assert_eq!(preview["confirmation"], "legion-zone");
    assert_eq!(preview["systemAccess"], true);
    let mut inner = host.state().unwrap();
    let (page, store) = scoped(&mut inner, session).unwrap();
    let candidate = page.candidate.as_mut().unwrap();
    assert!(candidate.verify_confirmation(Some("legion-zone")).is_err());
    candidate.risk_acknowledged = true;
    candidate.verify_confirmation(Some("legion-zone")).unwrap();
    let candidate = page.candidate.take().unwrap();
    let adapter = candidate.package.adapter.clone();
    store.install(candidate.package, candidate.origin, &candidate.bytes).unwrap();
    store.enable("legion-zone", true).unwrap();
    let model = &store.manifest("legion-zone").unwrap().devices[0];
    let identity = system::Identity { manufacturer: "LENOVO".into(), model:"MIJIA-LEGION-OFFLINE-FIXTURE".into(), ..Default::default() };
    assert!(model.system.as_ref().unwrap().matches(&identity));

    let values = serde_json::json!({
        "power-mode":1,"gpu-mode":0,"overdrive":false,"cpu-temperature":62,"gpu-temperature":55,
        "fan-speed":2100,"spl-floor":25,"spl":45,"sppt":85,"fppt":100,
        "fan-curve":[20,25,30,35,40,55,65,85],"battery-care":false,"rapid-charge":false,"refresh-rate":60
    });
    let mut fixture = Fixture { state: serde_json::from_value(values).unwrap(), writes: 0 };
    let cancel = CancellationToken::new();
    let control = |id: &str| model.controls.iter().find(|control| control.id == id).unwrap();
    for ctl in &model.controls {
        let result = device::run(&mut fixture, &adapter, model, ctl, Operation::Read, None, true, &cancel)
            .unwrap().unwrap().into_observed().unwrap();
        assert_eq!(result.value, fixture.state[&ctl.id]);
        if ctl.id == "refresh-rate" { assert_eq!(result.options, Some(vec![60,120,165])); }
    }
    let writes = serde_json::json!([
      ["power-mode",0],["power-mode",2],["power-mode",3],["gpu-mode",1],["overdrive",true],
      ["spl",60],["sppt",90],["fppt",110],["fan-curve",[20,30,40,50,60,70,80,100]],
      ["battery-care",true],["rapid-charge",true],["refresh-rate",165]
    ]);
    for change in writes.as_array().unwrap() {
        let id = change[0].as_str().unwrap();
        device::run(&mut fixture, &adapter, model, control(id), Operation::Write, Some(change[1].clone()), true, &cancel).unwrap();
        let confirmed = device::run(&mut fixture, &adapter, model, control(id), Operation::Read, None, true, &cancel)
            .unwrap().unwrap().into_observed().unwrap();
        assert_eq!(confirmed.value, change[1]);
    }
    let accepted = fixture.writes;
    for request in [20, 95] {
        assert!(device::run(&mut fixture, &adapter, model, control("spl"), Operation::Write, Some(Value::from(request)), true, &cancel).is_err());
    }
    assert_eq!(fixture.writes, accepted);
    let malformed = guest(&[r#"{"type":"systemExchange","channel":"gpu-mode-write","value":1}"#], "");
    assert!(device::run(&mut fixture, &malformed, model, control("power-mode"), Operation::Write, Some(Value::from(1)), true, &cancel).is_err());
    assert_eq!(fixture.writes, accepted);
}

#[test]
#[ignore = "requires the independently built Flydigi ZIP"]
fn packaged_palette_upload_uses_fresh_acknowledgements_and_stops_on_rejection() {
    struct Lights { next: u8, finish: bool, deny_at: Option<u8>, last: Option<u8> }
    impl Transport for Lights {
        fn is_gatt(&self) -> bool { true }
        fn exchange(&mut self, _: Direction, _: u8, _: usize, _: &[u8], _: Instant, _: &CancellationToken) -> Result<Vec<u8>> {
            panic!("lights fixture is GATT only");
        }
        fn gatt(&mut self, channel: &mijia_plugin_contract::gatt::Channel, data: &[u8], after_write: bool,
            _: Instant, _: &CancellationToken) -> Result<Vec<u8>> {
            if channel.direction.sends() {
                assert!(!after_write);
                assert_eq!(self.last, None);
                let command = data[2];
                if command == 0x47 {
                    assert_eq!(data[4], self.next);
                    self.next += 1;
                }
                if command == 0x43 { self.finish = true; }
                self.last = Some(command);
                return Ok(vec![]);
            }
            assert!(after_write);
            let command = self.last.take().unwrap();
            assert_eq!(channel.prefix[2], command);
            let code = if command == 9 { 0xff }
                else if command == 0x47 && self.deny_at == Some(self.next) { 0 } else { 1 };
            Ok(vec![0x5a, 0xa5, command, 3, code, command.wrapping_add(3).wrapping_add(code)])
        }
    }
    let bytes = std::fs::read(std::env::var_os("MIJIA_TEST_GATT_PACKAGE").unwrap()).unwrap();
    let package = package::parse(&bytes).unwrap();
    let model = &package.manifest.devices[0];
    let control = model.controls.iter().find(|control| control.id == "rgb-apply").unwrap();
    let configuration = serde_json::from_value(serde_json::json!({
        "rgb-effect":1, "rgb-color":"#336699", "rgb-colors":["#112233","#ffaa66"], "rgb-brightness":60, "rgb-speed":10
    })).unwrap();
    let run = |lights: &mut Lights| device::run_configured(lights, &package.adapter, model, control,
        Operation::Write, Some(Value::Null), true, &CancellationToken::new(),
        Instant::now() + Duration::from_secs(8), Some(&configuration));
    let mut working = Lights { next:0, finish:false, deny_at:None, last:None };
    assert!(run(&mut working).is_ok());
    assert_eq!(working.next, 31);
    assert!(working.finish);
    let mut interrupted = Lights { deny_at:Some(4), next:0, finish:false, last:None };
    assert!(run(&mut interrupted).is_err());
    assert_eq!(interrupted.next, 4);
    assert!(!interrupted.finish);
}


#[tokio::test]
#[ignore = "set MIJIA_TEST_WLED_PACKAGE to the independently built example"]
async fn local_http_zip_rebinds_one_card_and_controls_two_independent_mock_devices() {
    use mijia_plugin_contract::local_http::Channel;
    use serde_json::json;
    struct Strip {
        state: Value,
        writes: usize,
    }
    impl device::Transport for Strip {
        fn is_local_http(&self) -> bool { true }

        fn exchange(&mut self, _: Direction, _: u8, _: usize, _: &[u8], _: Instant, _: &CancellationToken)
            -> Result<Vec<u8>> {
            panic!("a LAN fixture must not open HID");
        }

        fn local_http(&mut self, channel: &Channel, data: &[u8], _: Instant, cancel: &CancellationToken)
            -> Result<Vec<u8>> {
            assert!(!cancel.is_cancelled());
            assert_eq!(channel.path, "/json/state");
            if channel.operation == Operation::Write {
                let next: Value = serde_json::from_slice(data).unwrap();
                if let Some(on) = next.get("on") { self.state["on"] = on.clone(); }
                if let Some(bri) = next.get("bri") { self.state["bri"] = bri.clone(); }
                if let Some(colors) = next.pointer("/seg/0/col") {
                    for (index, color) in colors.as_array().unwrap().iter().enumerate() {
                        self.state["seg"][0]["col"][index] = color.clone();
                    }
                }
                self.writes += 1;
                return Ok(Vec::new());
            }
            Ok(serde_json::to_vec(&self.state).unwrap())
        }
    }

    let bytes = std::fs::read(std::env::var_os("MIJIA_TEST_WLED_PACKAGE").unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let host = PluginHost {
        root: dir.path().into(), client: OnceLock::new(), inner: Mutex::new(Inner { store: None, page: None }),
        workers: Semaphore::new(1),
        #[cfg(windows)]
        device_changes: OnceLock::new(),
    };
    let session = Uuid::new_v4();
    let plugin = "wled-example";
    host.open(session).unwrap();
    let digest = github::sha256(&bytes);
    let view = host.preview(session, host.reserve_preview(session).unwrap(), bytes.clone(), local(&bytes), PreviewPolicy::Direct).await.unwrap();
    assert_eq!(view["confirmation"], plugin);
    let mut inner = host.state().unwrap();
    let (page, store) = scoped(&mut inner, session).unwrap();
    let candidate = page.candidate.take().unwrap();
    let adapter = candidate.package.adapter.clone();
    assert!(candidate.verify_confirmation(Some(plugin)).is_err());
    store.install(candidate.package, candidate.origin, &candidate.bytes).unwrap();
    store.enable(plugin, true).unwrap();
    assert!(page.reconcile(store, &[], &HashMap::new()).is_empty());

    let bind = |store: &mut Store, model: usize, ip: &str| {
        store.configure(plugin, &digest, &format!("address-{model}"), json!(ip)).unwrap();
        ConnectedDevice::LocalHttp(local_http::Target {
            plugin: plugin.into(), model: format!("strip-{model}"),
            key: format!("@local-http:strip-{model}"),
            origin: mijia_plugin_contract::local_http::origin(ip).unwrap(),
        })
    };
    let first = bind(store, 1, "http://192.168.7.10");
    let second = bind(store, 2, "http://192.168.7.11");
    let endpoints = page.reconcile(store, &[first, second.clone()], &HashMap::new());
    assert_eq!(endpoints.len(), 2);
    let original = page.endpoints.get(&endpoints[0].id).unwrap().cancel.clone();
    let first = bind(store, 1, "http://192.168.7.12");
    let new_endpoints = page.reconcile(store, &[first, second], &HashMap::new());
    assert!(original.is_cancelled());
    assert_eq!(endpoints[0].card_id, new_endpoints[0].card_id);
    assert_ne!(endpoints[0].id, new_endpoints[0].id);
    assert_eq!(endpoints[1].id, new_endpoints[1].id);

    let manifest = store.manifest(plugin).unwrap();
    for (index, model) in manifest.devices.iter().enumerate() {
        let template = json!({"on":false,"bri":100,"seg":[{"id":0,"col":[[0,0,0],[0,0,0],[0,0,0]]}]});
        let mut strip = Strip { state: template, writes: 0 };
        let cancel = CancellationToken::new();
        for (id, target) in [("power", json!(true)), ("brightness", json!(index + 125)),
            ("color", json!("#112233")), ("palette", json!(["#445566", "#000000", "#008844"]))] {
            let control = model.controls.iter().find(|control| control.id == id).unwrap();
            device::run(&mut strip,&adapter,model,control,Operation::Write,Some(target.clone()),true,&cancel).unwrap();
            let read = device::run(&mut strip,&adapter,model,control,Operation::Read,None,true,&cancel)
                .unwrap().unwrap().into_observed().unwrap();
            assert_eq!(read.value, target);
        }
        assert_eq!(strip.writes, 4);
    }
}

#[tokio::test]
#[ignore = "requires the packaged GPU example"]
async fn gpu_zip_installs_reads_writes_and_uninstalls_with_mock_transport() {
    use mijia_plugin_contract::system::{GpuDevice, GpuVendor, Pci};
    struct Fan {
        mode: i32,
        target: i32,
        authorized: bool,
    }

    impl Transport for Fan {
        fn is_system(&self) -> bool { true }

        fn exchange(&mut self, _: Direction, _: u8, _: usize, _: &[u8], _: Instant, _: &CancellationToken)
            -> Result<Vec<u8>> {
            panic!("GPU must use system transport");
        }

        fn system(&mut self, channel: &str, _: &mijia_plugin_contract::system::Channel, value: &Value,
            _: Instant, _: &CancellationToken) -> Result<Value> {
            Ok(match channel {
                "temperature-read" => serde_json::json!(59),
                "fan-speed-read" => serde_json::json!(46),
                "fan-mode-read" => self.mode.into(),
                "target-read" | "minimum-read" | "maximum-read" =>
                    serde_json::json!({"current": self.target, "min": 30, "max": 90, "step": 1}),
                "fan-mode-write" if self.authorized => {
                    self.mode = value.as_i64().unwrap() as i32;
                    Value::Null
                }
                "target-write" if self.authorized && self.mode == 1 => {
                    self.target = value.as_i64().unwrap() as i32;
                    Value::Null
                }
                _ => return Err(device::offline()),
            })
        }
    }

    let path = std::env::var_os("MIJIA_TEST_GPU_PACKAGE").expect("GPU ZIP");
    let bytes = std::fs::read(path).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let host = PluginHost {
        root: temp.path().into(),
        client: OnceLock::new(),
        inner: Mutex::new(Inner { store: None, page: None }),
        workers: Semaphore::new(1),
        #[cfg(windows)]
        device_changes: OnceLock::new(),
    };
    let session = Uuid::new_v4();
    host.open(session).unwrap();
    let preview = host.preview(session, host.reserve_preview(session).unwrap(), bytes.clone(), local(&bytes), PreviewPolicy::Direct).await.unwrap();
    assert_eq!(preview["confirmation"], "gpu-example");
    assert_eq!(preview["systemAccess"], true);
    let mut inner = host.state().unwrap();
    let (page, store) = scoped(&mut inner, session).unwrap();
    let mut candidate = page.candidate.take().unwrap();
    candidate.risk_acknowledged = true;
    candidate.verify_confirmation(Some("gpu-example")).unwrap();
    let adapter = candidate.package.adapter.clone();
    store.install(candidate.package, candidate.origin, &candidate.bytes).unwrap();
    store.enable("gpu-example", true).unwrap();
    let manifest = store.manifest("gpu-example").unwrap();
    let model = &manifest.devices[0];
    let profile = model.system.as_ref().unwrap();
    let mut other = Fan { mode: 0, target: 45, authorized: false };

    for bus in [1, 3, 7] {
        let gpu = GpuDevice {
            vendor: GpuVendor::Nvidia,
            pci: Pci { domain: 0, bus, device: 0, function: 0 },
            instance: format!("GPU-{bus}"),
        };
        assert_eq!(profile.operations["target-write"].gpu_device(std::slice::from_ref(&gpu)), Some(&gpu));
        let cancel = CancellationToken::new();
        let mut fan = Fan { mode: 0, target: 46, authorized: false };
        let run = |fan: &mut Fan, id: &str, op, value| {
            let control = model.controls.iter().find(|control| control.id == id).unwrap();
            device::run(fan, &adapter, model, control, op, value, true, &cancel)
        };
        let read = |fan: &mut Fan, id: &str| {
            run(fan, id, Operation::Read, None).unwrap().unwrap().into_observed().unwrap().value
        };
        assert_eq!(read(&mut fan, "temperature"), 59);
        assert!(run(&mut fan, "fan-mode", Operation::Write, Some(1.into())).is_err());
        fan.authorized = true;
        run(&mut fan, "fan-mode", Operation::Write, Some(1.into())).unwrap();
        run(&mut fan, "target", Operation::Write, Some(65.into())).unwrap();
        assert_eq!(read(&mut fan, "target"), 65);
        assert_eq!(read(&mut fan, "fan-speed"), 46);
        assert_eq!(read(&mut other, "target"), 45);
        run(&mut fan, "fan-mode", Operation::Write, Some(0.into())).unwrap();
        assert_eq!(read(&mut fan, "fan-mode"), 0);
        assert_eq!(read(&mut other, "fan-mode"), 0);
    }
    store.uninstall("gpu-example").unwrap();
    assert!(store.slot("gpu-example").is_none());
}
