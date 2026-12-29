//! Passive household consumables. Only an authenticated inventory and a locally
//! verified spec can produce property keys. Cloud labels never become requests.
use super::usage::{eligible, halt};
use crate::{
    cloud::Cloud,
    error::{AppError, Result},
    models::{epoch_secs, Device, DevicePanel, Home, Property, SHARED_DEVICES_HOME_ID},
    spec::{self, SpecRepository},
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    time::Duration,
};
use tokio::time::{timeout_at, Instant};

mod bindings;
use bindings::{compile, Kind, Slot, Unit};

pub const PATH: &str = "/v2/home/standard_consumable_items";

pub(crate) fn require_main(label: &str) -> Result<()> {
    if label == "main" {
        Ok(())
    } else {
        Err(AppError::stale())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    home_id: String,
    generation: u64,
    items: Vec<Item>,
    incomplete: bool,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum Status {
    Enough,
    Low,
    Empty,
}

#[derive(Clone, Copy, Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Source {
    Reported,
    Previous,
}

#[derive(Clone, Copy, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
struct Reading {
    value: Option<f64>,
    unit: Unit,
    status: Option<Status>,
    source: Source,
    updated_at: Option<u64>,
}

#[derive(Serialize)]
struct Item {
    did: String,
    kind: Kind,
    label: String,
    reading: Option<Reading>,
}

fn timestamp(v: &Value) -> Option<u64> {
    let raw = v.as_u64()?;
    let seconds = if raw >= 946_684_800_000 {
        raw / 1000
    } else {
        raw
    };
    Some(seconds).filter(|t| (946_684_800..=epoch_secs() + 300).contains(t))
}

fn pct(v: &Value) -> Option<f64> {
    let n = if let Some(s) = v.as_str() {
        if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse::<u8>().ok()? as f64
    } else {
        v.as_u64()? as f64
    };
    (n <= 100.).then_some(n)
}

// No free-form names, ignore/reset keys, links, room ids or model strings
// from this endpoint pass through to the UI. State 2 means unknown.
fn cloud_kind(s: &str) -> Option<Kind> {
    use Kind::*;
    Some(match s.trim() {
        "滤芯" | "滤网" | "过滤网" | "Filter" | "filter" => Filter,
        "物理滤芯" | "物理过滤滤芯" => PhysicalFilter,
        "生化滤芯" | "生化过滤滤芯" => BiochemicalFilter,
        "复合滤芯" | "PPC复合滤芯" => Composite,
        "RO滤芯" | "RO反渗透滤芯" => Ro,
        "HEPA滤芯" | "HEPA滤网" | "海帕" => Hepa,
        "主刷" | "主刷寿命" | "Main Brush" => MainBrush,
        "边刷" | "边刷寿命" | "Side Brush" => SideBrush,
        "滚刷" | "滚筒" => Roller,
        "拖布" | "抹布" | "Mop" => Mop,
        "尘袋" | "集尘袋" | "除尘袋" => DustBag,
        "清洁液" | "清洁剂" => Detergent,
        "过滤棉" => CottonFilter,
        "除醛滤芯" | "除醛滤网" | "除醛除异味健康滤网" | "除醛健康滤网" => HchoFilter,
        "驱蚊滤网" | "驱蚊滤芯" => MosquitoFilter,
        "新风滤芯" => FreshAirFilter,
        "IFD滤芯" | "ifd滤芯" | "ifd静电滤芯" | "MIFD滤芯" | "MIFD健康滤网" => IfdFilter,
        "除菌模块" => Sterilizer,
        "银离子模块" => SilverIon,
        "刷头" => BrushHead,
        "刮条" => Scraper,
        "洗涤剂" => LaundryDetergent,
        "柔顺剂" => Softener,
        "漂洗剂" => Rinse,
        "洗碗液" => DishLiquid,
        "初效滤网" => PreFilter,
        "静电除尘滤网" => StaticFilter,
        "除臭氧滤网" => OzoneFilter,
        "PAC 滤芯" => PacFilter,
        "CTO 滤芯" => CtoFilter,
        "过滤海绵" => Sponge,
        "尘盒滤网" => DustFilter,
        "软化盐" | "软水盐" | "洗碗盐" | "软水剂" => DishSalt,
        "专用剂" => SpecialDetergent,
        "泡沫液" => Foam,
        "垃圾袋" => GarbageBag,
        "猫砂" => CatLitter,
        "除臭剂" => Deodorant,
        "香液" | "香氛" | "香氛液" | "香薰液" | "香囊" => Fragrance,
        "防蚊片" | "驱蚊片" | "驱蚊耗材" => Repellent,
        "蚊香液" | "驱蚊液" => RepellentLiquid,
        "干燥剂" => Desiccant,
        "墨盒" | "碳粉" | "硒鼓" => Cartridge,

        "电池" | "干电池" | "纽扣电池" | "一次性电池" | "Battery" => Battery,
        _ => return None,
    })
}

#[derive(Default)]
struct Household {
    ignored: HashSet<String>,
    details: HashMap<String, Vec<(Kind, Option<Reading>)>>,
}
impl Household {
    fn parse(data: &Value, members: &HashMap<&str, &Device>) -> Option<Self> {
        let mut out = Self::default();
        let mut seen = HashSet::new();
        for group in data["items"].as_array()? {
            for row in group["consumes_data"].as_array()? {
                let Some(&d) = members.get(crate::models::id(&row["did"]).as_str()) else {
                    continue;
                };
                if row["model"].as_str() != Some(&d.model) {
                    continue;
                }
                if row["is_ignore"] == true || row["is_ignore"] == 1 {
                    out.ignored.insert(d.did.clone());
                    continue;
                }
                if !matches!(row.get("is_ignore"), None | Some(Value::Bool(false)))
                    && row["is_ignore"] != 0
                {
                    continue;
                }
                for detail in row["details"].as_array().into_iter().flatten() {
                    let Some(id) = detail["id"].as_u64().filter(|n| *n > 0) else {
                        continue;
                    };
                    let Some(mut kind) = ["description", "type_name", "consumable_type"]
                        .into_iter()
                        .filter_map(|k| detail[k].as_str())
                        .find_map(cloud_kind)
                    else {
                        continue;
                    };
                    if kind == Kind::Detergent && super::usage::category(d) == Some("washer") {
                        kind = Kind::LaundryDetergent;
                    }
                    if !seen.insert((d.did.as_str(), id)) {
                        continue;
                    }
                    let status = match detail["state"].as_u64() {
                        Some(1) => Some(Status::Enough),
                        Some(3) => Some(Status::Low),
                        Some(4) => Some(Status::Empty),
                        _ => None,
                    };
                    let value = pct(&detail["value"]);
                    let reading = (status.is_some() || value.is_some()).then(|| Reading {
                        status,
                        value,
                        unit: Unit::Percent,
                        source: Source::Reported,
                        updated_at: timestamp(&detail["update_time"]),
                    });
                    out.details
                        .entry(d.did.clone())
                        .or_default()
                        .push((kind, reading));
                }
            }
        }
        Some(out)
    }
}

impl Slot {
    fn merge(&mut self, mut next: Reading) {
        if let Some(old) = self.reading.as_mut() {
            // Prefer a measured value over a state-only row. Never use an
            // older status to mask a newer measurement's alert threshold.
            let keep_value = old.value.is_some()
                && (next.value.is_none()
                    || old.unit < next.unit
                    || old.unit == next.unit && old.updated_at >= next.updated_at);
            if keep_value
                || old.value.is_none() && next.value.is_none() && old.updated_at > next.updated_at
            {
                if next.status.is_some() && old.updated_at <= next.updated_at {
                    old.status = next.status;
                }
                return;
            }
            if next.status.is_none() && old.updated_at >= next.updated_at {
                next.status = old.status;
            }
        }
        self.reading = Some(next);
    }
    fn accepts(&self, kind: Kind) -> bool {
        self.kind == kind
            || kind == Kind::Filter && self.kind.filter()
            || self.kind == Kind::Filter && kind.filter()
    }
}

// Match only a unique slot. Two identical filters must never be paired by
// response order. Keep a cloud-only item when no local property describes it,
// while gating cloud-only battery slots through the disposable-battery check.
fn apply_household(
    slots: &mut Vec<Slot>,
    details: &[(Kind, Option<Reading>)],
    allow_cloud_battery: bool,
) {
    let count = slots.len();
    for &(kind, reading) in details {
        let exact = slots[..count].iter().any(|s| s.kind == kind);
        let mut candidates = slots[..count]
            .iter_mut()
            .filter(|s| s.kind == kind || !exact && s.accepts(kind));
        if let Some(s) = candidates.next() {
            if candidates.next().is_none()
                && details
                    .iter()
                    .filter(|(k, _)| if exact { *k == kind } else { s.accepts(*k) })
                    .count()
                    == 1
            {
                if let Some(mut r) = reading {
                    // An enum code (often 0 or 1) is not a percentage.
                    if !s.fields.is_empty() && s.fields.iter().all(|(_, u)| *u == Unit::State) {
                        if r.status.is_none() {
                            continue;
                        }
                        r.value = None;
                        r.unit = Unit::State;
                    }
                    s.merge(r);
                }
            }
        } else if kind != Kind::Battery || allow_cloud_battery {
            slots.push(Slot {
                kind,
                reading,
                fields: vec![],
                percent_gate: None,
                hide_unread: false,
            });
        }
    }
}

// Cold-start discovery is restricted to known consumable categories.
// Other categories still participate via existing panels and cached specs.
fn candidate(d: &Device) -> bool {
    match super::usage::category(d) {
        Some(category) => matches!(
            category,
            "air-conditioner"
                | "air-fresh"
                | "air-purifier"
                | "clock"
                | "dehumidifier"
                | "diffuser"
                | "fan"
                | "fish-tank"
                | "fridge"
                | "humidifier"
                | "illumination-sensor"
                | "lock"
                | "magnet-sensor"
                | "mopping-machine"
                | "mosquito-dispeller"
                | "motion-sensor"
                | "occupancy-sensor"
                | "oven"
                | "pet-drinking-fountain"
                | "pet-feeder"
                | "pressure-sensor"
                | "printer"
                | "remote-control"
                | "safe-box"
                | "shower"
                | "smoke-sensor"
                | "submersion-sensor"
                | "switch"
                | "temperature-humidity-sensor"
                | "toilet"
                | "vacuum"
                | "vacuum-cleaner"
                | "vibration-sensor"
                | "water-dispenser"
                | "water-heater"
                | "water-purifier"
                | "dishwasher"
                | "washer"
                | "toothbrush"
                | "garbage-can"
                | "cat-litter-box"
        ),
        None => matches!(
            d.model.split('.').nth(1),
            Some(
                "aircondition"
                    | "airc"
                    | "clock"
                    | "fishbowl"
                    | "lock"
                    | "mop"
                    | "mosq"
                    | "oven"
                    | "pet_waterer"
                    | "remote"
                    | "safe"
                    | "senpres"
                    | "sensor_occupy"
                    | "sensor_smoke"
                    | "shower"
                    | "toilet"
                    | "ysj"
                    | "bin"
                    | "litter_box"
                    | "airp"
                    | "airpurifier"
                    | "airfresh"
                    | "derh"
                    | "diffuser"
                    | "fan"
                    | "feeder"
                    | "fridge"
                    | "humidifier"
                    | "magnet"
                    | "motion"
                    | "pet_feeder"
                    | "printer"
                    | "sensor_ht"
                    | "sensor_magnet"
                    | "sensor_motion"
                    | "sensor_wleak"
                    | "switch"
                    | "sensor_switch"
                    | "flood"
                    | "sen_ill"
                    | "vibration"
                    | "vacuum"
                    | "cleaner"
                    | "waterpuri"
                    | "washer"
                    | "dishwasher"
                    | "toothbrush"
                    | "waterheater"
            )
        ),
    }
}

pub(crate) type Panels = HashMap<String, (DevicePanel, Option<u64>)>;

pub(crate) async fn load<F: Future<Output = Result<()>>>(
    cloud: &Cloud,
    home: &Home,
    generation: u64,
    devices: &[Device],
    specs: &SpecRepository,
    panels: &Panels,
    check: impl Fn() -> F,
) -> Result<Report> {
    let mut report = Report {
        home_id: home.id.clone(),
        generation,
        items: vec![],
        incomplete: false,
    };
    if home.virtual_shared || home.id == SHARED_DEVICES_HOME_ID {
        return Ok(report);
    }
    let mut members = HashMap::new();
    for d in devices.iter().filter(|d| eligible(d)) {
        members.entry(d.did.as_str()).or_insert(d);
    }
    if members.is_empty() {
        return Ok(report);
    }
    check().await?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut household = Household::default();
    if let (Ok(id), Ok(owner)) = (home.id.parse::<u64>(), home.owner_id.parse::<u64>()) {
        if id > 0 && owner > 0 {
            let response = timeout_at(
                Instant::now() + Duration::from_secs(8),
                cloud.request(
                    PATH,
                    json!({"home_id":id,"owner_id":owner,"filter_ignore":true}),
                ),
            )
            .await;
            check().await?;
            match response {
                Ok(Ok(data)) => match Household::parse(&data, &members) {
                    Some(rows) => household = rows,
                    None => report.incomplete = true,
                },
                Ok(Err(e)) if halt(&e) => return Err(e),
                _ => report.incomplete = true,
            }
        }
    }
    let mut pending = Vec::new();
    let mut seen = HashSet::new();
    let candidates: Vec<_> = devices
        .iter()
        .filter(|d| eligible(d) && seen.insert(&d.did) && !household.ignored.contains(&d.did))
        .collect();
    let descriptions = super::metadata::descriptions(
        &candidates,
        specs,
        &check,
        deadline - Duration::from_secs(5),
        candidate,
    )
    .await?;
    for d in candidates {
        let cached = panels.get(&d.did).filter(|(p, _)| {
            p.did == d.did
                && p.model == d.model
                && p.unsupported_reason.is_none()
                && (d.spec_type.is_none() || p.spec_type == d.spec_type)
        });
        let raw = descriptions.get(d.did.as_str()).map(|v| v.as_ref());
        let parsed;
        let panel = if let Some((panel, _)) = cached {
            Some(panel)
        } else {
            parsed = raw.and_then(|v| spec::parse_panel(d, v).ok());
            parsed.as_ref()
        };
        if panel.is_none() && candidate(d) {
            report.incomplete = true;
        }
        let mut slots = panel
            .map(|p| compile(d, p, raw, cached.and_then(|(_, t)| *t)))
            .unwrap_or_default();
        if let Some(details) = household.details.get(&d.did) {
            // lx32 percentages require the corresponding live anti-fake
            // flag. Do not reintroduce an unchecked percentage from a list.
            if d.model != crate::purifier::MODEL {
                let allow_cloud_battery =
                    panel.is_some_and(|p| bindings::allows_cloud_battery(d, p, raw));
                apply_household(&mut slots, details, allow_cloud_battery)
            }
        }
        for slot in slots {
            pending.push((d, slot))
        }
    }
    // One explicit chunk per scope check. Only the cloud's last report is
    // permitted (DeviceCardApi.DATASOURCE_ONLYCACHE = 3). Never retry via RPC.
    #[derive(Clone, Copy)]
    enum CacheReq {
        Gate(usize),
        Field(usize, usize),
    }
    let mut requests = vec![];
    let now = epoch_secs();
    for (i, (_, s)) in pending.iter().enumerate() {
        if matches!(s.percent_gate, Some((_, None))) {
            requests.push(CacheReq::Gate(i));
        }
        // A fresh percentage can still lack an explicit low-level
        // warning. Conversely, a state alone does not supply remaining hours.
        let fresh = s.reading.filter(|r| {
            r.updated_at
                .is_some_and(|t| t <= now + 300 && now.saturating_sub(t) < 900)
        });
        for (j, (_, unit)) in s.fields.iter().enumerate() {
            if fresh.is_some_and(|r| {
                if *unit == Unit::State {
                    r.status.is_some()
                } else {
                    r.value.is_some() && r.unit <= *unit
                }
            }) {
                continue;
            }
            requests.push(CacheReq::Field(i, j))
        }
    }
    for batch in requests.chunks(90) {
        check().await?;
        if Instant::now() >= deadline {
            report.incomplete = true;
            break;
        }
        let keys: Vec<_> = batch
            .iter()
            .map(|req| match *req {
                CacheReq::Gate(i) => {
                    let (d, s) = &pending[i];
                    let p = &s.percent_gate.as_ref().unwrap().0;
                    json!({"did":d.did,"siid":p.siid,"piid":p.piid})
                }
                CacheReq::Field(i, j) => {
                    let (d, s) = &pending[i];
                    let p = &s.fields[j].0;
                    json!({"did":d.did,"siid":p.siid,"piid":p.piid})
                }
            })
            .collect();
        let result = timeout_at(deadline, cloud.read_cached(keys)).await;
        check().await?;
        let rows = match result {
            Ok(Ok(rows)) => rows,
            Ok(Err(e)) if halt(&e) => return Err(e),
            _ => {
                report.incomplete = true;
                break;
            }
        };
        for req in batch {
            if let CacheReq::Gate(i) = *req {
                let (d, s) = &mut pending[i];
                if let Some((gate, state)) = s.percent_gate.as_mut() {
                    let mut matches = rows.iter().filter(|row| {
                        row["siid"] == gate.siid
                            && row["piid"] == gate.piid
                            && crate::models::id(&row["did"]) == d.did
                    });
                    if let Some(row) = matches.next() {
                        if matches.next().is_none() && row["code"] == 0 {
                            if let Some(flag) = row["value"].as_bool() {
                                *state = Some(flag);
                            }
                        }
                    }
                }
            }
        }
        for req in batch {
            if let CacheReq::Field(i, j) = *req {
                let (d, s) = &mut pending[i];
                let (p, unit) = &s.fields[j];
                if *unit == Unit::Percent
                    && s.percent_gate
                        .as_ref()
                        .is_some_and(|(_, state)| *state != Some(false))
                {
                    continue;
                }
                let mut matches = rows.iter().filter(|row| {
                    row["siid"] == p.siid
                        && row["piid"] == p.piid
                        && crate::models::id(&row["did"]) == d.did
                });
                let Some(row) = matches.next() else { continue };
                if matches.next().is_some() || row["code"] != 0 {
                    continue;
                }
                if let Some(r) = bindings::reading(
                    p,
                    *unit,
                    &row["value"],
                    Source::Reported,
                    timestamp(&row["updateTime"]),
                ) {
                    s.merge(r);
                }
            }
        }
    }
    check().await?;
    pending.retain(|(_, s)| !s.hide_unread || s.reading.is_some());
    let mut counts = HashMap::new();
    for (d, s) in &pending {
        *counts.entry((d.did.clone(), s.kind)).or_insert(0) += 1;
    }
    let mut ordinals = HashMap::new();
    for (d, s) in pending {
        let key = (d.did.clone(), s.kind);
        let label = if counts[&key] > 1 {
            let index = ordinals.entry(key).or_insert(0);
            *index += 1;
            format!("{} {}", s.kind.label(), index)
        } else {
            s.kind.label().to_owned()
        };
        report.items.push(Item {
            did: d.did.clone(),
            kind: s.kind,
            label,
            reading: s.reading,
        })
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
