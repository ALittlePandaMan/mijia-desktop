use super::mqtt::{Fault, Wire};
use crate::network::{self, Route};
use base64::{engine::general_purpose::STANDARD, Engine};
#[cfg(windows)]
use std::ptr::null;
use std::sync::Arc;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_rustls::TlsConnector;
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{GetLastError, GlobalFree},
    Networking::WinHttp::*,
};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Fault>;
pub fn tls() -> TlsConnector {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    TlsConnector::from(Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ))
}
async fn encrypt(socket: Wire, host: &str, tls: &TlsConnector) -> Result<Wire> {
    let name =
        rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| Fault::Route)?;
    Ok(Box::new(
        tls.connect(name, socket)
            .await
            .map_err(|_| Fault::Network)?,
    ))
}
pub async fn connect(host: &str, port: u16) -> Result<Wire> {
    let route = network::route().map_err(|_| Fault::Route)?;
    let h = host.to_owned();
    let system = if matches!(route, Route::System) {
        tokio::task::spawn_blocking(move || system_proxy(&h, port))
            .await
            .map_err(|_| Fault::Route)??
    } else {
        None
    };
    dial(host, port, route, system, &tls()).await
}
pub(super) async fn dial(
    host: &str,
    port: u16,
    route: Route,
    system: Option<String>,
    tls: &TlsConnector,
) -> Result<Wire> {
    let proxy = match &route {
        Route::System => system,
        Route::Direct => None,
        Route::Custom { address, .. } => {
            let _ = route
                .configure(reqwest::Client::builder())
                .map_err(|_| Fault::Route)?;
            Some(address.clone())
        }
    };
    let socket: Wire = if let Some(address) = proxy {
        let url = url::Url::parse(&address).map_err(|_| Fault::Route)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.path() != "/"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Fault::Route);
        }
        let server = url.host_str().ok_or(Fault::Route)?.trim_matches(['[', ']']);
        let mut stream: Wire = Box::new(
            TcpStream::connect((server, url.port_or_known_default().ok_or(Fault::Route)?))
                .await
                .map_err(|_| Fault::Route)?,
        );
        if url.scheme() == "https" {
            stream = encrypt(stream, server, tls).await?
        }
        let mut request = Zeroizing::new(format!(
            "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n"
        ));
        if let Route::Custom {
            auth: Some(auth), ..
        } = &route
        {
            let raw = Zeroizing::new(format!("{}:{}", auth.username, auth.password.as_str()));
            let token = Zeroizing::new(STANDARD.encode(raw.as_bytes()));
            request.push_str("Proxy-Authorization: Basic ");
            request.push_str(&token);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");
        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|_| Fault::Route)?;
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() >= 8192 {
                return Err(Fault::Route);
            }
            head.push(stream.read_u8().await.map_err(|_| Fault::Route)?)
        }
        let line = std::str::from_utf8(&head)
            .map_err(|_| Fault::Route)?
            .lines()
            .next()
            .ok_or(Fault::Route)?;
        let mut parts = line.split_ascii_whitespace();
        if !matches!(parts.next(), Some("HTTP/1.0" | "HTTP/1.1")) || parts.next() != Some("200") {
            return Err(Fault::Route);
        }
        stream
    } else {
        Box::new(
            TcpStream::connect((host, port))
                .await
                .map_err(|_| Fault::Network)?,
        )
    };
    encrypt(socket, host, tls).await
}

