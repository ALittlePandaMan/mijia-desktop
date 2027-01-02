//! Frozen `registry-v3.json` store index schema, isolated from legacy `registry-v1.json`.
use super::manifest::{
    capability_hint, format_platforms_zh, host_satisfies_min_version, is_valid_plugin_id,
    is_valid_semver, is_valid_sha256_hex, platform_supports_capability, CapabilityHintSeverity,
    CapabilityKey, HostPlatform, PlatformSelector, TargetPlatform, MAX_JS_ZIP_BYTES,
    MAX_SIDECAR_ZIP_BYTES, PLUGIN_API_VERSION,
};
use serde::{Deserialize, Serialize};
use url::Url;

pub const REGISTRY_V3_SCHEMA_VERSION: u32 = 3;

fn validate_icon_url(value: &str) -> Result<(), String> {
    let parsed = Url::parse(value).map_err(|_| "iconUrl must be a valid URL".to_owned())?;
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("raw.githubusercontent.com")
        || parsed.username() != ""
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !matches!(
            parsed
                .path_segments()
                .and_then(|mut parts| parts.next_back())
                .map(|name| name.to_ascii_lowercase()),
            Some(name) if matches!(name.as_str(), "icon.png" | "icon.webp" | "icon.jpg" | "icon.jpeg")
        )
    {
        return Err("iconUrl must be an HTTPS raw.githubusercontent.com bitmap URL".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuntimeKind {
    Js,
    Sidecar,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegistryV3Release {
    pub version: String,
    pub min_host: String,
    pub runtime_kind: RuntimeKind,
    pub platforms: Vec<PlatformSelector>,
    #[serde(default)]
    pub required_capabilities: Vec<CapabilityKey>,
    #[serde(default)]
    pub optional_capabilities: Vec<CapabilityKey>,
    pub download_url: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_notes: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sidecar_targets: Vec<TargetPlatform>,
}

impl RegistryV3Release {
    pub fn is_compatible_with(&self, host: &HostPlatform) -> bool {
        self.explain_incompatibility(host).is_none()
    }

    /// Gate 1 exact incompatibility explanation shown inline beside the disabled install button.
    pub fn explain_incompatibility(&self, host: &HostPlatform) -> Option<String> {
        let mut missing_caps = Vec::new();
        for &cap in &self.required_capabilities {
            if !platform_supports_capability(host, cap) {
                if let Some(hint) = capability_hint(host, cap) {
                    if hint.severity == CapabilityHintSeverity::Error {
                        return Some(hint.message);
                    }
                }
                missing_caps.push(cap);
            }
        }
        let platform_hit = self.platforms.iter().any(|p| p.matches(host.target));
        if !platform_hit {
            return Some(format!("仅支持 {}", format_platforms_zh(&self.platforms)));
        }
        if !missing_caps.is_empty() {
            let names: Vec<&'static str> = missing_caps.iter().map(|c| c.label_zh()).collect();
            return Some(format!(
                "当前系统暂不支持该插件必需的能力：{}",
                names.join("、")
            ));
        }
        if self.runtime_kind == RuntimeKind::Sidecar && !self.sidecar_targets.contains(&host.target)
        {
            return Some(format!(
                "当前平台（{}）缺少对应的原生可执行程序",
                host.target.as_str()
            ));
        }
        if !host_satisfies_min_version(&host.host_version, &self.min_host) {
            return Some(format!(
                "需要客户端版本 >= {}（当前 {}）",
                self.min_host, host.host_version
            ));
        }
        None
    }

    pub fn validate(&self) -> Result<(), String> {
        if !is_valid_semver(&self.version) {
            return Err(format!("invalid release version: {}", self.version));
        }
        if !is_valid_semver(&self.min_host) {
            return Err(format!("invalid minHost: {}", self.min_host));
        }
        if self.platforms.is_empty() {
            return Err("release platforms must not be empty".into());
        }
        if !self.download_url.starts_with("https://") {
            return Err("release downloadUrl must use https://".into());
        }
        if !is_valid_sha256_hex(&self.sha256) {
            return Err("release sha256 must be 64 lowercase hex characters".into());
        }
        let max_bytes = match self.runtime_kind {
            RuntimeKind::Js => MAX_JS_ZIP_BYTES,
            RuntimeKind::Sidecar => MAX_SIDECAR_ZIP_BYTES,
        };
        if self.size_bytes == 0 || self.size_bytes > max_bytes {
            return Err(format!(
                "release sizeBytes {} exceeds limit {max_bytes}",
                self.size_bytes
            ));
        }
        if self.runtime_kind == RuntimeKind::Sidecar && self.sidecar_targets.is_empty() {
            return Err("sidecar release must declare sidecarTargets".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegistryV3Plugin {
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
    pub latest: String,
    pub releases: Vec<RegistryV3Release>,
}

impl RegistryV3Plugin {
    pub fn compatible_releases(&self, host: &HostPlatform) -> Vec<&RegistryV3Release> {
        self.releases
            .iter()
            .filter(|r| r.is_compatible_with(host))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegistryV3Index {
    pub schema_version: u32,
    pub api_version: u32,
    pub generated_at: String,
    pub plugins: Vec<RegistryV3Plugin>,
}

impl RegistryV3Index {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != REGISTRY_V3_SCHEMA_VERSION {
            return Err(format!(
                "unsupported registry schemaVersion {}",
                self.schema_version
            ));
        }
        if self.api_version != PLUGIN_API_VERSION {
            return Err(format!(
                "unsupported registry apiVersion {}",
                self.api_version
            ));
        }
        if self.generated_at.trim().is_empty() {
            return Err("generatedAt must not be empty".into());
        }
        let mut seen = std::collections::BTreeSet::new();
        for plugin in &self.plugins {
            if !is_valid_plugin_id(&plugin.id) {
                return Err(format!("invalid plugin id {}", plugin.id));
            }
            if !seen.insert(plugin.id.as_str()) {
                return Err(format!("duplicate plugin id {}", plugin.id));
            }
            if plugin.releases.is_empty() {
                return Err(format!("plugin {} has no releases", plugin.id));
            }
            if !plugin.releases.iter().any(|r| r.version == plugin.latest) {
                return Err(format!(
                    "plugin {} latest {} not found in releases",
                    plugin.id, plugin.latest
                ));
            }
            if let Some(icon_url) = plugin.icon_url.as_deref() {
                validate_icon_url(icon_url)
                    .map_err(|e| format!("plugin {} has invalid iconUrl: {e}", plugin.id))?;
            }
            for release in &plugin.releases {
                release.validate()?;
            }
        }
        Ok(())
    }

    pub fn filter_compatible(&self, host: &HostPlatform) -> Vec<&RegistryV3Plugin> {
        self.plugins
            .iter()
            .filter(|p| !p.compatible_releases(host).is_empty())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_v3::manifest::PackageKind;

    #[test]
    fn registry_filters_by_platform_and_required_capabilities() {
        let index = RegistryV3Index {
            schema_version: 3,
            api_version: 3,
            generated_at: "2026-12-27T00:00:00Z".into(),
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
                        sha256: "b".repeat(64),
                        size_bytes: 128_000,
                        release_notes: None,
                        sidecar_targets: Vec::new(),
                    }],
                },
                RegistryV3Plugin {
                    id: "homeassistant.bridge".into(),
                    name: "Home Assistant".into(),
                    description: "LAN 跨生态桥接".into(),
                    author: "community".into(),
                    homepage: None,
                    icon_url: None,
                    runtime_kind: RuntimeKind::Js,
                    categories: vec!["other".into()],
                    latest: "1.0.0".into(),
                    releases: vec![RegistryV3Release {
                        version: "1.0.0".into(),
                        min_host: "0.1.10".into(),
                        runtime_kind: RuntimeKind::Js,
                        platforms: vec![
                            PlatformSelector::Windows,
                            PlatformSelector::Macos,
                            PlatformSelector::Linux,
                        ],
                        required_capabilities: vec![CapabilityKey::NetLan],
                        optional_capabilities: vec![CapabilityKey::Telemetry],
                        download_url: "https://example.invalid/ha-1.0.0.zip".into(),
                        sha256: "c".repeat(64),
                        size_bytes: 96_000,
                        release_notes: None,
                        sidecar_targets: Vec::new(),
                    }],
                },
            ],
        };
        index.validate().unwrap();

        let win_portable =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        assert_eq!(index.filter_compatible(&win_portable).len(), 2);

        let mac_arm = HostPlatform::new(TargetPlatform::MacosArm64, PackageKind::App, "0.1.10");
        let mac_matches = index.filter_compatible(&mac_arm);
        assert_eq!(mac_matches.len(), 1);
        assert_eq!(mac_matches[0].id, "homeassistant.bridge");
    }

    #[test]
    fn registry_accepts_only_pinned_github_bitmap_icons() {
        assert!(validate_icon_url(
            "https://raw.githubusercontent.com/example/plugin/v1/assets/icon.png"
        )
        .is_ok());
        for value in [
            "http://raw.githubusercontent.com/example/plugin/v1/assets/icon.png",
            "https://example.com/icon.png",
            "https://raw.githubusercontent.com/example/plugin/v1/assets/icon.svg",
            "https://raw.githubusercontent.com/example/plugin/v1/assets/icon.png?cache=1",
        ] {
            assert!(validate_icon_url(value).is_err(), "{value}");
        }
    }
}
