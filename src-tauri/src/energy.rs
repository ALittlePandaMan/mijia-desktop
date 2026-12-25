//! Read-only electricity statistics.
use crate::{
    cloud::Cloud,
    error::{AppError, Result},
    models::{
        epoch_secs, id, Device, DevicePanel, EnergyPeriod, EnergyPoint, EnergyReport,
        EnergySelection, EnergySummary,
    },
};
use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, TimeZone};
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) mod meter;
use meter::property as meter_property;

pub fn supported(device: &Device, panel: &DevicePanel) -> bool {
    device.did == panel.did
        && device.model == panel.model
        && device.spec_type.as_ref().is_none_or(|spec| Some(spec) == panel.spec_type.as_ref())
        && panel.unsupported_reason.is_none()
        && device.split_route.is_none()
        && device.control_service_id.is_none()
        && panel.route_did.is_none()
        && panel.spec_type.as_deref().is_some_and(|t| {
            t.starts_with("urn:miot-spec-v2:device:outlet:")
                || (device.model == "lumi.acpartner.mcn02"
                    && t.starts_with("urn:miot-spec-v2:device:air-conditioner:"))
        })
        && scale(device, panel).is_some()
        && (device.model != "lumi.acpartner.mcn02" || meter_property(panel, "electric-power")
            .is_some_and(|p| p.unit.as_deref() == Some("watt")))
}

fn climate_counter<'a>(device: &Device, panel: &'a DevicePanel) -> Option<&'a crate::models::Property> {
    let spec = match device.model.as_str() {
        "xiaomi.airc.h39h00" => "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h39h00:2",
        "xiaomi.airc.rr1r00" => "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3",
        _ => return None,
    };
    if device.did != panel.did || device.model != panel.model || device.split_route.is_some()
        || device.control_service_id.is_some() || panel.route_did.is_some() || panel.unsupported_reason.is_some()
        || device.spec_type.as_deref().is_some_and(|urn| urn != spec)
        || panel.spec_type.as_deref() != Some(spec)
    {
        return None;
    }
    meter_property(panel, "power-consumption").filter(|prop| {
        (prop.siid, prop.piid) == (20, 1)
            && prop.format == "float"
            && matches!(prop.unit.as_deref(), Some("kWh" | "kilowatt-hour"))
    })
}
fn scale(device: &Device, panel: &DevicePanel) -> Option<f64> {
    if device.model == "lumi.acpartner.mcn02" {
        return Some(1000.0);
    }
    let prop = meter_property(panel, "power-consumption")?;
    // APK standard plugin 14846: these model rules precede declared units.
    // qmi.psv3 uses that plugin's default (unscaled) statistic, confirmed by
    // live daily rows. This is not a conversion of its unitless live counter.
    meter::statistics_divisor(panel, prop)
}

fn statistics_key(device: &Device, prop: &crate::models::Property) -> String {
    // This prefix is part of the verified vendor contract, not UI input.
    let prefix = if device.model == "chuangmi.plug.212a01" {
        "prop."
    } else {
        ""
    };
    format!("{prefix}{}.{}", prop.siid, prop.piid)
}

// Some strips, relays and appliances expose the same standard meter service.
// Require an unambiguous energy unit shared by the property and daily statistic.
pub(crate) fn standard_daily_binding(device: &Device, panel: &DevicePanel) -> Option<(String, f64)> {
    if device.spec_type.is_none()
        || device.did != panel.did
        || device.model != panel.model
        || device.spec_type != panel.spec_type
        || device.split_route.is_some()
        || device.control_service_id.is_some()
        || device.unsupported_reason.is_some()
        || panel.route_did.is_some()
        || panel.unsupported_reason.is_some()
    {
        return None;
    }
    let p = meter_property(panel, "power-consumption")?;
    let service = panel.services.iter().find(|s| s.siid == p.siid)?;
    if service.name != "power-consumption" {
        return None;
    }
    let declared = match p.unit.as_deref()? {
        "kWh" | "kilowatt-hour" => 1.,
        "Wh" | "watt-hour" => 1000.,
        _ => return None,
    };
    let conversion = meter::display(panel, p)??;
    if conversion.unit != "kWh"
        || conversion.divisor != declared
        || meter::statistics_divisor(panel, p)? != declared
    {
        return None;
    }
    Some((statistics_key(device, p), declared))
}

