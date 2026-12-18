use super::{Cloud, DeviceRpc, PropertyReadFuture};
use crate::{
    error::{AppError, Result},
    models::{id, Device, DevicePanel, Property},
    spec,
};
use serde_json::{json, Value};
use std::{collections::HashSet, sync::Mutex, time::Duration};

const INVALID_PROPERTY_VALUE: i64 = -704220043;
const PERMISSION_DENIED: i64 = -704010000;
const RPC_BUDGET: Duration = Duration::from_secs(3);
const RPC_READ_BUDGET: Duration = Duration::from_secs(1);

// Standard MIoT property identities also apply to the device's get_properties
// RPC. Limit alternate reads to the published bindings with an observed
// per-property rejection. A successful RPC must echo the full property key.
#[derive(Clone)]
pub(crate) struct CompatibleRead {
    did: String,
    property: Property,
    fryer_guard: bool,
}

impl CompatibleRead {
    pub(crate) fn permits_device(device: &Device) -> bool {
        device.online
            && !device.shared_read_only
            && device.split_route.is_none()
            && device.unsupported_reason.is_none()
    }

    pub(crate) fn for_device(device: &Device, urn: &str, property: &Property) -> Option<Self> {
        if !Self::permits_device(device)
            || device.spec_type.as_deref().is_some_and(|typ| typ != urn)
        {
            return None;
        }
        Self::binding(&device.model, urn, &device.did, property)
    }

    pub(super) fn for_panel(panel: &DevicePanel, property: &Property) -> Option<Self> {
        if panel.route_did.is_some() || panel.unsupported_reason.is_some() {
            return None;
        }
        let urn = panel.spec_type.as_deref()?;
        let category = crate::capabilities::category(Some(urn));
        if category.as_deref() == Some("air-fryer") && panel.model != crate::fryer::MODEL {
            let mut services = panel.services.iter().filter(|s| s.siid == property.siid);
            let owner = services.next()?;
            if services.next().is_some() || !crate::cooking::fryer_guard(panel, owner, property)
                || crate::dispenser::rpc_path(&panel.did).is_err()
            {
                return None;
            }
            return Some(Self { did: panel.did.clone(), property: property.clone(), fryer_guard: true });
        }
        let service = if matches!(category.as_deref(), Some("light" | "night-light")) {
            if category.as_deref() == Some("night-light")
                && panel.services.iter().any(|service| service.siid == property.siid && service.name == "night-light") {
                "night-light"
            } else {
                "light"
            }
        } else if category.as_deref() == Some("fan") {
            "fan"
        } else if panel.model == "xiaomi.airc.rr1r00" {
            "air-conditioner"
        } else {
            return None;
        };
        let mut siblings = panel.services.iter().filter(|s| s.siid == property.siid);
        let owner = siblings.next()?;
        if owner.name != service
            || siblings.next().is_some()
            || owner
                .properties
                .iter()
                .filter(|p| p.piid == property.piid)
                .count()
                != 1
        {
            return None;
        }
        Self::binding(
            &panel.model,
            urn,
            &panel.did,
            property,
        )
    }

