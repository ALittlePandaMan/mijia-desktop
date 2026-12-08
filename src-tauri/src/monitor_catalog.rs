//! Account-scoped camera metadata. Selecting a scope never starts a stream.
use crate::{
    cloud::Cloud,
    error::{AppError, Result},
    models::{Device, Home},
};
use serde::Serialize;
#[cfg(feature = "desktop")]
use serde::Deserialize;
use std::collections::{HashSet, VecDeque};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Household {
    pub home: Home,
    pub devices: Vec<Device>,
    pub excluded_device_ids: Vec<String>,
    pub device_order: Vec<String>,
    pub order_revision: u64,
    pub error: Option<AppError>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub scope: String,
    pub generation: u64,
    pub all_homes: bool,
    pub device_order: Vec<String>,
    pub order_revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split_lenses: Option<bool>,
    pub homes: Vec<Household>,
    pub available_homes: Vec<HomeChoice>,
    pub incomplete: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shared_incomplete: bool,
}
impl View {
    pub(crate) fn camera_member(&self, scope: &str, generation: u64, home: &str, did: &str) -> Result<(&Home, &Device)> {
        if self.scope != scope || self.generation != generation {
            return Err(AppError::stale());
        }
        self.homes.iter().find(|row| row.home.id == home && row.error.is_none())
            .and_then(|row| row.devices.iter().find(|d| d.did == did && crate::monitor::eligible(d))
                .map(|device| (&row.home, device)))
            .ok_or_else(AppError::stale)
    }
}
#[cfg(feature = "desktop")]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrderRequest {
    pub scope: String,
    pub generation: u64,
    pub home_id: Option<String>,
    pub home_generation: Option<u64>,
    pub device_ids: Vec<String>,
    pub base_revision: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderUpdate {
    pub scope: String,
    pub generation: u64,
    pub home_id: Option<String>,
    pub device_ids: Vec<String>,
    pub revision: u64,
    pub saved: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeChoice {
    pub id: String,
    pub name: String,
    pub shared: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub virtual_shared: bool,
}
#[derive(Clone, Default)]
pub(crate) struct Directory {
    pub homes: Vec<Household>,
    pub choices: Vec<HomeChoice>,
    pub shared_incomplete: bool,
}
#[derive(Default)]
pub struct Catalog {
    cache: Mutex<VecDeque<CachedDirectory>>,
    flight: Mutex<()>,
}

struct CachedDirectory {
    key: String,
    stored_at: Instant,
    directory: Directory,
    all_homes: bool,
}

const CACHE_CAPACITY: usize = 8;
impl Catalog {
    pub(crate) async fn load(
        &self,
        key: String,
        force: bool,
        cloud: Arc<Cloud>,
        home_id: Option<&str>,
    ) -> Result<Directory> {
        self.cached(key, force, home_id.is_none(), || fetch(cloud, home_id)).await
    }
    pub(crate) async fn order_ids(&self, key: &str, home_id: Option<&str>) -> Result<HashSet<String>> {
        let cache = self.cache.lock().await;
        let directory = &cache.iter().find(|entry| entry.key == key)
            .ok_or_else(AppError::stale)?.directory;
        if directory.shared_incomplete {
            return Err(AppError::stale());
        }
        order_ids(&directory.homes, home_id)
    }

    async fn cached<F, Fut>(&self, key: String, force: bool, all_homes: bool, fetch: F) -> Result<Directory>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<Directory>>,
    {
        let requested = Instant::now();
        let _flight = self.flight.lock().await;
        if let Some(entry) = self.cache.lock().await.iter().find(|entry| {
            entry.key == key && entry.stored_at.elapsed() < Duration::from_secs(300)
                && (!force || entry.stored_at >= requested)
        }) {
            return Ok(entry.directory.clone());
        }
        let homes = fetch().await?;
        let mut cache = self.cache.lock().await;
        cache.retain(|entry| entry.key != key);
        cache.push_front(CachedDirectory { key, stored_at: Instant::now(), directory: homes.clone(), all_homes });
        if cache.len() > CACHE_CAPACITY {
            let latest_all = cache.iter().position(|entry| entry.all_homes);
            let oldest = cache.len() - 1;
            cache.remove(if latest_all == Some(oldest) { oldest - 1 } else { oldest });
        }
        Ok(homes)
    }
}
pub(crate) fn lens_key(did: &str, lens: u8) -> String {
    format!("@lens:{lens}:{did}")
}

pub(crate) fn order_device_ids<'a>(devices: impl Iterator<Item = &'a Device>) -> HashSet<String> {
    devices.filter(|device| crate::monitor::eligible(device)).flat_map(|device| {
        std::iter::once(device.did.clone()).chain(crate::camera::profiles::lenses(&device.model)
            .iter().filter(|lens| lens.id != 0).map(|lens| lens_key(&device.did, lens.id)))
    }).collect()
}

