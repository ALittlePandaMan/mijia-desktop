//! Original standard-camera events and native-only media identities.
//! No arbitrary endpoints, file IDs, thumbnail URLs, or cloud playback credentials leave Rust.
use crate::{
    error::{AppError, Result},
    models,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CareEvent {
    pub id: String,
    pub time: u64,
    pub kind: String,
    pub duration: u64,
    pub thumbnail_available: bool,
    pub playback_available: bool,
}
#[derive(Serialize)]
pub struct CareReport {
    pub events: Vec<CareEvent>,
    pub reason: Option<String>,
}
#[derive(Clone)]
pub(crate) struct Record {
    pub event: CareEvent,
    pub file: Option<String>,
    pub image: Option<String>,
}
#[derive(Default)]
pub(crate) struct EventCache {
    entries: HashMap<String, (String, String, Instant, Record)>,
}
fn id_value(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 2048 && !s.chars().any(char::is_control))
        .map(str::to_owned)
}
fn row_key(row: &Value) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "{:x}",
        Sha256::digest(
            serde_json::json!([
                row["fileId"],
                row["imgStoreId"],
                row["createTime"],
                row["eventType"]
            ])
            .to_string()
            .as_bytes()
        )
    )
}
fn opaque_id(cloud: &crate::cloud::Cloud, device: &models::Device, row: &Value) -> String {
    let key = ring::hmac::Key::new(
        ring::hmac::HMAC_SHA256,
        cloud.credentials.security.as_bytes(),
    );
    ring::hmac::sign(
        &key,
        serde_json::json!([
            cloud.credentials.user_id,
            device.control_did(),
            row["fileId"],
            row["imgStoreId"],
            row["createTime"],
            row["eventType"]
        ])
        .to_string()
        .as_bytes(),
    )
    .as_ref()
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect()
}
pub(crate) async fn record(
    cloud: &crate::cloud::Cloud,
    device: &models::Device,
    date: &str,
    id: &str,
) -> Result<Record> {
    range(date)?;
    if !(crate::camera::profiles::care(&device.model)
        || super::profiles::doorbell(&device.model).is_some())
        || id.len() != 64
        || !id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(AppError::invalid("云录像事件无效。"));
    }
    let cached = cloud
        .camera_event_cache
        .lock()
        .await
        .entries
        .get(id)
        .filter(|(did, day, at, _)| {
            did == device.control_did() && day == date && at.elapsed() < Duration::from_secs(300)
        })
        .map(|(_, _, _, r)| r.clone());
    if let Some(record) = cached {
        return Ok(record);
    }
    if super::profiles::doorbell(&device.model).is_some() {
        super::doorbell_cloud::read_report(cloud, device, date).await?;
    } else {
        read_report(cloud, device, date).await?;
    }
    cloud
        .camera_event_cache
        .lock()
        .await
        .entries
        .get(id)
        .filter(|(did, day, _, _)| did == device.control_did() && day == date)
        .map(|(_, _, _, r)| r.clone())
        .ok_or_else(|| AppError::invalid("此云录像事件已失效，请刷新列表。"))
}
pub async fn read_report(
    cloud: &crate::cloud::Cloud,
    device: &crate::models::Device,
    date: &str,
) -> Result<CareReport> {
    if !crate::camera::profiles::care(&device.model) {
        return Err(AppError::invalid("此型号的看家助手协议尚未核实。"));
    }
    let (start_ms, mut cursor) = query_bounds(date)?;
    let mut lower = page_start(start_ms, cursor);
    let mut all = Vec::new();
    let mut records = Vec::new();
    let mut complete = false;
    for _ in 0..20 {
        let data = cloud.camera_events(device, lower, cursor).await?;
        let report = parse(&data, lower / 1000, cursor / 1000)?;
        for mut event in report.events {
            if let Some(row) = data["thirdPartPlayUnits"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row_key(row) == event.id))
            {
                event.id = opaque_id(cloud, device, row);
                let file = id_value(&row["fileId"]);
                let image = id_value(&row["imgStoreId"]);
                event.playback_available = file.is_some();
                event.thumbnail_available = image.is_some();
                records.push(Record {
                    event: event.clone(),
                    file,
                    image,
                });
                all.push(event);
            }
        }
        if let Some(next) = next_cursor(&data, lower, cursor)? {
            cursor = next;
        } else if lower > start_ms {
            cursor = lower - 1;
            lower = page_start(start_ms, cursor);
        } else {
            complete = true;
            break;
        }
    }
    all.sort_by_key(|e| std::cmp::Reverse(e.time));
    let mut seen = std::collections::HashSet::new();
    all.retain(|e| seen.insert(e.id.clone()));
    cache_records(cloud, device, date, records).await;
    Ok(CareReport {
        events: all,
        reason: (!complete).then(|| "事件较多，请选择其他日期继续查看。".into()),
    })
}
fn next_cursor(data: &Value, start: u64, cursor: u64) -> Result<Option<u64>> {
    let more = data
        .get("isContinue")
        .and_then(Value::as_bool)
        .ok_or_else(AppError::protocol)?;
    if !more {
        return Ok(None);
    }
    let next = data
        .get("nextTime")
        .and_then(Value::as_u64)
        .ok_or_else(AppError::protocol)?;
    // The service can advertise older pages even when today's page is empty.
    // Crossing the requested midnight is normal completion, never an error.
    if next < start {
        return Ok(None);
    }
    if next >= cursor {
        return Err(AppError::protocol());
    }
    Ok(Some(next))
}
pub(crate) async fn cache_records(
    cloud: &crate::cloud::Cloud,
    device: &models::Device,
    date: &str,
    records: Vec<Record>,
) {
    let mut cache = cloud.camera_event_cache.lock().await;
    cache
        .entries
        .retain(|_, (_, _, at, _)| at.elapsed() < Duration::from_secs(300));
    if cache.entries.len() + records.len() > 4000 {
        cache.entries.clear();
    }
    for record in records {
        cache.entries.insert(
            record.event.id.clone(),
            (
                device.control_did().to_owned(),
                date.to_owned(),
                Instant::now(),
                record,
            ),
        );
    }
}
pub fn range(date: &str) -> Result<(u64, u64)> {
    range_in_zone(date, &chrono::Local, models::epoch_secs())
}

