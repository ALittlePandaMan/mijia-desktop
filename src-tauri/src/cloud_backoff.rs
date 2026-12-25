//! One gate per authenticated cloud, shared by its window contexts. Login has
//! its own gate. Never queue, resend or sleep inside an admitted operation.
use crate::error::{AppError, Result};
use reqwest::{header::RETRY_AFTER, Response};
use serde_json::Value;
use std::{
    future::Future,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

pub(crate) static LOGIN: LazyLock<Gate> = LazyLock::new(Gate::default);
tokio::task_local! { static MANUAL_INVENTORY: bool; }

pub(crate) async fn inventory<T>(manual: Option<bool>, read: impl Future<Output = T>) -> T {
    MANUAL_INVENTORY.scope(manual == Some(true), read).await
}

pub(crate) fn manual_inventory() -> bool {
    MANUAL_INVENTORY.try_with(|manual| *manual).unwrap_or(false)
}

#[derive(Default)]
struct State {
    until: Option<Instant>,
    withdrawn: bool,
    probing: bool,
    failures: u32,
}

#[derive(Default)]
pub(crate) struct Gate(Mutex<State>);

pub(crate) struct Permit<'a> {
    gate: &'a Gate,
    probe: bool,
}

impl Gate {
    // An optional read (e.g. ordering) can be throttled after the authoritative
    // inventory already arrived. Surface that without consuming a retry.
    pub(crate) fn pause(&self) -> Option<AppError> {
        let state = self.0.lock().unwrap();
        let wait = state.until?.saturating_duration_since(Instant::now());
        (state.withdrawn || !wait.is_zero())
            .then(|| refusal(state.withdrawn, Some(wait.as_secs_f64().ceil() as u64)))
    }

    pub(crate) fn enter(&self, manual: bool) -> Result<Permit<'_>> {
        let mut state = self.0.lock().unwrap();
        let probe = state.until.is_some();
        if let Some(until) = state.until {
            let wait = until.saturating_duration_since(Instant::now());
            if !wait.is_zero() || state.probing || (state.withdrawn && !manual) {
                let seconds = wait.as_secs_f64().ceil() as u64;
                return Err(refusal(state.withdrawn, Some(seconds)));
            }
            state.probing = true;
        }
        Ok(Permit { gate: self, probe })
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        if self.probe {
            self.gate.0.lock().unwrap().probing = false;
        }
    }
}

impl Permit<'_> {
    pub(crate) fn finish<T>(self, mut result: Result<T>) -> Result<T> {
        match &mut result {
            Err(e) if limited(e) => {
                let now = Instant::now();
                let mut state = self.gate.0.lock().unwrap();
                // Concurrent failures count as a single round. A late short
                // Retry-After must not shorten a longer cooldown.
                if state.until.is_none() || self.probe {
                    state.failures = (state.failures + 1).min(5);
                }
                let delay = e
                    .retry_after_seconds
                    .unwrap_or_else(|| (60 << (state.failures - 1)).min(900));
                let until = now + Duration::from_secs(delay.clamp(1, u32::MAX as u64));
                let until = state.until.unwrap_or(now).max(until);
                state.until = Some(until);
                state.withdrawn |= e.kind == "clientWithdrawn";
                *e = refusal(
                    state.withdrawn,
                    Some(until.duration_since(now).as_secs_f64().ceil() as u64),
                );
            }
            Ok(_) if self.probe => {
                let mut state = self.gate.0.lock().unwrap();
                if state.until.is_some_and(|t| t <= Instant::now()) {
                    *state = State::default();
                }
            }
            _ => {}
        }
        result
    }
}

pub(crate) fn limited(e: &AppError) -> bool {
    matches!(e.kind.as_str(), "rateLimited" | "clientWithdrawn")
}

fn refusal(withdrawn: bool, seconds: Option<u64>) -> AppError {
    let mut e = if withdrawn {
        AppError::new(
            "clientWithdrawn",
            "小米服务暂时拒绝当前客户端请求，请稍后手动重试。",
            false,
        )
    } else {
        AppError::new("rateLimited", "小米服务请求过于频繁，请稍后重试。", false)
    };
    e.retry_after_seconds = seconds;
    e.cloud_business_code = withdrawn.then_some(-127);
    e
}

pub(crate) fn check_code(body: &Value) -> Result<()> {
    if body["code"].as_i64() == Some(-127) || body["code"].as_str() == Some("-127") {
        return Err(refusal(true, None));
    }
    Ok(())
}

fn retry_after(value: &str, now: i64) -> Option<u64> {
    let value = value.trim();
    if value.bytes().all(|b| b.is_ascii_digit()) {
        return value.parse().ok();
    }
    let date = chrono::DateTime::parse_from_rfc2822(value).ok()?;
    u64::try_from(date.timestamp().checked_sub(now)?).ok()
}

pub(crate) async fn check_envelope(response: Response) -> Result<()> {
    if crate::auth::rejection_code(response).await {
        return Err(refusal(true, None));
    }
    Ok(())
}

