//! Read WAN totals through MiWiFi, or use the router's published MIoT rates.
use crate::{
    cloud::Cloud,
    error::{AppError, Result},
    models::{epoch_secs, Device, DevicePanel, Property},
    spec::{self, SpecRepository},
};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

pub const MODEL: &str = "xiaomi.router.rn02";
pub const INIT: &str = "/appgateway/third/miwifi/app/r/api/xqsystem/init_info";
pub const CLIENTS: &str = "/appgateway/third/miwifi/app/s/api/device_list";
pub const ROUTERS: &str = "/appgateway/third/miwifi/app/s/admin/deviceList";
const UPLOAD: &str = "upload-speed";
const DOWNLOAD: &str = "download-speed";
const MAX_SAFE_RATE: u64 = 9_007_199_254_740_991;
const READ_BUDGET: Duration = Duration::from_secs(5);

fn is_router(model: &str, spec_type: Option<&str>) -> bool {
    spec_type.is_some_and(|urn| urn.starts_with("urn:miot-spec-v2:device:router:"))
        || model
            .split_once(".router.")
            .is_some_and(|(brand, product)| {
                !brand.is_empty()
                    && !product.is_empty()
                    && !brand.contains('.')
                    && !product.contains('.')
            })
}

pub(crate) fn is_miwifi_model(model: &str) -> bool {
    model.strip_prefix("xiaomi.router.").is_some_and(|product| {
        !product.is_empty() && product.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

pub(crate) fn public_property<'a>(panel: &'a DevicePanel, name: &str) -> Option<&'a Property> {
    if panel.route_did.is_some() || panel.unsupported_reason.is_some() {
        return None;
    }
    let mut services = panel
        .services
        .iter()
        .filter(|service| service.name == "router");
    let service = services.next()?;
    if service.siid == 0
        || services.next().is_some()
        || panel
            .services
            .iter()
            .filter(|s| s.siid == service.siid)
            .count()
            != 1
    {
        return None;
    }
    let mut properties = service
        .properties
        .iter()
        .filter(|property| property.name == name);
    let property = properties.next()?;
    (properties.next().is_none()
        && property.siid == service.siid
        && property.piid != 0
        && service
            .properties
            .iter()
            .filter(|p| p.piid == property.piid)
            .count()
            == 1
        && property.unsupported_reason.is_none()
        && property.access.iter().any(|access| access == "read"))
    .then_some(property)
}

pub(crate) fn rate_property<'a>(panel: &'a DevicePanel, name: &str) -> Option<&'a Property> {
    public_property(panel, name).filter(|p| {
        p.value_list.is_none() && matches!(
            p.format.as_str(),
            "float"
                | "double"
                | "uint8"
                | "uint16"
                | "uint32"
                | "uint64"
                | "int8"
                | "int16"
                | "int32"
                | "int64"
        )
    })
}

pub(crate) fn apply_published_rate_units(panel: &mut DevicePanel) {
    // Hualai plugin 1002315-v61 and Xiaomi Home spec_modify (rd08, 2.1/2.2)
    // use bytes per second for these otherwise unitless read-only fields.
    match (panel.model.as_str(), panel.spec_type.as_deref()) {
        ("isa.router.mr01hl", Some("urn:miot-spec-v2:device:router:0000A036:isa-mr01hl:1"
            | "urn:miot-spec-v2:device:router:0000A036:isa-mr01hl:2")) => {}
        ("xiaomi.router.rd08", Some("urn:miot-spec-v2:device:router:0000A036:xiaomi-rd08:1")) => {}
        _ => return,
    }
    for (name, piid) in [(DOWNLOAD, 1), (UPLOAD, 2)] {
        if !rate_property(panel, name).is_some_and(|property| {
            property.siid == 2
                && property.piid == piid
                && property.format == "uint32"
                && !property.access.iter().any(|a| a=="write")
                && property.value_list.is_none()
                && property.unit.as_deref().is_none_or(|unit| {
                    let unit = unit.trim();
                    unit.is_empty() || unit.eq_ignore_ascii_case("none")
                })
        }) {
            continue;
        }
        if let Some(property) = panel
            .services
            .iter_mut()
            .find(|service| service.siid == 2)
            .and_then(|service| {
                service
                    .properties
                    .iter_mut()
                    .find(|property| property.piid == piid)
            })
        {
            property.unit = Some("B/s".into());
        }
    }
}

