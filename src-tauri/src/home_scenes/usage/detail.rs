//! On-demand per-device energy & water detail view (week / month).
//! Reuses verified MIoT bindings from `usage` and `probes`; never polls in the
//! background and never fabricates missing readings.
use super::*;
use chrono::{Datelike, Months};
use std::collections::BTreeMap;

#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DetailKind {
    Energy,
    Water,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DetailPeriod {
    Week,
    Month,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceUsage {
    pub did: String,
    pub total: f64,
    pub days: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailReport {
    pub home_id: String,
    pub generation: u64,
    pub kind: DetailKind,
    pub period: DetailPeriod,
    pub start_date: String,
    pub end_date: String,
    pub anchor_date: String,
    pub has_previous: bool,
    pub has_next: bool,
    pub source: Source,
    pub dates: Vec<String>,
    pub values: Vec<Option<f64>>,
    pub total: Option<f64>,
    pub average: Option<f64>,
    pub previous_average: Option<f64>,
    pub delta_average: Option<f64>,
    pub devices: Vec<DeviceUsage>,
    pub incomplete: bool,
    pub retryable: bool,
}

#[derive(Clone, Debug)]
struct DetailWindow {
    period: DetailPeriod,
    cur_start: NaiveDate,
    cur_end: NaiveDate,
    effective_end: NaiveDate,
    prev_start: NaiveDate,
    prev_end: NaiveDate,
    anchor_date: NaiveDate,
    has_previous: bool,
    has_next: bool,
    stat_start: u64,
    stat_end: u64,
    stat_limit: u32,
    cur_start_ts: u64,
    cur_end_ts: u64,
    dates: Vec<NaiveDate>,
}

fn local_day_start(date: NaiveDate) -> Result<u64> {
    date.and_hms_opt(0, 0, 0)
        .and_then(|dt| Local.from_local_datetime(&dt).earliest())
        .and_then(|dt| u64::try_from(dt.timestamp()).ok())
        .ok_or_else(AppError::protocol)
}

fn local_day_end(date: NaiveDate) -> Result<u64> {
    date.and_hms_opt(23, 59, 59)
        .and_then(|dt| Local.from_local_datetime(&dt).earliest())
        .and_then(|dt| u64::try_from(dt.timestamp()).ok())
        .ok_or_else(AppError::protocol)
}

fn parse_iso_date(raw: &str) -> Result<NaiveDate> {
    let invalid = || AppError::invalid("请选择最近一年内的有效统计日期。");
    let parsed = NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| invalid())?;
    if parsed.format("%Y-%m-%d").to_string() != raw {
        return Err(invalid());
    }
    Ok(parsed)
}

impl DetailWindow {
    fn build(period: DetailPeriod, anchor_date: Option<&str>, today: NaiveDate) -> Result<Self> {
        let invalid = || AppError::invalid("请选择最近一年内的有效统计日期。");
        let min_date = today
            .checked_sub_months(Months::new(12))
            .ok_or_else(invalid)?;
        let current_month = today.with_day(1).ok_or_else(invalid)?;
        match period {
            DetailPeriod::Week => {
                let anchor = match anchor_date {
                    Some(raw) => parse_iso_date(raw)?,
                    None => today,
                };
                if anchor > today || anchor < min_date {
                    return Err(invalid());
                }
                let cur_start = anchor.checked_sub_days(Days::new(6)).ok_or_else(invalid)?;
                let cur_end = anchor;
                let prev_start = cur_start
                    .checked_sub_days(Days::new(7))
                    .ok_or_else(invalid)?;
                let prev_end = cur_start
                    .checked_sub_days(Days::new(1))
                    .ok_or_else(invalid)?;
                let dates: Vec<NaiveDate> = (0..7)
                    .map(|i| cur_start + Days::new(i))
                    .collect();
                let stat_start = local_day_start(prev_start)?;
                let cur_start_ts = local_day_start(cur_start)?;
                let cur_end_ts = local_day_end(cur_end)?;
                Ok(Self {
                    period,
                    cur_start,
                    cur_end,
                    effective_end: cur_end,
                    prev_start,
                    prev_end,
                    anchor_date: cur_end,
                    has_previous: prev_end >= min_date,
                    has_next: cur_end < today,
                    stat_start,
                    stat_end: cur_end_ts,
                    stat_limit: 14,
                    cur_start_ts,
                    cur_end_ts,
                    dates,
                })
            }
            DetailPeriod::Month => {
                let selected = match anchor_date {
                    Some(raw) => parse_iso_date(raw)?,
                    None => current_month,
                };
                let month_start = selected.with_day(1).ok_or_else(invalid)?;
                let month_end = month_start
                    .checked_add_months(Months::new(1))
                    .and_then(|d| d.pred_opt())
                    .ok_or_else(invalid)?;
                if month_start > current_month || month_end < min_date {
                    return Err(invalid());
                }
                let effective_end = month_end.min(today);
                let prev_start = month_start
                    .checked_sub_months(Months::new(1))
                    .ok_or_else(invalid)?;
                let prev_end = month_start.pred_opt().ok_or_else(invalid)?;
                let day_count = month_end.day() as u64;
                let dates: Vec<NaiveDate> = (0..day_count)
                    .map(|i| month_start + Days::new(i))
                    .collect();
                let total_query_days = (effective_end - prev_start).num_days().max(0) as u32 + 1;
                let stat_start = local_day_start(prev_start)?;
                let cur_start_ts = local_day_start(month_start)?;
                let cur_end_ts = local_day_end(effective_end)?;
                Ok(Self {
                    period,
                    cur_start: month_start,
                    cur_end: month_end,
                    effective_end,
                    prev_start,
                    prev_end,
                    anchor_date: month_start,
                    has_previous: prev_end >= min_date,
                    has_next: month_start < current_month,
                    stat_start,
                    stat_end: cur_end_ts,
                    stat_limit: total_query_days.clamp(1, 70),
                    cur_start_ts,
                    cur_end_ts,
                    dates,
                })
            }
        }
    }
}

struct ChannelSeries {
    days: BTreeMap<NaiveDate, Option<f64>>,
    prev_covered: bool,
    cur_complete: bool,
}

fn parse_stat_dates(
    rows: &[Value],
    start: NaiveDate,
    end: NaiveDate,
    divisor: f64,
) -> BTreeMap<NaiveDate, Option<f64>> {
    let mut map: BTreeMap<NaiveDate, Option<f64>> = BTreeMap::new();
    let mut seen: HashSet<NaiveDate> = HashSet::new();
    for row in rows {
        let Some(date) = row["time"]
            .as_i64()
            .and_then(|t| Local.timestamp_opt(t, 0).single())
            .map(|t| t.date_naive())
            .filter(|&d| d >= start && d <= end)
        else {
            continue;
        };
        let value = stat_value(row, divisor).filter(|v| v.is_finite() && *v >= 0.);
        if !seen.contains(&date) {
            map.insert(date, value);
            seen.insert(date);
        } else if map.get(&date).copied().flatten() != value {
            map.insert(date, None);
        }
    }
    map
}

async fn read_binding_stat(
    binding: &Binding<'_>,
    cloud: &Cloud,
    window: &DetailWindow,
    key: &str,
) -> Result<ChannelSeries> {
    let legacy = binding.device.model == "lumi.acpartner.mcn02";
    let kind = if legacy { "stat_day" } else { "stat_day_v3" };
    let now_cap = crate::models::epoch_secs().saturating_add(60);
    let end = window.stat_end.min(now_cap);
    if window.stat_start >= end {
        return Ok(ChannelSeries {
            days: BTreeMap::new(),
            prev_covered: true,
            cur_complete: true,
        });
    }
    let rows = if legacy {
        cloud
            .acpartner_statistics(
                binding.device,
                false,
                window.stat_start,
                end.saturating_add(86400),
                window.stat_limit,
            )
            .await?
    } else {
        cloud
            .statistics(
                binding.device,
                key,
                kind,
                window.stat_start,
                end,
                window.stat_limit,
            )
            .await?
    };
    if rows.len() > window.stat_limit as usize * 2 + 8
        || rows.iter().any(|r| {
            r.get("did")
                .is_some_and(|v| crate::models::id(v) != binding.device.control_did())
                || r.get("key")
                    .and_then(Value::as_str)
                    .is_some_and(|v| !same_stat_key(v, key))
                || r.get("data_type").is_some_and(|v| v != kind)
        })
    {
        return Err(AppError::protocol());
    }
    Ok(ChannelSeries {
        days: parse_stat_dates(&rows, window.prev_start, window.effective_end, binding.divisor),
        prev_covered: true,
        cur_complete: true,
    })
}

async fn read_binding_events(
    binding: &Binding<'_>,
    cloud: &Cloud,
    window: &DetailWindow,
    ev: &UsageEvent,
    deadline: tokio::time::Instant,
) -> Result<ChannelSeries> {
    let (range_start_date, range_start_ts, max_pages, prev_covered) = match window.period {
        DetailPeriod::Week => (window.prev_start, window.stat_start, 4usize, true),
        DetailPeriod::Month => (window.cur_start, window.cur_start_ts, 5usize, false),
    };
    const PAGE_LIMIT: u16 = 1000;
    let end = window
        .cur_end_ts
        .min(crate::models::epoch_secs().saturating_add(60));
    if range_start_ts >= end {
        return Ok(ChannelSeries {
            days: BTreeMap::new(),
            prev_covered,
            cur_complete: true,
        });
    }
    let mut cursor = end;
    let mut seen_cursors = HashSet::new();
    let mut prev_boundary: HashMap<String, usize> = HashMap::new();
    let mut totals: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    let mut corrupt: HashSet<NaiveDate> = HashSet::new();
    let mut earliest_date: Option<NaiveDate> = None;
    let mut truncated = false;
    let mut cutoff_date: Option<NaiveDate> = None;

    for page in 0..max_pages {
        if tokio::time::Instant::now() >= deadline {
            if page == 0 {
                return Err(AppError::new("timeout", "统计读取超时，请稍后重试。", true));
            }
            truncated = true;
            break;
        }
        let rows = cloud
            .event_history_page(
                binding.device,
                binding.owner,
                &ev.key,
                range_start_ts,
                cursor,
                PAGE_LIMIT,
            )
            .await?;
        let full = rows.len() >= usize::from(PAGE_LIMIT);
        let mut page_min_time: Option<u64> = None;
        let mut next_boundary: HashMap<String, usize> = HashMap::new();

        for row in &rows {
            if row
                .get("did")
                .is_some_and(|v| crate::models::id(v) != binding.device.control_did())
                || binding.owner.is_some_and(|o| {
                    row.get("uid")
                        .is_some_and(|v| crate::models::id(v) != o)
                })
                || row
                    .get("key")
                    .and_then(Value::as_str)
                    .is_some_and(|k| k != ev.key && k.strip_prefix("event.") != Some(&ev.key))
                || row
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t != "event")
            {
                continue;
            }
            let Some(time) = row["time"]
                .as_u64()
                .filter(|&t| t >= range_start_ts && t <= cursor && t <= end)
            else {
                continue;
            };
            if page > 0 && time == cursor {
                let sig = row["value"].to_string();
                if let Some(remaining) = prev_boundary.get_mut(&sig) {
                    if *remaining > 0 {
                        *remaining -= 1;
                        continue;
                    }
                }
            }
            page_min_time = Some(page_min_time.map_or(time, |m| m.min(time)));
            let Some(date) = i64::try_from(time)
                .ok()
                .and_then(|t| Local.timestamp_opt(t, 0).single())
                .map(|t| t.date_naive())
                .filter(|&d| d >= range_start_date && d <= window.effective_end)
            else {
                continue;
            };
            match extract_event_value(&row["value"], ev).map(|v| v / binding.divisor) {
                Some(litres) if litres.is_finite() => {
                    earliest_date = Some(earliest_date.map_or(date, |m| m.min(date)));
                    if !corrupt.contains(&date) {
                        *totals.entry(date).or_insert(0.0) += litres;
                    }
                }
                _ => {
                    corrupt.insert(date);
                    totals.remove(&date);
                }
            }
        }

        if !full {
            break;
        }
        let Some(min_time) = page_min_time else {
            truncated = true;
            break;
        };
        cutoff_date = i64::try_from(min_time)
            .ok()
            .and_then(|t| Local.timestamp_opt(t, 0).single())
            .map(|t| t.date_naive());
        if page + 1 == max_pages
            || min_time <= range_start_ts
            || !seen_cursors.insert(min_time)
        {
            truncated = min_time > range_start_ts;
            break;
        }
        for row in &rows {
            if row["time"].as_u64() == Some(min_time) {
                *next_boundary.entry(row["value"].to_string()).or_insert(0) += 1;
            }
        }
        prev_boundary = next_boundary;
        cursor = min_time;
    }

    let mut days: BTreeMap<NaiveDate, Option<f64>> = BTreeMap::new();
    for (&date, &val) in &totals {
        days.insert(date, Some(val));
    }
    for &date in &corrupt {
        days.insert(date, None);
    }
    let mut cur_complete = true;
    let mut final_prev_covered = prev_covered;
    if truncated {
        let cut = cutoff_date.unwrap_or(window.effective_end);
        days.retain(|&d, _| d > cut);
        if cut >= window.cur_start {
            cur_complete = false;
        }
        if cut >= window.prev_start {
            final_prev_covered = false;
        }
    }
    if let Some(first) = earliest_date {
        let start_fill = if truncated {
            cutoff_date
                .and_then(|c| c.succ_opt())
                .unwrap_or(window.effective_end)
        } else {
            first
        };
        let mut d = start_fill;
        while d <= window.effective_end {
            if !corrupt.contains(&d) {
                days.entry(d).or_insert(Some(0.0));
            }
            let Some(next) = d.succ_opt() else { break };
            d = next;
        }
    }
    Ok(ChannelSeries {
        days,
        prev_covered: final_prev_covered,
        cur_complete,
    })
}

