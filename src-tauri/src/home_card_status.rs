//! APK p49 -> SpecCardType/qxe -> c00: text items in the selected grid layout.
//! Display readings are separate from shortcut readback, including cache fallback.
use super::*;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeCardStatus {
    pub did: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outlet_power: Option<String>,
    pub revision: u64,
    pub read_started_at: u64,
    pub fields: Vec<StatusField>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusField {
    pub id: String,
    pub value: Option<Value>,
    pub text: String,
    pub writable: bool,
    pub visible: bool,
    pub live: bool,
    pub format: StatusFormat,
    pub gates: Vec<StatusGate>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusFormat {
    pub binding: String,
    pub kind: String,
    pub label: String,
    pub options: Vec<StatusOption>,
    pub unit: String,
    pub precision: Option<usize>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub integral: bool,
    pub percentage: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub divisor: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub router_metric: Option<&'static str>,
}
#[derive(Clone, Debug, Serialize)]
pub struct StatusOption {
    pub value: Value,
    pub text: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct StatusMatch {
    pub field: String,
    pub value: Option<Value>,
}
#[derive(Clone, Debug, Serialize)]
pub struct StatusGate {
    pub enable: Option<Vec<StatusMatch>>,
    pub disable: Option<Vec<StatusMatch>>,
    pub unknown: bool,
}
pub(super) struct DisplayPlan {
    pub shortcut: Option<CardPlan>,
    pub(super) device: Device,
    pub(super) group: Option<super::switch_group::GroupPlan>,
    items: Vec<TextItem>,
    outlet_meter: Option<Box<OutletMeter>>,
    switch_states: Vec<Property>,
    language: Value,
}
struct OutletMeter {
    property: Property,
    conversion: crate::energy::meter::Conversion,
}
struct TextItem {
    correction: Option<&'static crate::reading_units::Correction>,
    unavailable: bool,
    meter: Option<crate::energy::meter::Conversion>,
    item: Value,
    gate: CardPlan,
}
pub(super) struct Readings {
    pub controls: Values,
    statuses: Values,
    live: HashSet<(String, u32, u32)>,
}

pub(super) async fn compile(
    specs: &SpecRepository,
    resources: &crate::ui_resources::UiResourceRepository,
    cloud: Arc<Cloud>,
    config: &ConfigBundle,
    device: &Device,
) -> Result<DisplayPlan> {
    let mut result = DisplayPlan {
        device: device.clone(),
        shortcut: None,
        group: None,
        items: vec![],
        outlet_meter: None,
        switch_states: vec![],
        language: Value::Null,
    };
    if battery_only_cleaner(&device.model, device.spec_type.as_deref()) {
        if device.online && device.unsupported_reason.is_none() {
            let panel = specs.panel(device).await?;
            result.items = compile_items(config,device,&panel);
        }
        return Ok(result);
    }
    if live_summary(device, device.spec_type.as_deref()) && device.unsupported_reason.is_none() {
        if device.online {
            let panel = specs.panel(device).await?;
            result.items = compile_items(config,device,&panel);
        }
        return Ok(result);
    }
    if device.unsupported_reason.is_none()
        && crate::capabilities::climate_partner(&device.model, device.spec_type.as_deref()) {
        let panel=specs.panel(device).await?;
        result.shortcut=compile_panel(config,device,&panel)?;
        return Ok(result);
    }
    if device.unsupported_reason.is_some()
        || config
            .profiles
            .as_array()
            .into_iter()
            .flatten()
            .any(|row| array_strings(&row["models"]).any(|model| model == device.model))
    {
        return Ok(result);
    }
    let relay = device.spec_type.as_deref().is_some_and(relay_category);
    if !relay && device.spec_type.as_deref().and_then(urn_name) != Some("outlet") && device.spec_type.as_deref().is_some_and(|urn| {
        urn_name(urn)
            .and_then(|name| category_entry(config, name))
            .is_none_or(|entry| {
                !entry["card_instance"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|instance| {
                        instance["instance_type"] == 5 || instance["instance_type"] == 6
                    })
            })
    }) {
        return Ok(result);
    }
    let panel = specs.panel(device).await?;
    if battery_only_cleaner(&device.model,panel.spec_type.as_deref()) {
        result.items=compile_items(config,device,&panel);
        return Ok(result);
    }
    if relay && device.control_service_id.is_none() {
        result.group = super::switch_group::GroupPlan::new(device, panel.clone());
    }
    result.switch_states = panel
        .services
        .iter()
        .filter(|s| s.name == "switch" && device.control_service_id.is_none_or(|id| s.siid == id))
        .flat_map(|s| &s.properties)
        .filter(|p| p.name == "on" && (p.format == "bool" || power_value(p, true).is_some() && power_value(p, false).is_some()) && p.access.iter().any(|a| a == "read"))
        .cloned()
        .collect();
    result.shortcut = compile_panel(config, device, &panel)?;
    result.items = compile_items(config, device, &panel);
    result.outlet_meter = outlet_meter(device, &panel);
    if !result.items.is_empty() && device.online {
        if let Some(urn) = panel.spec_type {
            match resources.language(cloud, urn).await {
                Ok(language) => result.language = (*language.value).clone(),
                Err(error) if error.kind == "authExpired" || crate::cloud_backoff::limited(&error) => return Err(error),
                Err(_) => {}
            }
        }
    }
    Ok(result)
}
fn live_summary(device:&Device, urn:Option<&str>)->bool {
    urn.and_then(urn_name)==Some("router") || device.model=="njcuk.enstor.ap01"
        || urn.is_none() && device.model.contains(".router.")
}

fn outlet_meter(device: &Device, panel: &DevicePanel) -> Option<Box<OutletMeter>> {
    let urn = panel.spec_type.as_deref()?;
    if urn_name(urn) != Some("outlet") || panel.did != device.did || panel.model != device.model
        || device.spec_type.as_deref().is_some_and(|spec| spec != urn)
        || panel.route_did.is_some() || device.split_route.is_some() || device.control_service_id.is_some()
        || device.unsupported_reason.is_some() || panel.unsupported_reason.is_some()
    {
        return None;
    }
    let mut candidates = panel.services.iter().flat_map(|s| &s.properties).filter_map(|p| {
        let meter = crate::energy::meter::display(panel, p)??;
        (meter.unit == "W").then_some((p, meter))
    });
    let (property, meter) = candidates.next()?;
    if candidates.next().is_some() { return None; }
    Some(Box::new(OutletMeter {
        property: property.clone(),
        conversion: meter,
    }))
}

fn compile_items(config: &ConfigBundle, device: &Device, panel: &DevicePanel) -> Vec<TextItem> {
    if battery_only_cleaner(&device.model,panel.spec_type.as_deref()) {
        return cleaner_battery(panel).map(|property| {
            let mut battery=property.clone();
            battery.description="电量".into();battery.unit=Some("percentage".into());
            battery.access.retain(|value| value=="read");battery.value_range=Some(vec![0.,100.,1.]);
            TextItem { correction:None, unavailable:false, meter:None, item:Value::Null, gate:CardPlan { device:device.clone(),kind:"text",card_type:7,
                primary:battery.clone(),target:battery,operations:vec![],dependencies:vec![],unresolved_dependency:false,
                urn:panel.spec_type.clone().unwrap_or_default() } }
        }).into_iter().collect();
    }
    let Some(urn) = panel.spec_type.as_deref() else {
        return vec![];
    };
    if live_summary(device,Some(urn)) {
        if panel.did!=device.did || panel.route_did.is_some() || panel.unsupported_reason.is_some() || panel.model!=device.model
            || device.split_route.is_some() || device.control_service_id.is_some() { return vec![]; }
        let item = |p:&Property, label:&str, meter| {
            let mut primary=p.clone();
            primary.access.retain(|a| a=="read");
            primary.description=label.to_owned();
            TextItem { correction:None, unavailable:false, meter, item:Value::Null,
                gate:CardPlan { device:device.clone(),kind:"text",card_type:7,
                    primary:primary.clone(),target:primary,operations:vec![],dependencies:vec![],
                    unresolved_dependency:false,urn:urn.to_owned() } }
        };
        if device.model=="njcuk.enstor.ap01" {
            return panel.services.iter().flat_map(|s|&s.properties)
                .filter(|p|(p.siid,p.piid)==(4,16)&&p.name=="total-power")
                .filter_map(|p|Some(item(p,"总功率",Some(crate::energy::meter::display(panel,p)??)))).collect();
        }
        let count = crate::router::count_property(panel).map(|p| item(p, "连接设备数", None));
        let rates = [("download-speed", "下载"), ("upload-speed", "上传")]
            .into_iter()
            .filter_map(|(name, label)| {
                let p = crate::router::rate_property(panel, name)?;
                let unit = p.unit.as_deref()?.trim();
                matches!(unit, "B/s" | "KB/s" | "MB/s" | "KByte/s" | "Mbps" | "kbps")
                    .then(|| item(p, label, None))
            });
        return count.into_iter().chain(rates).collect();
    }
    let Some(entry) = urn_name(urn).and_then(|name| category_entry(config, name)) else {
        return vec![];
    };
    let all = nodes(panel);
    let Some(bound) = select_layout(entry, &all, urn) else {
        return vec![];
    };
    bound
        .into_iter()
        .filter_map(|bound| {
            let card_type = bound.item["cardType"].as_u64()? as u32;
            let primary = bound.nodes.first()?.property.clone()?;
            if ![7, 8, 17].contains(&card_type)
                && !(card_type == 3
                    && urn_name(urn) == Some("curtain")
                    && primary.name == "current-position")
            {
                return None;
            }
            if !primary.access.iter().any(|a| a == "read") || primary.unsupported_reason.is_some() {
                return None;
            }
            let ops = operations(&bound.item);
            let mut dependencies = vec![];
            let mut unresolved = false;
            for matcher in ops.iter().flat_map(|op| {
                ["enable_status", "disable_status"]
                    .into_iter()
                    .flat_map(move |key| op[key].as_array().into_iter().flatten())
            }) {
                if !matcher_applies(matcher, urn) {
                    continue;
                }
                let candidates = select_nodes(&all, matcher["key"].as_str().unwrap_or(""));
                let contextual: Vec<_> = candidates
                    .iter()
                    .filter(|n| n.siid == primary.siid)
                    .collect();
                let candidate = if contextual.len() == 1 {
                    Some(contextual[0])
                } else if candidates.len() == 1 {
                    candidates.first()
                } else {
                    None
                };
                if let Some(property) = candidate.and_then(|n| n.property.as_ref()) {
                    if property.access.iter().any(|a| a == "read") {
                        dependencies.push(Dependency {
                            matcher: matcher.clone(),
                            property: property.clone(),
                        });
                    } else {
                        unresolved = true;
                    }
                } else if !candidates.is_empty() {
                    unresolved = true;
                }
            }
            let meter = crate::energy::meter::display(panel, &primary);
            // The outlet title has its own live reading, outside projected relay captions.
            if urn_name(urn) == Some("outlet") && meter.flatten().is_some_and(|m| m.unit == "W") {
                return None;
            }
            if meter.is_some() && (device.split_route.is_some() || device.control_service_id.is_some()) {
                return None;
            }
            Some(TextItem {
                correction: crate::reading_units::correction(panel,&primary),
                unavailable: matches!(meter, Some(None)),
                meter: meter.flatten(),
                item: bound.item,
                gate: CardPlan {
                    device: device.clone(),
                    kind: "text",
                    card_type,
                    primary: primary.clone(),
                    target: primary,
                    operations: ops,
                    dependencies,
                    unresolved_dependency: unresolved,
                    urn: urn.into(),
                },
            })
        })
        .collect()
}
pub(super) async fn read(cloud: &Cloud, home:&str, plans: &[std::sync::Arc<DisplayPlan>]) -> Result<Readings> {
    let mut seen = HashSet::new();
    let mut params = vec![];
    let mut live_only = HashSet::new();
    let mut dispenser = HashMap::<String, Vec<Value>>::new();
    for plan in plans.iter().filter(|plan| plan.device.online) {
        if live_summary(&plan.device,plan.device.spec_type.as_deref()) || plan.items.iter().any(|item|live_summary(&plan.device,Some(&item.gate.urn)))
            || battery_only_cleaner(&plan.device.model,plan.device.spec_type.as_deref())
            || plan.items.iter().any(|item|battery_only_cleaner(&plan.device.model,Some(&item.gate.urn))) {
            live_only.extend(plan.items.iter().map(|item|key(&plan.device,&item.gate.primary)));
        }
        let mut queue = |address: (String, u32, u32)| {
            if !seen.insert(address.clone()) { return; }
            let param = json!({"did":address.0,"siid":address.1,"piid":address.2});
            if plan.device.model == crate::dispenser::MODEL {
                dispenser.entry(address.0).or_default().push(param);
            } else {
                params.push(param);
            }
        };
        if let Some(meter) = &plan.outlet_meter {
            let address = key(&plan.device, &meter.property);
            live_only.insert(address.clone());
            queue(address);
        }
        for property in &plan.switch_states { queue(key(&plan.device, property)); }
        if let Some(group) = &plan.group {
            for address in group.keys(&plan.device) { queue(address); }
        }
        for card in plan.shortcut.iter().chain(plan.items.iter().map(|item| &item.gate)) {
            queue(key(&plan.device, &card.primary));
            for dependency in &card.dependencies { queue(key(&plan.device, &dependency.property)); }
        }
    }
    let mut controls = Values::new();
    if !params.is_empty() {
        let compatible = plans.iter().flat_map(|plan| plan.shortcut.iter().chain(plan.items.iter().map(|item| &item.gate)))
            .flat_map(compatible_plan_reads).collect();
        let rows = cloud.read_observed_card_controls(home, params.clone(), compatible).await?;
        collect_rows(&mut controls, &seen, Ok(rows))?;
    }
    for (did, params) in dispenser {
        collect_rows(&mut controls, &seen, cloud.read_dispenser(&did, params).await)?;
    }
    let live = controls.keys().cloned().collect();
    let mut statuses = controls.clone();
    let missing = params.into_iter().filter(|param| {
        let address=(id(&param["did"]), param["siid"].as_u64().unwrap_or(0) as u32, param["piid"].as_u64().unwrap_or(0) as u32);
        !controls.contains_key(&address) && !live_only.contains(&address)
    }).collect::<Vec<_>>();
    if !missing.is_empty() {
        let requested = missing.iter().filter_map(|p| Some((
            id(&p["did"]), u32::try_from(p["siid"].as_u64()?).ok()?,
            u32::try_from(p["piid"].as_u64()?).ok()?,
        ))).collect();
        collect_rows(&mut statuses, &requested, cloud.read_cached(missing).await)?;
    }
    Ok(Readings { controls, statuses, live })
}
fn collect_rows(
    values: &mut Values,
    seen: &HashSet<(String, u32, u32)>,
    result: Result<Vec<Value>>,
) -> Result<()> {
    let rows = match result {
        Ok(rows) => rows,
        Err(e) if e.kind == "authExpired" || crate::cloud_backoff::limited(&e) => return Err(e),
        Err(_) => return Ok(()),
    };
    // Responses are untrusted. A second row, including an error, makes
    // that address ambiguous. Cache rows cannot overwrite live observations.
    let mut returned = HashSet::new();
    for row in rows {
        let (Some(siid), Some(piid)) = (
            row["siid"].as_u64().and_then(|v| u32::try_from(v).ok()),
            row["piid"].as_u64().and_then(|v| u32::try_from(v).ok()),
        ) else { continue };
        let k = (id(&row["did"]), siid, piid);
        if !seen.contains(&k) { continue; }
        if !returned.insert(k.clone()) {
            values.remove(&k);
        } else if row["code"] == 0 && !row["value"].is_null() {
            values.insert(k, row["value"].clone());
        }
    }
    Ok(())
}
pub(super) fn describe(plan: &DisplayPlan, readings: &Readings) -> Option<HomeCardStatus> {
    if !plan.device.online {
        return None;
    }
    let fields = describe_fields(plan, readings);
    let outlet_power = plan.outlet_meter.as_ref().map(|meter| {
        let address = key(&plan.device, &meter.property);
        readings.statuses.get(&address)
            .filter(|_| readings.live.contains(&address))
            .and_then(|value| meter_text(&meter.property, meter.conversion, value))
            .unwrap_or_else(|| "—".into())
    });
    if let Some(text) = switch_state_text(plan, readings) {
        return Some(HomeCardStatus {
            did: plan.device.did.clone(),
            outlet_power,
            text,
            revision: 0,
            read_started_at: 0,
            fields,
        });
    }
    let mut seen = HashSet::new();
    let text = plan
        .items
        .iter()
        .filter_map(|item| {
            let text = render_item(item, &plan.language, &readings.statuses)?;
            seen.insert(key(&plan.device, &item.gate.primary))
                .then_some(text)
        })
        .collect::<Vec<_>>()
        .join(" ");
    let text = if text.is_empty() && live_summary(&plan.device, plan.device.spec_type.as_deref()) {
        "在线".to_owned()
    } else { text };
    (!text.is_empty() || !fields.is_empty() || outlet_power.is_some()).then(|| HomeCardStatus {
        outlet_power,
        did: plan.device.did.clone(),
        text,
        revision: 0,
        read_started_at: 0,
        fields,
    })
}

pub(super) fn field_id(p: &Property) -> String {
    format!("{}:{}", p.siid, p.piid)
}
fn base_format(p: &Property, kind: &str, label: String) -> StatusFormat {
    StatusFormat {
        binding: format!("{}:{}:{}",p.name,p.format,p.unit.as_deref().unwrap_or("")),
        kind: kind.into(),
        label,
        options: vec![],
        unit: String::new(),
        precision: None,
        min: p.value_range.as_ref().and_then(|r| r.first()).copied(),
        max: p.value_range.as_ref().and_then(|r| r.get(1)).copied(),
        integral: p.format.starts_with("uint") || p.format.starts_with("int"),
        percentage: false,
        divisor: None,
        router_metric: None,
    }
}
fn format_for(item: &TextItem, language: &Value) -> StatusFormat {
    let p = &item.gate.primary;
    let mut f = base_format(
        p,
        if p.name == "current-position" && urn_name(&item.gate.urn) == Some("curtain") {
            "position"
        } else if item.gate.card_type == 8 && p.value_list.is_some() {
            "enum"
        } else if item.gate.card_type == 8 && p.format == "bool" {
            "boolean"
        } else {
            "number"
        },
        if item.gate.card_type == 3 {
            String::new()
        } else {
            label(item, language)
        },
    );
    if urn_name(&item.gate.urn) == Some("router") {
        f.router_metric = match p.name.as_str() {
            "connected-device-number" => Some("count"),
            "download-speed" => Some("download"),
            "upload-speed" => Some("upload"),
            _ => None,
        };
    }
    f.binding = format!("{}:{}:{}",item.gate.urn,f.binding,item.unavailable);
    if let Some(list) = &p.value_list {
        f.options = list
            .iter()
            .enumerate()
            .map(|(index, o)| StatusOption {
                value: o.value.clone(),
                text: translation(
                    language,
                    &format!(
                        "service:{:03}:property:{:03}:valuelist:{index:03}",
                        p.siid, p.piid
                    ),
                )
                .unwrap_or_else(|| o.description.clone()),
            })
            .collect();
    }
    f.unit = numeric_unit(item).into();
    f.percentage = wide_brightness(p).is_some();
    f.precision = item.item["prop"]["format"]
        .as_str()
        .and_then(|f| f.strip_prefix("%.")?.strip_suffix('f')?.parse().ok())
        .filter(|v| *v <= 4);
    if let Some(rule)=item.correction {
        f.unit=rule.symbol.clone();
        f.divisor=Some(1./rule.factor);
        f.precision=(rule.symbol=="%").then_some(0);
    }
    if let Some(meter) = item.meter {
        f.unit = meter.unit.into();
        f.min = Some(f.min.unwrap_or(0.).max(0.));
        f.precision = None;
        f.divisor = Some(meter.divisor);
    }
    f
}
fn status_gates(g: &CardPlan) -> Vec<StatusGate> {
    if g.dependencies.is_empty() && !g.unresolved_dependency {
        return vec![];
    }
    g.operations
        .iter()
        .map(|op| {
            let matches = |name: &str| {
                op[name].as_array().map(|list| {
                    list.iter()
                        .map(|matcher| {
                            let d = g.dependencies.iter().find(|d| d.matcher == *matcher);
                            let value = d.and_then(|d| {
                                let desired = &matcher["value"];
                                if desired.is_string() {
                                    enum_value(&d.property, desired.as_str().unwrap()).or_else(
                                        || match desired
                                            .as_str()
                                            .unwrap()
                                            .to_ascii_lowercase()
                                            .as_str()
                                        {
                                            "true" => Some(json!(true)),
                                            "false" => Some(json!(false)),
                                            v => v.parse::<f64>().ok().map(|n| json!(n)),
                                        },
                                    )
                                } else {
                                    Some(desired.clone())
                                }
                            });
                            StatusMatch {
                                field: d.map(|d| field_id(&d.property)).unwrap_or_default(),
                                value,
                            }
                        })
                        .collect()
                })
            };
            StatusGate {
                enable: matches("enable_status"),
                disable: matches("disable_status"),
                unknown: g.unresolved_dependency,
            }
        })
        .collect()
}
fn describe_fields(plan: &DisplayPlan, readings: &Readings) -> Vec<StatusField> {
    let mut fields = vec![];
    let mut seen = HashSet::new();
    for p in &plan.switch_states {
        let k = key(&plan.device, p);
        seen.insert(field_id(p));
        let value = readings.statuses.get(&k).and_then(truth).map(Value::Bool);
        fields.push(StatusField {
            id: field_id(p),
            text: match value.as_ref().and_then(Value::as_bool) {
                Some(true) => "开",
                Some(false) => "关",
                None => "未读取",
            }
            .into(),
            value,
            writable: p.access.iter().any(|a| a == "write"),
            visible: true,
            live: readings.live.contains(&k),
            format: base_format(p, "boolean", String::new()),
            gates: vec![],
        });
    }
    if !fields.is_empty() {
        return fields;
    }
    for item in &plan.items {
        let p = &item.gate.primary;
        let k = key(&plan.device, p);
        if seen.insert(field_id(p)) {
            fields.push(StatusField {
                id: field_id(p),
                value: readings.statuses.get(&k).filter(|v| !item.unavailable &&
                    (!(item.meter.is_some() || crate::reading_units::expected(p) || urn_name(&item.gate.urn) == Some("router"))
                        || numeric(item,v).is_some())).cloned(),
                text: render_item(item, &plan.language, &readings.statuses).unwrap_or_default(),
                writable: p.access.iter().any(|a| a == "write")
                    && !matches!(
                        p.name.as_str(),
                        "current-position" | "temperature" | "relative-humidity" | "left-time"
                    ),
                visible: true,
                live: readings.live.contains(&k),
                format: format_for(item, &plan.language),
                gates: status_gates(&item.gate),
            });
        }
    }
    for item in &plan.items {
        for d in &item.gate.dependencies {
            let p = &d.property;
            let k = key(&plan.device, p);
            if seen.insert(field_id(p)) {
                fields.push(StatusField {
                    id: field_id(p),
                    value: readings.statuses.get(&k).cloned(),
                    text: String::new(),
                    writable: p.access.iter().any(|a| a == "write"),
                    visible: false,
                    live: readings.live.contains(&k),
                    format: base_format(p, "raw", String::new()),
                    gates: vec![],
                });
            }
        }
    }
    fields
}
// Relay mode remains a control restriction in switch_mode. The homepage
// caption reports each actual on/off channel, never a wireless/flex mode count.
fn switch_state_text(plan: &DisplayPlan, readings: &Readings) -> Option<String> {
    let values: Vec<_> = plan
        .switch_states
        .iter()
        .map(|p| {
            readings
                .statuses
                .get(&key(&plan.device, p))
                .and_then(truth)
        })
        .collect();
    if values.is_empty() || values.iter().all(Option::is_none) {
        return None;
    }
    Some(
        values
            .into_iter()
            .map(|v| match v {
                Some(true) => "开",
                Some(false) => "关",
                None => "未读取",
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn translation(language: &Value, key: &str) -> Option<String> {
    let data = language.get("data").unwrap_or(language);
    ["zh_cn", "en"].into_iter().find_map(|locale| {
        data[locale][key]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
    })
}
fn label(item: &TextItem, language: &Value) -> String {
    if item.item["prop_name_ignore"] == true {
        return String::new();
    }
    let p = &item.gate.primary;
    translation(
        language,
        &format!("service:{:03}:property:{:03}", p.siid, p.piid),
    )
    .unwrap_or_else(|| p.description.clone())
}
fn render_item(item: &TextItem, language: &Value, values: &Values) -> Option<String> {
    let gate = &item.gate;
    if gate.unresolved_dependency
        || gate
            .operations
            .iter()
            .any(|op| operation_enabled(gate, op, values) != Some(true))
    {
        return None;
    }
    let p = &gate.primary;
    let observed = values.get(&key(&gate.device, p));
    if live_summary(&gate.device,Some(&gate.urn)) && observed.is_none_or(|v|numeric(item,v).is_none()) {
        return Some(format!("{} —",label(item,language)));
    }
    if item.unavailable || ((item.meter.is_some() || crate::reading_units::expected(p))
        && observed.is_none_or(|v| numeric(item,v).is_none())) {
        let name = label(item, language);
        return Some(if name.is_empty() { "—".into() } else { format!("{name} —") });
    }
    let value = observed?;
    let text = if p.name == "current-position" && urn_name(&gate.urn) == Some("curtain") {
        let value = value.as_f64()?;
        if !(0.0..=100.0).contains(&value) {
            return None;
        }
        if value <= 2.0 {
            "全关".into()
        } else if value >= 98.0 {
            "全开".into()
        } else {
            format!("打开{}%", value.round())
        }
    } else if gate.card_type == 8 {
        if let Some(list) = &p.value_list {
            let (index, entry) = list
                .iter()
                .enumerate()
                .find(|(_, entry)| entry.value == *value)?;
            translation(
                language,
                &format!(
                    "service:{:03}:property:{:03}:valuelist:{index:03}",
                    p.siid, p.piid
                ),
            )
            .unwrap_or_else(|| entry.description.clone())
        } else if p.format == "bool" {
            if truth(value)? {
                "开".into()
            } else {
                "关".into()
            }
        } else {
            numeric(item, value)?
        }
    } else {
        numeric(item, value)?
    };
    let label = label(item, language);
    Some(if label.is_empty() || gate.card_type == 3 {
        text
    } else {
        format!("{label} {text}")
    })
}
fn numeric_unit(item: &TextItem) -> &str {
    if matches!(item.gate.primary.name.as_str(),"download-speed"|"upload-speed") && urn_name(&item.gate.urn)==Some("router") {
        return item.gate.primary.unit.as_deref().unwrap_or_default();
    }
    let p = &item.gate.primary;
    let unit = crate::reading_units::symbol(p.unit.as_deref().unwrap_or_default());
    if unit.is_empty() && !crate::reading_units::expected(p) {
        return crate::reading_units::symbol(item.item["prop"]["prop_unit"].as_str().unwrap_or(""));
    }
    unit
}

fn wide_brightness(p: &Property) -> Option<(f64,f64)> {
    let [min,max,_] = p.value_range.as_deref()? else { return None };
    (p.name == "brightness" && crate::reading_units::symbol(p.unit.as_deref()?) == "%"
        && *max > 100. && max > min).then_some((*min,*max))
}

fn format_decimal(value: f64, decimals: usize) -> String {
    let clean_zero = |n: f64| if n == 0.0 { 0.0 } else { n };
    if value.fract() == 0.0 {
        return format!("{:.0}", clean_zero(value));
    }
    let factor = 10_f64.powi(decimals as i32);
    let rounded = clean_zero((value * factor).round() / factor);
    let mut text = format!("{rounded:.decimals$}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

fn decimal_places_for(unit: &str, p: &Property) -> usize {
    let by_unit = if matches!(unit, "kWh" | "A" | "mg/m³" | "mg/m3" | "MPa" | "pH") {
        2
    } else {
        1
    };
    let by_step = match p.value_range.as_deref() {
        Some([_, _, step]) if *step > 0.0 && *step < 0.01 => 3,
        Some([_, _, step]) if *step > 0.0 && *step < 0.1 => 2,
        _ => 1,
    };
    by_unit.max(by_step)
}

fn meter_text(p: &Property, meter: crate::energy::meter::Conversion, value: &Value) -> Option<String> {
    let raw = value.as_f64()?;
    if raw < 0.0 || !crate::spec::valid_scalar(&p.format, value)
        || p.value_range.as_ref().is_some_and(|r| r.len() >= 2 && (raw < r[0] || raw > r[1]))
    {
        return None;
    }
    let number = raw / meter.divisor;
    let decimals = decimal_places_for(meter.unit, p);
    number.is_finite().then(|| format!("{}{}", format_decimal(number, decimals), meter.unit))
}

fn numeric(item: &TextItem, value: &Value) -> Option<String> {
    if item.unavailable { return None; }
    let p = &item.gate.primary;
    if urn_name(&item.gate.urn)==Some("router") && p.name=="connected-device-number"
        && !value.as_u64().is_some_and(|v|v<=u64::from(u16::MAX)) {return None}
    let mut number = value.as_f64()?;
    if urn_name(&item.gate.urn)==Some("router") && number < 0. {return None}
    if !number.is_finite()
        || ((p.format.starts_with("uint") || p.format.starts_with("int")) && number.fract() != 0.0)
        || p.value_range
            .as_ref()
            .is_some_and(|r| r.len() >= 2 && (number < r[0] || number > r[1]))
    {
        return None;
    }

    if let Some(rule)=item.correction {
        let decimals = decimal_places_for(&rule.symbol, p);
        return rule.convert(p,value).map(|n|format!("{}{}",format_decimal(n, decimals),rule.symbol));
    }
    if let Some(meter) = item.meter {
        return meter_text(p, meter, value);
    }
    // MR01HL publishes a string but returns the connected count as a JSON integer.
    let legacy_count = item.gate.device.model == "isa.router.mr01hl"
        && p.name == "connected-device-number" && (p.siid,p.piid)==(2,3) && p.format=="string"
        && value.as_u64().is_some_and(|count| count<=u16::MAX as u64);
    if !legacy_count && !crate::reading_units::valid(p,value) { return None; }
    let unit = numeric_unit(item);
    if let Some((min, max)) = wide_brightness(p) {
        let floor = if min > 0.0 { 1.0 } else { 0.0 };
        number = (floor + (number - min) / (max - min) * (100.0 - floor)).round().clamp(floor, 100.0);
    }
    let precision = item.item["prop"]["format"]
        .as_str()
        .and_then(|f| {
            f.strip_prefix("%.")?
                .strip_suffix('f')?
                .parse::<usize>()
                .ok()
        })
        .filter(|&p| p <= 4);
    let value = match precision {
        Some(precision) => format!("{number:.precision$}"),
        None => format_decimal(number, decimal_places_for(unit, p)),
    };
    Some(format!("{value}{unit}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> ConfigBundle {
        ConfigBundle {
            fetched_at: epoch_secs(),
            miot: serde_json::from_str(include_str!("fixtures/home_status_config.json")).unwrap(),
            profiles: json!([]),
        }
    }
    fn plan(panel: DevicePanel, language: Value) -> DisplayPlan {
        let device:Device=serde_json::from_value(json!({"did":panel.did,"model":panel.model,"specType":panel.spec_type,"name":"fixture","online":true,"roomId":"r","roomName":"r"})).unwrap();
        DisplayPlan {
            group: None,
            switch_states: panel
                .services
                .iter()
                .filter(|s| s.name == "switch")
                .flat_map(|s| &s.properties)
                .filter(|p| {
                    p.name == "on" && p.format == "bool" && p.access.iter().any(|a| a == "read")
                })
                .cloned()
                .collect(),
            items: compile_items(&config(), &device, &panel),
            outlet_meter: outlet_meter(&device, &panel),
            shortcut: compile_panel(&config(), &device, &panel).unwrap(),
            device,
            language,
        }
    }
    fn simple(category: &str, properties: Value) -> DevicePanel {
        let device:Device=serde_json::from_value(json!({"did":"fixture","model":"fixture.model","specType":format!("urn:miot-spec-v2:device:{category}:00000000:fixture:1"),"name":"fixture","online":true,"roomId":"r","roomName":"r"})).unwrap();
        crate::spec::parse_panel(&device,&json!({"type":device.spec_type,"services":[{"iid":2,"type":format!("urn:miot-spec-v2:service:{category}:00000000:fixture:1"),"description":category,"properties":properties}]})).unwrap()
    }
    #[test]
    fn metering_formats_a_caption_without_scaling_its_transport_value() {
        let fixtures: Value = serde_json::from_str(include_str!("fixtures/outlet-power-models.json")).unwrap();
        let instance = &fixtures.as_array().unwrap().iter().find(|r| r["model"] == "chuangmi.plug.212a01").unwrap()["instance"];
        let mut panel = published(&instance.to_string(), "chuangmi.plug.212a01");
        let device: Device = serde_json::from_value(json!({"did":panel.did,"model":panel.model,"name":"fixture",
            "specType":panel.spec_type,"online":true,"roomId":"","roomName":""})).unwrap();
        let primary = panel.services.iter().find(|s|s.siid==5).unwrap().properties.iter().find(|p|p.piid==6).unwrap().clone();
        let meter = crate::energy::meter::display(&panel,&primary).unwrap().unwrap();
        let item = TextItem { correction:None, unavailable:false, item:Value::Null, meter:Some(meter), gate:CardPlan {
            device, kind:"text",card_type:7,primary:primary.clone(),target:primary.clone(),operations:vec![],
            dependencies:vec![],unresolved_dependency:false,urn:panel.spec_type.clone().unwrap() } };
        assert_eq!(numeric(&item,&json!(1600)).as_deref(), Some("16W"));
        assert_eq!(numeric(&item,&json!(0)).as_deref(), Some("0W"));
        assert_eq!(numeric(&item,&json!(-1)), None);
        assert_eq!(numeric(&item,&json!(99999999)), None);
        assert_eq!(format_for(&item,&Value::Null).divisor, Some(100.));
        panel.services.iter_mut().find(|s|s.siid==5).unwrap().properties.push(primary.clone());
        assert!(crate::energy::meter::display(&panel,&primary).unwrap().is_none());
    }

    #[test]
    fn outlet_caption_keeps_switches_and_only_live_unambiguous_watts() {
        let fixtures: Value = serde_json::from_str(include_str!("fixtures/outlet-power-models.json")).unwrap();
        let mut verified = 0;
        for row in fixtures.as_array().unwrap() {
            let model = row["model"].as_str().unwrap();
            let panel = published(&row["instance"].to_string(), model);
            let display = plan(panel.clone(), Value::Null);
            let Some(item) = &display.outlet_meter else { continue };
            verified += 1;
            assert!(!item.property.access.iter().any(|a| a == "write"));
            assert!(!display.items.iter().any(|i| i.meter.is_some_and(|m| m.unit == "W")));
            let mut split = display.device.clone();
            split.control_service_id = Some(2);
            assert!(outlet_meter(&split, &panel).is_none());
            if model != "chuangmi.plug.212a01" { continue; }
            let mut values = readings(&display, &[(2,1,json!(true)), (5,6,json!(1600))]);
            let caption = describe(&display, &values).unwrap();
            assert_eq!(caption.text, "开");
            assert_eq!(caption.outlet_power.as_deref(), Some("16W"));
            assert!(!caption.fields.iter().any(|f| f.id == "5:6"));
            values.live.remove(&key(&display.device,&item.property));
            assert_eq!(describe(&display,&values).unwrap().outlet_power.as_deref(), Some("—"));
            for (raw, expected) in [(0, "0W"), (-1, "—"), (99999999, "—")] {
                let values = readings(&display, &[(2,1,json!(false)), (5,6,json!(raw))]);
                let result = describe(&display, &values).unwrap();
                assert_eq!(result.text, "关");
                assert_eq!(result.outlet_power.as_deref(), Some(expected));
            }
            let mut duplicate = panel.clone();
            let service = duplicate.services.iter_mut().find(|s|s.siid == 5).unwrap();
            service.properties.push(item.property.clone());
            assert!(outlet_meter(&display.device, &duplicate).is_none());
        }
        assert!(verified >= 79);
        println!("verified outlet wire bindings: {verified}");
    }

    #[test]
    fn grouped_switch_caption_reports_relays_not_wireless_modes() {
        let p = simple(
            "switch",
            json!([
                {"iid":1,"type":"urn:miot-spec-v2:property:on:00000000:fixture:1","description":"On","format":"bool","access":["read"]},
                {"iid":8,"type":"urn:miot-spec-v2:property:mode:00000000:fixture:1","description":"Mode","format":"uint8","access":["read"],"value-list":[{"value":1,"description":"Wireless"}]}
            ]),
        );
        let mut plan = plan(p, Value::Null);
        plan.shortcut = None;
        let mut second = plan.switch_states[0].clone();
        second.siid = 9;
        plan.switch_states.push(second);
        let mut third = plan.switch_states[0].clone();
        third.siid = 10;
        plan.switch_states.push(third);
        let result = describe(
            &plan,
            &readings(
                &plan,
                &[
                    (2, 1, json!(true)),
                    (9, 1, json!(false)),
                    (10, 1, json!(false)),
                    (2, 8, json!(1)),
                ],
            ),
        );
        assert_eq!(result.unwrap().text, "开 关 关");
        assert_eq!(
            switch_state_text(&plan, &readings(&plan, &[(2, 1, json!(false))])),
            Some("关 未读取 未读取".into())
        );
        assert_eq!(switch_state_text(&plan, &readings(&plan, &[])), None);
    }
    fn property(iid: u32, name: &str, format: &str, unit: &str, range: Value) -> Value {
        json!({"iid":iid,"type":format!("urn:miot-spec-v2:property:{name}:00000000:fixture:1"),"description":name,"format":format,"access":["read","notify","write"],"unit":unit,"value-range":range})
    }
    #[test]
    fn structured_switch_fields_preserve_channel_order_and_live_provenance() {
        let mut plan = plan(
            simple(
                "switch",
                json!([property(1, "on", "bool", "none", Value::Null)]),
            ),
            Value::Null,
        );
        let mut second = plan.switch_states[0].clone();
        second.siid = 9;
        second.access = vec!["read".into()];
        plan.switch_states.push(second);
        let mut display = readings(&plan, &[(2, 1, json!(false)), (9, 1, json!(true))]);
        display
            .live
            .remove(&(plan.device.control_did().into(), 9, 1));
        let status = describe(&plan, &display).unwrap();
        assert_eq!(status.text, "关 开");
        assert_eq!(
            status
                .fields
                .iter()
                .map(|f| f.id.as_str())
                .collect::<Vec<_>>(),
            vec!["2:1", "9:1"]
        );
        assert!(status.fields[0].writable && status.fields[0].live);
        assert!(!status.fields[1].writable && !status.fields[1].live);
        assert_eq!(status.fields[1].value, Some(json!(true)));
    }
    #[test]
    fn structured_light_retains_hidden_power_gate_and_numeric_format_while_off() {
        let plan = plan(
            simple(
                "light",
                json!([
                    property(1, "on", "bool", "none", Value::Null),
                    property(2, "brightness", "uint8", "percentage", json!([1, 254, 1]))
                ]),
            ),
            Value::Null,
        );
        let status = describe(
            &plan,
            &readings(&plan, &[(2, 1, json!(false)), (2, 2, json!(128))]),
        )
        .unwrap();
        assert!(status.text.is_empty());
        let brightness = status.fields.iter().find(|f| f.id == "2:2").unwrap();
        assert!(brightness.visible && brightness.writable && brightness.format.percentage);
        assert_eq!(
            (brightness.format.min, brightness.format.max),
            (Some(1.0), Some(254.0))
        );
        assert_eq!(brightness.format.unit, "%");
        assert!(brightness
            .gates
            .iter()
            .any(|g| g.disable.as_ref().is_some_and(|items| items
                .iter()
                .any(|m| m.field == "2:1" && m.value == Some(json!(false))))));
        let power = status.fields.iter().find(|f| f.id == "2:1").unwrap();
        assert!(!power.visible && power.writable && power.live);
    }
    #[test]
    fn structured_sensor_fields_remain_measured_even_if_spec_mistakenly_lists_write() {
        let plan = plan(
            simple(
                "temperature-humidity-sensor",
                json!([
                    property(1, "temperature", "float", "celsius", json!([-40, 125, 0.1])),
                    property(
                        2,
                        "relative-humidity",
                        "uint8",
                        "percentage",
                        json!([0, 100, 1])
                    )
                ]),
            ),
            Value::Null,
        );
        let status = describe(
            &plan,
            &readings(&plan, &[(2, 1, json!(26.8)), (2, 2, json!(67))]),
        )
        .unwrap();
        assert_eq!(status.text, "26.8℃ 67%");
        assert!(status.fields.iter().all(|f| !f.writable && f.live));
        assert_eq!(status.fields[0].format.unit, "℃");
        assert_eq!(status.fields[0].format.precision, Some(1));
    }
    fn readings(plan: &DisplayPlan, values: &[(u32, u32, Value)]) -> Readings {
        Readings {
            live: values
                .iter()
                .map(|(s, p, _)| (plan.device.control_did().into(), *s, *p))
                .collect(),
            controls: Values::new(),
            statuses: values
                .iter()
                .map(|(s, p, v)| ((plan.device.control_did().into(), *s, *p), v.clone()))
                .collect(),
        }
    }
    #[test]
    fn dispenser_uses_configured_ambient_sensor_and_official_translation() {
        let plan = plan(
            serde_json::from_str(include_str!("fixtures/dispenser-panel.json")).unwrap(),
            json!({"zh_cn":{"service:002:property:003":"常温温度"}}),
        );
        assert_eq!(plan.items.len(), 1);
        assert!(plan.shortcut.is_none());
        assert_eq!(
            describe(
                &plan,
                &readings(&plan, &[(2, 3, json!(25)), (6, 3, json!(95))])
            )
            .unwrap()
            .text,
            "常温温度 25.0℃"
        );
        assert_eq!(describe(&plan, &readings(&plan, &[(6,3,json!(95))])).unwrap().text,"常温温度 —");
    }
    #[test]
    fn station_summary_has_only_the_confirmed_total_and_never_scales_a_port() {
        let mut panel:DevicePanel=serde_json::from_value(json!({
            "model":"njcuk.enstor.ap01","did":"fixture","specType":"urn:miot-spec-v2:device:electric-power:0000A0BA:njcuk-ap01:3",
            "services":[{"siid":4,"name":"charger","description":"","actions":[],"properties":[
                {"siid":4,"piid":16,"name":"total-power","description":"","access":["read","notify"],"format":"uint8","unit":"watt"},
                {"siid":4,"piid":4,"name":"port-info","description":"","access":["read"],"format":"uint32"}]}]
        })).unwrap();
        let display=plan(panel.clone(),Value::Null);
        assert!(display.shortcut.is_none());
        assert_eq!(display.items.len(),1);
        for (v,expected) in [(json!(0),"总功率 0W"),(json!(85),"总功率 85W"),(json!(256),"总功率 —")] {
            assert_eq!(describe(&display,&readings(&display,&[(4,16,v)])).unwrap().text,expected);
        }
        panel.services[0].properties[0].unit=Some("milliwatt".into());
        assert!(plan(panel,Value::Null).items.is_empty());
    }
    #[test]
    fn router_compiles_count_and_both_verified_rates_in_order() {
        let build = |unit| plan(simple("router", json!([
            property(1,"download-speed","uint32",unit,json!([0,65535,1])),
            property(2,"upload-speed","uint32","KByte/s",json!([0,65535,1])),
            property(3,"connected-device-number","uint16","none",json!([0,256,1]))
        ])), Value::Null);
        let router = build("KByte/s");
        let status = describe(&router, &readings(&router, &[
            (2,3,json!(0)), (2,1,json!(250)), (2,2,json!(65536))
        ])).unwrap();
        let fields = status.fields;
        assert_eq!(fields.iter().map(|p|p.format.router_metric).collect::<Vec<_>>(),
            [Some("count"), Some("download"), Some("upload")]);
        assert_eq!(fields[0].value, Some(json!(0)));
        assert_eq!(fields[1].value, Some(json!(250)));
        assert_eq!(fields[1].format.unit, "KByte/s");
        assert!(fields[2].value.is_none());
        assert_eq!(build("none").items.len(), 2);
    }
    #[test]
    fn router_zero_is_valid_and_bad_or_missing_values_use_dash() {
        let panel = simple(
            "router",
            json!([property(
                3,
                "connected-device-number",
                "uint32",
                "none",
                json!([0, 256, 1])
            )]),
        );
        let mut plan = plan(
            panel,
            json!({"zh_cn":{"service:002:property:003":"连接设备数"}}),
        );
        for (value, text) in [(0, "连接设备数 0"), (35, "连接设备数 35")] {
            assert_eq!(
                describe(&plan, &readings(&plan, &[(2, 3, json!(value))]))
                    .unwrap()
                    .text,
                text
            );
        }
        for value in [
            Value::Null,
            json!(-1),
            json!(999),
            json!("35"),
            json!(false),
        ] {
            assert!(describe(&plan, &readings(&plan, &[(2, 3, value)]))
                .is_some_and(|s| s.text=="连接设备数 —"));
        }
        assert!(describe(&plan, &readings(&plan, &[])).is_some_and(|s| s.text=="连接设备数 —"));
        plan.device.online = false;
        assert!(describe(&plan, &readings(&plan, &[(2, 3, json!(35))]))
            .is_none_or(|s| s.text.is_empty()));
    }
    #[test]
    fn fridge_uses_enum_index_translation_and_rejects_unknown_enum_values() {
        let panel: DevicePanel =
            serde_json::from_str(include_str!("fixtures/fridge-panel.json")).unwrap();
        let property = &panel
            .services
            .iter()
            .find(|s| s.name == "fridge")
            .unwrap()
            .properties
            .iter()
            .find(|p| p.name == "mode")
            .unwrap();
        let index = property
            .value_list
            .as_ref()
            .unwrap()
            .iter()
            .position(|v| v.value == json!(1))
            .unwrap();
        let (siid, piid) = (property.siid, property.piid);
        let mut labels = serde_json::Map::new();
        labels.insert(
            format!("service:{siid:03}:property:{piid:03}:valuelist:{index:03}"),
            json!("智能"),
        );
        let plan = plan(panel, json!({"zh_cn":labels}));
        assert_eq!(
            describe(&plan, &readings(&plan, &[(siid, piid, json!(1))]))
                .unwrap()
                .text,
            "智能"
        );
        assert!(
            describe(&plan, &readings(&plan, &[(siid, piid, json!(254))]))
                .is_none_or(|s| s.text.is_empty())
        );
    }
    #[test]
    fn true_percentage_brightness_and_raw_sensor_scales_remain_distinct() {
        for (min,max,value,expected) in [(0,100,0,"0%"),(50,100,50,"50%"),(1,254,128,"51%")] {
            let p=simple("light",json!([
                {"iid":1,"type":"urn:miot-spec-v2:property:on:00000000:fixture:1","description":"On","format":"bool","access":["read","write"]},
                property(2,"brightness","uint8","percentage",json!([min,max,1]))
            ]));
            let view=plan(p,Value::Null);
            let item=view.items.iter().find(|i| i.gate.primary.name=="brightness").unwrap();
            assert_eq!(numeric(item,&json!(value)).as_deref(),Some(expected));
            assert_eq!(format_for(item,&Value::Null).percentage,max>100);
        }
    }

    #[test]
    fn sensor_formats_multiple_readings_and_marks_missing_fields() {
        let panel = simple(
            "temperature-humidity-sensor",
            json!([
                property(1, "temperature", "float", "celsius", json!([-40, 125, 0.1])),
                property(
                    2,
                    "relative-humidity",
                    "uint8",
                    "percentage",
                    json!([0, 100, 1])
                )
            ]),
        );
        let plan = plan(panel, Value::Null);
        assert_eq!(
            describe(
                &plan,
                &readings(&plan, &[(2, 1, json!(26.8)), (2, 2, json!(67))])
            )
            .unwrap()
            .text,
            "26.8℃ 67%"
        );
        assert_eq!(
            describe(&plan, &readings(&plan, &[(2, 2, json!(67))]))
                .unwrap()
                .text,
            "— 67%"
        );
    }
    #[test]
    fn off_or_unknown_gate_hides_brightness_and_cached_values_never_enable_shortcuts() {
        let panel = simple(
            "light",
            json!([
                property(1, "on", "bool", "none", Value::Null),
                property(2, "brightness", "uint8", "percentage", json!([1, 254, 1]))
            ]),
        );
        let plan = plan(panel, Value::Null);
        assert!(describe(&plan, &readings(&plan, &[(2, 2, json!(254))]))
            .is_none_or(|s| s.text.is_empty()));
        assert!(describe(
            &plan,
            &readings(&plan, &[(2, 1, json!(false)), (2, 2, json!(254))])
        )
        .is_none_or(|s| s.text.is_empty()));
        let display = readings(&plan, &[(2, 1, json!(true)), (2, 2, json!(254))]);
        assert_eq!(describe(&plan, &display).unwrap().text, "100%");
        let shortcut = super::super::describe(plan.shortcut.as_ref().unwrap(), &display.controls);
        assert_eq!(shortcut.selected, None);
        assert!(!shortcut.enabled);
    }
    #[test]
    fn failed_and_unrequested_rows_never_become_display_values() {
        let mut values = Values::new();
        let seen = HashSet::from([("fixture".into(), 2, 3)]);
        collect_rows(
            &mut values,
            &seen,
            Ok(vec![
                json!({"did":"fixture","siid":2,"piid":3,"code":-1,"value":35}),
                json!({"did":"other","siid":2,"piid":3,"code":0,"value":88}),
            ]),
        )
        .unwrap();
        assert!(values.is_empty());
        collect_rows(&mut values,&seen,Ok(vec![
            json!({"did":"fixture","siid":2,"piid":3,"code":0,"value":0}),
            json!({"did":"fixture","siid":2,"piid":3,"code":0,"value":18}),
        ])).unwrap();
        assert!(values.is_empty());
        assert!(collect_rows(&mut values, &seen, Err(AppError::auth())).is_err());
    }

    fn published(raw: &str, model: &str) -> DevicePanel {
        let raw: Value = serde_json::from_str(raw).unwrap();
        let device: Device = serde_json::from_value(json!({
            "did":"published-summary-fixture","model":model,"name":model,
            "specType":raw["type"],"online":true,"roomId":"","roomName":""
        }))
        .unwrap();
        crate::spec::parse_panel(&device, &raw).unwrap()
    }

    #[test]
    fn published_high_iid_thermometer_uses_real_temperature_and_humidity_bindings() {
        let panel = published(
            include_str!(
                "fixtures/compatibility/temperature-humidity-sensor--xiaomi.sensor_ht.minigl.json"
            ),
            "xiaomi.sensor_ht.minigl",
        );
        let plan = plan(panel, Value::Null);
        let bindings: Vec<_> = plan
            .items
            .iter()
            .map(|item| (item.gate.primary.siid, item.gate.primary.piid))
            .collect();
        assert_eq!(bindings, vec![(2, 1001), (2, 1002)]);
        let status = describe(
            &plan,
            &readings(&plan, &[(2, 1001, json!(0.0)), (2, 1002, json!(0))]),
        )
        .unwrap();
        assert_eq!(status.text, "0.0℃ 0%");
        assert_eq!(describe(&plan,&readings(&plan,&[(2,1,json!(28.0)),(2,2,json!(68))]))
            .unwrap().text,"— —");
    }

    #[test]
    fn published_cross_brand_router_and_dispenser_use_configured_standard_summaries() {
        let router = plan(
            published(
                include_str!("fixtures/compatibility/router--isa.router.mr01hl.json"),
                "isa.router.mr01hl",
            ),
            json!({"zh_cn":{"service:002:property:003":"连接设备数"}}),
        );
        assert_eq!(router.items.len(), 3);
        let status = describe(&router, &readings(&router, &[(2, 3, json!(0))])).unwrap();
        assert_eq!(status.fields[0].text, "连接设备数 0");
        assert_eq!(status.fields[1].format.unit, "B/s");
        assert_eq!(status.fields[2].format.unit, "B/s");
        let dispenser = plan(
            published(
                include_str!("fixtures/compatibility/water-dispenser--yunmi.plmachine.mg2.json"),
                "yunmi.plmachine.mg2",
            ),
            json!({"zh_cn":{"service:002:property:005":"常温温度"}}),
        );
        assert_eq!(dispenser.items.len(), 1);
        assert_eq!(dispenser.items[0].gate.primary.piid, 5);
        assert_eq!(
            describe(
                &dispenser,
                &readings(&dispenser, &[(2, 5, json!(27)), (2, 6, json!(90))])
            )
            .unwrap()
            .text,
            "常温温度 27.0℃"
        );
    }

    #[test]
    fn handheld_cleaner_uses_only_its_readable_battery_and_preserves_zero_percent() {
        let summary = plan(published(include_str!("fixtures/catalog/vacuum-cleaner--whykid.cleaner.wk002.json"), "whykid.cleaner.wk002"), Value::Null);
        assert!(summary.shortcut.is_none());
        assert_eq!(summary.items.len(), 1);
        assert_eq!((summary.items[0].gate.primary.siid, summary.items[0].gate.primary.piid), (3, 1003));
        let status = describe(&summary, &readings(&summary, &[(3, 1003, json!(0))])).unwrap();
        assert_eq!(status.text, "电量 0%");
        assert!(plan(published(include_str!("fixtures/catalog/vacuum-cleaner--haikuo.cleaner.m7.json"), "haikuo.cleaner.m7"), Value::Null).items.is_empty());
    }

    #[test]
    fn format_decimal_limits_fractional_digits_and_preserves_fine_units() {
        assert_eq!(format_decimal(16.0, 1), "16");
        assert_eq!(format_decimal(-0.0, 1), "0");
        assert_eq!(format_decimal(-0.04, 1), "0");
        assert_eq!(format_decimal(0.30000000000000004, 1), "0.3");
        assert_eq!(format_decimal(1.057, 1), "1.1");
        assert_eq!(format_decimal(12.04, 1), "12");
        assert_eq!(format_decimal(23.56, 1), "23.6");
        assert_eq!(format_decimal(0.04, 2), "0.04");
        assert_eq!(format_decimal(0.08, 2), "0.08");
        assert_eq!(format_decimal(1.20, 2), "1.2");
        assert_eq!(format_decimal(0.005, 3), "0.005");
        let base_prop: Property = serde_json::from_value(json!({
            "siid": 2, "piid": 1, "name": "x", "description": "x", "format": "float", "access": ["read"]
        })).unwrap();
        assert_eq!(decimal_places_for("kWh", &base_prop), 2);
        assert_eq!(decimal_places_for("A", &base_prop), 2);
        assert_eq!(decimal_places_for("mg/m³", &base_prop), 2);
        assert_eq!(decimal_places_for("℃", &base_prop), 1);
        let mut fine_prop = base_prop.clone();
        fine_prop.value_range = Some(vec![0.0, 5.0, 0.01]);
        assert_eq!(decimal_places_for("m", &fine_prop), 2);
        fine_prop.value_range = Some(vec![0.0, 1.0, 0.001]);
        assert_eq!(decimal_places_for("mg/m³", &fine_prop), 3);
        assert_eq!(decimal_places_for("m", &fine_prop), 3);
    }

    #[test]
    fn every_published_model_summary_retains_real_readable_iids_without_model_gating() {
        let report: Value = serde_json::from_str(include_str!(
            "fixtures/regression/device-capabilities-matrix.json"
        ))
        .unwrap();
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fixtures/compatibility");
        let mut examined = 0;
        for row in report["records"].as_array().unwrap() {
            let raw = std::fs::read_to_string(root.join(row["file"].as_str().unwrap())).unwrap();
            let panel = published(&raw, row["model"].as_str().unwrap());
            let summary = plan(panel.clone(), Value::Null);
            for item in summary.items {
                let actual = panel
                    .services
                    .iter()
                    .flat_map(|service| &service.properties)
                    .filter(|property| {
                        property.siid == item.gate.primary.siid
                            && property.piid == item.gate.primary.piid
                    })
                    .collect::<Vec<_>>();
                assert_eq!(actual.len(), 1, "{} ambiguous summary", panel.model);
                assert_eq!(
                    actual[0].name, item.gate.primary.name,
                    "{} semantic mismatch",
                    panel.model
                );
                assert!(actual[0].access.iter().any(|access| access == "read"));
            }
            examined += 1;
        }
        assert_eq!(examined, 74);
    }
}
