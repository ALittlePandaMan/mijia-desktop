mod automation;
mod bluetooth;
mod telemetry;
use mijia_plugin_contract::extensions;
mod actions;
mod assets;
mod device;
mod github;
mod gatt;
mod local_http;
mod serial;
mod package;
mod store;
mod system;
mod updates;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

/// Minimal shared transport re-exports for Plugin API v3 without rewriting legacy v2 flows.
pub(crate) mod shared_transports {
    use crate::error::Result;
    use crate::plugin_v3::transports::{
        BlePeripheralInfo, HidDeviceSummary, SerialPortSummary, TelemetryReading,
    };
    use mijia_plugin_contract::automation::{HostInfo, Metric};
    use std::collections::{BTreeMap, BTreeSet};
    use tokio_util::sync::CancellationToken;

    pub(crate) use super::system::{read_display_rates, set_display_rate};

    pub(crate) async fn ble_enumerate(
        cancel: &CancellationToken,
        discover_unpaired: bool,
    ) -> Vec<BlePeripheralInfo> {
        super::bluetooth::enumerate(cancel, discover_unpaired)
            .await
            .into_iter()
            .map(|p| BlePeripheralInfo {
                id: p.id,
                name: p.name,
                connected: p.connected,
                battery: p.battery,
                low_energy: p.low_energy,
                paired: p.paired,
            })
            .collect()
    }

    pub(crate) fn hid_enumerate() -> Result<Vec<HidDeviceSummary>> {
        #[cfg(windows)]
        {
            Ok(super::windows::enumerate()?
                .into_iter()
                .map(|device| HidDeviceSummary {
                    path: device.path,
                    vendor_id: device.selector.vendor_id,
                    product_id: device.selector.product_id,
                    usage_page: device.selector.usage_page,
                    usage: device.selector.usage,
                    product_name: device.selector.product_name,
                })
                .collect())
        }
        #[cfg(not(windows))]
        {
            Ok(Vec::new())
        }
    }

    pub(crate) async fn serial_enumerate(
        pairs: BTreeSet<(u16, u16)>,
        cancel: &CancellationToken,
    ) -> Vec<SerialPortSummary> {
        super::serial::enumerate(pairs, cancel)
            .await
            .into_iter()
            .map(|p| SerialPortSummary {
                id: p.id,
                vendor_id: p.vendor_id,
                product_id: p.product_id,
            })
            .collect()
    }

    pub(crate) fn telemetry_snapshot(metrics: &[&str]) -> BTreeMap<String, TelemetryReading> {
        let parsed: Vec<(String, Metric)> = metrics
            .iter()
            .filter_map(|name| {
                let metric: Metric = serde_json::from_value(serde_json::Value::String((*name).to_owned())).ok()?;
                Some(((*name).to_owned(), metric))
            })
            .collect();
        if parsed.is_empty() {
            return BTreeMap::new();
        }
        let metric_keys: Vec<Metric> = parsed.iter().map(|(_, m)| *m).collect();
        let samples = super::telemetry::snapshot(&metric_keys);
        let mut out = BTreeMap::new();
        for (name, metric) in parsed {
            if let Some(sample) = samples.get(&metric) {
                out.insert(
                    name.clone(),
                    TelemetryReading {
                        metric: name,
                        value: sample.value,
                        source: sample.source.to_owned(),
                    },
                );
            }
        }
        out
    }

    pub(crate) fn telemetry_host_info(key: &str) -> Option<String> {
        let info: HostInfo = serde_json::from_value(serde_json::Value::String(key.to_owned())).ok()?;
        super::telemetry::host_info(info)
    }
}

use crate::error::{AppError, Result};
use device::{cancelled, offline, Device, Native};
use github::Entry;
use package::{Kind, Manifest, Operation, Package, Probe, MAX_ZIP};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, OnceLock, Weak},
    time::{Duration, Instant},
};
use store::{InstallMode, Origin, Store};
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{Mutex as AsyncMutex, Semaphore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn invalid(message: &str) -> AppError {
    AppError::invalid(message)
}
fn storage_error() -> AppError {
    AppError::new("pluginStorage", "无法读取或保存插件。", true)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Preview {
    id: Uuid,
    manifest: Manifest,
    origin: Origin,
    confirmation: Option<String>,
    restricted_hid: bool,
    ble_gatt_write: bool,
    system_access: bool,
}
struct Candidate {
    id: Uuid,
    created: Instant,
    origin: Origin,
    package: Package,
    bytes: Vec<u8>,
    update: Option<updates::VersionPlan>,
    confirmation: Option<String>,
    risk_acknowledged: bool,
}
impl Candidate {
    fn verify_confirmation(&self, input: Option<&str>) -> Result<()> {
        if self.confirmation.as_deref().is_some_and(|expected| {
            !self.risk_acknowledged || input != Some(expected)
        }) {
            return Err(invalid("请阅读风险提示并输入完整的确认文本。"));
        }
        Ok(())
    }
}
enum PreviewPolicy {
    Direct,
    Catalog(Entry),
    Update(updates::VersionPlan),
}
struct Endpoint {
    id: Uuid,
    card_id: String,
    plugin_id: String,
    model_id: String,
    digest: String,
    device: ConnectedDevice,
    send: bool,
    cancel: CancellationToken,
    lock: Arc<AsyncMutex<()>>,
    gatt: Option<Arc<gatt::Connection>>,
    automation: HashMap<String, CancellationToken>,
    broker: Option<system::Broker>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EndpointView {
    id: Uuid,
    card_id: String,
    plugin_id: String,
    model_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_product_name: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    bluetooth: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    system_broker: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_access: Option<system::ControlAccess>,
}

pub(crate) use crate::widget_layout::PERIPHERAL_CARD_PREFIX;
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PeripheralCard {
    #[serde(skip_serializing_if="Option::is_none")]
    pub artwork:Option<AssetRef>,
    pub id: String,
    pub plugin_id: String,
    pub model_id: String,
    pub name: String,
    pub connection: PeripheralConnection,
    pub has_battery: bool,
    pub battery: Option<f64>,
}

#[derive(Clone,Debug,Deserialize,Serialize,Eq,PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct AssetRef {
    id: String,
    digest: String,
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    artwork_size: Option<mijia_plugin_contract::extensions::ArtworkSize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PeripheralConnection {
    Reading,
    Connected,
    Disconnected,
}

struct PeripheralCardTarget {
    card: PeripheralCard,
    session: Uuid,
    endpoint: Uuid,
    connection_control: Option<String>,
    expected:Option<Value>, battery_control:Option<String>,
}

fn peripheral_card_id(plugin: &str, model: &str, device: &ConnectedDevice) -> String {
    let identity = serde_json::to_vec(&(plugin, model, device.path())).expect("serializable device identity");
    format!("{PERIPHERAL_CARD_PREFIX}{}", github::sha256(&identity))
}

#[derive(Clone)]
enum ConnectedDevice {
    Hid(Device),
    Bluetooth(bluetooth::Peripheral),
    Gatt(bluetooth::Peripheral, String),
    System(system::Identity),
    LocalHttp(local_http::Target),
    Serial(serial::Port),
}

impl ConnectedDevice {
    fn product_name(&self, view: Option<&mijia_plugin_contract::extensions::DeviceView>) -> Option<String> {
        let Self::System(identity) = self else { return None; };
        if view?.system_product_name != Some(true) {
            return None;
        }
        [&identity.version, &identity.family].into_iter().find_map(|candidate| {
            if !mijia_plugin_contract::package::label(candidate, 112) {
                return None;
            }
            let candidate = candidate.trim();
            let product = candidate.split_once(' ')
                .filter(|(manufacturer, _)| manufacturer.eq_ignore_ascii_case(identity.manufacturer.trim()))
                .map_or(candidate, |(_, product)| product.trim());
            if !mijia_plugin_contract::package::label(product, 96)
                || [identity.model.trim(), identity.manufacturer.trim(), "Default string",
                    "System Product Name", "To be filled by O.E.M.", "Unknown", "Not Applicable"]
                    .iter().any(|placeholder| product.eq_ignore_ascii_case(placeholder)) {
                return None;
            }
            Some(product.to_owned())
        })
    }

    fn path(&self) -> &str {
        match self {
            Self::Hid(device) => &device.path,
            Self::LocalHttp(target) => &target.key,
            Self::Serial(port) => &port.id,
            Self::System(_) => "@local-system",
            Self::Bluetooth(device) | Self::Gatt(device, _) => &device.id,
        }
    }

    fn matches(&self, model: &package::Model) -> bool {
        match self {
            Self::Hid(device) => model
                .interfaces
                .iter()
                .any(|rule| rule.matches(&device.selector)),
            Self::Serial(port) => model.serial.as_ref().is_some_and(|serial| port.matches(serial)),
            Self::LocalHttp(target) => model.id == target.model && model.local_http.is_some(),
            Self::System(identity) => model.system.as_ref().is_some_and(|system| system.matches(identity)),
            Self::Gatt(device, service) => model.ble_gatt.as_ref().is_some_and(|gatt| {
                &gatt.service_uuid == service && gatt.matches(&device.name, device.paired)
            }),
            Self::Bluetooth(device) => device.paired && model
                .bluetooth_names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&device.name)),
        }
    }

    fn same_identity(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Hid(a), Self::Hid(b)) => a.path == b.path && a.selector == b.selector,
            (Self::Bluetooth(a), Self::Bluetooth(b)) => a.id == b.id && a.name == b.name,
            (Self::System(a), Self::System(b)) => a == b,
            (Self::LocalHttp(a), Self::LocalHttp(b)) => a == b,
            (Self::Serial(a), Self::Serial(b)) => a == b,
            (Self::Gatt(a, service_a), Self::Gatt(b, service_b)) =>
                a.id == b.id && a.name == b.name && a.paired == b.paired && service_a == service_b,
            _ => false,
        }
    }
}
type DeviceLock = AsyncMutex<()>;
type ProbeResults = HashMap<(String, String), (String, Option<String>)>;

