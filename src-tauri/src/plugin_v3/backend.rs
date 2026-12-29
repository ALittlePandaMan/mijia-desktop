//! Unified async capability backend for Plugin API v3 (`ctx.ble`, `ctx.telemetry`, `ctx.storage`).
//!
//! Shared cleanly between:
//! - Desktop host (`NativePluginBackend` delegating to WinRT BLE GATT + shared telemetry + scoped KV/keyring)
//! - Offline tests & `mijia-plugin-cli test` (`MockPluginBackend`, zero real hardware touches!)
use super::{
    assets::is_reparse_or_symlink,
    hardware_l2::{
        HardwareGpuInfo, HardwareLeaseReceipt, HardwareServiceStatus, HardwareWriteOutcome,
        L2HardwareManager,
    },
    manifest::{HostPlatform, PackageKind, TargetPlatform},
    scope::{MAX_FILE_HANDLES_PER_PLUGIN, MAX_FILE_READ_CHUNK_BYTES},
    service_seam::ServiceSeamRegistry,
    transports::{
        BlePeripheralInfo, DisplayBrightnessInfo, DisplayInputSourceInfo, DisplayMonitorInfo,
        DisplayRefreshSnapshot, TelemetryReading,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    future::Future,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

pub const MAX_SCOPED_FILE_BYTES: u64 = 64 * 1024 * 1024; // 64 MiB hard ceiling

/// Opaque metadata returned to main UI and plugin JS after host-mediated file selection.
/// Never exposes the underlying filesystem path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopedFileHandleMeta {
    pub handle_id: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
}

struct OpenedScopedFile {
    owner_plugin_id: String,
    file: fs::File,
    size: u64,
}

/// Host-owned scoped file handle table shared by `NativePluginBackend` and `MockPluginBackend`.
#[derive(Default)]
pub struct ScopedFileStore {
    handles: Mutex<HashMap<String, OpenedScopedFile>>,
}

fn normalize_accept_ext(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "*" || trimmed == "*.*" {
        return None;
    }
    let stripped = trimmed.trim_start_matches('*').trim_start_matches('.');
    if stripped.is_empty() || !stripped.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return None;
    }
    Some(stripped.to_owned())
}

fn infer_mime_from_ext(ext: &str) -> &'static str {
    match ext {
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "txt" | "log" | "csv" => "text/plain",
        "bin" | "fw" | "hex" | "dfu" => "application/octet-stream",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

impl ScopedFileStore {
    pub fn open_scoped(
        &self,
        plugin_id: &str,
        path: &Path,
        accept: &[String],
        max_bytes: u64,
    ) -> Result<ScopedFileHandleMeta, BackendError> {
        let meta = fs::symlink_metadata(path)
            .map_err(|_| BackendError::new("INVALID_PARAMS", "无法读取所选文件元数据。"))?;
        if is_reparse_or_symlink(&meta) {
            return Err(BackendError::new(
                "PERMISSION_DENIED",
                "禁止选择符号链接或重解析点文件。",
            ));
        }
        if !meta.is_file() {
            return Err(BackendError::new("INVALID_PARAMS", "仅允许选择普通文件。"));
        }
        let size = meta.len();
        let limit = if max_bytes > 0 {
            max_bytes.min(MAX_SCOPED_FILE_BYTES)
        } else {
            MAX_SCOPED_FILE_BYTES
        };
        if size > limit {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                format!("文件大小（{size} 字节）超出上限（{limit} 字节）。"),
            ));
        }

        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let allowed_exts: Vec<String> = accept
            .iter()
            .filter_map(|item| normalize_accept_ext(item))
            .collect();
        let wildcard = accept
            .iter()
            .any(|item| matches!(item.trim(), "*" | "*.*"));
        if !wildcard && !allowed_exts.is_empty() && !allowed_exts.iter().any(|a| a == &ext) {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                "所选文件格式不在允许的扩展名范围内。",
            ));
        }

        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .ok_or_else(|| BackendError::new("INVALID_PARAMS", "无效的文件名。"))?
            .to_owned();

        let file = fs::File::open(path)
            .map_err(|_| BackendError::new("IO_ERROR", "无法打开所选文件。"))?;

        let mut handles = self.handles.lock().unwrap();
        let owned_count = handles
            .values()
            .filter(|h| h.owner_plugin_id == plugin_id)
            .count();
        if owned_count >= MAX_FILE_HANDLES_PER_PLUGIN {
            return Err(BackendError::new(
                "TOO_MANY_INFLIGHT",
                "单插件同时打开的文件句柄数量已达上限（8）。",
            ));
        }

        let handle_id = format!("fh_{}", uuid::Uuid::new_v4().simple());
        handles.insert(
            handle_id.clone(),
            OpenedScopedFile {
                owner_plugin_id: plugin_id.to_owned(),
                file,
                size,
            },
        );
        Ok(ScopedFileHandleMeta {
            handle_id,
            name,
            size,
            mime: infer_mime_from_ext(&ext).to_owned(),
        })
    }

    pub fn read_chunk(
        &self,
        plugin_id: &str,
        handle_id: &str,
        offset: u64,
        length: usize,
    ) -> Result<Vec<u8>, BackendError> {
        if length > MAX_FILE_READ_CHUNK_BYTES {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                format!("单次分块读取长度超过上限（{MAX_FILE_READ_CHUNK_BYTES} 字节）。"),
            ));
        }
        let mut handles = self.handles.lock().unwrap();
        let entry = handles
            .get_mut(handle_id)
            .ok_or_else(|| BackendError::new("INVALID_PARAMS", "文件句柄不存在或已关闭。"))?;
        if entry.owner_plugin_id != plugin_id {
            return Err(BackendError::new(
                "PERMISSION_DENIED",
                "无权访问其他插件的文件句柄。",
            ));
        }
        if offset >= entry.size || length == 0 {
            return Ok(Vec::new());
        }
        let to_read = (entry.size - offset).min(length as u64) as usize;
        entry
            .file
            .seek(SeekFrom::Start(offset))
            .map_err(|_| BackendError::new("IO_ERROR", "文件偏移定位失败。"))?;
        let mut buf = vec![0u8; to_read];
        let mut read_total = 0usize;
        while read_total < to_read {
            let n = entry
                .file
                .read(&mut buf[read_total..])
                .map_err(|_| BackendError::new("IO_ERROR", "读取文件数据块失败。"))?;
            if n == 0 {
                break;
            }
            read_total += n;
        }
        buf.truncate(read_total);
        Ok(buf)
    }

    pub fn close(&self, plugin_id: &str, handle_id: &str) -> Result<(), BackendError> {
        let mut handles = self.handles.lock().unwrap();
        match handles.get(handle_id) {
            Some(entry) if entry.owner_plugin_id != plugin_id => Err(BackendError::new(
                "PERMISSION_DENIED",
                "无权关闭其他插件的文件句柄。",
            )),
            Some(_) => {
                handles.remove(handle_id);
                Ok(())
            }
            None => Ok(()),
        }
    }

    pub fn close_all_for_plugin(&self, plugin_id: &str) -> usize {
        let mut handles = self.handles.lock().unwrap();
        let before = handles.len();
        handles.retain(|_, entry| entry.owner_plugin_id != plugin_id);
        before.saturating_sub(handles.len())
    }

    pub fn active_count_for_plugin(&self, plugin_id: &str) -> usize {
        self.handles
            .lock()
            .unwrap()
            .values()
            .filter(|entry| entry.owner_plugin_id == plugin_id)
            .count()
    }
}

pub const FORBIDDEN_HID_OVER_GATT_UUID: &str = "00001812-0000-1000-8000-00805f9b34fb";
/// Standard BLE HID over GATT input/control characteristics (0x2A22, 0x2A32, 0x2A33, 0x2A4A..=0x2A4E)
/// blocked across both Mock and Native backends to prevent HID keylogging / input hijacking.
pub const FORBIDDEN_BLE_HID_CHARACTERISTICS: &[&str] = &[
    "00002a22-0000-1000-8000-00805f9b34fb", // Boot Keyboard Input Report
    "00002a32-0000-1000-8000-00805f9b34fb", // Boot Keyboard Output Report
    "00002a33-0000-1000-8000-00805f9b34fb", // Boot Mouse Input Report
    "00002a4a-0000-1000-8000-00805f9b34fb", // HID Information
    "00002a4b-0000-1000-8000-00805f9b34fb", // Report Map
    "00002a4c-0000-1000-8000-00805f9b34fb", // HID Control Point
    "00002a4d-0000-1000-8000-00805f9b34fb", // Report
    "00002a4e-0000-1000-8000-00805f9b34fb", // Protocol Mode
];
pub const MAX_PLUGIN_STORAGE_BYTES: usize = 1024 * 1024; // 1 MiB per plugin

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type BleNotifyCallback = Arc<dyn Fn(Vec<u8>) + Send + Sync + 'static>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendError {
    pub code: String,
    pub message: String,
}

impl BackendError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

pub fn normalize_uuid(uuid: &str) -> String {
    let trimmed = uuid.trim().to_ascii_lowercase();
    if trimmed.len() == 4 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return format!("0000{trimmed}-0000-1000-8000-00805f9b34fb");
    }
    trimmed
}

pub fn is_forbidden_ble_service(service_uuid: &str) -> bool {
    normalize_uuid(service_uuid) == FORBIDDEN_HID_OVER_GATT_UUID
}

pub fn is_forbidden_ble_characteristic(characteristic_uuid: &str) -> bool {
    let norm = normalize_uuid(characteristic_uuid);
    FORBIDDEN_BLE_HID_CHARACTERISTICS.contains(&norm.as_str())
}

pub fn check_ble_target_allowed(
    service_uuid: &str,
    characteristic_uuid: &str,
) -> Result<(), BackendError> {
    if is_forbidden_ble_service(service_uuid) {
        return Err(BackendError::new(
            "PERMISSION_DENIED",
            "禁止访问标准 HID over GATT (0x1812) 服务。",
        ));
    }
    if is_forbidden_ble_characteristic(characteristic_uuid) {
        return Err(BackendError::new(
            "PERMISSION_DENIED",
            "禁止访问标准 BLE HID 输入/控制特征值（0x2A22/0x2A32/0x2A33/0x2A4A–0x2A4E）。",
        ));
    }
    Ok(())
}

