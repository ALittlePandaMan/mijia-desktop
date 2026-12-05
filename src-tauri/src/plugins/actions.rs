use super::{
    blocking, cancelled,
    extensions::{ActionKind, Method},
    invalid,
    package::Guest,
    scoped, PluginHost, Result,
};
use serde_json::{json, Value};
use std::{net::Ipv4Addr, time::Duration};

impl PluginHost {
    pub(super) async fn invoke(
        &self,
        session: uuid::Uuid,
        id: String,
        digest: String,
        name: String,
    ) -> Result<Value> {
        let (operation, config, origin, cancel, credential) = {
            let mut inner = self.state()?;
            let (page, store) = scoped(&mut inner, session)?;
            let (origin, action) = store.admitted_action(&id, &digest, &name)?;
            let cancel = page
                .probe_scopes
                .entry(id.clone())
                .or_insert_with(|| page.cancel.child_token())
                .clone();
            let secret = match action {
                ActionKind::Http {
                    bearer: Some(key), ..
                } => Some(store.credential(&id, key)?),
                _ => None,
            };
            (
                action.clone(),
                store.settings(&id),
                origin.clone(),
                cancel,
                secret,
            )
        };
        let _permit = self
            .workers
            .try_acquire()
            .map_err(|_| invalid("插件正在忙，请稍后再试。"))?;
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let result = match operation {
            ActionKind::Local {} => {
                let root = self.root.clone();
                let input = json!({"action":name,"settings":config});
                let token = cancel.clone();
                blocking(move || {
                    if token.is_cancelled() {
                        return Err(cancelled());
                    }
                    let bytes = super::package::adapter_at(&root, &origin)?;
                    let value: Value = Guest::new(&bytes)?.invoke(&input)?;
                    if !value.is_boolean()
                        && !value.is_number()
                        && !value.is_null()
                        && !value.as_str().is_some_and(|s| s.len() <= 2048)
                    {
                        return Err(invalid("插件操作返回了无效结果。"));
                    }
                    Ok(value)
                })
                .await?
            }
            ActionKind::Http { url, method, .. } => tokio::select! {
                biased;
                _=cancel.cancelled()=>return Err(cancelled()),
                result=tokio::time::timeout(Duration::from_secs(6),https(&url,method,credential))=>result.map_err(|_|invalid("插件请求超时。"))??
            },
        };
        if cancel.is_cancelled() {
            Err(cancelled())
        } else {
            Ok(result)
        }
    }
}

// Permit only public unicast IPv4 and pin the checked address for this request.
fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !matches!(a, 0 | 10 | 127 | 224..=255)
        && !matches!(
            (a, b),
            (100, 64..=127) | (169, 254) | (172, 16..=31) | (192, 168) | (192, 0) | (198, 18..=19)
        )
        && !matches!((a, b, c), (192, 88, 99) | (198, 51, 100) | (203, 0, 113))
}
async fn https(text: &str, method: Method, credential: Option<String>) -> Result<Value> {
    let denied = || invalid("插件 HTTPS 请求失败。");
    let url = reqwest::Url::parse(text).map_err(|_| denied())?;
    let domain = url.domain().ok_or_else(denied)?;
    let port = url.port_or_known_default().ok_or_else(denied)?;
    let address = tokio::net::lookup_host((domain, port))
        .await
        .map_err(|_| denied())?
        .find(|addr| matches!(addr.ip(),std::net::IpAddr::V4(ip) if public_v4(ip)))
        .ok_or_else(denied)?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve(domain, address)
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| denied())?;
    let mut request = match method {
        Method::GET => client.get(url),
        Method::POST => client.post(url),
    };
    let authenticated = credential.is_some();
    if let Some(token) = credential {
        request = request.bearer_auth(token);
    }
    let mut response = request.send().await.map_err(|_| denied())?;
    if !response.status().is_success() {
        return Err(denied());
    }
    if authenticated {
        return Ok(json!(response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| denied())? {
        if chunk.len() > 2048 - bytes.len() {
            return Err(invalid("插件响应过大。"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Value::String(
        String::from_utf8(bytes).map_err(|_| denied())?,
    ))
}

#[cfg(test)]
mod tests {
    use super::public_v4;
    #[test]
    fn https_only_selects_public_unicast_addresses() {
        for ip in [
            "0.0.0.0",
            "127.0.0.1",
            "169.254.169.254",
            "100.127.255.255",
            "172.31.0.1",
            "192.168.1.1",
            "198.18.0.1",
            "224.1.2.3",
            "255.255.255.255",
            "203.0.113.10",
        ] {
            assert!(!public_v4(ip.parse().unwrap()), "{ip}");
        }
        assert!(public_v4("1.1.1.1".parse().unwrap()));
    }
}
