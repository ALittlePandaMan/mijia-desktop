//! Read-only scene charts. Bind all requests to authenticated inventory; only
//! calendar buckets and their aggregate leave this module.
use crate::{
    cloud::Cloud,
    cloud_backoff, energy,
    error::{AppError, Result},
    models::{Device, DevicePanel, Home},
    spec::SpecRepository,
};
use chrono::{Days, Local, NaiveDate, TimeZone};
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::HashSet, future::Future, time::Duration};

pub(super) const MODULES_PATH: &str = "/smh/get_home_data_aggregation";
pub(super) const ENERGY_PATH: &str = "/v2/user/get_energy_home_chart_data";
mod probes;

type DaysRead = [Option<f64>; 15];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub home_id: String,
    pub generation: u64,
    dates: Vec<String>,
    energy: Option<Series>,
    water: Option<Series>,
    // Preserve previously confirmed cards on transient discovery failures.
    incomplete: bool,
    retryable: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Series {
    source: Source,
    values: Vec<Option<f64>>,
    average: Option<f64>,
    change_rate: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum Source {
    Household,
    Devices,
}

fn mean(days: &[Option<f64>]) -> Option<f64> {
    let total = days.iter().copied().sum::<Option<f64>>()?;
    total.is_finite().then_some(total / days.len() as f64)
}

impl Series {
    fn new(days: DaysRead, source: Source) -> Self {
        let average = mean(&days[7..14]);
        let previous = mean(&days[..7]);
        let change_rate = average
            .zip(previous)
            .filter(|(_, old)| *old > 0.)
            .map(|(new, old)| (new / old - 1.) * 100.)
            .filter(|v| v.is_finite());
        Self {
            source,
            values: days[7..].to_vec(),
            average,
            change_rate,
        }
    }
}

struct Calendar {
    today: NaiveDate,
    start: u64,
    tomorrow: u64,
}

impl Calendar {
    fn new(today: NaiveDate) -> Result<Self> {
        let midnight = |day: NaiveDate| {
            day.and_hms_opt(0, 0, 0)
                .and_then(|t| Local.from_local_datetime(&t).earliest())
                .and_then(|t| u64::try_from(t.timestamp()).ok())
                .ok_or_else(AppError::protocol)
        };
        Ok(Self {
            today,
            start: midnight(today - Days::new(14))?,
            tomorrow: midnight(today + Days::new(1))?,
        })
    }
    fn read(&self, rows: &[Value], household: bool, divisor: f64) -> DaysRead {
        let mut days = [None; 15];
        let mut seen = [false; 15];
        for row in rows {
            let marker = household
                .then(|| match &row["is_today"] {
                    Value::Bool(v) => Some(*v),
                    n if n == 1 => Some(true),
                    n if n == 0 => Some(false),
                    _ => None,
                })
                .flatten();
            let date = if household && !row["date"].is_null() && row["date"] != "" {
                row["date"]
                    .as_str()
                    .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            } else if marker == Some(true) && (row["time"].is_null() || row["time"] == 0) {
                Some(self.today)
            } else {
                row["time"]
                    .as_i64()
                    .and_then(|t| Local.timestamp_opt(t, 0).single())
                    .map(|t| t.date_naive())
            };
            let Some(date) = date else { continue };
            if marker.is_some_and(|flag| flag != (date == self.today)) {
                continue;
            }
            let offset = (self.today - date).num_days();
            if !(0..15).contains(&offset) {
                continue;
            }
            let index = 14 - offset as usize;
            let value = if household {
                row["total_consumption"].as_f64()
            } else {
                row["value"]
                    .as_str()
                    .filter(|s| s.len() < 4096)
                    .and_then(|s| serde_json::from_str::<[f64; 1]>(s).ok())
                    .map(|[v]| v / divisor)
            }
            .filter(|v| v.is_finite() && *v >= 0.);
            // Identical duplicates are harmless. A corrupt/conflicting sample
            // invalidates only this day and cannot be repaired by another row.
            if !seen[index] || days[index] != value {
                days[index] = if seen[index] { None } else { value };
            }
            seen[index] = true;
        }
        days
    }
    fn household(&self, data: &Value) -> Option<Series> {
        let rows = data["daily_data"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let days = self.read(rows, true, 1.);
        let mut series = Series::new(days, Source::Household);
        // A summary can be available before the daily buckets are complete.
        // It belongs to the household and must never fill a missing day.
        series.average = series.average.or_else(|| {
            data["summary"]["daily_avg"]
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 0.)
        });
        if series.average.is_none() && days[7..].iter().all(Option::is_none) {
            return None;
        }
        // The home endpoint normally only includes the visible week. Its
        // change_rate is already a percentage, not a fractional multiplier.
        if series.average.is_some() && days[..7].iter().all(Option::is_none) {
            series.change_rate = data["summary"]["change_rate"]
                .as_f64()
                .filter(|v| v.is_finite() && *v >= -100.);
        }
        Some(series)
    }
}

pub(crate) fn eligible(d: &Device) -> bool {
    !d.did.is_empty()
        && !d.is_individually_shared()
        && d.group_members.is_none()
        && d.split_route.is_none()
        && d.control_service_id.is_none()
        && d.unsupported_reason.is_none()
}

pub(crate) fn same_inventory(before: &[Device], after: &[Device]) -> bool {
    fn identity(d: &Device) -> impl Ord + '_ {
        (
            &d.did,
            &d.model,
            d.spec_type.as_deref(),
            d.owner_id.as_deref(),
            d.firmware_version.as_deref(),
            d.plugin_version.as_deref(),
            d.shared_read_only,
            eligible(d),
        )
    }
    if before.len() != after.len() {
        return false;
    }
    if before.iter().map(identity).eq(after.iter().map(identity)) {
        return true;
    }
    // Inventory refreshes can reorder rooms while the chart is being read.
    let mut a: Vec<_> = before.iter().map(identity).collect();
    let mut b: Vec<_> = after.iter().map(identity).collect();
    a.sort_unstable();
    b.sort_unstable();
    a == b
}

