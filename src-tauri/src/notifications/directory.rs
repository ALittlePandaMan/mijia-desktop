use super::{
    catalog::{self, Signal},
    settings::*,
};
use crate::{
    cloud::Cloud,
    cloud_backoff,
    error::{AppError, Result},
    models::{Device, Home},
    spec::SpecRepository,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Directory {
    pub homes: Vec<House>,
    pub incomplete: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct House {
    pub id: String,
    pub name: String,
    pub devices: Vec<Entry>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artwork {
    model: String,
    spec_type: Option<String>,
    icon: Option<String>,
    custom_icon: Option<String>,
    product_icon: Option<String>,
}
impl From<&Device> for Artwork {
    fn from(d: &Device) -> Self {
        Self {
            model: d.model.clone(),
            spec_type: d.spec_type.clone(),
            icon: d.icon.clone(),
            custom_icon: d.custom_icon.clone(),
            product_icon: d.product_icon.clone(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<Artwork>,
    pub room: String,
    #[serde(rename = "roomId")]
    pub room_id: String,
    pub signals: Vec<Signal>,
    #[serde(skip)]
    pub did: String,
    #[serde(skip)]
    pub target: String,
    #[serde(skip)]
    pub home: String,
}
#[derive(Clone)]
pub struct Binding {
    pub signal: Signal,
    pub did: String,
    pub selection: Selection,
}
impl Binding {
    pub fn key(&self) -> String {
        hash((
            &self.did,
            &self.signal.id,
            &self.selection.home,
            &self.selection.device,
            self.selection.low,
            self.selection.high,
        ))
    }
}
pub fn home_key(account: &str, id: &str, owner: &str) -> String {
    hash((account, id, owner))
}

fn room(home: &Home, id: &str) -> (String, String) {
    if home.is_shared_devices() {
        return (
            crate::models::SHARED_DEVICES_ROOM_ID.into(),
            crate::models::SHARED_DEVICES_ROOM_NAME.into(),
        );
    }
    home.rooms
        .iter()
        .find(|r| !id.is_empty() && r.id == id && id != crate::models::SHARED_DEVICES_ROOM_ID)
        .map(|r| (r.id.clone(), r.name.clone()))
        .unwrap_or_else(|| (String::new(), "未分配".into()))
}

impl Directory {
    // Apply the active home's artwork to the returned copy only. Shared
    // devices must still belong to its snapshot, even on a catalog cache hit.
    pub fn apply_inventory(&mut self, devices: &[Device]) {
        let inventory: HashMap<_, _> = devices
            .iter()
            .map(|d| {
                (
                    (d.did.as_str(), d.control_did(), d.is_individually_shared()),
                    d,
                )
            })
            .collect();
        for h in &mut self.homes {
            h.devices.retain_mut(|entry| {
                let shared = entry.home == crate::models::SHARED_DEVICES_HOME_ID;
                let key = (entry.target.as_str(), entry.did.as_str(), shared);
                let Some(&device) = inventory.get(&key) else {
                    return !shared;
                };
                if let Some(art) = entry.artwork.as_mut().filter(|a| a.model == device.model) {
                    if let Some(custom) = &device.custom_icon {
                        art.custom_icon = Some(custom.clone());
                    }
                    if let Some(icon) = &device.icon {
                        art.icon = Some(icon.clone());
                    }
                    if let Some(product) = &device.product_icon {
                        art.product_icon = Some(product.clone());
                    }
                }
                true
            });
        }
        self.homes.retain(|h| !h.devices.is_empty());
    }
    pub fn find(&self, r: &Selection) -> Option<&Entry> {
        self.homes
            .iter()
            .find(|h| h.id == r.home)?
            .devices
            .iter()
            .find(|d| d.id == r.device)
    }
    pub fn bindings(&self, p: &Preferences) -> Vec<Binding> {
        let mut seen = std::collections::HashSet::new();
        p.rules
            .iter()
            .filter_map(|r| {
                let d = self.find(r)?;
                let signal = d.signals.iter().find(|s| r.validate(s))?;
                if !seen.insert((&d.did, &signal.id)) {
                    return None;
                }
                Some(Binding {
                    signal: signal.clone(),
                    did: d.did.clone(),
                    selection: r.clone(),
                })
            })
            .collect()
    }
}
struct Cached {
    account: String,
    at: Instant,
    homes: BTreeSet<String>,
    directory: Directory,
}
#[derive(Default)]
pub struct Cache(
    Mutex<Option<Cached>>,
    std::sync::Mutex<tokio_util::sync::CancellationToken>,
);
impl Cache {
    pub async fn get(
        &self,
        cloud: Arc<Cloud>,
        epoch: u64,
        homes: BTreeSet<String>,
    ) -> Result<Directory> {
        let key = hash((scope(&cloud.credentials), epoch));
        let cancel = self.1.lock().unwrap().clone();
        let mut lock = self.0.lock().await;
        if cancel.is_cancelled() {
            return Err(AppError::stale());
        }
        if let Some(cached) = lock.as_ref().filter(|c| {
            c.account == key
                && c.at.elapsed() < Duration::from_secs(300)
                && homes.is_subset(&c.homes)
        }) {
            let mut d = cached.directory.clone();
            d.homes.retain(|h| homes.contains(&h.id));
            return Ok(d);
        }
        let d = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AppError::stale()),
            result = Box::pin(read(cloud, Filter::Catalog(&homes), None)) => result?,
        };
        if !d.incomplete {
            *lock = Some(Cached {
                account: key,
                at: Instant::now(),
                homes,
                directory: d.clone(),
            })
        }
        Ok(d)
    }
    pub fn clear(&self) {
        std::mem::take(&mut *self.1.lock().unwrap()).cancel();
        if let Ok(mut cached) = self.0.try_lock() {
            *cached = None;
        }
    }
}
const MAX_PARALLEL: usize = 3;
pub enum Filter<'a> {
    Catalog(&'a BTreeSet<String>),
    Subscribed(&'a Preferences),
}
pub async fn read(
    cloud: Arc<Cloud>,
    filter: Filter<'_>,
    progress: Option<tokio::sync::mpsc::Sender<Directory>>,
) -> Result<Directory> {
    if let Some(e) = cloud.backoff.pause() {
        return Err(e);
    }
    let homes = Arc::new(Box::pin(cloud.real_homes()).await?);
    let specs = Arc::new(std::sync::OnceLock::new());
    let scope = scope(&cloud.credentials);
    let mut queue = homes
        .iter()
        .cloned()
        .chain([Home::shared_devices()])
        .filter_map(|home| {
            let id = home_key(&scope, &home.id, &home.owner_id);
            let selected = match &filter {
                Filter::Catalog(keys) if !keys.contains(&id) => return None,
                Filter::Catalog(_) => None,
                Filter::Subscribed(p) => Some(
                    p.rules
                        .iter()
                        .filter(|r| r.home == id)
                        .map(|r| r.device.clone())
                        .collect::<Vec<_>>(),
                ),
            };
            if selected.as_ref().is_some_and(Vec::is_empty) {
                return None;
            }
            Some((home, id, selected))
        });
    let mut result = Directory::default();
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        while tasks.len() < MAX_PARALLEL {
            let Some((home, id, selected)) = queue.next() else {
                break;
            };
            let (cloud, specs, homes) = (cloud.clone(), specs.clone(), homes.clone());
            tasks.spawn(Box::pin(async move {
                let mut house = House {
                    id,
                    name: home.name.clone(),
                    devices: vec![],
                };
                let mut incomplete = false;
                let members = Box::pin(cloud.notification_members(&home, &homes)).await?;
                for d in members {
                    let physical = d.control_did();
                    if d.group_members.as_ref().is_some_and(|g| !g.is_empty())
                        || physical.is_empty()
                        || physical.len() > 128
                        || !physical
                            .bytes()
                            .all(|x| x.is_ascii_alphanumeric() || b"_.:-".contains(&x))
                    {
                        continue;
                    }
                    let id = hash((
                        &house.id,
                        &d.did,
                        physical,
                        &d.model,
                        &d.owner_id,
                        &d.spec_type,
                    ));
                    if selected.as_ref().is_some_and(|ids| !ids.contains(&id)) {
                        continue;
                    }
                    let specs = specs
                        .get_or_init(SpecRepository::new)
                        .as_ref()
                        .map_err(Clone::clone)?;
                    let raw = if let Some(raw) = specs.cached_instance(&d).await {
                        Some(raw)
                    } else {
                        match Box::pin(specs.published_type(&d)).await {
                            Ok(Some(t)) => Box::pin(specs.instance(&t)).await.ok(),
                            _ => None,
                        }
                    };
                    let Some(raw) = raw else {
                        if selected.is_some() || d.spec_type.is_some() {
                            incomplete = true
                        }
                        continue;
                    };
                    let typ = d
                        .spec_type
                        .as_deref()
                        .or_else(|| raw["type"].as_str())
                        .unwrap_or_default();
                    let signals = catalog::compile(
                        &d.model,
                        typ,
                        &raw,
                        d.split_route.as_ref().map(|r| r.service_iid),
                    );
                    // Only the worker needs to distinguish a resolved device whose old
                    // rules have retired from a device missing due to a failed read.
                    if signals.is_empty() && selected.is_none() {
                        continue;
                    }
                    let (room_id, room) = room(&home, &d.room_id);
                    house.devices.push(Entry {
                        id,
                        did: physical.to_string(),
                        target: d.did.clone(),
                        home: home.id.clone(),
                        artwork: selected.is_none().then(|| Artwork::from(&d)),
                        name: d.name,
                        room_id,
                        room,
                        signals,
                    })
                }
                Ok::<_, AppError>((house, incomplete))
            }));
        }
        let Some(row) = tasks.join_next().await else {
            break;
        };
        match row.map_err(|_| AppError::stale())? {
            Ok((h, incomplete)) => {
                result.incomplete |= incomplete;
                if !h.devices.is_empty() {
                    result.homes.push(h);
                    if let Some(tx) = &progress {
                        let _ = tx.send(result.clone()).await;
                    }
                }
            }
            Err(e) if cloud_backoff::limited(&e) || e.kind == "authExpired" => return Err(e),
            Err(_) => result.incomplete = true,
        }
    }
    result.homes.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Room, SHARED_DEVICES_ROOM_ID};

    #[test]
    fn rooms_use_verified_membership_even_when_names_collide() {
        let mut home = Home::shared_devices();
        assert_eq!(room(&home, "elsewhere").0, SHARED_DEVICES_ROOM_ID);
        home.id = "11".into();
        home.virtual_shared = false;
        home.rooms = ["1", "2"]
            .map(|id| Room {
                id: id.into(),
                name: "卧室".into(),
            })
            .to_vec();
        assert_eq!(room(&home, "2"), ("2".into(), "卧室".into()));
        assert_eq!(room(&home, "foreign"), (String::new(), "未分配".into()));
    }
}
