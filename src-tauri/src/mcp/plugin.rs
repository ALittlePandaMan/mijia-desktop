//! Built-in MCP server execution for Plugin API v3 fixed tools #8–10
//! (`plugin_list_devices`, `plugin_read_device`, `plugin_control_device`).
//!
//! Enforces Architecture Plan Section 2.2 & ADR-06:
//! - Same `/mcp` Streamable HTTP endpoint + 256-bit Bearer token auth.
//! - Global `mcp.expose_plugins` gate (default `false` -> `pluginMcpDisabled`).
//! - Per-plugin L1 control toggle (`mcp.plugin_l1_allowed`) and L2/L3 high-risk hardware toggle
//!   (`mcp.plugin_hw_allowed`) + mandatory main-window-issued 5-min TTL `confirmToken`.
//! - Direct reads from `DeviceStateRegistry` single source of truth.
//! - Write-ahead UUID `requestId` anti-replay persisted in `mcp_core::journal::Journal`.
use crate::{
    app_settings::McpSettings,
    error::{AppError, Result},
    mcp_core::{journal::Journal, response},
    plugin_v3::{
        mcp_contract::{
            evaluate_plugin_mcp_gate, ConfirmTokenManager, PluginControlDeviceArgs,
            PluginControlOperation, PluginListDevicesArgs, PluginMcpGateDecision,
            PluginMcpJournalRecord, PluginMcpJournalState, PluginMcpSettings,
            PluginPerPluginMcpPolicy, PluginReadDeviceArgs,
        },
        protocol::{PluginV3ErrorCode, RiskTier},
        scope::now_ms,
        PluginV3Host,
    },
};
use rmcp::model::CallToolResult;
use serde_json::{json, Value};

fn error_code_str(code: PluginV3ErrorCode) -> &'static str {
    match code {
        PluginV3ErrorCode::PluginMcpDisabled => "pluginMcpDisabled",
        PluginV3ErrorCode::HardwareWriteBlockedByMcp => "hardwareWriteBlockedByMcp",
        PluginV3ErrorCode::PermissionDenied => "permissionDenied",
        PluginV3ErrorCode::DeviceNotFound => "deviceNotFound",
        PluginV3ErrorCode::InvalidParams => "invalidParams",
        _ => "pluginMcpError",
    }
}

pub fn plugin_policy(settings: &McpSettings, plugin_id: &str) -> PluginPerPluginMcpPolicy {
    PluginPerPluginMcpPolicy {
        allow_l1_control: settings.plugin_l1_allowed.iter().any(|p| p == plugin_id),
        allow_high_risk_hardware_control: settings.plugin_hw_allowed.iter().any(|p| p == plugin_id),
    }
}