/// Same verified daily contract as the detail page, without monthly or switch queries.
pub(crate) fn daily_binding(device: &Device, panel: &DevicePanel) -> Option<(String, f64)> {
    if !supported(device, panel) {
        return None;
    }
    let key = if device.model == "lumi.acpartner.mcn02" {
        "powerCost".into()
    } else {
        statistics_key(device, meter_property(panel, "power-consumption")?)
    };
    Some((key, scale(device, panel)?))
}

struct Window {
    start: u64,
    end: u64,
    limit: u32,
    monthly: bool,
}
fn window<T: TimeZone>(selection: &EnergySelection, now: &DateTime<T>) -> Result<Window> {
    let invalid = || AppError::invalid("请选择最近一年内的有效统计日期。");
    let selected = NaiveDate::parse_from_str(&selection.date, "%Y-%m-%d").map_err(|_| invalid())?;
    if selected.format("%Y-%m-%d").to_string() != selection.date {
        return Err(invalid());
    }
    let today = now.date_naive();
    let min = today
        .with_year(today.year() - 1)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(today.year() - 1, 3, 1).unwrap());
    let month = selected.with_day(1).ok_or_else(invalid)?;
    let last = month
        .checked_add_months(Months::new(1))
        .and_then(|date| date.pred_opt())
        .ok_or_else(invalid)?;
    let (first, last, limit, monthly) = match selection.period {
        EnergyPeriod::Week if selected >= min && selected <= today => (
            selected
                .checked_sub_days(Days::new(6))
                .ok_or_else(invalid)?,
            selected,
            7,
            false,
        ),
        EnergyPeriod::Month if last >= min && month <= today => {
            if month == today.with_day(1).ok_or_else(invalid)? && today != last {
                (
                    today.checked_sub_days(Days::new(29)).ok_or_else(invalid)?,
                    today,
                    30,
                    false,
                )
            } else {
                (month, last, last.day(), false)
            }
        }
        EnergyPeriod::Year if selected == today => (
            today
                .with_day(1)
                .and_then(|date| date.checked_sub_months(Months::new(11)))
                .ok_or_else(invalid)?,
            today,
            12,
            true,
        ),
        EnergyPeriod::CurrentMonth if selected == month && today.with_day(1) == Some(month) => {
            (month, today, 1, true)
        }
        _ => return Err(invalid()),
    };
    let local = |date: NaiveDate, end: bool| -> Result<u64> {
        let at = if end {
            date.and_hms_opt(23, 59, 59)
        } else {
            date.and_hms_opt(0, 0, 0)
        }
        .ok_or_else(invalid)?;
        now.timezone()
            .from_local_datetime(&at)
            .earliest()
            .and_then(|dt| u64::try_from(dt.timestamp()).ok())
            .ok_or_else(invalid)
    };
    Ok(Window {
        start: local(first, false)?,
        end: local(last, true)?,
        limit,
        monthly,
    })
}

pub fn validate(selection: &EnergySelection) -> Result<()> {
    window(selection, &Local::now()).map(|_| ())
}