async fn read_binding_detail(
    binding: &Binding<'_>,
    cloud: &Cloud,
    window: &DetailWindow,
    deadline: tokio::time::Instant,
) -> Result<ChannelSeries> {
    let has_any = |series: &ChannelSeries| series.days.values().any(Option::is_some);
    let primary = read_binding_stat(binding, cloud, window, &binding.key).await;
    match &primary {
        Ok(series) if has_any(series) => return Ok(ChannelSeries {
            days: series.days.clone(),
            prev_covered: series.prev_covered,
            cur_complete: series.cur_complete,
        }),
        Err(e) if !fallback_stat_error(e) => return Err(e.clone()),
        _ => {}
    }
    if let Some(alt) = &binding.alt_stat_key {
        if tokio::time::Instant::now() < deadline {
            match read_binding_stat(binding, cloud, window, alt).await {
                Ok(series) if has_any(&series) => return Ok(series),
                Err(e) if !fallback_stat_error(&e) => return Err(e),
                _ => {}
            }
        }
    }
    if let Some(ev) = &binding.event {
        if tokio::time::Instant::now() < deadline {
            match read_binding_events(binding, cloud, window, ev, deadline).await {
                Ok(series) if has_any(&series) => return Ok(series),
                Ok(series) if primary.is_ok() => return Ok(series),
                Ok(_) => return primary,
                Err(e) if halt(&e) || !binding.optional => return Err(e),
                Err(_) if primary.is_ok() => return primary,
                Err(e) => return Err(e),
            }
        }
    }
    primary
}

