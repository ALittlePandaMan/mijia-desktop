use super::journal::{Journal, Record};
use crate::error::{AppError, Result};
use std::{sync::Arc, time::Duration};
use tokio::sync::Notify;
use serde_json::Value;

pub const MAX_WAIT_MS: u64 = 5000;

// A bare task lookup waits for the answer, not each intermediate SSE revision.
// Explicit revision watches, snapshots and pagination stay available to existing hosts.
pub fn lookup_wait_ms(args: &Value) -> u64 {
    if args["details"] == true || args.get("cursor").is_some() {
        return 0;
    }
    args["waitMs"].as_u64().unwrap_or(MAX_WAIT_MS).min(MAX_WAIT_MS)
}
pub struct Executor {
    pub journal: Arc<Journal>,
    pub changed: Notify,
}
impl Executor {
    pub fn new(journal: Arc<Journal>) -> Arc<Self> {
        Arc::new(Self {
            journal,
            changed: Notify::new(),
        })
    }
    pub async fn wait(
        &self,
        scope: &str,
        id: &str,
        after: Option<u64>,
        wait_ms: u64,
    ) -> Result<Record> {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms.min(MAX_WAIT_MS));
        loop {
            let notified = self.changed.notified();
            let record = self
                .journal
                .lookup(scope, id)?
                .ok_or_else(|| AppError::new("notFound", "请求不存在。", false))?;
            if record.task_status != "running"
                || after.is_some_and(|v| record.revision > v)
                || tokio::time::Instant::now() >= deadline
            {
                return Ok(record);
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.journal.lookup(scope, id)?.ok_or_else(AppError::stale);
            }
        }
    }
}
