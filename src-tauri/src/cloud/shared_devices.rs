//! Account-scoped GUI inventory. The MiClaw directory has its own transport.
use super::{parse_device, Cloud, DeviceInventory};
use crate::{
    error::{AppError, Result},
    models::{id, Device, Home},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    net::Ipv4Addr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

pub(super) const PATH: &str = "/v2/home/device_list_page";
const MAX_PAGES: usize = 100;
const MEMBERSHIP_TTL: Duration = Duration::from_secs(300);
const COALESCE: Duration = Duration::from_secs(2);
const DEADLINE: Duration = Duration::from_secs(12);

#[derive(Default)]
pub(super) struct Directory(Mutex<Cache>);

#[derive(Default)]
struct Cache {
    members: Option<Membership>,
    inventory: Option<(Instant, Arc<Inventory>)>,
}

struct Membership {
    at: Instant,
    signature: String,
    dids: HashSet<String>,
    incomplete: Vec<Home>,
}

impl Membership {
    fn from_homes(homes: &[Home]) -> Self {
        let mut source: Vec<_> = homes
            .iter()
            .map(|home| {
                let mut rooms: Vec<_> = home.room_devices.keys().collect();
                rooms.sort_unstable();
                let mut dids = home.dids.clone();
                if let Some(dids) = dids.as_mut() {
                    dids.sort_unstable();
                }
                (&home.id, &home.owner_id, dids, rooms)
            })
            .collect();
        source.sort_unstable_by_key(|(id, ..)| *id);
        Self {
            at: Instant::now(),
            signature: crate::mcp_core::fingerprint(&source),
            dids: homes
                .iter()
                .flat_map(|home| {
                    home.dids
                        .iter()
                        .flatten()
                        .chain(home.room_devices.keys())
                        .cloned()
                })
                .collect(),
            incomplete: homes
                .iter()
                .filter(|home| home.dids.is_none())
                .cloned()
                .collect(),
        }
    }

    async fn complete(&mut self, cloud: &Cloud) -> Result<()> {
        while let Some(home) = self.incomplete.last() {
            let inventory = cloud.real_device_inventory(home).await?;
            for device in inventory.devices {
                self.dids.insert(device.control_did().into());
                self.dids.insert(device.did);
            }
            self.incomplete.pop();
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Inventory {
    pub(super) devices: DeviceInventory,
    pub(super) hosts: BTreeMap<String, Ipv4Addr>,
}

impl Directory {
    pub(super) async fn read(
        &self,
        cloud: &Cloud,
        homes: Option<&[Home]>,
    ) -> Result<Arc<Inventory>> {
        tokio::time::timeout(DEADLINE, self.read_inner(cloud, homes))
            .await
            .map_err(|_| AppError::new("network", "读取共享设备超时。", true))?
    }

    async fn read_inner(&self, cloud: &Cloud, homes: Option<&[Home]>) -> Result<Arc<Inventory>> {
        let mut cache = self.0.lock().await;
        if let Some(homes) = homes {
            let next = Membership::from_homes(homes);
            if cache.members.as_ref().is_none_or(|previous| {
                previous.signature != next.signature || previous.at.elapsed() >= MEMBERSHIP_TTL
            }) {
                cache.members = Some(next);
                cache.inventory = None;
            }
        }
        if let Some((at, inventory)) = &cache.inventory {
            if at.elapsed() < COALESCE {
                return Ok(inventory.clone());
            }
        }
        let rows = read_pages(cloud).await?;
        let candidates = candidates(rows, &cloud.credentials.user_id);
        let inventory = if candidates
            .iter()
            .any(|(_, device)| is_foreign(device, &cloud.credentials.user_id))
        {
            if cache
                .members
                .as_ref()
                .is_none_or(|m| m.at.elapsed() >= MEMBERSHIP_TTL)
            {
                cache.members = Some(Membership::from_homes(&cloud.real_homes().await?));
            }
            let members = cache.members.as_mut().ok_or_else(AppError::protocol)?;
            if candidates.iter().any(|(_, device)| {
                is_foreign(device, &cloud.credentials.user_id)
                    && !members.dids.contains(&device.did)
                    && !members.dids.contains(device.control_did())
            }) {
                members.complete(cloud).await?;
            }
            collect(candidates, &members.dids, &cloud.credentials.user_id)
        } else {
            Inventory::default()
        };
        let inventory = Arc::new(inventory);
        cache.inventory = Some((Instant::now(), inventory.clone()));
        Ok(inventory)
    }
}

async fn read_pages(cloud: &Cloud) -> Result<Vec<Value>> {
    let mut result = Vec::new();
    let mut cursor = String::new();
    let mut seen = HashSet::new();
    for _ in 0..MAX_PAGES {
        let mut query =
            json!({"limit":200,"get_split_device":true,"get_third_device":true,"dids":[]});
        if !cursor.is_empty() {
            query["start_did"] = json!(cursor);
        }
        let mut page = cloud.request(PATH, query).await?;
        match page.get_mut("list") {
            Some(Value::Array(rows)) if rows.len() <= 200 => result.append(rows),
            _ => return Err(AppError::protocol()),
        }
        match page.get("has_more") {
            Some(Value::Bool(false)) => return Ok(result),
            Some(Value::Bool(true)) => {}
            _ => return Err(AppError::protocol()),
        }
        cursor = id(&page["next_start_did"]);
        if cursor.is_empty() || cursor.len() > 256 || !seen.insert(cursor.clone()) {
            return Err(pagination());
        }
    }
    Err(pagination())
}

fn pagination() -> AppError {
    AppError::new("pagination", "共享设备分页未完成。", true)
}

fn is_foreign(device: &Device, user_id: &str) -> bool {
    device
        .owner_id
        .as_deref()
        .is_some_and(|owner| owner != user_id)
}

fn candidates(rows: Vec<Value>, user_id: &str) -> Vec<(Value, Device)> {
    let home = Home::shared_devices();
    rows.into_iter()
        .filter_map(|raw| {
            let mut device = parse_device(&raw, &home).ok()?;
            if is_foreign(&device, user_id) && raw["permitLevel"].as_u64().is_none() {
                device.shared_read_only = true;
            }
            Some((raw, device))
        })
        .collect()
}

fn collect(
    candidates: Vec<(Value, Device)>,
    members: &HashSet<String>,
    user_id: &str,
) -> Inventory {
    let mut routes = HashMap::<String, Vec<String>>::new();
    let mut bindings = HashMap::new();
    let mut ambiguous = HashSet::new();
    for (_, device) in &candidates {
        let physical = device.control_did();
        if physical != device.did {
            routes
                .entry(device.did.clone())
                .or_default()
                .push(physical.into());
            routes
                .entry(physical.into())
                .or_default()
                .push(device.did.clone());
        }
        let binding = (&device.owner_id, physical, device.shared_read_only);
        if bindings
            .insert(&device.did, binding)
            .is_some_and(|old| old != binding)
        {
            ambiguous.insert(device.did.clone());
        }
    }
    let mut real = members.clone();
    let mut linked: Vec<_> = members
        .iter()
        .filter(|did| routes.contains_key(*did))
        .cloned()
        .collect();
    while let Some(did) = linked.pop() {
        for neighbor in routes.remove(&did).into_iter().flatten() {
            if real.insert(neighbor.clone()) {
                linked.push(neighbor);
            }
        }
    }
    let mut result = Inventory::default();
    let mut seen = HashSet::new();
    for (raw, device) in candidates {
        if !is_foreign(&device, user_id)
            || real.contains(&device.did)
            || ambiguous.contains(&device.did)
        {
            continue;
        }
        if let Some(ip) = raw["localip"]
            .as_str()
            .and_then(|ip| ip.parse::<Ipv4Addr>().ok())
            .filter(|ip| ip.is_private() && !ip.is_broadcast())
        {
            result.hosts.entry(device.did.clone()).or_insert(ip);
        }
        result.devices.observe(&raw, device, &mut seen);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Credentials;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn cloud(
        request: impl Fn(&str, Option<Value>) -> Result<Value> + Send + Sync + 'static,
    ) -> Cloud {
        Cloud::new(Credentials {
            user_id: "1".into(),
            security: "Zml4dHVyZQ==".into(),
            service_token: "fixture".into(),
            region: "cn".into(),
            device_id: "fixture".into(),
            service_id: "mijia".into(),
            c_user_id: "fixture".into(),
        })
        .unwrap()
        .with_test_request(request)
    }

    fn homes() -> Value {
        json!({"homelist":[{"id":10,"uid":1,"dids":["home-parent"],"roomlist":[]}],
            "share_home_list":[{"id":20,"uid":2,"dids":[],"roomlist":[{"id":21,"dids":["room-child"]}]}]})
    }

    fn device(did: &str, owner: u32) -> Value {
        json!({"did":did,"model":"fixture.camera.v1","spec_type":"urn:miot-spec-v2:device:camera:0000A01C:fixture:1",
            "isOnline":true,"owner":{"userid":owner},"localip":"192.168.10.20","icon":"https://example.invalid/image.png"})
    }

    fn split(did: &str, parent: &str) -> Value {
        let mut raw = device(did, 2);
        raw["extra"] = json!({"split":{"parentId":parent,"moduleId":2}});
        raw
    }

    #[tokio::test]
    async fn pages_filter_real_members_and_share_the_membership_index_with_camera_refresh() {
        let lists = Arc::new(AtomicUsize::new(0));
        let pages = Arc::new(AtomicUsize::new(0));
        let cloud = cloud({
            let (lists, pages) = (lists.clone(), pages.clone());
            move |path, query| match path {
                "/v2/homeroom/gethome_merged" => {
                    lists.fetch_add(1, Ordering::SeqCst);
                    Ok(homes())
                }
                PATH => {
                    pages.fetch_add(1, Ordering::SeqCst);
                    let query = query.unwrap();
                    assert_eq!(query["dids"], json!([]));
                    assert_eq!(query["get_split_device"], true);
                    if query["start_did"] == "next" {
                        let mut writable = device("writer", 3);
                        writable["permitLevel"] = json!(16);
                        writable["localip"] = json!("8.8.8.8");
                        let mut readonly = device("reader", 3);
                        readonly["permitLevel"] = json!(32);
                        Ok(
                            json!({"list":[device("own",1),writable,readonly,device("unknown-level",3)],"has_more":false}),
                        )
                    } else {
                        Ok(
                            json!({"list":[split("home-split","home-parent"),split("room-child","room-parent"),
                            split("room-other-child","room-parent"),device("room-parent",2)],"has_more":true,"next_start_did":"next"}),
                        )
                    }
                }
                _ => panic!("Unexpected mocked endpoint: {path}"),
            }
        });
        let homes = cloud.homes().await.unwrap();
        assert_eq!(
            homes.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            ["10", "20"]
        );
        assert!(homes[1].shared && !homes[1].is_shared_devices());
        let shared = &Home::shared_devices();
        let visible = cloud.shared_monitor_devices(&homes).await.unwrap();
        assert!(visible.iter().all(Device::is_individually_shared));
        assert_eq!(
            visible
                .iter()
                .map(|d| (d.did.as_str(), d.shared_read_only))
                .collect::<Vec<_>>(),
            [("writer", false), ("reader", true), ("unknown-level", true)]
        );
        assert!(visible
            .iter()
            .all(|d| serde_json::to_value(d).unwrap().get("ownerId").is_none()));
        assert!(cloud
            .shared_camera_host_for(&visible[0])
            .await
            .unwrap()
            .is_none());
        let mut reassigned = visible[1].clone();
        reassigned.owner_id = Some("9".into());
        assert_eq!(
            cloud
                .shared_camera_host_for(&reassigned)
                .await
                .unwrap_err()
                .kind,
            "staleContext"
        );
        assert!(serde_json::to_value(&homes[0])
            .unwrap()
            .get("virtualShared")
            .is_none());
        assert_eq!(serde_json::to_value(shared).unwrap()["ownerId"], "");

        cloud.shared_directory.0.lock().await.inventory = None;
        let (hosts, devices) = tokio::join!(
            crate::camera::inventory_hosts(&cloud, shared),
            cloud.monitor_devices(shared),
        );
        assert_eq!(devices.unwrap().len(), 3);
        assert_eq!(
            hosts.unwrap().into_keys().collect::<Vec<_>>(),
            ["reader", "unknown-level"]
        );
        assert_eq!(lists.load(Ordering::SeqCst), 1);
        assert_eq!(pages.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn empty_success_and_probe_failure_preserve_real_homes_and_auth_expires() {
        for failure in [None, Some("network"), Some("authExpired")] {
            let cloud = cloud(move |path, _| match path {
                "/v2/homeroom/gethome_merged" => Ok(homes()),
                PATH => match failure {
                    None => Ok(
                        json!({"has_more":false,"list":[device("own",1),device("home-parent",2)]}),
                    ),
                    Some("authExpired") => Err(AppError::auth()),
                    Some(kind) => Err(AppError::new(kind, "", false)),
                },
                _ => panic!("Unexpected mocked endpoint: {path}"),
            });
            let homes = cloud.homes().await.unwrap();
            assert_eq!(homes.len(), 2);
            let result = cloud.shared_monitor_devices(&homes).await;
            if let Some(kind) = failure {
                assert_eq!(result.unwrap_err().kind, kind);
            } else {
                assert!(result.unwrap().is_empty());
            }
        }
    }

    #[tokio::test]
    async fn repeated_or_missing_cursor_cannot_publish_partial_shared_inventory() {
        for cursor in [json!("next"), Value::Null] {
            let cloud = cloud(move |path, _| {
                assert_eq!(path, PATH);
                Ok(
                    json!({"list":[device("unconfirmed",2)],"has_more":true,"next_start_did":cursor}),
                )
            });
            assert_eq!(read_pages(&cloud).await.unwrap_err().kind, "pagination");
        }
    }

    #[test]
    fn missing_permission_does_not_restrict_owned_or_real_home_devices() {
        let directory = candidates(vec![device("owned", 1), device("foreign", 2)], "1");
        assert!(!directory[0].1.shared_read_only);
        assert!(directory[1].1.shared_read_only);
        let original_shared_home = super::super::parse_homes(&homes(), "1").unwrap().remove(1);
        let legacy = parse_device(&device("legacy", 2), &original_shared_home).unwrap();
        assert!(!legacy.shared_read_only);
        assert_eq!(legacy.history_owner(Some("8")), Some("2"));
        let mut no_owner = legacy;
        no_owner.owner_id = None;
        assert_eq!(no_owner.history_owner(Some("8")), Some("8"));
        assert_eq!(no_owner.history_owner(Some("")), None);
    }

    #[tokio::test]
    async fn membership_expiry_rechecks_only_the_missing_real_home() {
        let reads = Arc::new(AtomicUsize::new(0));
        let cloud = cloud({
            let reads = reads.clone();
            move |path, query| match path {
                "/v2/homeroom/gethome_merged" => {
                    let mut data = homes();
                    data["share_home_list"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("dids");
                    Ok(data)
                }
                PATH => Ok(json!({"list":[device("independent",3)],"has_more":false})),
                "/v2/home/home_device_list" => {
                    assert_eq!(query.unwrap()["home_id"], 20);
                    let list = if reads.fetch_add(1, Ordering::SeqCst) == 0 {
                        vec![]
                    } else {
                        vec![device("independent", 3)]
                    };
                    Ok(json!({"device_info":list,"has_more":false}))
                }
                _ => panic!("Unexpected mocked endpoint: {path}"),
            }
        });
        let homes = cloud.homes().await.unwrap();
        let virtual_home = Home::shared_devices();
        assert_eq!(cloud.shared_monitor_devices(&homes).await.unwrap().len(), 1);
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        {
            let mut directory = cloud.shared_directory.0.lock().await;
            directory.inventory = None;
            directory.members.as_mut().unwrap().at -= MEMBERSHIP_TTL;
        }
        assert!(cloud
            .monitor_devices(&virtual_home)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }
}
