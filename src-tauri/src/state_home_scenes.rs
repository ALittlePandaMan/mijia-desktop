use super::*;
use crate::home_scenes as scenes;
impl AppState {
    async fn scene_inventory(
        &self,
        home_id: &str,
        generation: u64,
    ) -> Result<(Arc<Cloud>, Home, u64, Vec<Device>)> {
        let (cloud, home, epoch) = self.scene_context(home_id, generation).await?;
        let inner = self.inner.lock().await;
        inner.check(home_id, generation)?;
        Ok((cloud, home, epoch, inner.devices.clone()))
    }

    // The directory can change without a home switch, including a new owner or
    // an individually shared device replacing an ordinary member.
    async fn check_scene_inventory(
        &self,
        cloud: &Arc<Cloud>,
        home: &Home,
        generation: u64,
        epoch: u64,
        devices: &[Device],
    ) -> Result<()> {
        let inner = self.inner.lock().await;
        inner.check(&home.id, generation)?;
        if inner.epoch != epoch
            || !inner.cloud.as_ref().is_some_and(|c| Arc::ptr_eq(c, cloud))
            || !inner.homes.iter().any(|h| {
                h.id == home.id
                    && h.owner_id == home.owner_id
                    && h.virtual_shared == home.virtual_shared
                    && h.shared == home.shared
            })
            || !scenes::usage::same_inventory(devices, &inner.devices)
        {
            return Err(AppError::stale());
        }
        Ok(())
    }
    pub async fn home_scene_usage(
        &self,
        home_id: String,
        generation: u64,
    ) -> Result<scenes::usage::Report> {
        let (cloud, home, epoch, devices) = self.scene_inventory(&home_id, generation).await?;
        let current = || self.check_scene_inventory(&cloud, &home, generation, epoch, &devices);
        let mut support = self.inner.lock().await.scene_meters.clone();
        let result = Box::pin(scenes::usage::load_scoped(
            &cloud,
            &home,
            generation,
            &devices,
            &self.specs,
            &mut support,
            current,
        ))
        .await;
        current().await?;
        if result.is_ok() {
            let mut inner = self.inner.lock().await;
            inner.check(&home_id, generation)?;
            if inner.epoch != epoch || !scenes::usage::same_inventory(&devices, &inner.devices) {
                return Err(AppError::stale());
            }
            inner.scene_meters.remember(support);
        }
        self.handle(&cloud, result).await
    }
    pub async fn home_scene_usage_detail(
        &self,
        home_id: String,
        generation: u64,
        kind: scenes::usage::DetailKind,
        period: scenes::usage::DetailPeriod,
        anchor_date: Option<String>,
    ) -> Result<scenes::usage::DetailReport> {
        let (cloud, home, epoch, devices) = self.scene_inventory(&home_id, generation).await?;
        let current = || self.check_scene_inventory(&cloud, &home, generation, epoch, &devices);
        let result = Box::pin(scenes::usage::load_detail(
            &cloud,
            &home,
            generation,
            &devices,
            &self.specs,
            kind,
            period,
            anchor_date,
            current,
        ))
        .await;
        current().await?;
        self.handle(&cloud, result).await
    }
    pub async fn home_scene_consumables(
        &self,
        home_id: String,
        generation: u64,
    ) -> Result<scenes::consumables::Report> {
        let (cloud, home, epoch, devices) = self.scene_inventory(&home_id, generation).await?;
        let current = || self.check_scene_inventory(&cloud, &home, generation, epoch, &devices);
        let panels = {
            let inner = self.inner.lock().await;
            devices
                .iter()
                .filter(|d| scenes::usage::eligible(d))
                .filter_map(|d| {
                    let panel = inner
                        .panels
                        .get(&d.did)
                        .filter(|p| panel_context_matches(d, p))?;
                    Some((
                        d.did.clone(),
                        (panel.clone(), inner.panel_updated_at.get(&d.did).copied()),
                    ))
                })
                .collect()
        };
        let result = Box::pin(scenes::consumables::load(
            &cloud,
            &home,
            generation,
            &devices,
            &self.specs,
            &panels,
            current,
        ))
        .await;
        current().await?;
        self.handle(&cloud, result).await
    }
    pub async fn home_scenes(&self, home_id: String, generation: u64) -> Result<scenes::Report> {
        let (cloud, home, epoch) = self.scene_context(&home_id, generation).await?;
        let rows = self
            .handle(&cloud, scenes::load(&cloud, &home).await)
            .await?;
        self.check_scene_context(&home_id, generation, epoch, &cloud)
            .await?;
        Ok(scenes::Report {
            home_id,
            generation,
            scenes: rows,
        })
    }
    async fn scene_context(
        &self,
        home_id: &str,
        generation: u64,
    ) -> Result<(Arc<Cloud>, Home, u64)> {
        let inner = self.inner.lock().await;
        inner.check(home_id, generation)?;
        Ok((
            inner.cloud.as_ref().ok_or_else(AppError::auth)?.clone(),
            inner
                .homes
                .iter()
                .find(|h| h.id == home_id)
                .cloned()
                .ok_or_else(AppError::stale)?,
            inner.epoch,
        ))
    }
    async fn check_scene_context(
        &self,
        home_id: &str,
        generation: u64,
        epoch: u64,
        cloud: &Arc<Cloud>,
    ) -> Result<()> {
        let inner = self.inner.lock().await;
        inner.check(home_id, generation)?;
        if inner.epoch != epoch || !inner.cloud.as_ref().is_some_and(|c| Arc::ptr_eq(c, cloud)) {
            return Err(AppError::stale());
        }
        Ok(())
    }
    pub async fn run_home_scene(
        &self,
        home_id: String,
        generation: u64,
        scene_id: String,
        request_id: String,
    ) -> Result<()> {
        let _gate = self.home_scene_write.lock().await;
        let (cloud, home, epoch) = self.scene_context(&home_id, generation).await?;
        // Re-read permissions and manual triggers immediately before dispatch.
        let rows = self
            .handle(&cloud, scenes::load(&cloud, &home).await)
            .await?;
        let params = scenes::run_params(&home, &rows, &scene_id)?;
        self.check_scene_context(&home_id, generation, epoch, &cloud)
            .await?;
        let scope = format!(
            "{}\n{}\n{}",
            cloud.credentials.region, cloud.credentials.user_id, home_id
        );
        scenes::take_request(
            self.home_scene_requests
                .lock()
                .await
                .entry(scope)
                .or_default(),
            &request_id,
        )?;
        // A scene can contain delays and non-idempotent actions. Never retry a
        // write or describe cloud acceptance as verified device completion.
        let result = self
            .handle(&cloud, cloud.request(scenes::RUN_PATH, params).await)
            .await;
        self.check_scene_context(&home_id, generation, epoch, &cloud)
            .await?;
        match result {
            Ok(Value::Bool(false)) => Err(AppError::new(
                "sceneRejected",
                "任务未能执行，请刷新后重试。",
                false,
            )),
            Ok(_) => {
                let devices={
                    let inner=self.inner.lock().await;
                    inner.check(&home_id,generation)?;
                    inner.devices.iter().map(|d|d.control_did().to_owned()).collect()
                };
                cloud.invalidate_observed(Some(&home_id),None);
                self.home_cards.invalidate_devices(&devices).await;
                self.check_scene_context(&home_id,generation,epoch,&cloud).await?;
                let _=self.card_changes.send((home_id,String::new()));
                Ok(())
            }
            Err(error) if matches!(error.kind.as_str(), "network" | "protocol") => {
                Err(AppError::new(
                    "sceneUncertain",
                    "尚未确认任务是否执行，请先核实设备状态。",
                    false,
                ))
            }
            Err(error) => Err(error),
        }
    }
}