pub(crate) fn display_read_params(panel: &DevicePanel, params: Vec<Value>) -> Vec<Value> {
    if !is_router(&panel.model, panel.spec_type.as_deref()) {
        return params;
    }
    // These bindings cover the public status surface, independent of the IID
    // layout. Wi-Fi, network configuration and credential fields stay out.
    [
        rate_property(panel, DOWNLOAD),
        rate_property(panel, UPLOAD),
        public_property(panel, "connected-device-number"),
        public_property(panel, "status"),
    ]
    .into_iter()
    .flatten()
    .filter_map(|property| {
        params
            .iter()
            .find(|row| row["siid"] == property.siid && row["piid"] == property.piid)
            .cloned()
    })
    .collect()
}
pub(crate) fn is_read_path(path: &str) -> bool {
    [INIT, CLIENTS, ROUTERS].contains(&path)
}
pub(crate) fn is_gateway_path(path: &str) -> bool {
    is_read_path(path)
}
fn gateway_id(device: &Device) -> Option<&str> {
    if !is_miwifi_model(&device.model)
        || device.split_route.is_some()
        || device.shared_read_only
        || device.is_individually_shared()
        || device.unsupported_reason.is_some()
    {
        return None;
    }
    // Both fields come from the signed-in account's selected inventory. A
    // generic MIoT DID, serial number or hardware address cannot supply this ID.
    device
        .did
        .strip_prefix("miwifi.")
        .or(device.partner_id.as_deref())
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 256
                && !id.chars().any(|c| c.is_control() || c.is_whitespace())
        })
}

fn traffic_request(model: &str, id: &str) -> Value {
    // These Xiaomi Home plugins call device_list directly with routerID.
    // Newer plugins use the shared router helper, which also passes deviceId.
    let legacy = matches!(
        model.strip_prefix("xiaomi.router."),
        Some(
            "cr5508"
                | "cr6606"
                | "cr8806"
                | "cr8808"
                | "cr8809"
                | "cr8816"
                | "cr8819"
                | "d01"
                | "lv1"
                | "lv3"
                | "mv1"
                | "r1350"
                | "r2100"
                | "r2350"
                | "r3600"
                | "r3a"
                | "r3d"
                | "r3g"
                | "r3p"
                | "r4"
                | "r4a"
                | "r4ac"
                | "r4av2"
                | "r4c"
                | "r4cm"
                | "ra50"
                | "ra67"
                | "ra67u"
                | "ra69"
                | "ra70"
                | "ra71"
                | "ra72"
                | "ra74"
                | "ra80"
                | "ra80v2"
                | "ra81"
                | "ra82"
                | "rb01"
                | "rb02"
                | "rb03"
                | "rb04"
                | "rb06"
                | "rb08"
                | "rc02"
                | "rd03"
                | "rd04"
                | "rd05"
                | "rd15"
                | "rd16"
                | "rd18"
                | "rm1800"
                | "rn07"
                | "tr606"
                | "v1"
                | "v2"
                | "v3"
                | "wr30u"
        )
    );
    let mut params = json!({"routerID":id,"locale":"zh_CN","v":"2","refresh":"1"});
    if !legacy {
        params["deviceId"] = json!(id);
    }
    json!({"method":"GET","params":params})
}

