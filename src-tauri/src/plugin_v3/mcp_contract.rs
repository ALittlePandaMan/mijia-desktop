//! Frozen Plugin API v3 MCP contract schemas, risk-tier gates, confirm-token manager, and journal mapping.
use super::protocol::{PluginV3ErrorCode, RiskTier};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

pub const PLUGIN_MCP_TOOL_NAMES: [&str; 3] = [
    "plugin_list_devices",
    "plugin_read_device",
    "plugin_control_device",
];

pub const HIGH_RISK_CONFIRM_TOKEN_TTL_MS: u64 = 5 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuedConfirmToken {
    pub token: String,
    pub card_id: String,
    pub target: String,
    pub expires_in_ms: u64,
}

struct StoredConfirmToken {
    card_id: String,
    target: String,
    expires_at: Instant,
}

/// Main-window-issued, single-use, 5-minute TTL confirmToken registry for MCP L2/L3 hardware writes.
#[derive(Default)]
pub struct ConfirmTokenManager {
    tokens: Mutex<HashMap<String, StoredConfirmToken>>,
}

impl ConfirmTokenManager {
    pub fn issue(&self, card_id: &str, target: &str) -> IssuedConfirmToken {
        let mut map = self.tokens.lock().unwrap();
        let now = Instant::now();
        map.retain(|_, v| v.expires_at > now);
        let token = format!(
            "mcphw_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        map.insert(
            token.clone(),
            StoredConfirmToken {
                card_id: card_id.to_owned(),
                target: target.to_owned(),
                expires_at: now + Duration::from_millis(HIGH_RISK_CONFIRM_TOKEN_TTL_MS),
            },
        );
        IssuedConfirmToken {
            token,
            card_id: card_id.to_owned(),
            target: target.to_owned(),
            expires_in_ms: HIGH_RISK_CONFIRM_TOKEN_TTL_MS,
        }
    }

    pub fn consume(&self, token: &str, card_id: &str, target: &str) -> bool {
        let mut map = self.tokens.lock().unwrap();
        let now = Instant::now();
        map.retain(|_, v| v.expires_at > now);
        let matches = map
            .get(token)
            .is_some_and(|v| v.card_id == card_id && v.target == target && v.expires_at > now);
        if matches {
            map.remove(token);
        }
        matches
    }

    pub fn revoke_all(&self) {
        self.tokens.lock().unwrap().clear();
    }
}

/// Global MCP exposure switch (persisted in `app_settings` in Phase 4; defaults to `false`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginMcpSettings {
    #[serde(default)]
    pub expose_plugins: bool,
}

/// Per-plugin control grants evaluated only when `PluginMcpSettings.expose_plugins == true`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginPerPluginMcpPolicy {
    #[serde(default)]
    pub allow_l1_control: bool,
    #[serde(default)]
    pub allow_high_risk_hardware_control: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginMcpToolDefinition {
    pub name: String,
    pub description: String,
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub idempotent_hint: bool,
    pub input_schema: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginListDevicesArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginReadDeviceArgs {
    pub card_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginControlOperation {
    SetProperty,
    InvokeAction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginControlDeviceArgs {
    pub card_id: String,
    pub request_id: String,
    pub operation: PluginControlOperation,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_token: Option<String>,
}

pub fn plugin_mcp_tool_definitions() -> Vec<PluginMcpToolDefinition> {
    let card_id = json!({
        "type": "string",
        "minLength": 10,
        "maxLength": 160,
        "pattern": "^@plugin:[a-z0-9][a-z0-9._-]{1,63}:[a-z0-9][a-z0-9._-]{0,63}$"
    });
    let cursor = json!({
        "type": "string",
        "maxLength": 200
    });
    vec![
        PluginMcpToolDefinition {
            name: "plugin_list_devices".into(),
            description: "只读列出已注册的插件设备摘要、在线状态与能力清单。".into(),
            read_only_hint: true,
            destructive_hint: false,
            idempotent_hint: true,
            input_schema: json!({
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "pluginId": {
                        "type": "string",
                        "minLength": 2,
                        "maxLength": 64
                    },
                    "category": {
                        "type": "string",
                        "enum": ["cooler", "light", "ac", "curtain", "switch", "sensor", "pc-hardware", "peripheral", "other"]
                    },
                    "cursor": cursor
                },
                "required": []
            }),
        },
        PluginMcpToolDefinition {
            name: "plugin_read_device".into(),
            description: "只读获取指定插件设备统一状态真源中的最新已确认属性。".into(),
            read_only_hint: true,
            destructive_hint: false,
            idempotent_hint: true,
            input_schema: json!({
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "cardId": card_id.clone(),
                    "properties": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 64,
                        "uniqueItems": true,
                        "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 64
                        }
                    }
                },
                "required": ["cardId"]
            }),
        },
        PluginMcpToolDefinition {
            name: "plugin_control_device".into(),
            description: "执行受控插件设备写属性或调用动作；必须携带 UUID requestId 防重放，L2/L3 高危硬件控制默认拦截并需二次确认。".into(),
            read_only_hint: false,
            destructive_hint: true,
            idempotent_hint: false,
            input_schema: json!({
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "cardId": card_id,
                    "requestId": {
                        "type": "string",
                        "format": "uuid"
                    },
                    "operation": {
                        "type": "string",
                        "enum": ["setProperty", "invokeAction"]
                    },
                    "target": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 64
                    },
                    "value": {},
                    "confirmToken": {
                        "type": "string",
                        "minLength": 16,
                        "maxLength": 128
                    }
                },
                "required": ["cardId", "requestId", "operation", "target"]
            }),
        },
    ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginMcpGateDecision {
    Allowed,
    Denied {
        code: PluginV3ErrorCode,
        message: &'static str,
    },
}