pub(crate) fn selection_lens(device: &Device, key: &str) -> Option<u8> {
    crate::camera::profiles::lenses(&device.model).iter()
        .find(|lens| lens_key(&device.did, lens.id) == key).map(|lens| lens.id)
}

pub(crate) fn camera_selected(device: &Device, excluded: &[String], split_lenses: bool) -> bool {
    let lenses = crate::camera::profiles::lenses(&device.model);
    crate::monitor::eligible(device) && !excluded.contains(&device.did)
        && (!split_lenses || lenses.len() < 2
            || lenses.iter().any(|lens| !excluded.contains(&lens_key(&device.did, lens.id))))
}

fn order_ids(homes: &[Household], home_id: Option<&str>) -> Result<HashSet<String>> {
    if let Some(id) = home_id {
        let home = homes.iter().find(|home| home.home.id == id && home.error.is_none()).ok_or_else(AppError::stale)?;
        return Ok(order_device_ids(home.devices.iter()));
    }
    if homes.iter().any(|home| home.error.is_some()) {
        return Err(AppError::stale());
    }
    Ok(order_device_ids(homes.iter().flat_map(|home| &home.devices)))
}

async fn fetch(cloud: Arc<Cloud>, home_id: Option<&str>) -> Result<Directory> {
    let mut homes = cloud.real_homes().await?;
    // Classify shared membership once against the complete directory.
    let (shared, shared_incomplete) = match cloud.shared_monitor_devices(&homes).await {
        Ok(devices) => (devices, false),
        Err(error) if error.kind == "authExpired" => return Err(error),
        Err(_) => (vec![], true),
    };
    if homes.is_empty() && !shared.is_empty() {
        homes.push(Home::shared_devices());
    }
    let choices = homes.iter().map(|home| HomeChoice {
        id: home.id.clone(),
        name: home.name.clone(),
        shared: home.shared,
        virtual_shared: home.virtual_shared,
    }).collect();
    if let Some(home_id) = home_id {
        homes.retain(|home| home.id == home_id);
        if homes.is_empty() {
            return Err(AppError::new("permissionDenied", "当前账号无法访问此家庭。", false));
        }
    }
    let metadata_cloud = cloud.clone();
    let mut homes = collect(homes, move |home| {
        let cloud = metadata_cloud.clone();
        async move {
            if home.is_shared_devices() { Ok(vec![]) } else { cloud.monitor_devices(&home).await }
        }
    })
    .await?;
    // One model batch across all homes, using the same account-scoped image
    // cache as home cards. Preserve each membership's custom cover and identity.
    let mut cameras: Vec<_> = homes
        .iter()
        .flat_map(|home| home.devices.iter().cloned())
        .collect();
    let ordinary_count = cameras.len();
    cameras.extend(shared);
    cloud.attach_artwork(&mut cameras).await?;
    let shared = cameras.split_off(ordinary_count);
    for (device, artwork) in homes
        .iter_mut()
        .flat_map(|home| &mut home.devices)
        .zip(cameras)
    {
        *device = artwork;
    }
    for home in homes.iter_mut().filter(|home| home.error.is_none()) {
        crate::cloud::append_shared_room_devices(&mut home.devices, &shared);
    }
    Ok(Directory { homes, choices, shared_incomplete })
}
async fn collect<F, Fut>(homes: Vec<Home>, load: F) -> Result<Vec<Household>>
where
    F: Fn(Home) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = Result<Vec<Device>>> + Send + 'static,
{
    let mut result = vec![];
    for chunk in homes.chunks(3) {
        let mut jobs = tokio::task::JoinSet::new();
        for (index, home) in chunk.iter().cloned().enumerate() {
            let load = load.clone();
            jobs.spawn(async move {
                let devices = load(home.clone()).await;
                (index, home, devices)
            });
        }
        let mut rows = vec![];
        while let Some(job) = jobs.join_next().await {
            let (index, home, devices) = job.map_err(|_| AppError::stale())?;
            let (devices, error) = match devices {
                Ok(d) => (
                    d.into_iter().filter(crate::monitor::eligible).collect(),
                    None,
                ),
                Err(e) if e.kind == "authExpired" => return Err(e),
                Err(e) => (vec![], Some(e)),
            };
            rows.push((
                index,
                Household {
                    home,
                    devices,
                    error,
                    excluded_device_ids: vec![], device_order: vec![], order_revision: 0,
                },
            ));
        }
        rows.sort_by_key(|(index, _)| *index);
        result.extend(rows.into_iter().map(|(_, home)| home));
    }
    Ok(result)
}
/// A repeated DID uses the first selected real household, including its permissions.
pub fn selected(homes: &[Household]) -> Vec<(Home, Device)> {
    selected_members(homes, false)
        .map(|(home, device)| ((*home).clone(), (*device).clone()))
        .collect()
}

