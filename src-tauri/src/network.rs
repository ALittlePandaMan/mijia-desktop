//! Application-scoped routing for Xiaomi HTTP only. No process environment changes.
use crate::{
    app_settings,
    error::{AppError, Result},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{header::HeaderValue, Client, ClientBuilder, Proxy, Url};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    sync::{Arc, Mutex, OnceLock},
};
use zeroize::Zeroizing;

// Credentials are bound to one exact proxy endpoint. The OS vault stores both
// fields; neither a plaintext password nor a prepared header belongs in JSON.
pub(crate) struct Credentials {
    pub(crate) username: String,
    pub(crate) password: Zeroizing<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Route {
    #[default]
    System,
    Direct,
    Custom {
        address: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential: Option<String>,
        #[serde(skip)]
        auth: Option<Arc<Credentials>>,
    },
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum NetworkChange {
    System {},
    Direct {},
    Custom {
        address: String,
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
        #[serde(default, rename = "keepPassword")]
        keep_password: bool,
    },
}

#[derive(Serialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub(crate) enum NetworkView {
    System,
    Direct,
    Custom {
        address: String,
        username: String,
        #[serde(rename = "hasPassword")]
        has_password: bool,
    },
}

fn invalid() -> AppError {
    AppError::invalid("请填写有效的 HTTP 或 HTTPS 代理地址和端口。")
}

fn auth_error() -> AppError {
    AppError::new(
        "proxyCredentials",
        "无法读取或保存代理凭据，请检查系统凭据管理器。",
        true,
    )
}

impl Credentials {
    fn new(username: String, password: Zeroizing<String>) -> Result<Self> {
        if username.trim().is_empty()
            || username.contains(':')
            || username.len() > 256
            || password.len() > 1024
            || username
                .chars()
                .chain(password.chars())
                .any(char::is_control)
        {
            return Err(AppError::invalid("请检查代理用户名和密码。"));
        }
        Ok(Self { username, password })
    }
}

trait Vault {
    fn read(&self, id: &str) -> Result<Zeroizing<Vec<u8>>>;
    fn write(&self, id: &str, bytes: &[u8]) -> Result<()>;
    fn remove(&self, id: &str);
}

struct SystemVault;
impl SystemVault {
    fn entry(id: &str) -> Result<keyring::Entry> {
        let key = uuid::Uuid::parse_str(id).map_err(|_| auth_error())?;
        keyring::Entry::new("io.mijiadesktop.client.proxy.v1", &key.to_string())
            .map_err(|_| auth_error())
    }
}
impl Vault for SystemVault {
    fn read(&self, id: &str) -> Result<Zeroizing<Vec<u8>>> {
        Self::entry(id)?
            .get_secret()
            .map(Zeroizing::new)
            .map_err(|_| auth_error())
    }
    fn write(&self, id: &str, bytes: &[u8]) -> Result<()> {
        Self::entry(id)?.set_secret(bytes).map_err(|_| auth_error())
    }
    fn remove(&self, id: &str) {
        if let Ok(entry) = Self::entry(id) {
            let _ = entry.delete_credential();
        }
    }
}

impl Route {
    fn view(&self) -> NetworkView {
        match self {
            Self::System => NetworkView::System,
            Self::Direct => NetworkView::Direct,
            Self::Custom { address, auth, .. } => NetworkView::Custom {
                address: address.clone(),
                username: auth
                    .as_ref()
                    .map(|a| a.username.clone())
                    .unwrap_or_default(),
                has_password: auth.as_ref().is_some_and(|a| !a.password.is_empty()),
            },
        }
    }