fn empty_detail(
    home_id: String,
    generation: u64,
    kind: DetailKind,
    window: &DetailWindow,
) -> DetailReport {
    DetailReport {
        home_id,
        generation,
        kind,
        period: window.period,
        start_date: window.cur_start.to_string(),
        end_date: window.cur_end.to_string(),
        anchor_date: window.anchor_date.to_string(),
        has_previous: window.has_previous,
        has_next: window.has_next,
        source: Source::Devices,
        dates: window.dates.iter().map(NaiveDate::to_string).collect(),
        values: vec![None; window.dates.len()],
        total: None,
        average: None,
        previous_average: None,
        delta_average: None,
        devices: vec![],
        incomplete: false,
        retryable: false,
    }
}

pub async fn load_detail<F: Future<Output = Result<()>>>(
    cloud: &Cloud,
    home: &Home,
    generation: u64,
    devices: &[Device],
    specs: &SpecRepository,
    kind: DetailKind,
    period: DetailPeriod,
    anchor_date: Option<String>,
    check: impl Fn() -> F,
) -> Result<DetailReport> {
    let today = Local::now().date_naive();
    load_detail_at(
        cloud,
        home,
        generation,
        devices,
        specs,
        kind,
        period,
        anchor_date.as_deref(),
        today,
        check,
    )
    .await
}