#[derive(Clone, Debug, Serialize)]
pub struct RouterRate {
    pub value: f64,
    pub unit: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterReport {
    pub did: String,
    pub model: String,
    pub fetched_at: u64,
    pub network: String,
    pub upload: Option<RouterRate>,
    pub download: Option<RouterRate>,
    pub wifi7: Option<bool>,
    pub connected_device_count: Option<u16>,
}

impl RouterReport {
    fn new(device: &Device) -> Self {
        Self {
            did: device.did.clone(),
            model: device.model.clone(),
            fetched_at: epoch_secs(),
            network: "unknown".into(),
            upload: None,
            download: None,
            wifi7: None,
            connected_device_count: None,
        }
    }
}

fn wan_rate(v: &Value) -> Option<RouterRate> {
    let value = v
        .as_f64()
        .or_else(|| {
            let raw = v.as_str()?;
            (raw.len() <= 24).then(|| raw.parse::<f64>().ok()).flatten()
        })
        .filter(|value| (0.0..=MAX_SAFE_RATE as f64).contains(value))?;
    Some(RouterRate {
        value,
        unit: Some("B/s".into()),
    })
}
fn binary(v: &Value) -> Option<bool> {
    v.as_bool().or_else(|| match v.as_u64() {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => None,
    })
}
fn success(value: &Value) -> Result<()> {
    let code = value["code"]
        .as_i64()
        .or_else(|| value["code"].as_str()?.parse().ok())
        .ok_or_else(AppError::protocol)?;
    if code == 0 {
        Ok(())
    } else {
        Err(AppError::new(
            "routerGateway",
            format!("路由器读取失败（代码 {code}）。"),
            false,
        ))
    }
}

fn check_gateway_identity(value: &Value, id: &str) -> Result<()> {
    if ["routerId", "routerID", "deviceId"].into_iter().any(|key| {
        value
            .get(key)
            .is_some_and(|reported| crate::models::id(reported) != id)
    }) {
        return Err(AppError::protocol());
    }
    Ok(())
}

fn traffic_payload<'a>(response: &'a Value, id: &str) -> Result<&'a Value> {
    let is_traffic = |value: &Value| value.get("wanTX").is_some() || value.get("wanRX").is_some();
    let mut traffic = is_traffic(response).then_some(response);
    check_gateway_identity(response, id)?;
    for payload in ["result", "data"]
        .into_iter()
        .filter_map(|key| response.get(key))
    {
        if payload.get("code").is_some() {
            success(payload)?;
        }
        if is_traffic(payload) {
            check_gateway_identity(payload, id)?;
            if traffic.replace(payload).is_some() {
                return Err(AppError::protocol());
            }
        }
    }
    Ok(traffic.unwrap_or(response))
}
fn public_rate(panel: &DevicePanel, name: &str) -> Option<RouterRate> {
    let property = rate_property(panel, name)?;
    let value = property.value.as_ref()?.as_f64()?;
    if property.code != Some(0)
        || !crate::reading_units::valid(property, property.value.as_ref()?)
        || !(0.0..=MAX_SAFE_RATE as f64).contains(&value)
        || (!matches!(property.format.as_str(), "float" | "double") && value.fract() != 0.0)
    {
        return None;
    }
    let unit = property
        .unit
        .as_deref()
        .map(str::trim)
        .filter(|unit| !unit.is_empty() && unit.len() <= 32 && !unit.chars().any(char::is_control))
        .map(str::to_owned);
    Some(RouterRate { value, unit })
}

fn session_or_permission_error(error: &AppError) -> bool {
    matches!(
        error.kind.as_str(),
        "authExpired" | "permissionDenied" | "staleContext"
    )
}

async fn gateway_request(cloud: &Cloud, device: &Device, path: &str, data: Value) -> Result<Value> {
    let value = tokio::time::timeout(
        READ_BUDGET,
        cloud.request_router_read(&device.model, path, data),
    )
    .await
    .map_err(|_| AppError::new("network", "读取路由器速率超时。", true))??;
    success(&value)?;
    Ok(value)
}

async fn read_gateway(
    cloud: &Cloud,
    device: &Device,
    id: &str,
    report: &mut RouterReport,
) -> Result<()> {
    let traffic = gateway_request(cloud, device, CLIENTS, traffic_request(&device.model, id));
    let details = async {
        if device.model != MODEL {
            return Ok::<_, AppError>((None, None));
        }
        let (init, routers) = tokio::join!(
            gateway_request(
                cloud,
                device,
                INIT,
                json!({"method":"POST","params":{"deviceId":id}})
            ),
            gateway_request(
                cloud,
                device,
                ROUTERS,
                json!({"method":"GET","params":{"deviceId":id}})
            )
        );
        // A per-endpoint refusal on these supplemental reads does not change
        // an already authorized WAN sample. Session expiry still invalidates it.
        let optional = |result: Result<Value>| match result {
            Err(error) if matches!(error.kind.as_str(), "authExpired" | "staleContext") => {
                Err(error)
            }
            result => Ok(result.ok()),
        };
        Ok((optional(init)?, optional(routers)?))
    };
    let (traffic, details) = tokio::join!(traffic, details);
    let traffic = match traffic {
        Ok(traffic) => Some(traffic),
        Err(error) if session_or_permission_error(&error) || error.kind == "routerGateway" => {
            return Err(error);
        }
        Err(_) => None,
    };
    let (init, routers) = details?;
    if let Some(init) = init {
        if init["routerId"].as_str() != Some(id) {
            return Err(AppError::protocol());
        }
        report.network = "ok".into();
    }
    report.wifi7 = routers
        .as_ref()
        .and_then(|v| v["deviceList"].as_array())
        .and_then(|list| list.iter().find(|router| router["id"].as_str() == Some(id)))
        .and_then(|router| binary(&router["capabilities"]["Wi-Fi_7"]));
    let Some(traffic) = traffic else {
        return Ok(());
    };
    let traffic = traffic_payload(&traffic, id)?;
    // The device-list response carries router-wide instantaneous WAN rates.
    // Client rates, byte counters and Wi-Fi link speeds are different readings.
    report.upload = wan_rate(&traffic["wanTX"]);
    report.download = wan_rate(&traffic["wanRX"]);
    Ok(())
}

