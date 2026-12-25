use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Directory endpoints encode an empty list as an array, null, or an omitted field.
pub(crate) fn optional_list<'a>(object: &'a Value, field: &str) -> crate::error::Result<&'a [Value]> {
    use crate::error::AppError;
    match object.as_object().ok_or_else(AppError::protocol)?.get(field) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(rows)) => Ok(rows),
        _ => Err(AppError::protocol()),
    }
}

pub(crate) fn optional_page<'a>(object: &'a Value, field: &str, limit: usize) -> crate::error::Result<(&'a [Value], bool)> {
    use crate::error::AppError;
    let rows = optional_list(object, field)?;
    let more = match object.get("has_more") {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        _ => return Err(AppError::protocol()),
    };
    if rows.len() > limit || more && rows.is_empty() {
        return Err(AppError::protocol());
    }
    Ok((rows, more))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub logged_in: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    pub region: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProfile {
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
    pub fetched_at: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrView {
    pub attempt_id: String,
    pub qr_data_url: String,
    pub expires_at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PollView {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionView>,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Room {
    pub id: String,
    pub name: String,
}

// Keep the retired home route for already pinned desktop cards.
pub const SHARED_DEVICES_HOME_ID: &str = "@shared";
pub const SHARED_DEVICES_ROOM_ID: &str = "@shared-devices";
pub const SHARED_DEVICES_ROOM_NAME: &str = "共享设备";

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Home {
    pub id: String,
    pub name: String,
    pub owner_id: String,
    pub rooms: Vec<Room>,
    pub shared: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub virtual_shared: bool,
    /// Missing means that the directory did not provide complete membership.
    #[serde(skip)]
    pub dids: Option<Vec<String>>,
    #[serde(skip)]
    pub room_devices: std::collections::HashMap<String, String>,
}

impl Home {
    pub(crate) fn shared_devices() -> Self {
        Self {
            id: SHARED_DEVICES_HOME_ID.into(),
            name: "共享设备".into(),
            owner_id: String::new(),
            rooms: vec![],
            shared: true,
            virtual_shared: true,
            dids: None,
            room_devices: Default::default(),
        }
    }

    pub fn is_shared_devices(&self) -> bool {
        self.virtual_shared && self.id == SHARED_DEVICES_HOME_ID
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub did: String,
    pub name: String,
    pub model: String,
    pub online: bool,
    /// History scope from authenticated inventory. Never used as a home ID.
    #[serde(skip)]
    pub(crate) owner_id: Option<String>,
    /// APK Device.partnerId from authenticated inventory, never exposed to IPC.
    #[serde(skip)]
    pub partner_id: Option<String>,
    /// Authenticated inventory metadata for firmware-specific configuration.
    #[serde(skip)]
    pub firmware_version: Option<String>,
    /// Resolved only for camera profiles with a firmware gate.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub camera_profile_eligible: Option<bool>,
    /// Android SDK10923 Device.lastVersion: fw_version plus mcu_version,
    /// falling back to the native version. Kept inside the business layer.
    #[serde(skip)]
    pub plugin_version: Option<String>,
    /// Main-page flags and split/group postprocessing; routing records remain.
    #[serde(default)]
    pub hidden_on_home: bool,
    /// Valid split channel hidden only by the cloud's combined-view bit 16.
    /// Local single-key display may reveal it; other hide/group flags still win.
    #[serde(default)]
    pub split_display_available: bool,
    /// Authenticated sharing permissions; used to suppress write shortcuts.
    #[serde(default)]
    pub shared_read_only: bool,
    pub room_id: String,
    pub room_name: String,
    pub icon: Option<String>,
    /// Device-specific Mi Home cover, before the model's default product image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_icon: Option<String>,
    /// Canonical product image, distinct from a device's customized card logo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_icon: Option<String>,
    pub spec_type: Option<String>,
    pub unsupported_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_group_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_service_id: Option<u32>,
    /// Exact authenticated group membership; never inferred from rooms/names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_members: Option<Vec<String>>,
    /// Private routing metadata from the authenticated device list. The logical
    /// device remains the IPC identity; clients cannot supply a physical route.
    #[serde(skip)]
    pub split_route: Option<SplitRoute>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitRoute {
    pub parent_did: String,
    pub service_iid: u32,
}

impl Device {
    pub(crate) fn is_individually_shared(&self) -> bool {
        self.room_id == SHARED_DEVICES_ROOM_ID
    }

    pub(crate) fn history_owner<'a>(&'a self, home_owner: Option<&'a str>) -> Option<&'a str> {
        self.owner_id.as_deref().filter(|owner| !owner.is_empty())
            .or_else(|| home_owner.filter(|owner| !owner.is_empty()))
    }

    pub fn control_did(&self) -> &str {
        self.split_route
            .as_ref()
            .map(|route| route.parent_did.as_str())
            .unwrap_or(&self.did)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeSnapshot {
    pub home_id: String,
    pub generation: u64,
    pub devices: Vec<Device>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<HomeOrder>,
    pub order_notice: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud_pause: Option<crate::error::AppError>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeOrder {
    pub room_ids: Vec<String>,
    pub room_devices: std::collections::HashMap<String, Vec<String>>,
    pub front_devices: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ValueLabel {
    pub value: Value,
    pub description: String,
    #[serde(default, rename = "localizedDescription", skip_serializing_if = "Option::is_none")]
    pub localized_description: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReportedValue {
    pub value: Value,
    pub updated_at: Option<u64>,
    pub retrieved_at: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPoint {
    pub time: u64,
    pub low: f64,
    pub high: f64,
    /// Gateway samples belong to the following local hour boundary in the APK.
    pub gateway: bool,
    pub source: String,
    pub bucket_time: u64,
    pub state: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HistoryMetric {
    Temperature,
    Humidity,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryChannel {
    pub name: String,
    pub unit: String,
    pub points: Vec<HistoryPoint>,
    pub error: Option<String>,
    pub complete: bool,
    pub sources: Vec<String>,
    pub completeness: String,
    pub retryable: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SensorHistory {
    pub did: String,
    pub model: String,
    pub fetched_at: u64,
    pub start: u64,
    pub end: u64,
    pub channels: Vec<HistoryChannel>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum EnergyPeriod {
    Week,
    Month,
    Year,
    #[serde(rename = "currentMonth")]
    CurrentMonth,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnergySelection {
    pub period: EnergyPeriod,
    pub date: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergyPoint {
    pub time: u64,
    pub value: f64,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergySummary {
    pub today: Option<f64>,
    pub yesterday: Option<f64>,
    pub month: Option<f64>,
    pub switches: Option<u32>,
    pub switches_more: bool,
    pub complete: bool,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergyReport {
    pub did: String,
    pub model: String,
    pub fetched_at: u64,
    pub selection: EnergySelection,
    pub start: u64,
    pub end: u64,
    pub points: Vec<EnergyPoint>,
    pub summary: EnergySummary,
    pub complete: bool,
    pub error: Option<crate::error::AppError>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Property {
    pub siid: u32,
    pub piid: u32,
    pub name: String,
    pub description: String,
    pub format: String,
    pub access: Vec<String>,
    pub unit: Option<String>,
    pub value: Option<Value>,
    pub code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reported: Option<ReportedValue>,
    pub value_list: Option<Vec<ValueLabel>>,
    pub value_range: Option<Vec<f64>>,
    pub unsupported_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub siid: u32,
    pub aiid: u32,
    pub name: String,
    pub description: String,
    #[serde(rename = "in")]
    pub inputs: Vec<u32>,
    pub out: Vec<u32>,
    pub unsupported_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub siid: u32,
    pub name: String,
    pub description: String,
    pub properties: Vec<Property>,
    pub actions: Vec<Action>,
    #[serde(default)]
    pub events: Vec<DeviceEvent>,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceEvent {
    pub siid: u32,
    pub eiid: u32,
    pub name: String,
    pub description: String,
    pub arguments: Vec<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DevicePanel {
    pub did: String,
    pub model: String,
    #[serde(default)]
    pub spec_type: Option<String>,
    pub services: Vec<Service>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<crate::capabilities::DeviceCapabilities>,
    pub unsupported_reason: Option<String>,
    #[serde(skip)]
    pub route_did: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub washer_runtime: Option<crate::washer_runtime::RuntimeSnapshot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub washer_drums: Vec<crate::washer_runtime::RuntimeSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purifier: Option<crate::purifier::Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispenser: Option<crate::dispenser_config::Snapshot>,
}

impl DevicePanel {
    pub fn control_did(&self) -> &str {
        self.route_did.as_deref().unwrap_or(&self.did)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmation_policy: Option<ConfirmationPolicy>,
    pub verified: bool,
    pub message: String,
    pub panel: DevicePanel,
}

pub fn id(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.as_u64().map(|v| v.to_string()).unwrap_or_default())
}

pub fn epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelPreview {
    pub panel: DevicePanel,
    pub cached_at: Option<u64>,
    pub has_cached_state: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfirmationPolicy {
    SubmitOnly,
}