fn selected_members(homes: &[Household], split_lenses: bool) -> impl Iterator<Item = (&Home, &Device)> {
    let mut seen = std::collections::HashSet::new();
    homes
        .iter()
        .filter(|h| h.error.is_none())
        .flat_map(move |h| {
            h.devices
                .iter()
                .filter(move |d| camera_selected(d, &h.excluded_device_ids, split_lenses))
                .map(move |d| (&h.home, d))
        })
        .filter(move |&(_, d)| seen.insert(d.did.as_str()))
}

pub(crate) fn selected_devices(homes: &[Household], dids: &[String], split_lenses: bool) -> Result<Vec<(Home, Device)>> {
    let requested: std::collections::HashSet<_> = dids.iter().map(String::as_str).collect();
    let mut members: std::collections::HashMap<_, _> = selected_members(homes, split_lenses)
        .filter(|(_, device)| requested.contains(device.did.as_str()))
        .map(|(home, device)| (device.did.as_str(), (home, device)))
        .collect();
    // Removing a member also rejects duplicate IDs without losing request order.
    dids.iter()
        .map(|did| {
            members.remove(did.as_str())
                .map(|(home, device)| ((*home).clone(), (*device).clone()))
                .ok_or_else(AppError::stale)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn home(id: &str) -> Home {
        serde_json::from_value(
            serde_json::json!({"id":id,"name":id,"ownerId":"1","rooms":[],"shared":false}),
        )
        .unwrap()
    }
    fn device(did: &str) -> Device {
        serde_json::from_value(serde_json::json!({"did":did,"name":"same","model":"fixture.camera.a","online":true,"roomId":"r","roomName":"room"})).unwrap()
    }
    #[test]
    fn camera_group_keeps_membership_and_permissions_independent_of_wall_selection() {
        let mut shared = device("c");
        shared.shared_read_only = true;
        let view = View {
            scope: "account".into(), generation: 7, all_homes: false, device_order: vec![], order_revision: 0, split_lenses: None, incomplete: true, shared_incomplete: false,
            available_homes: vec![], homes: vec![
                Household { home: home("one"), devices: vec![shared], excluded_device_ids: vec!["c".into()], device_order: vec![], order_revision: 0, error: None },
                Household { home: home("two"), devices: vec![device("other")], excluded_device_ids: vec![], device_order: vec![], order_revision: 0, error: Some(AppError::stale()) },
            ],
        };
        assert!(view.camera_member("account", 7, "one", "c").unwrap().1.shared_read_only);
        assert!(view.camera_member("account", 7, "two", "c").is_err());
        assert!(view.camera_member("account", 7, "two", "other").is_err());
        assert!(view.camera_member("different", 7, "one", "c").is_err());
        assert!(view.camera_member("account", 8, "one", "c").is_err());
    }
    #[test]
    fn monitor_selection_keeps_requested_order_and_original_household_permissions() {
        let mut shared = device("shared");
        shared.shared_read_only = true;
        let homes = vec![
            Household {
                home: home("shared-home"), devices: vec![shared, device("excluded")],
                excluded_device_ids: vec!["excluded".into()], device_order: vec![], order_revision: 0, error: None,
            },
            Household {
                home: home("other-home"), devices: vec![device("shared"), device("other"), device("unselected")],
                excluded_device_ids: vec![], device_order: vec![], order_revision: 0, error: None,
            },
            Household {
                home: home("missing-home"), devices: vec![device("unavailable")],
                excluded_device_ids: vec![], device_order: vec![], order_revision: 0, error: Some(AppError::stale()),
            },
        ];
        let members = selected_devices(&homes, &["other".into(), "shared".into()], false).unwrap();
        let routes: Vec<_> = members.iter().map(|(h, d)| (h.id.as_str(), d.did.as_str())).collect();
        assert_eq!(routes, vec![("other-home", "other"), ("shared-home", "shared")]);
        assert!(members[1].1.shared_read_only);
        for invalid in ["excluded", "unavailable", "unknown"] {
            assert!(selected_devices(&homes, &["other".into(), invalid.into()], false).is_err());
        }
    }

    #[test]
    fn monitoring_admits_the_full_verified_roster_beyond_one_display_page() {
        let ids = (0..21).map(|n| n.to_string()).collect::<Vec<_>>();
        let homes = [Household {
            home: home("test"),
            devices: ids.iter().map(|id| device(id)).collect(),
            excluded_device_ids: vec![], device_order: vec![], order_revision: 0,
            error: None,
        }];
        assert!(crate::monitor::valid_selection(&ids));
        let devices = selected_devices(&homes, &ids, false).unwrap();
        assert_eq!(devices.into_iter().map(|(_, d)| d.did).collect::<Vec<_>>(), ids);
        assert!(!crate::monitor::valid_selection(&[]));
        assert!(!crate::monitor::valid_selection(&["one".into(), "one".into()]));
    }

    #[test]
    fn split_selection_uses_the_next_household_only_when_both_lenses_are_excluded() {
        let mut camera = device("dual");
        camera.model = "chuangmi.camera.068ac1".into();
        let mut first = Household {
            home: home("first"), devices: vec![camera.clone()],
            excluded_device_ids: vec![lens_key("dual", 0)],
            device_order: vec![], order_revision: 0, error: None,
        };
        let second = Household {
            home: home("second"), devices: vec![camera], excluded_device_ids: vec![],
            device_order: vec![], order_revision: 0, error: None,
        };
        assert_eq!(selected_devices(&[first.clone(), second.clone()], &["dual".into()], true).unwrap()[0].0.id, "first");
        first.excluded_device_ids.push(lens_key("dual", 10));
        let homes = [first, second];
        assert_eq!(selected_devices(&homes, &["dual".into()], true).unwrap()[0].0.id, "second");
        assert_eq!(selected_devices(&homes, &["dual".into()], false).unwrap()[0].0.id, "first");
    }

    #[tokio::test]
    async fn an_expired_account_is_not_cached_as_a_partial_household_result() {
        let result = collect(vec![home("a"), home("b")], |home| async move {
            if home.id == "b" { Err(AppError::auth()) } else { Ok(vec![device("a")]) }
        }).await;
        assert_eq!(result.err().unwrap().kind, "authExpired");
    }
    #[tokio::test]
    async fn three_households_at_most_partial_failure_order_and_first_selected_identity() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let rows = collect((0..7).map(|i| home(&i.to_string())).collect(), {
            let active = active.clone();
            let peak = peak.clone();
            move |home| {
                let active = active.clone();
                let peak = peak.clone();
                async move {
                    peak.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    if home.id == "2" {
                        Err(AppError::stale())
                    } else {
                        Ok(vec![device(&home.id)])
                    }
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(peak.load(Ordering::SeqCst), 3);
        assert_eq!(
            rows.iter().map(|h| h.home.id.as_str()).collect::<Vec<_>>(),
            vec!["0", "1", "2", "3", "4", "5", "6"]
        );
        assert!(rows[2].error.is_some());
        assert_eq!(selected(&rows).len(), 6);
        let mut first = device("same");
        first.shared_read_only = true;
        let mut rows = vec![
            Household {
                home: home("a"),
                devices: vec![first],
                excluded_device_ids: vec![], device_order: vec![], order_revision: 0,
                error: None,
            },
            Household {
                home: home("b"),
                devices: vec![device("same")],
                excluded_device_ids: vec![], device_order: vec![], order_revision: 0,
                error: None,
            },
        ];
        assert!(selected(&rows)[0].1.shared_read_only);
        assert_eq!(selected(&rows).len(), 1);
        rows[0].excluded_device_ids.push("same".into());
        assert_eq!(selected(&rows)[0].0.id, "b");
        rows[1].excluded_device_ids.push("same".into());
        assert!(selected(&rows).is_empty());
    }
    #[tokio::test]
    async fn cache_coalesces_and_isolates_accounts_and_does_not_cache_errors() {
        let cache = Catalog::default();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let fetch = || async {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::task::yield_now().await;
            Ok(Directory::default())
        };
        let (a, b) = tokio::join!(
            cache.cached("a".into(), false, true, fetch),
            cache.cached("a".into(), false, true, fetch)
        );
        a.unwrap();
        b.unwrap();
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        cache.cached("b".into(), false, false, fetch).await.unwrap();
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert!(cache
            .cached("c".into(), false, false, || async { Err(AppError::stale()) })
            .await
            .is_err());
        cache.cached("c".into(), false, false, fetch).await.unwrap();
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }
}