fn range_in_zone<Tz: chrono::TimeZone>(date: &str, tz: &Tz, now: u64) -> Result<(u64, u64)> {
    use chrono::NaiveDate;
    let day =
        NaiveDate::parse_from_str(date, "%Y-%m-%d").map_err(|_| AppError::invalid("日期无效。"))?;
    let today = tz.timestamp_opt(now as i64, 0).single()
        .ok_or_else(|| AppError::invalid("日期无效。"))?.date_naive();
    if !(0..31).contains(&today.signed_duration_since(day).num_days()) {
        return Err(AppError::invalid("请选择最近31天内的日期。"));
    }
    // A forward transition may skip local midnight itself.
    let boundary = |date: NaiveDate| {
        (0..1440).find_map(|minute| {
            let dt = date.and_hms_opt(minute / 60, minute % 60, 0)?;
            tz.from_local_datetime(&dt).earliest().map(|t| t.timestamp())
        }).ok_or_else(|| AppError::invalid("日期无效。"))
    };
    let start = boundary(day)?;
    let end = boundary(day.succ_opt().ok_or_else(AppError::protocol)?)?;
    if start < 0 || start as u64 > now || end <= start {
        return Err(AppError::invalid("日期无效。"));
    }
    Ok((start as u64, (end as u64).min(now)))
}

// API endpoints use inclusive milliseconds and accept at most 24h per request.
pub(super) fn query_bounds(date: &str) -> Result<(u64, u64)> {
    let now = models::epoch_secs();
    let (start, end) = range_in_zone(date, &chrono::Local, now)?;
    let today = chrono::DateTime::from_timestamp(now as i64, 0)
        .ok_or_else(AppError::protocol)?.with_timezone(&chrono::Local).date_naive();
    let completed = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok() != Some(today);
    Ok((start * 1000, end * 1000 - u64::from(completed)))
}

pub(super) fn page_start(start_ms: u64, cursor: u64) -> u64 {
    cursor.saturating_sub(86_400_000 - 1).max(start_ms)
}