pub(crate) async fn check_response(response: Response) -> Result<Response> {
    if response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Ok(response);
    }
    let seconds = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| retry_after(s, chrono::Utc::now().timestamp()));
    let withdrawn = crate::auth::rejection_code(response).await;
    Err(refusal(withdrawn, seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expire(gate: &Gate) {
        gate.0.lock().unwrap().until = Some(Instant::now());
    }

    #[test]
    fn business_rejection_on_http_success_is_scoped_to_the_affected_client() {
        for code in [serde_json::json!(-127), serde_json::json!("-127")] {
            let gate = Gate::default();
            let result = check_code(&serde_json::json!({"code":code}));
            let e = gate.enter(false).unwrap().finish(result).unwrap_err();
            assert_eq!(e.kind, "clientWithdrawn");
            assert_eq!(gate.pause().unwrap().retry_after_seconds, Some(60));
            assert!(Gate::default().pause().is_none());
            expire(&gate);
            assert_eq!(gate.pause().unwrap().retry_after_seconds, Some(0));
            gate.enter(true).unwrap().finish(Ok(())).unwrap();
            assert!(gate.pause().is_none());
        }
        assert!(check_code(&serde_json::json!({"code":0,"message":"-127"})).is_ok());
    }

    #[test]
    fn retry_after_and_consecutive_rounds_are_respected() {
        let now = chrono::DateTime::parse_from_rfc2822("Wed, 21 Oct 2015 07:27:30 GMT")
            .unwrap()
            .timestamp();
        assert_eq!(retry_after("Wed, 21 Oct 2015 07:28:00 GMT", now), Some(30));
        assert_eq!(retry_after("1800", now), Some(1800));
        assert_eq!(retry_after("-10", now), None);
        let gate = Gate::default();
        for seconds in [60, 120, 240, 480, 900, 900] {
            let error = gate
                .enter(false)
                .unwrap()
                .finish::<()>(Err(refusal(false, None)))
                .unwrap_err();
            assert_eq!(error.retry_after_seconds, Some(seconds));
            assert!(gate.enter(true).is_err());
            expire(&gate);
        }
        let retry = gate.enter(false).unwrap();
        assert!(gate.enter(false).is_err());
        drop(retry);
        gate.enter(false).unwrap().finish(Ok(())).unwrap();
        let first = gate.enter(false).unwrap();
        let concurrent = gate.enter(false).unwrap();
        let _ = first.finish::<()>(Err(refusal(false, Some(1800))));
        let _ = concurrent.finish::<()>(Err(refusal(false, Some(10))));
        assert!(
            gate.enter(false)
                .err()
                .unwrap()
                .retry_after_seconds
                .unwrap()
                >= 1799
        );
    }

    #[tokio::test]
    async fn withdrawn_requires_a_manual_read_and_never_replays_a_write() {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = calls.clone();
        let cloud = crate::cloud::Cloud::new(crate::auth::Credentials {
            user_id: "1".into(),
            region: "cn".into(),
            service_id: "mijia".into(),
            security: "AAAAAAAAAAAAAAAAAAAAAA==".into(),
            service_token: "fixture".into(),
            device_id: "fixture".into(),
            c_user_id: "fixture".into(),
        })
        .unwrap()
        .with_test_request(move |path, _| {
            match count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
                0 => {
                    assert_eq!(path, "/miotspec/prop/set");
                    Err(refusal(true, None))
                }
                1 => {
                    assert_eq!(path, "/v2/homeroom/gethome_merged");
                    Ok(serde_json::json!({"homelist":[]}))
                }
                _ => panic!("unexpected cloud request"),
            }
        });
        let error = cloud
            .request("/miotspec/prop/set", Value::Null)
            .await
            .unwrap_err();
        assert_eq!(error.cloud_business_code, Some(-127));
        assert!(!error.retryable);
        assert!(inventory(Some(true), cloud.real_homes()).await.is_err());
        expire(&cloud.backoff);
        assert!(cloud.real_homes().await.is_err());
        assert!(cloud
            .request("/miotspec/action", Value::Null)
            .await
            .is_err());
        assert!(inventory(Some(true), cloud.real_homes())
            .await
            .unwrap()
            .is_empty());
        assert!(!manual_inventory());
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 2);
        assert!(cloud.backoff.enter(false).is_ok());
    }

    #[tokio::test]
    async fn bounded_429_response_distinguishes_withdrawal_without_exposing_payloads() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        for (body, kind) in [
            (
                r#"&&&START&&&{"code":-127,"message":"PRIVATE"}"#.to_owned(),
                "clientWithdrawn",
            ),
            (r#"{"code":"-127"}"#.into(), "clientWithdrawn"),
            (r#"{"message":"PRIVATE -127"}"#.into(), "rateLimited"),
            (
                format!("{}{}", r#"{"code":-127}"#, " ".repeat(4096)),
                "rateLimited",
            ),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let request = client
                .get(format!("http://{}/", listener.local_addr().unwrap()))
                .send();
            let server = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                stream.read(&mut request).await.unwrap();
                let response=format!("HTTP/1.1 429 Too Many Requests\r\nConnection: close\r\nRetry-After: 120\r\nContent-Length: {}\r\n\r\n{body}",body.len());
                stream.write_all(response.as_bytes()).await.unwrap();
            };
            let (response, ()) = tokio::join!(request, server);
            let error = check_response(response.unwrap()).await.unwrap_err();
            assert_eq!(error.kind, kind);
            let dto = serde_json::to_value(error).unwrap();
            assert_eq!(dto["retryAfterSeconds"], 120);
            assert!(!dto.to_string().contains("PRIVATE"));
        }
    }
}