struct ProbeJob {
    plugin_id: String,
    source: Origin,
    device: Device,
    rule: Probe,
    cancel: CancellationToken,
    lock: Arc<DeviceLock>,
}

struct Page {
    token: Uuid,
    last_pin_scan:Option<Instant>,
    cancel: CancellationToken,
    endpoints: HashMap<Uuid, Endpoint>,
    candidate: Option<Candidate>,
    catalog: Vec<Entry>,
    history: Option<updates::History>,
    catalog_history: Option<(Entry, Vec<github::Version>)>,
    scan_ticket: u64,
    preview_ticket: u64,
    device_locks: HashMap<String, Weak<DeviceLock>>,
    probe_scopes: HashMap<String, CancellationToken>,
}
impl Page {
    fn new(token: Uuid) -> Self {
        Self {
            token,
            last_pin_scan:None,
            cancel: CancellationToken::new(),
            endpoints: HashMap::new(),
            candidate: None,
            catalog: github::bundled_catalog(),
            history: None,
            catalog_history: None,
            scan_ticket: 0,
            preview_ticket: 0,
            device_locks: HashMap::new(),
            probe_scopes: HashMap::new(),
        }
    }
    fn replace_session(&mut self, token:Uuid){
        let mut next=Self::new(token);
        next.device_locks=std::mem::take(&mut self.device_locks);
        next.endpoints=std::mem::take(&mut self.endpoints);
        for endpoint in next.endpoints.values_mut(){
            endpoint.cancel.cancel();
            endpoint.automation.clear();
            endpoint.broker=None;
            endpoint.gatt = endpoint.gatt.take().map(|_| Arc::default());
            endpoint.cancel=next.cancel.child_token();
        }
        next.last_pin_scan=self.last_pin_scan;
        *self=next;
    }
    fn device_lock(&mut self, path: &str) -> Arc<DeviceLock> {
        if let Some(lock) = self.device_locks.get(path).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(AsyncMutex::new(()));
        self.device_locks.insert(path.into(), Arc::downgrade(&lock));
        lock
    }

    fn probe_jobs(&mut self, store: &Store, hardware: &[Device]) -> Vec<ProbeJob> {
        let mut jobs = Vec::new();
        for (manifest, source) in store
            .enabled()
            .filter(|(manifest, _)| !manifest.probes.is_empty())
        {
            let cancel = self
                .probe_scopes
                .entry(manifest.id.clone())
                .or_insert_with(|| self.cancel.child_token())
                .clone();
            for device in hardware {
                let rule = manifest
                    .devices
                    .iter()
                    .find(|model| {
                        model
                            .interfaces
                            .iter()
                            .any(|rule| rule.matches(&device.selector))
                    })
                    .and_then(|model| model.probe.as_deref())
                    .and_then(|id| manifest.probes.iter().find(|probe| probe.id == id));
                if let Some(rule) = rule {
                    jobs.push(ProbeJob {
                        plugin_id: manifest.id.clone(),
                        source: source.clone(),
                        device: device.clone(),
                        rule: rule.clone(),
                        cancel: cancel.clone(),
                        lock: self.device_lock(&device.path),
                    });
                }
            }
        }
        jobs
    }