    fn binding(model: &str, urn: &str, did: &str, property: &Property) -> Option<Self> {
        let kind = (
            property.siid,
            property.piid,
            property.name.as_str(),
            property.format.as_str(),
        );
        let supported = match (model, urn) {
            ("dmaker.fan.p5", "urn:miot-spec-v2:device:fan:0000A005:dmaker-p5:1") => matches!(kind,
                (2,1,"on","bool") | (2,2,"horizontal-swing","bool") | (2,3,"mode","uint8") | (2,4,"fan-level","uint8")),
            ("dmaker.fan.p5c", "urn:miot-spec-v2:device:fan:0000A005:dmaker-p5c:1" | "urn:miot-spec-v2:device:fan:0000A005:dmaker-p5c:2") => matches!(kind,
                (2,1,"on","bool") | (2,4,"horizontal-swing","bool") | (2,3,"mode","uint8") | (2,2,"fan-level","uint8")),
            ("philips.light.pceil", "urn:miot-spec-v2:device:light:0000A001:philips-pceil:1") => matches!(
                kind,
                (2, 1, "on", "bool") | (2, 3, "brightness", "uint8") | (2, 5, "color-temperature", "uint32")
            ),
            (
                "xiaomi.airc.rr1r00",
                "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3",
            ) => kind == (2, 2, "mode", "uint8"),
            _ if matches!(crate::capabilities::category(Some(urn)).as_deref(), Some("light" | "night-light")) => {
                match property.name.as_str() {
                    "on" => property.format == "bool" && property.value_list.is_none() && property.value_range.is_none(),
                    "brightness" => crate::capabilities::valid_range(property) && matches!(property.unit.as_deref(), None | Some("percentage" | "percent")),
                    "color-temperature" => crate::capabilities::valid_range(property) && property.unit.as_deref() == Some("kelvin"),
                    "color" => property.format == "uint32" && property.unit.as_deref() == Some("rgb")
                        && crate::capabilities::valid_range(property)
                        && property.value_range.as_deref() == Some(&[0.0, 16_777_215.0, 1.0]),
                    _ => false,
                }
            }
            _ => false,
        };
        if !supported || property.siid == 0 || property.piid == 0
            || property.unsupported_reason.is_some()
            || !property.access.iter().any(|a| a == "read")
            || !property.access.iter().any(|a| a == "write")
            || crate::dispenser::rpc_path(did).is_err()
        {
            return None;
        }
        Some(Self {
            did: did.into(),
            property: property.clone(),
            fryer_guard: false,
        })
    }

    fn params(&self) -> Value {
        json!({"did":self.did,"siid":self.property.siid,"piid":self.property.piid})
    }

    fn matches(&self, row: &Value) -> bool {
        id(&row["did"]) == self.did
            && row["siid"] == self.property.siid
            && row["piid"] == self.property.piid
    }

    fn valid(&self, row: &Value) -> bool {
        row["code"] == 0 && spec::validate_value(&self.property, &row["value"]).is_ok()
    }

    fn address(&self) -> (String, u32, u32) {
        (self.did.clone(), self.property.siid, self.property.piid)
    }
}

/// A transport selection, scoped to this authenticated Cloud and household.
/// Store no readings here. Once a route succeeds, use it for the first (and
/// only) confirmation read so a refusal cannot be hidden by another path.
#[derive(Default)]
pub(super) struct Routes(Mutex<HashSet<(String, (String, u32, u32))>>);

impl Routes {
    fn selected(&self, home: &str, read: &CompatibleRead) -> bool {
        self.0
            .lock()
            .unwrap()
            .contains(&(home.into(), read.address()))
    }

    fn select(&self, home: &str, read: &CompatibleRead) {
        self.0.lock().unwrap().insert((home.into(), read.address()));
    }

    fn clear(&self, home: &str, read: &CompatibleRead) {
        self.0
            .lock()
            .unwrap()
            .remove(&(home.into(), read.address()));
    }
}

fn property_row(rows: &[Value], read: &CompatibleRead) -> Option<usize> {
    let mut matching = rows.iter().enumerate().filter(|(_, row)| read.matches(row));
    let (index, _) = matching.next()?;
    matching.next().is_none().then_some(index)
}

