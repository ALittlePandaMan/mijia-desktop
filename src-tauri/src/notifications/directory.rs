use super::{
    catalog::{self, Signal},
    settings::*,
};
use crate::{
    cloud::Cloud,
    cloud_backoff,
    error::{AppError, Result},
    models::Home,
    spec::SpecRepository,
};
use serde::{Deserialize, Serialize};
use std::{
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
pub struct Entry {
    pub id: String,
    pub name: String,
    pub room: String,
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
impl Directory {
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
#[derive(Default)]
pub struct Cache(
    Mutex<Option<(String, Instant, Directory)>>,
    std::sync::Mutex<tokio_util::sync::CancellationToken>,
);
impl Cache {
    pub async fn get(&self, cloud: Arc<Cloud>, epoch: u64) -> Result<Directory> {
        let key = hash((scope(&cloud.credentials), epoch));
        let cancel = self.1.lock().unwrap().clone();
        let mut lock = self.0.lock().await;
        if cancel.is_cancelled() {
            return Err(AppError::stale());
        }
        if let Some((_, _, d)) = lock
            .as_ref()
            .filter(|(k, t, _)| k == &key && t.elapsed() < Duration::from_secs(300))
        {
            return Ok(d.clone());
        }
        let d = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AppError::stale()),
            result = Box::pin(read(cloud, None, None)) => result?,
        };
        if !d.incomplete {
            *lock = Some((key, Instant::now(), d.clone()))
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
pub async fn read(
    cloud: Arc<Cloud>,
    only: Option<&Preferences>,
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
            let id = hash((&scope, &home.id, &home.owner_id));
            let selected = only.map(|p| {
                p.rules
                    .iter()
                    .filter(|r| r.home == id)
                    .map(|r| r.device.clone())
                    .collect::<Vec<_>>()
            });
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
                    let mut signals = catalog::compile(
                        &d.model,
                        typ,
                        &raw,
                        d.split_route.as_ref().map(|r| r.service_iid),
                    );
                    if signals.is_empty() {
                        continue;
                    }
                    if !typ.split(':').nth(3).is_some_and(catalog::health_device) {
                        signals.push(Signal {
                            id: "online".into(),
                            label: "连接状态".into(),
                            source: "miot-online".into(),
                            unit: String::new(),
                            range: None,
                            event_iid: None,
                            low: None,
                            high: None,
                            siid: 0,
                            iid: 0,
                            kind: catalog::Kind::Online,
                        });
                    }
                    house.devices.push(Entry {
                        id,
                        did: physical.to_string(),
                        target: d.did.clone(),
                        home: home.id.clone(),
                        name: d.name,
                        room: d.room_name,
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