fn points(rows: &[Value], window: &Window, scale: f64) -> (Vec<EnergyPoint>, bool) {
    let mut map = BTreeMap::new();
    let mut complete = true;
    for row in rows {
        let point = (|| {
            let time = row["time"]
                .as_u64()
                .filter(|time| *time >= window.start && *time <= window.end)?;
            let value = row["value"].as_str().filter(|value| value.len() < 4096)?;
            let value: Value = serde_json::from_str(value).ok()?;
            let values = value.as_array().filter(|values| values.len() == 1)?;
            let value = values[0].as_f64().filter(|v| v.is_finite() && *v >= 0.0)? / scale;
            let date = Local.timestamp_opt(i64::try_from(time).ok()?, 0).single()?.date_naive();
            let period = if window.monthly { date.with_day(1)? } else { date };
            Some((period, EnergyPoint { time, value }))
        })();
        if let Some((period, point)) = point {
            // Identical samples count once. A conflict invalidates only its own bucket.
            let entry = map.entry(period).or_insert_with(|| Some(EnergyPoint { time: point.time, value: point.value }));
            if entry.as_ref().is_some_and(|old| old.value != point.value) {
                complete = false;
                *entry = None;
            }
        } else {
            complete = false;
        }
    }
    (map.into_values().flatten().collect(), complete)
}

fn complete_total(points: &[EnergyPoint], valid: bool, limit: u32) -> Option<f64> {
    if !valid || points.len() != limit as usize { return None; }
    let total: f64 = points.iter().map(|p| p.value).sum();
    total.is_finite().then_some(total)
}

fn monthly_total(points: &[EnergyPoint], valid: bool) -> Option<f64> {
    if !valid || points.is_empty() { return None; }
    let total: f64 = points.iter().map(|p| p.value).sum();
    total.is_finite().then_some(total)
}

fn capped_request_end(start: u64, end: u64, now_secs: u64) -> u64 {
    end.min(now_secs.saturating_add(60))
        .max(start.saturating_add(1))
}

fn summary_window<T: TimeZone>(now: &DateTime<T>) -> Result<Window> {
    let date = now.date_naive().checked_sub_days(Days::new(29)).ok_or_else(AppError::protocol)?;
    let at = |date: NaiveDate, hour, minute, second| {
        date.and_hms_opt(hour, minute, second)
            .and_then(|t| now.timezone().from_local_datetime(&t).earliest())
            .and_then(|v| u64::try_from(v.timestamp()).ok()).ok_or_else(AppError::protocol)
    };
    Ok(Window { start: at(date, 0, 0, 0)?, end: at(now.date_naive(), 23, 59, 59)?, limit: 30, monthly: false })
}

async fn load_climate_month(
    cloud: &Cloud,
    device: &Device,
    panel: &DevicePanel,
    selection: EnergySelection,
) -> Result<EnergyReport> {
    let counter = climate_counter(device, panel)
        .ok_or_else(|| AppError::invalid("此设备的月用电统计尚未核实。"))?;
    let range = window(&selection, &Local::now())?;
    let key = statistics_key(device, counter);
    let request_end = capped_request_end(range.start, range.end, epoch_secs());
    let rows = Box::pin(cloud.statistics(
        device, &key, "stat_month_v3", range.start, request_end, range.limit,
    )).await?;
    let (points, valid) = points(&rows, &range, 1.0);
    if !valid || points.len() > 1 {
        return Err(AppError::protocol());
    }
    let month = points.first().map(|point| point.value);
    Ok(EnergyReport {
        did: device.did.clone(),
        model: device.model.clone(),
        fetched_at: epoch_secs(),
        selection,
        start: range.start,
        end: range.end,
        points,
        summary: EnergySummary {
            month,
            today: None,
            yesterday: None,
            switches: None,
            switches_more: false,
            complete: month.is_some(),
        },
        complete: month.is_some(),
        error: None,
        warnings: Vec::new(),
    })
}