pub(crate) fn count_property(panel: &DevicePanel) -> Option<&Property> {
    let p = public_property(panel, "connected-device-number")?;
    (p.value_list.is_none() && (matches!(p.format.as_str(), "uint8"|"uint16"|"uint32"|"int8"|"int16"|"int32")
        || (panel.model == "isa.router.mr01hl" && p.format=="string" && (p.siid,p.piid)==(2,3)))).then_some(p)
}

async fn fill_public_rates(
    cloud: &Cloud,
    panel: &mut DevicePanel,
    report: &mut RouterReport,
) -> Result<()> {
    let params = [(UPLOAD, &report.upload), (DOWNLOAD, &report.download)]
        .into_iter()
        .filter(|(_, current)| current.is_none())
        .filter_map(|(name, _)| rate_property(panel, name))
        .chain(count_property(panel))
        .map(|property| json!({"did":panel.did,"siid":property.siid,"piid":property.piid}))
        .collect::<Vec<_>>();
    if params.is_empty() {
        return Ok(());
    }
    let rows = cloud.read_router_rates(panel, params).await?;
    spec::apply_reads(panel, &rows);
    report.connected_device_count = count_property(panel).filter(|p|p.code==Some(0)).and_then(|p| {
        let v = p.value.as_ref()?;
        if p.format != "string" && !crate::reading_units::valid(p,v) { return None; }
        u16::try_from(v.as_u64()?).ok()
    });
    report.upload = report.upload.take().or_else(|| public_rate(panel, UPLOAD));
    report.download = report
        .download
        .take()
        .or_else(|| public_rate(panel, DOWNLOAD));
    Ok(())
}