pub(super) fn category(d: &Device) -> Option<&str> {
    d.spec_type
        .as_deref()?
        .strip_prefix("urn:miot-spec-v2:device:")?
        .split(':')
        .next()
}

fn outlet(d: &Device) -> bool {
    category(d) == Some("outlet")
        || d.model == "lumi.acpartner.mcn02"
        || (d.spec_type.is_none()
            && matches!(
                d.model.split('.').nth(1),
                Some("plug" | "outlet" | "powerstrip")
            ))
}

// Daily keys from the standard plugin. Never infer a statistic from a
// cumulative counter, flow rate, tank capacity or purified water output.
struct Appliance {
    category: &'static str,
    service: &'static str,
    siid: u32,
    water_name: &'static str,
    water_id: u32,
    water_format: &'static str,
    electricity_id: Option<u32>,
    prefix: &'static str,
}

fn appliance(model: &str) -> Option<Appliance> {
    let inlet = |siid, water_id| Appliance {
        category: "water-purifier",
        service: "water-use-details",
        siid,
        water_name: "tap-water-usage",
        water_id,
        water_format: "uint32",
        electricity_id: None,
        prefix: "",
    };
    let dishwasher = Appliance {
        category: "dishwasher",
        service: "dishwasher",
        siid: 2,
        water_name: "water-consumption",
        water_id: 36,
        water_format: "float",
        electricity_id: Some(37),
        prefix: "",
    };
    let heater = Appliance {
        category: "water-heater",
        service: "usage-report",
        siid: 6,
        water_name: "water-consumption",
        water_id: 1,
        water_format: "float",
        electricity_id: None,
        prefix: "prop.",
    };
    Some(match model {
        "chunmi.waterpuri.600f4" | "xiaomi.waterpuri.400f4" | "xiaomi.waterpuri.800f4" => {
            inlet(10, 3)
        }
        "xiaomi.waterpuri.cmfk1" => inlet(16, 3),
        "xiaomi.waterpuri.q1000" => inlet(8, 3),
        "honyar.waterpuri.001" => inlet(8, 11),
        "xiaomi.waterpuri.c1200" | "xiaomi.waterpuri.q1200" | "xiaomi.waterpuri.cmn800" => {
            inlet(8, 3)
        }
        "xiaomi.waterpuri.cmfk2" => inlet(16, 3),
        "xiaomi.waterpuri.n800g" => inlet(8, 2),
        "miot.dishwasher.mi020" => Appliance {
            water_id: 11,
            water_format: "uint8",
            electricity_id: Some(9),
            ..dishwasher
        },
        "xiaomi.dishwasher.18fb" | "xiaomi.dishwasher.20bi" | "xiaomi.dishwasher.20biw" => {
            dishwasher
        }
        // The power property has no verified unit on m03.
        "viomi.dishwasher.m03" => Appliance {
            service: "custom-dishwasher",
            siid: 7,
            water_id: 2,
            electricity_id: None,
            prefix: "prop.",
            ..dishwasher
        },
        "yunmi.waterheater.u82" | "yunmi.waterheater.u83" | "yunmi.waterheater.u84" => heater,
        "viomi.waterheater.m1" => Appliance {
            siid: 7,
            water_name: "single-water",
            ..heater
        },
        _ => return None,
    })
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
enum Metric {
    Electricity,
    Water,
}

// Nine published water-use-details records omit the unit. The property comment
// and the standard plugin's inlet statistics both identify millilitres.
fn verified_unitless_inlet(d: &Device, siid: u32, piid: u32) -> bool {
    let Some(suffix) = d
        .spec_type
        .as_deref()
        .and_then(|t| t.strip_prefix("urn:miot-spec-v2:device:water-purifier:0000A013:"))
    else {
        return false;
    };
    matches!(
        (d.model.as_str(), suffix, siid, piid),
        (
            "chunmi.waterpuri.600f4",
            "chunmi-600f4:1" | "chunmi-600f4:2",
            10,
            3
        ) | (
            "xiaomi.waterpuri.400f4",
            "xiaomi-400f4:1" | "xiaomi-400f4:2",
            10,
            3
        ) | (
            "xiaomi.waterpuri.800f4",
            "xiaomi-800f4:1" | "xiaomi-800f4:2",
            10,
            3
        ) | ("xiaomi.waterpuri.cmfk1", "xiaomi-cmfk1:1:0000D05A", 16, 3)
            | (
                "xiaomi.waterpuri.q1000",
                "xiaomi-q1000:1" | "xiaomi-q1000:2",
                8,
                3
            )
    )
}

impl Appliance {
    fn binding(&self, d: &Device, panel: &DevicePanel, metric: Metric) -> Option<(String, f64)> {
        if !eligible(d)
            || panel.did != d.did
            || panel.model != d.model
            || panel.route_did.is_some()
            || panel.unsupported_reason.is_some()
            || d.spec_type
                .as_ref()
                .is_some_and(|t| Some(t) != panel.spec_type.as_ref())
            || panel
                .spec_type
                .as_deref()?
                .strip_prefix("urn:miot-spec-v2:device:")?
                .split(':')
                .next()
                != Some(self.category)
        {
            return None;
        }
        let (piid, name, format, unit, divisor) = match metric {
            Metric::Electricity => (
                self.electricity_id?,
                "power-consumption",
                "float",
                "kWh",
                1.,
            ),
            Metric::Water if self.water_name == "tap-water-usage" => (
                self.water_id,
                self.water_name,
                self.water_format,
                "mL",
                1000.,
            ),
            Metric::Water => (self.water_id, self.water_name, self.water_format, "L", 1.),
        };
        let s = panel
            .services
            .iter()
            .find(|s| s.siid == self.siid && s.name == self.service)?;
        let p = s
            .properties
            .iter()
            .find(|p| p.piid == piid && p.name == name)?;
        if !energy::meter::valid(panel, s, p)
            || p.format != format
            || (p.unit.as_deref() != Some(unit)
                && !(p.unit.is_none()
                    && unit == "mL"
                    && verified_unitless_inlet(d, s.siid, p.piid)))
        {
            return None;
        }
        Some((format!("{}{}.{piid}", self.prefix, self.siid), divisor))
    }
}

fn enabled(data: &Value) -> bool {
    data["scenes_status"].as_array().is_some_and(|rows| {
        rows.iter()
            .any(|r| r["module"] == "energy_scene" && r["switch"] == 1)
    }) && data["modules"].as_array().is_some_and(|rows| {
        rows.iter()
            .any(|r| r["name"] == "energy" && r["status"] == true)
    })
}

pub(super) fn halt(error: &AppError) -> bool {
    cloud_backoff::limited(error)
        || matches!(error.kind.as_str(), "authExpired" | "permissionDenied")
}

#[derive(Default)]
struct Sum(Option<DaysRead>);
impl Sum {
    fn add(&mut self, days: DaysRead) {
        let totals = self.0.get_or_insert([Some(0.); 15]);
        for (total, value) in totals.iter_mut().zip(days) {
            *total = total
                .zip(value)
                .map(|(a, b)| a + b)
                .filter(|v| v.is_finite());
        }
    }
    #[cfg(test)]
    fn series(self) -> Option<Series> {
        self.0.map(|days| Series::new(days, Source::Devices))
    }
}

// A meter can be missing on one day without invalidating every other meter.
// Within a meter we still require all channels (Sum above).
#[derive(Default)]
struct Electricity {
    days: DaysRead,
    present: bool,
    partial_week: bool,
}

impl Electricity {
    fn add(&mut self, days: DaysRead) {
        self.present = true;
        for (i, value) in days.into_iter().enumerate() {
            if let Some(value) = value {
                self.days[i] = Some(self.days[i].unwrap_or_default() + value);
            } else if i < 14 {
                self.partial_week = true;
            }
        }
    }
    fn series(self) -> Option<Series> {
        if !self.present {
            return None;
        }
        let mut series = Series::new(
            self.days.map(|d| d.filter(|v| v.is_finite())),
            Source::Devices,
        );
        // Comparing two weeks would be misleading when coverage changed.
        if self.partial_week {
            series.change_rate = None;
        }
        Some(series)
    }
}

// Remember successful daily sources for this authenticated inventory only.
// A later failed read should not remove an already verified card.
#[derive(Default, Clone)]
pub(crate) struct Support(HashSet<(String, Metric)>);
impl Support {
    pub(crate) fn forget(&mut self, changed: &HashSet<String>) {
        self.0.retain(|(did, _)| !changed.contains(did));
    }
    pub(crate) fn remember(&mut self, support: Self) {
        self.0.extend(support.0);
    }
    fn contains(&self, d: &Device, metric: Metric) -> bool {
        self.0.contains(&(d.did.clone(), metric))
    }
    fn insert(&mut self, d: &Device, metric: Metric) {
        self.0.insert((d.did.clone(), metric));
    }
}

struct Binding<'a> {
    device: &'a Device,
    metric: Metric,
    key: String,
    divisor: f64,
    optional: bool,
    upstream: bool,
}