fn switch_count(
    rows: &[Value],
    device: &Device,
    owner: &str,
    key: &str,
    start: u64,
    end: u64,
) -> Option<(u32, bool)> {
    if rows.len() >= 1000 {
        return None;
    }
    let mut records = BTreeMap::new();
    for row in rows {
        if id(&row["did"]) != device.control_did()
            || id(&row["uid"]) != owner
            || row["key"].as_str() != Some(key)
            || row["type"].as_str() != Some("prop")
        {
            return None;
        }
        let time = row["time"]
            .as_u64()
            .filter(|time| *time >= start && *time <= end)?;
        let value: Value = serde_json::from_str(row["value"].as_str()?).ok()?;
        let value = value.as_array().filter(|v| v.len() == 1)?[0].as_bool()?;
        if records.insert(time, value).is_some_and(|old| old != value) {
            return None;
        }
    }
    // Native filterContinuousPropValueLogs counts the first row and each change.
    let mut previous = None;
    let mut count = 0;
    for value in records.values().rev() {
        if previous != Some(*value) {
            count += 1;
            previous = Some(*value);
        }
    }
    Some((count, count > 20))
}

pub async fn load(
    cloud: &Cloud,
    device: &Device,
    owner: &str,
    panel: &DevicePanel,
    selection: EnergySelection,
) -> Result<EnergyReport> {
    if selection.period == EnergyPeriod::CurrentMonth {
        return Box::pin(load_climate_month(cloud, device, panel, selection)).await;
    }
    let (key, scale) = daily_binding(device, panel).ok_or_else(|| {
        AppError::new(
            "unsupported",
            "此设备的用电统计单位或协议尚未核实。",
            false,
        )
    })?;
    let now = Local::now();
    let range = window(&selection, &now)?;
    let summary_range = summary_window(&now)?;
    let legacy = device.model == "lumi.acpartner.mcn02";
    let on = panel
        .services
        .iter()
        .filter(|s| s.name == "switch")
        .flat_map(|s| &s.properties)
        .find(|p| p.name == "on" && p.format == "bool");
    let today_start = now
        .timezone()
        .from_local_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .ok_or_else(AppError::protocol)?
        .timestamp() as u64;
    let on_key = on.map(|p| format!("{}.{}", p.siid, p.piid));
    let counts = async {
        if device.model == "cuco.plug.v3" {
            if let Some(key) = &on_key {
                return cloud
                    .history_page(device, owner, key, today_start, epoch_secs(), 1000)
                    .await
                    .map(Some);
            }
        }
        Ok(None)
    };
    let now_secs = epoch_secs();
    let range_request_end = capped_request_end(range.start, range.end, now_secs);
    let summary_request_end = capped_request_end(summary_range.start, summary_range.end, now_secs);
    let reuse_daily_for_chart =
        !range.monthly && range.start >= summary_range.start && range.end <= summary_range.end;
    let (daily, chart, counts) = tokio::join!(
        async {
            if legacy {
                cloud
                    .acpartner_statistics(
                        device,
                        false,
                        summary_range.start,
                        summary_request_end.saturating_add(86400),
                        summary_range.limit,
                    )
                    .await
            } else {
                cloud
                    .statistics(
                        device,
                        &key,
                        "stat_day_v3",
                        summary_range.start,
                        summary_request_end,
                        summary_range.limit,
                    )
                    .await
            }
        },
        async {
            if reuse_daily_for_chart {
                return Ok(None);
            }
            if legacy {
                cloud
                    .acpartner_statistics(
                        device,
                        range.monthly,
                        range.start,
                        range_request_end.saturating_add(86400),
                        range.limit,
                    )
                    .await
                    .map(Some)
            } else {
                cloud
                    .statistics(
                        device,
                        &key,
                        if range.monthly {
                            "stat_month_v3"
                        } else {
                            "stat_day_v3"
                        },
                        range.start,
                        range_request_end,
                        range.limit,
                    )
                    .await
                    .map(Some)
            }
        },
        counts
    );
    if let Some(error) = daily
        .as_ref()
        .err()
        .filter(|e| e.kind == "authExpired")
        .or_else(|| chart.as_ref().err().filter(|e| e.kind == "authExpired"))
        .or_else(|| counts.as_ref().err().filter(|e| e.kind == "authExpired"))
    {
        return Err(error.clone());
    }
    let (chart_points, complete, mut error) = match chart {
        Ok(Some(rows)) => {
            let (p, c) = points(&rows, &range, scale);
            let complete = c && p.len() == range.limit as usize;
            (p, complete, None)
        }
        Ok(None) => match &daily {
            Ok(rows) => {
                let subset: Vec<Value> = rows
                    .iter()
                    .filter(|r| {
                        r["time"]
                            .as_u64()
                            .is_none_or(|t| t >= range.start && t <= range.end)
                    })
                    .cloned()
                    .collect();
                let (p, c) = points(&subset, &range, scale);
                let complete = c && p.len() == range.limit as usize;
                (p, complete, None)
            }
            Err(err) => (Vec::new(), false, Some(err.clone())),
        },
        Err(error) => (Vec::new(), false, Some(error)),
    };
    let mut warnings = Vec::new();
    let mut summary = EnergySummary {
        today: None,
        yesterday: None,
        month: None,
        switches: None,
        switches_more: false,
        complete: false,
    };
    match daily {
        Ok(rows) => {
            let (data, valid) = points(&rows, &summary_range, scale);
            let value = |date: NaiveDate| {
                data.iter()
                    .find(|point| {
                        Local
                            .timestamp_opt(point.time as i64, 0)
                            .single()
                            .is_some_and(|time| time.date_naive() == date)
                    })
                    .map(|point| point.value)
            };
            summary.today = value(now.date_naive());
            summary.yesterday = value(now.date_naive() - Days::new(1));
            summary.month = monthly_total(&data, valid);
            summary.complete = complete_total(&data, valid, summary_range.limit).is_some();
        }
        Err(err) => {
            if error.is_none() {
                error = Some(err);
            }
        }
    }
    if let (Ok(Some(rows)), Some(key)) = (counts, on_key) {
        if let Some((count, more)) =
            switch_count(&rows, device, owner, &key, today_start, epoch_secs())
        {
            summary.switches = Some(count);
            summary.switches_more = more;
        }
    }
    if !summary.complete {
        warnings.push("近一月用电记录不完整。".into());
    }
    if device.model == "cuco.plug.v3" && summary.switches.is_none() {
        warnings.push("今日开关次数未完整取回。".into());
    }
    if !complete {
        warnings.push("当前图表未完整取回，请重试。".into());
    }
    Ok(EnergyReport {
        did: device.did.clone(),
        model: device.model.clone(),
        fetched_at: epoch_secs(),
        selection,
        start: range.start,
        end: range.end,
        points: chart_points,
        complete,
        error,
        summary,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use serde_json::json;
    #[test]
    fn vendor_scaling_requires_the_exact_readable_statistics_binding() {
        let rules: Value = serde_json::from_str(include_str!("../../src/energy-profiles.json")).unwrap();
        for b in rules["bindings"].as_array().unwrap().iter().filter(|b| b["kind"] == "statistics" || b["kind"] == "energy") {
            let Some(divisor) = rules["statistics"][b["model"].as_str().unwrap()].as_f64() else { continue };
            for spec in b["specs"].as_array().unwrap() {
                let d: Device = serde_json::from_value(json!({"did":"a","name":"fixture","model":b["model"],"online":true,"roomId":"","roomName":""})).unwrap();
                let mut panel: DevicePanel = serde_json::from_value(json!({"did":"a","model":d.model,"specType":spec,
                    "services":[{"siid":b["siid"],"name":b["service"],"description":"","actions":[],
                    "properties":[{"siid":b["siid"],"piid":b["piid"],"name":b["name"],"description":"",
                    "format":b["format"],"unit":b["unit"],"access":["read"]}]}]})).unwrap();
                assert_eq!(scale(&d,&panel),Some(divisor),"{spec}");
                panel.services[0].properties[0].piid += 1;
                assert!(!supported(&d,&panel));
            }
        }
    }
    #[test]
    fn verified_outlet_adapters_bind_actual_property_ids_and_units() {
        let mut device: Device = serde_json::from_value(json!({"did":"a","name":"outlet","model":"qmi.plug.psv3","online":true,"roomId":"r","roomName":"room"})).unwrap();
        let mut panel: DevicePanel = serde_json::from_value(json!({"did":"a","model":"qmi.plug.psv3","specType":"urn:miot-spec-v2:device:outlet:test","services":[{"siid":37,"name":"power-consumption","description":"energy","actions":[],"properties":[{"siid":37,"piid":9,"name":"power-consumption","description":"energy","format":"float","access":["read"]},{"siid":37,"piid":12,"name":"electric-power","description":"power","format":"float","access":["read"],"unit":"watt"}]}]})).unwrap();
        for (model, key) in [
            ("qmi.plug.psv3", "37.9"),
            ("cuco.plug.cp1m", "37.9"),
            ("cuco.plug.cp1md", "37.9"),
            ("cuco.plug.cp2", "37.9"),
            ("cuco.plug.cp2d", "37.9"),
            ("zimi.plug.zncz01", "37.9"),
            ("chuangmi.plug.212a01", "prop.37.9"),
        ] {
            device.model = model.into();
            panel.model = model.into();
            assert!(!supported(&device, &panel));
            assert_eq!(scale(&device, &panel), None);
            assert_eq!(
                statistics_key(&device, &panel.services[0].properties[0]),
                key
            );
        }
        device.model = "other.plug.meter".into();
        panel.model = device.model.clone();
        assert!(!supported(&device, &panel));
        for (unit, divisor) in [
            ("kWh", 1.0),
            ("kilowatt-hour", 1.0),
            ("Wh", 1000.0),
            ("watt-hour", 1000.0),
        ] {
            panel.services[0].properties[0].unit = Some(unit.into());
            assert!(supported(&device, &panel));
            assert_eq!(scale(&device, &panel), Some(divisor));
        }
        panel.services[0].properties[0].access.clear();
        assert!(!supported(&device, &panel));
        panel.services[0].properties[0].access.push("read".into());
        panel.did = "other".into();
        assert!(!supported(&device, &panel));
    }
    #[test]
    fn outlet_history_accepts_only_the_verified_statistics_property_even_without_a_watt_field() {
        let fixtures: Value = serde_json::from_str(include_str!("fixtures/outlet-power-models.json")).unwrap();
        for (model, key) in [("cuco.plug.cp1m","2.2"),("cuco.plug.cp1md","2.2"),("cuco.plug.cp2","2.2"),
            ("cuco.plug.cp2d","3.1"),("chuangmi.plug.212a01","prop.5.1"),("xiaomi.plug.04","11.1")] {
            let instance = &fixtures.as_array().unwrap().iter().find(|r|r["model"]==model).unwrap()["instance"];
            let mut d: Device = serde_json::from_value(json!({"did":"fixture","model":model,"name":"fixture",
                "specType":instance["type"],"online":true,"roomId":"","roomName":""})).unwrap();
            let mut panel = crate::spec::parse_panel(&d,instance).unwrap();
            for s in &mut panel.services { s.properties.retain(|p| p.name == "power-consumption"); }
            assert!(supported(&d,&panel),"{model}");
            assert_eq!(statistics_key(&d,meter_property(&panel,"power-consumption").unwrap()),key);
            let original=d.spec_type.replace("urn:miot-spec-v2:device:outlet:other".into());
            assert!(!supported(&d,&panel));
            d.spec_type=original;
            d.control_service_id=Some(2);
            assert!(!supported(&d,&panel));
        }
    }

    fn now() -> DateTime<FixedOffset> {
        FixedOffset::east_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 10, 26, 20, 0, 0)
            .unwrap()
    }
    fn selection(period: EnergyPeriod, date: &str) -> EnergySelection {
        EnergySelection {
            period,
            date: date.into(),
        }
    }
    #[test]
    fn current_month_starts_at_local_calendar_boundary() {
        let now = now();
        let month = window(&selection(EnergyPeriod::CurrentMonth, "2026-10-01"), &now).unwrap();
        let tz = now.timezone();
        assert_eq!(month.start as i64, tz.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap().timestamp());
        assert_eq!(month.end as i64, tz.with_ymd_and_hms(2026, 10, 26, 23, 59, 59).unwrap().timestamp());
        assert!(month.monthly);
        assert_eq!(month.limit, 1);
        assert!(window(&selection(EnergyPeriod::CurrentMonth, "2026-09-01"), &now).is_err());
        assert!(window(&selection(EnergyPeriod::CurrentMonth, "2026-10-26"), &now).is_err());
    }

    #[tokio::test]
    async fn climate_month_reads_only_the_bound_counter_statistics() {
        let mut device: Device = serde_json::from_value(json!({
            "did": "fixture", "name": "AC", "model": "xiaomi.airc.h39h00",
            "online": true, "roomId": "room", "roomName": "Room"
        })).unwrap();
        let mut panel: DevicePanel = serde_json::from_value(json!({
            "did": "fixture", "model": device.model,
            "specType": "urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h39h00:2",
            "services": [{"siid": 20, "name": "power-consumption", "description": "Energy", "actions": [],
                "properties": [{"siid": 20, "piid": 1, "name": "power-consumption", "description": "Energy",
                    "format": "float", "unit": "kWh", "access": ["read"], "code": 0, "value": 57.28}]}]
        })).unwrap();
        assert!(!supported(&device, &panel));
        assert!(climate_counter(&device, &panel).is_some());
        panel.route_did = Some("other".into());
        assert!(climate_counter(&device, &panel).is_none());
        panel.route_did = None;
        device.model = "xiaomi.airc.rr1r00".into();
        panel.model = device.model.clone();
        panel.spec_type = Some("urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3".into());
        let date = Local::now().with_day(1).unwrap().format("%Y-%m-%d").to_string();
        let selection = selection(EnergyPeriod::CurrentMonth, &date);
        for (encoded, amount) in [(Some("[6.82]"), Some(6.82)), (Some("[0]"), Some(0.0)), (None, None)] {
            let cloud = Cloud::new(crate::auth::Credentials {
                user_id: "0".into(), security: "AAAAAAAAAAAAAAAAAAAAAA==".into(),
                service_token: "fixture".into(), region: "cn".into(), device_id: "fixture".into(),
                service_id: "mijia".into(), c_user_id: "fixture".into(),
            }).unwrap().with_test_request(move |path, data| {
                assert_eq!(path, "/v2/user/statistics");
                let data = data.unwrap();
                assert_eq!(data["did"], "fixture");
                assert_eq!(data["key"], "20.1");
                assert_eq!(data["data_type"], "stat_month_v3");
                assert_eq!(data["limit"], 1);
                Ok(encoded.map_or_else(|| json!([]), |value| json!([{"time": data["time_start"], "value": value}])))
            });
            let report = load(&cloud, &device, "fixture-owner", &panel, selection.clone()).await.unwrap();
            assert_eq!(report.summary.month, amount);
            assert_eq!(report.complete, amount.is_some());
            assert!(report.summary.today.is_none());
        }
        panel.services[0].properties[0].piid = 2;
        assert!(climate_counter(&device, &panel).is_none());
    }

    #[test]
    fn calendar_periods_and_validation_match_native_statistics() {
        let now = now();
        let month = window(&selection(EnergyPeriod::Month, "2026-10-01"), &now).unwrap();
        assert_eq!(month.limit, 30);
        let start = now.timezone().timestamp_opt(month.start as i64, 0).unwrap();
        assert_eq!(
            start.date_naive(),
            NaiveDate::from_ymd_opt(2026, 9, 27).unwrap()
        );
        let year = window(&selection(EnergyPeriod::Year, "2026-10-26"), &now).unwrap();
        assert_eq!(year.limit, 12);
        assert!(year.monthly);
        assert_eq!(
            now.timezone()
                .timestamp_opt(year.start as i64, 0)
                .unwrap()
                .date_naive(),
            NaiveDate::from_ymd_opt(2025, 11, 1).unwrap()
        );
        for date in ["2026-10-27", "2025-10-25", "2026-02-30", "2026-1-01"] {
            assert!(window(&selection(EnergyPeriod::Week, date), &now).is_err());
        }
        let leap = window(
            &selection(EnergyPeriod::Month, "2024-02-01"),
            &FixedOffset::east_opt(0)
                .unwrap()
                .with_ymd_and_hms(2024, 3, 1, 0, 0, 0)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(leap.limit, 29);
        let month_end = now
            .timezone()
            .with_ymd_and_hms(2026, 10, 31, 20, 0, 0)
            .unwrap();
        assert_eq!(
            window(&selection(EnergyPeriod::Month, "2026-10-31"), &month_end)
                .unwrap()
                .limit,
            31
        );
    }
    #[test]
    fn statistics_are_numeric_arrays_with_scale_and_missing_preserved() {
        let range = Window {
            start: 100,
            end: 86500,
            limit: 7,
            monthly: false,
        };
        let (points, valid) = points(
            &[
                json!({"time":101,"value":"[0]"}),
                json!({"time":86499,"value":"[13]"}),
                json!({"time":103,"value":"[-1]"}),
                json!({"time":86501,"value":"[5]"}),
                json!({"time":104,"value":"[1,2]"}),
            ],
            &range,
            100.0,
        );
        assert!(!valid);
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].value, 0.0);
        assert_eq!(points[1].value, 0.13);
    }
    #[test]
    fn missing_or_conflicting_days_never_become_a_monthly_total() {
        let range = Window { start: 100, end: 86500, limit: 2, monthly: false };
        let mut rows = vec![json!({"time":100,"value":"[0]"}), json!({"time":101,"value":"[0]"})];
        let (data, valid) = points(&rows, &range, 1.);
        assert_eq!(complete_total(&data, valid, range.limit), None);
        rows.push(json!({"time":86500,"value":"[2]"}));
        let (data, valid) = points(&rows, &range, 1.);
        assert_eq!(complete_total(&data, valid, range.limit), Some(2.));
        rows.push(json!({"time":102,"value":"[3]"}));
        let (data, valid) = points(&rows, &range, 1.);
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].value, 2.);
        assert_eq!(complete_total(&data, valid, range.limit), None);
        assert_eq!(monthly_total(&data, valid), None);
        let (partial, ok) = points(&[json!({"time":100,"value":"[1.25]"})], &range, 1.);
        assert_eq!(complete_total(&partial, ok, range.limit), None);
        assert_eq!(monthly_total(&partial, ok), Some(1.25));
        assert_eq!(monthly_total(&[], true), None);
        assert_eq!(capped_request_end(100, 86_500, 500), 560);
        assert_eq!(capped_request_end(100, 86_500, 100_000), 86_500);
        assert_eq!(capped_request_end(500, 86_500, 100), 501);
        for (year, month, day) in [(2026,2,28),(2026,10,31),(2024,2,29)] {
            let at = now().timezone().with_ymd_and_hms(year,month,day,12,0,0).unwrap();
            let summary = summary_window(&at).unwrap();
            assert_eq!(summary.end + 1 - summary.start, 30 * 86400);
        }
    }

    #[test]
    fn switch_count_deduplicates_consecutive_values_and_validates_ownership() {
        let device:Device=serde_json::from_value(json!({"did":"a","name":"outlet","model":"cuco.plug.v3","online":true,"roomId":"r","roomName":"room"})).unwrap();
        let rows:Vec<_>=[true,true,false,false,true].iter().enumerate().map(|(i,v)|json!({"did":"a","uid":"b","key":"2.1","type":"prop","time":101+i,"value":format!("[{v}]")})).collect();
        assert_eq!(
            switch_count(&rows, &device, "b", "2.1", 100, 200),
            Some((3, false))
        );
        assert_eq!(switch_count(&rows, &device, "other", "2.1", 100, 200), None);
    }
}