pub async fn load(cloud: &Cloud, specs: &SpecRepository, device: &Device) -> Result<RouterReport> {
    if device.split_route.is_some()
        || device.spec_type.is_some() && !is_router(&device.model, device.spec_type.as_deref())
    {
        return Err(AppError::invalid("没有可用的路由器状态绑定。"));
    }
    let mut report = RouterReport::new(device);
    if !device.online || device.unsupported_reason.is_some() {
        return Ok(report);
    }
    if let Some(id) = gateway_id(device) {
        if let Err(error) = read_gateway(cloud, device, id, &mut report).await {
            // A refusal belongs to this sample. Do not use another route to retry it.
            if session_or_permission_error(&error) || error.kind == "routerGateway" {
                return Err(error);
            }
        }
    }
    if report.upload.is_none() || report.download.is_none() || report.connected_device_count.is_none() {
        let public = match specs.panel(device).await {
            Ok(mut panel) if is_router(&panel.model, panel.spec_type.as_deref()) => {
                fill_public_rates(cloud, &mut panel, &mut report).await
            }
            Ok(_) => return Err(AppError::invalid("没有可用的路由器状态绑定。")),
            Err(error) => Err(error),
        };
        if let Err(error) = public {
            if session_or_permission_error(&error) {
                return Err(error);
            }
        }
    }
    report.fetched_at = epoch_secs();
    Ok(report)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        auth::Credentials,
        metadata_cache::{Key, MetadataCache},
    };

    fn device(model: &str, did: &str) -> Device {
        let slug = model.replace(".router.", "-");
        serde_json::from_value(json!({"did":did,"model":model,"online":true,"name":"router",
            "roomId":"r","roomName":"r","specType":format!("urn:miot-spec-v2:device:router:0000A036:{slug}:1")})).unwrap()
    }

    async fn specs(device: &Device, properties: Vec<Value>) -> SpecRepository {
        let urn = device.spec_type.as_ref().unwrap();
        SpecRepository::from_test_metadata(MetadataCache::fixture(Key::Instance(urn.clone()), json!({
            "type":urn,"services":[{"iid":2,"type":"urn:miot-spec-v2:service:router:0000783E:fixture:1",
                "properties":properties}]
        })).await)
    }

    fn property(piid: u32, name: &str, unit: Option<&str>) -> Value {
        json!({"iid":piid,"type":format!("urn:miot-spec-v2:property:{name}:0000009E:fixture:1"),
            "format":"uint32","access":["read"],"unit":unit})
    }

    fn cloud(mock: impl Fn(&str, Value) -> Result<Value> + Send + Sync + 'static) -> Cloud {
        Cloud::new(Credentials {
            user_id: "1".into(),
            security: "AAECAwQFBgcICQoLDA0ODw==".into(),
            service_token: "fixture".into(),
            region: "cn".into(),
            device_id: "fixture".into(),
            service_id: "mijia".into(),
            c_user_id: "fixture".into(),
        })
        .unwrap()
        .with_test_request(move |path, body| mock(path, body.unwrap()))
    }

    #[tokio::test]
    async fn rd15_reads_zero_count_without_client_ids() {
        let d = device("xiaomi.router.rd15", "miot-fixture");
        let specs = specs(&d, vec![property(3,"connected-device-number",None),property(20,"connect-device-ids",None)]).await;
        let mock = cloud(|path,body| {
            assert_eq!(path,"/miotspec/prop/get");
            assert_eq!(body["params"],json!([{"did":"miot-fixture","siid":2,"piid":3}]));
            Ok(json!([{"did":"miot-fixture","siid":2,"piid":3,"code":0,"value":0}]))
        });
        assert_eq!(load(&mock,&specs,&d).await.unwrap().connected_device_count,Some(0));
    }

    #[test]
    fn ra81_reads_only_its_public_status_bindings() {
        let properties = [(1, "download-speed"), (2, "upload-speed"),
            (3, "connected-device-number"), (6, "status"), (9, "ppp-encrypted-password")]
            .map(|(piid, name)| json!({
                "siid":2,"piid":piid,"name":name,"format":"uint16","description":name,"access":["read"]
            }));
        let mut panel: DevicePanel = serde_json::from_value(json!({
            "did":"fixture","model":"xiaomi.router.ra81",
            "specType":"urn:miot-spec-v2:device:router:0000A036:xiaomi-ra81:1",
            "services":[{"siid":2,"name":"router","description":"Router","properties":properties,"actions":[]}]
        })).unwrap();
        let requests = |panel: &DevicePanel| {
            display_read_params(panel, crate::spec::read_params(panel))
                .iter()
                .map(|row| row["piid"].as_u64().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(requests(&panel), [1, 2, 3, 6]);
        panel.services[0].properties[1].name = "wrong-binding".into();
        assert_eq!(requests(&panel), [1, 3, 6]);
    }
    #[tokio::test]
    async fn reports_network_and_aggregate_rates_without_client_or_password_data() {
        let device = device(MODEL, "miwifi.fixture");
        let specs = specs(&device, vec![]).await;
        let cloud = cloud(|path, body| {
            assert_eq!(body["params"]["deviceId"], "fixture");
            Ok(match path {
                INIT => json!({"code":0,"routerId":"fixture"}),
                ROUTERS => {
                    json!({"code":"0","deviceList":[{"id":"other","capabilities":{"Wi-Fi_7":0}},
                    {"id":"fixture","capabilities":{"Wi-Fi_7":1}}]})
                }
                CLIENTS => {
                    json!({"code":0,"wanTX":"0","wanRX":2510000,"devices":[{"password":"private","uSpeed":99}]})
                }
                _ => panic!("unexpected route {path}"),
            })
        });
        let report = load(&cloud, &specs, &device).await.unwrap();
        assert_eq!(report.network, "ok");
        assert_eq!(report.upload.as_ref().unwrap().value, 0.0);
        assert_eq!(report.download.as_ref().unwrap().value, 2510000.0);
        assert_eq!(report.wifi7, Some(true));
        let value = serde_json::to_value(report).unwrap();
        assert!(!value.to_string().contains("private"));
    }

    #[tokio::test]
    async fn reads_wan_totals_for_xiaomi_router_families_with_gateway_identity() {
        for (model, shared_helper) in [
            ("xiaomi.router.ra81", false),
            ("xiaomi.router.r4ac", false),
            ("xiaomi.router.r1350", false),
            ("xiaomi.router.rc02", false),
            ("xiaomi.router.rd08", true),
            ("xiaomi.router.rd02", true),
            ("xiaomi.router.rp08", true),
        ] {
            let mut device = device(model, "miwifi.fixture");
            let specs = specs(&device, vec![]).await;
            if shared_helper {
                device.did = "miot-fixture".into();
                device.partner_id = Some("fixture".into());
            }
            if model == "xiaomi.router.r1350" {
                device.spec_type = None;
            }
            let cloud = cloud(move |path, body| {
                assert_eq!(path, CLIENTS);
                let mut params =
                    json!({"routerID":"fixture","locale":"zh_CN","v":"2","refresh":"1"});
                if shared_helper {
                    params["deviceId"] = json!("fixture");
                }
                assert_eq!(body, json!({"method":"GET","params":params}));
                Ok(json!({"code":0,"wanTX":123,"wanRX":"456"}))
            });
            let report = load(&cloud, &specs, &device).await.unwrap();
            assert_eq!(report.model, model);
            assert_eq!(report.upload.unwrap().value, 123.0);
            assert_eq!(report.download.unwrap().value, 456.0);
        }
    }

    #[tokio::test]
    async fn hualai_reports_bytes_using_the_published_address_and_exact_plugin_scale() {
        let device = device("isa.router.mr01hl", "miot-fixture");
        let raw = serde_json::from_str(include_str!(
            "fixtures/compatibility/router--isa.router.mr01hl.json"
        ))
        .unwrap();
        let specs = SpecRepository::from_test_metadata(
            MetadataCache::fixture(Key::Instance(device.spec_type.clone().unwrap()), raw).await,
        );
        let cloud = cloud(|path, body| {
            assert_eq!(path, "/miotspec/prop/get");
            assert_eq!(
                body["params"],
                json!([
                    {"did":"miot-fixture","siid":2,"piid":2},{"did":"miot-fixture","siid":2,"piid":1},{"did":"miot-fixture","siid":2,"piid":3}
                ])
            );
            Ok(json!([
                {"did":"miot-fixture","siid":2,"piid":2,"code":0,"value":0},
                {"did":"miot-fixture","siid":2,"piid":1,"code":0,"value":1281},
                {"did":"miot-fixture","siid":2,"piid":3,"code":0,"value":1}
            ]))
        });
        let report = load(&cloud, &specs, &device).await.unwrap();
        let upload = report.upload.unwrap();
        let download = report.download.unwrap();
        assert_eq!((upload.value, upload.unit.as_deref()), (0.0, Some("B/s")));
        assert_eq!(
            (download.value, download.unit.as_deref()),
            (1281.0, Some("B/s"))
        );
    }

    #[test]
    fn hualai_unit_override_preserves_explicit_units_and_unverified_bindings() {
        let device = device("isa.router.mr01hl", "miot-fixture");
        let mut raw: Value = serde_json::from_str(include_str!(
            "fixtures/compatibility/router--isa.router.mr01hl.json"
        ))
        .unwrap();
        raw["services"][1]["properties"][0]["unit"] = json!("kbps");
        raw["services"][1]["properties"][1]["iid"] = json!(31);
        let panel = spec::parse_panel(&device, &raw).unwrap();
        assert_eq!(
            rate_property(&panel, DOWNLOAD).unwrap().unit.as_deref(),
            Some("kbps")
        );
        assert_eq!(
            rate_property(&panel, UPLOAD).unwrap().unit.as_deref(),
            Some("none")
        );
    }

    #[tokio::test]
    async fn gateway_reads_direct_and_wrapped_wan_totals_without_using_client_rates() {
        let device = device("xiaomi.router.rp08", "miwifi.fixture");
        let specs = specs(&device, vec![]).await;
        let sample = json!({"code":"0","routerID":"fixture","wanTX":0,"wanRX":"4096.5","devices":[{"dSpeed":99}]});
        for reply in [
            sample.clone(),
            json!({"code":0,"data":sample}),
            json!({"code":0,"result":sample}),
        ] {
            let cloud = cloud(move |path, _| {
                assert_eq!(path, CLIENTS);
                Ok(reply.clone())
            });
            let report = load(&cloud, &specs, &device).await.unwrap();
            assert_eq!(report.upload.unwrap().value, 0.0);
            assert_eq!(report.download.unwrap().value, 4096.5);
        }
    }

    #[test]
    fn wrapped_traffic_requires_matching_identity_and_an_unambiguous_payload() {
        assert!(traffic_payload(
            &json!({"code":0,"data":{"routerID":"other","wanRX":123}}),
            "fixture"
        )
        .is_err());
        assert!(traffic_payload(
            &json!({"code":0,"wanRX":123,"data":{"wanRX":456}}),
            "fixture"
        )
        .is_err());
        assert!(traffic_payload(
            &json!({"code":0,"data":{"wanRX":123},"result":{"wanTX":1}}),
            "fixture"
        )
        .is_err());
    }

    #[tokio::test]
    async fn fills_only_the_missing_direction_with_the_actual_public_binding_and_unit() {
        let device = device("xiaomi.router.cr8819", "miwifi.fixture");
        let specs = specs(
            &device,
            vec![
                property(20, DOWNLOAD, Some("KByte/s")),
                property(21, UPLOAD, None),
                property(9, "ppp-encrypted-password", None),
            ],
        )
        .await;
        let cloud = cloud(|path, body| {
            if path == CLIENTS {
                return Ok(
                    json!({"code":0,"wanTX":0,"wanRX":-1,"totalRX":8192,"devices":[{"dSpeed":999}]}),
                );
            }
            assert_eq!(path, "/miotspec/prop/get");
            assert_eq!(
                body,
                json!({"datasource":2,"params":[{"did":"miwifi.fixture","siid":2,"piid":20}]})
            );
            Ok(json!([{"did":"miwifi.fixture","siid":2,"piid":20,"code":0,"value":64}]))
        });
        let report = load(&cloud, &specs, &device).await.unwrap();
        assert_eq!(report.upload.unwrap().value, 0.0);
        let download = report.download.unwrap();
        assert_eq!(download.value, 64.0);
        assert_eq!(download.unit.as_deref(), Some("KByte/s"));
    }

    #[tokio::test]
    async fn rd08_published_byte_rate_preserves_denied_direction() {
        let device = device("xiaomi.router.rd08", "miot-fixture");
        let specs = specs(
            &device,
            vec![
                property(1, DOWNLOAD, None),
                property(2, UPLOAD, None),
                property(20, "connect-device-ids", None),
            ],
        )
        .await;
        let cloud = cloud(|path, body| {
            assert_eq!(path, "/miotspec/prop/get");
            assert_eq!(
                body,
                json!({"datasource":2,"params":[{"did":"miot-fixture","siid":2,"piid":2},
                {"did":"miot-fixture","siid":2,"piid":1}]})
            );
            Ok(
                json!([{"did":"miot-fixture","siid":2,"piid":1,"code":0,"value":2055},
                {"did":"miot-fixture","siid":2,"piid":2,"code":-704010000,"value":555}]),
            )
        });
        let report = load(&cloud, &specs, &device).await.unwrap();
        assert!(report.upload.is_none());
        let download = report.download.unwrap();
        assert_eq!(download.value, 2055.0);
        assert_eq!(download.unit.as_deref(),Some("B/s"));
    }

    #[tokio::test]
    async fn refuses_replies_for_other_routers_and_never_retries_an_authorization_denial() {
        let device = device("xiaomi.router.ra81", "miwifi.fixture");
        let no_properties = specs(&device, vec![]).await;
        let wrong_router = cloud(|path, _| {
            assert_eq!(path, CLIENTS);
            Ok(json!({"code":0,"routerId":"other","wanRX":123,"wanTX":456}))
        });
        let report = load(&wrong_router, &no_properties, &device).await.unwrap();
        assert!(report.upload.is_none() && report.download.is_none());
        let specs = specs(&device, vec![property(1, DOWNLOAD, Some("B/s"))]).await;
        for kind in ["authExpired", "permissionDenied", "routerGateway"] {
            let denied = cloud(move |path, _| {
                assert_eq!(path, CLIENTS);
                Err(AppError::new(kind, "fixture", false))
            });
            assert_eq!(load(&denied, &specs, &device).await.unwrap_err().kind, kind);
        }
    }

    #[tokio::test]
    async fn a_gateway_session_failure_is_preserved_when_optional_metadata_is_invalid() {
        let device = device(MODEL, "miwifi.fixture");
        let specs = specs(&device, vec![property(1, DOWNLOAD, Some("B/s"))]).await;
        let cloud = cloud(|path, _| match path {
            INIT => Ok(json!({"code":0,"routerId":"other"})),
            ROUTERS => Ok(json!({"code":"0","deviceList":[]})),
            CLIENTS => Err(AppError::auth()),
            _ => panic!("unexpected route {path}"),
        });
        assert_eq!(
            load(&cloud, &specs, &device).await.unwrap_err().kind,
            "authExpired"
        );
    }

    #[tokio::test]
    async fn wrapped_refusals_cannot_trigger_a_fallback_read() {
        let device = device("xiaomi.router.ra81", "miwifi.fixture");
        let specs = specs(&device, vec![property(1, DOWNLOAD, Some("B/s"))]).await;
        let cloud = cloud(|path, _| {
            assert_eq!(path, CLIENTS);
            Ok(json!({"code":0,"result":{"code":-704010000,"wanRX":123}}))
        });
        assert_eq!(
            load(&cloud, &specs, &device).await.unwrap_err().kind,
            "routerGateway"
        );
    }

    #[tokio::test]
    async fn supplemental_permission_failure_keeps_authorized_wan_rates() {
        let device = device(MODEL, "miwifi.fixture");
        let specs = specs(&device, vec![]).await;
        let cloud = cloud(|path, _| match path {
            CLIENTS => Ok(json!({"code":0,"wanTX":7,"wanRX":15})),
            INIT | ROUTERS => Err(AppError::new("permissionDenied", "fixture", false)),
            _ => panic!("unexpected route {path}"),
        });
        let report = load(&cloud, &specs, &device).await.unwrap();
        assert_eq!(report.network, "unknown");
        assert_eq!(report.upload.unwrap().value, 7.0);
        assert_eq!(report.download.unwrap().value, 15.0);
        assert!(report.wifi7.is_none());
    }

    #[tokio::test]
    async fn offline_and_unpublished_rates_do_not_invent_upload_speed() {
        let mut device = device("xiaomi.router.r4ac", "miot-fixture");
        let specs = specs(&device, vec![property(1, DOWNLOAD, Some("B/s"))]).await;
        let direct = cloud(|path, body| {
            assert_eq!(path, "/miotspec/prop/get");
            assert_eq!(
                body["params"],
                json!([{"did":"miot-fixture","siid":2,"piid":1}])
            );
            Ok(json!([{"did":"miot-fixture","siid":2,"piid":1,"code":0,"value":0}]))
        });
        let report = load(&direct, &specs, &device).await.unwrap();
        assert!(report.upload.is_none());
        assert_eq!(report.download.unwrap().value, 0.0);
        device.online = false;
        let no_requests = cloud(|path, _| panic!("unexpected request {path}"));
        let report = load(&no_requests, &specs, &device).await.unwrap();
        assert!(report.upload.is_none() && report.download.is_none());
    }

    #[test]
    fn only_the_three_status_read_paths_are_allowed() {
        for path in [INIT, CLIENTS, ROUTERS] {
            assert!(is_read_path(path));
        }
        for path in [
            "/appgateway/third/miwifi/app/r/api/xqnetwork/wifi_detail_all",
            "/appgateway/third/miwifi/app/r/api/xqnetwork/start_wifi_eno",
            "/appgateway/third/miwifi/app/s/api/set_device_nickname",
            "/appgateway/third/miwifi/app/r/api/misystem/set_channel",
        ] {
            assert!(!is_gateway_path(path));
        }
    }
    #[test]
    fn authenticated_gateway_identity_is_required() {
        assert_eq!(
            gateway_id(&device(MODEL, "miwifi.fixture")),
            Some("fixture")
        );
        let mut d = device("xiaomi.router.ra81", "unknown");
        assert!(gateway_id(&d).is_none());
        d.partner_id = Some("private-gateway".into());
        assert_eq!(gateway_id(&d).unwrap(), "private-gateway");
        assert!(!serde_json::to_string(&d)
            .unwrap()
            .contains("private-gateway"));
        d.shared_read_only = true;
        assert!(gateway_id(&d).is_none());
        d.shared_read_only = false;
        d.model = "isa.router.mr01hl".into();
        assert!(gateway_id(&d).is_none());
    }
}
