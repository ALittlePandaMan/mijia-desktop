use super::{cancelled, device::Transport, offline, Operation, Result};
use mijia_plugin_contract::{extensions::Method, local_http::Channel, package::Direction};
use reqwest::{Client, Url};
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub plugin: String,
    pub model: String,
    pub key: String,
    pub origin: Url,
}

pub(super) struct Native<'a>(pub &'a Target);

impl Transport for Native<'_> {
    fn is_local_http(&self) -> bool {
        true
    }

    fn local_http(
        &mut self,
        channel: &Channel,
        data: &[u8],
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>> {
        let runtime = tokio::runtime::Handle::try_current().map_err(|_| offline())?;
        runtime.block_on(Box::pin(async {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(cancelled()),
                result = tokio::time::timeout_at(deadline.into(), request(&self.0.origin, channel, data)) =>
                    result.map_err(|_| offline())?,
            }
        }))
    }

    fn exchange(
        &mut self,
        _: Direction,
        _: u8,
        _: usize,
        _: &[u8],
        _: Instant,
        _: &CancellationToken,
    ) -> Result<Vec<u8>> {
        Err(offline())
    }
}

async fn request(origin: &Url, channel: &Channel, data: &[u8]) -> Result<Vec<u8>> {
    static CLIENT: OnceLock<Option<Client>> = OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(2))
                .timeout(Duration::from_secs(4))
                .build()
                .ok()
        })
        .as_ref()
        .ok_or_else(offline)?;
    let url = origin.join(&channel.path).map_err(|_| offline())?;
    if url.origin() != origin.origin() {
        return Err(offline());
    }
    let request = match channel.method {
        Method::GET => client.get(url),
        Method::POST => client
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(data.to_vec()),
    };
    let mut reply = request.send().await.map_err(|_| offline())?;
    if !reply.status().is_success()
        || reply
            .content_length()
            .is_some_and(|n| n > channel.max_response as u64)
    {
        return Err(offline());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = reply.chunk().await.map_err(|_| offline())? {
        if chunk.len() > channel.max_response - bytes.len() {
            return Err(offline());
        }
        bytes.extend_from_slice(&chunk);
    }
    if channel.operation == Operation::Read && bytes.is_empty() {
        return Err(offline());
    }
    Ok(bytes)
}