/// Evaluates the Phase 4 MCP access control policy frozen in Architecture Plan Section 2.2.
pub fn evaluate_plugin_mcp_gate(
    settings: PluginMcpSettings,
    plugin_policy: PluginPerPluginMcpPolicy,
    risk_tier: RiskTier,
    is_write: bool,
    has_valid_confirm_token: bool,
) -> PluginMcpGateDecision {
    if !settings.expose_plugins {
        return PluginMcpGateDecision::Denied {
            code: PluginV3ErrorCode::PluginMcpDisabled,
            message: "尚未在设置中开启允许 MCP 访问插件设备。",
        };
    }
    if !is_write {
        return PluginMcpGateDecision::Allowed;
    }
    match risk_tier {
        RiskTier::L1 => {
            if plugin_policy.allow_l1_control {
                PluginMcpGateDecision::Allowed
            } else {
                PluginMcpGateDecision::Denied {
                    code: PluginV3ErrorCode::PermissionDenied,
                    message: "该插件尚未开启 MCP 设备控制授权。",
                }
            }
        }
        RiskTier::L2 | RiskTier::L3 => {
            if plugin_policy.allow_high_risk_hardware_control && has_valid_confirm_token {
                PluginMcpGateDecision::Allowed
            } else {
                PluginMcpGateDecision::Denied {
                    code: PluginV3ErrorCode::HardwareWriteBlockedByMcp,
                    message: "L2/L3 高危底层硬件写入默认禁止通过 MCP 执行，需显式开启高危授权并完成桌面二次确认。",
                }
            }
        }
    }
}

/// Persistent write-ahead anti-replay record mapped to `mcp_core/journal.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginMcpJournalState {
    Pending,
    Submitted,
    Confirmed,
    Failed,
    Unconfirmed,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginMcpJournalRecord {
    pub request_id: String,
    pub account_scope: String,
    pub card_id: String,
    pub plugin_id: String,
    pub device_id: String,
    pub operation: PluginControlOperation,
    pub target: String,
    pub risk_tier: RiskTier,
    pub request_fingerprint: String,
    pub attempted: bool,
    pub state: PluginMcpJournalState,
    pub created_at_ms: u64,
    pub deadline_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<PluginV3ErrorCode>,
}

impl PluginMcpJournalRecord {
    /// Mirrors `mcp_core::journal` anti-replay invariant: an attempted, submitted, confirmed,
    /// or unconfirmed write must NEVER be replayed automatically after timeout or restart.
    pub const fn can_replay(&self) -> bool {
        !self.attempted && matches!(self.state, PluginMcpJournalState::Pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_settings_default_off_and_risk_tiers_enforced() {
        let off = PluginMcpSettings::default();
        assert!(!off.expose_plugins);
        assert_eq!(
            evaluate_plugin_mcp_gate(off, PluginPerPluginMcpPolicy::default(), RiskTier::L1, false, false),
            PluginMcpGateDecision::Denied {
                code: PluginV3ErrorCode::PluginMcpDisabled,
                message: "尚未在设置中开启允许 MCP 访问插件设备。",
            }
        );

        let on = PluginMcpSettings {
            expose_plugins: true,
        };
        assert_eq!(
            evaluate_plugin_mcp_gate(on, PluginPerPluginMcpPolicy::default(), RiskTier::L2, false, false),
            PluginMcpGateDecision::Allowed
        );
        assert!(matches!(
            evaluate_plugin_mcp_gate(on, PluginPerPluginMcpPolicy::default(), RiskTier::L1, true, false),
            PluginMcpGateDecision::Denied {
                code: PluginV3ErrorCode::PermissionDenied,
                ..
            }
        ));
        assert!(matches!(
            evaluate_plugin_mcp_gate(
                on,
                PluginPerPluginMcpPolicy {
                    allow_l1_control: true,
                    allow_high_risk_hardware_control: true,
                },
                RiskTier::L2,
                true,
                false
            ),
            PluginMcpGateDecision::Denied {
                code: PluginV3ErrorCode::HardwareWriteBlockedByMcp,
                ..
            }
        ));
        assert_eq!(
            evaluate_plugin_mcp_gate(
                on,
                PluginPerPluginMcpPolicy {
                    allow_l1_control: true,
                    allow_high_risk_hardware_control: true,
                },
                RiskTier::L2,
                true,
                true
            ),
            PluginMcpGateDecision::Allowed
        );
    }

    #[test]
    fn tool_definitions_are_strict_and_journal_prevents_replay() {
        let defs = plugin_mcp_tool_definitions();
        let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, PLUGIN_MCP_TOOL_NAMES);
        for def in &defs {
            assert_eq!(def.input_schema["additionalProperties"], json!(false));
        }
        let ctrl = &defs[2];
        assert_eq!(ctrl.input_schema["properties"]["requestId"]["format"], json!("uuid"));

        let mut rec = PluginMcpJournalRecord {
            request_id: "11111111-2222-4333-8444-555555555555".into(),
            account_scope: "acct:1".into(),
            card_id: "@plugin:flydigi.bs2-pro:main".into(),
            plugin_id: "flydigi.bs2-pro".into(),
            device_id: "main".into(),
            operation: PluginControlOperation::SetProperty,
            target: "mode".into(),
            risk_tier: RiskTier::L1,
            request_fingerprint: "abc".into(),
            attempted: false,
            state: PluginMcpJournalState::Pending,
            created_at_ms: 1000,
            deadline_ms: 31000,
            error_code: None,
        };
        assert!(rec.can_replay());
        rec.attempted = true;
        rec.state = PluginMcpJournalState::Unconfirmed;
        assert!(!rec.can_replay());
    }
}
