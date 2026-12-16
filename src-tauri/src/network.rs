//! Application-scoped routing for Xiaomi HTTP only. No process environment changes.
use crate::{
    app_settings,
    error::{AppError, Result},
};
use reqwest::{Client, ClientBuilder, Proxy, Url};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    sync::{Mutex, OnceLock},
};

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Route {
    #[default]
    System,
    Direct,
    Custom {
        address: String,
    },
}

fn invalid() -> AppError {
    AppError::invalid("请填写有效的 HTTP 或 HTTPS 代理地址和端口。")
}

impl Route {
    pub(crate) fn configure(&self, builder: ClientBuilder) -> Result<ClientBuilder> {
        Ok(match self {
            Self::System => builder,
            Self::Direct => builder.no_proxy(),
            Self::Custom { address } => {
                if address.len() > 512
                    || address.contains(['@', '?', '#', '\\'])
                    || address.chars().any(|c| c.is_whitespace() || c.is_control())
                {
                    return Err(invalid());
                }
                let url = Url::parse(address).map_err(|_| invalid())?;
                let authority = address.split_once("://").ok_or_else(invalid)?.1;
                let authority = authority.strip_suffix('/').unwrap_or(authority);
                if !matches!(url.scheme(), "http" | "https")
                    || url.host().is_none()
                    || url.path() != "/"
                    || authority.contains('/')
                    || !authority
                        .rsplit_once(':')
                        .and_then(|(_, port)| port.parse::<u16>().ok())
                        .is_some_and(|port| port > 0)
                {
                    return Err(invalid());
                }
                builder
                    .no_proxy()
                    .proxy(Proxy::all(url).map_err(|_| invalid())?)
            }
        })
    }
}

fn file() -> Result<std::path::PathBuf> {
    Ok(app_settings::directory()?.join("network-v1.json"))
}

fn load() -> Result<Route> {
    if cfg!(test) {
        return Ok(Route::System);
    }
    let mut bytes = vec![];
    match std::fs::File::open(file()?) {
        Ok(f) => f
            .take(4097)
            .read_to_end(&mut bytes)
            .map_err(app_settings::storage)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Route::System),
        Err(e) => return Err(app_settings::storage(e)),
    };
    if bytes.len() > 4096 {
        return Err(invalid());
    }
    let route: Route = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    let _ = route.configure(Client::builder())?;
    Ok(route)
}
static ACTIVE: OnceLock<Mutex<(u64, Result<Route>)>> = OnceLock::new();
fn active() -> Result<std::sync::MutexGuard<'static, (u64, Result<Route>)>> {
    ACTIVE
        .get_or_init(|| Mutex::new((0, load())))
        .lock()
        .map_err(app_settings::storage)
}
pub(crate) fn route() -> Result<Route> {
    active()?.1.clone()
}
pub(crate) fn builder() -> Result<ClientBuilder> {
    route()?.configure(Client::builder())
}

#[derive(Default)]
pub(crate) struct Pool(Mutex<Option<(u64, Client)>>);
impl Pool {
    pub(crate) fn get(
        &self,
        build: impl FnOnce(ClientBuilder) -> Result<Client>,
    ) -> Result<Client> {
        self.for_route(active()?.clone(), build)
    }
    fn for_route(
        &self,
        (version, config): (u64, Result<Route>),
        build: impl FnOnce(ClientBuilder) -> Result<Client>,
    ) -> Result<Client> {
        let mut slot = self.0.lock().map_err(app_settings::storage)?;
        if let Some((id, client)) = &*slot {
            if *id == version {
                return Ok(client.clone());
            }
        }
        let client = build(config?.configure(Client::builder())?)?;
        *slot = Some((version, client.clone()));
        Ok(client)
    }
}

#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) fn network_settings(window: tauri::WebviewWindow) -> Result<Route> {
    if window.label() != "main" {
        return Err(AppError::stale());
    }
    route()
}
#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) fn save_network_settings(window: tauri::WebviewWindow, settings: Route) -> Result<()> {
    if window.label() != "main" {
        return Err(AppError::stale());
    }
    settings
        .configure(Client::builder())?
        .build()
        .map_err(|_| invalid())?;
    let mut state = active()?;
    app_settings::atomic_write(
        &file()?,
        &serde_json::to_vec(&settings).map_err(app_settings::storage)?,
    )?;
    *state = (state.0.wrapping_add(1), Ok(settings));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn switching_pools_keeps_old_requests_and_never_falls_back() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let pool = Pool::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let build = |b: ClientBuilder| {
            b.timeout(std::time::Duration::from_secs(2))
                .build()
                .map_err(AppError::network)
        };
        let old = pool.for_route((0, Ok(Route::Direct)), build).unwrap();
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap();
        let custom = Route::Custom {
            address: format!("http://{closed}"),
        };
        let new = pool.for_route((1, Ok(custom)), build).unwrap();
        let url = format!("http://{addr}/");
        assert!(new.get(&url).send().await.is_err());
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0; 512];
            let n = s.read(&mut buf).await.unwrap();
            assert!(buf[..n].starts_with(b"GET / HTTP/"));
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        });
        assert!(old.get(url).send().await.unwrap().status().is_success());
        server.await.unwrap();
    }
    #[test]
    fn reject_credentials_paths_and_invalid_proxy() {
        for a in [
            "socks5://host:42",
            "http://host",
            "http://host:0",
            "https://u:p@host:8080",
            "http://host:8888/a",
            "http://a:123?q=x",
        ] {
            assert!(Route::Custom { address: a.into() }
                .configure(Client::builder())
                .is_err());
        }
        for a in [
            "https://localhost:443",
            "http://[::1]:8888",
            "http://127.0.0.1:7890",
        ] {
            assert!(Route::Custom { address: a.into() }
                .configure(Client::builder())
                .is_ok());
        }
    }
    #[tokio::test]
    async fn proxy_routes_only_to_mock_listener() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for secure in [false, true] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let route = Route::Custom {
                address: format!(
                    "{}://{}",
                    if secure { "https" } else { "http" },
                    listener.local_addr().unwrap()
                ),
            };
            let client = route
                .configure(Client::builder())
                .unwrap()
                .timeout(std::time::Duration::from_secs(3))
                .build()
                .unwrap();
            let task = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = [0u8; 1024];
                let n = socket.read(&mut bytes).await.unwrap();
                if secure {
                    assert_eq!(bytes[0], 22)
                } else {
                    assert!(bytes[..n].starts_with(b"CONNECT fixture.invalid:443 "));
                    socket
                        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                        .await
                        .unwrap();
                }
            });
            assert!(client.get("https://fixture.invalid/").send().await.is_err());
            tokio::time::timeout(std::time::Duration::from_secs(4), task)
                .await
                .unwrap()
                .unwrap();
        }
    }
}
