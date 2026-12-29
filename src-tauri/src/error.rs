use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CameraStage {
    Spec,
    Power,
    Wake,
    HomeInventory,
    SharedInventory,
    Negotiation,
    LegacyCredentials,
    Transport,
    MediaPacket,
    CloudStart,
    CloudReceipt,
    CloudPlaylist,
    CloudSegment,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CameraNetworkPath {
    MissingHost,
    CrossSubnet,
    OnLink,
    Ambiguous,
    NoOnLink,
    Unknown,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CameraTransportPhase {
    Route,
    Discovery,
    Directory,
    Rendezvous,
    Punch,
    RelayRequest,
    RelaySession,
    Handshake,
    Authentication,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CameraNetworkHealth {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arp_reachable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firewall_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firewall_block_rule: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outbound_default_blocked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbound_default_blocked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbound_allow_rule: Option<bool>,
}

/// Only the last unsuccessful TUTK discovery stage. Never include peer
/// addresses, OS error text, device identifiers or response bytes.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CameraRemoteProbe {
    pub sent: u16,
    pub send_errors: u16,
    pub receive_errors: u16,
    pub other_sources: u16,
    pub changed_ports: u16,
    pub prefix_replies: u16,
    pub matching_replies: u16,
    pub elapsed_ms: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub io_error: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_error: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CameraTutkRemote {
    Eligible,
    Region,
    Firmware,
    PeerFormat,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CameraNetworkEvidence {
    pub transport: &'static str,
    pub route: &'static str,
    pub phase: CameraTransportPhase,
    pub path: CameraNetworkPath,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_subnet: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidates_count: Option<u8>,
    pub target_replies: u16,
    pub unrecognized_replies: u16,
    // Length buckets: <16, 16..64, 65..255, 256..1500, >1500.
    pub unrecognized_lengths: [u16; 5],
    pub unidentified_headers: u16,
    pub tutk_headers: u16,
    pub udp_port_unreachable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_probe: Option<CameraRemoteProbe>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory_source: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory_count: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direct_phase: Option<CameraTransportPhase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_status: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_eligibility: Option<CameraTutkRemote>,
    #[serde(flatten)]
    pub health: CameraNetworkHealth,
    #[serde(skip)]
    pub observed_version: Option<u8>,
}

impl CameraNetworkEvidence {
    pub fn tutk() -> Self {
        Self {
            transport: "udp",
            route: "lan",
            phase: CameraTransportPhase::Route,
            path: CameraNetworkPath::Unknown,
            same_subnet: None,
            candidates_count: None,
            target_replies: 0,
            unrecognized_replies: 0,
            unrecognized_lengths: [0; 5],
            unidentified_headers: 0,
            tutk_headers: 0,
            udp_port_unreachable: false,
            remote_probe: None,
            directory_source: None,
            directory_count: None,
            direct_phase: None,
            relay_status: None,
            remote_eligibility: None,
            health: CameraNetworkHealth::default(),
            observed_version: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CameraLegacyMode {
    Signed,
    Password,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CameraDiagnostic {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery_wake: Option<&'static str>,
    pub stage: CameraStage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_vendor: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub business_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol_id: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tutk_version: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legacy_mode: Option<CameraLegacyMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network: Option<Box<CameraNetworkEvidence>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub kind: String,
    pub message: String,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) retry_after_seconds: Option<u64>,
    #[serde(skip)]
    pub(crate) cloud_business_code: Option<i64>,
    #[serde(skip)]
    pub(crate) device_business_code: Option<i64>,
    // A single failure can travel through a coalesced panel read and several
    // nested confirmation scopes. Only the originating scope reports it.
    #[cfg(feature = "desktop")]
    #[serde(skip)]
    pub(crate) feedback_handled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) camera_diagnostic: Option<CameraDiagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) camera_prior_diagnostic: Option<CameraDiagnostic>,
}

pub type Result<T> = std::result::Result<T, AppError>;

impl AppError {
    pub fn new(kind: &str, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            kind: kind.into(),
            message: message.into(),
            retryable,
            retry_after_seconds: None,
            cloud_business_code: None,
            device_business_code: None,
            #[cfg(feature = "desktop")]
            feedback_handled: false,
            camera_diagnostic: None,
            camera_prior_diagnostic: None,
        }
    }
    pub fn invalid(message: &str) -> Self {
        Self::new("invalidInput", message, false)
    }
    pub fn protocol() -> Self {
        Self::new(
            "protocol",
            "小米服务返回的数据格式无法识别，请稍后重试。",
            true,
        )
    }
    pub fn auth() -> Self {
        Self::new("authExpired", "登录已失效，请重新扫码登录。", false)
    }
    pub(crate) fn cloud_rejected(code: i64) -> Self {
        let mut error = Self::new("cloud", format!("小米云请求失败（代码 {code}）。"), false);
        error.cloud_business_code = Some(code);
        error
    }
    pub fn stale() -> Self {
        Self::new(
            "staleContext",
            "家庭或账号已经切换，请重新打开设备。",
            false,
        )
    }
    pub fn network(error: reqwest::Error) -> Self {
        // reqwest errors may contain URLs with login tokens. Never forward Display/Debug.
        Self::new(
            "network",
            if error.is_timeout() {
                "请求超时，请检查网络后重试。"
            } else {
                "无法连接小米服务，请检查网络后重试。"
            },
            true,
        )
    }
    pub fn device(code: i64) -> Self {
        let (kind, message) = match code {
            -704042011 => ("offline", "设备离线或暂时无法连接。"),
            -704010000 => ("permissionDenied", "此账号没有该操作的权限。"),
            -704030003 => ("unsupported", "设备不存在此属性。"),
            -704030013 => ("unsupported", "设备属性不可读取。"),
            -704220043 => ("invalidValue", "设备拒绝此属性值。"),
            _ => ("deviceError", "设备返回异常状态，请核实实际效果。"),
        };
        let mut error = Self::new(kind, format!("{message}（设备代码 {code}）"), false);
        error.device_business_code = Some(code);
        error
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for AppError {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn network_error_does_not_forward_sensitive_request_url() {
        let error = reqwest::Client::new()
            .get("invalid-url?serviceToken=synthetic-test-secret")
            .build()
            .unwrap_err();
        let view = AppError::network(error);
        let serialized = serde_json::to_string(&view).unwrap();
        assert_eq!(view.kind, "network");
        assert!(view.retryable);
        assert!(!serialized.contains("synthetic-test-secret"));
        assert!(!serialized.contains("serviceToken"));
    }
    #[test]
    fn unknown_device_errors_preserve_code_without_guessing_meaning() {
        let error = AppError::device(-704083036);
        assert_eq!(error.kind, "deviceError");
        assert!(error.message.contains("-704083036"));
    }
}