impl Cloud {
    pub(crate) async fn recover_compatible_reads(
        &self,
        home: &str,
        reads: Vec<CompatibleRead>,
        rows: &mut [Value],
    ) -> Result<()> {
        let mut pending = Vec::new();
        let mut seen = HashSet::new();
        for read in reads {
            let Some(index) = property_row(rows, &read).filter(|index| seen.insert(*index)) else {
                continue;
            };
            // After the normal single-property retry a firmware read timeout
            // can still affect individual interlocks. Never retry a refusal.
            let row = &rows[index];
            if row["code"] == INVALID_PROPERTY_VALUE
                || read.fryer_guard && (matches!(row["code"].as_i64(), Some(-704083036 | -704002000 | -1))
                    || row["code"] == 0 && row["value"].is_null())
            {
                pending.push((index, read));
            } else {
                // A standard success or a different rejection ends this
                // selection. In particular, a new permission denial wins.
                self.compatible_reads.clear(home, &read);
            }
        }
        let deadline = tokio::time::Instant::now() + RPC_BUDGET;
        for (index, read) in pending {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            let result = tokio::time::timeout_at(
                deadline.min(now + RPC_READ_BUDGET),
                Box::pin(self.read_property_rpc(&read.did, vec![read.params()])),
            ).await;
            let rows_from_device = match result {
                Ok(Ok(result)) => result,
                Ok(Err(error)) if matches!(error.kind.as_str(), "authExpired" | "staleContext") || crate::cloud_backoff::limited(&error) => {
                    return Err(error)
                }
                Ok(Err(error)) if error.kind == "permissionDenied" => {
                    rows[index]["code"] = PERMISSION_DENIED.into();
                    rows[index].as_object_mut().unwrap().remove("value");
                    self.compatible_reads.clear(home, &read);
                    continue;
                }
                _ => continue,
            };
            if let [row] = rows_from_device.as_slice() {
                if read.valid(row) {
                    rows[index] = row.clone();
                    if !read.fryer_guard {
                        self.compatible_reads.select(home, &read);
                    }
                } else if row["code"] == PERMISSION_DENIED {
                    rows[index] = row.clone();
                    self.compatible_reads.clear(home, &read);
                }
            }
        }
        Ok(())
    }

    pub(crate) async fn read_climate_mode_for_display(
        &self, home: &str, panel: &DevicePanel,
    ) -> Result<Property> {
        let property = panel.services.iter().flat_map(|service| &service.properties)
            .find(|p| p.siid == 2 && p.piid == 2 && p.name == "mode")
            .ok_or_else(AppError::protocol)?;
        let read = CompatibleRead::for_panel(panel, property).ok_or_else(AppError::protocol)?;
        let mut rows = tokio::time::timeout(
            RPC_READ_BUDGET, Box::pin(self.read(vec![read.params()])),
        ).await.map_err(|_| AppError::new("network", "", true))??;
        Box::pin(self.recover_compatible_reads(home, vec![read.clone()], &mut rows)).await?;
        let row = property_row(&rows, &read).map(|index| &rows[index]).ok_or_else(AppError::protocol)?;
        if !read.valid(row) {
            return Err(row["code"].as_i64().filter(|code| *code != 0)
                .map_or_else(AppError::protocol, AppError::device));
        }
        let mut property = property.clone();
        property.value = Some(row["value"].clone());
        property.code = Some(0);
        property.last_reported = None;
        Ok(property)
    }

    async fn read_property_rpc(&self, did: &str, params: Vec<Value>) -> Result<Vec<Value>> {
        let result = Box::pin(self.device_rpc(did, DeviceRpc::Read, json!(params))).await?;
        crate::dispenser::read_rows(&params, result)
    }