    fn reconcile(
        &mut self,
        store: &Store,
        hardware: &[ConnectedDevice],
        identified: &ProbeResults,
    ) -> Vec<EndpointView> {
        let mut old = std::mem::take(&mut self.endpoints);
        let mut endpoints = BTreeMap::new();
        let mut unique = HashSet::new();
        let enabled = store.enabled().collect::<Vec<_>>();
        for device in hardware {
            let path = device.path();
            let bluetooth = matches!(device, ConnectedDevice::Bluetooth(_));
            for &(manifest, origin) in &enabled {
                if matches!(device, ConnectedDevice::LocalHttp(target) if target.plugin != manifest.id) {
                    continue;
                }
                for model in &manifest.devices {
                    if !device.matches(model) {
                        continue;
                    }
                    let (system_broker, system_access) = if let ConnectedDevice::System(identity) = device {
                        let Some(profile) = &model.system else { continue; };
                        (!system::broker_targets(profile, identity).is_empty(), Some(system::ControlAccess::for_model(profile, model, identity)))
                    } else { (false, None) };
                    let previous = old
                        .iter()
                        .find(|(_, e)| {
                            e.plugin_id == manifest.id
                                && e.model_id == model.id
                                && e.digest == origin.digest()
                                && device.same_identity(&e.device)
                        })
                        .map(|(id, _)| *id);
                    if matches!(device, ConnectedDevice::Hid(_)) && model.probe.is_some() {
                        let Some((digest, result)) =
                            identified.get(&(manifest.id.clone(), path.to_owned()))
                        else {
                            continue;
                        };
                        if digest != origin.digest()
                            || match result {
                                Some(id) => id != &model.id,
                                None => previous.is_none(),
                            }
                        {
                            continue;
                        }
                    }
                    let separate_system_model = matches!(device, ConnectedDevice::System(_));
                    if !unique.insert((&manifest.id, path, separate_system_model.then_some(model.id.as_str()))) {
                        continue;
                    }
                    let mut endpoint =
                        previous
                            .and_then(|id| old.remove(&id))
                            .unwrap_or_else(|| Endpoint {
                                id: Uuid::new_v4(),
                                card_id: peripheral_card_id(&manifest.id, &model.id, device),
                                plugin_id: manifest.id.clone(),
                                model_id: model.id.clone(),
                                digest: origin.digest().into(),
                                device: device.clone(),
                                send: match device {
                                    ConnectedDevice::Hid(_) => model.reports.iter().any(|report| report.direction.sends()),
                                    ConnectedDevice::Gatt(_, _) => model.ble_gatt.as_ref().is_some_and(|gatt| gatt.writes()),
                                    ConnectedDevice::Bluetooth(_) => false,
                                    ConnectedDevice::System(_) => true,
                                    ConnectedDevice::Serial(_) => model.serial.as_ref()
                                        .is_some_and(|serial| serial.channels.values().any(|channel| {
                                            channel.direction == mijia_plugin_contract::serial::Direction::Write
                                        })),
                                    ConnectedDevice::LocalHttp(_) => model.local_http.as_ref()
                                        .is_some_and(|http| http.channels.values().any(|channel| channel.operation == Operation::Write)),
                                },
                                cancel: CancellationToken::new(),
                                lock: self.device_lock(match device {
                                    ConnectedDevice::LocalHttp(target) => target.origin.as_str(),
                                    _ => path,
                                }),
                                gatt: matches!(device, ConnectedDevice::Gatt(..)).then(Arc::default),
                                automation: HashMap::new(),
                                broker: None,
                            });
                    endpoint.device = device.clone();
                    endpoints.insert(
                        (manifest.id.clone(), model.id.clone(), path.to_owned()),
                        EndpointView {
                            id: endpoint.id,
                            card_id: endpoint.card_id.clone(),
                            plugin_id: endpoint.plugin_id.clone(),
                            model_id: endpoint.model_id.clone(),
                            system_product_name: device.product_name(manifest.extensions.views.get(&model.id)),
                            bluetooth,
                            system_broker,
                            system_access,
                        },
                    );
                    self.endpoints.insert(endpoint.id, endpoint);
                    if !separate_system_model { break; }
                }
            }
        }
        for removed in old.into_values() {
            removed.cancel.cancel();
        }
        self.device_locks.retain(|_, lock| lock.strong_count() > 0);
        endpoints.into_values().collect()
    }
    fn forget_plugin(&mut self, id: &str) {
        self.scan_ticket += 1;
        if let Some(probe) = self.probe_scopes.remove(id) {
            probe.cancel();
        }
        self.endpoints.retain(|_, endpoint| {
            if endpoint.plugin_id != id {
                return true;
            }
            endpoint.cancel.cancel();
            false
        });
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        self.cancel.cancel();
        for endpoint in self.endpoints.values() {
            endpoint.cancel.cancel();
        }
    }
}

struct Inner {
    store: Option<Store>,
    page: Option<Page>,
}
pub(crate) struct PluginHost {
    root: PathBuf,
    client: OnceLock<Result<reqwest::Client>>,
    inner: Mutex<Inner>,
    workers: Semaphore,
    #[cfg(windows)]
    device_changes: OnceLock<Option<windows::DeviceChanges>>,
}
impl PluginHost {
    pub(crate) fn peripheral_card(&self, id: &str) -> Option<PeripheralCard> {
        self.peripheral_card_target(id).map(|target| target.card)
    }

    fn peripheral_card_target(&self, id: &str) -> Option<PeripheralCardTarget> {
        let inner = self.state().ok()?;
        let page = inner.page.as_ref()?;
        let endpoint = page.endpoints.values().find(|endpoint| endpoint.card_id == id)?;
        let store = inner.store.as_ref()?;
        let slot = store.slot(&endpoint.plugin_id)?;
        if !slot.enabled || slot.current.digest() != endpoint.digest {
            return None;
        }
        let model = store.manifest(&endpoint.plugin_id)?.devices.iter().find(|model| model.id == endpoint.model_id)?;
        let view = store.manifest(&endpoint.plugin_id)?.extensions.views.get(&model.id);
        let (link, expected, battery_control) = if matches!(&endpoint.device, ConnectedDevice::Bluetooth(_)) {
            (Some("connection".into()), Some("在线".into()), Some("battery".into()))
        } else {
            (view.and_then(|v| v.connection.clone()), view.and_then(|v| v.online.clone()),
                view.and_then(|v| v.battery.clone()))
        };
        let has_battery = battery_control.is_some();
        let connection_control = link.or_else(|| battery_control.clone())
            .or_else(|| model.controls.first().map(|control| control.id.clone()));
        let connection = if connection_control.is_some() { PeripheralConnection::Reading } else { PeripheralConnection::Connected };
        Some(PeripheralCardTarget {
            card: PeripheralCard {
                artwork: view.and_then(|v| Some(AssetRef {
                    id: endpoint.plugin_id.clone(),
                    digest: endpoint.digest.clone(),
                    path: v.image.clone()?,
                    artwork_size: v.artwork_size,
                })),
                id: id.to_owned(), plugin_id: endpoint.plugin_id.clone(), model_id: endpoint.model_id.clone(),
                name: endpoint.device.product_name(view).unwrap_or_else(|| model.name.clone()), connection, has_battery, battery: None,
            },
            session: page.token, endpoint: endpoint.id, connection_control, expected, battery_control,
        })
    }

