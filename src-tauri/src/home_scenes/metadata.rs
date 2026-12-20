//! Resolve only public descriptions, never a device panel read. Collect cache hits
//! first so a slow download cannot hide later devices with cached descriptions.
use crate::{error::Result, models::Device, spec::SpecRepository};
use serde_json::Value;
use std::{collections::HashMap, future::Future, sync::Arc};
use tokio::time::{timeout_at, Duration, Instant};

pub(super) async fn descriptions<'a, F: Future<Output = Result<()>>>(
    devices: &[&'a Device],
    specs: &SpecRepository,
    check: &impl Fn() -> F,
    deadline: Instant,
    fetch_missing: impl Fn(&Device) -> bool,
) -> Result<HashMap<&'a str, Arc<Value>>> {
    let mut found = HashMap::new();
    let mut missing = Vec::new();
    for &d in devices {
        if Instant::now() >= deadline {
            break;
        }
        if let Ok(Some(raw)) = timeout_at(deadline, specs.cached_instance(d)).await {
            found.insert(d.did.as_str(), raw);
        } else if fetch_missing(d) {
            missing.push(d);
        }
    }
    // The repository coalesces identical public URNs across both dashboards.
    for batch in missing.chunks(3) {
        check().await?;
        if Instant::now() >= deadline {
            break;
        }
        let end = deadline.min(Instant::now() + Duration::from_secs(4));
        let read = |i: usize| async move {
            let d = *batch.get(i)?;
            timeout_at(end, async {
                let typ = specs.published_type(d).await.ok()??;
                specs.instance(&typ).await.ok()
            })
            .await
            .ok()?
        };
        let (a, b, c) = tokio::join!(read(0), read(1), read(2));
        for (d, raw) in batch.iter().zip([a, b, c]) {
            if let Some(raw) = raw {
                found.insert(d.did.as_str(), raw);
            }
        }
    }
    check().await?;
    Ok(found)
}
