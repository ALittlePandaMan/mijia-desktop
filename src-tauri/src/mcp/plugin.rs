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
        protocol::{
            DeviceActionSchema, DevicePropertySchema, PluginV3ErrorCode, PropertyValueType,
            RiskTier,
        },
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

fn validate_json_schema_value(prop_schema: &Value, val: &Value, field_name: &str) -> Result<()> {
    if let Some(expected_type) = prop_schema.get("type").and_then(Value::as_str) {
        let type_ok = match expected_type {
            "boolean" => val.is_boolean(),
            "string" => val.is_string(),
            "number" => val.as_f64().is_some_and(f64::is_finite),
            "integer" => val.as_i64().is_some() || val.as_u64().is_some(),
            "array" => val.is_array(),
            "object" => val.is_object(),
            _ => true,
        };
        if !type_ok {
            return Err(AppError::new(
                "invalidParams",
                &format!("参数 '{field_name}' 类型不符合 Schema（期望 {expected_type}）。"),
                false,
            ));
        }
    }
    if let Some(num) = val.as_f64() {
        if !num.is_finite() {
            return Err(AppError::new(
                "invalidParams",
                &format!("参数 '{field_name}' 必须为有限数值。"),
                false,
            ));
        }
        if let Some(min) = prop_schema.get("minimum").and_then(Value::as_f64) {
            if num < min {
                return Err(AppError::new(
                    "invalidParams",
                    &format!("参数 '{field_name}' 低于允许最小值 {min}。"),
                    false,
                ));
            }
        }
        if let Some(max) = prop_schema.get("maximum").and_then(Value::as_f64) {
            if num > max {
                return Err(AppError::new(
                    "invalidParams",
                    &format!("参数 '{field_name}' 超出允许最大值 {max}。"),
                    false,
                ));
            }
        }
    }
    if let Some(enum_list) = prop_schema.get("enum").and_then(Value::as_array) {
        if !enum_list.iter().any(|allowed| allowed == val) {
            return Err(AppError::new(
                "invalidParams",
                &format!("参数 '{field_name}' 不在允许枚举集合内。"),
                false,
            ));
        }
    }
    Ok(())
}

/// Validates a `SetProperty` value against the plugin device's `DevicePropertySchema`.
fn validate_property_write_value(
    schema: &DevicePropertySchema,
    value: Option<&Value>,
) -> Result<()> {
    let Some(val) = value else {
        return Err(AppError::new(
            "invalidParams",
            "setProperty 操作必须提供参数 value。",
            false,
        ));
    };
    if val.is_null() {
        return Err(AppError::new(
            "invalidParams",
            "setProperty 参数 value 不能为空（null）。",
            false,
        ));
    }
    match schema.value_type {
        PropertyValueType::Boolean => {
            if !val.is_boolean() {
                return Err(AppError::new(
                    "invalidParams",
                    "属性值类型不匹配：期望 boolean。",
                    false,
                ));
            }
        }
        PropertyValueType::Number => {
            let Some(num) = val.as_f64().filter(|n| n.is_finite()) else {
                return Err(AppError::new(
                    "invalidParams",
                    "属性值类型不匹配：期望有限 number。",
                    false,
                ));
            };
            if let Some(min) = schema.min {
                if num < min {
                    return Err(AppError::new(
                        "invalidParams",
                        &format!("属性数值 {num} 低于允许下限 {min}。"),
                        false,
                    ));
                }
            }
            if let Some(max) = schema.max {
                if num > max {
                    return Err(AppError::new(
                        "invalidParams",
                        &format!("属性数值 {num} 超出允许上限 {max}。"),
                        false,
                    ));
                }
            }
        }
        PropertyValueType::Integer => {
            let Some(num) = val
                .as_i64()
                .map(|i| i as f64)
                .or_else(|| val.as_u64().map(|u| u as f64))
            else {
                return Err(AppError::new(
                    "invalidParams",
                    "属性值类型不匹配：期望 integer。",
                    false,
                ));
            };
            if let Some(min) = schema.min {
                if num < min {
                    return Err(AppError::new(
                        "invalidParams",
                        &format!("属性整数值 {num} 低于允许下限 {min}。"),
                        false,
                    ));
                }
            }
            if let Some(max) = schema.max {
                if num > max {
                    return Err(AppError::new(
                        "invalidParams",
                        &format!("属性整数值 {num} 超出允许上限 {max}。"),
                        false,
                    ));
                }
            }
        }
        PropertyValueType::String => {
            if !val.is_string() {
                return Err(AppError::new(
                    "invalidParams",
                    "属性值类型不匹配：期望 string。",
                    false,
                ));
            }
        }
        PropertyValueType::Enum => {
            if !(val.is_string() || val.is_number() || val.is_boolean()) {
                return Err(AppError::new(
                    "invalidParams",
                    "枚举属性值必须为字符串、数字或布尔值。",
                    false,
                ));
            }
        }
        PropertyValueType::Array => {
            if !val.is_array() {
                return Err(AppError::new(
                    "invalidParams",
                    "属性值类型不匹配：期望 array。",
                    false,
                ));
            }
        }
    }
    if let Some(enum_values) = &schema.enum_values {
        if !enum_values.iter().any(|opt| &opt.value == val) {
            return Err(AppError::new(
                "invalidParams",
                "属性值不在该属性声明的 enumValues 允许范围内。",
                false,
            ));
        }
    }
    Ok(())
}