    pub(crate) fn configure(&self, builder: ClientBuilder) -> Result<ClientBuilder> {
        Ok(match self {
            Self::System => builder,
            Self::Direct => builder.no_proxy(),
            Self::Custom {
                address,
                credential,
                auth,
            } => {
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
                if credential.is_some() != auth.is_some() {
                    return Err(invalid());
                }
                let mut proxy = Proxy::all(url).map_err(|_| invalid())?;
                if let Some(auth) = auth {
                    let pair =
                        Zeroizing::new(format!("{}:{}", auth.username, auth.password.as_str()));
                    let mut encoded = Zeroizing::new(String::from("Basic "));
                    STANDARD.encode_string(pair.as_bytes(), &mut encoded);
                    let mut header = HeaderValue::from_str(&encoded).map_err(|_| invalid())?;
                    header.set_sensitive(true);
                    proxy = proxy.custom_http_auth(header);
                }
                builder.no_proxy().proxy(proxy)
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
    restore(&bytes, &SystemVault)
}

fn restore(bytes: &[u8], vault: &impl Vault) -> Result<Route> {
    let mut route: Route = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if let Route::Custom {
        address,
        credential: Some(id),
        auth,
    } = &mut route
    {
        let secret = vault.read(id)?;
        let raw = std::str::from_utf8(&secret).map_err(|_| auth_error())?;
        let (endpoint, pair) = raw.split_once('\0').ok_or_else(auth_error)?;
        let (username, password) = pair.split_once('\0').ok_or_else(auth_error)?;
        if endpoint != address {
            return Err(auth_error());
        }
        *auth = Some(Arc::new(Credentials::new(
            username.to_owned(),
            Zeroizing::new(password.to_owned()),
        )?));
    }
    let _ = route.configure(Client::builder())?;
    Ok(route)
}

fn save_route(
    current: Option<&Route>,
    change: NetworkChange,
    vault: &impl Vault,
    persist: impl FnOnce(&[u8]) -> Result<()>,
) -> Result<Route> {
    let next = match change {
        NetworkChange::System {} => Route::System,
        NetworkChange::Direct {} => Route::Direct,
        NetworkChange::Custom {
            address,
            username,
            password,
            keep_password,
        } => {
            let password = Zeroizing::new(password);
            if keep_password {
                // A stale UI must never forward a stored password to another host or account.
                return match current {
                    Some(
                        route @ Route::Custom {
                            address: old,
                            auth: Some(auth),
                            ..
                        },
                    ) if *old == address
                        && auth.username == username
                        && password.is_empty()
                        && !auth.password.is_empty() =>
                    {
                        Ok(route.clone())
                    }
                    _ => Err(auth_error()),
                };
            }
            let auth = if username.is_empty() && password.is_empty() {
                None
            } else {
                Some(Arc::new(Credentials::new(username, password)?))
            };
            Route::Custom {
                address,
                credential: auth.as_ref().map(|_| uuid::Uuid::new_v4().to_string()),
                auth,
            }
        }
    };
    next.configure(Client::builder())?
        .build()
        .map_err(|_| invalid())?;
    let bytes = serde_json::to_vec(&next).map_err(app_settings::storage)?;
    // Stage a new entry before the atomic switch. An existing login attempt keeps
    // its in-memory route even after the superseded vault entry is removed.
    let staged = if let Route::Custom {
        address,
        credential: Some(id),
        auth: Some(auth),
    } = &next
    {
        let secret = Zeroizing::new(format!(
            "{address}\0{}\0{}",
            auth.username,
            auth.password.as_str()
        ));
        vault.write(id, secret.as_bytes())?;
        Some(id)
    } else {
        None
    };
    if let Err(error) = persist(&bytes) {
        if let Some(id) = staged {
            vault.remove(id);
        }
        return Err(error);
    }
    if let Some(Route::Custom {
        credential: Some(old),
        ..
    }) = current
    {
        vault.remove(old);
    }
    Ok(next)
}
static ACTIVE: OnceLock<Mutex<(u64, Result<Route>)>> = OnceLock::new();
fn active() -> Result<std::sync::MutexGuard<'static, (u64, Result<Route>)>> {
    ACTIVE
        .get_or_init(|| Mutex::new((0, load())))
        .lock()
        .map_err(app_settings::storage)
}
#[cfg(all(windows, feature="desktop"))]
pub(crate) fn reload_worker_route() -> Result<String> {
    let mut state = active()?;
    *state = (state.0.wrapping_add(1), load());
    state.1.as_ref().map(crate::mcp_core::fingerprint).map_err(Clone::clone)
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
pub(crate) fn network_settings(window: tauri::WebviewWindow) -> Result<NetworkView> {
    if window.label() != "main" {
        return Err(AppError::stale());
    }
    Ok(route()?.view())
}
#[cfg(feature = "desktop")]
#[tauri::command]
pub(crate) async fn save_network_settings(
    window: tauri::WebviewWindow,
    settings: NetworkChange,
) -> Result<NetworkView> {
    if window.label() != "main" {
        return Err(AppError::stale());
    }
    #[cfg(windows)]
    return crate::notifications::change_route(|| commit_network_settings(settings)).await;
    #[cfg(not(windows))]
    commit_network_settings(settings)
}

#[cfg(feature = "desktop")]
fn commit_network_settings(settings: NetworkChange) -> Result<NetworkView> {
    let mut state = active()?;
    let next = save_route(state.1.as_ref().ok(), settings, &SystemVault, |bytes| {
        app_settings::atomic_write(&file()?, bytes)
    })?;
    let view = next.view();
    *state = (state.0.wrapping_add(1), Ok(next));
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::HashMap};

    #[derive(Default)]
    struct MockVault(RefCell<HashMap<String, Vec<u8>>>);
    impl Vault for MockVault {
        fn read(&self, id: &str) -> Result<Zeroizing<Vec<u8>>> {
            self.0
                .borrow()
                .get(id)
                .cloned()
                .map(Zeroizing::new)
                .ok_or_else(auth_error)
        }
        fn write(&self, id: &str, value: &[u8]) -> Result<()> {
            self.0.borrow_mut().insert(id.into(), value.to_vec());
            Ok(())
        }
        fn remove(&self, id: &str) {
            self.0.borrow_mut().remove(id);
        }
    }
    fn custom(address: &str, username: &str, password: &str, keep_password: bool) -> NetworkChange {
        NetworkChange::Custom {
            address: address.into(),
            username: username.into(),
            password: password.into(),
            keep_password,
        }
    }
    #[test]
    fn proxy_secrets_are_scoped_redacted_and_replaced_atomically() {
        let vault = MockVault::default();
        let url = "https://proxy.invalid:8888";
        let old = restore(
            br#"{"mode":"custom","address":"http://localhost:8080"}"#,
            &vault,
        )
        .unwrap();
        assert!(matches!(
            old.view(),
            NetworkView::Custom {
                has_password: false,
                ..
            }
        ));
        let mut file = vec![];
        let active = save_route(
            Some(&old),
            custom(url, "sample-user", "test:pass@", false),
            &vault,
            |v| {
                file = v.to_vec();
                Ok(())
            },
        )
        .unwrap();
        let json = String::from_utf8(file.clone()).unwrap();
        assert!(!json.contains("test:pass@") && !json.contains("sample-user"));
        let reloaded = restore(&file, &vault).unwrap();
        let view = serde_json::to_value(reloaded.view()).unwrap();
        assert_eq!(
            view,
            serde_json::json!({"mode":"custom","address":url,"username":"sample-user","hasPassword":true})
        );
        assert!(restore(
            json.replace("proxy.invalid", "other.invalid").as_bytes(),
            &vault
        )
        .is_err());
        assert!(restore(&file, &MockVault::default()).is_err());
        assert!(save_route(
            Some(&active),
            custom(url, "sample-user", "", true),
            &vault,
            |_| panic!()
        )
        .is_ok());
        for change in [
            custom("https://other.invalid:8888", "sample-user", "", true),
            custom(url, "someone-else", "", true),
            custom(url, "sample-user", "replacement", true),
            custom(url, "name:bad", "pass", false),
            custom(url, "", "pass", false),
            custom(url, "name", "pass\n", false),
        ] {
            assert!(save_route(Some(&active), change, &vault, |_| panic!()).is_err());
        }
        assert!(save_route(
            Some(&active),
            custom(url, "new", "new-pass", false),
            &vault,
            |_| Err(invalid())
        )
        .is_err());
        assert_eq!(vault.0.borrow().len(), 1);
        assert!(restore(&file, &vault).is_ok());
        let replaced = save_route(Some(&active), custom(url, "new", "", false), &vault, |_| {
            Ok(())
        })
        .unwrap();
        assert_eq!(vault.0.borrow().len(), 1);
        assert!(restore(&file, &vault).is_err());
        save_route(
            Some(&replaced),
            NetworkChange::Direct {},
            &vault,
            |_| Ok(()),
        )
        .unwrap();
        assert!(vault.0.borrow().is_empty());
        assert!(serde_json::from_str::<NetworkChange>(
            r#"{"mode":"direct","password":"unexpected"}"#
        )
        .is_err());
    }

    #[tokio::test]
    async fn authenticated_proxy_sets_only_proxy_auth_for_http_and_connect() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for (scheme, username, password) in [
            ("http", "user", "s%20:cr@t"),
            ("https", "user", "s%20:cr@t"),
            ("https", "user", ""),
            ("https", "", ""),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let vault = MockVault::default();
            let mut file = vec![];
            save_route(
                None,
                custom(
                    &format!("http://{}", listener.local_addr().unwrap()),
                    username,
                    password,
                    false,
                ),
                &vault,
                |bytes| {
                    file = bytes.to_vec();
                    Ok(())
                },
            )
            .unwrap();
            let client = restore(&file, &vault)
                .unwrap()
                .configure(Client::builder())
                .unwrap()
                .timeout(std::time::Duration::from_secs(3))
                .build()
                .unwrap();
            let mock = async {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = vec![];
                while !buf.ends_with(b"\r\n\r\n") {
                    assert!(buf.len() < 4096);
                    buf.push(socket.read_u8().await.unwrap());
                }
                let req = String::from_utf8(buf).unwrap();
                assert!(req.starts_with(if scheme == "https" {
                    "CONNECT fixture.invalid:443 "
                } else {
                    "GET http://fixture.invalid/ "
                }));
                assert!(!req.to_ascii_lowercase().contains("\r\nauthorization:"));
                let auth = req.lines().find_map(|s| {
                    s.split_once(':')
                        .filter(|(key, _)| key.eq_ignore_ascii_case("proxy-authorization"))
                        .map(|(_, v)| v.trim())
                });
                if username.is_empty() {
                    assert!(auth.is_none());
                } else {
                    assert_eq!(
                        auth.unwrap(),
                        format!(
                            "Basic {}",
                            STANDARD.encode(format!("{username}:{password}"))
                        )
                    );
                }
                socket.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
            };
            let send = client.get(format!("{scheme}://fixture.invalid/")).send();
            let (res, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                tokio::join!(send, mock)
            })
            .await
            .unwrap();
            if scheme == "https" {
                assert!(res.is_err())
            } else {
                assert_eq!(res.unwrap().status(), 407)
            }
        }
    }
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
            credential: None,
            auth: None,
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
            assert!(Route::Custom {
                address: a.into(),
                credential: None,
                auth: None
            }
            .configure(Client::builder())
            .is_err());
        }
        for a in [
            "https://localhost:443",
            "http://[::1]:8888",
            "http://127.0.0.1:7890",
        ] {
            assert!(Route::Custom {
                address: a.into(),
                credential: None,
                auth: None
            }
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
                credential: None,
                auth: None,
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