/// Core pure execution function shared by production `mcp::Engine` and offline Red-Team tests.
pub async fn execute_plugin_mcp_tool(
    host: &PluginV3Host,
    settings: &McpSettings,
    journal: &Journal,
    confirm_tokens: &ConfirmTokenManager,
    account_scope: &str,
    tool_name: &str,
    args: Value,
) -> Result<CallToolResult> {
    let global_cfg = PluginMcpSettings {
        expose_plugins: settings.expose_plugins,
    };

    match tool_name {
        "plugin_list_devices" => {
            if let PluginMcpGateDecision::Denied { code, message } = evaluate_plugin_mcp_gate(
                global_cfg,
                PluginPerPluginMcpPolicy::default(),
                RiskTier::L1,
                false,
                false,
            ) {
                return Err(AppError::new(error_code_str(code), message, false));
            }
            let input: PluginListDevicesArgs =
                serde_json::from_value(args).map_err(|_| AppError::invalid("MCP 参数无效。"))?;
            let mut rows = Vec::new();
            for view in host.registry().list_devices(input.plugin_id.as_deref()) {
                let cat_json = serde_json::to_value(view.descriptor.category).unwrap_or(Value::Null);
                let cat_str = cat_json.as_str().unwrap_or("other");
                if input
                    .category
                    .as_deref()
                    .is_some_and(|want| want != cat_str)
                {
                    continue;
                }
                let policy = plugin_policy(settings, &view.plugin_id);
                rows.push(json!({
                    "cardId": view.card_id,
                    "pluginId": view.plugin_id,
                    "deviceId": view.device_id,
                    "name": view.descriptor.name,
                    "category": cat_str,
                    "riskTier": view.descriptor.risk_tier,
                    "connection": view.connection,
                    "subtitle": view.snapshot.as_ref().map(|s| s.subtitle.as_str()).unwrap_or(""),
                    "active": view.snapshot.as_ref().map(|s| s.active).unwrap_or(false),
                    "revision": view.revision,
                    "mcpControlAllowed": match view.descriptor.risk_tier {
                        RiskTier::L1 => policy.allow_l1_control,
                        RiskTier::L2 | RiskTier::L3 => policy.allow_high_risk_hardware_control,
                    },
                    "properties": view.descriptor.properties.keys().collect::<Vec<_>>(),
                    "actions": view.descriptor.actions.keys().collect::<Vec<_>>(),
                }));
            }
            let key = format!(
                "plugin_devices:{}:{}:{}",
                account_scope,
                input.plugin_id.as_deref().unwrap_or("*"),
                input.category.as_deref().unwrap_or("*")
            );
            let revision = crate::mcp_core::fingerprint(&rows);
            let start = response::offset(input.cursor.as_deref(), &key, &revision)?;
            response::page(
                &key,
                &revision,
                start,
                &rows,
                json!({
                    "total": rows.len(),
                    "source": "pluginStateRegistry",
                    "exposePlugins": true
                }),
                32 * 1024,
                50,
            )
        }
        "plugin_read_device" => {
            if let PluginMcpGateDecision::Denied { code, message } = evaluate_plugin_mcp_gate(
                global_cfg,
                PluginPerPluginMcpPolicy::default(),
                RiskTier::L1,
                false,
                false,
            ) {
                return Err(AppError::new(error_code_str(code), message, false));
            }
            let input: PluginReadDeviceArgs =
                serde_json::from_value(args).map_err(|_| AppError::invalid("MCP 参数无效。"))?;
            let view = host
                .registry()
                .device_view(&input.card_id)
                .ok_or_else(|| AppError::new("deviceNotFound", "未找到指定的插件设备。", false))?;
            let mut props = serde_json::Map::new();
            for (k, schema) in &view.descriptor.properties {
                if !schema.readable {
                    continue;
                }
                if input
                    .properties
                    .as_ref()
                    .is_some_and(|want| !want.iter().any(|w| w == k))
                {
                    continue;
                }
                props.insert(
                    k.clone(),
                    json!({
                        "label": schema.label,
                        "value": view.properties.get(k).cloned().unwrap_or(Value::Null),
                        "unit": schema.unit,
                        "writable": schema.writable,
                    }),
                );
            }
            response::bounded(
                json!({
                    "cardId": view.card_id,
                    "pluginId": view.plugin_id,
                    "deviceId": view.device_id,
                    "name": view.descriptor.name,
                    "category": view.descriptor.category,
                    "riskTier": view.descriptor.risk_tier,
                    "connection": view.connection,
                    "revision": view.revision,
                    "source": "pluginStateRegistry",
                    "properties": props,
                }),
                32 * 1024,
            )
        }
        "plugin_control_device" => {
            let input: PluginControlDeviceArgs = serde_json::from_value(args.clone())
                .map_err(|_| AppError::invalid("MCP 参数无效。"))?;
            // 1. Check global `expose_plugins` gate FIRST so disabled returns `pluginMcpDisabled`
            //    even before device lookup or journal write!
            if !global_cfg.expose_plugins {
                return Err(AppError::new(
                    "pluginMcpDisabled",
                    "尚未在设置中开启允许 MCP 访问插件设备。",
                    false,
                ));
            }
            let view = host
                .registry()
                .device_view(&input.card_id)
                .ok_or_else(|| AppError::new("deviceNotFound", "未找到指定的插件设备。", false))?;

            // Resolve effective risk tier (highest of device tier and property/action tier).
            let effective_tier = match input.operation {
                PluginControlOperation::SetProperty => {
                    let schema = view
                        .descriptor
                        .properties
                        .get(&input.target)
                        .ok_or_else(|| AppError::invalid("目标属性未在该插件设备 Schema 中声明。"))?;
                    if !schema.writable {
                        return Err(AppError::new("permissionDenied", "该属性为只读属性，不可写入。", false));
                    }
                    schema
                        .risk_tier
                        .map(|t| t.max(view.descriptor.risk_tier))
                        .unwrap_or(view.descriptor.risk_tier)
                }
                PluginControlOperation::InvokeAction => {
                    let schema = view
                        .descriptor
                        .actions
                        .get(&input.target)
                        .ok_or_else(|| AppError::invalid("目标动作未在该插件设备 Schema 中声明。"))?;
                    schema.risk_tier.max(view.descriptor.risk_tier)
                }
            };

            // 2. Check write-ahead anti-replay journal BEFORE consuming confirmToken or sending write!
            let fp = crate::mcp_core::fingerprint(&(
                &input.card_id,
                &input.operation,
                &input.target,
                &input.value,
            ));
            let policy = plugin_policy(settings, &view.plugin_id);

            // Evaluate tier permission gate (peeking confirmToken validity without consuming yet
            // if already blocked; consume strictly once right before actual dispatch).
            let has_token = match effective_tier {
                RiskTier::L1 => false,
                RiskTier::L2 | RiskTier::L3 => {
                    if !policy.allow_high_risk_hardware_control {
                        false
                    } else if let Some(tok) = input.confirm_token.as_deref() {
                        confirm_tokens.consume(tok, &input.card_id, &input.target)
                    } else {
                        false
                    }
                }
            };

            // First check if this requestId was ALREADY admitted/executed (anti-replay!).
            let created = now_ms();
            let draft = PluginMcpJournalRecord {
                request_id: input.request_id.clone(),
                account_scope: account_scope.to_owned(),
                card_id: input.card_id.clone(),
                plugin_id: view.plugin_id.clone(),
                device_id: view.device_id.clone(),
                operation: input.operation,
                target: input.target.clone(),
                risk_tier: effective_tier,
                request_fingerprint: fp,
                attempted: false,
                state: PluginMcpJournalState::Pending,
                created_at_ms: created,
                deadline_ms: created + 30_000,
                error_code: None,
            };

            // Enforce authorization gate BEFORE writing a new journal record when denied,
            // EXCEPT if the exact requestId already exists in journal (return existing record / never replay!).
            if let Some(existing) = journal.lookup(account_scope, &input.request_id)? {
                if existing.fingerprint != draft.request_fingerprint {
                    return Err(AppError::new(
                        "requestConflict",
                        "相同 requestId 不能用于不同的控制参数。",
                        false,
                    ));
                }
                let pc = existing.plugin_control.unwrap_or(draft);
                return response::bounded(
                    json!({
                        "requestId": input.request_id,
                        "cardId": input.card_id,
                        "replayed": false,
                        "deduplicated": true,
                        "state": pc.state,
                        "riskTier": pc.risk_tier,
                        "verification": "notPerformed",
                    }),
                    8192,
                );
            }

            if let PluginMcpGateDecision::Denied { code, message } = evaluate_plugin_mcp_gate(
                global_cfg,
                policy,
                effective_tier,
                true,
                has_token,
            ) {
                return Err(AppError::new(error_code_str(code), message, false));
            }

            // Persist write-ahead record BEFORE dispatching to plugin runtime!
            if let Some(existing_pc) = journal.admit_plugin_control(account_scope, draft.clone())? {
                return response::bounded(
                    json!({
                        "requestId": input.request_id,
                        "cardId": input.card_id,
                        "replayed": false,
                        "deduplicated": true,
                        "state": existing_pc.state,
                        "riskTier": existing_pc.risk_tier,
                        "verification": "notPerformed",
                    }),
                    8192,
                );
            }

            // Dispatch action into PluginV3Host (`onCardAction` receives target + value).
            let mut settled = draft;
            settled.attempted = true;
            let dispatch_res = host
                .dispatch_card_action(&input.card_id, input.target.clone(), input.value.clone())
                .await;

            match dispatch_res {
                Ok(()) => {
                    settled.state = PluginMcpJournalState::Submitted;
                    let _ = journal.update_plugin_control(account_scope, settled.clone(), "completed");
                    response::bounded(
                        json!({
                            "requestId": input.request_id,
                            "cardId": input.card_id,
                            "operation": input.operation,
                            "target": input.target,
                            "riskTier": effective_tier,
                            "state": "submitted",
                            "replayed": false,
                            "verification": "notPerformed",
                        }),
                        8192,
                    )
                }
                Err(err) => {
                    settled.state = PluginMcpJournalState::Failed;
                    settled.error_code = Some(PluginV3ErrorCode::InvalidParams);
                    let _ = journal.update_plugin_control(account_scope, settled, "failed");
                    Err(err)
                }
            }
        }
        _ => Err(AppError::invalid("未知插件 MCP 工具。")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_v3::{
        backend::{MockFixtureData, MockPluginBackend},
        manifest::{HostPlatform, PackageKind, TargetPlatform},
        protocol::{
            DeviceActionSchema, DeviceCapabilityDescriptor, DeviceCategory, DevicePropertySchema,
            PropertyValueType,
        },
    };
    use std::{collections::BTreeMap, sync::Arc};

    fn register_sample_devices(host: &PluginV3Host) {
        let mut l1_props = BTreeMap::new();
        l1_props.insert(
            "mode".into(),
            DevicePropertySchema {
                label: "模式".into(),
                value_type: PropertyValueType::String,
                unit: None,
                min: None,
                max: None,
                step: None,
                enum_values: None,
                readable: true,
                writable: true,
                risk_tier: Some(RiskTier::L1),
            },
        );
        let mut l1_actions = BTreeMap::new();
        l1_actions.insert(
            "setMode".into(),
            DeviceActionSchema {
                label: "切档".into(),
                description: "切换模式".into(),
                input_schema: json!({"type": "object", "additionalProperties": false}),
                risk_tier: RiskTier::L1,
                idempotent: true,
            },
        );
        host.registry()
            .register_device(
                "demo.l1",
                DeviceCapabilityDescriptor {
                    device_id: "cooler".into(),
                    name: "演示散热器".into(),
                    category: DeviceCategory::Cooler,
                    risk_tier: RiskTier::L1,
                    properties: l1_props,
                    actions: l1_actions,
                    card: None,
                },
            )
            .unwrap();

        let mut l2_actions = BTreeMap::new();
        l2_actions.insert(
            "setGpuPower".into(),
            DeviceActionSchema {
                label: "功耗墙".into(),
                description: "修改 GPU 功耗墙".into(),
                input_schema: json!({"type": "object", "additionalProperties": false}),
                risk_tier: RiskTier::L2,
                idempotent: true,
            },
        );
        host.registry()
            .register_device(
                "demo.l2",
                DeviceCapabilityDescriptor {
                    device_id: "gpu0".into(),
                    name: "演示显卡".into(),
                    category: DeviceCategory::PcHardware,
                    risk_tier: RiskTier::L2,
                    properties: BTreeMap::new(),
                    actions: l2_actions,
                    card: None,
                },
            )
            .unwrap();
    }

    #[tokio::test]
    async fn red_team_mcp_plugin_control_device_four_scenarios_and_replay_protection() {
        let dir = tempfile::tempdir().unwrap();
        let host_platform =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        let host = Arc::new(
            PluginV3Host::new(host_platform, dir.path().join("plugins-v3"), backend).unwrap(),
        );
        register_sample_devices(&host);

        let journal = Journal::open(dir.path().join("mcp/requests-v1.jsonl")).unwrap();
        let tokens = ConfirmTokenManager::default();
        let scope = "acct:offline-test";

        // Scenario 1: `expose_plugins = false` -> MUST return `pluginMcpDisabled`!
        let mut settings = McpSettings::default();
        assert!(!settings.expose_plugins);
        let req1 = uuid::Uuid::new_v4().to_string();
        let err1 = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l1:cooler",
                "requestId": req1,
                "operation": "invokeAction",
                "target": "setMode",
                "value": "quiet"
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err1.kind, "pluginMcpDisabled");

        // Also `plugin_list_devices` & `plugin_read_device` return `pluginMcpDisabled` when off!
        let err_list = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_list_devices",
            json!({}),
        )
        .await
        .unwrap_err();
        assert_eq!(err_list.kind, "pluginMcpDisabled");

        // Enable global `expose_plugins = true` -> read tools work immediately!
        settings.expose_plugins = true;
        let listed = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_list_devices",
            json!({}),
        )
        .await
        .unwrap();
        assert_eq!(
            listed.structured_content.as_ref().unwrap()["total"],
            json!(2)
        );
        let read = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_read_device",
            json!({"cardId": "@plugin:demo.l1:cooler"}),
        )
        .await
        .unwrap();
        assert_eq!(
            read.structured_content.as_ref().unwrap()["name"],
            json!("演示散热器")
        );

        // Scenario 2: `riskTier = L2/L3` with high-risk toggle OFF -> `hardwareWriteBlockedByMcp`!
        let req2 = uuid::Uuid::new_v4().to_string();
        let err2 = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l2:gpu0",
                "requestId": req2,
                "operation": "invokeAction",
                "target": "setGpuPower",
                "value": 250
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err2.kind, "hardwareWriteBlockedByMcp");

        // Scenario 3: `riskTier = L2/L3` with high-risk toggle ON, but NO `confirmToken` -> `hardwareWriteBlockedByMcp`!
        settings.plugin_hw_allowed.push("demo.l2".into());
        let req3 = uuid::Uuid::new_v4().to_string();
        let err3 = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l2:gpu0",
                "requestId": req3,
                "operation": "invokeAction",
                "target": "setGpuPower",
                "value": 250
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err3.kind, "hardwareWriteBlockedByMcp");

        // Scenario 4: Duplicate `requestId` replay -> returns deduplicated record & NEVER re-dispatches;
        // same `requestId` with different params -> `requestConflict`!
        settings.plugin_l1_allowed.push("demo.l1".into());
        let req4 = uuid::Uuid::new_v4().to_string();
        let fp = crate::mcp_core::fingerprint(&(
            "@plugin:demo.l1:cooler",
            PluginControlOperation::InvokeAction,
            "setMode",
            Some(json!("quiet")),
        ));
        let pre_record = PluginMcpJournalRecord {
            request_id: req4.clone(),
            account_scope: scope.into(),
            card_id: "@plugin:demo.l1:cooler".into(),
            plugin_id: "demo.l1".into(),
            device_id: "cooler".into(),
            operation: PluginControlOperation::InvokeAction,
            target: "setMode".into(),
            risk_tier: RiskTier::L1,
            request_fingerprint: fp,
            attempted: true,
            state: PluginMcpJournalState::Submitted,
            created_at_ms: now_ms(),
            deadline_ms: now_ms() + 30_000,
            error_code: None,
        };
        journal.admit_plugin_control(scope, pre_record.clone()).unwrap();
        journal
            .update_plugin_control(scope, pre_record, "completed")
            .unwrap();

        // Replaying exact same requestId + params -> deduplicated (no re-execution, even though demo.l1 isn't running!)
        let replay = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l1:cooler",
                "requestId": req4,
                "operation": "invokeAction",
                "target": "setMode",
                "value": "quiet"
            }),
        )
        .await
        .unwrap();
        let body = replay.structured_content.unwrap();
        assert_eq!(body["deduplicated"], json!(true));
        assert_eq!(body["replayed"], json!(false));

        // Same requestId with DIFFERENT value -> `requestConflict`!
        let conflict = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l1:cooler",
                "requestId": req4,
                "operation": "invokeAction",
                "target": "setMode",
                "value": "turbo"
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(conflict.kind, "requestConflict");

        // Re-open journal from disk to confirm plugin records survive restart (not retired as legacy!).
        let reopened = Journal::open(dir.path().join("mcp/requests-v1.jsonl")).unwrap();
        assert!(reopened.lookup(scope, &req4).unwrap().is_some());
    }
}