#[cfg(any(windows, test))]
fn choose(server: &str, bypass: &str, host: &str) -> Result<Option<String>> {
    let mut general = None;
    let mut secure = None;
    for endpoint in server.split([';', ' ']).filter(|s| !s.is_empty()) {
        match endpoint.split_once('=') {
            Some((key, v)) if key.eq_ignore_ascii_case("https") => secure = Some(v),
            Some(_) => {}
            None if general.is_none() => general = Some(endpoint),
            _ => {}
        }
    }
    let addr = secure.or(general).ok_or(Fault::Route)?;
    if addr.is_empty() {
        return Err(Fault::Route);
    }
    let address = if addr.contains("://") {
        addr.to_string()
    } else {
        format!("http://{addr}")
    };
    let url = url::Url::parse(&address).map_err(|_| Fault::Route)?;
    if url.host().is_none() || !matches!(url.scheme(), "http" | "https") {
        return Err(Fault::Route);
    }
    let host = host.to_ascii_lowercase();
    if bypass.split([';', ' ']).any(|s| {
        s.eq_ignore_ascii_case(&host)
            || s == "*"
            || s.strip_prefix("*.").is_some_and(|v| {
                !v.is_empty()
                    && host
                        .strip_suffix(&format!(".{}", v.to_ascii_lowercase()))
                        .is_some_and(|prefix| !prefix.is_empty() && !prefix.ends_with('.'))
            })
    }) {
        return Ok(None);
    }
    Ok(Some(address))
}
#[cfg(any(not(windows), test))]
fn host_bypassed(bypass: &str, host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    bypass
        .split([',', ';', ' ', '\t', '\r', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .any(|raw| {
            let entry = raw.split_once(':').map(|(h, _)| h).unwrap_or(raw);
            if entry == "*" || entry.eq_ignore_ascii_case(&host) {
                return true;
            }
            let suffix = entry
                .strip_prefix("*.")
                .or_else(|| entry.strip_prefix('.'));
            suffix.is_some_and(|v| {
                !v.is_empty()
                    && host
                        .strip_suffix(&format!(".{}", v.to_ascii_lowercase()))
                        .is_some_and(|prefix| !prefix.is_empty() && !prefix.ends_with('.'))
            })
        })
}
#[cfg(any(not(windows), test))]
fn parse_unix_proxy_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(Fault::Route);
    }
    let address = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let url = url::Url::parse(&address).map_err(|_| Fault::Route)?;
    if url.host().is_none()
        || !matches!(url.scheme(), "http" | "https")
        || url.port_or_known_default().is_none()
    {
        return Err(Fault::Route);
    }
    Ok(address)
}
#[cfg(any(not(windows), test))]
fn choose_unix_env(
    https: Option<&str>,
    all: Option<&str>,
    http: Option<&str>,
    no_proxy: Option<&str>,
    host: &str,
) -> Result<Option<String>> {
    let selected = [https, all, http]
        .into_iter()
        .flatten()
        .find(|v| !v.trim().is_empty());
    let Some(raw) = selected else {
        return Ok(None);
    };
    let address = parse_unix_proxy_url(raw)?;
    if no_proxy.is_some_and(|list| host_bypassed(list, host)) {
        return Ok(None);
    }
    Ok(Some(address))
}
#[cfg(any(target_os = "macos", test))]
fn parse_scutil_proxy(output: &str, host: &str) -> Result<Option<String>> {
    let mut https_enabled = false;
    let mut https_host = None::<String>;
    let mut https_port = None::<u16>;
    let mut http_enabled = false;
    let mut http_host = None::<String>;
    let mut http_port = None::<u16>;
    let mut exceptions = Vec::<String>::new();
    let mut in_exceptions = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("ExceptionsList") && trimmed.contains('{') {
            in_exceptions = true;
            continue;
        }
        if in_exceptions {
            if trimmed == "}" {
                in_exceptions = false;
            } else if let Some((_, value)) = trimmed.split_once(':') {
                let item = value.trim();
                if !item.is_empty() {
                    exceptions.push(item.to_string());
                }
            }
            continue;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "HTTPSEnable" => https_enabled = value == "1",
            "HTTPSProxy" if !value.is_empty() => https_host = Some(value.to_string()),
            "HTTPSPort" => https_port = value.parse::<u16>().ok(),
            "HTTPEnable" => http_enabled = value == "1",
            "HTTPProxy" if !value.is_empty() => http_host = Some(value.to_string()),
            "HTTPPort" => http_port = value.parse::<u16>().ok(),
            _ => {}
        }
    }
    let endpoint = if https_enabled {
        let (Some(h), Some(p)) = (https_host, https_port) else {
            return Err(Fault::Route);
        };
        Some(format!("http://{h}:{p}"))
    } else if http_enabled {
        let (Some(h), Some(p)) = (http_host, http_port) else {
            return Err(Fault::Route);
        };
        Some(format!("http://{h}:{p}"))
    } else {
        None
    };
    let Some(raw) = endpoint else {
        return Ok(None);
    };
    let address = parse_unix_proxy_url(&raw)?;
    if exceptions.iter().any(|entry| host_bypassed(entry, host)) {
        return Ok(None);
    }
    Ok(Some(address))
}
#[cfg(windows)]
fn system_proxy(host: &str, port: u16) -> Result<Option<String>> {
    // WinHTTP returns GlobalAlloc strings, including the PAC-resolved response.
    unsafe fn take(p: *mut u16) -> Result<String> {
        if p.is_null() {
            return Ok(String::new());
        }
        let text = windows::core::PCWSTR(p)
            .to_string()
            .map_err(|_| Fault::Route);
        GlobalFree(p.cast());
        text
    }
    unsafe {
        let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        if WinHttpGetIEProxyConfigForCurrentUser(&mut config) == 0 {
            return Err(Fault::Route);
        }
        let server = take(config.lpszProxy);
        let bypass = take(config.lpszProxyBypass);
        let script = take(config.lpszAutoConfigUrl);
        let (server, bypass, script) = (server?, bypass?, script?);
        if script.is_empty() && !server.is_empty() {
            return choose(&server, &bypass, host);
        }
        if script.is_empty() && config.fAutoDetect == 0 {
            return Ok(None);
        }
        let session = WinHttpOpen(null(), WINHTTP_ACCESS_TYPE_NO_PROXY, null(), null(), 0);
        if session.is_null() {
            return Err(Fault::Route);
        }
        let mut options = WINHTTP_AUTOPROXY_OPTIONS::default();
        let pac = windows::core::HSTRING::from(script.as_str());
        if !script.is_empty() {
            options.dwFlags = WINHTTP_AUTOPROXY_CONFIG_URL;
            options.lpszAutoConfigUrl = pac.as_ptr()
        } else {
            options.dwFlags = WINHTTP_AUTOPROXY_AUTO_DETECT;
            options.dwAutoDetectFlags =
                WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A
        }
        let mut info = WINHTTP_PROXY_INFO::default();
        let target = windows::core::HSTRING::from(format!("https://{host}:{port}/"));
        let ok = WinHttpGetProxyForUrl(session, target.as_ptr(), &mut options, &mut info);
        let err = GetLastError();
        WinHttpCloseHandle(session);
        let result = take(info.lpszProxy);
        let skip = take(info.lpszProxyBypass);
        let (result, skip) = (result?, skip?);
        if ok == 0 {
            // No WPAD server configured, and no explicit PAC or static proxy.
            if err == ERROR_WINHTTP_AUTODETECTION_FAILED && script.is_empty() && server.is_empty() {
                return Ok(None);
            }
            return Err(Fault::Route);
        }
        match info.dwAccessType {
            WINHTTP_ACCESS_TYPE_NO_PROXY => Ok(None),
            WINHTTP_ACCESS_TYPE_NAMED_PROXY => choose(&result, &skip, host),
            _ => Err(Fault::Route),
        }
    }
}
#[cfg(not(windows))]
fn system_proxy(host: &str, _port: u16) -> Result<Option<String>> {
    let env_any = |a: &str, b: &str| std::env::var(a).ok().or_else(|| std::env::var(b).ok());
    let https = env_any("HTTPS_PROXY", "https_proxy");
    let all = env_any("ALL_PROXY", "all_proxy");
    let http = env_any("HTTP_PROXY", "http_proxy");
    let no_proxy = env_any("NO_PROXY", "no_proxy");
    if let Some(proxy) = choose_unix_env(
        https.as_deref(),
        all.as_deref(),
        http.as_deref(),
        no_proxy.as_deref(),
        host,
    )? {
        return Ok(Some(proxy));
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("/usr/sbin/scutil")
            .arg("--proxy")
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                return parse_scutil_proxy(&text, host);
            }
        }
    }
    Ok(None)
}