pub(super) async fn load_detail_at<F: Future<Output = Result<()>>>(
    cloud: &Cloud,
    home: &Home,
    generation: u64,
    devices: &[Device],
    specs: &SpecRepository,
    kind: DetailKind,
    period: DetailPeriod,
    anchor_date: Option<&str>,
    today: NaiveDate,
    check: impl Fn() -> F,
) -> Result<DetailReport> {
    let window = DetailWindow::build(period, anchor_date, today)?;
    let mut report = empty_detail(home.id.clone(), generation, kind, &window);
    let mut seen = HashSet::new();
    let members: Vec<_> = devices
        .iter()
        .filter(|d| eligible(d) && seen.insert(d.control_did()))
        .collect();
    if home.virtual_shared || home.id == crate::models::SHARED_DEVICES_HOME_ID || members.is_empty()
    {
        return Ok(report);
    }

    let metric = match kind {
        DetailKind::Energy => Metric::Electricity,
        DetailKind::Water => Metric::Water,
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    let mut stopped = false;
    let mut refused = false;

    let mut candidates: Vec<_> = members
        .into_iter()
        .filter(|d| match metric {
            Metric::Electricity => {
                outlet(d)
                    || appliance(&d.model).is_some_and(|a| a.electricity_id.is_some())
                    || probes::candidate(d)
            }
            Metric::Water => appliance(&d.model).is_some() || probes::wants_water(d),
        })
        .collect();
    candidates.sort_by_key(|d| appliance(&d.model).is_none() && !outlet(d));
    let raw = super::super::metadata::descriptions(
        &candidates,
        specs,
        &check,
        deadline - Duration::from_secs(6),
        |_| !stopped,
    )
    .await?;

    let mut bindings = Vec::new();
    for d in candidates {
        let profile = appliance(&d.model);
        let raw_doc = raw.get(d.did.as_str()).map(|r| r.as_ref());
        let Some(panel) = raw_doc.and_then(|r| crate::spec::parse_panel(d, r).ok()) else {
            report.incomplete = true;
            if metric == Metric::Electricity
                && (outlet(d) || profile.as_ref().is_some_and(|p| p.electricity_id.is_some()))
                || metric == Metric::Water && profile.is_some()
            {
                report.retryable = true;
            }
            continue;
        };
        let mut resolved;
        let target = if d.spec_type.is_none() {
            resolved = d.clone();
            resolved.spec_type = panel.spec_type.clone();
            &resolved
        } else {
            d
        };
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
            let cat = category(target);
            let owner = d.history_owner(Some(&home.owner_id));
            for (key, divisor) in keys {
                let alt_stat_key = if metric == Metric::Water {
                    alt_water_stat_key(&key, cat, optional)
                } else {
                    None
                };
                let event = if metric == Metric::Water {
                    usage_event(&panel, &key)
                } else {
                    None
                };
                bindings.push(Binding {
                    device: d,
                    owner,
                    metric,
                    key,
                    alt_stat_key,
                    event,
                    divisor,
                    optional,
                    upstream: cat == Some("electronic-valve"),
                });
            }
        }
    }

    if metric == Metric::Electricity {
        let sole_meter = bindings.len() == 1;
        bindings.retain(|b| !b.upstream || sole_meter);
    }
    bindings.sort_by_key(|b| b.optional);

    let mut readings = Vec::with_capacity(bindings.len());
    for batch in bindings.chunks(3) {
        check().await?;
        let window_ref = &window;
        let read = |index: usize| async move {
            let binding = batch.get(index)?;
            if stopped || tokio::time::Instant::now() >= deadline {
                return None;
            }
            Some(
                tokio::time::timeout_at(
                    deadline,
                    Box::pin(read_binding_detail(binding, cloud, window_ref, deadline)),
                )
                .await,
            )
        };
        let (a, b, c) = tokio::join!(read(0), read(1), read(2));
        for result in [a, b, c].into_iter().take(batch.len()) {
            let channel = match result {
                Some(Ok(Ok(series))) => Some(series),
                other => {
                    report.incomplete = true;
                    if let Some(Ok(Err(e))) = other {
                        if e.kind == "authExpired" {
                            return Err(e);
                        }
                        report.retryable |= e.retryable;
                        refused |= halt(&e);
                        stopped |= refused;
                    } else {
                        report.retryable |= !stopped;
                        stopped = true;
                    }
                    None
                }
            };
            readings.push(channel);
        }
    }
    check().await?;

    let mut cur_totals: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    let mut prev_totals: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    let mut compare_safe = !report.incomplete;
    let mut device_rows = Vec::new();
    let mut readings_iter = readings.into_iter();

    for group in bindings.chunk_by(|a, b| a.device.did == b.device.did && a.metric == b.metric) {
        let first = &group[0];
        let mut combined: Option<BTreeMap<NaiveDate, Option<f64>>> = None;
        let mut group_failed = false;
        let mut group_prev_covered = true;
        let mut group_cur_complete = true;

        for response in readings_iter.by_ref().take(group.len()) {
            let Some(series) = response else {
                group_failed = true;
                group_prev_covered = false;
                group_cur_complete = false;
                continue;
            };
            group_prev_covered &= series.prev_covered;
            group_cur_complete &= series.cur_complete;
            match &mut combined {
                None => combined = Some(series.days),
                Some(acc) => {
                    let all_dates: HashSet<NaiveDate> = acc
                        .keys()
                        .chain(series.days.keys())
                        .copied()
                        .collect();
                    for date in all_dates {
                        let next = acc
                            .get(&date)
                            .copied()
                            .flatten()
                            .zip(series.days.get(&date).copied().flatten())
                            .map(|(a, b)| a + b)
                            .filter(|v| v.is_finite());
                        acc.insert(date, next);
                    }
                }
            }
        }
        if group_failed {
            compare_safe = false;
            continue;
        }
        let Some(days) = combined else { continue };
        let any_data = days.values().any(Option::is_some);
        if !any_data {
            continue;
        }
        if !group_prev_covered || !group_cur_complete {
            compare_safe = false;
        }

        let mut dev_total = 0.0;
        let mut dev_days = 0usize;
        for (&date, &val) in &days {
            let Some(amount) = val.filter(|v| v.is_finite() && *v >= 0.0) else {
                continue;
            };
            if date >= window.cur_start && date <= window.effective_end {
                *cur_totals.entry(date).or_insert(0.0) += amount;
                dev_total += amount;
                dev_days += 1;
            } else if date >= window.prev_start && date <= window.prev_end {
                *prev_totals.entry(date).or_insert(0.0) += amount;
            }
        }
        if dev_days > 0 && dev_total.is_finite() {
            device_rows.push(DeviceUsage {
                did: first.device.did.clone(),
                total: dev_total,
                days: dev_days,
            });
        }
    }

    // If no local device bindings produced electricity readings for the current
    // week, fall back to the verified household chart so cloud-only energy homes
    // still display their chart honestly (with an empty per-device ranking).
    if kind == DetailKind::Energy
        && device_rows.is_empty()
        && cur_totals.is_empty()
        && period == DetailPeriod::Week
        && window.cur_end == today
        && !stopped
    {
        if let (Ok(id), Ok(owner)) = (home.id.parse::<u64>(), home.owner_id.parse::<u64>()) {
            if id > 0 && owner > 0 && tokio::time::Instant::now() < deadline {
                check().await?;
                if let Ok(Ok(data)) = tokio::time::timeout_at(
                    deadline,
                    cloud.request(
                        MODULES_PATH,
                        json!({"home_id":id,"owner_id":owner,"modules":["energy"],"version":"11.6"}),
                    ),
                )
                .await
                {
                    if enabled(&data) {
                        check().await?;
                        if let Ok(Ok(chart)) = tokio::time::timeout_at(
                            deadline,
                            cloud.request(ENERGY_PATH, json!({"home_id":id,"owner_uid":owner})),
                        )
                        .await
                        {
                            let cal = Calendar::new(today)?;
                            if let Some(series) = cal.household(&chart) {
                                let cal_dates: Vec<NaiveDate> = (0..8)
                                    .rev()
                                    .map(|i| today - Days::new(i))
                                    .collect();
                                for (date, val) in cal_dates.into_iter().zip(series.values) {
                                    if date >= window.cur_start && date <= window.effective_end {
                                        if let Some(v) = val.filter(|v| v.is_finite() && *v >= 0.0) {
                                            cur_totals.insert(date, v);
                                        }
                                    }
                                }
                                report.source = Source::Household;
                                compare_safe = false;
                            }
                        }
                    }
                }
            }
        }
    }

    device_rows.sort_by(|a, b| b.total.total_cmp(&a.total).then_with(|| a.did.cmp(&b.did)));
    report.devices = device_rows;

    let mut values = Vec::with_capacity(window.dates.len());
    let mut sum = 0.0;
    let mut valid_days = 0usize;
    for &date in &window.dates {
        if date > today {
            values.push(None);
        } else if let Some(&v) = cur_totals.get(&date) {
            let clean = v.is_finite().then_some(v);
            if let Some(amount) = clean {
                sum += amount;
                valid_days += 1;
            }
            values.push(clean);
        } else {
            values.push(None);
        }
    }
    report.values = values;
    if valid_days > 0 && sum.is_finite() {
        report.total = Some(sum);
        report.average = Some(sum / valid_days as f64);
    }

    if compare_safe && !prev_totals.is_empty() {
        let prev_sum: f64 = prev_totals.values().copied().sum();
        let prev_avg = prev_sum / prev_totals.len() as f64;
        if prev_avg.is_finite() {
            report.previous_average = Some(prev_avg);
            if let Some(cur_avg) = report.average {
                let delta = cur_avg - prev_avg;
                if delta.is_finite() {
                    report.delta_average = Some(delta);
                }
            }
        }
    }
    report.retryable &= !refused;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home_scenes::usage::tests::{current, device, home, mock, specs};
    use chrono::NaiveDate;

    #[test]
    fn detail_window_validates_week_and_month_bounds() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        let w = DetailWindow::build(DetailPeriod::Week, None, today).unwrap();
        assert_eq!(w.cur_start.to_string(), "2026-12-19");
        assert_eq!(w.cur_end.to_string(), "2026-12-25");
        assert_eq!(w.prev_start.to_string(), "2026-12-12");
        assert_eq!(w.prev_end.to_string(), "2026-12-18");
        assert_eq!(w.dates.len(), 7);
        assert!(w.has_previous);
        assert!(!w.has_next);

        let m = DetailWindow::build(DetailPeriod::Month, None, today).unwrap();
        assert_eq!(m.cur_start.to_string(), "2026-12-01");
        assert_eq!(m.cur_end.to_string(), "2026-12-31");
        assert_eq!(m.effective_end.to_string(), "2026-12-25");
        assert_eq!(m.prev_start.to_string(), "2026-11-01");
        assert_eq!(m.prev_end.to_string(), "2026-11-30");
        assert_eq!(m.dates.len(), 31);
        assert!(m.has_previous);
        assert!(!m.has_next);

        let past_m = DetailWindow::build(DetailPeriod::Month, Some("2026-11-15"), today).unwrap();
        assert_eq!(past_m.cur_start.to_string(), "2026-11-01");
        assert_eq!(past_m.cur_end.to_string(), "2026-11-30");
        assert_eq!(past_m.effective_end.to_string(), "2026-11-30");
        assert!(past_m.has_next);

        // Future and >1y old dates are rejected.
        assert!(DetailWindow::build(DetailPeriod::Week, Some("2026-12-26"), today).is_err());
        assert!(DetailWindow::build(DetailPeriod::Month, Some("2027-01-01"), today).is_err());
        assert!(DetailWindow::build(DetailPeriod::Week, Some("2025-12-24"), today).is_err());
    }

    #[tokio::test]
    async fn detail_energy_ranks_devices_and_computes_month_comparison() {
        let data: Value =
            serde_json::from_str(include_str!("../../fixtures/outlet-power-models.json")).unwrap();
        let raw = &data
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["model"] == "xiaomi.plug.04")
            .unwrap()["instance"];
        let mut dev_a = device("xiaomi.plug.04", raw["type"].as_str().unwrap());
        dev_a.did = "plug-a".into();
        let mut dev_b = dev_a.clone();
        dev_b.did = "plug-b".into();
        let repo = specs(raw.clone()).await;
        let divisor = energy::daily_binding(&dev_a, &repo.panel(&dev_a).await.unwrap())
            .unwrap()
            .1;
        let today = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        let ts = |y, m, d| {
            local_day_start(NaiveDate::from_ymd_opt(y, m, d).unwrap()).unwrap()
        };
        let cloud = mock(move |path, body| {
            assert_eq!(path, "/v2/user/statistics");
            assert_eq!(body["data_type"], "stat_day_v3");
            let val = |kwh: f64| format!("[{}]", kwh * divisor);
            let rows = if body["did"] == "plug-a" {
                vec![
                    json!({"time": ts(2026, 11, 20), "value": val(2.0)}),
                    json!({"time": ts(2026, 12, 1), "value": val(5.0)}),
                    json!({"time": ts(2026, 12, 2), "value": val(3.0)}),
                ]
            } else {
                vec![
                    json!({"time": ts(2026, 11, 20), "value": val(1.0)}),
                    json!({"time": ts(2026, 12, 1), "value": val(1.0)}),
                    json!({"time": ts(2026, 12, 2), "value": val(1.0)}),
                ]
            };
            Ok(Value::Array(rows))
        });

        let report = load_detail_at(
            &cloud,
            &home(),
            3,
            &[dev_b, dev_a],
            &repo,
            DetailKind::Energy,
            DetailPeriod::Month,
            None,
            today,
            current,
        )
        .await
        .unwrap();

        assert_eq!(report.dates.len(), 31);
        assert_eq!(report.values[0], Some(6.0));
        assert_eq!(report.values[1], Some(4.0));
        assert_eq!(report.values[25], None); // future day 12/26 stays None
        assert_eq!(report.total, Some(10.0));
        assert_eq!(report.average, Some(5.0));
        assert_eq!(report.previous_average, Some(3.0));
        assert_eq!(report.delta_average, Some(2.0));
        assert_eq!(
            report.devices,
            vec![
                DeviceUsage { did: "plug-a".into(), total: 8.0, days: 2 },
                DeviceUsage { did: "plug-b".into(), total: 2.0, days: 2 },
            ]
        );
    }

    #[tokio::test]
    async fn detail_water_event_fallback_ranks_purifier_and_converts_ml_to_litres() {
        let raw = json!({
            "type": "urn:miot-spec-v2:device:water-purifier:0000A013:xiaomi-lx32:1",
            "services": [{
                "iid": 11,
                "type": "urn:miot-spec-v2:service:water-use-details:00007899:xiaomi-lx32:1",
                "properties": [{
                    "iid": 1,
                    "type": "urn:miot-spec-v2:property:pure-water-output:00000001:xiaomi-lx32:1",
                    "format": "uint32",
                    "access": ["read", "notify"],
                    "unit": "mL",
                    "value-range": [0, 65535, 1]
                }],
                "events": [{
                    "iid": 1,
                    "type": "urn:miot-spec-v2:event:water-production-completed:00005001:xiaomi-lx32:1",
                    "arguments": [1]
                }]
            }]
        });
        let mut pur = device("xiaomi.waterpuri.lx32", raw["type"].as_str().unwrap());
        pur.did = "pur-1".into();
        let repo = specs(raw).await;
        let today = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        let t_cur = local_day_start(NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()).unwrap() + 3600;
        let t_prev = local_day_start(NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()).unwrap() + 3600;
        let cloud = mock(move |path, body| match path {
            "/v2/user/statistics" => Ok(Value::Array(vec![])),
            "/user/get_user_device_data" => {
                assert_eq!(body["type"], "event");
                assert_eq!(body["key"], "11.1");
                Ok(json!([
                    {"did": "pur-1", "type": "event", "key": "event.11.1", "time": t_cur, "value": "[{\"piid\":1,\"value\":2500}]"},
                    {"did": "pur-1", "type": "event", "key": "event.11.1", "time": t_cur + 60, "value": "[{\"piid\":1,\"value\":1500}]"},
                    {"did": "pur-1", "type": "event", "key": "event.11.1", "time": t_prev, "value": "[{\"piid\":1,\"value\":2000}]"}
                ]))
            }
            _ => panic!("unexpected path {path}"),
        });

        let report = load_detail_at(
            &cloud,
            &home(),
            5,
            &[pur],
            &repo,
            DetailKind::Water,
            DetailPeriod::Week,
            None,
            today,
            current,
        )
        .await
        .unwrap();

        assert_eq!(report.dates.len(), 7);
        assert_eq!(report.values[0], Some(0.0)); // 12/19..12/23 filled 0L since earliest event was 12/15
        assert_eq!(report.values[5], Some(4.0)); // 12/24: 4000mL = 4L
        assert_eq!(report.values[6], Some(0.0)); // 12/25: filled 0L after earliest event
        assert_eq!(report.total, Some(4.0));
        assert!((report.average.unwrap() - 4.0 / 7.0).abs() < 1e-9);
        assert_eq!(report.devices, vec![DeviceUsage { did: "pur-1".into(), total: 4.0, days: 7 }]);
    }
}