/// Validates an `InvokeAction` value against the action's declared `inputSchema`.
fn validate_action_value(schema: &DeviceActionSchema, value: Option<&Value>) -> Result<()> {
    let Some(obj_schema) = schema.input_schema.as_object() else {
        return Ok(());
    };
    let props = obj_schema.get("properties").and_then(Value::as_object);
    let required: Vec<&str> = obj_schema
        .get("required")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let disallow_extra = obj_schema
        .get("additionalProperties")
        .and_then(Value::as_bool)
        == Some(false);

    match value {
        None | Some(Value::Null) => {
            if !required.is_empty() {
                return Err(AppError::new(
                    "invalidParams",
                    &format!("动作缺少必填参数：{}。", required.join(", ")),
                    false,
                ));
            }
            Ok(())
        }
        Some(Value::Object(map)) => {
            if disallow_extra {
                if let Some(props) = props {
                    for k in map.keys() {
                        if !props.contains_key(k) {
                            return Err(AppError::new(
                                "invalidParams",
                                &format!("动作包含未声明的额外参数 '{k}'。"),
                                false,
                            ));
                        }
                    }
                } else if !map.is_empty() {
                    return Err(AppError::new(
                        "invalidParams",
                        "该动作不接受额外的对象参数。",
                        false,
                    ));
                }
            }
            for req in &required {
                if !map.contains_key(*req) {
                    return Err(AppError::new(
                        "invalidParams",
                        &format!("动作缺少必填参数 '{req}'。"),
                        false,
                    ));
                }
            }
            if let Some(props) = props {
                for (k, v) in map {
                    if let Some(ps) = props.get(k) {
                        validate_json_schema_value(ps, v, k)?;
                    }
                }
            }
            Ok(())
        }
        Some(scalar) => {
            if let Some(props) = props {
                if props.len() == 1 {
                    let (field_name, field_schema) = props.iter().next().unwrap();
                    return validate_json_schema_value(field_schema, scalar, field_name);
                }
                if props.len() > 1 && required.len() > 1 {
                    return Err(AppError::new(
                        "invalidParams",
                        "该动作需要包含多个必填字段的 JSON 对象参数。",
                        false,
                    ));
                }
                if props.is_empty() && disallow_extra {
                    return Err(AppError::new(
                        "invalidParams",
                        "该动作不接受参数 value。",
                        false,
                    ));
                }
            }
            Ok(())
        }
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
            //    before device lookup, journal lookup, or confirmToken consumption.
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

            // 2. Check write-ahead anti-replay journal & conflict BEFORE consuming confirmToken!
            //    Duplicate `requestId` or `requestConflict` must NEVER burn a valid `confirmToken`.
            let fp = crate::mcp_core::fingerprint(&(
                &input.card_id,
                &input.operation,
                &input.target,
                &input.value,
            ));
            if let Some(existing) = journal.lookup(account_scope, &input.request_id)? {
                if existing.fingerprint != fp {
                    return Err(AppError::new(
                        "requestConflict",
                        "相同 requestId 不能用于不同的控制参数。",
                        false,
                    ));
                }
                let pc_state = existing
                    .plugin_control
                    .as_ref()
                    .map(|p| json!(p.state))
                    .unwrap_or_else(|| json!("submitted"));
                let pc_tier = existing
                    .plugin_control
                    .as_ref()
                    .map(|p| json!(p.risk_tier))
                    .unwrap_or_else(|| json!(view.descriptor.risk_tier));
                return response::bounded(
                    json!({
                        "requestId": input.request_id,
                        "cardId": input.card_id,
                        "replayed": false,
                        "deduplicated": true,
                        "state": pc_state,
                        "riskTier": pc_tier,
                        "verification": "notPerformed",
                    }),
                    8192,
                );
            }

            // 3. Resolve target schema & effective risk tier.
            let effective_tier = match input.operation {
                PluginControlOperation::SetProperty => {
                    let schema = view
                        .descriptor
                        .properties
                        .get(&input.target)
                        .ok_or_else(|| {
                            AppError::new(
                                "invalidParams",
                                "目标属性未在该插件设备 Schema 中声明。",
                                false,
                            )
                        })?;
                    if !schema.writable {
                        return Err(AppError::new(
                            "permissionDenied",
                            "该属性为只读属性，不可写入。",
                            false,
                        ));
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
                        .ok_or_else(|| {
                            AppError::new(
                                "invalidParams",
                                "目标动作未在该插件设备 Schema 中声明。",
                                false,
                            )
                        })?;
                    schema.risk_tier.max(view.descriptor.risk_tier)
                }
            };

            // 4. Check per-plugin permission policy BEFORE Schema check / confirmToken consumption.
            let policy = plugin_policy(settings, &view.plugin_id);
            match effective_tier {
                RiskTier::L1 => {
                    if let PluginMcpGateDecision::Denied { code, message } =
                        evaluate_plugin_mcp_gate(global_cfg, policy, RiskTier::L1, true, false)
                    {
                        return Err(AppError::new(error_code_str(code), message, false));
                    }
                }
                RiskTier::L2 | RiskTier::L3 => {
                    if !policy.allow_high_risk_hardware_control {
                        return Err(AppError::new(
                            "hardwareWriteBlockedByMcp",
                            "L2/L3 底层硬件写入默认拦截：需在设置中显式为该插件开启高危硬件控制权限。",
                            false,
                        ));
                    }
                }
            }

            // 5. Validate `input.value` against DevicePropertySchema / DeviceActionSchema
            //    BEFORE consuming `confirmToken` and BEFORE admitting to journal!
            match input.operation {
                PluginControlOperation::SetProperty => {
                    let schema = view.descriptor.properties.get(&input.target).unwrap();
                    validate_property_write_value(schema, input.value.as_ref())?;
                }
                PluginControlOperation::InvokeAction => {
                    let schema = view.descriptor.actions.get(&input.target).unwrap();
                    validate_action_value(schema, input.value.as_ref())?;
                }
            }

            // 6. ONLY NOW consume the single-use 5-min `confirmToken` right before admitting!
            let has_token = match effective_tier {
                RiskTier::L1 => false,
                RiskTier::L2 | RiskTier::L3 => input
                    .confirm_token
                    .as_deref()
                    .is_some_and(|tok| confirm_tokens.consume(tok, &input.card_id, &input.target)),
            };
            if let PluginMcpGateDecision::Denied { code, message } =
                evaluate_plugin_mcp_gate(global_cfg, policy, effective_tier, true, has_token)
            {
                return Err(AppError::new(error_code_str(code), message, false));
            }

            // 7. Persist write-ahead record BEFORE dispatching to plugin runtime!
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

            // 8. Dispatch action into PluginV3Host (`onCardAction` receives target + value).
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

    #[tokio::test]
    async fn confirm_token_not_burned_on_replay_or_invalid_schema_and_single_use_on_l2_write() {
        use crate::plugin_v3::protocol::EnumOption;
        use std::fs;

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("plugins-v3");
        let plugin_dir = tmp.path().join("demo-l2-mcp");
        fs::create_dir_all(plugin_dir.join("dist")).unwrap();
        fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_string_pretty(&json!({
                "apiVersion": 3,
                "id": "demo.l2.live",
                "name": "L2 Live Demo",
                "version": "1.0.0",
                "minHost": "0.1.10",
                "platforms": ["windows"],
                "runtime": { "kind": "js", "entry": "dist/index.mjs" }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            plugin_dir.join("dist/index.mjs"),
            r#"
            let ctxRef = null;
            export default {
              setup(ctx) {
                ctxRef = ctx;
                ctx.devices.register({
                  deviceId: 'gpu0',
                  name: '演示显卡',
                  category: 'pc-hardware',
                  riskTier: 'L2',
                  properties: {
                    powerLimitW: {
                      label: '功耗上限',
                      valueType: 'number',
                      min: 150,
                      max: 350,
                      unit: 'W',
                      readable: true,
                      writable: true,
                      riskTier: 'L2'
                    },
                    fanMode: {
                      label: '风扇模式',
                      valueType: 'enum',
                      enumValues: [
                        { value: 'auto', label: '自动' },
                        { value: 'manual', label: '手动' }
                      ],
                      readable: true,
                      writable: true,
                      riskTier: 'L2'
                    }
                  },
                  actions: {
                    setGpuPower: {
                      label: '设置功耗墙',
                      description: '设置显卡功耗上限',
                      inputSchema: {
                        type: 'object',
                        properties: { watts: { type: 'number', minimum: 150, maximum: 350 } },
                        required: ['watts'],
                        additionalProperties: false
                      },
                      riskTier: 'L2',
                      idempotent: true
                    }
                  },
                  card: { subtitle: [{ prop: 'powerLimitW', suffix: ' W' }] }
                });
                ctx.devices.publishState('gpu0', {
                  connection: 'connected',
                  properties: { powerLimitW: 300, fanMode: 'auto' }
                });
              },
              onCardAction({ action, value }) {
                if (action === 'powerLimitW') {
                  ctxRef.devices.publishState('gpu0', { properties: { powerLimitW: Number(value) } });
                } else if (action === 'setGpuPower') {
                  const watts = typeof value === 'object' && value !== null ? value.watts : value;
                  ctxRef.devices.publishState('gpu0', { properties: { powerLimitW: Number(watts) } });
                }
              }
            };
            "#,
        )
        .unwrap();

        let platform =
            HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        let backend = Arc::new(MockPluginBackend::from_fixture(MockFixtureData::default()));
        let host = Arc::new(PluginV3Host::new(platform, data_dir, backend).unwrap());
        host.link_directory(plugin_dir).await.unwrap();

        let journal = Journal::open(tmp.path().join("mcp/requests-v1.jsonl")).unwrap();
        let tokens = ConfirmTokenManager::default();
        let scope = "acct:l2-test";
        let mut settings = McpSettings::default();
        settings.expose_plugins = true;
        settings.plugin_hw_allowed.push("demo.l2.live".into());

        // Pre-seed a completed requestId to verify replay does NOT burn a valid confirmToken.
        let dup_req = uuid::Uuid::new_v4().to_string();
        let dup_fp = crate::mcp_core::fingerprint(&(
            "@plugin:demo.l2.live:gpu0",
            PluginControlOperation::SetProperty,
            "powerLimitW",
            Some(json!(260)),
        ));
        let pre = PluginMcpJournalRecord {
            request_id: dup_req.clone(),
            account_scope: scope.into(),
            card_id: "@plugin:demo.l2.live:gpu0".into(),
            plugin_id: "demo.l2.live".into(),
            device_id: "gpu0".into(),
            operation: PluginControlOperation::SetProperty,
            target: "powerLimitW".into(),
            risk_tier: RiskTier::L2,
            request_fingerprint: dup_fp,
            attempted: true,
            state: PluginMcpJournalState::Submitted,
            created_at_ms: now_ms(),
            deadline_ms: now_ms() + 30_000,
            error_code: None,
        };
        journal.admit_plugin_control(scope, pre.clone()).unwrap();
        journal.update_plugin_control(scope, pre, "completed").unwrap();

        // Issue ONE valid confirmToken for powerLimitW.
        let issued = tokens.issue("@plugin:demo.l2.live:gpu0", "powerLimitW");

        // 1. Duplicate requestId carrying the valid token -> deduplicated, MUST NOT burn token!
        let dedup = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l2.live:gpu0",
                "requestId": dup_req,
                "operation": "setProperty",
                "target": "powerLimitW",
                "value": 260,
                "confirmToken": issued.token
            }),
        )
        .await
        .unwrap();
        assert_eq!(dedup.structured_content.unwrap()["deduplicated"], json!(true));

        // 2. Out-of-range SetProperty (999 > 350) carrying the same token -> `invalidParams`,
        //    NOT written to journal, and MUST NOT burn token!
        let bad_req = uuid::Uuid::new_v4().to_string();
        let bad_err = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l2.live:gpu0",
                "requestId": bad_req,
                "operation": "setProperty",
                "target": "powerLimitW",
                "value": 999,
                "confirmToken": issued.token
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(bad_err.kind, "invalidParams");
        assert!(journal.lookup(scope, &bad_req).unwrap().is_none());

        // 3. Invalid enum SetProperty -> `invalidParams`, NOT written to journal!
        let bad_enum_req = uuid::Uuid::new_v4().to_string();
        let bad_enum = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l2.live:gpu0",
                "requestId": bad_enum_req,
                "operation": "setProperty",
                "target": "fanMode",
                "value": "nuclear"
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(bad_enum.kind, "invalidParams");
        assert!(journal.lookup(scope, &bad_enum_req).unwrap().is_none());

        // 4. Invalid InvokeAction extra key under `additionalProperties: false` -> `invalidParams`!
        let bad_act_req = uuid::Uuid::new_v4().to_string();
        let bad_act = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l2.live:gpu0",
                "requestId": bad_act_req,
                "operation": "invokeAction",
                "target": "setGpuPower",
                "value": { "watts": 250, "hack": true }
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(bad_act.kind, "invalidParams");
        assert!(journal.lookup(scope, &bad_act_req).unwrap().is_none());

        // 5. Now submit a VALID L2 write using that SAME unburned token -> SUCCEEDS!
        let ok_req = uuid::Uuid::new_v4().to_string();
        let ok_res = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l2.live:gpu0",
                "requestId": ok_req,
                "operation": "setProperty",
                "target": "powerLimitW",
                "value": 240,
                "confirmToken": issued.token
            }),
        )
        .await
        .unwrap();
        assert_eq!(ok_res.structured_content.unwrap()["state"], json!("submitted"));
        assert_eq!(
            host.card_snapshot("@plugin:demo.l2.live:gpu0")
                .unwrap()
                .subtitle,
            "240 W"
        );

        // 6. Reusing the SAME confirmToken with a fresh requestId MUST fail (`hardwareWriteBlockedByMcp`)!
        let reuse_req = uuid::Uuid::new_v4().to_string();
        let reuse_err = execute_plugin_mcp_tool(
            &host,
            &settings,
            &journal,
            &tokens,
            scope,
            "plugin_control_device",
            json!({
                "cardId": "@plugin:demo.l2.live:gpu0",
                "requestId": reuse_req,
                "operation": "setProperty",
                "target": "powerLimitW",
                "value": 230,
                "confirmToken": issued.token
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(reuse_err.kind, "hardwareWriteBlockedByMcp");
        assert!(journal.lookup(scope, &reuse_req).unwrap().is_none());

        let _ = EnumOption { value: json!("x"), label: "x".into() };
        host.shutdown().await;
    }
}
