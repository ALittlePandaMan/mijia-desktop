//! Public standard daily capabilities. The policy is shared verbatim with the
//! frontend; a manifest is presentation metadata, never authorization to write.
use crate::models::{DevicePanel, Property};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityProperty {
    pub role: String,
    pub siid: u32,
    pub piid: u32,
    pub service: String,
    pub name: String,
    pub label: String,
    pub kind: String,
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityAction {
    pub role: String,
    pub siid: u32,
    pub aiid: u32,
    pub service: String,
    pub name: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrivateFeature {
    pub feature: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCapabilities {
    pub version: u8,
    pub family: String,
    pub read_only: bool,
    pub category: Option<String>,
    pub profile: String,
    pub properties: Vec<CapabilityProperty>,
    pub actions: Vec<CapabilityAction>,
    pub private_features: Vec<PrivateFeature>,
    #[serde(default)]
    pub events: Vec<CapabilityEvent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityEvent {
    pub role: String,
    pub siid: u32,
    pub eiid: u32,
    pub service: String,
    pub name: String,
    pub arguments: Vec<u32>,
}

#[derive(Clone, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct CategoryRule {
    #[serde(default)]
    family: String,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    readings: HashMap<String, Vec<String>>,
    primary: Vec<String>,
    properties: HashMap<String, Vec<String>>,
    actions: HashMap<String, Vec<String>>,
    private_features: Vec<PrivateFeature>,
    #[serde(default)]
    safe_settings: HashMap<String, Vec<String>>,
    #[serde(default)]
    events: HashMap<String, Vec<String>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ModelRule {
    spec_types: Vec<String>,
    primary: Vec<String>,
    properties: HashMap<String, Vec<String>>,
    readings: HashMap<String, Vec<String>>,
    events: HashMap<String, Vec<String>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Rules {
    #[serde(default)]
    models: HashMap<String, ModelRule>,
    speed_names: Vec<String>,
    speed_service_categories: Vec<String>,
    washer_pause_names: Vec<String>,
    parameterized_actions: Vec<String>,
    action_input_names: Vec<String>,
    aliases: HashMap<String, String>,
    readings: Vec<String>,
    reading_services: Vec<String>,
    excluded_services: Vec<String>,
    labels: HashMap<String, String>,
    action_labels: HashMap<String, String>,
    categories: HashMap<String, CategoryRule>,
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str(include_str!("../../src/device-capability-rules.json"))
            .expect("bundled daily capability policy must be valid")
    })
}

pub(crate) fn category(typ: Option<&str>) -> Option<String> {
    let mut parts = typ?.split(':');
    if !matches!(parts.next(), Some("urn"))
        || !matches!(parts.next(), Some("miot-spec-v2" | "miot-spec-v3"))
        || parts.next() != Some("device")
    {
        return None;
    }
    let name = parts.next()?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        || parts.next().is_none()
    {
        return None;
    }
    Some(
        rules()
            .aliases
            .get(name)
            .map_or(name, String::as_str)
            .to_owned(),
    )
}
pub(crate) fn is_speed_name(name: &str) -> bool {
    rules().speed_names.iter().any(|n| n == name)
}

pub fn read_only_category(typ: Option<&str>) -> bool {
    category(typ)
        .and_then(|category| rules().categories.get(&category))
        .is_some_and(|rule| rule.read_only)
}

fn numeric(format: &str) -> bool {
    matches!(
        format,
        "uint8"
            | "uint16"
            | "uint32"
            | "uint64"
            | "int8"
            | "int16"
            | "int32"
            | "int64"
            | "float"
            | "double"
    )
}

pub(crate) fn climate_partner(model:&str, spec:Option<&str>) -> bool {
    match category(spec).as_deref() {
        Some("air-condition-outlet") => true,
        Some("air-conditioner") => model.contains(".acpartner.") || matches!(model,
            "line.airc.ktbl"|"line.airc.fktbl"|"line.airc.air02"|"fawad.airc.5001"|"fawad.airc.5101"),
        _ => false,
    }
}

/// A partial settings adapter never grants access to the remaining private
/// commands on a lock or stove. This check is independent of the renderer.
pub(crate) fn auxiliary_heat(panel: &DevicePanel) -> Option<&Property> {
    if panel.model!="xiaomi.airc.h09r00" || panel.route_did.is_some()
        || !(1..=4).any(|v| panel.spec_type.as_deref()==Some(format!(
            "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h09r00:{v}").as_str())) { return None; }
    let mut services=panel.services.iter().filter(|s|s.siid==2);
    let service=services.next()?;
    if services.next().is_some() || service.name!="air-conditioner" {return None;}
    let field=|id| {
        let mut fields=service.properties.iter().filter(|p|p.piid==id&&p.siid==2);
        let p=fields.next()?;
        (fields.next().is_none() && p.unsupported_reason.is_none()
            && p.access.iter().any(|a|a=="read")).then_some(p)
    };
    let (on,mode,heater)=(field(1)?,field(2)?,field(9)?);
    (on.name=="on" && on.format=="bool" && mode.name=="mode"
        && mode.value_list.as_ref()?.iter().any(|o|o.value==5&&o.description.eq_ignore_ascii_case("Heat"))
        && heater.name=="heater" && heater.format=="bool" && heater.access.iter().any(|a|a=="write"))
        .then_some(heater)
}

fn high_risk_category(category: Option<&str>) -> bool {
    category.is_some_and(|cat| {
        matches!(cat, "safe-box" | "phone")
            || cat.split('-').any(|part| {
                matches!(
                    part,
                    "lock" | "door" | "garage" | "gas" | "alarm" | "stove" | "car"
                )
            })
    })
}

pub fn property_write_allowed(panel: &DevicePanel, siid: u32, piid: u32) -> bool {
    let caps = resolve_device_capabilities(panel);
    if matches!(panel.model.as_str(),"njcuk.enstor.ap01"|"fiser.valve.bhq2p") { return false; }
    if panel.model==crate::switch_mode::GIOT {
        return (siid,piid)==(2,1) && crate::switch_mode::giot_fields(panel).is_some();
    }
    if panel.model=="xiaomi.airc.h09r00" && (siid,piid)==(2,9) {
        return auxiliary_heat(panel).is_some();
    }
    if caps.category.as_deref()==Some("kettle") {
        return crate::kettle::writable(panel,siid,piid);
    }
    if climate_partner(&panel.model,panel.spec_type.as_deref()) {
        return !caps.read_only && panel.route_did.is_none() && panel.unsupported_reason.is_none()
            && panel.services.iter().filter(|s|s.name=="air-conditioner").count()==1
            && caps.properties.iter().any(|b|b.siid==siid && b.piid==piid && b.kind!="reading"
                && (b.role.starts_with("air-conditioner.")|| b.role.starts_with("fan-control.")));
    }
    if caps.category.as_deref() == Some("washer") && panel.model != crate::washer::MODEL {
        return caps
            .properties
            .iter()
            .any(|p| p.siid == siid && p.piid == piid && p.kind != "reading");
    }
    if matches!(caps.category.as_deref(), Some("switch" | "camera")) {
        return caps
            .properties
            .iter()
            .any(|p| p.siid == siid && p.piid == piid && p.kind != "reading");
    }
    !caps.read_only
        && (!high_risk_category(caps.category.as_deref())
            || caps
                .properties
                .iter()
                .any(|p| p.siid == siid && p.piid == piid && p.kind != "reading"))
}

pub fn action_write_allowed(panel: &DevicePanel, _siid: u32, _aiid: u32) -> bool {
    let caps = resolve_device_capabilities(panel);
    if matches!(panel.model.as_str(),"njcuk.enstor.ap01"|"fiser.valve.bhq2p"|crate::switch_mode::GIOT) || climate_partner(&panel.model,panel.spec_type.as_deref()) { return false; }
    if caps.category.as_deref()==Some("kettle") { return !caps.read_only && (crate::kettle::cancellation(panel,_siid,_aiid) || crate::kettle::can_start(panel,_siid,_aiid)); }
    !caps.read_only
        && !matches!(caps.category.as_deref(), Some("switch" | "camera"))
        && !high_risk_category(caps.category.as_deref())
}
pub fn motion_feedback(panel: &DevicePanel, siid: u32) -> Option<&Property> {
    panel
        .services
        .iter()
        .find(|s| s.siid == siid)?
        .properties
        .iter()
        .find(|p| {
            p.access.iter().any(|a| a == "read")
                && (p.name == "current-position" && valid_range(p)
                    || p.name == "status" && valid_choices(p))
        })
}
fn motion_command(panel: &DevicePanel, p: &Property) -> bool {
    matches!(
        category(panel.spec_type.as_deref()).as_deref(),
        Some("airer" | "curtain")
    ) && p.name == "motor-control"
        && p.access.iter().any(|a| a == "write")
        && !p.access.iter().any(|a| a == "read")
        && valid_choices(p)
        && motion_feedback(panel, p.siid).is_some()
        && p.value_list.as_ref().is_some_and(|vs| {
            vs.iter().all(|v| {
                matches!(
                    v.description.trim().to_lowercase().as_str(),
                    "up" | "down" | "open" | "close" | "pause" | "stop" | "raise" | "lower"
                )
            })
        })
}

fn valid_numeric(value: f64, format: &str) -> bool {
    if !value.is_finite() { return false; }
    if matches!(format, "float" | "double") { return true; }
    value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0
        && crate::spec::valid_scalar(format, &Value::from(value as i64))
}

fn kind(property: &Property) -> Option<&'static str> {
    if property.unsupported_reason.is_some()
        || !matches!(property.format.as_str(), "bool" | "string") && !numeric(&property.format)
    {
        return None;
    }
    if property.name == "on" && property.format != "bool" {
        return None;
    }
    if [
        "temperature",
        "target-temperature",
        "refrigerator-temperature",
        "freezer-temperature",
        "refrigerating-room",
        "freezing-room",
        "refrigerator-temperature-set",
        "freezer-temperature-set",
    ]
    .contains(&property.name.as_str())
        && (!numeric(&property.format)
            || !matches!(
                property.unit.as_deref(),
                Some("celsius" | "fahrenheit" | "kelvin")
            ))
    {
        return None;
    }
    if ["relative-humidity", "target-humidity"].contains(&property.name.as_str())
        && (!numeric(&property.format)
            || !matches!(property.unit.as_deref(), Some("percentage" | "percent")))
    {
        return None;
    }
    let readable = property.access.iter().any(|access| access == "read");
    if readable && property.access.iter().any(|access| access == "write") {
        if property.format == "bool"
            && property.value_list.is_none()
            && property.value_range.is_none()
        {
            return Some(if property.name == "on" {
                "power"
            } else {
                "toggle"
            });
        }
        if valid_choices(property) {
            return Some("enum");
        }
        if valid_range(property) {
            return Some("range");
        }
    }
    readable.then_some("reading")
}

pub(crate) fn valid_choices(p: &Property) -> bool {
    p.value_range.is_none()
        && p.value_list.as_ref().is_some_and(|v| {
            !v.is_empty()
                && v.iter().all(|c| crate::spec::valid_scalar(&p.format, &c.value))
                && v.iter()
                    .enumerate()
                    .all(|(i, c)| v[..i].iter().all(|other| !crate::spec::values_equal(&other.value, &c.value)))
        })
}
pub(crate) fn valid_range(p: &Property) -> bool {
    numeric(&p.format)
        && p.value_list.is_none()
        && p.value_range.as_ref().is_some_and(|r| {
            r.len() == 3 && r.iter().all(|v| valid_numeric(*v, &p.format)) && r[1] > r[0] && r[2] > 0.0
        })
}

/// The write exception is operation-scoped. Never infer this from the light category.
pub(crate) fn group_brightness(panel: &DevicePanel, p: &Property) -> bool {
    panel.model == "mijia.light.group3" && panel.route_did.is_none()
        && panel.unsupported_reason.is_none()
        && (1..=3).any(|v| panel.spec_type.as_deref() ==
            Some(format!("urn:miot-spec-v2:device:light:0000A001:mijia-group3:{v}:0000C802").as_str()))
        && (p.siid, p.piid) == (2, 2) && p.name == "brightness" && p.format == "uint8"
        && p.unit.as_deref() == Some("percentage") && p.value_list.is_none()
        && p.value_range.as_deref() == Some(&[1., 100., 1.][..])
        && p.unsupported_reason.is_none() && ["read","write"].iter().all(|a| p.access.iter().any(|x| x == a))
        && panel.services.iter().filter(|s| s.siid == 2).count() == 1
        && panel.services.iter().any(|s| s.siid == 2 && s.name == "light"
            && s.properties.iter().filter(|x| x.piid == 2 || x.name == "brightness").count() == 1
            && s.properties.iter().filter(|x| x.piid == 1 && x.name == "on" && x.format=="bool").count() == 1)
}

pub(crate) fn absolute_light_power(panel: &DevicePanel, property: &Property) -> bool {
    let category = category(panel.spec_type.as_deref());
    if !matches!(category.as_deref(), Some("light" | "night-light"))
        || panel.unsupported_reason.is_some()
        || panel.route_did.is_some()
        || property.siid == 0
        || property.piid == 0
        || property.name != "on"
        || property.format != "bool"
        || property.value_range.is_some()
        || property.value_list.is_some()
    {
        return false;
    }
    let mut services = panel.services.iter().filter(|s| s.siid == property.siid);
    let Some(service) = services.next() else { return false; };
    services.next().is_none()
        && (service.name == "light"
            || category.as_deref() == Some("night-light") && service.name == "night-light")
        && service.properties.iter().filter(|p| p.piid == property.piid || p.name == "on").count() == 1
}
pub fn resolve_device_capabilities(panel: &DevicePanel) -> DeviceCapabilities {
    let mut result = DeviceCapabilities {
        version: 2,
        family: "other".into(),
        read_only: false,
        category: category(panel.spec_type.as_deref()),
        profile: "none".into(),
        properties: vec![],
        actions: vec![],
        private_features: vec![],
        events: vec![],
    };
    let rules = rules();
    let Some(rule) = result
        .category
        .as_ref()
        .and_then(|name| rules.categories.get(name))
        .cloned()
    else {
        return result;
    };
    let mut rule = rule;
    if let Some(model) = rules.models.get(&panel.model).filter(|m| {
        panel
            .spec_type
            .as_ref()
            .is_some_and(|t| m.spec_types.contains(t))
    }) {
        rule.primary.extend(model.primary.clone());
        rule.properties.extend(model.properties.clone());
        rule.readings.extend(model.readings.clone());
        rule.events.extend(model.events.clone());
    }
    result.family = if rule.family.is_empty() {
        "other".into()
    } else {
        rule.family.clone()
    };
    result.read_only = rule.read_only;
    if panel.unsupported_reason.is_some() {
        return result;
    }
    result.private_features = rule.private_features.clone();
    if result.category.as_deref() == Some("television")
        && panel
            .services
            .iter()
            .any(|service| service.name == "ir-tv-control")
    {
        result.private_features.push(PrivateFeature {
            feature: "ir-remote".into(),
            reason: "此型号的电视按键采用红外专用协议，需已验证的码库与编码适配器，不能套用其他电视指令。".into(),
        });
    } else if panel.services.iter().any(|service| {
        matches!(
            service.name.as_str(),
            "ir-aircondition-control"
                | "ir-fan-control"
                | "ir-stb-control"
                | "ir-box-control"
                | "ir-light-control"
                | "ir-projector-control"
                | "ir-tv-control"
        )
    }) && !result
        .private_features
        .iter()
        .any(|feature| feature.feature == "ir-remote")
    {
        result.private_features.push(PrivateFeature {
            feature: "ir-remote".into(),
            reason: "此型号采用红外专用控制协议，需已验证的码库与编码适配器，不能套用通用指令。".into(),
        });
    }
    if !panel
        .services
        .iter()
        .any(|service| service.siid > 0 && rule.primary.contains(&service.name))
    {
        return result;
    }
    let mut services = HashMap::<u32, usize>::new();
    let mut properties = HashMap::<(u32, u32), usize>::new();
    let mut actions = HashMap::<(u32, u32), usize>::new();
    for service in &panel.services {
        *services.entry(service.siid).or_default() += 1;
        for property in &service.properties {
            *properties
                .entry((property.siid, property.piid))
                .or_default() += 1;
        }
        for action in &service.actions {
            *actions.entry((action.siid, action.aiid)).or_default() += 1;
        }
    }
    for service in &panel.services {
        if service.siid == 0
            || services.get(&service.siid) != Some(&1)
            || rules.excluded_services.contains(&service.name)
        {
            continue;
        }
        for property in &service.properties {
            if property.siid != service.siid
                || property.piid == 0
                || properties.get(&(property.siid, property.piid)) != Some(&1)
            {
                continue;
            }
            let Some(kind) =
                kind(property).or_else(|| motion_command(panel, property).then_some("command"))
            else {
                if property.name == "motor-control"
                    && rule
                        .properties
                        .get(&service.name)
                        .is_some_and(|names| names.contains(&property.name))
                    && property.access.iter().any(|access| access == "write")
                    && !property.access.iter().any(|access| access == "read")
                    && !result
                        .private_features
                        .iter()
                        .any(|feature| feature.feature == "movement-readback")
                {
                    result.private_features.push(PrivateFeature {
                        feature: "movement-readback".into(),
                        reason: "此型号的升降或开合指令没有属性回读能力；需验证独立运动状态后才能提供可靠控制。".into(),
                    });
                }
                continue;
            };
            let fields = rule.properties.get(&service.name);
            let speed = result.category.as_ref().is_some_and(|c| rules.speed_service_categories.contains(c))
                && rules.speed_names.contains(&property.name)
                && (service.name == "fan-control" || rule.primary.contains(&service.name))
                && matches!(kind, "range" | "enum")
                && service.properties.iter().filter(|other| {
                    rules.speed_names.contains(&other.name)
                        && matches!(self::kind(other), Some("range" | "enum"))
                }).take(2).count() == 1;
            let control = (!rule.read_only
                || rule
                    .safe_settings
                    .get(&service.name)
                    .is_some_and(|ps| ps.contains(&property.name)))
                && (speed || fields.is_some_and(|names| names.contains(&property.name)));
            let reading_service = rule.primary.contains(&service.name)
                || rule.properties.contains_key(&service.name)
                || rules.reading_services.contains(&service.name);
            let reading = property.access.iter().any(|access| access == "read")
                && (rule
                    .readings
                    .get(&service.name)
                    .is_some_and(|names| names.contains(&property.name))
                    || reading_service
                        && !property.access.iter().any(|access| access == "write")
                        && rules.readings.contains(&property.name));
            if result.category.as_deref() == Some("switch")
                && !(service.name == "switch" && property.name == "on")
            {
                continue;
            }
            if result.category.as_deref() == Some("camera")
                && !(service.name == "camera-control"
                    && ["on", "status", "fault"].contains(&property.name.as_str())
                    || service.name == "battery" && property.name == "battery-level")
            {
                continue;
            }
            if !control && !reading {
                continue;
            }
            result.properties.push(CapabilityProperty {
                role: format!("{}.{}", service.name, property.name),
                siid: property.siid,
                piid: property.piid,
                service: service.name.clone(),
                name: property.name.clone(),
                label: rules
                    .labels
                    .get(&property.name)
                    .unwrap_or(&property.description)
                    .clone(),
                kind: if control { kind } else { "reading" }.into(),
                unit: property.unit.clone(),
            });
        }
        for event in &service.events {
            if event.siid != service.siid
                || event.eiid == 0
                || !rule
                    .events
                    .get(&service.name)
                    .is_some_and(|names| names.contains(&event.name))
                || service
                    .events
                    .iter()
                    .filter(|e| e.eiid == event.eiid)
                    .count()
                    != 1
            {
                continue;
            }
            let mut seen = std::collections::HashSet::new();
            if !event.arguments.iter().all(|id| {
                seen.insert(*id) && service.properties.iter().filter(|p| p.piid == *id).count() == 1
            }) {
                continue;
            }
            result.events.push(CapabilityEvent {
                role: format!("{}.{}", service.name, event.name),
                siid: service.siid,
                eiid: event.eiid,
                service: service.name.clone(),
                name: event.name.clone(),
                arguments: event.arguments.clone(),
            });
        }
        for action in &service.actions {
            if result.category.as_deref() == Some("washer") && panel.model != crate::washer::MODEL {
                let choices = |name: &str| {
                    service
                        .properties
                        .iter()
                        .find(|p| p.name == name && p.access.iter().any(|a| a == "read"))
                        .and_then(|p| p.value_list.as_ref())
                        .map(|v| {
                            v.iter()
                                .map(|v| v.description.trim().to_lowercase())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                };
                if !choices("fault")
                    .iter()
                    .any(|v| matches!(v.as_str(), "no fault" | "no faults"))
                    || !choices("status").iter().any(|v| {
                        if action.name == "start-wash" {
                            rules.washer_pause_names.contains(v)
                        } else {
                            v == "busy"
                        }
                    })
                {
                    continue;
                }
            }
            if action.siid != service.siid
                || action.aiid == 0
                || actions.get(&(action.siid, action.aiid)) != Some(&1)
                || action.unsupported_reason.is_some()
                || rule.read_only
                || !rule
                    .actions
                    .get(&service.name)
                    .is_some_and(|names| names.contains(&action.name))
            {
                continue;
            }
            if !action.inputs.is_empty() {
                let role = format!(
                    "{}.{}",
                    result.category.as_deref().unwrap_or(""),
                    action.name
                );
                if !rules.parameterized_actions.contains(&role)
                    || !crate::spec::unique_action_inputs(service, action)
                    || !action.inputs.iter().all(|iid| {
                        let Some(p) = service.properties.iter().find(|p| p.piid == *iid) else {
                            return false;
                        };
                        rules.action_input_names.contains(&p.name)
                            && (result.category.as_deref() != Some("air-fryer")
                                || matches!(p.name.as_str(), "target-temperature" | "target-time" | "mode" | "cook-mode"))
                            && (valid_choices(p) || valid_range(p))
                    })
                {
                    continue;
                }
            }
            result.actions.push(CapabilityAction {
                role: format!("{}.{}", service.name, action.name),
                siid: action.siid,
                aiid: action.aiid,
                service: service.name.clone(),
                name: action.name.clone(),
                label: rules
                    .action_labels
                    .get(&action.name)
                    .unwrap_or(&action.description)
                    .clone(),
            });
        }
    }
    result.read_only = rule.read_only && !result.properties.iter().any(|p| p.kind != "reading");
    if !result.properties.is_empty() || !result.actions.is_empty() || !result.events.is_empty() {
        result.profile = "standard".into();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{models::Device, spec::parse_panel};
    use serde_json::json;
    use sha2::{Digest, Sha256};

    fn panel(raw: &str, model: &str) -> DevicePanel {
        let raw: Value = serde_json::from_str(raw).unwrap();
        let device: Device = serde_json::from_value(json!({"did":"public-fixture","name":model,"model":model,"online":true,"roomId":"","roomName":"","icon":null,"specType":raw["type"],"unsupportedReason":null})).unwrap();
        parse_panel(&device, &raw).unwrap_or_else(|e| panic!("{model}: {e:?}"))
    }

    #[test]
    fn published_multiple_fridge_compartments_keep_their_real_ids() {
        let panel = panel(
            include_str!("fixtures/compatibility/fridge--viomi.fridge.b1.json"),
            "viomi.fridge.b1",
        );
        let caps = resolve_device_capabilities(&panel);
        let targets: Vec<_> = caps
            .properties
            .iter()
            .filter(|p| p.name == "target-temperature")
            .map(|p| (p.siid, p.piid))
            .collect();
        assert_eq!(targets, vec![(3, 2), (4, 2)]);
        assert!(!caps
            .properties
            .iter()
            .any(|p| p.service == "fridge-factory"));
    }

    #[test]
    fn private_network_is_not_inferred_from_public_router_fields() {
        let panel = panel(
            include_str!("fixtures/compatibility/router--isa.router.mr01hl.json"),
            "isa.router.mr01hl",
        );
        let caps = resolve_device_capabilities(&panel);
        assert!(caps.properties.iter().all(|p| p.kind == "reading"));
        assert!(caps.actions.is_empty());
        assert!(caps
            .private_features
            .iter()
            .any(|p| p.feature == "router-network"));
    }

    #[test]
    fn write_only_movement_does_not_masquerade_as_readable_target() {
        let panel = panel(
            include_str!("fixtures/compatibility/airer--dooya.airer.2m.json"),
            "dooya.airer.2m",
        );
        let caps = resolve_device_capabilities(&panel);
        assert!(caps
            .properties
            .iter()
            .any(|p| p.siid == 3 && p.piid == 1 && p.kind == "power"));
        assert!(caps
            .properties
            .iter()
            .any(|p| p.name == "motor-control" && p.kind == "command"));
        let mut missing = panel.clone();
        for service in &mut missing.services {
            service
                .properties
                .retain(|p| p.name != "status" && p.name != "current-position");
        }
        assert!(!resolve_device_capabilities(&missing)
            .properties
            .iter()
            .any(|p| p.name == "motor-control"));
    }

    #[test]
    fn published_model_matrix_is_identical_to_the_typescript_resolver() {
        let report: Value = serde_json::from_str(include_str!(
            "fixtures/regression/device-capabilities-matrix.json"
        ))
        .unwrap();
        assert_eq!(report["passed"], true);
        assert_eq!(report["models"], 74);
        let hash = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
        assert_eq!(
            report["policySha256"],
            hash(include_bytes!("../../src/device-capability-rules.json"))
        );
        assert_eq!(
            report["resolverSha256"],
            hash(include_bytes!("../../src/device-capabilities.ts"))
        );
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fixtures/compatibility");
        for record in report["records"].as_array().unwrap() {
            let model = record["model"].as_str().unwrap();
            let raw =
                std::fs::read_to_string(fixtures.join(record["file"].as_str().unwrap())).unwrap();
            assert_eq!(
                record["sha256"],
                hash(raw.as_bytes()),
                "published fixture changed: {model}"
            );
            let actual = resolve_device_capabilities(&panel(&raw, model));
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                record["capabilities"],
                "frontend/backend semantic binding mismatch: {model}"
            );
        }
    }
    #[test]
    fn complete_catalog_matches_the_frontend_without_private_inference() {
        let report: Value = serde_json::from_str(include_str!(
            "fixtures/regression/device-catalog-matrix.json"
        ))
        .unwrap();
        assert_eq!(report["passed"], true);
        assert_eq!(report["models"], 303);
        assert_eq!(
            report["policySha256"],
            format!(
                "{:x}",
                Sha256::digest(include_bytes!("../../src/device-capability-rules.json"))
            )
        );
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fixtures/catalog");
        for row in report["records"].as_array().unwrap() {
            let raw =
                std::fs::read_to_string(fixtures.join(row["file"].as_str().unwrap())).unwrap();
            assert_eq!(
                row["sha256"],
                format!("{:x}", Sha256::digest(raw.as_bytes()))
            );
            let actual = resolve_device_capabilities(&panel(&raw, row["model"].as_str().unwrap()));
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                row["capabilities"],
                "{}",
                row["model"]
            );
        }
    }
}

#[cfg(test)]
mod expansion_tests {
    use super::*;
    use serde_json::json;
    fn panel(model: &str, file: &str) -> DevicePanel {
        let device:crate::models::Device=serde_json::from_value(json!({"did":"fixture","name":"fixture","model":model,"online":true,"roomId":"","roomName":""})).unwrap();
        let raw = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src/fixtures/expansion")
                .join(file),
        )
        .unwrap();
        crate::spec::parse_panel(&device, &serde_json::from_str(&raw).unwrap()).unwrap()
    }
    #[test]
    fn all_pinned_new_families_match_the_frontend() {
        let report: Value = serde_json::from_str(include_str!(
            "fixtures/regression/device-expansion-matrix.json"
        ))
        .unwrap();
        for row in report["records"].as_array().unwrap() {
            let p = panel(
                row["model"].as_str().unwrap(),
                row["file"].as_str().unwrap(),
            );
            assert_eq!(
                serde_json::to_value(resolve_device_capabilities(&p)).unwrap(),
                row["capabilities"],
                "{}",
                p.model
            );
        }
    }
    #[test]
    fn ordinary_lock_settings_never_authorize_credentials_or_unlock() {
        let p = panel("xiaomi.lock.m40", "xiaomi.lock.m40.json");
        let c = resolve_device_capabilities(&p);
        let setting = c
            .properties
            .iter()
            .find(|b| b.role == "lock-volume-management.door-operation-volume")
            .unwrap();
        assert!(property_write_allowed(&p, setting.siid, setting.piid));
        for service in &p.services {
            for action in &service.actions {
                assert!(!action_write_allowed(&p, action.siid, action.aiid));
            }
            for prop in &service.properties {
                if ["credential", "anti-lock", "child-lock"].contains(&prop.name.as_str()) {
                    assert!(!property_write_allowed(&p, prop.siid, prop.piid));
                }
            }
        }
    }
    #[test]
    fn stove_actions_remain_unavailable_even_when_the_spec_declares_them() {
        let p = panel("chunmi.i_stove.x1", "chunmi.i_stove.x1.json");
        for s in &p.services {
            for a in &s.actions {
                assert!(!action_write_allowed(&p, a.siid, a.aiid));
            }
        }
        assert!(resolve_device_capabilities(&p)
            .properties
            .iter()
            .all(|p| p.kind == "reading"));
    }
    #[test]
    fn high_risk_switch_and_camera_guards_block_unverified_writes_and_actions() {
        let make_panel = |spec_type: &str, service: &str, prop: &str| -> DevicePanel {
            serde_json::from_value(json!({
                "did": "guard-fixture",
                "model": "test.vendor.v1",
                "specType": spec_type,
                "services": [{
                    "siid": 2,
                    "name": service,
                    "description": service,
                    "properties": [{
                        "siid": 2, "piid": 1, "name": prop, "description": prop,
                        "format": "bool", "access": ["read", "write"]
                    }],
                    "actions": [{
                        "siid": 2, "aiid": 1, "name": "toggle", "description": "toggle",
                        "in": [], "out": []
                    }]
                }]
            }))
            .unwrap()
        };
        for spec_type in [
            "urn:miot-spec-v2:device:car:0000A000:test:1",
            "urn:miot-spec-v2:device:phone:0000A000:test:1",
            "urn:miot-spec-v2:device:smart-stove:0000A000:test:1",
            "urn:miot-spec-v2:device:garage-door:0000A000:test:1",
            "urn:miot-spec-v2:device:gas-valve:0000A000:test:1",
            "urn:miot-spec-v2:device:safe-box:0000A000:test:1",
        ] {
            let p = make_panel(spec_type, "custom", "on");
            assert!(!property_write_allowed(&p, 2, 1), "{spec_type}");
            assert!(!action_write_allowed(&p, 2, 1), "{spec_type}");
        }
        let sw_mode = make_panel("urn:miot-spec-v2:device:switch:0000A003:test:1", "switch", "mode");
        assert!(!property_write_allowed(&sw_mode, 2, 1));
        assert!(!action_write_allowed(&sw_mode, 2, 1));
        let sw_on = make_panel("urn:miot-spec-v2:device:switch:0000A003:test:1", "switch", "on");
        assert!(property_write_allowed(&sw_on, 2, 1));
        let cam_extra = make_panel("urn:miot-spec-v2:device:camera:0000A01C:test:1", "camera-control", "night-shot");
        assert!(!property_write_allowed(&cam_extra, 2, 1));
        let cam_on = make_panel("urn:miot-spec-v2:device:camera:0000A01C:test:1", "camera-control", "on");
        assert!(property_write_allowed(&cam_on, 2, 1));
        let holder = make_panel(
            "urn:miot-spec-v2:device:phone-holder:0000A000:test:1",
            "phone-holder",
            "charge-switch",
        );
        assert!(property_write_allowed(&holder, 2, 1));
        assert!(action_write_allowed(&holder, 2, 1));
        let remote = make_panel(
            "urn:miot-spec-v2:device:remote-control:0000A021:test:1",
            "switch-sensor",
            "mode",
        );
        assert!(!property_write_allowed(&remote, 2, 1));
        assert!(!action_write_allowed(&remote, 2, 1));
    }
}