impl Binding<'_> {
    async fn read(&self, cloud: &Cloud, cal: &Calendar) -> Result<DaysRead> {
        let legacy = self.device.model == "lumi.acpartner.mcn02";
        let kind = if legacy { "stat_day" } else { "stat_day_v3" };
        let rows = if legacy {
            cloud
                .acpartner_statistics(self.device, false, cal.start, cal.tomorrow, 15)
                .await?
        } else {
            cloud
                .statistics(
                    self.device,
                    &self.key,
                    kind,
                    cal.start,
                    (cal.tomorrow - 1).min(crate::models::epoch_secs()),
                    15,
                )
                .await?
        };
        if rows.len() > 15
            || rows.iter().any(|r| {
                r.get("did")
                    .is_some_and(|v| crate::models::id(v) != self.device.control_did())
                    || r.get("key").is_some_and(|v| v != &self.key)
                    || r.get("data_type").is_some_and(|v| v != kind)
            })
        {
            return Err(AppError::protocol());
        }
        Ok(cal.read(&rows, false, self.divisor))
    }
}

#[cfg(test)]
async fn load<F: Future<Output = Result<()>>>(
    cloud: &Cloud,
    home: &Home,
    generation: u64,
    devices: &[Device],
    specs: &SpecRepository,
    check: impl Fn() -> F,
) -> Result<Report> {
    load_scoped(
        cloud,
        home,
        generation,
        devices,
        specs,
        &mut Support::default(),
        check,
    )
    .await
}