    pub(crate) async fn read_peripheral_card(&self, id: &str) -> Option<PeripheralCard> {
        if self.peripheral_card_target(id).is_none(){
            let token={
                let mut inner=self.loaded().ok()?;
                let page=inner.page.get_or_insert_with(||Page::new(Uuid::new_v4()));
                if page.last_pin_scan.is_some_and(|at|at.elapsed()<Duration::from_secs(10)){return None;}
                page.last_pin_scan=Some(Instant::now());page.token
            };
            Box::pin(self.scan(token)).await.ok()?;
        }
        let PeripheralCardTarget {mut card, session, endpoint, connection_control, expected, battery_control} = self.peripheral_card_target(id)?;
        let read = |control: String| async move {
            Box::pin(self.control(session, endpoint, control, None, Operation::Read))
                .await.ok().flatten().and_then(device::ControlResult::into_observed).map(|reading| reading.value)
        };
        if let Some(control) = connection_control {
            let battery_only = battery_control.as_ref()==Some(&control);
            let observation = read(control).await;
            let connected = observation.as_ref().is_some_and(|value| {
                expected.as_ref().map_or(!value.is_null(),|online|value==online)
            });
            card.connection = if connected {
                PeripheralConnection::Connected
            } else {
                PeripheralConnection::Disconnected
            };
            if card.connection == PeripheralConnection::Connected && card.has_battery {
                let battery = if battery_only { observation } else { read(battery_control?).await };
                card.battery = battery.and_then(|value| value.as_f64()).filter(|value| (0.0..=100.0).contains(value));
            }
        }
        let current = self.peripheral_card_target(id)?;
        (current.session == session && current.endpoint == endpoint).then_some(card)
    }
    pub(crate) fn install(app: &AppHandle) -> Result<()> {
        #[cfg(windows)]
        if let Some(subscription) = automation::PowerSignals::register() {
            app.manage(subscription);
        }
        let root = app
            .path()
            .app_local_data_dir()
            .map_err(|_| storage_error())?
            .join("plugins-v1");
        app.manage(Self {
            root,
            client: OnceLock::new(),
            inner: Mutex::new(Inner {
                store: None,
                page: None,
            }),
            workers: Semaphore::new(4),
            #[cfg(windows)]
            device_changes: OnceLock::new(),
        });
        Ok(())
    }
    pub(crate) fn reset(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.page = None;
        }
    }
    fn client(&self) -> Result<&reqwest::Client> {
        self.client
            .get_or_init(github::client)
            .as_ref()
            .map_err(Clone::clone)
    }
    fn state(&self) -> Result<MutexGuard<'_, Inner>> {
        self.inner.lock().map_err(|_| storage_error())
    }
    fn loaded(&self) -> Result<MutexGuard<'_, Inner>> {
        let mut inner = self.state()?;
        if inner.store.is_none() {
            inner.store = Some(Store::open(self.root.clone())?);
        }
        Ok(inner)
    }
    fn inventory(&self) -> Result<Value> {
        let inner = self.loaded()?;
        reply(inner.store.as_ref().unwrap().list())
    }
    fn open(&self, session: Uuid) -> Result<Value> {
        let mut inner = self.loaded()?;
        let page=inner.page.get_or_insert_with(||Page::new(session));
        if page.token!=session{page.replace_session(session);}
        reply(inner.store.as_ref().unwrap().list())
    }
    fn reserve_preview(&self, session: Uuid) -> Result<u64> {
        let mut inner = self.state()?;
        let (page, _) = scoped(&mut inner, session)?;
        page.preview_ticket += 1;
        page.candidate = None;
        Ok(page.preview_ticket)
    }
    async fn preview(
        &self,
        session: Uuid,
        ticket: u64,
        bytes: Vec<u8>,
        mut origin: Origin,
        policy: PreviewPolicy,
    ) -> Result<Value> {
        let permit = self.workers.acquire().await.map_err(|_| cancelled())?;
        let (bytes, package) = blocking(move || {
            let package = package::parse(&bytes)?;
            Ok((bytes, package))
        })
        .await?;
        drop(permit);
        let (update, selected) = match policy {
            PreviewPolicy::Direct => (None, None),
            PreviewPolicy::Catalog(entry) => {
                if entry.id != package.manifest.id || entry.version != package.manifest.version {
                    return Err(invalid("插件清单与目录条目不一致。"));
                }
                let trusted = matches!(&origin, Origin::GitHub { source } if source.curated);
                (None, trusted.then_some(entry))
            }
            PreviewPolicy::Update(plan) => {
                plan.verify_package(&package.manifest, &origin)?;
                let entry = plan.catalog_pin.clone();
                (Some(plan), entry)
            }
        };
        let gatt_write = package.manifest.devices.iter().any(|model| {
            model.ble_gatt.as_ref().is_some_and(|gatt| gatt.writes())
        });
        let system_access = package.manifest.devices.iter().any(|model| model.system.is_some());
        let mut inner = self.state()?;
        let (page, store) = scoped(&mut inner, session)?;
        if page.preview_ticket != ticket {
            return Err(cancelled());
        }
        if let Some(plan) = &update {
            plan.verify_installed(store)?;
        }
        let bundled = github::bundled_catalog();
        let catalog = || page.catalog.iter().chain(&bundled);
        let manifest = &package.manifest;
        if let Origin::File { digest, verified_repo } = &mut origin {
            *verified_repo = verified_zip_publisher(manifest, digest, catalog());
        }
        let mode = update.as_ref().map_or(InstallMode::Default, updates::VersionPlan::mode);
        store.validate_install(manifest, &origin, mode)?;
        let restricted = manifest.devices.iter().any(|model| {
            model.interfaces.iter().any(package::Selector::restricted_collection)
        });
        let confirmation = installation_confirmation(manifest, &origin, selected.iter().chain(catalog()));
        let id = Uuid::new_v4();
        let preview = Preview {
            id,
            manifest: package.manifest.clone(),
            origin: origin.clone(),
            confirmation: confirmation.clone(),
            restricted_hid: restricted,
            ble_gatt_write: gatt_write,
            system_access,
        };
        page.candidate = Some(Candidate {
            id,
            created: Instant::now(),
            origin,
            package,
            bytes,
            update,
            confirmation,
            risk_acknowledged: false,
        });
        reply(preview)
    }
    async fn watch_devices(&self, session: Uuid, after: Option<u32>) -> Result<Value> {
        let cancel = {
            let mut inner = self.state()?;
            let (page, _) = scoped(&mut inner, session)?;
            page.cancel.clone()
        };
        #[cfg(windows)]
        if let Some(changes) = self
            .device_changes
            .get_or_init(windows::DeviceChanges::register)
        {
            let mut revision = changes.revision.clone();
            let changed = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(cancelled()),
                result = revision.wait_for(|latest| Some(*latest) != after) => result.map_err(|_| cancelled())?,
            };
            return reply(*changed);
        }
        let _ = (cancel, after);
        Ok(Value::Null)
    }
    async fn authorize_system(&self, session: Uuid, id: Uuid) -> Result<()> {
        let (serial, cancel, source, model_id, operations) = {
            let mut inner = self.state()?;
            let (page, store) = scoped(&mut inner, session)?;
            let endpoint = page.endpoints.get(&id).ok_or_else(cancelled)?;
            let ConnectedDevice::System(machine) = &endpoint.device else { return Err(cancelled()); };
            let source = store.slot(&endpoint.plugin_id)
                .filter(|slot| slot.enabled && slot.current.digest() == endpoint.digest)
                .ok_or_else(cancelled)?.current.clone();
            let system = store.manifest(&endpoint.plugin_id)
                .and_then(|manifest| manifest.devices.iter().find(|model| model.id==endpoint.model_id))
                .and_then(|model| model.system.as_ref()).ok_or_else(cancelled)?;
            let operations = system::broker_targets(system, machine);
            if operations.is_empty() { return Err(cancelled()); }
            (endpoint.lock.clone(), endpoint.cancel.clone(), source, endpoint.model_id.clone(), operations)
        };
        let _serial = tokio::select! { biased; _ = cancel.cancelled()=>return Err(cancelled()), serial=serial.lock()=>serial };
        let epoch = automation::power_epoch();
        let digest = source.digest().to_owned();
        let root = self.root.clone();
        let package_source = source.clone();
        let package = blocking(move || package::verified_bytes(&root, &package_source)).await?;
        let broker = Box::pin(system::connect_broker(operations, digest, model_id, package, &cancel)).await?;
        if epoch != automation::power_epoch() { return Err(cancelled()); }
        let mut inner = self.state()?;
        let (page,_) = scoped(&mut inner,session)?;
        let endpoint = page.endpoints.get_mut(&id)
            .filter(|endpoint| !cancel.is_cancelled() && endpoint.digest==source.digest()).ok_or_else(cancelled)?;
        system::revoke(endpoint.broker.replace(broker));
        Ok(())
    }

    async fn scan(&self, session: Uuid) -> Result<Value> {
        let (ticket, bluetooth_enabled, profiles, system_profiles, serial_pairs, cancel) = {
            let mut inner = self.state()?;
            let (page, store) = scoped(&mut inner, session)?;
            if !store.enabled().any(|(m,_)|!m.devices.is_empty()) {
                return reply(Vec::<EndpointView>::new());
            }
            page.scan_ticket += 1;
            let models = || store.enabled().flat_map(|(manifest, _)| &manifest.devices);
            let bluetooth_enabled = models().any(|model| !model.bluetooth_names.is_empty());
            let profiles = models().filter_map(|model| model.ble_gatt.clone()).collect::<Vec<_>>();
            let system_profiles = models().filter_map(|model| model.system.as_ref()).collect::<Vec<_>>();
            let classes = (!system_profiles.is_empty()).then(|| system_profiles.iter()
                .flat_map(|system| &system.selectors)
                .flat_map(|selector| &selector.required_wmi_classes)
                .cloned()
                .collect());
            let serial_pairs = models().filter_map(|model| model.serial.as_ref())
                .map(|port| (port.vendor_id, port.product_id)).collect();
            (page.scan_ticket, bluetooth_enabled, profiles, classes, serial_pairs, page.cancel.clone())
        };
        let hid = async {
            let _permit = self.workers.acquire().await.map_err(|_| cancelled())?;
            blocking(device::enumerate).await
        };
        let bluetooth = async {
            if !bluetooth_enabled && profiles.is_empty() { return Vec::new(); }
            let devices = bluetooth::enumerate(&cancel, profiles.iter().any(|profile| !profile.paired_only)).await;
            let mut wireless = Vec::new();
            let discovery = async {
                let mut seen = HashSet::new();
                for device in devices.iter().filter(|device| device.low_energy) {
                    for profile in profiles.iter().filter(|profile| profile.matches(&device.name, device.paired)) {
                        if seen.insert((&device.id, &profile.service_uuid))
                            && gatt::Native::supports(device, profile, &cancel).await
                        {
                            wireless.push(ConnectedDevice::Gatt(device.clone(), profile.service_uuid.clone()));
                        }
                    }
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(4), discovery).await;
            if bluetooth_enabled {
                wireless.extend(devices.into_iter().filter(|device| device.paired).map(ConnectedDevice::Bluetooth));
            }
            wireless
        };
        let system = async {
            let classes = system_profiles?;
            let cancel = cancel.clone();
            let _permit = self.workers.acquire().await.ok()?;
            blocking(move || Ok(system::identity(classes, &cancel))).await.ok().flatten().map(ConnectedDevice::System)
        };
        let (hardware, wireless, system, ports) = tokio::join!(
            hid, Box::pin(bluetooth), Box::pin(system), Box::pin(serial::enumerate(serial_pairs, &cancel)),
        );
        let hardware = hardware?;
        let jobs = {
            let mut inner = self.state()?;
            let (page, store) = scoped(&mut inner, session)?;
            if page.scan_ticket != ticket {
                return Err(cancelled());
            }
            page.probe_jobs(store, &hardware)
        };
        let mut identified = ProbeResults::new();
        // Keep distinct receivers independent while sharing each path's lock with controls.
        let mut jobs = jobs.into_iter().peekable();
        while jobs.peek().is_some() {
            let probe = |job: Option<ProbeJob>| async move {
                let job = job?;
                let key = (job.plugin_id.clone(), job.device.path.clone());
                let digest = job.source.digest().to_owned();
                Some((key, (digest, self.probe(job).await.ok())))
            };
            let (a, b, c, d) = tokio::join!(
                probe(jobs.next()),
                probe(jobs.next()),
                probe(jobs.next()),
                probe(jobs.next())
            );
            identified.extend([a, b, c, d].into_iter().flatten());
        }
        let mut inner = self.state()?;
        let (page, store) = scoped(&mut inner, session)?;
        if page.scan_ticket != ticket {
            return Err(cancelled());
        }
        let detected = hardware
            .into_iter()
            .map(ConnectedDevice::Hid)
            .chain(wireless)
            .chain(system)
            .chain(ports.into_iter().map(ConnectedDevice::Serial))
            .chain(store.enabled().flat_map(|(manifest, _)| {
                let settings = store.settings(&manifest.id);
                manifest.devices.iter().filter_map(move |model| {
                    let binding = model.local_http.as_ref()?;
                    let address = settings.get(&binding.address_setting)?.as_str()?;
                    let origin = mijia_plugin_contract::local_http::origin(address)?;
                    Some(ConnectedDevice::LocalHttp(local_http::Target {
                        plugin: manifest.id.clone(),
                        model: model.id.clone(),
                        key: format!("@local-http:{}", model.id),
                        origin,
                    }))
                })
            }))
            .collect::<Vec<_>>();
        reply(page.reconcile(store, &detected, &identified))
    }

    async fn probe(&self, job: ProbeJob) -> Result<String> {
        let ProbeJob {
            plugin_id: _,
            source,
            device,
            rule,
            cancel,
            lock,
        } = job;
        let _serial = tokio::select! { biased; _ = cancel.cancelled() => return Err(cancelled()), guard = lock.lock() => guard };
        let _worker = tokio::select! { biased; _ = cancel.cancelled() => return Err(cancelled()), guard = self.workers.acquire() => guard.map_err(|_| cancelled())? };
        let root = self.root.clone();
        blocking(move || {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            let adapter = package::adapter_at(&root, &source)?;
            let send = rule.reports.iter().any(|report| report.direction.sends());
            let mut native = Native::open(&device, send)?;
            device::identify(&mut native, &adapter, &rule, &cancel)
        })
        .await
    }
    async fn control(
        &self,
        session: Uuid,
        device_id: Uuid,
        control_id: String,
        value: Option<Value>,
        operation: Operation,
    ) -> Result<Option<device::ControlResult>> {
        let (endpoint, lock, model, source) = {
            let mut inner = self.state()?;
            let (page, store) = scoped(&mut inner, session)?;
            let endpoint = page.endpoints.get_mut(&device_id).ok_or_else(cancelled)?;
            let source = store
                .slot(&endpoint.plugin_id)
                .filter(|slot| slot.enabled && slot.current.digest() == endpoint.digest)
                .ok_or_else(cancelled)?
                .current
                .clone();
            let model = store
                .manifest(&endpoint.plugin_id)
                .and_then(|manifest| {
                    manifest
                        .devices
                        .iter()
                        .find(|model| model.id == endpoint.model_id)
                })
                .ok_or_else(cancelled)?
                .clone();
            if model.reply_only(&control_id) {
                return Err(invalid("此外设操作仅由授权的后台任务触发。"));
            }
            if operation == Operation::Write {
                for (id, tick) in model.tasks() {
                    if tick.stop_on.contains(&control_id) || tick.writes.contains(&control_id) {
                        if let Some(active) = endpoint.automation.remove(id) {
                            active.cancel();
                        }
                    }
                }
            }
            let target = (
                endpoint.device.clone(),
                endpoint.send,
                endpoint.cancel.clone(),
                endpoint.gatt.clone(),
                endpoint.plugin_id.clone(),
                endpoint.card_id.clone(),
                endpoint.broker.clone(),
            );
            (target, endpoint.lock.clone(), model, source)
        };
        let (device, send, cancel, gatt_connection, plugin_id, card_id, broker) = endpoint;
        let device = match device {
            device @ (ConnectedDevice::Hid(_) | ConnectedDevice::Gatt(_, _) | ConnectedDevice::LocalHttp(_) | ConnectedDevice::Serial(_) | ConnectedDevice::System(_)) => device,
            ConnectedDevice::Bluetooth(device) => {
                if operation != Operation::Read {
                    return Err(invalid("外设参数超出已授权范围。"));
                }
                let value = match control_id.as_str() {
                    "connection" => Value::from(if device.connected { "在线" } else { "离线" }),
                    "battery" if device.connected => Value::from(
                        bluetooth::battery(&device, &cancel)
                            .await
                            .ok_or_else(offline)?,
                    ),
                    _ => return Err(offline()),
                };
                if cancel.is_cancelled() {
                    return Err(cancelled());
                }
                return Ok(Some(device::ControlResult::Reading(device::Observed {
                    value,
                    options: None,
                    range: None,
                    scope: None,
                })));
            }
        };
        let control = model
            .controls
            .iter()
            .find(|control| control.id == control_id)
            .ok_or_else(|| invalid("外设控件无效。"))?
            .clone();
        if operation == Operation::Write
            && ((!send && control.local_default.is_none())
                || control.kind == Kind::Reading
                || !value.as_ref().is_some_and(|value| control.accepts(value)))
        {
            return Err(invalid("外设参数超出已授权范围。"));
        }
        if operation == Operation::Read && control.kind == Kind::Action {
            return Err(invalid("触发操作没有可读取的值。"));
        }
        if control.is_host_reading() {
            // The background collector never holds a peripheral operation lock.
            let value = if let Some(info) = control.host_info {
                telemetry::detail_host_info(info, &cancel).await.map(Value::from)
            } else {
                let mut value = telemetry::control_value(&control);
                if value.is_none() {
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return Err(cancelled()),
                        _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                    }
                    value = telemetry::control_value(&control);
                }
                value
            };
            let mut inner = self.state()?;
            let (page, _) = scoped(&mut inner, session)?;
            if cancel.is_cancelled() || !page.endpoints.contains_key(&device_id) {
                return Err(cancelled());
            }
            return Ok(Some(device::ControlResult::Reading(device::Observed {
                value: value.ok_or_else(offline)?, options: None, range: None, scope: None,
            })));
        }
        let _serial = tokio::select! { biased; _ = cancel.cancelled() => return Err(cancelled()), guard = lock.lock() => guard };
        if control.local_default.is_some() {
            let mut inner = self.state()?;
            let (page, store) = scoped(&mut inner, session)?;
            if cancel.is_cancelled() || !page.endpoints.contains_key(&device_id) { return Err(cancelled()); }
            if operation == Operation::Write {
                store.set_local_value(&plugin_id, source.digest(), &card_id, &control, value.ok_or_else(offline)?)?;
                return Ok(None);
            }
            let value = store.local_value(&plugin_id, &card_id, &control).ok_or_else(offline)?;
            return Ok(Some(device::ControlResult::Reading(device::Observed {
                value, options: None, range: None, scope: None,
            })));
        }
        let configuration = if control.configuration.is_empty() { None } else {
            let mut inner = self.state()?;
            let (page, store) = scoped(&mut inner, session)?;
            if cancel.is_cancelled() || !page.endpoints.contains_key(&device_id) { return Err(cancelled()); }
            let ready = control.configuration.iter().map(|id| {
                let field = model.controls.iter().find(|control| &control.id == id).ok_or_else(offline)?;
                let value = store.local_value(&plugin_id, &card_id, field).ok_or_else(offline)?;
                Ok((id.clone(), value))
            }).collect::<Result<BTreeMap<_, _>>>()?;
            Some(ready)
        };
        let _worker = tokio::select! { biased; _ = cancel.cancelled() => return Err(cancelled()), guard = self.workers.acquire() => guard.map_err(|_| cancelled())? };
        let root = self.root.clone();
        let cancelled = cancel.clone();
        let result = blocking(move || {
            if cancel.is_cancelled() {
                return Err(device::cancelled());
            }
            let adapter = package::adapter_at(&root, &source)?;
            if cancel.is_cancelled() {
                return Err(device::cancelled());
            }
            match device {
                ConnectedDevice::Hid(device) => {
                    let mut native = Native::open(&device, send)?;
                    device::run_configured(&mut native, &adapter, &model, &control, operation, value, send, &cancel,
                        Instant::now() + Duration::from_secs(8), configuration.as_ref())
                }
                ConnectedDevice::Gatt(device, _) => {
                    let profile = model.ble_gatt.as_ref().ok_or_else(offline)?;
                    gatt_connection.ok_or_else(offline)?.run(&device, profile, &cancel, |native| {
                        device::run_configured(native, &adapter, &model, &control, operation, value, send, &cancel,
                            Instant::now() + Duration::from_secs(8), configuration.as_ref())
                    })
                }
                ConnectedDevice::Serial(port) => {
                    let deadline = Instant::now() + Duration::from_secs(8);
                    let profile = model.serial.as_ref().ok_or_else(offline)?;
                    let mut native = serial::Native::open(&port, profile, deadline, &cancel)?;
                    device::run_configured(&mut native, &adapter, &model, &control, operation, value, send,
                        &cancel, deadline, configuration.as_ref())
                }
                ConnectedDevice::LocalHttp(target) => {
                    device::run_configured(&mut local_http::Native(&target), &adapter, &model, &control,
                        operation, value, send, &cancel, Instant::now() + Duration::from_secs(8), configuration.as_ref())
                }
                ConnectedDevice::System(identity) => {
                    let profile = model.system.as_ref().filter(|system| system.matches(&identity)).ok_or_else(offline)?;
                    let mut native = system::Native(profile.clone(), broker, identity);
                    device::run(&mut native, &adapter, &model, &control, operation, value, send, &cancel)
                }
                ConnectedDevice::Bluetooth(_) => Err(device::cancelled()),
            }
        })
        .await?;
        if cancelled.is_cancelled() {
            return Err(device::cancelled());
        }
        Ok(result)
    }
}
fn scoped(inner: &mut Inner, id: Uuid) -> Result<(&mut Page, &mut Store)> {
    let page = inner
        .page
        .as_mut()
        .filter(|page| page.token == id)
        .ok_or_else(cancelled)?;
    let store = inner.store.as_mut().ok_or_else(storage_error)?;
    Ok((page, store))
}
fn reply(value: impl Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|_| storage_error())
}
fn verified_zip_publisher<'a>(
    manifest: &Manifest,
    digest: &str,
    entries: impl Iterator<Item = &'a Entry>,
) -> Option<String> {
    let mut matches = entries.filter(|entry| {
        entry.id == manifest.id && entry.version == manifest.version && entry.digest == digest
    });
    let repo = &matches.next()?.repo;
    matches.all(|entry| entry.repo.eq_ignore_ascii_case(repo)).then(|| repo.clone())
}