fn label(kind: &str) -> &'static str {
    if kind.contains("BabyCry") {
        "宝宝哭声"
    } else if kind.contains("People") || kind.contains("Person") {
        "有人移动"
    } else if kind.contains("Face") {
        "识别到人脸"
    } else if kind.contains("Pet") {
        "宠物移动"
    } else if kind.contains("Sound") {
        "较大声响"
    } else if kind.contains("Motion") {
        "画面变动"
    } else {
        "设备事件"
    }
}
pub fn parse(value: &Value, start: u64, end: u64) -> Result<CareReport> {
    let rows = value
        .get("thirdPartPlayUnits")
        .and_then(Value::as_array)
        .ok_or_else(AppError::protocol)?;
    let mut events = Vec::new();
    for row in rows.iter().take(100) {
        let Some(time) = row.get("createTime").and_then(Value::as_u64) else {
            continue;
        };
        let time = if time > 10_000_000_000 {
            time / 1000
        } else {
            time
        };
        if time < start || time > end {
            continue;
        }
        let kind = row
            .get("eventType")
            .and_then(Value::as_str)
            .unwrap_or("Default");
        let label = label(kind);
        events.push(CareEvent {
            id: row_key(row),
            time,
            kind: label.to_owned(),
            duration: row.get("duration").and_then(Value::as_u64).unwrap_or(0),
            thumbnail_available: id_value(&row["imgStoreId"]).is_some(),
            playback_available: id_value(&row["fileId"]).is_some(),
        });
    }
    events.sort_by_key(|e| std::cmp::Reverse(e.time));
    let mut seen = std::collections::HashSet::new();
    events.retain(|e| seen.insert(e.id.clone()));
    Ok(CareReport {
        events,
        reason: None,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn filters_ranges_and_preserves_real_events() {
        let r=parse(&json!({"thirdPartPlayUnits":[{"createTime":1000000000000_u64,"eventType":"Motion","duration":9},{"createTime":1000000000000_u64,"eventType":"Motion"},{"createTime":9999,"eventType":"PeopleMotion"}]}),999999999,1000000001).unwrap();
        assert_eq!(r.events.len(), 1);
        assert_eq!(r.events[0].kind, "画面变动");
        assert_eq!(r.events[0].duration, 9);
    }
    #[test]
    fn same_second_same_kind_keeps_distinct_recordings() {
        let r=parse(&json!({"thirdPartPlayUnits":[{"createTime":1000,"eventType":"Motion","fileId":"a"},{"createTime":1000,"eventType":"Motion","fileId":"b"}]}),0,2000).unwrap();
        assert_eq!(r.events.len(), 2);
        assert_ne!(r.events[0].id, r.events[1].id);
    }
    #[test]
    fn missing_is_not_empty() {
        assert!(parse(&json!({}), 0, 10).is_err());
        assert!(parse(&json!({"thirdPartPlayUnits":[]}), 0, 10)
            .unwrap()
            .events
            .is_empty());
    }
    #[test]
    fn empty_today_with_an_older_next_page_finishes_without_retry() {
        let data = json!({"thirdPartPlayUnits":[],"isContinue":true,"nextTime":999});
        assert!(parse(&data, 1000, 2000).unwrap().events.is_empty());
        assert_eq!(next_cursor(&data, 1_000_000, 2_000_000).unwrap(), None);
        assert_eq!(
            next_cursor(
                &json!({"isContinue":true,"nextTime":0}),
                1_000_000,
                2_000_000
            )
            .unwrap(),
            None
        );
    }
    #[test]
    fn day_boundary_stops_pagination_but_valid_earlier_pages_continue() {
        assert_eq!(
            next_cursor(
                &json!({"isContinue":true,"nextTime":1_500_000}),
                1_000_000,
                2_000_000
            )
            .unwrap(),
            Some(1_500_000)
        );
        assert_eq!(
            next_cursor(
                &json!({"isContinue":true,"nextTime":1_000_000}),
                1_000_000,
                2_000_000
            )
            .unwrap(),
            Some(1_000_000)
        );
        assert_eq!(
            next_cursor(&json!({"isContinue":false}), 1_000_000, 2_000_000).unwrap(),
            None
        );
        for invalid in [
            json!({}),
            json!({"isContinue":true}),
            json!({"isContinue":true,"nextTime":2_000_000}),
            json!({"isContinue":true,"nextTime":2_000_001}),
        ] {
            assert!(next_cursor(&invalid, 1_000_000, 2_000_000).is_err());
        }
    }
    #[test]
    fn date_is_closed_and_recent() {
        assert!(range("2020-01-01").is_err());
        assert!(range("2026-99-99").is_err());
    }
    #[test]
    fn range_follows_provided_local_timezone_for_overseas_boundaries() {
        use chrono::FixedOffset;
        // 2026-11-06T03:00:00Z is:
        // - 2026-11-05 22:00 in UTC-5 (New York standard time)
        // - 2026-11-06 11:00 in UTC+8 (Beijing)
        // - 2026-11-06 15:00 in UTC+12 (Auckland)
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-06T03:00:00Z")
            .unwrap()
            .timestamp() as u64;
        let utc_minus_5 = FixedOffset::west_opt(5 * 3600).unwrap();
        assert!(range_in_zone("2026-10-06", &utc_minus_5, now).is_ok());
        assert!(range_in_zone("2026-10-05", &utc_minus_5, now).is_err());
        for hours in [23, 24, 25] {
            let start = now * 1000;
            let last = start + hours * 3_600_000 - 1;
            let lower = page_start(start, last);
            assert_eq!(last + 1 - lower, hours.min(24) * 3_600_000);
            if lower > start {
                assert_eq!(page_start(start, lower - 1), start);
                assert_eq!(lower - start, 3_600_000);
            }
        }
        let (start, end) = range_in_zone("2026-11-05", &utc_minus_5, now).unwrap();
        assert_eq!(
            start,
            chrono::DateTime::parse_from_rfc3339("2026-11-05T05:00:00Z")
                .unwrap()
                .timestamp() as u64
        );
        assert_eq!(end, now);
        assert!(range_in_zone("2026-11-06", &utc_minus_5, now).is_err());

        // 2026-11-05T13:30:00Z is already 2026-11-06 01:30 in UTC+12, while UTC+8 is still 2026-11-05.
        let early = chrono::DateTime::parse_from_rfc3339("2026-11-05T13:30:00Z")
            .unwrap()
            .timestamp() as u64;
        let utc_plus_12 = FixedOffset::east_opt(12 * 3600).unwrap();
        let (start_nz, end_nz) = range_in_zone("2026-11-06", &utc_plus_12, early).unwrap();
        assert_eq!(
            start_nz,
            chrono::DateTime::parse_from_rfc3339("2026-11-05T12:00:00Z")
                .unwrap()
                .timestamp() as u64
        );
        assert_eq!(end_nz, early);
    }
}
