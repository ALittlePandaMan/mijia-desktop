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
    v.as_u64()
        .filter(|t| (946_684_800..=epoch_secs() + 300).contains(t))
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
        "复合滤芯" | "PPC复合滤芯" => Composite,
        "RO滤芯" | "RO反渗透滤芯" => Ro,
        "HEPA滤芯" | "HEPA滤网" | "海帕" => Hepa,
        "主刷" | "主刷寿命" | "Main Brush" => MainBrush,
        "边刷" | "边刷寿命" | "Side Brush" => SideBrush,
        "滚刷" | "滚筒" => Roller,
        "拖布" | "抹布" | "Mop" => Mop,
        "尘袋" | "集尘袋" | "除尘袋" => DustBag,
        "清洁液" | "清洁剂" => Detergent,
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
                    let Some(kind) = ["description", "type_name", "consumable_type"]
                        .into_iter()
                        .filter_map(|k| detail[k].as_str())
                        .find_map(cloud_kind)
                    else {
                        continue;
                    };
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
            if old.unit == Unit::Percent && old.value.is_some() && next.unit != Unit::Percent {
                return;
            }
            if old.value.is_some() && next.value.is_none() {
                if next.status.is_some() && old.updated_at <= next.updated_at {
                    old.status = next.status
                }
                return;
            }
            if old.unit == next.unit && old.value.is_some() && old.updated_at >= next.updated_at {
                if old.updated_at == next.updated_at && next.status.is_some() {
                    old.status = next.status;
                }
                return;
            }
            if next.status.is_none()
                && (old.updated_at.is_none() || old.updated_at >= next.updated_at)
            {
                next.status = old.status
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
// response order. Keep a cloud-only item when no local property describes it.
fn apply_household(slots: &mut Vec<Slot>, details: &[(Kind, Option<Reading>)]) {
    let count = slots.len();
    for &(kind, reading) in details {
        let mut candidates = slots[..count].iter_mut().filter(|s| s.accepts(kind));
        if let Some(s) = candidates.next() {
            if candidates.next().is_none()
                && details.iter().filter(|(k, _)| s.accepts(*k)).count() == 1
            {
                if let Some(r) = reading {
                    s.merge(r);
                    if r.value.is_some() {
                        s.fields.clear();
                    }
                }
            }
        } else if kind != Kind::Battery {
            slots.push(Slot {
                kind,
                reading,
                fields: vec![],
            });
        }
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
    for d in devices {
        if !eligible(d) || !seen.insert(&d.did) || household.ignored.contains(&d.did) {
            continue;
        }
        let cached = panels.get(&d.did).filter(|(p, _)| {
            p.unsupported_reason.is_none() && (d.spec_type.is_none() || p.spec_type == d.spec_type)
        });
        let raw = timeout_at(deadline, specs.cached_instance(d))
            .await
            .ok()
            .flatten();
        let parsed;
        let panel = if let Some((panel, _)) = cached {
            Some(panel)
        } else {
            parsed = raw.as_deref().and_then(|v| spec::parse_panel(d, v).ok());
            parsed.as_ref()
        };
        let mut slots = panel
            .map(|p| compile(d, p, raw.as_deref(), cached.and_then(|(_, t)| *t)))
            .unwrap_or_default();
        if let Some(details) = household.details.get(&d.did) {
            // lx32 percentages require the corresponding live anti-fake
            // flag. Do not reintroduce an unchecked percentage from a list.
            if d.model != crate::purifier::MODEL {
                apply_household(&mut slots, details)
            }
        }
        for slot in slots {
            pending.push((d, slot))
        }
    }
    // One explicit chunk per scope check. Only the cloud's last report is
    // permitted (DeviceCardApi.DATASOURCE_ONLYCACHE = 3). Never retry via RPC.
    let mut requests = vec![];
    let now = epoch_secs();
    for (i, (_, s)) in pending.iter().enumerate() {
        if s.reading.is_some_and(|r| {
            // A panel may stay in memory for hours. Don't let a previous
            // read prevent a new report on the next dashboard refresh.
            (r.value.is_some() || r.unit == Unit::State)
                && r.updated_at.is_some_and(|t| now.saturating_sub(t) < 900)
        }) {
            continue;
        }
        for j in 0..s.fields.len() {
            requests.push((i, j))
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
            .map(|&(i, j)| {
                let (d, s) = &pending[i];
                let p = &s.fields[j].0;
                json!({"did":d.did,"siid":p.siid,"piid":p.piid})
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
        for &(i, j) in batch {
            let (d, s) = &mut pending[i];
            let (p, unit) = &s.fields[j];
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
    check().await?;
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