pub trait PluginBackend: Send + Sync + 'static {
    fn ble_scan(&self, plugin_id: &str, include_unpaired: bool) -> BoxFuture<'_, Result<Vec<BlePeripheralInfo>, BackendError>>;
    fn ble_connect(&self, plugin_id: &str, device_id: &str) -> BoxFuture<'_, Result<String, BackendError>>;
    fn ble_read(
        &self,
        plugin_id: &str,
        conn_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
    ) -> BoxFuture<'_, Result<Vec<u8>, BackendError>>;
    fn ble_write(
        &self,
        plugin_id: &str,
        conn_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
        data: Vec<u8>,
        without_response: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>>;
    fn ble_subscribe_notify(
        &self,
        plugin_id: &str,
        conn_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
        callback: BleNotifyCallback,
    ) -> BoxFuture<'_, Result<String, BackendError>>;
    fn ble_unsubscribe_notify(
        &self,
        plugin_id: &str,
        sub_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>>;
    fn ble_close(&self, plugin_id: &str, conn_id: &str) -> BoxFuture<'_, Result<(), BackendError>>;

    fn telemetry_read(
        &self,
        plugin_id: &str,
        metrics: Vec<String>,
    ) -> BoxFuture<'_, Result<BTreeMap<String, TelemetryReading>, BackendError>>;
    fn telemetry_host_info(
        &self,
        plugin_id: &str,
        key: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>>;

    fn storage_get(&self, plugin_id: &str, key: &str) -> BoxFuture<'_, Result<Option<Value>, BackendError>>;
    fn storage_set(&self, plugin_id: &str, key: &str, value: Value) -> BoxFuture<'_, Result<(), BackendError>>;
    fn storage_delete(&self, plugin_id: &str, key: &str) -> BoxFuture<'_, Result<(), BackendError>>;
    fn storage_get_secret(&self, plugin_id: &str, key: &str) -> BoxFuture<'_, Result<Option<String>, BackendError>>;
    fn storage_set_secret(&self, plugin_id: &str, key: &str, value: String) -> BoxFuture<'_, Result<(), BackendError>>;
    fn storage_delete_secret(&self, plugin_id: &str, key: &str) -> BoxFuture<'_, Result<(), BackendError>>;

    fn file_open_scoped(
        &self,
        plugin_id: &str,
        path: &Path,
        accept: &[String],
        max_bytes: u64,
    ) -> Result<ScopedFileHandleMeta, BackendError>;
    fn file_read_chunk(
        &self,
        plugin_id: &str,
        handle_id: &str,
        offset: u64,
        length: usize,
    ) -> BoxFuture<'_, Result<Vec<u8>, BackendError>>;
    fn file_close(&self, plugin_id: &str, handle_id: &str) -> BoxFuture<'_, Result<(), BackendError>>;
    fn file_close_all_for_plugin(&self, plugin_id: &str) -> BoxFuture<'_, ()>;

    // L1 Main-Process User-Mode Display Control (`hardware.display`, ADR-05)
    fn display_get_refresh_rates(
        &self,
        plugin_id: &str,
    ) -> BoxFuture<'_, Result<DisplayRefreshSnapshot, BackendError>>;
    fn display_set_refresh_rate(
        &self,
        plugin_id: &str,
        hz: u32,
    ) -> BoxFuture<'_, Result<(), BackendError>>;
    fn display_list_monitors(
        &self,
        plugin_id: &str,
    ) -> BoxFuture<'_, Result<Vec<DisplayMonitorInfo>, BackendError>>;
    fn display_get_brightness(
        &self,
        plugin_id: &str,
        monitor_id: &str,
    ) -> BoxFuture<'_, Result<DisplayBrightnessInfo, BackendError>>;
    fn display_set_brightness(
        &self,
        plugin_id: &str,
        monitor_id: &str,
        value: u32,
    ) -> BoxFuture<'_, Result<(), BackendError>>;
    fn display_get_input_source(
        &self,
        plugin_id: &str,
        monitor_id: &str,
    ) -> BoxFuture<'_, Result<DisplayInputSourceInfo, BackendError>>;
    fn display_set_input_source(
        &self,
        plugin_id: &str,
        monitor_id: &str,
        code: u32,
    ) -> BoxFuture<'_, Result<(), BackendError>>;

    // L2 Broker-Controlled Hardware (`hardware.gpu`, `hardware.fans`, `hardware.wmi`)
    fn hardware_status(
        &self,
        plugin_id: &str,
    ) -> BoxFuture<'_, Result<HardwareServiceStatus, BackendError>>;
    fn hardware_list_gpus(
        &self,
        plugin_id: &str,
    ) -> BoxFuture<'_, Result<Vec<HardwareGpuInfo>, BackendError>>;
    fn hardware_acquire_lease(
        &self,
        plugin_id: &str,
        bus: &str,
        physical_id: &str,
    ) -> BoxFuture<'_, Result<HardwareLeaseReceipt, BackendError>>;
    fn hardware_heartbeat_lease(
        &self,
        plugin_id: &str,
        lease_id: &str,
    ) -> BoxFuture<'_, Result<u64, BackendError>>;
    fn hardware_release_lease(
        &self,
        plugin_id: &str,
        lease_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>>;
    fn hardware_set_gpu_power(
        &self,
        plugin_id: &str,
        lease_id: &str,
        watts: i32,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>>;
    fn hardware_set_gpu_temp_limit(
        &self,
        plugin_id: &str,
        lease_id: &str,
        celsius: i32,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>>;
    fn hardware_set_gpu_fan(
        &self,
        plugin_id: &str,
        lease_id: &str,
        fan: u8,
        mode: &str,
        percent: Option<i32>,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>>;
    fn hardware_set_motherboard_pwm(
        &self,
        plugin_id: &str,
        lease_id: &str,
        chip_id: &str,
        channel: u8,
        percent: i32,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>>;
    fn hardware_wmi_write(
        &self,
        plugin_id: &str,
        lease_id: &str,
        namespace: &str,
        channel: &str,
        value: Value,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>>;
    fn hardware_release_all_for_plugin(&self, plugin_id: &str) -> BoxFuture<'_, ()>;

    /// Host-wide Cross-Plugin Service Seam registry (`ctx.services`, ADR-07).
    fn service_seam(&self) -> &Arc<ServiceSeamRegistry>;

    /// Gracefully shuts down persistent backend resources (e.g. L2 hardware broker session).
    fn shutdown(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

// ============================================================================
// Scoped Disk KV Store (for desktop host; isolated under plugins-v3/data/<id>/)
// ============================================================================

pub struct ScopedKvStore {
    root: PathBuf,
    lock: Mutex<()>,
}

impl ScopedKvStore {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            lock: Mutex::new(()),
        }
    }

    fn kv_path(&self, plugin_id: &str) -> PathBuf {
        self.root.join("data").join(plugin_id).join("kv.json")
    }

    fn read_map(&self, plugin_id: &str) -> Result<BTreeMap<String, Value>, BackendError> {
        let path = self.kv_path(plugin_id);
        match fs::read(&path) {
            Ok(bytes) => {
                if bytes.len() > MAX_PLUGIN_STORAGE_BYTES {
                    return Err(BackendError::new("STORAGE_QUOTA", "插件存储文件超过上限。"));
                }
                serde_json::from_slice(&bytes)
                    .map_err(|_| BackendError::new("STORAGE_ERROR", "插件存储数据损坏。"))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(_) => Err(BackendError::new("STORAGE_ERROR", "无法读取插件存储。")),
        }
    }

    fn write_map(&self, plugin_id: &str, map: &BTreeMap<String, Value>) -> Result<(), BackendError> {
        let bytes = serde_json::to_vec_pretty(map)
            .map_err(|_| BackendError::new("STORAGE_ERROR", "无法序列化插件存储。"))?;
        if bytes.len() > MAX_PLUGIN_STORAGE_BYTES {
            return Err(BackendError::new("STORAGE_QUOTA", "插件存储超过 1 MiB 配额。"));
        }
        let path = self.kv_path(plugin_id);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|_| BackendError::new("STORAGE_ERROR", "无法创建插件数据目录。"))?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, &bytes)
            .map_err(|_| BackendError::new("STORAGE_ERROR", "无法写入插件存储。"))?;
        fs::rename(&tmp, &path)
            .map_err(|_| BackendError::new("STORAGE_ERROR", "无法提交插件存储。"))
    }

    pub fn get(&self, plugin_id: &str, key: &str) -> Result<Option<Value>, BackendError> {
        validate_storage_key(key)?;
        let _g = self.lock.lock().unwrap();
        Ok(self.read_map(plugin_id)?.remove(key))
    }

    pub fn set(&self, plugin_id: &str, key: &str, value: Value) -> Result<(), BackendError> {
        validate_storage_key(key)?;
        let _g = self.lock.lock().unwrap();
        let mut map = self.read_map(plugin_id)?;
        map.insert(key.to_owned(), value);
        self.write_map(plugin_id, &map)
    }

    pub fn delete(&self, plugin_id: &str, key: &str) -> Result<(), BackendError> {
        validate_storage_key(key)?;
        let _g = self.lock.lock().unwrap();
        let mut map = self.read_map(plugin_id)?;
        if map.remove(key).is_some() {
            self.write_map(plugin_id, &map)?;
        }
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

pub fn validate_storage_key(key: &str) -> Result<(), BackendError> {
    if key.is_empty()
        || key.len() > 128
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'))
    {
        return Err(BackendError::new("INVALID_PARAMS", "存储键名无效。"));
    }
    Ok(())
}

// ============================================================================
// Offline Mock Backend (used by Rust unit tests AND `mijia-plugin-cli test`)
// ============================================================================

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockBleWriteRule {
    pub service_uuid: String,
    pub characteristic_uuid: String,
    /// Optional hex prefix match on written payload (e.g., `"5aa509"`).
    #[serde(default)]
    pub match_prefix_hex: Option<String>,
    /// Notify frames emitted asynchronously when this write matches.
    #[serde(default)]
    pub emit_notifications: Vec<MockBleNotification>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockBleNotification {
    pub service_uuid: String,
    pub characteristic_uuid: String,
    pub payload_hex: String,
    #[serde(default)]
    pub delay_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockBleWriteRecord {
    pub device_id: String,
    pub service_uuid: String,
    pub characteristic_uuid: String,
    pub payload_hex: String,
    pub without_response: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockDisplayWriteRecord {
    pub kind: String,
    pub target: String,
    pub value: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockHardwareWriteRecord {
    pub plugin_id: String,
    pub lease_id: String,
    pub kind: String,
    pub target: String,
    pub value: Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockFixtureData {
    #[serde(default)]
    pub ble_devices: Vec<BlePeripheralInfo>,
    /// Keyed by `"<serviceUuid>|<charUuid>"` -> hex bytes
    #[serde(default)]
    pub ble_reads: BTreeMap<String, String>,
    /// Emitted immediately after subscribing to notify on matching service/char.
    #[serde(default)]
    pub ble_initial_notifications: Vec<MockBleNotification>,
    #[serde(default)]
    pub ble_write_rules: Vec<MockBleWriteRule>,
    #[serde(default)]
    pub telemetry: BTreeMap<String, TelemetryReading>,
    #[serde(default)]
    pub host_info: BTreeMap<String, String>,
    #[serde(default)]
    pub initial_storage: BTreeMap<String, Value>,
    #[serde(default)]
    pub display_refresh: Option<DisplayRefreshSnapshot>,
    #[serde(default)]
    pub display_monitors: Vec<DisplayMonitorInfo>,
    #[serde(default)]
    pub hardware_gpus: Vec<HardwareGpuInfo>,
    #[serde(default)]
    pub hardware_bus_contention_channels: Vec<String>,
    #[serde(default)]
    pub hardware_elevation_banner: Option<String>,
}

struct MockSubscription {
    conn_id: String,
    service_uuid: String,
    characteristic_uuid: String,
    callback: BleNotifyCallback,
}

#[derive(Default)]
struct MockState {
    fixture: MockFixtureData,
    connections: HashMap<String, String>, // conn_id -> device_id
    subscriptions: HashMap<String, MockSubscription>,
    writes: Vec<MockBleWriteRecord>,
    display_writes: Vec<MockDisplayWriteRecord>,
    hardware_writes: Vec<MockHardwareWriteRecord>,
    kv: BTreeMap<String, BTreeMap<String, Value>>,
    secrets: BTreeMap<String, BTreeMap<String, String>>,
}

pub struct MockPluginBackend {
    next_id: AtomicU64,
    state: Arc<Mutex<MockState>>,
    files: Arc<ScopedFileStore>,
    l2: Arc<L2HardwareManager>,
    service_seam: Arc<ServiceSeamRegistry>,
}

impl MockPluginBackend {
    pub fn from_fixture(fixture: MockFixtureData) -> Self {
        let host = HostPlatform::new(TargetPlatform::WindowsX64, PackageKind::Portable, "0.1.10");
        Self {
            next_id: AtomicU64::new(1),
            state: Arc::new(Mutex::new(MockState {
                fixture,
                ..Default::default()
            })),
            files: Arc::new(ScopedFileStore::default()),
            l2: Arc::new(L2HardwareManager::with_debug_flag(host, false)),
            service_seam: Arc::new(ServiceSeamRegistry::new()),
        }
    }

    pub fn active_file_handle_count(&self, plugin_id: &str) -> usize {
        self.files.active_count_for_plugin(plugin_id)
    }

    pub fn active_hardware_lease_count_for_plugin(&self, plugin_id: &str) -> usize {
        self.l2.active_lease_count_for_plugin(plugin_id)
    }

    pub fn recorded_writes(&self) -> Vec<MockBleWriteRecord> {
        self.state.lock().unwrap().writes.clone()
    }

    pub fn recorded_display_writes(&self) -> Vec<MockDisplayWriteRecord> {
        self.state.lock().unwrap().display_writes.clone()
    }

    pub fn recorded_hardware_writes(&self) -> Vec<MockHardwareWriteRecord> {
        self.state.lock().unwrap().hardware_writes.clone()
    }

    pub fn l2_manager(&self) -> &Arc<L2HardwareManager> {
        &self.l2
    }

    pub fn active_connection_count(&self) -> usize {
        self.state.lock().unwrap().connections.len()
    }

    pub fn active_subscription_count(&self) -> usize {
        self.state.lock().unwrap().subscriptions.len()
    }

    pub fn emit_ble_notification(&self, service_uuid: &str, char_uuid: &str, payload: Vec<u8>) {
        let svc = normalize_uuid(service_uuid);
        let ch = normalize_uuid(char_uuid);
        let callbacks: Vec<BleNotifyCallback> = self
            .state
            .lock()
            .unwrap()
            .subscriptions
            .values()
            .filter(|s| s.service_uuid == svc && s.characteristic_uuid == ch)
            .map(|s| s.callback.clone())
            .collect();
        for cb in callbacks {
            cb(payload.clone());
        }
    }
}

pub fn decode_hex(hex: &str) -> Result<Vec<u8>, BackendError> {
    let cleaned: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.len() % 2 != 0 {
        return Err(BackendError::new("INVALID_HEX", "十六进制字节长度必须为偶数。"));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    for i in (0..cleaned.len()).step_by(2) {
        let byte = u8::from_str_radix(&cleaned[i..i + 2], 16)
            .map_err(|_| BackendError::new("INVALID_HEX", "无效十六进制字节。"))?;
        out.push(byte);
    }
    Ok(out)
}

pub fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

impl PluginBackend for MockPluginBackend {
    fn ble_scan(
        &self,
        _plugin_id: &str,
        include_unpaired: bool,
    ) -> BoxFuture<'_, Result<Vec<BlePeripheralInfo>, BackendError>> {
        let devices = self
            .state
            .lock()
            .unwrap()
            .fixture
            .ble_devices
            .iter()
            .filter(|d| d.paired || include_unpaired)
            .cloned()
            .collect();
        Box::pin(async move { Ok(devices) })
    }

    fn ble_connect(
        &self,
        _plugin_id: &str,
        device_id: &str,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let device_id = device_id.to_owned();
        let state = self.state.clone();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            let mut guard = state.lock().unwrap();
            if !guard.fixture.ble_devices.iter().any(|d| d.id == device_id) {
                return Err(BackendError::new("DEVICE_NOT_FOUND", "未找到目标蓝牙设备。"));
            }
            let conn_id = format!("mock-ble-conn-{id}");
            guard.connections.insert(conn_id.clone(), device_id);
            Ok(conn_id)
        })
    }

    fn ble_read(
        &self,
        _plugin_id: &str,
        conn_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
    ) -> BoxFuture<'_, Result<Vec<u8>, BackendError>> {
        let svc = normalize_uuid(service_uuid);
        let ch = normalize_uuid(characteristic_uuid);
        let conn_id = conn_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            check_ble_target_allowed(&svc, &ch)?;
            let guard = state.lock().unwrap();
            if !guard.connections.contains_key(&conn_id) {
                return Err(BackendError::new("BLE_DISCONNECTED", "蓝牙连接已关闭。"));
            }
            let key = format!("{svc}|{ch}");
            let Some(hex) = guard.fixture.ble_reads.get(&key) else {
                return Err(BackendError::new("BLE_READ_FAILED", "Mock 未配置该特征值读数。"));
            };
            decode_hex(hex)
        })
    }

    fn ble_write(
        &self,
        _plugin_id: &str,
        conn_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
        data: Vec<u8>,
        without_response: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let svc = normalize_uuid(service_uuid);
        let ch = normalize_uuid(characteristic_uuid);
        let conn_id = conn_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            check_ble_target_allowed(&svc, &ch)?;
            let hex = encode_hex(&data);
            let pending_notifies: Vec<(u64, Vec<u8>, Vec<BleNotifyCallback>)> = {
                let mut guard = state.lock().unwrap();
                let Some(device_id) = guard.connections.get(&conn_id).cloned() else {
                    return Err(BackendError::new("BLE_DISCONNECTED", "蓝牙连接已关闭。"));
                };
                guard.writes.push(MockBleWriteRecord {
                    device_id,
                    service_uuid: svc.clone(),
                    characteristic_uuid: ch.clone(),
                    payload_hex: hex.clone(),
                    without_response,
                });
                let mut matched_notifies = Vec::new();
                for rule in &guard.fixture.ble_write_rules {
                    if normalize_uuid(&rule.service_uuid) == svc
                        && normalize_uuid(&rule.characteristic_uuid) == ch
                        && rule
                            .match_prefix_hex
                            .as_deref()
                            .is_none_or(|p| hex.starts_with(&p.to_ascii_lowercase()))
                    {
                        for n in &rule.emit_notifications {
                            if let Ok(bytes) = decode_hex(&n.payload_hex) {
                                let n_svc = normalize_uuid(&n.service_uuid);
                                let n_ch = normalize_uuid(&n.characteristic_uuid);
                                let cbs: Vec<BleNotifyCallback> = guard
                                    .subscriptions
                                    .values()
                                    .filter(|s| s.conn_id == conn_id && s.service_uuid == n_svc && s.characteristic_uuid == n_ch)
                                    .map(|s| s.callback.clone())
                                    .collect();
                                matched_notifies.push((n.delay_ms, bytes, cbs));
                            }
                        }
                    }
                }
                matched_notifies
            };

            for (delay_ms, bytes, cbs) in pending_notifies {
                if delay_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                }
                for cb in cbs {
                    cb(bytes.clone());
                }
            }
            Ok(())
        })
    }

    fn ble_subscribe_notify(
        &self,
        _plugin_id: &str,
        conn_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
        callback: BleNotifyCallback,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let svc = normalize_uuid(service_uuid);
        let ch = normalize_uuid(characteristic_uuid);
        let conn_id = conn_id.to_owned();
        let state = self.state.clone();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            check_ble_target_allowed(&svc, &ch)?;
            let (sub_id, initial) = {
                let mut guard = state.lock().unwrap();
                if !guard.connections.contains_key(&conn_id) {
                    return Err(BackendError::new("BLE_DISCONNECTED", "蓝牙连接已关闭。"));
                }
                let sub_id = format!("mock-ble-sub-{id}");
                let initial: Vec<(u64, Vec<u8>)> = guard
                    .fixture
                    .ble_initial_notifications
                    .iter()
                    .filter(|n| {
                        normalize_uuid(&n.service_uuid) == svc
                            && normalize_uuid(&n.characteristic_uuid) == ch
                    })
                    .filter_map(|n| decode_hex(&n.payload_hex).ok().map(|b| (n.delay_ms, b)))
                    .collect();
                guard.subscriptions.insert(
                    sub_id.clone(),
                    MockSubscription {
                        conn_id,
                        service_uuid: svc,
                        characteristic_uuid: ch,
                        callback: callback.clone(),
                    },
                );
                (sub_id, initial)
            };
            for (delay_ms, bytes) in initial {
                if delay_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                }
                callback(bytes);
            }
            Ok(sub_id)
        })
    }

    fn ble_unsubscribe_notify(
        &self,
        _plugin_id: &str,
        sub_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.state.lock().unwrap().subscriptions.remove(sub_id);
        Box::pin(async { Ok(()) })
    }

    fn ble_close(
        &self,
        _plugin_id: &str,
        conn_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let mut guard = self.state.lock().unwrap();
        guard.connections.remove(conn_id);
        guard.subscriptions.retain(|_, sub| sub.conn_id != conn_id);
        Box::pin(async { Ok(()) })
    }

    fn telemetry_read(
        &self,
        _plugin_id: &str,
        metrics: Vec<String>,
    ) -> BoxFuture<'_, Result<BTreeMap<String, TelemetryReading>, BackendError>> {
        let guard = self.state.lock().unwrap();
        let out = metrics
            .into_iter()
            .filter_map(|m| guard.fixture.telemetry.get(&m).cloned().map(|r| (m, r)))
            .collect();
        Box::pin(async move { Ok(out) })
    }

    fn telemetry_host_info(
        &self,
        _plugin_id: &str,
        key: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let value = self.state.lock().unwrap().fixture.host_info.get(&key).cloned();
        Box::pin(async move { Ok(value) })
    }

    fn storage_get(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> BoxFuture<'_, Result<Option<Value>, BackendError>> {
        let key = key.to_owned();
        let plugin_id = plugin_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            validate_storage_key(&key)?;
            let guard = state.lock().unwrap();
            if let Some(val) = guard.kv.get(&plugin_id).and_then(|m| m.get(&key)) {
                return Ok(Some(val.clone()));
            }
            Ok(guard.fixture.initial_storage.get(&key).cloned())
        })
    }

    fn storage_set(
        &self,
        plugin_id: &str,
        key: &str,
        value: Value,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let key = key.to_owned();
        let plugin_id = plugin_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            validate_storage_key(&key)?;
            state
                .lock()
                .unwrap()
                .kv
                .entry(plugin_id)
                .or_default()
                .insert(key, value);
            Ok(())
        })
    }

    fn storage_delete(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let key = key.to_owned();
        let plugin_id = plugin_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            validate_storage_key(&key)?;
            if let Some(map) = state.lock().unwrap().kv.get_mut(&plugin_id) {
                map.remove(&key);
            }
            Ok(())
        })
    }

    fn storage_get_secret(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let key = key.to_owned();
        let plugin_id = plugin_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            validate_storage_key(&key)?;
            Ok(state
                .lock()
                .unwrap()
                .secrets
                .get(&plugin_id)
                .and_then(|m| m.get(&key))
                .cloned())
        })
    }

    fn storage_set_secret(
        &self,
        plugin_id: &str,
        key: &str,
        value: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let key = key.to_owned();
        let plugin_id = plugin_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            validate_storage_key(&key)?;
            state
                .lock()
                .unwrap()
                .secrets
                .entry(plugin_id)
                .or_default()
                .insert(key, value);
            Ok(())
        })
    }

    fn storage_delete_secret(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let key = key.to_owned();
        let plugin_id = plugin_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            validate_storage_key(&key)?;
            if let Some(map) = state.lock().unwrap().secrets.get_mut(&plugin_id) {
                map.remove(&key);
            }
            Ok(())
        })
    }

    fn file_open_scoped(
        &self,
        plugin_id: &str,
        path: &Path,
        accept: &[String],
        max_bytes: u64,
    ) -> Result<ScopedFileHandleMeta, BackendError> {
        self.files.open_scoped(plugin_id, path, accept, max_bytes)
    }

    fn file_read_chunk(
        &self,
        plugin_id: &str,
        handle_id: &str,
        offset: u64,
        length: usize,
    ) -> BoxFuture<'_, Result<Vec<u8>, BackendError>> {
        let files = self.files.clone();
        let plugin_id = plugin_id.to_owned();
        let handle_id = handle_id.to_owned();
        Box::pin(async move { files.read_chunk(&plugin_id, &handle_id, offset, length) })
    }

    fn file_close(
        &self,
        plugin_id: &str,
        handle_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let files = self.files.clone();
        let plugin_id = plugin_id.to_owned();
        let handle_id = handle_id.to_owned();
        Box::pin(async move { files.close(&plugin_id, &handle_id) })
    }

    fn file_close_all_for_plugin(&self, plugin_id: &str) -> BoxFuture<'_, ()> {
        let files = self.files.clone();
        let plugin_id = plugin_id.to_owned();
        Box::pin(async move {
            let _ = files.close_all_for_plugin(&plugin_id);
        })
    }

    fn display_get_refresh_rates(
        &self,
        _plugin_id: &str,
    ) -> BoxFuture<'_, Result<DisplayRefreshSnapshot, BackendError>> {
        let snap = self.state.lock().unwrap().fixture.display_refresh.clone();
        Box::pin(async move {
            snap.ok_or_else(|| BackendError::new("DEVICE_NOT_FOUND", "Mock 未配置显示器刷新率。"))
        })
    }

    fn display_set_refresh_rate(
        &self,
        _plugin_id: &str,
        hz: u32,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let state = self.state.clone();
        Box::pin(async move {
            let mut guard = state.lock().unwrap();
            let Some(refresh) = guard.fixture.display_refresh.as_mut() else {
                return Err(BackendError::new("DEVICE_NOT_FOUND", "Mock 未配置显示器刷新率。"));
            };
            if !refresh.rates_hz.contains(&hz) {
                return Err(BackendError::new("OUT_OF_BOUNDS", "目标刷新率不在支持列表中。"));
            }
            refresh.current_hz = hz;
            guard.display_writes.push(MockDisplayWriteRecord {
                kind: "refreshRate".into(),
                target: "primary".into(),
                value: hz,
            });
            Ok(())
        })
    }

    fn display_list_monitors(
        &self,
        _plugin_id: &str,
    ) -> BoxFuture<'_, Result<Vec<DisplayMonitorInfo>, BackendError>> {
        let monitors = self.state.lock().unwrap().fixture.display_monitors.clone();
        Box::pin(async move { Ok(monitors) })
    }

    fn display_get_brightness(
        &self,
        _plugin_id: &str,
        monitor_id: &str,
    ) -> BoxFuture<'_, Result<DisplayBrightnessInfo, BackendError>> {
        let monitor_id = monitor_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            let guard = state.lock().unwrap();
            guard
                .fixture
                .display_monitors
                .iter()
                .find(|m| m.id == monitor_id)
                .and_then(|m| m.brightness.clone())
                .ok_or_else(|| BackendError::new("DEVICE_NOT_FOUND", "目标显示器不支持亮度读取。"))
        })
    }

    fn display_set_brightness(
        &self,
        _plugin_id: &str,
        monitor_id: &str,
        value: u32,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let monitor_id = monitor_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            let mut guard = state.lock().unwrap();
            let Some(mon) = guard
                .fixture
                .display_monitors
                .iter_mut()
                .find(|m| m.id == monitor_id)
            else {
                return Err(BackendError::new("DEVICE_NOT_FOUND", "未找到目标物理显示器。"));
            };
            let Some(b) = mon.brightness.as_mut() else {
                return Err(BackendError::new("DRIVER_UNAVAILABLE", "目标显示器不支持 DDC/CI 亮度。"));
            };
            if value < b.min || value > b.max {
                return Err(BackendError::new("OUT_OF_BOUNDS", "亮度值超出显示器允许范围。"));
            }
            b.current = value;
            guard.display_writes.push(MockDisplayWriteRecord {
                kind: "brightness".into(),
                target: monitor_id,
                value,
            });
            Ok(())
        })
    }

    fn display_get_input_source(
        &self,
        _plugin_id: &str,
        monitor_id: &str,
    ) -> BoxFuture<'_, Result<DisplayInputSourceInfo, BackendError>> {
        let monitor_id = monitor_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            let guard = state.lock().unwrap();
            guard
                .fixture
                .display_monitors
                .iter()
                .find(|m| m.id == monitor_id)
                .and_then(|m| m.input_source.clone())
                .ok_or_else(|| BackendError::new("DEVICE_NOT_FOUND", "目标显示器不支持输入源读取。"))
        })
    }

    fn display_set_input_source(
        &self,
        _plugin_id: &str,
        monitor_id: &str,
        code: u32,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let monitor_id = monitor_id.to_owned();
        let state = self.state.clone();
        Box::pin(async move {
            let mut guard = state.lock().unwrap();
            let Some(mon) = guard
                .fixture
                .display_monitors
                .iter_mut()
                .find(|m| m.id == monitor_id)
            else {
                return Err(BackendError::new("DEVICE_NOT_FOUND", "未找到目标物理显示器。"));
            };
            let Some(src) = mon.input_source.as_mut() else {
                return Err(BackendError::new("DRIVER_UNAVAILABLE", "目标显示器不支持 DDC/CI 输入源。"));
            };
            if !src.supported.is_empty() && !src.supported.contains(&code) {
                return Err(BackendError::new("OUT_OF_BOUNDS", "输入源编码不在支持范围内。"));
            }
            src.current = code;
            guard.display_writes.push(MockDisplayWriteRecord {
                kind: "inputSource".into(),
                target: monitor_id,
                value: code,
            });
            Ok(())
        })
    }

    fn hardware_status(
        &self,
        _plugin_id: &str,
    ) -> BoxFuture<'_, Result<HardwareServiceStatus, BackendError>> {
        let mut status = self.l2.status();
        if let Some(banner) = self
            .state
            .lock()
            .unwrap()
            .fixture
            .hardware_elevation_banner
            .clone()
        {
            status.elevation_banner = Some(banner);
        }
        Box::pin(async move { Ok(status) })
    }

    fn hardware_list_gpus(
        &self,
        _plugin_id: &str,
    ) -> BoxFuture<'_, Result<Vec<HardwareGpuInfo>, BackendError>> {
        let gpus = self.state.lock().unwrap().fixture.hardware_gpus.clone();
        Box::pin(async move { Ok(gpus) })
    }

    fn hardware_acquire_lease(
        &self,
        plugin_id: &str,
        bus: &str,
        physical_id: &str,
    ) -> BoxFuture<'_, Result<HardwareLeaseReceipt, BackendError>> {
        let l2 = self.l2.clone();
        let plugin_id = plugin_id.to_owned();
        let bus = bus.to_owned();
        let physical_id = physical_id.to_owned();
        Box::pin(async move {
            l2.acquire_lease(&plugin_id, &bus, &physical_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))
        })
    }

    fn hardware_heartbeat_lease(
        &self,
        plugin_id: &str,
        lease_id: &str,
    ) -> BoxFuture<'_, Result<u64, BackendError>> {
        let l2 = self.l2.clone();
        let plugin_id = plugin_id.to_owned();
        let lease_id = lease_id.to_owned();
        Box::pin(async move {
            l2.verify_lease(&plugin_id, &lease_id)
                .map(|(_, _, epoch)| epoch)
                .map_err(|(code, msg)| BackendError::new(code, msg))
        })
    }

    fn hardware_release_lease(
        &self,
        plugin_id: &str,
        lease_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let l2 = self.l2.clone();
        let state = self.state.clone();
        let plugin_id = plugin_id.to_owned();
        let lease_id = lease_id.to_owned();
        Box::pin(async move {
            if let Ok((_, phys, _)) = l2.verify_lease(&plugin_id, &lease_id) {
                let mut guard = state.lock().unwrap();
                for gpu in &mut guard.fixture.hardware_gpus {
                    if gpu.physical_id == phys {
                        gpu.fan_manual = Some(false);
                    }
                }
            }
            l2.release_lease(&plugin_id, &lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))
        })
    }

    fn hardware_set_gpu_power(
        &self,
        plugin_id: &str,
        lease_id: &str,
        watts: i32,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        let l2 = self.l2.clone();
        let state = self.state.clone();
        let plugin_id = plugin_id.to_owned();
        let lease_id = lease_id.to_owned();
        Box::pin(async move {
            let (_bus, phys, _epoch) = l2
                .verify_lease(&plugin_id, &lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            l2.check_contention_backoff(&phys)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            let mut guard = state.lock().unwrap();
            if guard
                .fixture
                .hardware_bus_contention_channels
                .iter()
                .any(|c| c == &phys)
            {
                let banner = l2.record_bus_contention(&phys);
                return Err(BackendError::new(
                    "BUS_CONTENTION",
                    banner.unwrap_or_else(|| "硬件总线互斥锁竞争超时（250ms）。".into()),
                ));
            }
            let Some(gpu) = guard
                .fixture
                .hardware_gpus
                .iter_mut()
                .find(|g| g.physical_id == phys)
            else {
                return Err(BackendError::new("DEVICE_NOT_FOUND", "未找到对应物理 GPU。"));
            };
            let Some(bounds) = gpu.power_bounds.as_mut() else {
                return Err(BackendError::new("DRIVER_UNAVAILABLE", "该 GPU 不支持功耗墙调节。"));
            };
            if !bounds.accepts(watts) {
                return Err(BackendError::new("OUT_OF_BOUNDS", "目标功耗超出驱动实时范围。"));
            }
            bounds.current = watts;
            gpu.power_watts = Some(watts);
            l2.record_bus_success(&phys);
            guard.hardware_writes.push(MockHardwareWriteRecord {
                plugin_id,
                lease_id,
                kind: "gpuPower".into(),
                target: phys,
                value: Value::from(watts),
            });
            Ok(HardwareWriteOutcome {
                accepted: true,
                value: Some(Value::from(watts)),
                error_code: None,
                contention_banner: None,
            })
        })
    }

    fn hardware_set_gpu_temp_limit(
        &self,
        plugin_id: &str,
        lease_id: &str,
        celsius: i32,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        let l2 = self.l2.clone();
        let state = self.state.clone();
        let plugin_id = plugin_id.to_owned();
        let lease_id = lease_id.to_owned();
        Box::pin(async move {
            let (_bus, phys, _epoch) = l2
                .verify_lease(&plugin_id, &lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            let mut guard = state.lock().unwrap();
            let Some(gpu) = guard
                .fixture
                .hardware_gpus
                .iter_mut()
                .find(|g| g.physical_id == phys)
            else {
                return Err(BackendError::new("DEVICE_NOT_FOUND", "未找到对应物理 GPU。"));
            };
            let Some(bounds) = gpu.temp_limit_bounds.as_mut() else {
                return Err(BackendError::new("DRIVER_UNAVAILABLE", "该 GPU 不支持温度墙调节。"));
            };
            if !bounds.accepts(celsius) {
                return Err(BackendError::new("OUT_OF_BOUNDS", "目标温度墙超出驱动实时范围。"));
            }
            bounds.current = celsius;
            guard.hardware_writes.push(MockHardwareWriteRecord {
                plugin_id,
                lease_id,
                kind: "gpuTempLimit".into(),
                target: phys,
                value: Value::from(celsius),
            });
            Ok(HardwareWriteOutcome {
                accepted: true,
                value: Some(Value::from(celsius)),
                error_code: None,
                contention_banner: None,
            })
        })
    }

    fn hardware_set_gpu_fan(
        &self,
        plugin_id: &str,
        lease_id: &str,
        fan: u8,
        mode: &str,
        percent: Option<i32>,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        let l2 = self.l2.clone();
        let state = self.state.clone();
        let plugin_id = plugin_id.to_owned();
        let lease_id = lease_id.to_owned();
        let mode = mode.to_owned();
        Box::pin(async move {
            let (_bus, phys, _epoch) = l2
                .verify_lease(&plugin_id, &lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            l2.check_contention_backoff(&phys)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            let mut guard = state.lock().unwrap();
            if guard
                .fixture
                .hardware_bus_contention_channels
                .iter()
                .any(|c| c == &phys)
            {
                let banner = l2.record_bus_contention(&phys);
                return Err(BackendError::new(
                    "BUS_CONTENTION",
                    banner.unwrap_or_else(|| "硬件总线互斥锁竞争超时（250ms）。".into()),
                ));
            }
            let Some(gpu) = guard
                .fixture
                .hardware_gpus
                .iter_mut()
                .find(|g| g.physical_id == phys)
            else {
                return Err(BackendError::new("DEVICE_NOT_FOUND", "未找到对应物理 GPU。"));
            };
            if fan > 15 {
                return Err(BackendError::new("INVALID_PARAMS", "无效的风扇索引。"));
            }
            match mode.as_str() {
                "auto" => {
                    gpu.fan_manual = Some(false);
                }
                "manual" => {
                    let pct = percent
                        .ok_or_else(|| BackendError::new("INVALID_PARAMS", "手动风扇必须提供转速百分比。"))?;
                    if let Some(bounds) = gpu.fan_bounds.as_mut() {
                        if !bounds.accepts(pct) {
                            return Err(BackendError::new("OUT_OF_BOUNDS", "目标风扇转速超出允许范围。"));
                        }
                        bounds.current = pct;
                    } else if !(1..=100).contains(&pct) {
                        return Err(BackendError::new("OUT_OF_BOUNDS", "目标风扇转速必须在 1–100% 之间。"));
                    }
                    gpu.fan_manual = Some(true);
                    gpu.fan_percent = Some(pct);
                }
                _ => {
                    return Err(BackendError::new("INVALID_PARAMS", "mode 必须为 auto 或 manual。"));
                }
            }
            l2.record_bus_success(&phys);
            guard.hardware_writes.push(MockHardwareWriteRecord {
                plugin_id,
                lease_id,
                kind: "gpuFan".into(),
                target: format!("{phys}#fan{fan}"),
                value: serde_json::json!({ "mode": mode, "percent": percent }),
            });
            Ok(HardwareWriteOutcome {
                accepted: true,
                value: Some(serde_json::json!({ "mode": mode, "percent": percent })),
                error_code: None,
                contention_banner: None,
            })
        })
    }

    fn hardware_set_motherboard_pwm(
        &self,
        plugin_id: &str,
        lease_id: &str,
        chip_id: &str,
        channel: u8,
        percent: i32,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        let l2 = self.l2.clone();
        let state = self.state.clone();
        let plugin_id = plugin_id.to_owned();
        let lease_id = lease_id.to_owned();
        let chip_id = chip_id.to_owned();
        Box::pin(async move {
            let (_bus, phys, _epoch) = l2
                .verify_lease(&plugin_id, &lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            if !(0..=100).contains(&percent) || channel > 31 || chip_id.is_empty() {
                return Err(BackendError::new("OUT_OF_BOUNDS", "主板 PWM 参数超出安全范围。"));
            }
            let mut guard = state.lock().unwrap();
            guard.hardware_writes.push(MockHardwareWriteRecord {
                plugin_id,
                lease_id,
                kind: "motherboardPwm".into(),
                target: format!("{phys}:{chip_id}:ch{channel}"),
                value: Value::from(percent),
            });
            Ok(HardwareWriteOutcome {
                accepted: true,
                value: Some(Value::from(percent)),
                error_code: None,
                contention_banner: None,
            })
        })
    }

    fn hardware_wmi_write(
        &self,
        plugin_id: &str,
        lease_id: &str,
        namespace: &str,
        channel: &str,
        value: Value,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        let l2 = self.l2.clone();
        let state = self.state.clone();
        let plugin_id = plugin_id.to_owned();
        let lease_id = lease_id.to_owned();
        let namespace = namespace.to_owned();
        let channel = channel.to_owned();
        Box::pin(async move {
            let (_bus, phys, _epoch) = l2
                .verify_lease(&plugin_id, &lease_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))?;
            if namespace.is_empty() || channel.is_empty() {
                return Err(BackendError::new("INVALID_PARAMS", "无效的 WMI 通道参数。"));
            }
            let mut guard = state.lock().unwrap();
            guard.hardware_writes.push(MockHardwareWriteRecord {
                plugin_id,
                lease_id,
                kind: "wmi".into(),
                target: format!("{phys}:{namespace}/{channel}"),
                value: value.clone(),
            });
            Ok(HardwareWriteOutcome {
                accepted: true,
                value: Some(value),
                error_code: None,
                contention_banner: None,
            })
        })
    }

    fn hardware_release_all_for_plugin(&self, plugin_id: &str) -> BoxFuture<'_, ()> {
        let l2 = self.l2.clone();
        let state = self.state.clone();
        let plugin_id = plugin_id.to_owned();
        Box::pin(async move {
            let count = l2.release_all_for_plugin(&plugin_id);
            if count > 0 {
                let mut guard = state.lock().unwrap();
                for gpu in &mut guard.fixture.hardware_gpus {
                    gpu.fan_manual = Some(false);
                }
            }
        })
    }

    fn service_seam(&self) -> &Arc<ServiceSeamRegistry> {
        &self.service_seam
    }
}

// ============================================================================
// Desktop Native Backend (BLE WinRT + L1 Display + L2 Hardware + Telemetry + KV)
// ============================================================================

#[cfg(feature = "desktop")]
pub struct NativePluginBackend {
    kv: Arc<ScopedKvStore>,
    files: Arc<ScopedFileStore>,
    l2: Arc<L2HardwareManager>,
    service_seam: Arc<ServiceSeamRegistry>,
    #[cfg(windows)]
    broker: Arc<super::hardware_l2::BrokerV3Client>,
    #[cfg(windows)]
    ble: Arc<native_ble::WinRtBleManager>,
}

#[cfg(feature = "desktop")]
impl NativePluginBackend {
    pub fn new(data_dir: PathBuf, platform: HostPlatform) -> Self {
        let l2 = Arc::new(L2HardwareManager::new(platform));
        Self {
            kv: Arc::new(ScopedKvStore::new(data_dir)),
            files: Arc::new(ScopedFileStore::default()),
            service_seam: Arc::new(ServiceSeamRegistry::new()),
            #[cfg(windows)]
            broker: Arc::new(super::hardware_l2::BrokerV3Client::new(l2.clone())),
            l2,
            #[cfg(windows)]
            ble: Arc::new(native_ble::WinRtBleManager::default()),
        }
    }

    #[cfg(all(windows, test))]
    pub(crate) fn with_l2_and_broker(
        data_dir: PathBuf,
        l2: Arc<L2HardwareManager>,
        broker: Arc<super::hardware_l2::BrokerV3Client>,
    ) -> Self {
        Self {
            kv: Arc::new(ScopedKvStore::new(data_dir)),
            files: Arc::new(ScopedFileStore::default()),
            l2,
            service_seam: Arc::new(ServiceSeamRegistry::new()),
            broker,
            ble: Arc::new(native_ble::WinRtBleManager::default()),
        }
    }

    pub fn l2_manager(&self) -> &Arc<L2HardwareManager> {
        &self.l2
    }

    fn keyring_entry(plugin_id: &str, key: &str) -> Result<keyring::Entry, BackendError> {
        validate_storage_key(key)?;
        let service = format!("io.mijiadesktop.client.plugin-v3.{plugin_id}");
        keyring::Entry::new(&service, key)
            .map_err(|_| BackendError::new("STORAGE_ERROR", "无法访问系统凭据存储。"))
    }
}

#[cfg(feature = "desktop")]
impl PluginBackend for NativePluginBackend {
    fn service_seam(&self) -> &Arc<ServiceSeamRegistry> {
        &self.service_seam
    }

    fn ble_scan(
        &self,
        _plugin_id: &str,
        include_unpaired: bool,
    ) -> BoxFuture<'_, Result<Vec<BlePeripheralInfo>, BackendError>> {
        Box::pin(async move {
            let cancel = tokio_util::sync::CancellationToken::new();
            Ok(crate::plugin_v3::native_io::ble_enumerate(&cancel, include_unpaired).await)
        })
    }

    fn ble_connect(
        &self,
        _plugin_id: &str,
        device_id: &str,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        #[cfg(windows)]
        {
            let ble = self.ble.clone();
            let device_id = device_id.to_owned();
            Box::pin(async move { ble.connect(&device_id).await })
        }
        #[cfg(not(windows))]
        {
            let _ = device_id;
            Box::pin(async { Err(BackendError::new("UNSUPPORTED", "当前平台暂不支持 BLE GATT。")) })
        }
    }

    fn ble_read(
        &self,
        _plugin_id: &str,
        conn_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
    ) -> BoxFuture<'_, Result<Vec<u8>, BackendError>> {
        let svc = normalize_uuid(service_uuid);
        let ch = normalize_uuid(characteristic_uuid);
        if let Err(err) = check_ble_target_allowed(&svc, &ch) {
            return Box::pin(async move { Err(err) });
        }
        #[cfg(windows)]
        {
            let ble = self.ble.clone();
            let conn_id = conn_id.to_owned();
            Box::pin(async move { ble.read(&conn_id, &svc, &ch).await })
        }
        #[cfg(not(windows))]
        {
            let _ = (conn_id, svc, ch);
            Box::pin(async { Err(BackendError::new("UNSUPPORTED", "当前平台暂不支持 BLE GATT。")) })
        }
    }

    fn ble_write(
        &self,
        _plugin_id: &str,
        conn_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
        data: Vec<u8>,
        without_response: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let svc = normalize_uuid(service_uuid);
        let ch = normalize_uuid(characteristic_uuid);
        if let Err(err) = check_ble_target_allowed(&svc, &ch) {
            return Box::pin(async move { Err(err) });
        }
        #[cfg(windows)]
        {
            let ble = self.ble.clone();
            let conn_id = conn_id.to_owned();
            Box::pin(async move { ble.write(&conn_id, &svc, &ch, &data, without_response).await })
        }
        #[cfg(not(windows))]
        {
            let _ = (conn_id, svc, ch, data, without_response);
            Box::pin(async { Err(BackendError::new("UNSUPPORTED", "当前平台暂不支持 BLE GATT。")) })
        }
    }

    fn ble_subscribe_notify(
        &self,
        _plugin_id: &str,
        conn_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
        callback: BleNotifyCallback,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        let svc = normalize_uuid(service_uuid);
        let ch = normalize_uuid(characteristic_uuid);
        if let Err(err) = check_ble_target_allowed(&svc, &ch) {
            return Box::pin(async move { Err(err) });
        }
        #[cfg(windows)]
        {
            let ble = self.ble.clone();
            let conn_id = conn_id.to_owned();
            Box::pin(async move { ble.subscribe_notify(&conn_id, &svc, &ch, callback).await })
        }
        #[cfg(not(windows))]
        {
            let _ = (conn_id, svc, ch, callback);
            Box::pin(async { Err(BackendError::new("UNSUPPORTED", "当前平台暂不支持 BLE GATT。")) })
        }
    }

    fn ble_unsubscribe_notify(
        &self,
        _plugin_id: &str,
        sub_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        #[cfg(windows)]
        {
            let ble = self.ble.clone();
            let sub_id = sub_id.to_owned();
            Box::pin(async move { ble.unsubscribe(&sub_id).await })
        }
        #[cfg(not(windows))]
        {
            let _ = sub_id;
            Box::pin(async { Ok(()) })
        }
    }

    fn ble_close(
        &self,
        _plugin_id: &str,
        conn_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        #[cfg(windows)]
        {
            let ble = self.ble.clone();
            let conn_id = conn_id.to_owned();
            Box::pin(async move { ble.close(&conn_id).await })
        }
        #[cfg(not(windows))]
        {
            let _ = conn_id;
            Box::pin(async { Ok(()) })
        }
    }

    fn telemetry_read(
        &self,
        _plugin_id: &str,
        metrics: Vec<String>,
    ) -> BoxFuture<'_, Result<BTreeMap<String, TelemetryReading>, BackendError>> {
        Box::pin(async move {
            let refs: Vec<&str> = metrics.iter().map(String::as_str).collect();
            Ok(crate::plugin_v3::native_io::telemetry_snapshot(&refs))
        })
    }

    fn telemetry_host_info(
        &self,
        _plugin_id: &str,
        key: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        Box::pin(async move { Ok(crate::plugin_v3::native_io::telemetry_host_info(&key)) })
    }

    fn storage_get(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> BoxFuture<'_, Result<Option<Value>, BackendError>> {
        let kv = self.kv.clone();
        let plugin_id = plugin_id.to_owned();
        let key = key.to_owned();
        Box::pin(async move { kv.get(&plugin_id, &key) })
    }

    fn storage_set(
        &self,
        plugin_id: &str,
        key: &str,
        value: Value,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let kv = self.kv.clone();
        let plugin_id = plugin_id.to_owned();
        let key = key.to_owned();
        Box::pin(async move { kv.set(&plugin_id, &key, value) })
    }

    fn storage_delete(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let kv = self.kv.clone();
        let plugin_id = plugin_id.to_owned();
        let key = key.to_owned();
        Box::pin(async move { kv.delete(&plugin_id, &key) })
    }

    fn storage_get_secret(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let plugin_id = plugin_id.to_owned();
        let key = key.to_owned();
        Box::pin(async move {
            let entry = Self::keyring_entry(&plugin_id, &key)?;
            match entry.get_password() {
                Ok(secret) => Ok(Some(secret)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(_) => Err(BackendError::new("STORAGE_ERROR", "无法读取插件密钥。")),
            }
        })
    }

    fn storage_set_secret(
        &self,
        plugin_id: &str,
        key: &str,
        value: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let plugin_id = plugin_id.to_owned();
        let key = key.to_owned();
        Box::pin(async move {
            let entry = Self::keyring_entry(&plugin_id, &key)?;
            entry
                .set_password(&value)
                .map_err(|_| BackendError::new("STORAGE_ERROR", "无法保存插件密钥。"))
        })
    }

    fn storage_delete_secret(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let plugin_id = plugin_id.to_owned();
        let key = key.to_owned();
        Box::pin(async move {
            let entry = Self::keyring_entry(&plugin_id, &key)?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err(BackendError::new("STORAGE_ERROR", "无法删除插件密钥。")),
            }
        })
    }

    fn file_open_scoped(
        &self,
        plugin_id: &str,
        path: &Path,
        accept: &[String],
        max_bytes: u64,
    ) -> Result<ScopedFileHandleMeta, BackendError> {
        self.files.open_scoped(plugin_id, path, accept, max_bytes)
    }

    fn file_read_chunk(
        &self,
        plugin_id: &str,
        handle_id: &str,
        offset: u64,
        length: usize,
    ) -> BoxFuture<'_, Result<Vec<u8>, BackendError>> {
        let files = self.files.clone();
        let plugin_id = plugin_id.to_owned();
        let handle_id = handle_id.to_owned();
        Box::pin(async move { files.read_chunk(&plugin_id, &handle_id, offset, length) })
    }

    fn file_close(
        &self,
        plugin_id: &str,
        handle_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let files = self.files.clone();
        let plugin_id = plugin_id.to_owned();
        let handle_id = handle_id.to_owned();
        Box::pin(async move { files.close(&plugin_id, &handle_id) })
    }

    fn file_close_all_for_plugin(&self, plugin_id: &str) -> BoxFuture<'_, ()> {
        let files = self.files.clone();
        let plugin_id = plugin_id.to_owned();
        Box::pin(async move {
            let _ = files.close_all_for_plugin(&plugin_id);
        })
    }

    fn display_get_refresh_rates(
        &self,
        _plugin_id: &str,
    ) -> BoxFuture<'_, Result<DisplayRefreshSnapshot, BackendError>> {
        Box::pin(async move {
            let value = crate::plugin_v3::native_io::read_display_rates()
                .map_err(|e| BackendError::new("DRIVER_UNAVAILABLE", e.message))?;
            let current_hz = value["current"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| BackendError::new("DRIVER_UNAVAILABLE", "无效的刷新率读数。"))?;
            let rates_hz = value["rates"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                        .collect()
                })
                .unwrap_or_default();
            Ok(DisplayRefreshSnapshot {
                current_hz,
                rates_hz,
            })
        })
    }

    fn display_set_refresh_rate(
        &self,
        _plugin_id: &str,
        hz: u32,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move {
            let rate = i32::try_from(hz)
                .map_err(|_| BackendError::new("OUT_OF_BOUNDS", "刷新率超出有效范围。"))?;
            crate::plugin_v3::native_io::set_display_rate(rate)
                .map(|_| ())
                .map_err(|e| BackendError::new("OUT_OF_BOUNDS", e.message))
        })
    }

    fn display_list_monitors(
        &self,
        _plugin_id: &str,
    ) -> BoxFuture<'_, Result<Vec<DisplayMonitorInfo>, BackendError>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(crate::plugin_v3::native_io::list_display_monitors)
                .await
                .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "枚举显示器任务异常。"))?
                .map_err(|e| BackendError::new("DRIVER_UNAVAILABLE", e.message))
        })
    }

    fn display_get_brightness(
        &self,
        _plugin_id: &str,
        monitor_id: &str,
    ) -> BoxFuture<'_, Result<DisplayBrightnessInfo, BackendError>> {
        let monitor_id = monitor_id.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                crate::plugin_v3::native_io::get_display_brightness(&monitor_id)
            })
            .await
            .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "读取显示器亮度异常。"))?
            .map_err(|e| BackendError::new("DRIVER_UNAVAILABLE", e.message))
        })
    }

    fn display_set_brightness(
        &self,
        _plugin_id: &str,
        monitor_id: &str,
        value: u32,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let monitor_id = monitor_id.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                crate::plugin_v3::native_io::set_display_brightness(&monitor_id, value)
            })
            .await
            .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "设置显示器亮度异常。"))?
            .map_err(|e| BackendError::new("OUT_OF_BOUNDS", e.message))
        })
    }

    fn display_get_input_source(
        &self,
        _plugin_id: &str,
        monitor_id: &str,
    ) -> BoxFuture<'_, Result<DisplayInputSourceInfo, BackendError>> {
        let monitor_id = monitor_id.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                crate::plugin_v3::native_io::get_display_input_source(&monitor_id)
            })
            .await
            .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "读取显示器输入源异常。"))?
            .map_err(|e| BackendError::new("DRIVER_UNAVAILABLE", e.message))
        })
    }

    fn display_set_input_source(
        &self,
        _plugin_id: &str,
        monitor_id: &str,
        code: u32,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let monitor_id = monitor_id.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                crate::plugin_v3::native_io::set_display_input_source(&monitor_id, code)
            })
            .await
            .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "切换显示器输入源异常。"))?
            .map_err(|e| BackendError::new("OUT_OF_BOUNDS", e.message))
        })
    }

    fn hardware_status(
        &self,
        _plugin_id: &str,
    ) -> BoxFuture<'_, Result<HardwareServiceStatus, BackendError>> {
        let l2 = self.l2.clone();
        Box::pin(async move {
            #[cfg(windows)]
            {
                let ps = crate::plugin_v3::native_io::power::power_state();
                l2.sync_power_state(ps.epoch, ps.suspended);
            }
            Ok(l2.status())
        })
    }

    fn hardware_list_gpus(
        &self,
        _plugin_id: &str,
    ) -> BoxFuture<'_, Result<Vec<HardwareGpuInfo>, BackendError>> {
        let l2 = self.l2.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || l2.list_native_gpus())
                .await
                .map_err(|_| BackendError::new("DRIVER_UNAVAILABLE", "探测 GPU 硬件列表失败。"))
        })
    }

    fn hardware_acquire_lease(
        &self,
        plugin_id: &str,
        bus: &str,
        physical_id: &str,
    ) -> BoxFuture<'_, Result<HardwareLeaseReceipt, BackendError>> {
        let l2 = self.l2.clone();
        let plugin_id = plugin_id.to_owned();
        let bus = bus.to_owned();
        let physical_id = physical_id.to_owned();
        Box::pin(async move {
            #[cfg(windows)]
            {
                let ps = crate::plugin_v3::native_io::power::power_state();
                l2.sync_power_state(ps.epoch, ps.suspended);
            }
            l2.acquire_lease(&plugin_id, &bus, &physical_id)
                .map_err(|(code, msg)| BackendError::new(code, msg))
        })
    }

    fn hardware_heartbeat_lease(
        &self,
        plugin_id: &str,
        lease_id: &str,
    ) -> BoxFuture<'_, Result<u64, BackendError>> {
        #[cfg(windows)]
        {
            let broker = self.broker.clone();
            let plugin_id = plugin_id.to_owned();
            let lease_id = lease_id.to_owned();
            Box::pin(async move { broker.heartbeat(&plugin_id, &lease_id).await })
        }
        #[cfg(not(windows))]
        {
            let l2 = self.l2.clone();
            let plugin_id = plugin_id.to_owned();
            let lease_id = lease_id.to_owned();
            Box::pin(async move {
                l2.verify_lease(&plugin_id, &lease_id)
                    .map(|(_, _, epoch)| epoch)
                    .map_err(|(code, msg)| BackendError::new(code, msg))
            })
        }
    }

    fn hardware_release_lease(
        &self,
        plugin_id: &str,
        lease_id: &str,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        #[cfg(windows)]
        {
            let broker = self.broker.clone();
            let plugin_id = plugin_id.to_owned();
            let lease_id = lease_id.to_owned();
            Box::pin(async move { broker.release_lease(&plugin_id, &lease_id).await })
        }
        #[cfg(not(windows))]
        {
            let l2 = self.l2.clone();
            let plugin_id = plugin_id.to_owned();
            let lease_id = lease_id.to_owned();
            Box::pin(async move {
                l2.release_lease(&plugin_id, &lease_id)
                    .map_err(|(code, msg)| BackendError::new(code, msg))
            })
        }
    }

    fn hardware_set_gpu_power(
        &self,
        plugin_id: &str,
        lease_id: &str,
        watts: i32,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        #[cfg(windows)]
        {
            let l2 = self.l2.clone();
            let broker = self.broker.clone();
            let plugin_id = plugin_id.to_owned();
            let lease_id = lease_id.to_owned();
            Box::pin(async move {
                use mijia_hardware_broker::{
                    gpu::{Control, GpuVendor},
                    protocol::v3::HardwareTargetV3,
                };
                let (_bus, phys, _epoch) = l2
                    .verify_lease(&plugin_id, &lease_id)
                    .map_err(|(code, msg)| BackendError::new(code, msg))?;
                let device = l2
                    .resolve_gpu_device(&phys)
                    .ok_or_else(|| BackendError::new("DEVICE_NOT_FOUND", "未找到对应物理 GPU 设备。"))?;
                let control = match device.vendor {
                    GpuVendor::Amd => Control::PowerOffsetPercent,
                    _ => Control::PowerLimitWatts,
                };
                broker
                    .write(
                        &plugin_id,
                        &lease_id,
                        HardwareTargetV3::GpuPower { device, control },
                        Value::from(watts),
                    )
                    .await
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (plugin_id, lease_id, watts);
            Box::pin(async {
                Err(BackendError::new(
                    "DRIVER_UNAVAILABLE",
                    "当前平台不支持 L2 硬件控制代理。",
                ))
            })
        }
    }

    fn hardware_set_gpu_temp_limit(
        &self,
        plugin_id: &str,
        lease_id: &str,
        celsius: i32,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        #[cfg(windows)]
        {
            let l2 = self.l2.clone();
            let broker = self.broker.clone();
            let plugin_id = plugin_id.to_owned();
            let lease_id = lease_id.to_owned();
            Box::pin(async move {
                use mijia_hardware_broker::protocol::v3::HardwareTargetV3;
                let (_bus, phys, _epoch) = l2
                    .verify_lease(&plugin_id, &lease_id)
                    .map_err(|(code, msg)| BackendError::new(code, msg))?;
                let device = l2
                    .resolve_gpu_device(&phys)
                    .ok_or_else(|| BackendError::new("DEVICE_NOT_FOUND", "未找到对应物理 GPU 设备。"))?;
                broker
                    .write(
                        &plugin_id,
                        &lease_id,
                        HardwareTargetV3::GpuTempLimit { device },
                        Value::from(celsius),
                    )
                    .await
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (plugin_id, lease_id, celsius);
            Box::pin(async {
                Err(BackendError::new(
                    "DRIVER_UNAVAILABLE",
                    "当前平台不支持 L2 硬件控制代理。",
                ))
            })
        }
    }

    fn hardware_set_gpu_fan(
        &self,
        plugin_id: &str,
        lease_id: &str,
        fan: u8,
        mode: &str,
        percent: Option<i32>,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        #[cfg(windows)]
        {
            let l2 = self.l2.clone();
            let broker = self.broker.clone();
            let plugin_id = plugin_id.to_owned();
            let lease_id = lease_id.to_owned();
            let mode = mode.to_owned();
            Box::pin(async move {
                use mijia_hardware_broker::{
                    gpu::GpuFanControl,
                    protocol::v3::HardwareTargetV3,
                };
                if fan > 15 {
                    return Err(BackendError::new("INVALID_PARAMS", "无效的风扇索引。"));
                }
                let (_bus, phys, _epoch) = l2
                    .verify_lease(&plugin_id, &lease_id)
                    .map_err(|(code, msg)| BackendError::new(code, msg))?;
                let device = l2
                    .resolve_gpu_device(&phys)
                    .ok_or_else(|| BackendError::new("DEVICE_NOT_FOUND", "未找到对应物理 GPU 设备。"))?;
                let (control, val) = match mode.as_str() {
                    "auto" => (GpuFanControl::FanMode, 0),
                    "manual" => {
                        let pct = percent.ok_or_else(|| {
                            BackendError::new("INVALID_PARAMS", "手动风扇必须提供转速百分比。")
                        })?;
                        if !(1..=100).contains(&pct) {
                            return Err(BackendError::new(
                                "OUT_OF_BOUNDS",
                                "目标风扇转速必须在 1–100% 之间。",
                            ));
                        }
                        (GpuFanControl::FanTargetPercent, pct)
                    }
                    _ => {
                        return Err(BackendError::new(
                            "INVALID_PARAMS",
                            "mode 必须为 auto 或 manual。",
                        ));
                    }
                };
                broker
                    .write(
                        &plugin_id,
                        &lease_id,
                        HardwareTargetV3::GpuFan {
                            device,
                            fan,
                            control,
                        },
                        Value::from(val),
                    )
                    .await
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (plugin_id, lease_id, fan, mode, percent);
            Box::pin(async {
                Err(BackendError::new(
                    "DRIVER_UNAVAILABLE",
                    "当前平台不支持 L2 硬件控制代理。",
                ))
            })
        }
    }

    fn hardware_set_motherboard_pwm(
        &self,
        plugin_id: &str,
        lease_id: &str,
        chip_id: &str,
        channel: u8,
        percent: i32,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        #[cfg(windows)]
        {
            let broker = self.broker.clone();
            let plugin_id = plugin_id.to_owned();
            let lease_id = lease_id.to_owned();
            let chip_id = chip_id.to_owned();
            Box::pin(async move {
                use mijia_hardware_broker::protocol::v3::HardwareTargetV3;
                if !(0..=100).contains(&percent) || channel > 31 || chip_id.is_empty() {
                    return Err(BackendError::new("OUT_OF_BOUNDS", "主板 PWM 参数超出安全范围。"));
                }
                broker
                    .write(
                        &plugin_id,
                        &lease_id,
                        HardwareTargetV3::MotherboardPwm { chip_id, channel },
                        Value::from(percent),
                    )
                    .await
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (plugin_id, lease_id, chip_id, channel, percent);
            Box::pin(async {
                Err(BackendError::new(
                    "DRIVER_UNAVAILABLE",
                    "当前平台不支持 L2 硬件控制代理。",
                ))
            })
        }
    }

    fn hardware_wmi_write(
        &self,
        plugin_id: &str,
        lease_id: &str,
        namespace: &str,
        channel: &str,
        value: Value,
    ) -> BoxFuture<'_, Result<HardwareWriteOutcome, BackendError>> {
        #[cfg(windows)]
        {
            let broker = self.broker.clone();
            let plugin_id = plugin_id.to_owned();
            let lease_id = lease_id.to_owned();
            let namespace = namespace.to_owned();
            let channel = channel.to_owned();
            Box::pin(async move {
                use mijia_hardware_broker::protocol::v3::HardwareTargetV3;
                if namespace.is_empty() || channel.is_empty() {
                    return Err(BackendError::new("INVALID_PARAMS", "无效的 WMI 通道参数。"));
                }
                broker
                    .write(
                        &plugin_id,
                        &lease_id,
                        HardwareTargetV3::WmiChannel { namespace, channel },
                        value,
                    )
                    .await
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (plugin_id, lease_id, namespace, channel, value);
            Box::pin(async {
                Err(BackendError::new(
                    "DRIVER_UNAVAILABLE",
                    "当前平台不支持 L2 硬件控制代理。",
                ))
            })
        }
    }

    fn hardware_release_all_for_plugin(&self, plugin_id: &str) -> BoxFuture<'_, ()> {
        #[cfg(windows)]
        {
            let broker = self.broker.clone();
            let plugin_id = plugin_id.to_owned();
            Box::pin(async move {
                broker.release_all_for_plugin(&plugin_id).await;
            })
        }
        #[cfg(not(windows))]
        {
            let l2 = self.l2.clone();
            let plugin_id = plugin_id.to_owned();
            Box::pin(async move {
                let _ = l2.release_all_for_plugin(&plugin_id);
            })
        }
    }

    fn shutdown(&self) -> BoxFuture<'_, ()> {
        #[cfg(windows)]
        {
            let broker = self.broker.clone();
            Box::pin(async move {
                broker.shutdown().await;
            })
        }
        #[cfg(not(windows))]
        {
            Box::pin(async {})
        }
    }
}

#[cfg(all(feature = "desktop", windows))]
mod native_ble {
    use super::{BackendError, BleNotifyCallback};
    use std::{
        collections::HashMap,
        sync::{
            atomic::{AtomicU64, Ordering},
            Mutex,
        },
        time::Duration,
    };
    use windows::{
        core::{Ref, GUID, HSTRING},
        Devices::Bluetooth::{
            BluetoothCacheMode, BluetoothLEDevice,
            GenericAttributeProfile::{
                GattCharacteristic, GattClientCharacteristicConfigurationDescriptorValue,
                GattCommunicationStatus, GattDeviceService, GattOpenStatus, GattSession,
                GattSharingMode, GattValueChangedEventArgs, GattWriteOption,
            },
        },
        Foundation::TypedEventHandler,
        Storage::Streams::{DataReader, DataWriter},
    };

    /// Holds `GattSession` (`MaintainConnection = true`) and every opened `GattDeviceService`
    /// for the entire connection lifetime, preventing Windows BLE drivers from prematurely
    /// reclaiming services and silently dropping notifications.
    struct OpenConn {
        device: BluetoothLEDevice,
        session: Option<GattSession>,
        services: HashMap<String, GattDeviceService>,
        chars: HashMap<(String, String), GattCharacteristic>,
        paired: bool,
    }

    struct NotifySub {
        conn_id: String,
        characteristic: GattCharacteristic,
        token: i64,
    }

    #[derive(Default)]
    pub struct WinRtBleManager {
        next_id: AtomicU64,
        conns: Mutex<HashMap<String, OpenConn>>,
        subs: Mutex<HashMap<String, NotifySub>>,
    }

    fn parse_guid(uuid: &str) -> Result<GUID, BackendError> {
        let parsed = uuid::Uuid::parse_str(uuid)
            .map_err(|_| BackendError::new("INVALID_PARAMS", "无效的 BLE UUID。"))?;
        Ok(GUID::from_u128(parsed.as_u128()))
    }

    impl WinRtBleManager {
        pub async fn connect(&self, device_id: &str) -> Result<String, BackendError> {
            let op = BluetoothLEDevice::FromIdAsync(&HSTRING::from(device_id))
                .map_err(|_| BackendError::new("BLE_CONNECT_FAILED", "无法打开蓝牙设备。"))?;
            let device = tokio::time::timeout(Duration::from_secs(5), op)
                .await
                .map_err(|_| BackendError::new("BLE_TIMEOUT", "蓝牙连接超时。"))?
                .map_err(|_| BackendError::new("BLE_CONNECT_FAILED", "蓝牙连接失败。"))?;
            let (paired, session_op) = {
                let paired = device
                    .DeviceInformation()
                    .ok()
                    .and_then(|info| info.Pairing().ok())
                    .and_then(|p| p.IsPaired().ok())
                    .unwrap_or(false);
                let session_op = device
                    .BluetoothDeviceId()
                    .ok()
                    .and_then(|bid| GattSession::FromDeviceIdAsync(&bid).ok());
                (paired, session_op)
            };
            let session = if let Some(op) = session_op {
                match tokio::time::timeout(Duration::from_secs(3), op).await {
                    Ok(Ok(s)) => {
                        if s.CanMaintainConnection().unwrap_or(false) {
                            let _ = s.SetMaintainConnection(true);
                        }
                        Some(s)
                    }
                    _ => None,
                }
            } else {
                None
            };
            let id = format!("ble-{}", self.next_id.fetch_add(1, Ordering::Relaxed) + 1);
            self.conns.lock().unwrap().insert(
                id.clone(),
                OpenConn {
                    device,
                    session,
                    services: HashMap::new(),
                    chars: HashMap::new(),
                    paired,
                },
            );
            Ok(id)
        }

        async fn fetch_service(
            device: &BluetoothLEDevice,
            svc_guid: GUID,
            cache: BluetoothCacheMode,
        ) -> Result<GattDeviceService, BackendError> {
            let svc_op = device
                .GetGattServicesForUuidWithCacheModeAsync(svc_guid, cache)
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "无法查询 GATT 服务。"))?;
            let svcs = tokio::time::timeout(Duration::from_secs(5), svc_op)
                .await
                .map_err(|_| BackendError::new("BLE_TIMEOUT", "查询 GATT 服务超时。"))?
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "查询 GATT 服务失败。"))?;
            if svcs.Status().ok() != Some(GattCommunicationStatus::Success) {
                return Err(BackendError::new("BLE_GATT_ERROR", "未找到目标 GATT 服务。"));
            }
            let list = svcs
                .Services()
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "无法读取服务列表。"))?;
            if list.Size().unwrap_or(0) == 0 {
                return Err(BackendError::new("BLE_GATT_ERROR", "目标 GATT 服务不存在。"));
            }
            list.GetAt(0)
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "无法打开 GATT 服务。"))
        }

        async fn resolve_service(
            &self,
            conn_id: &str,
            svc: &str,
        ) -> Result<GattDeviceService, BackendError> {
            let (existing, device, paired) = {
                let guard = self.conns.lock().unwrap();
                let conn = guard
                    .get(conn_id)
                    .ok_or_else(|| BackendError::new("BLE_DISCONNECTED", "蓝牙连接不存在或已关闭。"))?;
                (
                    conn.services.get(svc).cloned(),
                    conn.device.clone(),
                    conn.paired,
                )
            };
            if let Some(service) = existing {
                return Ok(service);
            }
            let svc_guid = parse_guid(svc)?;
            let service = if paired {
                match Self::fetch_service(&device, svc_guid, BluetoothCacheMode::Cached).await {
                    Ok(s) => s,
                    Err(_) => {
                        Self::fetch_service(&device, svc_guid, BluetoothCacheMode::Uncached).await?
                    }
                }
            } else {
                Self::fetch_service(&device, svc_guid, BluetoothCacheMode::Uncached).await?
            };
            drop(device);
            let open_op = service
                .OpenAsync(GattSharingMode::SharedReadAndWrite)
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "无法打开 GATT 服务句柄。"))?;
            let open_status = tokio::time::timeout(Duration::from_secs(4), open_op)
                .await
                .map_err(|_| BackendError::new("BLE_TIMEOUT", "打开 GATT 服务超时。"))?
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "打开 GATT 服务失败。"))?;
            if !matches!(
                open_status,
                GattOpenStatus::Success | GattOpenStatus::AlreadyOpened
            ) {
                let _ = service.Close();
                return Err(BackendError::new("BLE_GATT_ERROR", "GATT 服务未获共享读写授权。"));
            }
            let mut guard = self.conns.lock().unwrap();
            let Some(conn) = guard.get_mut(conn_id) else {
                let _ = service.Close();
                return Err(BackendError::new("BLE_DISCONNECTED", "蓝牙连接已关闭。"));
            };
            let entry = conn
                .services
                .entry(svc.to_owned())
                .or_insert_with(|| service.clone())
                .clone();
            Ok(entry)
        }

        async fn resolve_char(
            &self,
            conn_id: &str,
            svc: &str,
            ch: &str,
        ) -> Result<GattCharacteristic, BackendError> {
            let (cached, paired) = {
                let guard = self.conns.lock().unwrap();
                let conn = guard
                    .get(conn_id)
                    .ok_or_else(|| BackendError::new("BLE_DISCONNECTED", "蓝牙连接不存在或已关闭。"))?;
                (
                    conn.chars.get(&(svc.to_owned(), ch.to_owned())).cloned(),
                    conn.paired,
                )
            };
            if let Some(found) = cached {
                return Ok(found);
            }
            let ch_guid = parse_guid(ch)?;
            let service = self.resolve_service(conn_id, svc).await?;
            let cache_mode = if paired {
                BluetoothCacheMode::Cached
            } else {
                BluetoothCacheMode::Uncached
            };
            let char_op = service
                .GetCharacteristicsForUuidWithCacheModeAsync(ch_guid, cache_mode)
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "无法查询特征值。"))?;
            drop(service);
            let chars = tokio::time::timeout(Duration::from_secs(5), char_op)
                .await
                .map_err(|_| BackendError::new("BLE_TIMEOUT", "查询特征值超时。"))?
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "查询特征值失败。"))?;
            if chars.Status().ok() != Some(GattCommunicationStatus::Success) {
                return Err(BackendError::new("BLE_GATT_ERROR", "未找到目标 GATT 特征值。"));
            }
            let clist = chars
                .Characteristics()
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "无法读取特征值列表。"))?;
            if clist.Size().unwrap_or(0) == 0 {
                return Err(BackendError::new("BLE_GATT_ERROR", "目标 GATT 特征值不存在。"));
            }
            let characteristic = clist
                .GetAt(0)
                .map_err(|_| BackendError::new("BLE_GATT_ERROR", "无法打开 GATT 特征值。"))?;
            if let Some(conn) = self.conns.lock().unwrap().get_mut(conn_id) {
                conn.chars
                    .insert((svc.to_owned(), ch.to_owned()), characteristic.clone());
            }
            Ok(characteristic)
        }

        pub async fn read(
            &self,
            conn_id: &str,
            svc: &str,
            ch: &str,
        ) -> Result<Vec<u8>, BackendError> {
            let characteristic = self.resolve_char(conn_id, svc, ch).await?;
            let res = tokio::time::timeout(
                Duration::from_secs(4),
                characteristic
                    .ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)
                    .map_err(|_| BackendError::new("BLE_READ_FAILED", "BLE 读取启动失败。"))?,
            )
            .await
            .map_err(|_| BackendError::new("BLE_TIMEOUT", "BLE 读取超时。"))?
            .map_err(|_| BackendError::new("BLE_READ_FAILED", "BLE 读取失败。"))?;
            if res.Status().ok() != Some(GattCommunicationStatus::Success) {
                return Err(BackendError::new("BLE_READ_FAILED", "BLE 读取返回非成功状态。"));
            }
            let buf = res
                .Value()
                .map_err(|_| BackendError::new("BLE_READ_FAILED", "无法取得 BLE 缓冲。"))?;
            let len = buf.Length().unwrap_or(0) as usize;
            let reader = DataReader::FromBuffer(&buf)
                .map_err(|_| BackendError::new("BLE_READ_FAILED", "无法解析 BLE 缓冲。"))?;
            let mut out = vec![0u8; len];
            if len > 0 {
                reader
                    .ReadBytes(&mut out)
                    .map_err(|_| BackendError::new("BLE_READ_FAILED", "读取 BLE 字节失败。"))?;
            }
            Ok(out)
        }

        pub async fn write(
            &self,
            conn_id: &str,
            svc: &str,
            ch: &str,
            data: &[u8],
            without_response: bool,
        ) -> Result<(), BackendError> {
            let characteristic = self.resolve_char(conn_id, svc, ch).await?;
            let write_op = {
                let writer = DataWriter::new()
                    .map_err(|_| BackendError::new("BLE_WRITE_FAILED", "无法构建写入缓冲。"))?;
                writer
                    .WriteBytes(data)
                    .map_err(|_| BackendError::new("BLE_WRITE_FAILED", "无法填充写入字节。"))?;
                let buf = writer
                    .DetachBuffer()
                    .map_err(|_| BackendError::new("BLE_WRITE_FAILED", "无法分离写入缓冲。"))?;
                let option = if without_response {
                    GattWriteOption::WriteWithoutResponse
                } else {
                    GattWriteOption::WriteWithResponse
                };
                characteristic
                    .WriteValueWithOptionAsync(&buf, option)
                    .map_err(|_| BackendError::new("BLE_WRITE_FAILED", "BLE 写入启动失败。"))?
            };
            drop(characteristic);
            let status = tokio::time::timeout(Duration::from_secs(4), write_op)
                .await
                .map_err(|_| BackendError::new("BLE_TIMEOUT", "BLE 写入超时。"))?
                .map_err(|_| BackendError::new("BLE_WRITE_FAILED", "BLE 写入失败。"))?;
            if status != GattCommunicationStatus::Success {
                return Err(BackendError::new("BLE_WRITE_FAILED", "BLE 写入未获确认。"));
            }
            Ok(())
        }

        pub async fn subscribe_notify(
            &self,
            conn_id: &str,
            svc: &str,
            ch: &str,
            callback: BleNotifyCallback,
        ) -> Result<String, BackendError> {
            let characteristic = self.resolve_char(conn_id, svc, ch).await?;
            let (token, cccd_op) = {
                let handler =
                    TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(
                        move |_: Ref<'_, GattCharacteristic>,
                              args: Ref<'_, GattValueChangedEventArgs>| {
                            if let Some(args) = args.as_ref() {
                                if let Ok(buf) = args.CharacteristicValue() {
                                    if let Ok(len) = buf.Length() {
                                        if let Ok(reader) = DataReader::FromBuffer(&buf) {
                                            let mut bytes = vec![0u8; len as usize];
                                            if len == 0 || reader.ReadBytes(&mut bytes).is_ok() {
                                                callback(bytes);
                                            }
                                        }
                                    }
                                }
                            }
                            Ok(())
                        },
                    );
                let token = characteristic.ValueChanged(&handler).map_err(|_| {
                    BackendError::new("BLE_NOTIFY_FAILED", "注册 BLE 通知监听失败。")
                })?;
                let cccd_op = characteristic
                    .WriteClientCharacteristicConfigurationDescriptorAsync(
                        GattClientCharacteristicConfigurationDescriptorValue::Notify,
                    )
                    .map_err(|_| {
                        let _ = characteristic.RemoveValueChanged(token);
                        BackendError::new("BLE_NOTIFY_FAILED", "启用 CCCD Notify 失败。")
                    })?;
                (token, cccd_op)
            };
            let status = tokio::time::timeout(Duration::from_secs(4), cccd_op)
                .await
                .map_err(|_| {
                    let _ = characteristic.RemoveValueChanged(token);
                    BackendError::new("BLE_TIMEOUT", "启用 BLE 通知超时。")
                })?
                .map_err(|_| {
                    let _ = characteristic.RemoveValueChanged(token);
                    BackendError::new("BLE_NOTIFY_FAILED", "启用 BLE 通知失败。")
                })?;
            if status != GattCommunicationStatus::Success {
                let _ = characteristic.RemoveValueChanged(token);
                return Err(BackendError::new("BLE_NOTIFY_FAILED", "设备拒绝启用 BLE 通知。"));
            }
            let sub_id = format!("ble-sub-{}", self.next_id.fetch_add(1, Ordering::Relaxed) + 1);
            self.subs.lock().unwrap().insert(
                sub_id.clone(),
                NotifySub {
                    conn_id: conn_id.to_owned(),
                    characteristic,
                    token,
                },
            );
            Ok(sub_id)
        }

        pub async fn unsubscribe(&self, sub_id: &str) -> Result<(), BackendError> {
            let sub = self.subs.lock().unwrap().remove(sub_id);
            if let Some(sub) = sub {
                let _ = sub.characteristic.RemoveValueChanged(sub.token);
                if let Ok(op) = sub
                    .characteristic
                    .WriteClientCharacteristicConfigurationDescriptorAsync(
                        GattClientCharacteristicConfigurationDescriptorValue::None,
                    )
                {
                    let _ = tokio::time::timeout(Duration::from_secs(2), op).await;
                }
            }
            Ok(())
        }

        pub async fn close(&self, conn_id: &str) -> Result<(), BackendError> {
            let sub_ids: Vec<String> = self
                .subs
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, s)| s.conn_id == conn_id)
                .map(|(id, _)| id.clone())
                .collect();
            for id in sub_ids {
                let _ = self.unsubscribe(&id).await;
            }
            if let Some(mut conn) = self.conns.lock().unwrap().remove(conn_id) {
                conn.chars.clear();
                if let Some(session) = conn.session.take() {
                    let _ = session.SetMaintainConnection(false);
                    let _ = session.Close();
                }
                for service in conn.services.values() {
                    let _ = service.Close();
                }
                conn.services.clear();
                let _ = conn.device.Close();
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_hid_over_gatt_service_and_standard_hid_input_characteristics() {
        assert!(check_ble_target_allowed("1812", "fff1").is_err());
        assert!(check_ble_target_allowed("00001812-0000-1000-8000-00805f9b34fb", "fff1").is_err());
        for forbidden in ["2a22", "2a32", "2a33", "2a4a", "2a4b", "2a4c", "2a4d", "2a4e"] {
            assert!(
                check_ble_target_allowed("fff0", forbidden).is_err(),
                "expected {forbidden} to be blocked"
            );
            assert!(
                check_ble_target_allowed(
                    "0000fff0-0000-1000-8000-00805f9b34fb",
                    &format!("0000{forbidden}-0000-1000-8000-00805f9b34fb")
                )
                .is_err(),
                "expected 128-bit {forbidden} to be blocked"
            );
        }
        assert!(check_ble_target_allowed("fff0", "fff1").is_ok());
        assert!(check_ble_target_allowed(
            "0000fff0-0000-1000-8000-00805f9b34fb",
            "0000fff2-0000-1000-8000-00805f9b34fb"
        )
        .is_ok());
    }

    #[test]
    fn scoped_file_store_enforces_limits_extensions_ownership_and_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let sample = dir.path().join("firmware.bin");
        fs::write(&sample, b"0123456789ABCDEF").unwrap();

        let store = ScopedFileStore::default();
        // Reject oversized file
        let err_size = store
            .open_scoped("plugin.a", &sample, &[".bin".into()], 8)
            .unwrap_err();
        assert_eq!(err_size.code, "INVALID_PARAMS");

        // Reject wrong extension
        let err_ext = store
            .open_scoped("plugin.a", &sample, &[".json".into()], 1024)
            .unwrap_err();
        assert_eq!(err_ext.code, "INVALID_PARAMS");

        // Reject directory
        let err_dir = store
            .open_scoped("plugin.a", dir.path(), &[], 1024)
            .unwrap_err();
        assert_eq!(err_dir.code, "INVALID_PARAMS");

        // Valid open returns opaque handle & basename only (never raw path)
        let meta = store
            .open_scoped("plugin.a", &sample, &[".bin".into()], 1024)
            .unwrap();
        assert_eq!(meta.name, "firmware.bin");
        assert_eq!(meta.size, 16);
        assert_eq!(meta.mime, "application/octet-stream");
        assert!(meta.handle_id.starts_with("fh_"));

        // Owner reads chunk accurately
        assert_eq!(
            store.read_chunk("plugin.a", &meta.handle_id, 4, 6).unwrap(),
            b"456789"
        );
        // Cross-plugin read & close must fail with PERMISSION_DENIED
        assert_eq!(
            store
                .read_chunk("plugin.b", &meta.handle_id, 0, 4)
                .unwrap_err()
                .code,
            "PERMISSION_DENIED"
        );
        assert_eq!(
            store.close("plugin.b", &meta.handle_id).unwrap_err().code,
            "PERMISSION_DENIED"
        );

        // Cleanup releases all handles for plugin.a
        assert_eq!(store.active_count_for_plugin("plugin.a"), 1);
        assert_eq!(store.close_all_for_plugin("plugin.a"), 1);
        assert_eq!(store.active_count_for_plugin("plugin.a"), 0);
    }
}
