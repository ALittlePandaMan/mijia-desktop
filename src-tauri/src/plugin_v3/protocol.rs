//! Frozen Plugin API v3 control-plane & data-plane protocol contracts.
//!
//! Phase 0 contract source of truth paired 1:1 with `packages/plugin-sdk/index.d.ts`,
//! `packages/plugin-sdk/blocks.ts`, and `src/plugin-card-snapshot.ts`.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const JSONRPC_VERSION: &str = "2.0";
pub const BINARY_FRAME_MAGIC: u8 = 0x4D; // 'M'
pub const BINARY_FRAME_HEADER_LEN: usize = 8;
pub const MAX_CONTROL_FRAME_BYTES: usize = 1024 * 1024; // 1 MiB
pub const MAX_BINARY_STREAM_FRAME_BYTES: usize = 4 * 1024 * 1024; // 4 MiB
pub const MAX_SHM_DESCRIPTOR_BYTES: usize = 4096;
pub const MAX_SHM_RING_CAPACITY_BYTES: u32 = 16 * 1024 * 1024; // 16 MiB
pub const MAX_SERVICE_CALL_DEPTH: usize = 4;
pub const MAX_CAUSAL_HOPS: u8 = 3;
pub const MAX_CARD_DELTA_HISTORY: usize = 256;

/// Standard wire error codes frozen across QuickJS, Sidecar, Host, MCP, and Store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PluginV3ErrorCode {
    #[serde(rename = "pluginUnsupportedPlatform")]
    PluginUnsupportedPlatform,
    #[serde(rename = "pluginHostTooOld")]
    PluginHostTooOld,
    #[serde(rename = "pluginLegacyApi")]
    PluginLegacyApi,
    #[serde(rename = "INVALID_SERVICE_NAMESPACE")]
    InvalidServiceNamespace,
    #[serde(rename = "SERVICE_ALREADY_PROVIDED")]
    ServiceAlreadyProvided,
    #[serde(rename = "SERVICE_SUSPENDED")]
    ServiceSuspended,
    #[serde(rename = "SERVICE_CYCLE_DETECTED")]
    ServiceCycleDetected,
    #[serde(rename = "CAUSAL_LOOP_DETECTED")]
    CausalLoopDetected,
    #[serde(rename = "BUS_CONTENTION")]
    BusContention,
    #[serde(rename = "FORBIDDEN_HOST_PORT")]
    ForbiddenHostPort,
    #[serde(rename = "RATE_LIMITED")]
    RateLimited,
    #[serde(rename = "TOO_MANY_INFLIGHT")]
    TooManyInflight,
    #[serde(rename = "sidecarBlockedBySecuritySoftware")]
    SidecarBlockedBySecuritySoftware,
    #[serde(rename = "pluginMcpDisabled")]
    PluginMcpDisabled,
    #[serde(rename = "hardwareWriteBlockedByMcp")]
    HardwareWriteBlockedByMcp,
    #[serde(rename = "RuntimeInterrupted")]
    RuntimeInterrupted,
    #[serde(rename = "OutOfMemory")]
    OutOfMemory,
    #[serde(rename = "INVALID_PARAMS")]
    InvalidParams,
    #[serde(rename = "PERMISSION_DENIED")]
    PermissionDenied,
    #[serde(rename = "DEVICE_NOT_FOUND")]
    DeviceNotFound,
    #[serde(rename = "CIRCUIT_OPEN")]
    CircuitOpen,
}