#[test]
fn unix_proxy_env_and_scutil_preserve_subdomain_boundaries() {
    assert_eq!(
        choose_unix_env(
            Some("http://127.0.0.1:7890"),
            None,
            None,
            Some("*.IO.MI.COM"),
            "mqtt.io.mi.com"
        )
        .unwrap(),
        None
    );
    assert_eq!(
        choose_unix_env(
            Some("http://127.0.0.1:7890"),
            None,
            None,
            Some("*.IO.MI.COM"),
            "evil-io.mi.com"
        )
        .unwrap()
        .as_deref(),
        Some("http://127.0.0.1:7890")
    );
    assert!(choose_unix_env(Some("socks5://127.0.0.1:1080"), None, None, None, "mqtt.io.mi.com").is_err());

    let scutil = r#"
<dictionary> {
  ExceptionsList : <array> {
    0 : *.local
    1 : *.IO.MI.COM
  }
  HTTPSEnable : 1
  HTTPSPort : 7890
  HTTPSProxy : 127.0.0.1
}
"#;
    assert_eq!(parse_scutil_proxy(scutil, "mqtt.io.mi.com").unwrap(), None);
    assert_eq!(
        parse_scutil_proxy(scutil, "evil-io.mi.com").unwrap().as_deref(),
        Some("http://127.0.0.1:7890")
    );
    assert_eq!(
        parse_scutil_proxy(scutil, "io.mi.com").unwrap().as_deref(),
        Some("http://127.0.0.1:7890")
    );
}

#[test]
fn system_proxy_matches_only_complete_subdomains() {
    let server = "http=other:80;HTTPS=127.0.0.1:7890";
    for (pattern, host) in [
        ("*.IO.MI.COM", "mqtt.io.mi.com"),
        ("*.io.mi.com", "MQTT.IO.MI.COM"),
        ("*.Io.Mi.Com", "a.B.io.MI.com"),
    ] {
        assert_eq!(choose(server, pattern, host).unwrap(), None);
    }
    for host in [
        "evil-io.mi.com",
        "io.mi.com",
        "io.mi.com.example.org",
        ".io.mi.com",
        "evilio.mi.com",
    ] {
        assert_eq!(
            choose(server, "*.IO.MI.COM", host).unwrap().as_deref(),
            Some("http://127.0.0.1:7890")
        );
    }
    assert!(choose("HTTPS=", "*", "mqtt.io.mi.com").is_err());
}