    pub(crate) fn read_scoped_panel_property<'a>(
        &'a self,
        home: &str,
        panel: &'a DevicePanel,
        siid: u32,
        piid: u32,
    ) -> PropertyReadFuture<'a> {
        let selected = panel
            .services
            .iter()
            .flat_map(|service| &service.properties)
            .find(|property| property.siid == siid && property.piid == piid)
            .and_then(|property| CompatibleRead::for_panel(panel, property))
            .filter(|read| self.compatible_reads.selected(home, read));
        if let Some(read) = selected {
            return Box::pin(self.read_selected_property(read));
        }
        Box::pin(self.read_panel_property(panel, siid, piid))
    }

    async fn read_selected_property(&self, read: CompatibleRead) -> Result<Vec<Value>> {
        let rows = tokio::time::timeout(
            RPC_BUDGET,
            Box::pin(self.read_property_rpc(&read.did, vec![read.params()])),
        )
        .await
        .map_err(|_| AppError::new("readbackFailed", "", true))??;
        if rows.len() == 1 && read.valid(&rows[0]) {
            Ok(rows)
        } else {
            Err(AppError::new("readbackFailed", "", true))
        }
    }

    pub(crate) fn read_card_preflight<'a>(
        &'a self,
        home: &str,
        params: Vec<Value>,
        compatible: Vec<CompatibleRead>,
    ) -> PropertyReadFuture<'a> {
        let mut direct = Vec::new();
        let mut standard = Vec::new();
        for param in params {
            if let Some(read) = compatible
                .iter()
                .find(|read| read.matches(&param) && self.compatible_reads.selected(home, read))
            {
                direct.push(read.clone());
            } else {
                standard.push(param);
            }
        }
        Box::pin(async move {
            let mut rows = Box::pin(self.read(standard.clone())).await?;
            if standard.len() > 1 {
                Box::pin(super::panel_reads::recover_card_reads(standard, &mut rows, |params| {
                    self.read_source(params, 2, 4)
                })).await?;
            }
            for read in direct {
                rows.extend(Box::pin(self.read_selected_property(read)).await?);
            }
            Ok(rows)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Credentials;
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };

    fn fixture(
        model: &str,
        typ: &str,
        did: &str,
        service: &str,
        properties: Value,
    ) -> (Device, DevicePanel) {
        let device: Device = serde_json::from_value(json!({
            "model":model,"specType":typ,"did":did,"name":model,"online":true,"roomId":"","roomName":""
        })).unwrap();
        let panel = spec::parse_panel(&device, &json!({"type":typ,"services":[{
            "iid":2,"type":format!("urn:miot-spec-v2:service:{service}:fixture"),"properties":properties
        }]})).unwrap();
        (device, panel)
    }

    fn property(iid: u32, name: &str, format: &str) -> Value {
        json!({"iid":iid,"type":format!("urn:miot-spec-v2:property:{name}:fixture"),
            "format":format,"access":["read","write"]})
    }

    fn mock(
        request: impl Fn(&str, Option<Value>) -> Result<Value> + Send + Sync + 'static,
    ) -> Cloud {
        Cloud::new(Credentials {
            user_id: "0".into(),
            security: "AAAAAAAAAAAAAAAAAAAAAA==".into(),
            service_token: "fixture".into(),
            region: "cn".into(),
            device_id: "fixture".into(),
            service_id: "mijia".into(),
            c_user_id: "fixture".into(),
        })
        .unwrap()
        .with_test_request(request)
    }

    fn rows(params: &Value, value: impl Fn(&Value) -> (i64, Value)) -> Value {
        Value::Array(params.as_array().unwrap().iter().map(|param| {
            let (code, value) = value(param);
            json!({"did":param["did"],"siid":param["siid"],"piid":param["piid"],"code":code,"value":value})
        }).collect())
    }

    #[tokio::test]
    async fn fan_1x_only_recovers_explicit_invalid_property_reads_using_published_addresses() {
        for code in [INVALID_PROPERTY_VALUE, PERMISSION_DENIED] {
            let cloud = mock(move |path, body| {
                let data = body.unwrap();
                if path == "/home/rpc/101" {
                    assert_eq!(code, INVALID_PROPERTY_VALUE);
                    assert_eq!(data["method"], "get_properties");
                    assert_eq!(data["params"], json!([{"did":"101","siid":2,"piid":1}]));
                    return Ok(rows(&data["params"], |_| (0,json!(true))));
                }
                assert_eq!(path, "/miotspec/prop/get");
                Ok(rows(&data["params"], |_| (code, Value::Null)))
            });
            let (_, panel) = fixture("dmaker.fan.p5","urn:miot-spec-v2:device:fan:0000A005:dmaker-p5:1",
                "101", "fan", json!([property(1,"on","bool"),property(6,"fan-level","uint8")]));
            let result = Box::pin(cloud.read_display_panel(&panel, "home", false, true)).await.unwrap();
            assert_eq!(result.len(), 1);
            assert_eq!(result[0]["value"], if code==INVALID_PROPERTY_VALUE {json!(true)} else {Value::Null});
            assert!(CompatibleRead::for_panel(&panel, &panel.services[0].properties[1]).is_none());
        }
    }

    #[tokio::test]
    async fn steam_fryer_rechecks_only_unread_guards_and_never_substitutes_authorization() {
        for (spec, auth) in [
            (include_str!("../../../src/fixtures/fryer-st701-v1-spec.json"), (9,17)),
            (include_str!("../../../src/fixtures/fryer-steam-spec.json"), (10,1)),
        ] {
            let raw: Value=serde_json::from_str(spec).unwrap();
            let device:Device=serde_json::from_value(json!({"did":"701","model":"xiaomi.fryer.st701",
                "specType":raw["type"],"name":"test","online":true,"roomId":"","roomName":""})).unwrap();
            let mut panel=spec::parse_panel(&device,&raw).unwrap();
            for (code,allowed,expected) in [(-704083036,true,true),(-704002000,true,true),(-1,true,true),
                (0,true,true),(-704083036,false,false),(-704010000,true,false)] {
                let cloud=mock(move |path,body| {
                    let body=body.unwrap();
                    let rpc=path=="/home/rpc/701";
                    if rpc {
                        assert_eq!(body["method"],"get_properties");
                        assert_eq!(body["params"].as_array().unwrap().len(),1);
                    } else {
                        assert_eq!(path,"/miotspec/prop/get");
                        let params=body["params"].as_array().unwrap();
                        if params.iter().any(|p|p["siid"]==9||p["siid"]==10||p["piid"]==3){
                            assert!(params.len()<=2);
                            assert!(!params.iter().any(|p|p["siid"]==2)&&params.iter().all(|p|p["siid"]==9||p["siid"]==10)
                                ||params.iter().all(|p|p["siid"]==2));
                        }
                        assert!(!params.iter().any(|p|p["siid"]==1||p["siid"]==8||p["siid"]==2&&p["piid"]==12));
                    }
                    let mut reply=rows(&body["params"],|p|{
                        let key=(p["siid"].as_u64().unwrap(),p["piid"].as_u64().unwrap());
                        match key {
                            (2,2) => { assert!(!rpc); (0,json!(0)) }
                            _ if !rpc => (if key==auth {code} else {-704083036}, Value::Null),
                            (2,3) => (0,json!(0)),
                            (9,9) => (0,json!(false)),
                            _ if key==auth => { assert_ne!(code,PERMISSION_DENIED); (0,json!(allowed)) }
                            _ => panic!("unexpected fallback for {key:?}"),
                        }
                    });
                    if !rpc && code == -1 {
                        // Some versions omit the entire authorization row.
                        reply.as_array_mut().unwrap().retain(|p| p["siid"] != auth.0 || p["piid"] != auth.1);
                    }
                    Ok(reply)
                });
                let rows=Box::pin(cloud.read_display_panel(&panel,"home",false,true)).await.unwrap();
                spec::apply_reads(&mut panel,&rows);
                let service=panel.services.iter().find(|s|s.siid==2).unwrap();
                let action=service.actions.iter().find(|a|a.aiid==4).unwrap();
                for delay in [0,60] {
                    for (recipe,temp) in [("M5",230),("M7",200)] {
                        let args=[json!(10),json!(temp),json!(recipe),json!(true),json!(delay),json!(500),json!(1),json!(0)];
                        assert_eq!(crate::cooking::validate_command(&panel,service,action,&args).is_ok(),expected);
                    }
                }
            }
        }
    }

    #[test]
    fn exact_models_recover_scoped_live_values_and_confirm_without_retrying_on_the_windows_stack() {
        std::thread::Builder::new().stack_size(1024 * 1024).spawn(|| {
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(Box::pin(async {
                let failed = Arc::new(AtomicBool::new(false));
                let attempts = Arc::new(AtomicUsize::new(0));
                let changed = Arc::new(AtomicBool::new(false));
                let cloud = mock({
                    let (failed, attempts, changed) = (failed.clone(), attempts.clone(), changed.clone());
                    move |path, body| {
                        let body = body.unwrap();
                        attempts.fetch_add(1, Ordering::Relaxed);
                        match path {
                            "/miotspec/prop/get" => {
                                assert_eq!(body["datasource"], 2);
                                Ok(rows(&body["params"], |p| {
                                    if p["did"] == "202" && p["piid"] == 1 { (0, json!(true)) }
                                    else { (INVALID_PROPERTY_VALUE, Value::Null) }
                                }))
                            }
                            "/home/rpc/101" | "/home/rpc/202" => {
                                assert_eq!(body["method"], "get_properties");
                                assert_eq!(body["params"].as_array().unwrap().len(), 1);
                                Ok(rows(&body["params"], |p| {
                                    assert!(path.ends_with(p["did"].as_str().unwrap()));
                                    assert_eq!(p["siid"], 2);
                                    let value = match (path, p["piid"].as_u64().unwrap()) {
                                        ("/home/rpc/101", 1) => json!(!changed.load(Ordering::Relaxed)),
                                        ("/home/rpc/101", 3) => json!(65),
                                        ("/home/rpc/101", 5) => json!(4647),
                                        ("/home/rpc/202", 2) => json!(2),
                                        _ => panic!("wrong service or property"),
                                    };
                                    if failed.load(Ordering::Relaxed) { (-704083036, Value::Null) }
                                    else { (0, value) }
                                }))
                            }
                            "/miotspec/prop/set" => {
                                assert_eq!(body["params"], json!([{"did":"101","siid":2,"piid":1,"value":false}]));
                                changed.store(true, Ordering::Relaxed);
                                Ok(rows(&body["params"], |_| (0, Value::Null)))
                            }
                            _ => panic!("unexpected mock request: {path}"),
                        }
                    }
                });
                let (_, mut light) = fixture("philips.light.pceil", "urn:miot-spec-v2:device:light:0000A001:philips-pceil:1", "101", "light",
                    json!([property(1,"on","bool"),property(3,"brightness","uint8"),property(5,"color-temperature","uint32")]));
                let mut mode = property(2, "mode", "uint8");
                mode["value-list"] = json!([{"value":2,"description":"Cool"},{"value":5,"description":"Heat"}]);
                let (_, mut ac) = fixture("xiaomi.airc.rr1r00", "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3", "202", "air-conditioner",
                    json!([property(1,"on","bool"),mode]));

                for (panel, expected) in [(&mut light, json!([true,65,4647])), (&mut ac, json!([true,2]))] {
                    let rows = Box::pin(cloud.read_display_panel(panel, "home-a", true, true)).await.unwrap();
                    spec::apply_reads(panel, &rows);
                    assert_eq!(json!(panel.services[0].properties.iter().map(|p| p.value.clone()).collect::<Vec<_>>()), expected);
                }
                let other_home = Box::pin(cloud.read_scoped_panel_property("home-b", &light, 2, 1)).await.unwrap();
                assert_eq!(other_home[0]["code"], INVALID_PROPERTY_VALUE);
                let power = &light.services[0].properties[0];
                let read = CompatibleRead::for_panel(&light, power).unwrap();
                let preflight = Box::pin(cloud.read_card_preflight("home-a", vec![read.params()], vec![read])).await.unwrap();
                assert_eq!(preflight[0]["value"], true);

                Box::pin(cloud.write_panel_property(&light, 2, 1, json!(false))).await.unwrap();
                let confirmation = Box::pin(cloud.read_scoped_panel_property("home-a", &light, 2, 1)).await.unwrap();
                assert_eq!(confirmation[0]["value"], false);
                failed.store(true, Ordering::Relaxed);
                let before = attempts.load(Ordering::Relaxed);
                let result = Box::pin(cloud.read_scoped_panel_property("home-a", &ac, 2, 2)).await;
                assert_eq!(result.unwrap_err().kind, "readbackFailed");
                assert_eq!(attempts.load(Ordering::Relaxed), before + 1);
            }));
        }).unwrap().join().unwrap();
    }

    #[tokio::test]
    async fn alternate_reads_reject_foreign_keys_invalid_choices_and_permission_failures() {
        let (mut device, panel) = fixture(
            "xiaomi.airc.rr1r00",
            "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3",
            "202",
            "air-conditioner",
            json!([{
                "iid":2,"type":"urn:miot-spec-v2:property:mode:fixture","format":"uint8","access":["read","write"],
                "value-list":[{"value":2,"description":"Cool"},{"value":5,"description":"Heat"}]
            }]),
        );
        let property = &panel.services[0].properties[0];
        let read = CompatibleRead::for_panel(&panel, property).unwrap();
        device.shared_read_only = true;
        assert!(
            CompatibleRead::for_device(&device, panel.spec_type.as_deref().unwrap(), property)
                .is_none()
        );
        for (reply, expected) in [
            (json!([{"did":"other","siid":2,"piid":2,"code":0,"value":2}]), INVALID_PROPERTY_VALUE),
            (json!([{"did":"202","siid":2,"piid":2,"code":0,"value":0}]), INVALID_PROPERTY_VALUE),
            (json!([{"did":"202","siid":2,"piid":2,"code":-704010000}]), -704010000),
        ] {
            let cloud = mock(move |path, _| {
                assert_eq!(path, "/home/rpc/202");
                Ok(reply.clone())
            });
            let mut original =
                [json!({"did":"202","siid":2,"piid":2,"code":INVALID_PROPERTY_VALUE})];
            cloud
                .recover_compatible_reads("home-a", vec![read.clone()], &mut original)
                .await
                .unwrap();
            assert_eq!(original[0]["code"], expected);
            assert!(!cloud.compatible_reads.selected("home-a", &read));
        }
        let cloud = mock(|_, _| panic!("permission errors cannot take an alternate route"));
        cloud.compatible_reads.select("home-a", &read);
        let mut denied = [json!({"did":"202","siid":2,"piid":2,"code":-704010000})];
        cloud
            .recover_compatible_reads("home-a", vec![read.clone()], &mut denied)
            .await
            .unwrap();
        assert_eq!(denied[0]["code"], -704010000);
        assert!(!cloud.compatible_reads.selected("home-a", &read));

        let cloud = mock(|_, _| Err(AppError::device(PERMISSION_DENIED)));
        let mut denied = [json!({"did":"202","siid":2,"piid":2,"code":INVALID_PROPERTY_VALUE})];
        cloud.recover_compatible_reads("home-a", vec![read], &mut denied).await.unwrap();
        assert_eq!(denied[0]["code"], PERMISSION_DENIED);
    }

    #[tokio::test]
    async fn focused_mode_read_uses_the_verified_route_only_after_the_standard_rejection() {
        let (_, panel) = fixture(
            "xiaomi.airc.rr1r00", "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3",
            "202", "air-conditioner", json!([{
                "iid":2,"type":"urn:miot-spec-v2:property:mode:fixture","format":"uint8","access":["read","write"],
                "value-list":[{"value":2,"description":"Cool"},{"value":5,"description":"Heat"}]
            }]),
        );
        let count = Arc::new(AtomicUsize::new(0));
        let cloud = mock({
            let count = count.clone();
            move |path, body| {
                let body = body.unwrap();
                assert_eq!(body["params"], json!([{"did":"202","siid":2,"piid":2}]));
                let result = match count.fetch_add(1, Ordering::Relaxed) {
                    0 => {
                        assert_eq!(path, "/miotspec/prop/get");
                        assert_eq!(body["datasource"], 2);
                        (INVALID_PROPERTY_VALUE, Value::Null)
                    }
                    1 => {
                        assert_eq!(path, "/home/rpc/202");
                        assert_eq!(body["method"], "get_properties");
                        (0, json!(5))
                    }
                    2 => {
                        assert_eq!(path, "/home/rpc/202");
                        (-704010000, Value::Null)
                    }
                    _ => panic!("unexpected retry or use of report cache"),
                };
                Ok(rows(&body["params"], |_| result.clone()))
            }
        });
        let value = cloud.read_climate_mode_for_display("home-a", &panel).await.unwrap();
        assert_eq!(value.value, Some(json!(5)));
        assert!(cloud.read_scoped_panel_property("home-a", &panel, 2, 2).await.is_err());
        assert_eq!(count.load(Ordering::Relaxed), 3);
    }
}