// ============================================================================
// JSON-RPC 2.0 Control Plane
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum JsonRpcId {
    Number(i64),
    String(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: JsonRpcId,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JsonRpcNotification {
    pub jsonrpc: String,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<PluginV3ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: JsonRpcId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

// ============================================================================
// 8-Byte Header Mixed Binary Frame Protocol (Sidecar Data Plane, ADR-04)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameType {
    ControlJson = 0x01,
    BinaryStream = 0x02,
    ShmDescriptor = 0x03,
}

impl FrameType {
    pub fn from_byte(byte: u8) -> Result<Self, FrameError> {
        match byte {
            0x01 => Ok(Self::ControlJson),
            0x02 => Ok(Self::BinaryStream),
            0x03 => Ok(Self::ShmDescriptor),
            _ => Err(FrameError::UnknownFrameType(byte)),
        }
    }

    pub const fn max_payload_bytes(self) -> usize {
        match self {
            Self::ControlJson => MAX_CONTROL_FRAME_BYTES,
            Self::BinaryStream => MAX_BINARY_STREAM_FRAME_BYTES,
            Self::ShmDescriptor => MAX_SHM_DESCRIPTOR_BYTES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    pub frame_type: FrameType,
    pub flags: u16,
    pub payload_len: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    TooShort,
    InvalidMagic(u8),
    UnknownFrameType(u8),
    PayloadTooLarge { actual: usize, max: usize },
    TruncatedPayload { expected: usize, actual: usize },
    MalformedBinaryStream,
}

pub fn encode_frame(frame_type: FrameType, flags: u16, payload: &[u8]) -> Result<Vec<u8>, FrameError> {
    let max = frame_type.max_payload_bytes();
    if payload.len() > max {
        return Err(FrameError::PayloadTooLarge {
            actual: payload.len(),
            max,
        });
    }
    let mut out = Vec::with_capacity(BINARY_FRAME_HEADER_LEN + payload.len());
    out.push(BINARY_FRAME_MAGIC);
    out.push(frame_type as u8);
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Validates and parses an 8-byte fixed mixed-binary frame header before allocating the body.
pub fn decode_frame_header(bytes: &[u8; BINARY_FRAME_HEADER_LEN]) -> Result<FrameHeader, FrameError> {
    if bytes[0] != BINARY_FRAME_MAGIC {
        return Err(FrameError::InvalidMagic(bytes[0]));
    }
    let frame_type = FrameType::from_byte(bytes[1])?;
    let flags = u16::from_le_bytes([bytes[2], bytes[3]]);
    let payload_len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let len = payload_len as usize;
    let max = frame_type.max_payload_bytes();
    if len > max {
        return Err(FrameError::PayloadTooLarge { actual: len, max });
    }
    Ok(FrameHeader {
        frame_type,
        flags,
        payload_len,
    })
}

pub fn decode_frame(bytes: &[u8]) -> Result<(FrameHeader, &[u8]), FrameError> {
    if bytes.len() < BINARY_FRAME_HEADER_LEN {
        return Err(FrameError::TooShort);
    }
    let hdr_bytes: &[u8; BINARY_FRAME_HEADER_LEN] = bytes[..BINARY_FRAME_HEADER_LEN]
        .try_into()
        .map_err(|_| FrameError::TooShort)?;
    let header = decode_frame_header(hdr_bytes)?;
    let len = header.payload_len as usize;
    let body = &bytes[BINARY_FRAME_HEADER_LEN..];
    if body.len() != len {
        return Err(FrameError::TruncatedPayload {
            expected: len,
            actual: body.len(),
        });
    }
    Ok((header, body))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinaryStreamPayload {
    pub channel_id: u32,
    pub seq: u32,
    pub data: Vec<u8>,
}

impl BinaryStreamPayload {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + self.data.len());
        out.extend_from_slice(&self.channel_id.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.data);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, FrameError> {
        if bytes.len() < 8 {
            return Err(FrameError::MalformedBinaryStream);
        }
        Ok(Self {
            channel_id: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            seq: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            data: bytes[8..].to_vec(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShmRingDescriptor {
    pub plugin_id: String,
    pub ring_id: String,
    pub mapping_name: String,
    pub capacity_bytes: u32,
    pub slot_bytes: u32,
}

impl ShmRingDescriptor {
    /// Enforces strict local namespace isolation (`Local\MijiaPluginShm.<pluginId>.<ringId>`)
    /// and bounded ring sizing (<= 16 MiB, integer slot multiple).
    pub fn validate(&self, expected_plugin_id: &str) -> Result<(), PluginV3ErrorCode> {
        if self.plugin_id != expected_plugin_id {
            return Err(PluginV3ErrorCode::PermissionDenied);
        }
        let valid_ring = (1..=32).contains(&self.ring_id.len())
            && self.ring_id.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
            });
        if !valid_ring {
            return Err(PluginV3ErrorCode::InvalidParams);
        }
        let expected_name = format!(r"Local\MijiaPluginShm.{}.{}", self.plugin_id, self.ring_id);
        if self.mapping_name != expected_name {
            return Err(PluginV3ErrorCode::PermissionDenied);
        }
        if self.capacity_bytes == 0
            || self.capacity_bytes > MAX_SHM_RING_CAPACITY_BYTES
            || self.slot_bytes == 0
            || self.slot_bytes > self.capacity_bytes
            || self.capacity_bytes % self.slot_bytes != 0
        {
            return Err(PluginV3ErrorCode::InvalidParams);
        }
        Ok(())
    }
}

// ============================================================================
// Single Source of Truth Device Capability Schema & Card Template Binding
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RiskTier {
    L1,
    L2,
    L3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeviceCategory {
    Cooler,
    Light,
    Ac,
    Curtain,
    Switch,
    Sensor,
    PcHardware,
    Peripheral,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PropertyValueType {
    Boolean,
    Number,
    Integer,
    String,
    Enum,
    Array,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnumOption {
    pub value: Value,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevicePropertySchema {
    pub label: String,
    pub value_type: PropertyValueType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enum_values: Option<Vec<EnumOption>>,
    pub readable: bool,
    pub writable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk_tier: Option<RiskTier>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceActionSchema {
    pub label: String,
    pub description: String,
    pub input_schema: Value,
    pub risk_tier: RiskTier,
    pub idempotent: bool,
}

impl DeviceActionSchema {
    pub fn has_strict_object_schema(&self) -> bool {
        let Some(obj) = self.input_schema.as_object() else {
            return false;
        };
        obj.get("type").and_then(Value::as_str) == Some("object")
            && obj.get("additionalProperties").and_then(Value::as_bool) == Some(false)
    }
}

/// Text segment inside `CardTemplateBinding.subtitle`.
///
/// Formatting contract (Rust host output is the authoritative source of truth;
/// `src/plugin-card-snapshot.ts` mirrors this logic for local preview/tests):
/// - For enum properties (or any property defining `enumValues`), matching values default to
///   `enumValues[i].label`.
/// - For boolean values, defaults to `"开"` / `"关"` (matching existing Chinese device cards).
/// - For numeric values, optional `decimals` (clamped 0..=6) rounds to fixed decimal places
///   via standard Rust `{:.p$}` / JS `Number.prototype.toFixed(p)` formatting.
/// - Missing/`null` values render `fallback` or `"—"` (keeping `0` distinct from missing).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CardTextPart {
    Literal {
        literal: String,
    },
    Prop {
        prop: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prefix: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suffix: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fallback: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decimals: Option<u8>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardShortcutKind {
    Power,
    Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CardShortcutBinding {
    pub kind: CardShortcutKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CardLargePresentationKind {
    Slider,
    Stepper,
    Brightness,
    Curtain,
    Readings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CardLargePresentationBinding {
    pub kind: CardLargePresentationKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_prop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_prop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading_props: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CardTemplateBinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_prop: Option<String>,
    pub subtitle: Vec<CardTextPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_prop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<CardShortcutBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_presentation: Option<CardLargePresentationBinding>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceCapabilityDescriptor {
    pub device_id: String,
    pub name: String,
    pub category: DeviceCategory,
    pub risk_tier: RiskTier,
    #[serde(default)]
    pub properties: BTreeMap<String, DevicePropertySchema>,
    #[serde(default)]
    pub actions: BTreeMap<String, DeviceActionSchema>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<CardTemplateBinding>,
}

pub fn is_valid_device_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (1..=64).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardConnectionState {
    Reading,
    Connected,
    Disconnected,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CardRenderOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublishStatePayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<CardConnectionState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<BTreeMap<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_override: Option<CardRenderOverride>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginLargeReadingItem {
    pub id: String,
    pub label: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginLargeCardState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readings: Option<Vec<PluginLargeReadingItem>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCardSnapshot {
    pub card_id: String,
    pub plugin_id: String,
    pub device_id: String,
    pub name: String,
    pub category: DeviceCategory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<String>,
    pub connection: CardConnectionState,
    pub subtitle: String,
    // Only the fields already visible on the card may be re-rendered locally.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projection_parts: Vec<CardTextPart>,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<CardShortcutBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_presentation: Option<CardLargePresentationBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_state: Option<PluginLargeCardState>,
    #[serde(default)]
    pub reload_epoch: u64,
    pub revision: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCardPatch {
    pub card_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<CardConnectionState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<Option<CardShortcutBinding>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_presentation: Option<Option<CardLargePresentationBinding>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_state: Option<Option<PluginLargeCardState>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload_epoch: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum CardOp {
    Upsert { card: PluginCardSnapshot },
    Patch { patch: PluginCardPatch },
    Remove {
        #[serde(rename = "cardId")]
        card_id: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCardDelta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_revision: Option<u64>,
    pub revision: u64,
    pub plugin_id: String,
    pub ops: Vec<CardOp>,
}

/// Format a property value identically to `src/plugin-card-snapshot.ts#formatCardPropertyValue`.
pub fn format_card_property_value(
    value: Option<&Value>,
    schema: Option<&DevicePropertySchema>,
    decimals: Option<u8>,
    fallback: Option<&str>,
) -> String {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return fallback.unwrap_or("—").to_owned();
    };
    if let Some(options) = schema.and_then(|s| s.enum_values.as_ref()) {
        if let Some(matched) = options.iter().find(|opt| &opt.value == value) {
            return matched.label.clone();
        }
    }
    match value {
        Value::Number(num) => {
            if let Some(prec) = decimals {
                let p = usize::from(prec.min(6));
                if let Some(f) = num.as_f64().filter(|f| f.is_finite()) {
                    return format!("{f:.p$}");
                }
            }
            if let Some(i) = num.as_i64() {
                i.to_string()
            } else if let Some(u) = num.as_u64() {
                u.to_string()
            } else if let Some(f) = num.as_f64() {
                f.to_string()
            } else {
                fallback.unwrap_or("—").to_owned()
            }
        }
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "开" } else { "关" }.to_owned(),
        _ => value.to_string(),
    }
}

/// Evaluate `CardTemplateBinding.subtitle` against live properties & property schemas.
pub fn derive_card_subtitle(
    parts: &[CardTextPart],
    properties: &BTreeMap<String, Value>,
    schemas: &BTreeMap<String, DevicePropertySchema>,
) -> String {
    let mut rendered = Vec::with_capacity(parts.len());
    for part in parts {
        match part {
            CardTextPart::Literal { literal } => {
                if !literal.is_empty() {
                    rendered.push(literal.clone());
                }
            }
            CardTextPart::Prop {
                prop,
                prefix,
                suffix,
                fallback,
                decimals,
            } => {
                let value = properties.get(prop);
                let schema = schemas.get(prop);
                let text =
                    format_card_property_value(value, schema, *decimals, fallback.as_deref());
                let is_missing = value.is_none_or(Value::is_null);
                if is_missing {
                    rendered.push(text);
                } else {
                    let mut seg = String::new();
                    if let Some(pre) = prefix {
                        seg.push_str(pre);
                    }
                    seg.push_str(&text);
                    if let Some(suf) = suffix {
                        seg.push_str(suf);
                    }
                    rendered.push(seg);
                }
            }
        }
    }
    rendered.join(" | ")
}

// ============================================================================
// BlockNode Detail UI Tree (Existing ui-kit + 5 New General Blocks)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SwitchBlockItem {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prop: Option<String>,
    pub checked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModeBlockOption {
    pub value: Value,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SegmentedOption {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CurtainOpeningKind {
    Left,
    Right,
    Double,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CurvePoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadingBlockItem {
    pub id: String,
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DropdownOption {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InputFieldKind {
    Text,
    Number,
    Password,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FooterButton {
    pub label: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChartKind {
    Line,
    Bar,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartSeries {
    pub id: String,
    pub label: String,
    pub values: Vec<Option<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WizardStep {
    pub id: String,
    pub title: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChecklistItem {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub checked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BannerTone {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HeaderConnectionInfo {
    pub label: String,
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HeaderMetricItem {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HeaderStatusItem {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModeCardVariant {
    Icons,
    Segments,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModeHeaderSwitch {
    pub id: String,
    pub label: String,
    pub checked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    pub action: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum BlockNode {
    Header {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subtitle: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artwork: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        badge: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        connection: Option<HeaderConnectionInfo>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metrics: Option<Vec<HeaderMetricItem>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<Vec<HeaderStatusItem>>,
    },
    Section {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
    },
    PowerCard {
        #[serde(rename = "blockId")]
        block_id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        on: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Switches {
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        items: Vec<SwitchBlockItem>,
    },
    ModeCard {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subtitle: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        selected: Value,
        options: Vec<ModeBlockOption>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        variant: Option<ModeCardVariant>,
        #[serde(default, rename = "headerSwitch", skip_serializing_if = "Option::is_none")]
        header_switch: Option<ModeHeaderSwitch>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Segmented {
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        selected: String,
        options: Vec<SegmentedOption>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Slider {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        value: Option<f64>,
        min: f64,
        max: f64,
        step: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decimals: Option<u8>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        discrete: bool,
        #[serde(default, rename = "valueLabels", skip_serializing_if = "Option::is_none")]
        value_labels: Option<Vec<String>>,
        #[serde(default, rename = "footerSwitch", skip_serializing_if = "Option::is_none")]
        footer_switch: Option<SwitchBlockItem>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Stepper {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        value: Option<f64>,
        min: f64,
        max: f64,
        step: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decimals: Option<u8>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Brightness {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        value: Option<f64>,
        min: f64,
        max: f64,
        step: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    ColorTemp {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        value: Option<f64>,
        min: f64,
        max: f64,
        step: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Curtain {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        value: Option<f64>,
        opening: CurtainOpeningKind,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Curve {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        points: Vec<CurvePoint>,
        #[serde(rename = "xLabel")]
        x_label: String,
        #[serde(rename = "yLabel")]
        y_label: String,
        #[serde(rename = "xMin")]
        x_min: f64,
        #[serde(rename = "xMax")]
        x_max: f64,
        #[serde(rename = "yMin")]
        y_min: f64,
        #[serde(rename = "yMax")]
        y_max: f64,
        #[serde(default, rename = "yStep", skip_serializing_if = "Option::is_none")]
        y_step: Option<f64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Color {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hex: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        colors: Option<Vec<String>>,
        #[serde(default, rename = "minColors", skip_serializing_if = "Option::is_none")]
        min_colors: Option<usize>,
        #[serde(default, rename = "maxColors", skip_serializing_if = "Option::is_none")]
        max_colors: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        presets: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Readings {
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        items: Vec<ReadingBlockItem>,
    },
    Dropdown {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        selected: Option<String>,
        options: Vec<DropdownOption>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Input {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prop: Option<String>,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        #[serde(rename = "inputKind")]
        input_kind: InputFieldKind,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        disabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    ActionFooter {
        #[serde(rename = "blockId")]
        block_id: String,
        primary: FooterButton,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secondary: Option<FooterButton>,
    },
    // --- 5 New General Blocks (Phase 2 main-window lazy chunk only) ---
    Chart {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(rename = "chartKind")]
        chart_kind: ChartKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(rename = "xLabels")]
        x_labels: Vec<String>,
        series: Vec<ChartSeries>,
    },
    Wizard {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(rename = "stepIndex")]
        step_index: usize,
        steps: Vec<WizardStep>,
        #[serde(default, rename = "qrPayload", skip_serializing_if = "Option::is_none")]
        qr_payload: Option<String>,
        #[serde(rename = "canBack")]
        can_back: bool,
        #[serde(rename = "canNext")]
        can_next: bool,
        #[serde(default, rename = "nextLabel", skip_serializing_if = "Option::is_none")]
        next_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Checklist {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        searchable: bool,
        items: Vec<ChecklistItem>,
        #[serde(default, rename = "submitLabel", skip_serializing_if = "Option::is_none")]
        submit_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    FilePicker {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        accept: Vec<String>,
        #[serde(rename = "maxBytes")]
        max_bytes: u64,
        #[serde(default, rename = "selectedName", skip_serializing_if = "Option::is_none")]
        selected_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Banner {
        #[serde(rename = "blockId")]
        block_id: String,
        tone: BannerTone,
        title: String,
        message: String,
        #[serde(default, rename = "actionLabel", skip_serializing_if = "Option::is_none")]
        action_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Progress {
        #[serde(rename = "blockId")]
        block_id: String,
        title: String,
        value: Option<f64>,
        max: f64,
        indeterminate: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

// ============================================================================
// Service Seam (ADR-07) & CausalContext Anti-Loop (Section 5.2)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceHandleState {
    Available,
    Suspended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceNamespaceKind {
    PluginPrivate,
    Standard,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CausalContext {
    pub trace_id: String,
    pub origin_plugin_id: String,
    pub hop: u8,
    pub visited: Vec<String>,
}

impl CausalContext {
    pub fn root(trace_id: impl Into<String>, origin_plugin_id: impl Into<String>) -> Self {
        let origin = origin_plugin_id.into();
        Self {
            trace_id: trace_id.into(),
            visited: vec![origin.clone()],
            origin_plugin_id: origin,
            hop: 0,
        }
    }

    pub fn advance(&self, next_node: &str) -> Result<Self, PluginV3ErrorCode> {
        if self.hop >= MAX_CAUSAL_HOPS || self.visited.iter().any(|n| n == next_node) {
            return Err(PluginV3ErrorCode::CausalLoopDetected);
        }
        let mut visited = self.visited.clone();
        visited.push(next_node.to_owned());
        Ok(Self {
            trace_id: self.trace_id.clone(),
            origin_plugin_id: self.origin_plugin_id.clone(),
            hop: self.hop + 1,
            visited,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceCallMeta {
    pub caller_plugin_id: String,
    pub causal: CausalContext,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceProvideParams {
    pub name: String,
    pub version: String,
    pub methods: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceUseParams {
    pub name: String,
    pub version_req: String,
}

/// Enforces ADR-07 anti-squatting namespace rules:
/// - `standard.<suffix>`: reserved globally-unique standard service namespace.
/// - `<pluginId>.<suffix>`: plugin-private service namespace (must match caller `plugin_id`).
pub fn validate_service_name(
    plugin_id: &str,
    service_name: &str,
) -> Result<ServiceNamespaceKind, PluginV3ErrorCode> {
    let valid_suffix = |suffix: &str| {
        !suffix.is_empty()
            && suffix.len() <= 64
            && !suffix.starts_with('.')
            && !suffix.ends_with('.')
            && !suffix.contains("..")
            && suffix
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
    };
    if let Some(suffix) = service_name.strip_prefix("standard.") {
        return if valid_suffix(suffix) {
            Ok(ServiceNamespaceKind::Standard)
        } else {
            Err(PluginV3ErrorCode::InvalidServiceNamespace)
        };
    }
    let expected_prefix = format!("{plugin_id}.");
    if let Some(suffix) = service_name.strip_prefix(&expected_prefix) {
        return if valid_suffix(suffix) {
            Ok(ServiceNamespaceKind::PluginPrivate)
        } else {
            Err(PluginV3ErrorCode::InvalidServiceNamespace)
        };
    }
    Err(PluginV3ErrorCode::InvalidServiceNamespace)
}

pub fn check_service_call_stack(
    call_stack: &[String],
    target_plugin_id: &str,
) -> Result<(), PluginV3ErrorCode> {
    if call_stack.len() >= MAX_SERVICE_CALL_DEPTH
        || call_stack.iter().any(|p| p == target_plugin_id)
    {
        return Err(PluginV3ErrorCode::ServiceCycleDetected);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn binary_frame_roundtrip_and_bounds() {
        let payload = BinaryStreamPayload {
            channel_id: 7,
            seq: 42,
            data: vec![1, 2, 3, 4],
        }
        .encode();
        let encoded = encode_frame(FrameType::BinaryStream, 0x0001, &payload).unwrap();
        assert_eq!(encoded[0], BINARY_FRAME_MAGIC);
        assert_eq!(encoded[1], 0x02);
        let (header, body) = decode_frame(&encoded).unwrap();
        assert_eq!(header.frame_type, FrameType::BinaryStream);
        assert_eq!(header.flags, 1);
        assert_eq!(header.payload_len as usize, payload.len());
        let decoded = BinaryStreamPayload::decode(body).unwrap();
        assert_eq!(decoded.channel_id, 7);
        assert_eq!(decoded.seq, 42);
        assert_eq!(decoded.data, vec![1, 2, 3, 4]);

        // Control frame over 1 MiB must fail.
        let oversized = vec![0u8; MAX_CONTROL_FRAME_BYTES + 1];
        assert!(matches!(
            encode_frame(FrameType::ControlJson, 0, &oversized),
            Err(FrameError::PayloadTooLarge { .. })
        ));
    }

    #[test]
    fn card_subtitle_formats_decimals_enum_labels_zero_and_missing() {
        let mut schemas = BTreeMap::new();
        schemas.insert(
            "mode".into(),
            DevicePropertySchema {
                label: "模式".into(),
                value_type: PropertyValueType::Enum,
                unit: None,
                min: None,
                max: None,
                step: None,
                enum_values: Some(vec![
                    EnumOption {
                        value: json!("silent"),
                        label: "静音".into(),
                    },
                    EnumOption {
                        value: json!("overclock"),
                        label: "超频".into(),
                    },
                ]),
                readable: true,
                writable: true,
                risk_tier: None,
            },
        );
        schemas.insert(
            "temp".into(),
            DevicePropertySchema {
                label: "温度".into(),
                value_type: PropertyValueType::Number,
                unit: Some("°C".into()),
                min: Some(0.0),
                max: Some(100.0),
                step: Some(0.1),
                enum_values: None,
                readable: true,
                writable: false,
                risk_tier: None,
            },
        );
        schemas.insert(
            "rpm".into(),
            DevicePropertySchema {
                label: "转速".into(),
                value_type: PropertyValueType::Integer,
                unit: Some("rpm".into()),
                min: Some(0.0),
                max: Some(5000.0),
                step: Some(100.0),
                enum_values: None,
                readable: true,
                writable: false,
                risk_tier: None,
            },
        );

        let parts = vec![
            CardTextPart::Prop {
                prop: "mode".into(),
                prefix: None,
                suffix: None,
                fallback: None,
                decimals: None,
            },
            CardTextPart::Prop {
                prop: "temp".into(),
                prefix: None,
                suffix: Some("°C".into()),
                fallback: None,
                decimals: Some(1),
            },
            CardTextPart::Prop {
                prop: "rpm".into(),
                prefix: None,
                suffix: Some(" rpm".into()),
                fallback: None,
                decimals: None,
            },
            CardTextPart::Prop {
                prop: "missing_metric".into(),
                prefix: None,
                suffix: Some("%".into()),
                fallback: None,
                decimals: None,
            },
        ];

        let mut props = BTreeMap::new();
        props.insert("mode".into(), json!("overclock"));
        props.insert("temp".into(), json!(36.26));
        props.insert("rpm".into(), json!(0)); // zero must stay distinct from missing!

        let subtitle = derive_card_subtitle(&parts, &props, &schemas);
        assert_eq!(subtitle, "超频 | 36.3°C | 0 rpm | —");
        assert_eq!(
            format_card_property_value(Some(&json!(true)), None, None, None),
            "开"
        );
        assert_eq!(
            format_card_property_value(Some(&json!(false)), None, None, None),
            "关"
        );
    }

    #[test]
    fn service_namespace_and_causal_loops_are_enforced() {
        assert_eq!(
            validate_service_name("openrgb", "openrgb.lighting"),
            Ok(ServiceNamespaceKind::PluginPrivate)
        );
        assert_eq!(
            validate_service_name("openrgb", "standard.lighting"),
            Ok(ServiceNamespaceKind::Standard)
        );
        assert_eq!(
            validate_service_name("openrgb", "flydigi.thermal"),
            Err(PluginV3ErrorCode::InvalidServiceNamespace)
        );
        assert_eq!(
            validate_service_name("openrgb", "standard."),
            Err(PluginV3ErrorCode::InvalidServiceNamespace)
        );

        let c0 = CausalContext::root("trace-1", "plugin-a");
        let c1 = c0.advance("plugin-b").unwrap();
        assert_eq!(c1.advance("plugin-a"), Err(PluginV3ErrorCode::CausalLoopDetected));
        let c2 = c1.advance("plugin-c").unwrap();
        let c3 = c2.advance("plugin-d").unwrap();
        assert_eq!(c3.hop, MAX_CAUSAL_HOPS);
        assert_eq!(c3.advance("plugin-e"), Err(PluginV3ErrorCode::CausalLoopDetected));

        assert_eq!(
            check_service_call_stack(&["a".into(), "b".into()], "a"),
            Err(PluginV3ErrorCode::ServiceCycleDetected)
        );
        assert_eq!(
            check_service_call_stack(&["a".into(), "b".into(), "c".into(), "d".into()], "e"),
            Err(PluginV3ErrorCode::ServiceCycleDetected)
        );
    }

    #[test]
    fn shm_ring_descriptor_enforces_local_plugin_namespace_and_bounds() {
        let valid = ShmRingDescriptor {
            plugin_id: "mijia.sidecar-rgb-screen".into(),
            ring_id: "framebuf".into(),
            mapping_name: r"Local\MijiaPluginShm.mijia.sidecar-rgb-screen.framebuf".into(),
            capacity_bytes: 1024 * 1024,
            slot_bytes: 64 * 1024,
        };
        assert!(valid.validate("mijia.sidecar-rgb-screen").is_ok());

        // Cross-plugin impersonation rejected.
        assert_eq!(
            valid.validate("other.plugin"),
            Err(PluginV3ErrorCode::PermissionDenied)
        );
        // Global\ escape rejected.
        let global = ShmRingDescriptor {
            mapping_name: r"Global\MijiaPluginShm.mijia.sidecar-rgb-screen.framebuf".into(),
            ..valid.clone()
        };
        assert_eq!(
            global.validate("mijia.sidecar-rgb-screen"),
            Err(PluginV3ErrorCode::PermissionDenied)
        );
        // Oversized capacity (> 16 MiB) and non-divisible slot_bytes rejected.
        let oversized = ShmRingDescriptor {
            capacity_bytes: MAX_SHM_RING_CAPACITY_BYTES + 1024,
            ..valid.clone()
        };
        assert_eq!(
            oversized.validate("mijia.sidecar-rgb-screen"),
            Err(PluginV3ErrorCode::InvalidParams)
        );
        let misaligned = ShmRingDescriptor {
            capacity_bytes: 1000,
            slot_bytes: 300,
            ..valid
        };
        assert_eq!(
            misaligned.validate("mijia.sidecar-rgb-screen"),
            Err(PluginV3ErrorCode::InvalidParams)
        );
    }
}
