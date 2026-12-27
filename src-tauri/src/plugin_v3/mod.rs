//! Plugin API v3 frozen contracts, shared transport seams, safe asset protocol,
//! and parallel host skeleton (Phase 0).
//!
//! Legacy v2 (`crate::plugins`) remains untouched and active in parallel until Phase 2.5.
pub mod assets;
pub mod manifest;
pub mod mcp_contract;
pub mod protocol;
pub mod registry_schema;
pub mod transports;

use manifest::{platform_supports_capability, CapabilityKey, HostPlatform};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[cfg(feature = "desktop")]
pub(crate) fn default_installed_dir() -> PathBuf {
    crate::platform_paths::local_data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("mijia-desktop")
        .join("plugins-v3")
        .join("installed")
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginV3HostStatus {
    pub api_version: u32,
    pub status: &'static str,
    pub platform: HostPlatform,
    pub supported_capabilities: Vec<CapabilityKey>,
}

/// Phase 0 parallel host skeleton mounted alongside legacy `crate::plugins::PluginHost`.
/// No JS runtime (`rquickjs`) or filesystem watcher (`notify`) is started in Phase 0.
pub struct PluginV3Host {
    platform: HostPlatform,
    installed_dir: PathBuf,
}

impl PluginV3Host {
    pub fn new(platform: HostPlatform, installed_dir: PathBuf) -> Self {
        Self {
            platform,
            installed_dir,
        }
    }

    pub fn installed_dir(&self) -> &Path {
        &self.installed_dir
    }

    pub fn status(&self) -> PluginV3HostStatus {
        let supported_capabilities = CapabilityKey::ALL
            .into_iter()
            .filter(|cap| platform_supports_capability(&self.platform, *cap))
            .collect();
        PluginV3HostStatus {
            api_version: manifest::PLUGIN_API_VERSION,
            status: "phase0-skeleton",
            platform: self.platform.clone(),
            supported_capabilities,
        }
    }

    #[cfg(feature = "desktop")]
    pub fn install(app: &tauri::AppHandle) -> crate::error::Result<()> {
        use tauri::Manager;
        let host = Self::new(HostPlatform::current(), default_installed_dir());
        app.manage(host);
        Ok(())
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) fn plugin_v3_host_status(
    host: tauri::State<'_, PluginV3Host>,
) -> PluginV3HostStatus {
    host.status()
}

#[cfg(test)]
mod golden_fixtures {
    use super::{
        manifest::{
            check_platform_compatibility, validate_manifest_cross_platform,
            validate_manifest_structure, CapabilityHintSeverity, CapabilityKey, HostPlatform,
            PackageKind, PluginManifestV3, TargetPlatform,
        },
        mcp_contract::{
            PluginControlDeviceArgs, PluginListDevicesArgs, PluginMcpJournalRecord,
            PluginMcpSettings, PluginReadDeviceArgs,
        },
        protocol::{
            derive_card_subtitle, BlockNode, CausalContext, DeviceCapabilityDescriptor,
            PluginCardDelta, PluginCardSnapshot, PluginV3ErrorCode, PublishStatePayload,
            ServiceCallMeta, ServiceHandleState, ServiceProvideParams, ServiceUseParams,
        },
        registry_schema::RegistryV3Index,
    };
    use serde::Deserialize;

    const FIXTURE_MANIFEST_JS: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/manifest-js-cross-platform.json");
    const FIXTURE_MANIFEST_PORTABLE: &str = include_str!(
        "../../../packages/plugin-sdk/fixtures/manifest-windows-portable-telemetry.json"
    );
    const FIXTURE_MANIFEST_SIDECAR: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/manifest-sidecar-multiarch.json");
    const FIXTURE_DEVICE_AND_CARD: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/device-and-card.json");
    const FIXTURE_BLOCKS_TREE: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/blocks-tree.json");
    const FIXTURE_SERVICE_CAUSAL: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/service-seam-and-causal.json");
    const FIXTURE_REGISTRY_V3: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/registry-v3.json");
    const FIXTURE_MCP_CONTRACT: &str =
        include_str!("../../../packages/plugin-sdk/fixtures/mcp-contract.json");

    #[test]
    fn golden_manifests_roundtrip_and_pass_platform_gates() {
        let js: PluginManifestV3 = serde_json::from_str(FIXTURE_MANIFEST_JS).unwrap();
        validate_manifest_cross_platform(&js).unwrap();
        let mac = HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10");
        let report = check_platform_compatibility(&js, &mac).unwrap();
        assert!(report
            .unavailable_optional_capabilities
            .contains(&CapabilityKey::DesktopWidgets));

        let portable_manifest: PluginManifestV3 =
            serde_json::from_str(FIXTURE_MANIFEST_PORTABLE).unwrap();
        validate_manifest_cross_platform(&portable_manifest).unwrap();
        let win_portable =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let portable_report =
            check_platform_compatibility(&portable_manifest, &win_portable).unwrap();
        assert!(portable_report
            .active_capabilities
            .contains(&CapabilityKey::Telemetry));
        assert!(portable_report
            .unavailable_optional_capabilities
            .contains(&CapabilityKey::TelemetryService));
        assert!(portable_report.hints.iter().any(|h| {
            h.capability == CapabilityKey::Telemetry
                && h.severity == CapabilityHintSeverity::Info
                && h.code == "windowsPortableBasicTelemetry"
        }));
        assert!(portable_report.hints.iter().any(|h| {
            h.capability == CapabilityKey::TelemetryService
                && h.severity == CapabilityHintSeverity::Error
                && h.code == "telemetryServiceRequiresWindowsInstaller"
        }));

        let sidecar: PluginManifestV3 = serde_json::from_str(FIXTURE_MANIFEST_SIDECAR).unwrap();
        validate_manifest_cross_platform(&sidecar).unwrap();
        let win_arm =
            HostPlatform::new(TargetPlatform::WindowsArm64, PackageKind::Installer, "0.1.10");
        assert!(check_platform_compatibility(&sidecar, &win_arm).is_ok());
        assert!(check_platform_compatibility(&sidecar, &mac).is_err());

        // Roundtrip serialization preserves strict structure.
        let re_encoded = serde_json::to_string(&sidecar).unwrap();
        let re_parsed: PluginManifestV3 = serde_json::from_str(&re_encoded).unwrap();
        validate_manifest_structure(&re_parsed).unwrap();
        assert_eq!(sidecar, re_parsed);
    }

    #[test]
    fn golden_device_card_subtitle_decimals_and_enum_label_match() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct DeviceCardFixture {
            descriptor: DeviceCapabilityDescriptor,
            publish_state: PublishStatePayload,
            expected_subtitle: String,
            snapshot: PluginCardSnapshot,
            delta: PluginCardDelta,
        }

        let fixture: DeviceCardFixture =
            serde_json::from_str(FIXTURE_DEVICE_AND_CARD).unwrap();
        assert!(fixture
            .descriptor
            .actions
            .values()
            .all(|a| a.has_strict_object_schema()));
        let card = fixture.descriptor.card.as_ref().unwrap();
        let props = fixture.publish_state.properties.as_ref().unwrap();
        let derived = derive_card_subtitle(&card.subtitle, props, &fixture.descriptor.properties);
        assert_eq!(derived, fixture.expected_subtitle);
        assert_eq!(fixture.snapshot.subtitle, fixture.expected_subtitle);
        assert_eq!(fixture.delta.ops.len(), 3);
    }

    #[test]
    fn golden_blocks_service_registry_and_mcp_fixtures_roundtrip() {
        let blocks: Vec<BlockNode> = serde_json::from_str(FIXTURE_BLOCKS_TREE).unwrap();
        assert_eq!(blocks.len(), 11);
        let re_blocks: Vec<BlockNode> =
            serde_json::from_str(&serde_json::to_string(&blocks).unwrap()).unwrap();
        assert_eq!(blocks, re_blocks);

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct ServiceCausalFixture {
            provide: ServiceProvideParams,
            #[serde(rename = "use")]
            consume: ServiceUseParams,
            state: ServiceHandleState,
            meta: ServiceCallMeta,
            error_codes: Vec<PluginV3ErrorCode>,
        }
        let sc: ServiceCausalFixture = serde_json::from_str(FIXTURE_SERVICE_CAUSAL).unwrap();
        assert_eq!(sc.provide.name, "openrgb.lighting");
        assert_eq!(sc.consume.name, "standard.lighting");
        assert_eq!(sc.state, ServiceHandleState::Available);
        let next: CausalContext = sc.meta.causal.advance("flydigi.bs2-pro").unwrap();
        assert_eq!(next.hop, 2);
        assert_eq!(sc.error_codes.len(), 16);

        let registry: RegistryV3Index = serde_json::from_str(FIXTURE_REGISTRY_V3).unwrap();
        registry.validate().unwrap();
        assert_eq!(registry.plugins.len(), 2);

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct McpFixture {
            settings: PluginMcpSettings,
            list_args: PluginListDevicesArgs,
            read_args: PluginReadDeviceArgs,
            control_args: PluginControlDeviceArgs,
            journal_record: PluginMcpJournalRecord,
        }
        let mcp: McpFixture = serde_json::from_str(FIXTURE_MCP_CONTRACT).unwrap();
        assert!(!mcp.settings.expose_plugins);
        assert_eq!(mcp.list_args.plugin_id.as_deref(), Some("flydigi.bs2-pro"));
        assert_eq!(mcp.read_args.card_id, "@plugin:flydigi.bs2-pro:bs2-pro-main");
        assert_eq!(mcp.control_args.target, "mode");
        assert!(!mcp.journal_record.can_replay());
    }
}