fn installation_confirmation<'a>(
    manifest: &Manifest,
    origin: &Origin,
    catalog: impl Iterator<Item = &'a Entry>,
) -> Option<String> {
    let official = catalog.into_iter().any(|entry| {
        entry.id == manifest.id
            && entry.version == manifest.version
            && entry.digest == origin.digest()
            && match origin {
                Origin::GitHub { source } => source.repo.eq_ignore_ascii_case(&entry.repo) && source.tag == entry.tag,
                Origin::File { .. } => true,
            }
    });
    if official {
        return None;
    }
    Some(match origin {
        Origin::GitHub { source } => source.repo.clone(),
        Origin::File { .. } => manifest.id.clone(),
    })
}

fn pending_candidate(page: &mut Page, id: Uuid) -> Result<&mut Candidate> {
    page.candidate.as_mut()
        .filter(|candidate| candidate.id == id && candidate.created.elapsed() < Duration::from_secs(300))
        .ok_or_else(|| invalid("安装预览已过期，请重新选择插件。"))
}
async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|_| offline())?
}

#[derive(Deserialize)]
#[serde(
    rename_all = "camelCase",
    tag = "type",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Action {
    Open,
    Close,
    Inventory,
    List,
    Catalog,
    OpenProject {
        repo: String,
        tag: Option<String>,
    },
    Scan,
    WatchDevices {
        after: Option<u32>,
    },
    PreviewLink {
        link: String,
    },
    PreviewCatalog {
        id: String,
        tag: Option<String>,
    },
    CatalogHistory {
        id: String,
    },
    CheckUpdates {
        id: Option<String>,
    },
    ReleaseHistory {
        id: String,
    },
    PreviewVersion {
        id: String,
        tag: String,
        history: bool,
    },
    Configure { id:String, digest:String, key:String, value:Value },
    Invoke { id:String, digest:String, name:String },
    PreviewFile,
    AcknowledgeRisk {
        preview_id: Uuid,
    },
    DiscardPreview {
        preview_id: Uuid,
    },
    Install {
        preview_id: Uuid,
        confirmation: Option<String>,
    },
    Enable {
        id: String,
        enabled: bool,
    },
    Rollback {
        id: String,
    },
    Uninstall {
        id: String,
    },
    Read {
        device_id: Uuid,
        control_id: String,
    },
    SetAutomation {
        device_id: Uuid,
        task_id: Option<String>,
        active: bool,
    },
    AutomationStatus {
        device_id: Uuid,
        task_id: Option<String>,
    },
    AuthorizeSystem { device_id: Uuid },
    Write {
        device_id: Uuid,
        control_id: String,
        value: Value,
    },
}
#[tauri::command]
pub(crate) async fn plugin_image(window:WebviewWindow, state:State<'_,PluginHost>, asset:AssetRef) -> Result<String> {
    if window.label() != "main" {
        window.state::<Arc<crate::desktop_widgets::Widgets>>().check_plugin_image(&window,&asset).await?;
    }
    let AssetRef {id,digest,path,..}=asset;
    {
        let inner=state.loaded()?;
        let store=inner.store.as_ref().ok_or_else(storage_error)?;
        store.slot(&id).filter(|s|s.current.digest()==digest).ok_or_else(cancelled)?;
        if !store.manifest(&id).is_some_and(|m|m.extensions.assets().contains(path.as_str())) {
            return Err(cancelled());
        }
    }
    let _permit=state.workers.acquire().await.map_err(|_|cancelled())?;
    let root=state.root.clone();
    blocking(move||{
        let bytes=store::read_limited(&root.join(format!("{digest}.zip")),MAX_ZIP)?;
        if github::sha256(&bytes)!=digest{return Err(storage_error());}
        assets::data_url(&bytes,&path)
    }).await
}

