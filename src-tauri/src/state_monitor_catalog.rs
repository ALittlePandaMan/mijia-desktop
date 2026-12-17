use super::*;
use crate::monitor_catalog::{self, View};
impl AppState {
    #[cfg(feature = "desktop")]
    pub(crate) async fn detached_monitor_context(
        &self,
        label: &str,
        scope: &str,
        home_id: Option<&str>,
        alive: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(Self, u64)> {
        let mut context = self.shared_context(false, None).await?;
        let generation = {
            let mut inner = context.inner.lock().await;
            let cloud = inner.cloud.as_ref().ok_or_else(AppError::auth)?;
            if PreferenceStore::scope(&cloud.credentials.user_id, &cloud.credentials.region) != scope {
                return Err(AppError::stale());
            }
            // Detached media may address only validated members of a monitor group.
            inner.clear_home();
            inner.homes.clear();
            inner.monitor_alive = Some(alive.clone());
            inner.auth_version
        };
        context.media_window = label.into();
        context.monitors = Arc::new(crate::monitor::Registry::with_owner(
            self.camera_connections.clone(), label.into(), Some(alive),
        ));
        context.camera_lifecycle = Arc::new(Mutex::new(()));
        context.cloud_playbacks = Arc::new(crate::camera::cloud_media::PlaybackSessions::default());
        if home_id.is_none() {
            context.monitor_catalog = self.monitor_catalog.clone();
        }
        Ok((context, generation))
    }

    #[cfg(feature = "desktop")]
    pub(crate) async fn sync_detached_monitor_login(&self) -> Result<()> {
        let root = self.session_state().lock().await;
        let mut scoped = self.inner.lock().await;
        if !scoped.authenticated() || !root.authenticated() || root.auth_version != scoped.auth_version {
            return Err(AppError::stale());
        }
        scoped.cloud = root.cloud.clone();
        Ok(())
    }

    #[cfg(feature = "desktop")]
    pub(crate) async fn monitor_tray_target(
        &self, startup: Option<crate::app_settings::StartupTarget>,
    ) -> Result<crate::app_settings::StartupTarget> {
        use crate::app_settings::{HomeTarget, StartupTarget};
        let inner = self.inner.lock().await;
        if !inner.authenticated() { return Err(AppError::auth()); }
        let cloud = inner.cloud.as_ref().ok_or_else(AppError::auth)?;
        let scope = PreferenceStore::scope(&cloud.credentials.user_id, &cloud.credentials.region);
        if let Some(target) = startup {
            match &target {
                StartupTarget::Home(h) if h.scope == scope => return Ok(target),
                StartupTarget::All { scope: saved, all_homes: true } if saved == &scope => return Ok(target),
                _ => {}
            }
        }
        let home_id = inner.selected.clone().or_else(|| inner.homes.first().map(|home| home.id.clone()))
            .ok_or_else(AppError::stale)?;
        drop(inner);
        if PreferenceStore::new()?.view(&scope, &home_id)?.monitor_all_homes {
            Ok(StartupTarget::All { scope, all_homes: true })
        } else {
            Ok(StartupTarget::Home(HomeTarget { scope, home_id }))
        }
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn current_media_owner(&self, did: &str) -> Option<String> {
        self.camera_connections.owner(did)
    }

    async fn monitor_account(&self) -> Result<(Arc<Cloud>, u64, String)> {
        let inner = self.inner.lock().await;
        if !inner.authenticated() {
            return Err(AppError::auth());
        }
        let cloud = inner.cloud.clone().ok_or_else(AppError::auth)?;
        Ok((
            cloud.clone(),
            inner.auth_version,
            PreferenceStore::scope(&cloud.credentials.user_id, &cloud.credentials.region),
        ))
    }
    pub async fn monitor_catalog_view(&self, force: bool) -> Result<View> {
        self.monitor_catalog_for(force, None).await
    }
    /// A manually selected camera has its own media state, independent of the
    /// foreground home and of which devices are enabled on the automatic wall.
    #[cfg(feature = "desktop")]
    pub(crate) async fn gallery_camera_context(
        &self, scope: &str, generation: u64, home: &str, did: &str,
        alive: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self> {
        let view = self.monitor_catalog_view(false).await?;
        let (household, device) = view.camera_member(scope, generation, home, did)?;
        if device.is_individually_shared() {
            self.check_shared_gallery_member(generation, device).await?;
        }
        let mut state = self.shared_context(false, None).await?;
        state.camera_lifecycle = Arc::new(Mutex::new(()));
        state.cloud_playbacks = Arc::new(Default::default());
        let mut inner = state.inner.lock().await;
        if !inner.authenticated() || inner.auth_version != generation {
            return Err(AppError::stale());
        }
        inner.selected = Some(home.to_owned());
        inner.generation = generation;
        inner.homes = vec![household.clone()];
        inner.devices = vec![device.clone()];
        inner.monitor_alive = Some(alive);
        drop(inner);
        Ok(state)
    }
    #[cfg(feature = "desktop")]
    pub(crate) async fn check_shared_gallery_member(&self, generation: u64, device: &Device) -> Result<()> {
        let (cloud, current, _) = self.monitor_account().await?;
        if current != generation {
            return Err(AppError::stale());
        }
        let members = self.handle_monitor_transport(&cloud, generation, cloud.shared_monitor_members().await).await?;
        if self.monitor_account().await?.1 != generation
            || !members.iter().any(|current| crate::monitor::same_shared_member(device, current))
        {
            return Err(AppError::stale());
        }
        Ok(())
    }
    pub(crate) async fn monitor_catalog_for(&self, force: bool, home_id: Option<&str>) -> Result<View> {
        if home_id.is_some_and(|id| id.is_empty() || id.len() > 256) {
            return Err(AppError::invalid("请选择要监控的家庭。"));
        }
        let (cloud, generation, scope) = self.monitor_account().await?;
        let epoch = self.inner.lock().await.auth_epoch.clone();
        let future = self
            .monitor_catalog
            .load(format!("{scope}:{generation}:{}", home_id.unwrap_or("")), force, cloud.clone(), home_id);
        tokio::pin!(future);
        let mut check = tokio::time::interval(Duration::from_millis(100));
        let result = loop {
            tokio::select! {
                result=&mut future=>break result,
                _=check.tick()=>if epoch.load(std::sync::atomic::Ordering::Acquire)!=generation{return Err(AppError::stale());}
            }
        };
        let monitor_catalog::Directory { mut homes, choices, shared_incomplete } =
            self.handle_monitor_transport(&cloud, generation, result).await?;
        let (all_homes, device_order, order_revision, preferences) = PreferenceStore::new()?
            .monitor_preferences(&scope, homes.iter().map(|home| home.home.id.clone()))?;
        for (home, saved) in homes.iter_mut().zip(preferences) {
            home.excluded_device_ids = saved.excluded_device_ids;
            home.device_order = saved.device_order;
            home.order_revision = saved.order_revision;
        }
        let (_, current, current_scope) = self.monitor_account().await?;
        if current != generation || current_scope != scope {
            return Err(AppError::stale());
        }
        let incomplete = shared_incomplete || homes.iter().any(|home| home.error.is_some());
        Ok(View {
            scope,
            generation,
            all_homes: home_id.is_none() && all_homes,
            device_order,
            order_revision,
            split_lenses: None,
            homes,
            available_homes: choices,
            incomplete,
            shared_incomplete,
        })
    }
    #[cfg(feature = "desktop")]
    pub(crate) async fn change_monitor_order(&self, request: monitor_catalog::OrderRequest) -> Result<monitor_catalog::OrderUpdate> {
        self.change_monitor_order_in(request, PreferenceStore::new).await
    }

    #[cfg(feature = "desktop")]
    async fn change_monitor_order_in(
        &self, request: monitor_catalog::OrderRequest, store: impl FnOnce() -> Result<PreferenceStore> + Send + 'static,
    ) -> Result<monitor_catalog::OrderUpdate> {
        let monitor_catalog::OrderRequest { scope, generation, home_id, home_generation, device_ids, base_revision } = request;
        if !crate::preferences::valid_ids(&device_ids) {
            return Err(AppError::invalid("监控设备顺序无效。"));
        }
        let _serial = self.local_preferences.lock().await;
        let root = self.session_state().lock().await;
        let cloud = root.cloud.as_ref().ok_or_else(AppError::auth)?;
        if !root.authenticated() || root.auth_version != generation
            || PreferenceStore::scope(&cloud.credentials.user_id, &cloud.credentials.region) != scope
        {
            return Err(AppError::stale());
        }
        let alive = if self.session_owner.is_some() {
            let viewer = self.inner.lock().await;
            if !viewer.authenticated() {
                return Err(AppError::stale());
            }
            viewer.monitor_alive.clone()
        } else {
            None
        };
        let allowed: std::collections::HashSet<String> = if let Some(home_generation) = home_generation {
            let home = home_id.as_deref().ok_or_else(AppError::stale)?;
            root.check(home, home_generation)?;
            monitor_catalog::order_device_ids(root.devices.iter())
        } else {
            let key = format!("{scope}:{generation}:{}", home_id.as_deref().unwrap_or(""));
            self.monitor_catalog.order_ids(&key, home_id.as_deref()).await?
        };
        if device_ids.len() != allowed.len() || device_ids.iter().any(|did| !allowed.contains(did)) {
            return Err(AppError::stale());
        }
        let (device_ids, revision, saved) = {
            let (scope, home_id) = (scope.clone(), home_id.clone());
            tokio::task::spawn_blocking(move || {
                if alive.is_some_and(|flag| !flag.load(std::sync::atomic::Ordering::Acquire)) {
                    return Err(AppError::stale());
                }
                store()?.save_monitor_order(&scope, home_id.as_deref(), device_ids, base_revision)
            }).await.map_err(|_| AppError::protocol())??
        };
        // Hold the account guard through the disk transaction.
        drop(root);
        Ok(monitor_catalog::OrderUpdate { scope, generation, home_id, device_ids, revision, saved })
    }

    pub async fn change_monitor_selection(
        &self,
        scope: String,
        home_id: String,
        did: String,
        excluded: bool,
    ) -> Result<View> {
        let _serial = self.local_preferences.lock().await;
        let view = self.monitor_catalog_view(false).await?;
        if view.scope != scope {
            return Err(AppError::stale());
        }
        let home = view
            .homes
            .iter()
            .find(|h| h.home.id == home_id && h.error.is_none())
            .ok_or_else(AppError::stale)?;
        if !home.devices.iter().any(|d| crate::monitor::eligible(d)
            && (d.did == did || monitor_catalog::selection_lens(d, &did).is_some())) {
            return Err(AppError::stale());
        }
        let rooms = home
            .home
            .rooms
            .iter()
            .map(|r| r.id.clone())
            .collect::<Vec<_>>();
        PreferenceStore::new()?.change(
            &scope,
            &home_id,
            PreferenceChange::SetMonitorExcluded { did, excluded },
            &home.devices,
            &rooms,
        )?;
        self.monitor_catalog_view(false).await
    }
    pub(crate) async fn create_monitor_all(&self, generation: u64, dids: Vec<String>, split_lenses: bool, intent: crate::camera::power::PlaybackIntent) -> Result<String> {
        self.create_monitor_for(generation, dids, None, split_lenses, intent).await
    }
    pub(crate) async fn create_monitor_for(&self, generation: u64, dids: Vec<String>, home_id: Option<&str>, split_lenses: bool, intent: crate::camera::power::PlaybackIntent) -> Result<String> {
        if !crate::monitor::valid_selection(&dids) {
            return Err(AppError::invalid("摄像头列表无效。"));
        }
        let _serial = self.local_preferences.lock().await;
        let view = Box::pin(self.monitor_catalog_for(false, home_id)).await?;
        if view.generation != generation {
            return Err(AppError::stale());
        }
        let members = monitor_catalog::selected_devices(&view.homes, &dids, split_lenses)?;
        if members.iter().any(|(_, device)| device.is_individually_shared()) {
            let (cloud, current, _) = self.monitor_account().await?;
            if current != generation { return Err(AppError::stale()); }
            let shared = self.handle_monitor_transport(&cloud, generation, cloud.shared_monitor_members().await).await?;
            if members.iter().any(|(_, device)| device.is_individually_shared()
                && !shared.iter().any(|current| crate::monitor::same_shared_member(device, current))) {
                return Err(AppError::stale());
            }
        }
        #[cfg(feature = "desktop")]
        for home in &view.homes {
            for did in &dids { crate::camera_card_preview::release_camera(&home.home.id, did).await; }
        }
        let _lifecycle = self.camera_lifecycle.lock().await;
        let (_, current, scope) = self.monitor_account().await?;
        if current != generation || scope != view.scope {
            return Err(AppError::stale());
        }
        self.close_camera_sessions().await?;
        let preferred = Self::camera_quality_preferences(view.scope.clone()).await;
        let (cloud, current, scope) = self.monitor_account().await?;
        if current != generation || scope != view.scope {
            return Err(AppError::stale());
        }
        self.monitors
            .create_members(cloud, members, generation, true, &preferred, intent)
    }
    async fn aggregate_monitor(
        &self,
        viewer: &str,
        generation: u64,
    ) -> Result<(Arc<Cloud>, String, Vec<Device>)> {
        let (source, home, devices) = self.monitors.aggregate(viewer, generation)?;
        let (cloud, current, _) = self.monitor_account().await?;
        if current != generation
            || cloud.credentials.user_id != source.credentials.user_id
            || cloud.credentials.region != source.credentials.region
        {
            return Err(AppError::stale());
        }
        Ok((source, home, devices))
    }
    pub async fn read_monitor_all(
        &self,
        viewer_id: String,
        generation: u64,
    ) -> Result<Vec<crate::monitor::Row>> {
        let (source, home, devices) = self.aggregate_monitor(&viewer_id, generation).await?;
        self.handle_monitor_transport(
            &source, generation, self.monitors.read(&home, generation, &viewer_id, &devices),
        ).await
    }
    pub(crate) async fn retry_monitor_all(
        &self,
        viewer_id: String,
        generation: u64,
        did: String,
        intent: crate::camera::power::PlaybackIntent,
    ) -> Result<()> {
        let (_, home, devices) = self.aggregate_monitor(&viewer_id, generation).await?;
        let device = devices
            .iter()
            .find(|d| d.did == did)
            .ok_or_else(AppError::stale)?;
        self.monitors
            .retry(&home, generation, &viewer_id, &did, device, intent)
    }
    pub async fn stop_monitor_all(&self, viewer_id: String, generation: u64) -> Result<()> {
        let (_, home, _) = self.aggregate_monitor(&viewer_id, generation).await?;
        self.stop_monitor(home, generation, viewer_id).await
    }
    /// A transient camera-only context owns no stream and cannot outlive its viewer.
    pub(crate) async fn monitor_camera_context(
        &self,
        home: &str,
        generation: u64,
        did: &str,
    ) -> Result<Option<Self>> {
        let Some((source, descriptor, device, alive)) =
            self.monitors.context(home, generation, did)
        else {
            return Ok(None);
        };
        let mut context = self.shared_context(false, None).await?;
        // Power changes from the scoped camera page must affect the existing wall,
        // while its short-lived context must not own or close that wall on drop.
        context.monitors = self.monitors.clone();
        {
            let mut inner = context.inner.lock().await;
            let cloud = inner.cloud.as_ref().ok_or_else(AppError::auth)?;
            if inner.auth_version != generation
                || cloud.credentials.user_id != source.credentials.user_id
                || cloud.credentials.region != source.credentials.region
                || !alive.load(std::sync::atomic::Ordering::Acquire)
            {
                return Err(AppError::stale());
            }
            inner.selected = Some(home.into());
            inner.generation = generation;
            inner.devices = vec![device];
            inner.homes = vec![descriptor];
            inner.monitor_alive = Some(alive);
        }
        Ok(Some(context))
    }
    pub(super) async fn monitor_device(
        &self,
        target: &crate::monitor::actions::Target,
    ) -> Result<(Arc<Cloud>, Device)> {
        if let Some(context) = self
            .monitor_camera_context(&target.home_id, target.generation, &target.did)
            .await?
        {
            self.monitors.require_member(target)?;
            return context
                .device(&target.home_id, target.generation, &target.did)
                .await;
        }
        self.device(&target.home_id, target.generation, &target.did)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture_cloud() -> Arc<Cloud> {
        Arc::new(Cloud::new(crate::auth::Credentials {
            user_id: "1".into(),
            security: "AAECAwQFBgcICQoLDA0ODw==".into(),
            service_token: "mock-only".into(),
            region: "cn".into(),
            device_id: "mock-device".into(),
            service_id: "mijia".into(),
            c_user_id: "mock-user".into(),
        }).unwrap())
    }
    #[cfg(feature = "desktop")]
    #[tokio::test]
    async fn mini_viewer_survives_home_selection_but_rejects_ended_epoch() {
        let state = AppState::with_session(Some(fixture_cloud()), None).unwrap();
        state.inner.lock().await.selected = Some("A".into());
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let mini = state.camera_card_context("camera-mini-test".into(), alive).await.unwrap();
        state.inner.lock().await.clear_home();
        state.inner.lock().await.selected = Some("B".into());
        mini.sync_detached_monitor_login().await.unwrap();
        assert_eq!(mini.context_identity().await.unwrap().0, "A");
        state.inner.lock().await.auth_epoch.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        assert!(mini.sync_detached_monitor_login().await.is_err());
        assert!(mini.context_identity().await.is_err());
    }

    #[tokio::test]
    async fn a_late_expiry_can_reconnect_a_renewed_account_but_cannot_clear_it() {
        let source = fixture_cloud();
        let state = AppState::with_session(Some(source.clone()), None).unwrap();
        let renewed = fixture_cloud();
        state.inner.lock().await.cloud = Some(renewed.clone());
        let stale = state.handle_monitor_transport::<()>(&source, 0, Err(AppError::auth())).await.unwrap_err();
        assert_eq!(stale.kind, "monitorSessionRenewed");
        {
            let mut inner = state.inner.lock().await;
            inner.auth_version = 1;
            inner.auth_epoch.store(1, std::sync::atomic::Ordering::Release);
        }
        let stale = state.handle_monitor_transport::<()>(&source, 0, Err(AppError::auth())).await.unwrap_err();
        assert_eq!(stale.kind, "staleContext");
        assert!(Arc::ptr_eq(&state.cloud().await.unwrap(), &renewed));
    }
    #[tokio::test]
    async fn scoped_monitor_catalog_offers_other_homes_without_accessing_their_devices() {
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let reads = calls.clone();
        let cloud = Arc::try_unwrap(fixture_cloud()).ok().unwrap()
            .with_test_request(move |path, payload| match path {
                "/v2/homeroom/gethome_merged" => Ok(serde_json::json!({"homelist":[
                    {"id":100,"uid":1,"name":"家庭一"},{"id":200,"uid":1,"name":"家庭二"}
                ]})),
                "/v2/home/device_list_page" => Ok(serde_json::json!({"list":[],"has_more":false})),
                "/v2/home/home_device_list" => {
                    reads.lock().unwrap().push(payload.unwrap()["home_id"].as_u64().unwrap());
                    Ok(serde_json::json!({"device_info":[]}))
                }
                _ => panic!("Unexpected monitor metadata request"),
            });
        let state = AppState::with_session(Some(Arc::new(cloud)), None).unwrap();
        let view = state.monitor_catalog_for(false, Some("200")).await.unwrap();
        assert_eq!(view.homes[0].home.id, "200");
        assert_eq!(view.available_homes.len(), 2);
        assert!(!view.all_homes);
        assert_eq!(state.monitor_catalog_for(false, Some("300")).await.err().unwrap().kind, "permissionDenied");
        assert_eq!(state.create_monitor_for(view.generation, vec!["foreign".into()], Some("200"), false, Default::default()).await.unwrap_err().kind, "staleContext");
        assert_eq!(*calls.lock().unwrap(), vec![200]);
        assert!(state.inner.lock().await.selected.is_none());
    }
    #[tokio::test]
    async fn shared_room_appears_under_real_homes_and_revocation_removes_the_member() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let revoked = Arc::new(AtomicBool::new(false));
        let flag = revoked.clone();
        let inventory_reads = Arc::new(std::sync::Mutex::new(Vec::new()));
        let reads = inventory_reads.clone();
        let cloud = Arc::try_unwrap(fixture_cloud()).ok().unwrap()
            .with_test_request(move |path, request| match path {
                "/v2/homeroom/gethome_merged" => Ok(serde_json::json!({
                    "homelist":[{"id":100,"uid":1,"name":"家庭一","dids":null,"roomlist":null},
                        {"id":200,"uid":3,"name":"共享家庭","dids":[],"roomlist":[]}]
                })),
                "/v2/home/device_list_page" => {
                    let list = if flag.load(Ordering::Acquire) {vec![]} else {vec![serde_json::json!({
                        "did":"fixture-camera","model":"fixture.camera.v1","isOnline":true,
                        "owner":{"userid":2},"permitLevel":32
                    })]};
                    Ok(serde_json::json!({"list":list,"has_more":false}))
                }
                "/v2/home/home_device_list" => {
                    let id = request.unwrap()["home_id"].as_u64().unwrap();
                    assert!(matches!(id, 100 | 200));
                    reads.lock().unwrap().push(id);
                    Ok(serde_json::json!({"device_info":null}))
                }
                "/v2/productconfig/single_pull" => Ok(serde_json::json!([])),
                _ => panic!("Unexpected mocked endpoint: {path}"),
            });
        let state = AppState::with_session(Some(Arc::new(cloud)), None).unwrap();
        let homes = state.list_homes().await.unwrap();
        assert_eq!(homes.iter().map(|home| home.id.as_str()).collect::<Vec<_>>(), ["100","200"]);
        assert!(homes[1].shared);
        let snapshot = state.select_home("100".into()).await.unwrap();
        assert_eq!(*inventory_reads.lock().unwrap(), [100]);
        assert_eq!(snapshot.devices.len(), 1);
        assert!(snapshot.order.is_none() && snapshot.order_notice.is_none());
        assert_eq!(snapshot.devices[0].room_id, crate::models::SHARED_DEVICES_ROOM_ID);
        assert!(snapshot.devices[0].shared_read_only);
        let all = state.monitor_catalog_for(false, None).await.unwrap();
        assert!(!all.incomplete && !all.shared_incomplete);
        assert_eq!(monitor_catalog::selected(&all.homes).len(), 1);
        for home in ["100", "200"] {
            let view = state.monitor_catalog_for(false, Some(home)).await.unwrap();
            let (_, camera) = view.camera_member(&view.scope, view.generation, home, "fixture-camera").unwrap();
            assert!(camera.shared_read_only && camera.is_individually_shared());
        }
        let widget = state.fork_home("200".into()).await.unwrap();
        assert!(widget.context_devices().await.unwrap()[0].shared_read_only);
        let legacy = state.fork_home(crate::models::SHARED_DEVICES_HOME_ID.into()).await.unwrap();
        assert!(legacy.context_devices().await.unwrap()[0].is_individually_shared());

        revoked.store(true, Ordering::Release);
        tokio::time::sleep(Duration::from_millis(2010)).await;
        widget.refresh_widget_inventory().await.unwrap();
        assert!(widget.context_devices().await.unwrap().is_empty());
        let refreshed = state.refresh_devices("100".into(), snapshot.generation).await.unwrap();
        assert!(refreshed.devices.is_empty());
        assert_eq!(state.inner.lock().await.homes.len(), 2);
        assert!(state.device("100", snapshot.generation, "fixture-camera").await.is_err());
    }

    #[tokio::test]
    async fn only_individually_shared_devices_get_a_virtual_home_when_no_real_home_exists() {
        let cloud = Arc::try_unwrap(fixture_cloud()).ok().unwrap()
            .with_test_request(|path, _| match path {
                "/v2/homeroom/gethome_merged" => Ok(serde_json::json!({"homelist":null})),
                "/v2/home/device_list_page" => Ok(serde_json::json!({"list":[
                    {"did":"share-only","model":"fixture.camera.v1","owner":{"userid":2},"permitLevel":32}
                ]})),
                "/v2/productconfig/single_pull" => Ok(serde_json::json!([])),
                _ => panic!("Unexpected mocked endpoint: {path}"),
            });
        let state = AppState::with_session(Some(Arc::new(cloud)), None).unwrap();
        let homes = state.list_homes().await.unwrap();
        assert_eq!(homes.len(),1);
        assert!(homes[0].is_shared_devices());
        let snapshot = state.select_home(homes[0].id.clone()).await.unwrap();
        assert_eq!(snapshot.devices[0].did,"share-only");
        let catalog = state.monitor_catalog_for(false, Some(&homes[0].id)).await.unwrap();
        assert!(!catalog.incomplete && !catalog.shared_incomplete);
        assert!(catalog.homes[0].home.is_shared_devices());
        assert_eq!(catalog.homes[0].devices[0].did,"share-only");
    }

    #[tokio::test]
    async fn a_null_individual_share_list_leaves_zero_homes_without_directory_errors() {
        let cloud = Arc::try_unwrap(fixture_cloud()).ok().unwrap()
            .with_test_request(|path, _| match path {
                "/v2/homeroom/gethome_merged" => Ok(serde_json::json!({})),
                "/v2/home/device_list_page" => Ok(serde_json::json!({"list":null})),
                _ => panic!("Unexpected mocked endpoint: {path}"),
            });
        let state = AppState::with_session(Some(Arc::new(cloud)), None).unwrap();
        assert!(state.list_homes().await.unwrap().is_empty());
        let catalog=state.monitor_catalog_for(false,None).await.unwrap();
        assert!(catalog.homes.is_empty() && !catalog.incomplete && !catalog.shared_incomplete);
    }

    #[cfg(feature = "desktop")]
    #[tokio::test]
    async fn order_uses_only_cached_members_and_serializes_conflicting_revisions() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let offline = Arc::new(AtomicBool::new(true));
        let unavailable = offline.clone();
        let cloud = Arc::try_unwrap(fixture_cloud()).ok().unwrap().with_test_request(move |path, request| {
            count.fetch_add(1, Ordering::Relaxed);
            match path {
                "/v2/homeroom/gethome_merged" => Ok(serde_json::json!({"homelist":
                    std::iter::once(serde_json::json!({"id":100,"uid":1,"name":"可用家庭","dids":["a","b"],"roomlist":[]}))
                        .chain((200..210).map(|id|serde_json::json!({"id":id,"uid":1,"dids":null,"roomlist":null})))
                        .collect::<Vec<_>>()
                })),
                "/v2/home/device_list_page" => Ok(serde_json::json!({"list":[
                    {"did":"shared-camera","model":"fixture.camera.v1","isOnline":true,"owner":{"userid":2},"permitLevel":32}
                ],"has_more":false})),
                "/v2/home/home_device_list" if request.as_ref().is_some_and(|request| request["home_id"]==100) => Ok(serde_json::json!({
                    "device_info":[
                        {"did":"a","model":"fixture.camera.v1","isOnline":true},
                        {"did":"b","model":"fixture.camera.v1","isOnline":true}
                    ]
                })),
                "/v2/home/home_device_list" if unavailable.load(Ordering::Acquire) => Err(AppError::protocol()),
                "/v2/home/home_device_list" => Ok(serde_json::json!({"device_info":null,"has_more":false})),
                "/v2/productconfig/single_pull" => Ok(serde_json::json!([])),
                _ => panic!("unexpected monitor request {path}"),
            }
        });
        let state = AppState::with_session(Some(Arc::new(cloud)), None).unwrap();
        let catalog = state.monitor_catalog_for(false, None).await.unwrap();
        assert!(catalog.incomplete);
        let home = state.monitor_catalog_for(false, Some("100")).await.unwrap();
        assert_eq!(home.homes[0].devices.len(), 3);
        let before = calls.load(Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("mijia-monitor-order-{}",uuid::Uuid::new_v4()));
        let store = || { let path = directory.clone(); move || Ok(PreferenceStore::test_directory(path)) };
        let make = |home_id: Option<&str>, ids: &[&str]| monitor_catalog::OrderRequest {
            scope: catalog.scope.clone(),
            generation: catalog.generation,
            home_id: home_id.map(str::to_owned),
            home_generation: None,
            device_ids: ids.iter().map(|id| (*id).to_owned()).collect(),
            base_revision: 0,
        };
        let (first, second) = tokio::join!(
            state.change_monitor_order_in(make(Some("100"), &["b","a","shared-camera"]), store()),
            state.change_monitor_order_in(make(Some("100"), &["a","b","shared-camera"]), store()),
        );
        let (first, second) = (first.unwrap(), second.unwrap());
        assert_ne!(first.saved, second.saved);
        assert_eq!(first.revision, 1);
        assert_eq!(first.device_ids, second.device_ids);
        assert!(state.change_monitor_order_in(make(Some("100"), &["a","shared-camera"]), store()).await.is_err());
        assert!(state.change_monitor_order_in(make(None, &["a","b","shared-camera"]), store()).await.is_err());
        let mut stale = make(Some("100"), &["a","b","shared-camera"]);
        stale.generation += 1;
        assert!(state.change_monitor_order_in(stale, store()).await.is_err());
        assert_eq!(calls.load(Ordering::Relaxed), before);
        offline.store(false, Ordering::Release);
        let catalog_after_recovery = state.monitor_catalog_for(true, None).await.unwrap();
        assert!(!catalog_after_recovery.incomplete && !catalog_after_recovery.shared_incomplete);
        for home_id in 200..210 {
            let home = state.monitor_catalog_for(false, Some(&home_id.to_string())).await.unwrap();
            assert!(!home.incomplete && !home.shared_incomplete);
        }
        let before = calls.load(Ordering::Relaxed);
        let all = state.change_monitor_order_in(make(None, &["shared-camera", "a", "b"]), store()).await.unwrap();
        assert!(all.saved);
        assert_eq!(all.device_ids, ["shared-camera", "a", "b"]);
        let preferences = PreferenceStore::test_directory(directory.clone());
        let (_, saved, generation, homes) = preferences.monitor_preferences(
            &catalog.scope, ["100".to_owned(), "200".to_owned()].into_iter(),
        ).unwrap();
        assert_eq!((saved, generation), (all.device_ids, 1));
        assert_eq!(homes[0].device_order, first.device_ids);
        assert!(homes[1].device_order.is_empty());
        assert_eq!(calls.load(Ordering::Relaxed), before);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn two_surfaces_can_open_different_cameras_and_share_the_same_connection_limit() {
        let connections = Arc::new(crate::camera::Connections::default());
        let source = fixture_cloud();
        let main = connections.claim("a", "main", source.clone()).unwrap();
        let other = connections.claim("b", "monitor-fixture", source.clone()).unwrap();
        assert_eq!(connections.claim("a", "monitor-fixture", source.clone()).err().unwrap().kind, "cameraInUse");
        drop(main);
        assert!(connections.claim("a", "monitor-fixture", source.clone()).is_ok());
        assert!(connections.claim("b", "main", source).is_err());
        drop(other);
    }
    #[test]
    fn aggregate_monitor_entries_fit_windows_worker_stack_without_device_io() {
        std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| {
                let state = AppState::with_session(None, None).unwrap();
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                runtime.block_on(async {
                    for _ in 0..20 {
                        let catalog = state.monitor_catalog_view(false);
                        let create = state.create_monitor_all(1, vec!["mock".into()], false, Default::default());
                        assert!(std::mem::size_of_val(&catalog) < 128 * 1024);
                        assert!(std::mem::size_of_val(&create) < 128 * 1024);
                        assert!(catalog.await.is_err());
                        assert!(create.await.is_err());
                    }
                });
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
