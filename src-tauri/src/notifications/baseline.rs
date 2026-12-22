//! One bounded, cache-only snapshot on subscription. Never read from devices,
//! poll for changes, or pass cached values through the notification output.
use super::{directory::Binding, rules::Engine};
use crate::{cloud::Cloud, models::id};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use tokio::time::{timeout_at, Duration, Instant};

const MAX_AGE_MS: u64 = 15 * 60 * 1000;

pub(super) async fn seed<'a>(
    engine: &mut Engine,
    cloud: &Cloud,
    added: impl Iterator<Item = &'a Binding>,
    start: u64,
) {
    // Opposite edges (e.g. open / close) share one physical property.
    let mut fields = BTreeMap::new();
    for b in added {
        let s = &b.signal;
        if s.readable && !s.event() {
            fields
                .entry((&b.did, s.siid, s.iid))
                .or_insert_with(Vec::new)
                .push(b);
        }
    }
    let fields: Vec<_> = fields.into_iter().collect();
    let deadline = Instant::now() + Duration::from_millis(1500);
    for batch in fields.chunks(90) {
        if cloud.backoff.pause().is_some() || Instant::now() >= deadline {
            break;
        }
        let keys = batch
            .iter()
            .map(|((did, siid, piid), _)| json!({"did":did,"siid":siid,"piid":piid}))
            .collect();
        let Ok(Ok(rows)) = timeout_at(deadline, Box::pin(cloud.read_cached(keys))).await else {
            break;
        };
        for ((did, siid, piid), bindings) in batch {
            let mut hits = rows.iter().filter(|row| {
                row["siid"] == *siid && row["piid"] == *piid && id(&row["did"]) == **did
            });
            let (Some(row), None) = (hits.next(), hits.next()) else {
                continue;
            };
            // updateTime has second precision. A report in the start second
            // could already include the first live change.
            let Some(time) = row["updateTime"].as_u64().and_then(|t| t.checked_mul(1000)) else {
                continue;
            };
            if row["code"] != 0
                || time / 1000 >= start / 1000
                || start - time > MAX_AGE_MS
                || row.get("index").is_some_and(|v| v != 0)
            {
                continue;
            }
            let Some(value) = row
                .get("value")
                .filter(|v| matches!(v, Value::Number(_) | Value::Bool(_)))
            else {
                continue;
            };
            for b in bindings {
                engine.seed(b.key(), &b.signal, &b.selection, value.clone(), time);
            }
        }
    }
}
