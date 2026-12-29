//! Local presentation preferences. This module has no cloud/network interface.
use crate::{
    error::{AppError, Result},
    models::Device,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_IDS: usize = 10000;
const MAX_MONITOR_ORDER_REVISION: u64 = (1u64 << 53) - 1;

#[derive(
    Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum CardSize {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MonitorPreferences {
    pub enabled: bool,
    pub excluded_device_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub device_order: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub order_revision: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SceneShortcutLayout {
    pub scene_ids: Vec<String>,
    pub hidden_scene_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreferenceView {
    #[serde(default)]
    pub monitor_all_homes: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monitor_device_order: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub monitor_order_revision: u64,
    #[serde(default)]
    pub monitor_order_generation: u64,
    #[serde(default)]
    pub camera_group_all_homes: bool,
    #[serde(default)]
    pub card_sizes: BTreeMap<String, CardSize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub room_card_sizes: BTreeMap<String, BTreeMap<String, CardSize>>,
    #[serde(default)]
    pub scene_shortcuts: BTreeMap<String, SceneShortcutLayout>,
    #[serde(default)]
    pub camera_primary_lenses: BTreeMap<String, u8>,
    #[serde(default)]
    pub monitor: MonitorPreferences,
    #[serde(default)]
    pub home_monitor_hidden: bool,
    #[serde(default)]
    pub home_monitor_position: usize,
    pub hide_offline: bool,
    pub drag_locked: bool,
    #[serde(default)]
    pub split_switches: bool,
    pub hidden_device_ids: Vec<String>,
    #[serde(default)]
    pub home_hidden_device_ids: Vec<String>,
    pub room_orders: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub router_common_devices: BTreeMap<String, Vec<String>>,
}

impl PreferenceView {
    pub(crate) fn card_size_in_room(&self, room_id: &str, did: &str) -> CardSize {
        self.room_card_sizes.get(room_id).and_then(|room| room.get(did))
            .or_else(|| self.card_sizes.get(did)).copied().unwrap_or_default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(
    tag = "operation",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum PreferenceChange {
    SetCardSize {
        #[serde(default = "whole_home")]
        room_id: String,
        did: String,
        size: CardSize,
    },
    SetCardLayout {
        room_id: String,
        device_ids: Vec<String>,
        card_sizes: BTreeMap<String, CardSize>,
        scenes: Option<SceneShortcutLayout>,
        #[serde(default)]
        home_monitor_position: Option<usize>,
    },
    SetSceneShortcuts {
        room_id: String,
        scene_ids: Vec<String>,
        hidden_scene_ids: Vec<String>,
    },
    SetCameraPrimaryLens {
        did: String,
        lens_id: u8,
    },
    SetMonitorAllHomes { value: bool },
    SetCameraGroupAllHomes { value: bool },
    SetHomeMonitorHidden { value: bool },
    SetMonitorEnabled {
        value: bool,
    },
    SetMonitorExcluded {
        did: String,
        excluded: bool,
    },
    SetHideOffline {
        value: bool,
    },
    SetDragLocked {
        value: bool,
    },
    SetSplitSwitches {
        value: bool,
    },
    SetHidden {
        did: String,
        hidden: bool,
    },
    SetHomeHidden {
        did: String,
        hidden: bool,
    },
    SetOrder {
        room_id: String,
        device_ids: Vec<String>,
    },
    ResetOrder,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct CameraQualityPreference {
    model: String,
    quality: String,
}

pub(crate) type CameraQualities = BTreeMap<(String, String, String), String>;

#[derive(Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HomePreferences {
    // Keep the previously shared sizes as the initial size of every view.
    #[serde(default)]
    card_sizes: BTreeMap<String, CardSize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    room_card_sizes: BTreeMap<String, BTreeMap<String, CardSize>>,
    #[serde(default)]
    scene_shortcuts: BTreeMap<String, SceneShortcutLayout>,
    #[serde(default)]
    camera_primary_lenses: BTreeMap<String, u8>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    camera_qualities: BTreeMap<String, CameraQualityPreference>,
    #[serde(default)]
    monitor: MonitorPreferences,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    home_monitor_hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    home_monitor_position: Option<usize>,
    hidden_device_ids: BTreeSet<String>,
    #[serde(default)]
    home_hidden_device_ids: BTreeSet<String>,
    room_orders: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    router_common_devices: BTreeMap<String, Vec<String>>,
}

impl HomePreferences {
    fn set_room_card_sizes(&mut self, room_id: &str, changes: BTreeMap<String, CardSize>) -> Result<()> {
        if changes.is_empty() { return Ok(()); }
        let sizes = self.room_card_sizes.entry(room_id.into()).or_default();
        for (did, size) in changes {
            if size == self.card_sizes.get(&did).copied().unwrap_or_default() {
                sizes.remove(&did);
            } else {
                sizes.insert(did, size);
            }
        }
        if sizes.len() > MAX_IDS {
            return Err(storage_error());
        }
        if sizes.is_empty() {
            self.room_card_sizes.remove(room_id);
        }
        if self.room_card_sizes.len() > 512 {
            return Err(storage_error());
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    #[serde(default)]
    monitor_all_homes: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    monitor_device_order: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    monitor_order_revision: u64,
    #[serde(default)]
    camera_group_all_homes: bool,
    // Read old settings without retaining the retired mode on the next save.
    #[serde(default, rename = "monitorLowPower", skip_serializing)]
    _legacy_monitor_low_power: bool,
    version: u32,
    scope: String,
    hide_offline: bool,
    drag_locked: bool,
    #[serde(default)]
    split_switches: bool,
    homes: BTreeMap<String, HomePreferences>,
}

pub(crate) struct PreferenceStore {
    directory: PathBuf,
}
impl PreferenceStore {
    pub fn new() -> Result<Self> {
        Ok(Self {
            directory: PathBuf::from(
                crate::platform_paths::local_data_dir().ok_or_else(storage_error)?,
            )
            .join("io.mijiadesktop.client")
            .join("preferences-v1"),
        })
    }
    #[cfg(all(test, feature = "desktop"))]
    pub(crate) fn test_directory(directory: PathBuf) -> Self { Self { directory } }
    pub fn scope(user: &str, region: &str) -> String {
        let mut digest = Sha256::new();
        digest.update(b"mijia-desktop-presentation-v1\0");
        digest.update(region.as_bytes());
        digest.update(b"\0");
        digest.update(user.as_bytes());
        format!("{:x}", digest.finalize())
    }
    fn path(&self, scope: &str) -> Result<PathBuf> {
        if scope.len() != 64 || !scope.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(storage_error());
        }
        Ok(self.directory.join(format!("{scope}.json")))
    }
    fn load(&self, scope: &str) -> Result<Document> {
        let path = self.path(scope)?;
        let metadata = match std::fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Document {
                    monitor_all_homes: false,
                    monitor_device_order: vec![],
                    monitor_order_revision: 0,
                    camera_group_all_homes: false,
                    _legacy_monitor_low_power: false,
                    version: 1,
                    scope: scope.into(),
                    hide_offline: false,
                    drag_locked: false,
                    split_switches: false,
                    homes: BTreeMap::new(),
                })
            }
            Err(_) => return Err(storage_error()),
        };
        if metadata.len() > MAX_BYTES {
            return Err(storage_error());
        }
        let document: Document =
            serde_json::from_slice(&std::fs::read(path).map_err(|_| storage_error())?)
                .map_err(|_| storage_error())?;
        if document.version != 1
            || document.scope != scope
            || document.monitor_order_revision > MAX_MONITOR_ORDER_REVISION
            || !valid_ids(&document.monitor_device_order)
            || document.homes.len() > 256
            || document.homes.iter().any(|(id, home)| {
                !valid_id(id)
                    || home.card_sizes.len() > MAX_IDS
                    || home.card_sizes.keys().any(|id| !valid_id(id))
                    || home.room_card_sizes.len() > 512
                    || home.room_card_sizes.iter().any(|(room, sizes)| {
                        !valid_id(room) || sizes.len() > MAX_IDS || sizes.keys().any(|id| !valid_id(id))
                    })
                    || home.scene_shortcuts.len() > 512
                    || home.scene_shortcuts.iter().any(|(room, layout)| {
                        !valid_id(room)
                            || !valid_ids(&layout.scene_ids)
                            || !valid_ids(&layout.hidden_scene_ids)
                    })
                    || home.camera_primary_lenses.len() > MAX_IDS
                    || home
                        .camera_primary_lenses
                        .iter()
                        .any(|(did, lens)| !valid_id(did) || *lens > 63)
                    || home.camera_qualities.len() > MAX_IDS
                    || home.camera_qualities.iter().any(|(did, saved)| {
                        !valid_id(did) || !valid_id(&saved.model) || !valid_camera_quality(&saved.quality)
                    })
                    || !valid_ids(&home.monitor.excluded_device_ids)
                    || home.monitor.order_revision > MAX_MONITOR_ORDER_REVISION
                    || !valid_ids(&home.monitor.device_order)
                    || home.hidden_device_ids.len() > MAX_IDS
                    || home.hidden_device_ids.iter().any(|id| !valid_id(id))
                    || home.home_hidden_device_ids.len() > MAX_IDS
                    || home.home_hidden_device_ids.iter().any(|id| !valid_id(id))
                    || home.room_orders.len() > 512
                    || home.home_monitor_position.is_some_and(|position| position > MAX_IDS)
                    || home.router_common_devices.len() > MAX_IDS
                    || home
                        .router_common_devices
                        .iter()
                        .any(|(did, macs)| !valid_id(did) || !valid_common(macs))
                    || home
                        .room_orders
                        .iter()
                        .any(|(room, ids)| !valid_id(room) || !valid_ids(ids))
            })
        {
            return Err(storage_error());
        }
        Ok(document)
    }
    fn save(&self, document: &Document) -> Result<()> {
        let bytes = serde_json::to_vec(document).map_err(|_| storage_error())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(storage_error());
        }
        std::fs::create_dir_all(&self.directory).map_err(|_| storage_error())?;
        let destination = self.path(&document.scope)?;
        if destination.exists() {
            let previous=std::fs::read(&destination).map_err(|_|storage_error())?;
            let legacy=serde_json::from_slice::<serde_json::Value>(&previous).map_err(|_|storage_error())?;
            let backup=destination.with_extension("before-all-home-monitor.json");
            if legacy.get("monitorAllHomes").is_none() && !backup.exists() {std::fs::write(&backup,previous).map_err(|_|storage_error())?;}
        }
        let temporary = destination.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|_| storage_error())?;
            file.write_all(&bytes)
                .and_then(|()| file.sync_all())
                .map_err(|_| storage_error())?;
            drop(file);
            std::fs::rename(&temporary, destination).map_err(|_| storage_error())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(temporary);
        }
        result
    }
    pub fn view(&self, scope: &str, home_id: &str) -> Result<PreferenceView> {
        Ok(Self::project(&self.load(scope)?, home_id))
    }
    pub(crate) fn save_monitor_order(
        &self, scope: &str, home_id: Option<&str>, device_ids: Vec<String>, base_revision: u64,
    ) -> Result<(Vec<String>, u64, bool)> {
        if !valid_ids(&device_ids) || home_id.is_some_and(|id| !valid_id(id)) {
            return Err(AppError::invalid("监控设备顺序无效。"));
        }
        let mut document = self.load(scope)?;
        let (saved, revision) = if let Some(id) = home_id {
            let monitor = &mut document.homes.entry(id.into()).or_default().monitor;
            (&mut monitor.device_order, &mut monitor.order_revision)
        } else {
            (&mut document.monitor_device_order, &mut document.monitor_order_revision)
        };
        if *revision != base_revision {
            return Ok((saved.clone(), *revision, false));
        }
        *revision = revision.checked_add(1).filter(|n| *n <= MAX_MONITOR_ORDER_REVISION).ok_or_else(storage_error)?;
        *saved = device_ids;
        let result = (saved.clone(), *revision, true);
        if document.homes.len() > 256 {
            return Err(storage_error());
        }
        self.save(&document)?;
        Ok(result)
    }
    pub(crate) fn monitor_preferences(
        &self, scope: &str, home_ids: impl Iterator<Item = String>,
    ) -> Result<(bool, Vec<String>, u64, Vec<MonitorPreferences>)> {
        let document = self.load(scope)?;
        let homes = home_ids.map(|id| document.homes.get(&id).map(|home| home.monitor.clone()).unwrap_or_default()).collect();
        Ok((document.monitor_all_homes, document.monitor_device_order, document.monitor_order_revision, homes))
    }
    pub(crate) fn camera_qualities(&self, scope: &str) -> Result<CameraQualities> {
        Ok(self.load(scope)?.homes.into_iter().flat_map(|(home, saved)| {
            saved.camera_qualities.into_iter().map(move |(did, preference)| {
                ((home.clone(), did, preference.model), preference.quality)
            })
        }).collect())
    }
    pub(crate) fn camera_quality(&self, scope: &str, home_id: &str, device: &Device) -> Result<Option<String>> {
        let document = self.load(scope)?;
        Ok(document.homes.get(home_id)
            .and_then(|home| home.camera_qualities.get(&device.did))
            .filter(|saved| saved.model == device.model)
            .filter(|saved| crate::camera::media_control::quality_value_for(
                &device.model, device.firmware_version.as_deref(), &saved.quality,
            ).is_ok())
            .map(|saved| saved.quality.clone()))
    }
    pub(crate) fn save_camera_quality(&self, scope: &str, home_id: &str, device: &Device, quality: String) -> Result<()> {
        if !valid_id(home_id) || !valid_id(&device.did) || !valid_id(&device.model) || !valid_camera_quality(&quality) {
            return Err(AppError::invalid("摄像机画质无效。"));
        }
        crate::camera::media_control::quality_value_for(&device.model, device.firmware_version.as_deref(), &quality)?;
        let mut document = self.load(scope)?;
        if document.homes.len() >= 256 && !document.homes.contains_key(home_id) {
            return Err(storage_error());
        }
        let saved = &mut document.homes.entry(home_id.into()).or_default().camera_qualities;
        if saved.get(&device.did).is_some_and(|old| old.model == device.model && old.quality == quality) {
            return Ok(());
        }
        if saved.len() >= MAX_IDS && !saved.contains_key(&device.did) {
            return Err(storage_error());
        }
        saved.insert(device.did.clone(), CameraQualityPreference { model: device.model.clone(), quality });
        self.save(&document)
    }
    fn project(document: &Document, home_id: &str) -> PreferenceView {
        let home = document.homes.get(home_id);
        PreferenceView {
            monitor_all_homes: document.monitor_all_homes,
            monitor_device_order: document.monitor_device_order.clone(),
            monitor_order_revision: document.monitor_order_revision,
            monitor_order_generation: 0,
            camera_group_all_homes: document.camera_group_all_homes,
            card_sizes: home.map(|h| h.card_sizes.clone()).unwrap_or_default(),
            room_card_sizes: home.map(|h| h.room_card_sizes.clone()).unwrap_or_default(),
            scene_shortcuts: home.map(|h| h.scene_shortcuts.clone()).unwrap_or_default(),
            camera_primary_lenses: home
                .map(|h| h.camera_primary_lenses.clone())
                .unwrap_or_default(),
            home_monitor_hidden: home.is_some_and(|h| h.home_monitor_hidden),
            home_monitor_position: home.and_then(|h| h.home_monitor_position).unwrap_or_default(),
            monitor: home.map(|h| h.monitor.clone()).unwrap_or_default(),
            hide_offline: document.hide_offline,
            drag_locked: document.drag_locked,
            split_switches: document.split_switches,
            hidden_device_ids: home
                .map(|h| h.hidden_device_ids.iter().cloned().collect())
                .unwrap_or_default(),
            home_hidden_device_ids: home
                .map(|h| h.home_hidden_device_ids.iter().cloned().collect())
                .unwrap_or_default(),
            room_orders: home.map(|h| h.room_orders.clone()).unwrap_or_default(),
            router_common_devices: home
                .map(|h| h.router_common_devices.clone())
                .unwrap_or_default(),
        }
    }
    pub fn change(
        &self,
        scope: &str,
        home_id: &str,
        change: PreferenceChange,
        devices: &[Device],
        rooms: &[String],
    ) -> Result<PreferenceView> {
        self.change_with_monitor_mode(scope, home_id, change, devices, rooms, false)
    }
    pub(crate) fn change_with_monitor_mode(
        &self,
        scope: &str,
        home_id: &str,
        change: PreferenceChange,
        devices: &[Device],
        rooms: &[String],
        split_lenses: bool,
    ) -> Result<PreferenceView> {
        if !valid_id(home_id) {
            return Err(AppError::stale());
        }
        let mut document = self.load(scope)?;
        match change {
            PreferenceChange::SetCardSize { room_id, did, size } => {
                let plugin_v3_card = is_plugin_v3_layout_id(&did)
                    && (room_id == "*" || room_id == "?" || rooms.contains(&room_id));
                if !valid_id(&room_id) || !valid_id(&did)
                    || (!plugin_v3_card
                        && !devices.iter().any(|d| d.did == did && in_card_room(d, &room_id, rooms)))
                {
                    return Err(AppError::stale());
                }
                let home = document.homes.entry(home_id.into()).or_default();
                home.set_room_card_sizes(&room_id, BTreeMap::from([(did, size)]))?;
            }
            PreferenceChange::SetCardLayout {
                room_id,
                device_ids,
                card_sizes,
                scenes,
                home_monitor_position,
            } => {
                if document.drag_locked {
                    return Err(AppError::invalid("设备位置已锁定，请先在设置中解锁。"));
                }
                if !valid_id(&room_id)
                    || !(room_id == "*"
                        || room_id == "?"
                        || rooms.contains(&room_id)
                        || room_id == "@scenes" && device_ids.is_empty() && card_sizes.is_empty())
                    || !valid_ids(&device_ids)
                    || home_monitor_position.is_some_and(|position| room_id != "*" || position > device_ids.len())
                    || card_sizes.len() > MAX_IDS
                    || device_ids.iter().any(|id| {
                        // Peripherals are local layout entries, never cloud device IDs.
                        !(room_id != "@scenes" && is_peripheral_layout_id(id))
                            && !devices.iter().any(|d| &d.did == id && in_card_room(d, &room_id, rooms))
                    })
                    || card_sizes
                        .keys()
                        .any(|id| {
                            !valid_id(id)
                                || (is_peripheral_layout_id(id) && !is_plugin_v3_layout_id(id))
                                || !device_ids.contains(id)
                        })
                    || scenes.as_ref().is_some_and(|s| {
                        !valid_ids(&s.scene_ids) || !valid_ids(&s.hidden_scene_ids)
                    })
                {
                    return Err(AppError::invalid("设备列表或房间已变化，请重新调整。"));
                }
                let home = document.homes.entry(home_id.into()).or_default();
                if home.room_orders.len() >= 512 && !home.room_orders.contains_key(&room_id) {
                    return Err(storage_error());
                }
                if scenes.is_some()
                    && home.scene_shortcuts.len() >= 512
                    && !home.scene_shortcuts.contains_key(&room_id)
                {
                    return Err(storage_error());
                }
                home.set_room_card_sizes(&room_id, card_sizes)?;
                if let Some(position) = home_monitor_position {
                    home.home_monitor_position = (position > 0).then_some(position);
                }
                home.room_orders.insert(room_id.clone(), device_ids);
                if let Some(s) = scenes {
                    home.scene_shortcuts.insert(room_id, s);
                }
            }
            PreferenceChange::SetSceneShortcuts {
                room_id,
                scene_ids,
                hidden_scene_ids,
            } => {
                if !valid_id(&room_id)
                    || !(room_id == "*"
                        || room_id == "?"
                        || room_id == "@scenes"
                        || rooms.contains(&room_id))
                    || !valid_ids(&scene_ids)
                    || !valid_ids(&hidden_scene_ids)
                {
                    return Err(AppError::invalid("自动化入口或房间无效，请重新调整。"));
                }
                let home = document.homes.entry(home_id.into()).or_default();
                if home.scene_shortcuts.len() >= 512 && !home.scene_shortcuts.contains_key(&room_id)
                {
                    return Err(storage_error());
                }
                home.scene_shortcuts.insert(
                    room_id,
                    SceneShortcutLayout {
                        scene_ids,
                        hidden_scene_ids,
                    },
                );
            }
            PreferenceChange::SetCameraPrimaryLens { did, lens_id } => {
                if !valid_id(&did)
                    || !devices.iter().any(|d| {
                        d.did == did
                            && crate::camera::media_control::device_features(d)
                                .lenses
                                .as_ref()
                                .is_some_and(|ls| ls.iter().any(|l| l.id == lens_id))
                    })
                {
                    return Err(AppError::invalid("此摄像机没有所选镜头。"));
                }
                let lenses = &mut document
                    .homes
                    .entry(home_id.into())
                    .or_default()
                    .camera_primary_lenses;
                if lenses.len() >= MAX_IDS && !lenses.contains_key(&did) {
                    return Err(storage_error());
                }
                lenses.insert(did, lens_id);
            }
            PreferenceChange::SetHomeMonitorHidden { value } => {
                document.homes.entry(home_id.into()).or_default().home_monitor_hidden = value;
            }
            PreferenceChange::SetMonitorAllHomes { value } => { document.monitor_all_homes = value; }
            PreferenceChange::SetCameraGroupAllHomes { value } => { document.camera_group_all_homes = value; }
            PreferenceChange::SetMonitorEnabled { value } => {
                let monitor = &mut document.homes.entry(home_id.into()).or_default().monitor;
                if value
                    && !document.monitor_all_homes
                    && !devices.iter().any(|device| {
                        crate::monitor_catalog::camera_selected(device, &monitor.excluded_device_ids, split_lenses)
                    })
                {
                    return Err(AppError::invalid("请至少选择一台摄像头。"));
                }
                monitor.enabled = value;
            }
            PreferenceChange::SetMonitorExcluded { did, excluded } => {
                let camera = devices.iter().filter(|device| crate::monitor::eligible(device)).find_map(|device| {
                    if device.did == did { Some((device, None)) }
                    else { crate::monitor_catalog::selection_lens(device, &did).map(|lens| (device, Some(lens))) }
                });
                if !valid_id(&did) || (excluded && camera.is_none()) {
                    return Err(AppError::stale());
                }
                let monitor = &mut document.homes.entry(home_id.into()).or_default().monitor;
                if let Some((device, Some(selected))) = camera {
                    if !excluded && monitor.excluded_device_ids.contains(&device.did) {
                        monitor.excluded_device_ids.retain(|id| id != &device.did);
                        for lens in crate::camera::profiles::device_lenses(device).iter().filter(|lens| lens.id != selected) {
                            let key = crate::monitor_catalog::lens_key(&device.did, lens.id);
                            if !monitor.excluded_device_ids.contains(&key) {
                                monitor.excluded_device_ids.push(key);
                            }
                        }
                    }
                }
                monitor.excluded_device_ids.retain(|id| id != &did);
                if excluded {
                    monitor.excluded_device_ids.push(did);
                }
                if !valid_ids(&monitor.excluded_device_ids) {
                    return Err(storage_error());
                }
            }
            PreferenceChange::SetHideOffline { value } => document.hide_offline = value,
            PreferenceChange::SetDragLocked { value } => document.drag_locked = value,
            PreferenceChange::SetSplitSwitches { value } => document.split_switches = value,
            PreferenceChange::SetHomeHidden { did, hidden } => {
                if !valid_id(&did) || (hidden && !devices.iter().any(|d| d.did == did)) {
                    return Err(AppError::stale());
                }
                let home = document.homes.entry(home_id.into()).or_default();
                if hidden {
                    home.home_hidden_device_ids.insert(did);
                } else {
                    home.home_hidden_device_ids.remove(&did);
                }
                if home.home_hidden_device_ids.len() > MAX_IDS {
                    return Err(storage_error());
                }
            }
            PreferenceChange::SetHidden { did, hidden } => {
                let home = document.homes.entry(home_id.into()).or_default();
                if !valid_id(&did) || (hidden && !devices.iter().any(|d| d.did == did)) {
                    return Err(AppError::stale());
                }
                if hidden {
                    home.hidden_device_ids.insert(did);
                } else {
                    home.hidden_device_ids.remove(&did);
                }
                if home.hidden_device_ids.len() > MAX_IDS {
                    return Err(storage_error());
                }
            }
            PreferenceChange::SetOrder {
                room_id,
                device_ids,
            } => {
                if document.drag_locked {
                    return Err(AppError::invalid("设备位置已锁定，请先在设置中解锁。"));
                }
                if !valid_ids(&device_ids)
                    || !valid_id(&room_id)
                    || !(room_id == "*" || room_id == "?" || rooms.contains(&room_id))
                    || device_ids.iter().any(|id| {
                        !devices.iter().any(|d| {
                            &d.did == id
                                && (room_id == "*"
                                    || if room_id == "?" {
                                        !rooms.contains(&d.room_id)
                                    } else {
                                        d.room_id == room_id
                                    })
                        })
                    })
                {
                    return Err(AppError::invalid("设备列表或房间已变化，请重新调整。"));
                }
                let home = document.homes.entry(home_id.into()).or_default();
                if home.room_orders.len() >= 512 && !home.room_orders.contains_key(&room_id) {
                    return Err(storage_error());
                }
                home.room_orders.insert(room_id, device_ids);
            }
            PreferenceChange::ResetOrder => {
                if let Some(home) = document.homes.get_mut(home_id) {
                    home.room_orders.clear();
                    home.home_monitor_position = None;
                }
            }
        }
        if document.homes.len() > 256 {
            return Err(storage_error());
        }
        self.save(&document)?;
        Ok(Self::project(&self.load(scope)?, home_id))
    }
}
fn whole_home() -> String {
    "*".into()
}

fn in_card_room(device: &Device, room_id: &str, rooms: &[String]) -> bool {
    match room_id {
        "*" => true,
        "?" => !rooms.contains(&device.room_id),
        "@scenes" => false,
        _ => device.room_id == room_id && rooms.iter().any(|room| room == room_id),
    }
}

fn valid_camera_quality(quality: &str) -> bool {
    matches!(quality, "auto" | "sd" | "hd" | "uhd")
}
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}
fn is_plugin_v3_layout_id(id: &str) -> bool {
    id.strip_prefix("@plugin:").is_some_and(|rest| {
        let Some((plugin_id, device_id)) = rest.split_once(':') else {
            return false;
        };
        !device_id.contains(':')
            && crate::plugin_v3::manifest::is_valid_plugin_id(plugin_id)
            && crate::plugin_v3::protocol::is_valid_device_id(device_id)
    })
}
fn is_peripheral_layout_id(id: &str) -> bool {
    is_plugin_v3_layout_id(id)
        || id.strip_prefix("@peripheral:").is_some_and(|hash| {
            hash.len() == 64 && hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
}
fn valid_common(macs: &[String]) -> bool {
    macs.len() <= 5
        && macs.iter().all(|mac| {
            mac.len() == 17
                && mac.bytes().enumerate().all(|(i, b)| {
                    if i % 3 == 2 {
                        b == b':'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                })
                && *mac == mac.to_ascii_uppercase()
        })
        && macs.iter().collect::<BTreeSet<_>>().len() == macs.len()
}
fn is_zero(value: &u64) -> bool { *value == 0 }
pub(crate) fn valid_ids(ids: &[String]) -> bool {
    ids.len() <= MAX_IDS
        && ids.iter().all(|id| valid_id(id))
        && ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
}
fn storage_error() -> AppError {
    AppError::new("localPreferences", "本地设置无法读取或保存，请重试。", true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitor_order_is_versioned_per_scope_and_survives_reset() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("owner", "cn");
        let other = PreferenceStore::scope("other", "cn");
        let ids = |values: &[&str]| values.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        let initial = f.0.view(&scope, "home").unwrap();
        assert!(initial.monitor.device_order.is_empty());
        assert_eq!(serde_json::to_value(initial).unwrap()["monitorOrderGeneration"], 0);
        assert_eq!(f.0.save_monitor_order(&scope, None, ids(&["b", "a"]), 0).unwrap(), (ids(&["b", "a"]), 1, true));
        assert_eq!(f.0.save_monitor_order(&scope, Some("home"), ids(&["a", "b"]), 0).unwrap(), (ids(&["a", "b"]), 1, true));
        assert_eq!(f.0.save_monitor_order(&scope, None, ids(&["a", "b"]), 0).unwrap(), (ids(&["b", "a"]), 1, false));
        assert!(f.0.save_monitor_order(&scope, None, ids(&["a", "a"]), 1).is_err());
        assert!(f.0.save_monitor_order(&scope, Some("home"), ids(&["bad\n"]), 1).is_err());
        let view = f.0.change(&scope, "home", PreferenceChange::ResetOrder, &[], &[]).unwrap();
        assert_eq!(view.monitor.device_order, ids(&["a", "b"]));
        assert_eq!(view.monitor_device_order, ids(&["b", "a"]));
        assert_eq!(view.monitor_order_revision, 1);
        assert_eq!(view.monitor.order_revision, 1);
        assert!(f.0.view(&scope, "@shared").unwrap().monitor.device_order.is_empty());
        assert!(f.0.view(&other, "home").unwrap().monitor_device_order.is_empty());
    }
    #[test]
    fn monitor_selection_distinguishes_verified_lenses_and_excluded_devices() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("owner", "cn");
        let camera: Device = serde_json::from_value(serde_json::json!({
            "did":"camera","model":"chuangmi.camera.068ac1","name":"camera","online":true,"roomId":"","roomName":""
        })).unwrap();
        let devices = [camera];
        let change = |id: &str, excluded| f.0.change(&scope, "home",
            PreferenceChange::SetMonitorExcluded { did:id.into(), excluded }, &devices, &[]);
        let primary = crate::monitor_catalog::lens_key("camera", 0);
        let fixed = crate::monitor_catalog::lens_key("camera", 10);
        let allowed = crate::monitor_catalog::order_device_ids(devices.iter());
        assert_eq!(allowed, ["camera".to_string(), fixed.clone()].into_iter().collect());
        assert!(change("camera", true).unwrap().monitor.excluded_device_ids.contains(&"camera".into()));
        assert_eq!(change(&fixed, false).unwrap().monitor.excluded_device_ids, [primary]);
        assert!(change("@lens:20:camera", true).is_err());
        assert!(change("@lens:10:unknown", true).is_err());
        assert!(change(&fixed, true).is_ok());
        let enable = PreferenceChange::SetMonitorEnabled { value: true };
        assert!(f.0.change_with_monitor_mode(&scope, "home", enable.clone(), &devices, &[], true).is_err());
        assert!(f.0.change(&scope, "home", enable.clone(), &devices, &[]).unwrap().monitor.enabled);
        f.0.change(&scope, "empty", PreferenceChange::SetMonitorAllHomes { value: true }, &[], &[]).unwrap();
        assert!(f.0.change(&scope, "empty", enable, &[], &[]).unwrap().monitor.enabled);
    }

    #[test]
    fn camera_quality_round_trips_without_sharing_account_home_or_model() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("quality-viewer", "cn");
        let other_scope = PreferenceStore::scope("other-viewer", "cn");
        let mut camera = devices()[0].clone();
        camera.model = "xiaomi.camera.069a03".into();
        f.0.change(&scope, "home", PreferenceChange::SetHomeMonitorHidden { value: true }, &[], &[]).unwrap();
        assert_eq!(f.0.camera_quality(&scope, "home", &camera).unwrap(), None);
        f.0.save_camera_quality(&scope, "home", &camera, "uhd".into()).unwrap();
        assert_eq!(f.0.camera_quality(&scope, "home", &camera).unwrap().as_deref(), Some("uhd"));
        assert_eq!(f.0.camera_qualities(&scope).unwrap().into_values().collect::<Vec<_>>(), vec!["uhd"]);
        assert_eq!(f.0.camera_quality(&other_scope, "home", &camera).unwrap(), None);
        assert_eq!(f.0.camera_quality(&scope, "other-home", &camera).unwrap(), None);
        assert!(f.0.view(&scope, "home").unwrap().home_monitor_hidden);
        f.0.save_camera_quality(&scope, "home", &camera, "auto".into()).unwrap();
        assert_eq!(f.0.camera_quality(&scope, "home", &camera).unwrap().as_deref(), Some("auto"));
        camera.model = "xiaomi.camera.c302".into();
        assert_eq!(f.0.camera_quality(&scope, "home", &camera).unwrap(), None);
        assert!(f.0.save_camera_quality(&scope, "home", &camera, "uhd".into()).is_err());
    }

    #[test]
    fn retired_monitor_mode_does_not_block_existing_preferences() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("legacy-monitor", "cn");
        let mut camera = devices()[0].clone();
        camera.model = "test.camera.a".into();
        f.0.change(&scope, "home", PreferenceChange::SetMonitorExcluded { did: camera.did.clone(), excluded: true }, &[camera], &[]).unwrap();
        let path = f.0.path(&scope).unwrap();
        let mut document: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        document["monitorLowPower"] = serde_json::json!(true);
        std::fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
        assert_eq!(f.0.view(&scope, "home").unwrap().monitor.excluded_device_ids, vec!["a"]);
        let saved = f.0.change(&scope, "home", PreferenceChange::SetMonitorAllHomes { value: true }, &[], &[]).unwrap();
        assert!(saved.monitor_all_homes);
        assert_eq!(saved.monitor.excluded_device_ids, vec!["a"]);
        let document: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert!(document.get("monitorLowPower").is_none());
    }
    #[test]
    fn camera_group_scope_persists_per_account_separately_from_monitor_and_visibility() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("camera-gallery", "cn");
        assert!(!f.0.view(&scope, "a").unwrap().camera_group_all_homes);
        f.0.change(&scope, "a", PreferenceChange::SetCameraGroupAllHomes { value: true }, &[], &[]).unwrap();
        f.0.change(&scope, "a", PreferenceChange::SetHomeMonitorHidden { value: true }, &[], &[]).unwrap();
        let other_home = f.0.view(&scope, "b").unwrap();
        assert!(other_home.camera_group_all_homes);
        assert!(!other_home.monitor_all_homes && !other_home.home_monitor_hidden);
        assert!(!f.0.view(&PreferenceStore::scope("other", "cn"), "a").unwrap().camera_group_all_homes);
    }
    #[test]
    fn monitor_shortcut_visibility_is_local_to_the_account_and_home() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("monitor-shortcut", "cn");
        let other_scope = PreferenceStore::scope("other-account", "cn");
        let mut camera = devices()[0].clone();
        camera.model = "test.camera.a".into();
        assert!(!f.0.view(&scope, "h").unwrap().home_monitor_hidden);
        f.0.change(&scope, "h", PreferenceChange::SetMonitorExcluded {
            did: camera.did.clone(), excluded: true,
        }, &[camera], &[]).unwrap();
        let hidden = f.0.change(&scope, "h", PreferenceChange::SetHomeMonitorHidden { value: true }, &[], &[]).unwrap();
        assert!(hidden.home_monitor_hidden);
        assert_eq!(hidden.monitor.excluded_device_ids, vec!["a"]);
        assert!(f.0.view(&scope, "h").unwrap().home_monitor_hidden);
        assert!(!f.0.view(&scope, "other").unwrap().home_monitor_hidden);
        assert!(!f.0.view(&other_scope, "h").unwrap().home_monitor_hidden);
        let restored = f.0.change(&scope, "h", PreferenceChange::SetHomeMonitorHidden { value: false }, &[], &[]).unwrap();
        assert!(!restored.home_monitor_hidden);
        assert_eq!(restored.monitor.excluded_device_ids, vec!["a"]);
    }

    #[test]
    fn monitor_shortcut_position_is_saved_with_the_whole_home_order() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("monitor-position", "cn");
        let inventory = devices();
        let rooms = vec!["r".into()];
        let layout = |room_id: &str, position| PreferenceChange::SetCardLayout {
            room_id: room_id.into(),
            device_ids: vec!["b".into(), "a".into()],
            card_sizes: BTreeMap::new(),
            scenes: None,
            home_monitor_position: Some(position),
        };

        assert_eq!(f.0.view(&scope, "h").unwrap().home_monitor_position, 0);
        assert!(f.0.change(&scope, "h", layout("r", 1), &inventory, &rooms).is_err());
        assert!(f.0.change(&scope, "h", layout("*", 3), &inventory, &rooms).is_err());
        let view = f.0.change(&scope, "h", layout("*", 1), &inventory, &rooms).unwrap();
        assert_eq!(view.room_orders["*"], vec!["b", "a"]);
        assert_eq!(view.home_monitor_position, 1);
        f.0.change(&scope, "h", PreferenceChange::SetHomeMonitorHidden { value: true }, &inventory, &rooms).unwrap();
        assert_eq!(f.0.view(&scope, "h").unwrap().home_monitor_position, 1);
        assert_eq!(f.0.view(&scope, "other").unwrap().home_monitor_position, 0);
        let other_account = PreferenceStore::scope("other-account", "cn");
        assert_eq!(f.0.view(&other_account, "h").unwrap().home_monitor_position, 0);
        let view = f.0.change(&scope, "h", PreferenceChange::ResetOrder, &inventory, &rooms).unwrap();
        assert_eq!(view.home_monitor_position, 0);
        assert!(view.home_monitor_hidden);
        assert!(view.room_orders.is_empty());
    }

    #[test]
    fn room_order_stores_peripherals_without_authorizing_foreign_cloud_devices() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("mixed-layout", "cn");
        let peripheral = format!("@peripheral:{}", "a".repeat(64));
        let inventory = devices();
        let rooms = vec!["r".into()];
        let layout = |id: &str| PreferenceChange::SetCardLayout {
            room_id: "r".into(),
            device_ids: vec!["b".into(), id.into(), "a".into()],
            card_sizes: BTreeMap::new(),
            scenes: None,
            home_monitor_position: None,
        };
        f.0.change(&scope, "h", layout(&peripheral), &inventory, &rooms).unwrap();
        assert!(f.0.change(&scope, "h", layout("foreign"), &inventory, &rooms).is_err());
        assert!(f.0.change(&scope, "h", layout("@peripheral:malformed"), &inventory, &rooms).is_err());
        assert_eq!(f.0.view(&scope, "h").unwrap().room_orders["r"], vec!["b", &peripheral, "a"]);
        assert!(f.0.view(&scope, "other").unwrap().room_orders.is_empty());
    }

    #[test]
    fn whole_home_scope_is_account_wide_without_changing_household_exclusions() {
        let f=Fixture::new();let scope=PreferenceStore::scope("monitor-account","cn");let mut camera=devices()[0].clone();camera.model="test.camera.a".into();
        f.0.change(&scope,"h",PreferenceChange::SetMonitorExcluded{did:camera.did.clone(),excluded:true},&[camera],&[]).unwrap();
        f.0.change(&scope,"h",PreferenceChange::SetMonitorAllHomes{value:true},&[],&[]).unwrap();
        assert!(f.0.view(&scope,"other").unwrap().monitor_all_homes);assert_eq!(f.0.view(&scope,"h").unwrap().monitor.excluded_device_ids,vec!["a"]);
        assert!(!f.0.view(&PreferenceStore::scope("other-account","cn"),"h").unwrap().monitor_all_homes);
        f.0.change(&scope,"other",PreferenceChange::SetMonitorAllHomes{value:false},&[],&[]).unwrap();assert!(!f.0.view(&scope,"h").unwrap().monitor_all_homes);
    }
    #[test]
    fn card_size_saves_directly_while_locked_without_changing_order_or_scene_layout() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("size", "cn");
        let rooms = vec!["r".into()];
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetOrder {
                room_id: "r".into(),
                device_ids: vec!["b".into(), "a".into()],
            },
            &devices(),
            &rooms,
        )
        .unwrap();
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetDragLocked { value: true },
            &devices(),
            &rooms,
        )
        .unwrap();
        for size in [CardSize::Small, CardSize::Large, CardSize::Medium] {
            let view =
                f.0.change(
                    &scope,
                    "h",
                    PreferenceChange::SetCardSize {
                        room_id: "*".into(),
                        did: "a".into(),
                        size,
                    },
                    &devices(),
                    &rooms,
                )
                .unwrap();
            assert_eq!(view.card_size_in_room("*", "a"), size);
            assert_eq!(view.card_size_in_room("r", "a"), CardSize::Medium);
            assert!(view.drag_locked);
            assert_eq!(view.room_orders["r"], vec!["b", "a"]);
            assert!(view.scene_shortcuts.is_empty());
            assert_eq!(f.0.view(&scope, "h").unwrap().room_card_sizes, view.room_card_sizes);
        }
        assert!(f.0.view(&scope, "h").unwrap().room_card_sizes.is_empty());
        assert!(f.0.view(&scope, "other").unwrap().room_card_sizes.is_empty());
        assert!(f
            .0
            .view(&PreferenceStore::scope("other", "cn"), "h")
            .unwrap()
            .room_card_sizes
            .is_empty());
    }
    #[test]
    fn stale_card_size_request_keeps_the_saved_file_unchanged() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("size-stale", "cn");
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetCardSize {
                room_id: "*".into(),
                did: "a".into(),
                size: CardSize::Small,
            },
            &devices(),
            &[],
        )
        .unwrap();
        let before = std::fs::read(f.0.path(&scope).unwrap()).unwrap();
        assert!(f
            .0
            .change(
                &scope,
                "h",
                PreferenceChange::SetCardSize {
                    room_id: "*".into(),
                    did: "missing".into(),
                    size: CardSize::Large
                },
                &devices(),
                &[]
            )
            .is_err());
        assert!(f
            .0
            .change(
                &scope,
                "h",
                PreferenceChange::SetCardSize {
                    room_id: "*".into(),
                    did: "a".into(),
                    size: CardSize::Large
                },
                &[],
                &[]
            )
            .is_err());
        assert_eq!(std::fs::read(f.0.path(&scope).unwrap()).unwrap(), before);
    }
    #[test]
    fn card_layout_is_atomic_scoped_and_rejects_stale_or_locked_edits() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("layout", "cn");
        let room = vec!["r".into()];
        let change = PreferenceChange::SetCardLayout {
            room_id: "r".into(),
            device_ids: vec!["b".into(), "a".into()],
            card_sizes: BTreeMap::from([
                ("a".into(), CardSize::Small),
                ("b".into(), CardSize::Large),
            ]),
            scenes: Some(SceneShortcutLayout {
                scene_ids: vec!["task".into()],
                hidden_scene_ids: vec![],
            }),
            home_monitor_position: None,
        };
        let view =
            f.0.change(&scope, "h", change.clone(), &devices(), &room)
                .unwrap();
        assert_eq!(view.room_card_sizes["r"]["a"], CardSize::Small);
        assert_eq!(view.card_size_in_room("*", "a"), CardSize::Medium);
        assert_eq!(view.room_orders["r"], vec!["b", "a"]);
        assert_eq!(view.scene_shortcuts["r"].scene_ids, vec!["task"]);
        assert!(f.0.view(&scope, "other").unwrap().room_card_sizes.is_empty());
        assert!(f
            .0
            .view(&PreferenceStore::scope("other", "cn"), "h")
            .unwrap()
            .room_card_sizes
            .is_empty());
        assert!(f
            .0
            .change(&scope, "h", change.clone(), &devices()[..1], &room)
            .is_err());
        assert_eq!(f.0.view(&scope, "h").unwrap().room_card_sizes, view.room_card_sizes);
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetDragLocked { value: true },
            &devices(),
            &room,
        )
        .unwrap();
        assert!(f.0.change(&scope, "h", change, &devices(), &room).is_err());
    }
    #[test]
    fn legacy_sizes_remain_the_baseline_with_independent_room_overrides() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("legacy-card-size", "cn");
        let store = &f.0;
        std::fs::create_dir_all(&store.directory).unwrap();
        std::fs::write(store.path(&scope).unwrap(), serde_json::to_vec(&serde_json::json!({
            "version": 1, "scope": scope, "hideOffline": false, "dragLocked": false,
            "homes": {"h": {"cardSizes": {"a": "large"}, "hiddenDeviceIds": [], "roomOrders": {}}}
        })).unwrap()).unwrap();
        let devices = devices();
        let rooms = vec!["r".into(), "other".into()];
        let resize = |room_id: &str, size| store.change(&scope, "h", PreferenceChange::SetCardSize {
            room_id: room_id.into(), did: "a".into(), size,
        }, &devices, &rooms);
        assert_eq!(store.view(&scope, "h").unwrap().card_size_in_room("r", "a"), CardSize::Large);
        resize("r", CardSize::Medium).unwrap();
        let legacy_request = serde_json::from_value(serde_json::json!({
            "operation": "setCardSize", "did": "a", "size": "small"
        })).unwrap();
        store.change(&scope, "h", legacy_request, &devices, &rooms).unwrap();
        assert!(resize("other", CardSize::Small).is_err());
        assert!(resize("?", CardSize::Small).is_err());
        let saved = store.view(&scope, "h").unwrap();
        assert_eq!(saved.card_size_in_room("r", "a"), CardSize::Medium);
        assert_eq!(saved.card_size_in_room("*", "a"), CardSize::Small);
        assert_eq!(saved.card_sizes["a"], CardSize::Large);
        assert_eq!(resize("r", CardSize::Large).unwrap().room_card_sizes.len(), 1);
    }
    #[test]
    fn scene_shortcuts_are_local_scoped_and_reload_in_saved_order() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("one", "cn");
        let other = PreferenceStore::scope("two", "cn");
        let rooms = vec!["living".into(), "bed".into()];
        let change = PreferenceChange::SetSceneShortcuts {
            room_id: "living".into(),
            scene_ids: vec!["bed-task".into(), "living-task".into()],
            hidden_scene_ids: vec!["hidden-task".into()],
        };
        f.0.change(&scope, "home", change, &[], &rooms).unwrap();
        let view = f.0.view(&scope, "home").unwrap();
        assert_eq!(
            view.scene_shortcuts["living"].scene_ids,
            vec!["bed-task", "living-task"]
        );
        assert_eq!(
            view.scene_shortcuts["living"].hidden_scene_ids,
            vec!["hidden-task"]
        );
        assert!(f
            .0
            .view(&scope, "other-home")
            .unwrap()
            .scene_shortcuts
            .is_empty());
        assert!(f.0.view(&other, "home").unwrap().scene_shortcuts.is_empty());
        for (room, ids) in [
            ("missing", vec!["a".into()]),
            ("living", vec!["a".into(), "a".into()]),
        ] {
            assert!(f
                .0
                .change(
                    &scope,
                    "home",
                    PreferenceChange::SetSceneShortcuts {
                        room_id: room.into(),
                        scene_ids: ids,
                        hidden_scene_ids: vec![]
                    },
                    &[],
                    &rooms
                )
                .is_err());
        }
        assert_eq!(
            f.0.view(&scope, "home").unwrap().scene_shortcuts["living"].scene_ids,
            vec!["bed-task", "living-task"]
        );
    }
    #[test]
    fn whole_home_starts_empty_but_accepts_and_reloads_manual_scene_shortcuts() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("one", "cn");
        assert!(f.0.view(&scope, "home").unwrap().scene_shortcuts.is_empty());
        f.0.change(
            &scope,
            "home",
            PreferenceChange::SetSceneShortcuts {
                room_id: "*".into(),
                scene_ids: vec!["living-task".into(), "bed-task".into()],
                hidden_scene_ids: vec![],
            },
            &[],
            &["living".into(), "bed".into()],
        )
        .unwrap();
        let view = f.0.view(&scope, "home").unwrap();
        assert_eq!(
            view.scene_shortcuts["*"].scene_ids,
            vec!["living-task", "bed-task"]
        );
        assert!(!view.scene_shortcuts.contains_key("living"));
        assert!(!view.scene_shortcuts.contains_key("bed"));
    }
    struct Fixture(PreferenceStore);
    impl Fixture {
        fn new() -> Self {
            Self(PreferenceStore {
                directory: std::env::temp_dir().join(format!(
                    "mijia-local-preferences-test-{}",
                    uuid::Uuid::new_v4()
                )),
            })
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.directory);
        }
    }
    fn devices() -> Vec<Device> {
        serde_json::from_value(serde_json::json!([{"did":"a","name":"same","model":"test","online":true,"roomId":"r","roomName":"room"},{"did":"b","name":"same","model":"test","online":false,"roomId":"r","roomName":"room"}])).unwrap()
    }
    #[test]
    fn monitor_defaults_restore_and_account_home_isolation_without_device_changes() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("1", "cn");
        let mut camera = devices()[0].clone();
        camera.model = "xiaomi.camera.c302".into();
        assert!(!f.0.view(&scope, "h").unwrap().monitor.enabled);
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetMonitorEnabled { value: true },
            &[camera.clone()],
            &[],
        )
        .unwrap();
        assert!(f.0.view(&scope, "h").unwrap().monitor.enabled);
        assert!(!f.0.view(&scope, "other").unwrap().monitor.enabled);
        assert!(
            !f.0.view(&PreferenceStore::scope("2", "cn"), "h")
                .unwrap()
                .monitor
                .enabled
        );
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetMonitorExcluded {
                did: camera.did.clone(),
                excluded: true,
            },
            &[camera.clone()],
            &[],
        )
        .unwrap();
        assert!(f
            .0
            .change(
                &scope,
                "h",
                PreferenceChange::SetMonitorEnabled { value: true },
                &[camera.clone()],
                &[]
            )
            .is_err());
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetMonitorEnabled { value: false },
            &[camera],
            &[],
        )
        .unwrap();
        let p = f.0.view(&scope, "h").unwrap();
        assert!(!p.monitor.enabled);
        assert_eq!(p.monitor.excluded_device_ids, ["a"]);
    }

    #[test]
    fn old_documents_migrate_without_losing_order_or_existing_hidden_devices() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("1", "cn");
        std::fs::create_dir_all(&f.0.directory).unwrap();
        let old = serde_json::json!({"version":1,"scope":scope,"hideOffline":true,"dragLocked":false,"homes":{"h":{"hiddenDeviceIds":["b"],"roomOrders":{"r":["b","a"]}}}});
        std::fs::write(f.0.path(&scope).unwrap(), serde_json::to_vec(&old).unwrap()).unwrap();
        let view = f.0.view(&scope, "h").unwrap();
        assert!(!view.split_switches);
        assert!(view.home_hidden_device_ids.is_empty());
        assert_eq!(view.hidden_device_ids, vec!["b"]);
        assert_eq!(view.room_orders["r"], vec!["b", "a"]);
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetHomeHidden {
                did: "a".into(),
                hidden: true,
            },
            &devices(),
            &["r".into()],
        )
        .unwrap();
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetSplitSwitches { value: true },
            &devices(),
            &[],
        )
        .unwrap();
        let reloaded = f.0.view(&scope, "h").unwrap();
        assert!(reloaded.split_switches && reloaded.hide_offline);
        assert_eq!(reloaded.hidden_device_ids, view.hidden_device_ids);
        assert_eq!(reloaded.room_orders, view.room_orders);
        assert_eq!(reloaded.home_hidden_device_ids, vec!["a"]);
        assert!(f
            .0
            .view(&scope, "other-home")
            .unwrap()
            .home_hidden_device_ids
            .is_empty());
        assert!(f.0.view(&scope, "other-home").unwrap().split_switches);
        assert_eq!(
            f.0.view(&PreferenceStore::scope("2", "cn"), "h").unwrap(),
            PreferenceView::default()
        );
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetHomeHidden {
                did: "a".into(),
                hidden: false,
            },
            &[],
            &[],
        )
        .unwrap();
        assert!(f
            .0
            .view(&scope, "h")
            .unwrap()
            .home_hidden_device_ids
            .is_empty());
    }
    #[test]
    fn home_only_visibility_rejects_foreign_devices_and_corrupt_ids() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("1", "cn");
        for did in ["foreign", "", "bad\nidentifier"] {
            assert!(f
                .0
                .change(
                    &scope,
                    "h",
                    PreferenceChange::SetHomeHidden {
                        did: did.into(),
                        hidden: true
                    },
                    &devices(),
                    &[]
                )
                .is_err());
        }
        assert!(!f.0.path(&scope).unwrap().exists());
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetHomeHidden {
                did: "a".into(),
                hidden: true,
            },
            &devices(),
            &[],
        )
        .unwrap();
        let mut document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(f.0.path(&scope).unwrap()).unwrap()).unwrap();
        document["homes"]["h"]["homeHiddenDeviceIds"] = serde_json::json!(["bad\nidentifier"]);
        std::fs::write(
            f.0.path(&scope).unwrap(),
            serde_json::to_vec(&document).unwrap(),
        )
        .unwrap();
        assert!(f.0.view(&scope, "h").is_err());
    }
    #[test]
    fn persists_local_settings_order_and_hidden_ids_without_mutating_inventory() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("1", "cn");
        let devices = devices();
        let rooms = vec!["r".into()];
        assert_eq!(f.0.view(&scope, "h").unwrap(), PreferenceView::default());
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetOrder {
                room_id: "r".into(),
                device_ids: vec!["b".into(), "a".into()],
            },
            &devices,
            &rooms,
        )
        .unwrap();
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetHidden {
                did: "a".into(),
                hidden: true,
            },
            &devices,
            &rooms,
        )
        .unwrap();
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetHideOffline { value: true },
            &devices,
            &rooms,
        )
        .unwrap();
        let reloaded = PreferenceStore {
            directory: f.0.directory.clone(),
        }
        .view(&scope, "h")
        .unwrap();
        assert!(reloaded.hide_offline);
        assert_eq!(reloaded.hidden_device_ids, vec!["a"]);
        assert_eq!(reloaded.room_orders["r"], vec!["b", "a"]);
        assert_eq!(devices[0].did, "a");
        assert!(f
            .0
            .view(&scope, "other-home")
            .unwrap()
            .hidden_device_ids
            .is_empty());
        assert!(f.0.view(&scope, "other-home").unwrap().hide_offline);
        for other in [
            PreferenceStore::scope("2", "cn"),
            PreferenceStore::scope("1", "de"),
        ] {
            assert_eq!(f.0.view(&other, "h").unwrap(), PreferenceView::default());
        }
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetHidden {
                did: "a".into(),
                hidden: false,
            },
            &[],
            &rooms,
        )
        .unwrap();
        f.0.change(&scope, "h", PreferenceChange::ResetOrder, &devices, &rooms)
            .unwrap();
        assert!(f.0.view(&scope, "h").unwrap().room_orders.is_empty());
        assert!(f.0.view(&scope, "h").unwrap().hidden_device_ids.is_empty());
    }
    #[test]
    fn validates_lock_membership_room_duplicates_and_malformed_requests() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("1", "cn");
        let devices = devices();
        let rooms = vec!["r".into()];
        for (room, ids) in [
            ("r", vec!["a", "a"]),
            ("r", vec!["foreign"]),
            ("foreign", vec!["a"]),
            ("?", vec!["a"]),
        ] {
            assert!(f
                .0
                .change(
                    &scope,
                    "h",
                    PreferenceChange::SetOrder {
                        room_id: room.into(),
                        device_ids: ids.into_iter().map(String::from).collect()
                    },
                    &devices,
                    &rooms
                )
                .is_err());
        }
        assert!(f
            .0
            .change(
                &scope,
                "h",
                PreferenceChange::SetHidden {
                    did: "foreign".into(),
                    hidden: true
                },
                &devices,
                &rooms
            )
            .is_err());
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetDragLocked { value: true },
            &devices,
            &rooms,
        )
        .unwrap();
        assert!(f
            .0
            .change(
                &scope,
                "h",
                PreferenceChange::SetOrder {
                    room_id: "r".into(),
                    device_ids: vec!["b".into(), "a".into()]
                },
                &devices,
                &rooms
            )
            .is_err());
        assert!(serde_json::from_value::<PreferenceChange>(
            serde_json::json!({"operation":"setHidden","did":"a","hidden":true,"cloud":true})
        )
        .is_err());
    }
    #[test]
    fn rejects_wrong_scope_corruption_and_invalid_paths_without_overwriting() {
        let f = Fixture::new();
        let scope = PreferenceStore::scope("1", "cn");
        f.0.change(
            &scope,
            "h",
            PreferenceChange::SetHideOffline { value: true },
            &[],
            &[],
        )
        .unwrap();
        let other = PreferenceStore::scope("2", "cn");
        std::fs::copy(f.0.path(&scope).unwrap(), f.0.path(&other).unwrap()).unwrap();
        assert!(f.0.view(&other, "h").is_err());
        assert!(f.0.view("../unsafe", "h").is_err());
        std::fs::write(f.0.path(&scope).unwrap(), b"invalid json").unwrap();
        assert!(f
            .0
            .change(&scope, "h", PreferenceChange::ResetOrder, &[], &[])
            .is_err());
        assert_eq!(
            std::fs::read(f.0.path(&scope).unwrap()).unwrap(),
            b"invalid json"
        );
    }
}