#[tauri::command]
pub(crate) async fn plugins_action(
    window: WebviewWindow,
    state: State<'_, PluginHost>,
    session: Uuid,
    action: Action,
) -> Result<Value> {
    if window.label() != "main" {
        return Err(cancelled());
    }
    let host = state.inner();
    match action {
        Action::Open => host.open(session),
        Action::Inventory => {
            let app = window.app_handle().clone();
            blocking(move || app.state::<PluginHost>().inventory()).await
        }
        Action::Close => {
            let mut inner = host.state()?;
            if let Some(page)=inner.page.as_mut().filter(|p|p.token==session){
                page.replace_session(Uuid::new_v4());
            }
            Ok(Value::Null)
        }
        Action::Catalog => {
            {
                let mut inner = host.state()?;
                scoped(&mut inner, session)?;
            }
            let remote = github::catalog(host.client()?).await;
            let mut inner = host.state()?;
            let (page, _) = scoped(&mut inner, session)?;
            match remote {
                Ok(entries) => {
                    page.catalog = entries;
                    reply(&page.catalog)
                }
                Err(_) if !page.catalog.is_empty() => reply(&page.catalog),
                Err(error) => Err(error),
            }
        }
        Action::OpenProject { repo, tag } => {
            {
                let mut inner = host.state()?;
                scoped(&mut inner, session)?;
            }
            let url = github::project_url(&repo, tag.as_deref())?;
            crate::platform_paths::open_browser(&url)
                .map_err(|_| invalid("无法打开 GitHub 链接。"))?;
            Ok(Value::Null)
        }
        Action::PreviewLink { link } => {
            let ticket = host.reserve_preview(session)?;
            let (repo, tag) = github::parse_link(&link)?;
            let needs_catalog = {
                let mut inner = host.state()?;
                let (page, _) = scoped(&mut inner, session)?;
                page.catalog.is_empty()
            };
            if needs_catalog {
                let entries = github::catalog(host.client()?).await.unwrap_or_else(|_| github::bundled_catalog());
                let mut inner = host.state()?;
                let (page, _) = scoped(&mut inner, session)?;
                if page.preview_ticket != ticket {
                    return Err(cancelled());
                }
                if page.catalog.is_empty() {
                    page.catalog = entries;
                }
            }
            let pinned = {
                let mut inner = host.state()?;
                let (page, _) = scoped(&mut inner, session)?;
                let mut matches = page.catalog.iter().filter(|entry|
                    entry.repo.eq_ignore_ascii_case(&repo)
                    && tag.as_ref().is_none_or(|tag| tag == &entry.tag));
                matches.next().filter(|_| matches.next().is_none()).cloned()
            };
            let resolved_tag = tag.as_deref().or_else(|| pinned.as_ref().map(|entry| entry.tag.as_str()));
            let (source, bytes) =
                github::resolve(host.client()?, &repo, resolved_tag, pinned.as_ref()).await?;
            let policy = pinned.map_or(PreviewPolicy::Direct, PreviewPolicy::Catalog);
            host.preview(session, ticket, bytes, Origin::GitHub { source }, policy)
                .await
        }
        Action::CheckUpdates { id } => reply(host.check_updates(id.as_deref()).await?),
        Action::ReleaseHistory { id } => reply(host.release_history(session, &id).await?),
        Action::PreviewVersion { id, tag, history } => host.preview_version(session, id, tag, history).await,
        Action::CatalogHistory { id } => {
            let entry = {
                let mut inner = host.state()?;
                let (page, _) = scoped(&mut inner, session)?;
                page.catalog.iter().find(|entry| entry.id == id).cloned()
            }.ok_or_else(|| invalid("目录暂无此插件。"))?;
            let latest = github::Version::from(&entry).number();
            let mut history = github::release_versions(host.client()?, &entry.repo).await?;
            history.retain(|release| release.number() < latest);
            let mut inner = host.state()?;
            let (page, _) = scoped(&mut inner, session)?;
            let result = reply(&history);
            page.catalog_history = Some((entry, history));
            result
        }
        Action::PreviewCatalog { id, tag } => {
            let ticket = host.reserve_preview(session)?;
            let (pinned, historical) = {
                let mut inner = host.state()?;
                let (page, _) = scoped(&mut inner, session)?;
                let mut entry = page.catalog.iter().find(|entry| entry.id == id).cloned()
                    .ok_or_else(|| invalid("目录暂无此插件。"))?;
                if let Some(tag) = &tag {
                    let version = page.catalog_history.as_ref()
                        .filter(|(base, _)| base.id == id && base.repo.eq_ignore_ascii_case(&entry.repo)
                            && base.tag == entry.tag && base.digest == entry.digest)
                        .and_then(|(_, versions)| versions.iter().find(|version| &version.tag == tag))
                        .ok_or_else(|| invalid("可用版本已变化，请重新选择。"))?;
                    entry.tag = version.tag.clone();
                    entry.version = version.version.clone();
                    entry.digest = version.digest.clone();
                }
                (entry, tag.is_some())
            };
            let (mut source, bytes) = github::resolve(host.client()?, &pinned.repo, Some(&pinned.tag), Some(&pinned)).await?;
            source.curated = !historical;
            source.catalog_history = historical;
            host.preview(session, ticket, bytes, Origin::GitHub { source }, PreviewPolicy::Catalog(pinned)).await
        }
        Action::PreviewFile => {
            let ticket = host.reserve_preview(session)?;
            let (send, receive) = tokio::sync::oneshot::channel();
            window
                .dialog()
                .file()
                .add_filter("Mijia Desktop Plugin", &["zip"])
                .pick_file(|path| {
                    let _ = send.send(path);
                });
            let Some(path) = receive.await.map_err(|_| cancelled())? else {
                return Ok(Value::Null);
            };
            let path = path
                .into_path()
                .map_err(|_| invalid("请选择本机的 ZIP 插件包。"))?;
            let bytes = blocking(move || store::read_limited(&path, MAX_ZIP)).await?;
            let digest = github::sha256(&bytes);
            host.preview(session, ticket, bytes, Origin::File { digest, verified_repo: None }, PreviewPolicy::Direct)
                .await
        }
        Action::Invoke{id,digest,name}=>host.invoke(session,id,digest,name).await,
        Action::Scan => host.scan(session).await,
        Action::WatchDevices { after } => host.watch_devices(session, after).await,
        Action::Read {
            device_id,
            control_id,
        } => reply(host.control(session, device_id, control_id, None, Operation::Read).await?),
        Action::SetAutomation { device_id, task_id, active } => {
            reply(host.set_automation(window.app_handle(), session, device_id, task_id.as_deref().unwrap_or("default"), active)?)
        }
        Action::AutomationStatus { device_id, task_id } => reply(host.automation_active(session, device_id, task_id.as_deref().unwrap_or("default"))?),
        Action::AuthorizeSystem { device_id } => {
            Box::pin(host.authorize_system(session,device_id)).await?;
            Ok(Value::Null)
        },
        Action::Write {
            device_id,
            control_id,
            value,
        } => reply(host.control(
                session,
                device_id,
                control_id,
                Some(value),
                Operation::Write,
            )
            .await?),
        other => {
            let mut inner = host.state()?;
            let (page, store) = scoped(&mut inner, session)?;
            match other {
                Action::List => reply(store.list()),
                Action::Configure {id,digest,key,value} => {
                    let models = store.manifest(&id).into_iter().flat_map(|manifest| &manifest.devices)
                        .filter(|model| model.local_http.as_ref().is_some_and(|http| http.address_setting == key))
                        .map(|model| model.id.clone()).collect::<HashSet<_>>();
                    if !models.is_empty() && !value.as_str().is_some_and(|text| {
                        text.is_empty() || mijia_plugin_contract::local_http::origin(text).is_some()
                    }) {
                        return Err(invalid("请输入设备的局域网 IP 地址，例如 http://192.168.1.20。"));
                    }
                    let changed = !models.is_empty() && store.settings(&id).get(&key) != Some(&value);
                    store.configure(&id,&digest,&key,value)?;
                    if changed {
                        page.scan_ticket += 1;
                        page.endpoints.retain(|_, endpoint| {
                            let stale = endpoint.plugin_id == id && models.contains(&endpoint.model_id)
                                && matches!(endpoint.device, ConnectedDevice::LocalHttp(_));
                            if stale { endpoint.cancel.cancel(); }
                            !stale
                        });
                    }
                    Ok(Value::Null)
                }
                Action::AcknowledgeRisk { preview_id } => {
                    pending_candidate(page, preview_id)?.risk_acknowledged = true;
                    Ok(Value::Null)
                }
                Action::DiscardPreview { preview_id } => {
                    if page.candidate.as_ref().is_some_and(|candidate| candidate.id == preview_id) {
                        page.candidate = None;
                    }
                    Ok(Value::Null)
                }
                Action::Install { preview_id, confirmation } => {
                    pending_candidate(page, preview_id)?.verify_confirmation(confirmation.as_deref())?;
                    let previous = page.candidate.take().unwrap();
                    let id = previous.package.manifest.id.clone();
                    if let Some(plan) = previous.update {
                        plan.verify_installed(store)?;
                        store.install_version(previous.package, previous.origin, &previous.bytes, plan.mode())?;
                    } else {
                        store.install(previous.package, previous.origin, &previous.bytes)?;
                    }
                    page.forget_plugin(&id);
                    reply(store.list())
                }
                Action::Enable { id, enabled } => {
                    store.enable(&id, enabled)?;
                    if !enabled {
                        page.forget_plugin(&id);
                    }
                    reply(store.list())
                }
                Action::Rollback { id } => {
                    store.rollback(&id)?;
                    page.forget_plugin(&id);
                    reply(store.list())
                }
                Action::Uninstall { id } => {
                    store.uninstall(&id)?;
                    page.forget_plugin(&id);
                    reply(store.list())
                }
                _ => Err(invalid("插件命令无效。")),
            }
        }
    }
}