pub(crate) async fn load_scoped<F: Future<Output = Result<()>>>(
    cloud: &Cloud,
    home: &Home,
    generation: u64,
    devices: &[Device],
    specs: &SpecRepository,
    support: &mut Support,
    check: impl Fn() -> F,
) -> Result<Report> {
    let cal = Calendar::new(Local::now().date_naive())?;
    let mut report = Report {
        home_id: home.id.clone(),
        generation,
        dates: (0..8)
            .rev()
            .map(|i| (cal.today - Days::new(i)).to_string())
            .collect(),
        energy: None,
        water: None,
        incomplete: false,
        retryable: false,
    };
    let mut seen = HashSet::new();
    let members: Vec<_> = devices
        .iter()
        .filter(|d| eligible(d) && seen.insert(d.control_did()))
        .collect();
    if home.virtual_shared || home.id == crate::models::SHARED_DEVICES_HOME_ID || members.is_empty()
    {
        return Ok(report);
    }
    let mut confirmed = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut stopped = false;
    let mut refused = false;
    if let (Ok(id), Ok(owner)) = (home.id.parse::<u64>(), home.owner_id.parse::<u64>()) {
        if id > 0 && owner > 0 {
            check().await?;
            let modules = tokio::time::timeout_at(
                deadline,
                cloud.request(
                    MODULES_PATH,
                    json!({"home_id":id,"owner_id":owner,"modules":["energy"],"version":"11.6"}),
                ),
            )
            .await
            .unwrap_or_else(|_| Err(AppError::protocol()));
            match modules {
                Ok(data) if enabled(&data) => {
                    confirmed = true;
                    check().await?;
                    match tokio::time::timeout_at(
                        deadline,
                        cloud.request(ENERGY_PATH, json!({"home_id":id,"owner_uid":owner})),
                    )
                    .await
                    .unwrap_or_else(|_| Err(AppError::protocol()))
                    {
                        Ok(data) => report.energy = cal.household(&data),
                        Err(e) => {
                            if e.kind == "authExpired" {
                                return Err(e);
                            }
                            report.retryable |= e.retryable;
                            stopped = halt(&e);
                            refused |= stopped;
                            report.incomplete = true;
                        }
                    }
                }
                Ok(data) if data["modules"].is_array() && data["scenes_status"].is_array() => {}
                Ok(_) => report.incomplete = true,
                Err(e) => {
                    if e.kind == "authExpired" {
                        return Err(e);
                    }
                    report.retryable |= e.retryable;
                    stopped = halt(&e);
                    refused |= stopped;
                    report.incomplete = true;
                }
            }
        }
    }
    // A summary-only response does not cover the chart. Keep it only when
    // no complete device history is available. Never splice the two sources.
    let summary = if report
        .energy
        .as_ref()
        .is_some_and(|s| s.values.iter().all(Option::is_none))
    {
        report.energy.take()
    } else {
        None
    };
    let wants_power = report.energy.is_none();
    let mut bindings = Vec::new();
    let mut energy = Electricity::default();
    let mut water = Electricity::default();
    let mut candidates: Vec<_> = members
        .into_iter()
        .filter(|d| {
            appliance(&d.model).is_some()
                || wants_power && outlet(d)
                || probes::candidate(d) && (wants_power || probes::wants_water(d))
        })
        .collect();
    candidates.sort_by_key(|d| appliance(&d.model).is_none() && !outlet(d));
    let raw = super::metadata::descriptions(
        &candidates,
        specs,
        &check,
        deadline - Duration::from_secs(6),
        |_| !stopped,
    )
    .await?;
    let mut missing_water = false;
    let mut missing_energy = false;
    let mut proven_water = false;
    let mut proven_energy = false;
    for d in candidates {
        let profile = appliance(&d.model);
        let raw_doc = raw.get(d.did.as_str()).map(|r| r.as_ref());
        let panel = raw_doc.and_then(|r| crate::spec::parse_panel(d, r).ok());
        let Some(panel) = panel else {
            report.incomplete = true;
            proven_water |= support.contains(d, Metric::Water);
            proven_energy |= support.contains(d, Metric::Electricity);
            missing_water |= profile.is_some() || support.contains(d, Metric::Water);
            if wants_power
                && (outlet(d)
                    || profile.is_some_and(|p| p.electricity_id.is_some())
                    || support.contains(d, Metric::Electricity))
            {
                missing_energy = true;
                report.retryable = true;
            }
            continue;
        };
        // A missing directory URN is resolved by the public registry. Keep
        // the authenticated inventory identity for requests and scope checks.
        let mut resolved;
        let target = if d.spec_type.is_none() {
            resolved = d.clone();
            resolved.spec_type = panel.spec_type.clone();
            &resolved
        } else {
            d
        };
        for metric in [Metric::Water, Metric::Electricity] {
            if metric == Metric::Electricity && !wants_power {
                continue;
            }
            let direct = match &profile {
                Some(p) => p.binding(target, &panel, metric),
                None if metric == Metric::Electricity && outlet(target) => {
                    energy::daily_binding(target, &panel)
                }
                _ => None,
            };
            let optional = direct.is_none();
            let keys = direct
                .map(|v| vec![v])
                .or_else(|| probes::channels(target, &panel, raw_doc, metric));
            if let Some(keys) = keys {
                for (key, divisor) in keys {
                    bindings.push(Binding {
                        device: d,
                        metric,
                        key,
                        divisor,
                        optional,
                        upstream: category(target) == Some("electronic-valve"),
                    });
                }
            } else if support.contains(d, metric) {
                report.incomplete = true;
                match metric {
                    Metric::Water => water.add([None; 15]),
                    Metric::Electricity => energy.add([None; 15]),
                }
            }
        }
    }
    // A breaker may feed every other device. Use a single circuit meter only
    // in isolation. Multiple circuits or a downstream load have unknown overlap.
    let sole_meter = bindings
        .iter()
        .filter(|b| b.metric == Metric::Electricity)
        .count()
        == 1;
    bindings.retain(|b| !b.upstream || sole_meter);
    bindings.sort_by_key(|b| b.optional && !support.contains(b.device, b.metric));
    let mut readings = Vec::new();
    // No retries or alternate keys. Failure of one drum must not turn a
    // multi-drum machine into a smaller, apparently complete meter.
    for batch in bindings.chunks(3) {
        check().await?;
        let cal = &cal;
        let read = |index: usize| async move {
            let binding = batch.get(index)?;
            if stopped || tokio::time::Instant::now() >= deadline {
                return None;
            }
            Some(tokio::time::timeout_at(deadline, Box::pin(binding.read(cloud, cal))).await)
        };
        let (a, b, c) = tokio::join!(read(0), read(1), read(2));
        for result in [a, b, c].into_iter().take(batch.len()) {
            let days = match result {
                Some(Ok(Ok(days))) => Some(days),
                other => {
                    report.incomplete = true;
                    if let Some(Ok(Err(e))) = other {
                        if e.kind == "authExpired" {
                            return Err(e);
                        }
                        report.retryable |= e.retryable;
                        refused |= halt(&e);
                        stopped |= refused
                    } else {
                        report.retryable |= !stopped;
                        stopped = true
                    }
                    None
                }
            };
            readings.push(days);
        }
    }
    check().await?;
    // Each device/metric's channels are contiguous even across request batches.
    let mut readings = readings.into_iter();
    for group in bindings.chunk_by(|a, b| a.device.did == b.device.did && a.metric == b.metric) {
        let first = &group[0];
        let mut sum = Sum::default();
        let mut verified = true;
        for response in readings.by_ref().take(group.len()) {
            let days = response.unwrap_or([None; 15]);
            verified &= days.iter().any(Option::is_some);
            sum.add(days);
        }
        if verified || !first.optional {
            support.insert(first.device, first.metric);
        } else if !support.contains(first.device, first.metric) {
            continue;
        }
        let days = sum.0.unwrap();
        match first.metric {
            Metric::Water => water.add(days),
            Metric::Electricity => energy.add(days),
        }
    }
    if missing_energy && (proven_energy || energy.present) {
        energy.add([None; 15]);
    }
    if missing_water && (proven_water || water.present) {
        water.add([None; 15]);
    }
    if report.energy.is_none() {
        let devices = energy.series();
        report.energy = devices
            .filter(|s| s.values.iter().any(Option::is_some) || summary.is_none())
            .or(summary)
            .or_else(|| confirmed.then(|| Series::new([None; 15], Source::Household)));
    }
    report.retryable &= !refused;
    report.water = water.series();
    Ok(report)
}

#[cfg(test)]
pub(super) mod tests;
