//! 3-Tier Network Sandbox, Anti-DNS-Rebinding / Anti-SSRF Guard, Host Internal Port Blacklist,
//! Stateful HAP-IP AEAD Encrypted TCP Stream, mDNS Browser, and MQTT Client
//! (Architecture Plan Sections 3.4 & 5.1).
//!
//! Security invariants enforced strictly before EVERY socket connect / HTTP request / redirect hop:
//! - `net.public`: domain whitelist + HTTPS/WSS only + DNS resolves -> ALL returned IPs checked
//!   against public-routable predicate (blocks 127/8, ::1, 0.0.0.0, ::, RFC1918, 169.254/16,
//!   fc00::/7, fe80::/10, CGNAT 100.64/10, multicast/unspecified) + manual hop-by-hop redirect
//!   re-validation + cookie-free `reqwest::Client` (never attaches Xiaomi cookies).
//! - `net.lan`: RFC1918, IPv6 ULA / link-local, or LAN multicast ONLY; NEVER loopback or 0.0.0.0.
//!   Optional CIDR scoping enforced when `net.lan = { cidrs: [...] }`.
//! - `net.loopback`: `127.0.0.1` / `::1` ONLY on explicitly declared `ports` AND NEVER matching
//!   dynamic host internal ports (`app_settings.mcp.local_port` default `8765`, `ui-inspect` `9223`,
//!   Vite dev `1420`, active OAuth callback port) -> hard `FORBIDDEN_HOST_PORT`.
//! - `tcpHandle.upgradeAead({ cipher: 'chacha20-poly1305', txKey, rxKey, framing: 'hap-1024' })`:
//!   Rust dedicated async task owns the 64-bit monotonic TX/RX nonces and serialized ChaCha20-Poly1305
//!   encrypt/decrypt queues; JS receives/sends plaintext `Uint8Array` only.
use super::{
    backend::BackendError,
    manifest::{NetLanPermission, NetPermissions},
};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
    sync::{mpsc, oneshot},
};
use url::Url;

pub const UI_INSPECT_PORT: u16 = 9223;
pub const VITE_DEV_PORT: u16 = 1420;
pub const DEFAULT_MCP_PORT: u16 = 8765;
pub const MAX_HTTP_REDIRECTS: usize = 5;
pub const MAX_HTTP_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
pub const HAP_CHUNK_MAX_PLAIN_BYTES: usize = 1024;
pub const HAP_AUTH_TAG_BYTES: usize = 16;
pub const MAX_NET_SOCKETS_PER_PLUGIN: usize = 32;

pub type NetDataCallback = Arc<dyn Fn(Vec<u8>) + Send + Sync + 'static>;
pub type MqttMessageCallback = Arc<dyn Fn(String, Vec<u8>) + Send + Sync + 'static>;

/// Dynamic host internal port blacklist provider (reads live `app_settings.mcp.local_port`
/// + fixed internal debug/callback ports + active OAuth callback port).
#[derive(Clone)]
pub struct HostPortBlacklist {
    mcp_port_fn: Arc<dyn Fn() -> u16 + Send + Sync>,
    extra_ports: Arc<Mutex<BTreeSet<u16>>>,
}

impl Default for HostPortBlacklist {
    fn default() -> Self {
        Self::new(Arc::new(|| DEFAULT_MCP_PORT))
    }
}

impl HostPortBlacklist {
    pub fn new(mcp_port_fn: Arc<dyn Fn() -> u16 + Send + Sync>) -> Self {
        Self {
            mcp_port_fn,
            extra_ports: Arc::new(Mutex::new(BTreeSet::new())),
        }
    }

    pub fn add_dynamic_port(&self, port: u16) {
        if port > 0 {
            self.extra_ports.lock().unwrap().insert(port);
        }
    }

    pub fn remove_dynamic_port(&self, port: u16) {
        self.extra_ports.lock().unwrap().remove(&port);
    }

    pub fn forbidden_ports(&self) -> BTreeSet<u16> {
        let mut ports = self.extra_ports.lock().unwrap().clone();
        ports.insert((self.mcp_port_fn)());
        ports.insert(DEFAULT_MCP_PORT);
        ports.insert(UI_INSPECT_PORT);
        ports.insert(VITE_DEV_PORT);
        ports
    }

    pub fn is_forbidden(&self, port: u16) -> bool {
        self.forbidden_ports().contains(&port)
    }
}

/// Unwraps IPv4-mapped IPv6 (`::ffff:a.b.c.d`) so SSRF filters can NEVER be bypassed via v6 mapping.
pub fn canonicalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        IpAddr::V4(v4) => IpAddr::V4(v4),
    }
}

pub fn is_loopback_ip(ip: IpAddr) -> bool {
    match canonicalize_ip(ip) {
        IpAddr::V4(v4) => v4.is_loopback(), // 127.0.0.0/8
        IpAddr::V6(v6) => v6.is_loopback(), // ::1
    }
}

pub fn is_unspecified_ip(ip: IpAddr) -> bool {
    match canonicalize_ip(ip) {
        IpAddr::V4(v4) => v4.is_unspecified() || v4.octets()[0] == 0, // 0.0.0.0/8
        IpAddr::V6(v6) => v6.is_unspecified(),                        // ::
    }
}

pub fn is_rfc1918_or_local_lan_ip(ip: IpAddr) -> bool {
    match canonicalize_ip(ip) {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            let rfc1918 = a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168);
            let link_local = a == 169 && b == 254;
            let multicast = v4.is_multicast();
            let broadcast = v4.is_broadcast();
            (rfc1918 || link_local || multicast || broadcast) && !v4.is_loopback() && !v4.is_unspecified()
        }
        IpAddr::V6(v6) => {
            let seg0 = v6.segments()[0];
            let ula = (seg0 & 0xfe00) == 0xfc00; // fc00::/7
            let link_local = (seg0 & 0xffc0) == 0xfe80; // fe80::/10
            let multicast = v6.is_multicast();
            (ula || link_local || multicast) && !v6.is_loopback() && !v6.is_unspecified()
        }
    }
}

/// Strictly true ONLY for globally routable public Internet IPs.
/// Rejects loopback, unspecified, RFC1918, link-local (169.254/16 AWS IMDS), CGNAT (100.64/10),
/// IPv6 ULA (`fc00::/7`), IPv6 link-local (`fe80::/10`), multicast, broadcast, documentation/reserved.
pub fn is_public_routable_ip(ip: IpAddr) -> bool {
    match canonicalize_ip(ip) {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            if v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || a == 0
                || (a == 100 && (64..=127).contains(&b)) // RFC 6598 CGNAT
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 0 && c == 2)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 240
            {
                return false;
            }
            true
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            if v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00 // ULA fc00::/7
                || (seg[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
                || (seg[0] == 0x2001 && seg[1] == 0x0db8) // documentation
            {
                return false;
            }
            true
        }
    }
}

pub fn ip_matches_cidr(ip: IpAddr, cidr: &str) -> bool {
    let Some((net_str, prefix_str)) = cidr.trim().split_once('/') else {
        return false;
    };
    let Ok(prefix) = prefix_str.parse::<u32>() else {
        return false;
    };
    match (canonicalize_ip(ip), net_str.parse::<IpAddr>().ok().map(canonicalize_ip)) {
        (IpAddr::V4(addr), Some(IpAddr::V4(net))) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0u32
            } else {
                !0u32 << (32 - prefix)
            };
            (u32::from(addr) & mask) == (u32::from(net) & mask)
        }
        (IpAddr::V6(addr), Some(IpAddr::V6(net))) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0u128
            } else {
                !0u128 << (128 - prefix)
            };
            (u128::from(addr) & mask) == (u128::from(net) & mask)
        }
        _ => false,
    }
}

pub fn domain_matches_whitelist(host: &str, patterns: &[String]) -> bool {
    let host_l = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host_l.is_empty() || host_l.parse::<IpAddr>().is_ok() {
        return false;
    }
    patterns.iter().any(|pat| {
        let p = pat.trim().trim_end_matches('.').to_ascii_lowercase();
        if let Some(suffix) = p.strip_prefix("*.") {
            host_l.ends_with(&format!(".{suffix}")) && host_l.len() > suffix.len() + 1
        } else {
            host_l == p
        }
    })
}

/// Abstract DNS resolver so offline Red-Team tests can simulate DNS Rebinding attacks cleanly
/// without touching any external DNS server.
pub trait DnsResolver: Send + Sync + 'static {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        port: u16,
    ) -> super::backend::BoxFuture<'a, Result<Vec<SocketAddr>, BackendError>>;
}

#[derive(Default)]
pub struct SystemDnsResolver;

impl DnsResolver for SystemDnsResolver {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        port: u16,
    ) -> super::backend::BoxFuture<'a, Result<Vec<SocketAddr>, BackendError>> {
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((host, port))
                .await
                .map_err(|e| BackendError::new("NET_DNS_FAILED", format!("DNS 解析失败：{e}")))?
                .collect::<Vec<_>>();
            if addrs.is_empty() {
                return Err(BackendError::new("NET_DNS_FAILED", "DNS 未返回任何 IP 地址。"));
            }
            Ok(addrs)
        })
    }
}

/// Classification of the validated target after 3-tier `ctx.net` policy enforcement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidatedNetTier {
    Public,
    Lan,
    Loopback,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedNetTarget {
    pub tier: ValidatedNetTier,
    pub host: String,
    pub port: u16,
    pub resolved_addrs: Vec<SocketAddr>,
}

/// Merges required and optional `NetPermissions` from a plugin manifest.
pub fn merge_net_permissions(
    req: Option<&NetPermissions>,
    opt: Option<&NetPermissions>,
) -> NetPermissions {
    let mut domains = Vec::new();
    let mut lan: Option<NetLanPermission> = None;
    let mut ports = Vec::new();
    for src in [req, opt].into_iter().flatten() {
        if let Some(pub_p) = &src.public {
            for d in &pub_p.domains {
                if !domains.contains(d) {
                    domains.push(d.clone());
                }
            }
        }
        match (&lan, &src.lan) {
            (Some(NetLanPermission::Enabled(true)), _) => {}
            (_, Some(NetLanPermission::Enabled(true))) => {
                lan = Some(NetLanPermission::Enabled(true));
            }
            (Some(NetLanPermission::Scoped { cidrs: prev }), Some(NetLanPermission::Scoped { cidrs })) => {
                let mut merged = prev.clone();
                for c in cidrs {
                    if !merged.contains(c) {
                        merged.push(c.clone());
                    }
                }
                lan = Some(NetLanPermission::Scoped { cidrs: merged });
            }
            (None, Some(other)) => lan = Some(other.clone()),
            _ => {}
        }
        if let Some(lp) = &src.loopback {
            for &p in &lp.ports {
                if !ports.contains(&p) {
                    ports.push(p);
                }
            }
        }
    }
    NetPermissions {
        public: (!domains.is_empty()).then_some(super::manifest::NetPublicPermission { domains }),
        lan,
        loopback: (!ports.is_empty()).then_some(super::manifest::NetLoopbackPermission { ports }),
    }
}

/// Core 3-tier `ctx.net` policy gate shared by `net.fetch`, `net.connectTcp`, `net.mqtt`,
/// and every HTTP redirect hop.
pub async fn validate_net_target(
    perms: &NetPermissions,
    blacklist: &HostPortBlacklist,
    resolver: &dyn DnsResolver,
    scheme: Option<&str>,
    host: &str,
    port: u16,
) -> Result<ValidatedNetTarget, BackendError> {
    let trimmed_host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed_host.is_empty() || port == 0 {
        return Err(BackendError::new("INVALID_PARAMS", "网络目标主机或端口无效。"));
    }

    // Resolve host -> SocketAddrs first (or parse literal IP directly).
    let resolved_addrs: Vec<SocketAddr> = if let Ok(ip) = trimmed_host.parse::<IpAddr>() {
        vec![SocketAddr::new(ip, port)]
    } else if trimmed_host.eq_ignore_ascii_case("localhost") {
        vec![
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
        ]
    } else {
        resolver.resolve(trimmed_host, port).await?
    };

    if resolved_addrs.is_empty() {
        return Err(BackendError::new("NET_DNS_FAILED", "目标地址解析为空。"));
    }

    // 1. Check for ANY unspecified IP (`0.0.0.0`, `::`) -> unconditionally forbidden everywhere!
    if resolved_addrs.iter().any(|a| is_unspecified_ip(a.ip())) {
        return Err(BackendError::new(
            "PERMISSION_DENIED",
            "禁止连接未指定地址（0.0.0.0 / ::）。",
        ));
    }

    let any_loopback = resolved_addrs.iter().any(|a| is_loopback_ip(a.ip()));
    let all_loopback = resolved_addrs.iter().all(|a| is_loopback_ip(a.ip()));

    // 2. Host internal port hard blacklist — checked BEFORE loopback permission so even a plugin
    // declaring `net.loopback.ports = [8765]` or `9223` ALWAYS receives `FORBIDDEN_HOST_PORT`!
    if any_loopback && blacklist.is_forbidden(port) {
        return Err(BackendError::new(
            "FORBIDDEN_HOST_PORT",
            format!("禁止插件访问宿主保留本机端口 {port}（MCP / UI Inspect / OAuth / Dev）。"),
        ));
    }

    // 3. Loopback tier: ONLY allowed when explicitly declared in `net.loopback.ports` AND all IPs are loopback.
    if any_loopback {
        if !all_loopback {
            return Err(BackendError::new(
                "PERMISSION_DENIED",
                "目标域名同时解析到回环地址与非回环地址，疑似 DNS Rebinding，已拒绝。",
            ));
        }
        let allowed_ports = perms
            .loopback
            .as_ref()
            .map(|l| l.ports.as_slice())
            .unwrap_or(&[]);
        if allowed_ports.contains(&port) {
            return Ok(ValidatedNetTarget {
                tier: ValidatedNetTier::Loopback,
                host: trimmed_host.to_owned(),
                port,
                resolved_addrs,
            });
        }
        return Err(BackendError::new(
            "PERMISSION_DENIED",
            format!("访问回环地址端口 {port} 需要 manifest.permissions.net.loopback.ports 显式声明。"),
        ));
    }

    // 4. LAN tier: all resolved IPs are RFC1918 / IPv6 ULA / link-local / LAN multicast.
    let all_lan = resolved_addrs
        .iter()
        .all(|a| is_rfc1918_or_local_lan_ip(a.ip()));
    let any_non_public = resolved_addrs
        .iter()
        .any(|a| !is_public_routable_ip(a.ip()));

    if all_lan {
        match &perms.lan {
            Some(NetLanPermission::Enabled(true)) => {
                return Ok(ValidatedNetTarget {
                    tier: ValidatedNetTier::Lan,
                    host: trimmed_host.to_owned(),
                    port,
                    resolved_addrs,
                });
            }
            Some(NetLanPermission::Scoped { cidrs }) if !cidrs.is_empty() => {
                let all_match = resolved_addrs
                    .iter()
                    .all(|a| cidrs.iter().any(|c| ip_matches_cidr(a.ip(), c)));
                if all_match {
                    return Ok(ValidatedNetTarget {
                        tier: ValidatedNetTier::Lan,
                        host: trimmed_host.to_owned(),
                        port,
                        resolved_addrs,
                    });
                }
                return Err(BackendError::new(
                    "PERMISSION_DENIED",
                    "目标局域网地址不在 manifest.permissions.net.lan.cidrs 白名单内。",
                ));
            }
            _ => {
                return Err(BackendError::new(
                    "PERMISSION_DENIED",
                    "目标解析为局域网/链路本地私网地址（RFC1918/169.254/ULA），但插件未获 net.lan 授权（已拦截 SSRF / DNS Rebinding）。",
                ));
            }
        }
    }

    // 5. Public tier: strictly requires `net.public.domains` whitelist match, HTTPS/WSS when HTTP-based,
    //    AND EVERY resolved IP must be globally routable public IP (defeats DNS Rebinding / AWS IMDS!).
    if any_non_public {
        return Err(BackendError::new(
            "PERMISSION_DENIED",
            "目标 DNS 返回了非公网保留 IP（如私网/回环/169.254 链路本地），已拦截 DNS Rebinding。",
        ));
    }
    if let Some(s) = scheme {
        if !matches!(s, "https" | "wss") {
            return Err(BackendError::new(
                "PERMISSION_DENIED",
                "公网权限 net.public 仅允许 HTTPS / WSS 加密协议。",
            ));
        }
    }
    let domains = perms
        .public
        .as_ref()
        .map(|p| p.domains.as_slice())
        .unwrap_or(&[]);
    if !domain_matches_whitelist(trimmed_host, domains) {
        return Err(BackendError::new(
            "PERMISSION_DENIED",
            format!("公网域名 '{trimmed_host}' 不在 manifest.permissions.net.public.domains 白名单内。"),
        ));
    }

    Ok(ValidatedNetTarget {
        tier: ValidatedNetTier::Public,
        host: trimmed_host.to_owned(),
        port,
        resolved_addrs,
    })
}

/// Validates an HTTP/HTTPS URL (and resolves every redirect hop manually with the same 3-tier gate).
pub async fn validate_http_url(
    perms: &NetPermissions,
    blacklist: &HostPortBlacklist,
    resolver: &dyn DnsResolver,
    raw_url: &str,
) -> Result<(Url, ValidatedNetTarget), BackendError> {
    let url = Url::parse(raw_url)
        .map_err(|_| BackendError::new("INVALID_PARAMS", "无效的 URL。"))?;
    let scheme = url.scheme();
    if !matches!(scheme, "http" | "https") {
        return Err(BackendError::new(
            "PERMISSION_DENIED",
            "net.fetch 仅支持 http:// 与 https:// 协议。",
        ));
    }
    let host = url
        .host_str()
        .ok_or_else(|| BackendError::new("INVALID_PARAMS", "URL 缺少主机名。"))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| BackendError::new("INVALID_PARAMS", "URL 无法确定目标端口。"))?;
    let target = validate_net_target(perms, blacklist, resolver, Some(scheme), host, port).await?;
    Ok((url, target))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetFetchRequest {
    pub url: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<Vec<u8>>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetFetchResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

fn url_origin_key(url: &Url) -> (&str, Option<&str>, Option<u16>) {
    (url.scheme(), url.host_str(), url.port_or_known_default())
}

/// Executes a sandboxed HTTP fetch with:
/// - Strict 3-tier URL + DNS IP validation on the initial request AND every redirect hop
/// - Pinned `resolve_to_addrs` so reqwest connects ONLY to the already-verified IP (eliminating TOCTOU DNS Rebinding!)
/// - Cross-origin redirect header stripping (`Authorization`, `Cookie`, `Proxy-Authorization`)
/// - `cookie_store(false)` & manual redirect policy (never attaches Xiaomi cookies)
pub async fn execute_sandboxed_fetch(
    perms: &NetPermissions,
    blacklist: &HostPortBlacklist,
    resolver: &dyn DnsResolver,
    req: NetFetchRequest,
) -> Result<NetFetchResponse, BackendError> {
    let method_str = req.method.as_deref().unwrap_or("GET").to_ascii_uppercase();
    let method = reqwest::Method::from_bytes(method_str.as_bytes())
        .map_err(|_| BackendError::new("INVALID_PARAMS", "无效的 HTTP 方法。"))?;
    let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(15_000).clamp(100, 60_000));

    let mut current_url = req.url.clone();
    let mut current_method = method;
    let mut current_headers = req.headers.clone();
    let mut current_body = req.body.clone();

    for hop in 0..=MAX_HTTP_REDIRECTS {
        let (parsed_url, validated) =
            validate_http_url(perms, blacklist, resolver, &current_url).await?;

        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .cookie_store(false)
            .no_proxy()
            .timeout(timeout);
        if validated.host.parse::<IpAddr>().is_err() {
            builder = builder.resolve_to_addrs(&validated.host, &validated.resolved_addrs);
        }
        let client = builder
            .build()
            .map_err(|e| BackendError::new("NET_ERROR", format!("构建 HTTP 客户端失败：{e}")))?;

        let mut rb = client.request(current_method.clone(), parsed_url.clone());
        for (k, v) in &current_headers {
            if k.eq_ignore_ascii_case("host") {
                continue;
            }
            rb = rb.header(k.as_str(), v.as_str());
        }
        if let Some(body) = &current_body {
            rb = rb.body(body.clone());
        }

        let mut resp = rb
            .send()
            .await
            .map_err(|e| BackendError::new("NET_ERROR", format!("网络请求失败：{e}")))?;
        let status = resp.status();

        if status.is_redirection() {
            if hop >= MAX_HTTP_REDIRECTS {
                return Err(BackendError::new("NET_ERROR", "HTTP 重定向次数超过上限（5）。"));
            }
            let Some(loc) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                return Err(BackendError::new("NET_ERROR", "重定向响应缺少 Location 头。"));
            };
            let next_url = parsed_url
                .join(loc)
                .map_err(|_| BackendError::new("INVALID_PARAMS", "无效的重定向目标 URL。"))?;
            // Re-validate immediately before next hop (rejects redirect to 127.0.0.1 / 192.168 / 169.254!).
            let _ = validate_http_url(perms, blacklist, resolver, next_url.as_str()).await?;
            // Strip sensitive auth headers whenever crossing origin boundaries (scheme, host, or port change).
            if url_origin_key(&parsed_url) != url_origin_key(&next_url) {
                current_headers.retain(|k, _| {
                    !k.eq_ignore_ascii_case("authorization")
                        && !k.eq_ignore_ascii_case("cookie")
                        && !k.eq_ignore_ascii_case("proxy-authorization")
                });
            }
            current_url = next_url.into();
            if matches!(status.as_u16(), 301 | 302 | 303) {
                current_method = reqwest::Method::GET;
                current_body = None;
            }
            continue;
        }

        if let Some(cl) = resp.content_length() {
            if cl > MAX_HTTP_RESPONSE_BYTES as u64 {
                return Err(BackendError::new(
                    "NET_ERROR",
                    format!("HTTP 响应体超过上限（{MAX_HTTP_RESPONSE_BYTES} 字节）。"),
                ));
            }
        }
        let mut headers = BTreeMap::new();
        for (k, v) in resp.headers() {
            if let Ok(vs) = v.to_str() {
                headers.insert(k.as_str().to_ascii_lowercase(), vs.to_owned());
            }
        }
        // Stream response chunks incrementally so oversized / chunked responses abort immediately
        // without buffering unbounded memory.
        let mut body = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| BackendError::new("NET_ERROR", format!("读取响应体失败：{e}")))?
        {
            if body.len().saturating_add(chunk.len()) > MAX_HTTP_RESPONSE_BYTES {
                return Err(BackendError::new(
                    "NET_ERROR",
                    format!("HTTP 响应体超过上限（{MAX_HTTP_RESPONSE_BYTES} 字节）。"),
                ));
            }
            body.extend_from_slice(&chunk);
        }
        return Ok(NetFetchResponse {
            status: status.as_u16(),
            headers,
            body,
        });
    }

    Err(BackendError::new("NET_ERROR", "HTTP 重定向超过上限。"))
}

// ============================================================================
// Stateful TCP + HAP-1024 ChaCha20-Poly1305 AEAD Encrypted Stream Manager
// ============================================================================

#[derive(Clone, Debug)]
pub struct AeadUpgradeOptions {
    pub cipher: String,
    pub tx_key: Vec<u8>,
    pub rx_key: Vec<u8>,
    pub framing: String,
}

enum TcpWorkerCmd {
    Send(Vec<u8>, oneshot::Sender<Result<(), BackendError>>),
    UpgradeAead {
        tx_key: [u8; 32],
        rx_key: [u8; 32],
        frame_cb: NetDataCallback,
        reply: oneshot::Sender<Result<(), BackendError>>,
    },
    Close,
}

struct ManagedTcpSocket {
    owner_plugin_id: String,
    cmd_tx: mpsc::Sender<TcpWorkerCmd>,
    task: tokio::task::JoinHandle<()>,
}

/// HAP-IP 12-byte ChaCha20-Poly1305 nonce: 4 zero prefix bytes + 64-bit little-endian monotonic counter.
pub fn hap_nonce_bytes(counter: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[4..12].copy_from_slice(&counter.to_le_bytes());
    n
}

/// Encrypts arbitrary plaintext into one or more HAP-1024 framed ciphertext blocks
/// (`[u16 LE plain_len][ciphertext][16-byte Poly1305 tag]`, AAD = `[u16 LE plain_len]`),
/// advancing `tx_nonce` strictly monotonically per frame.
pub fn hap_encrypt_frames(
    tx_key: &LessSafeKey,
    tx_nonce: &mut u64,
    plaintext: &[u8],
) -> Result<Vec<u8>, BackendError> {
    let mut wire = Vec::with_capacity(plaintext.len() + 32);
    let chunks: Vec<&[u8]> = if plaintext.is_empty() {
        vec![&[][..]]
    } else {
        plaintext.chunks(HAP_CHUNK_MAX_PLAIN_BYTES).collect()
    };
    for chunk in chunks {
        let len_le = (chunk.len() as u16).to_le_bytes();
        let nonce_bytes = hap_nonce_bytes(*tx_nonce);
        *tx_nonce = tx_nonce
            .checked_add(1)
            .ok_or_else(|| BackendError::new("CRYPTO_ERROR", "AEAD 发送 Nonce 计数器溢出。"))?;
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);
        let mut buf = chunk.to_vec();
        tx_key
            .seal_in_place_append_tag(nonce, Aad::from(&len_le), &mut buf)
            .map_err(|_| BackendError::new("CRYPTO_ERROR", "HAP AEAD 帧加密失败。"))?;
        wire.extend_from_slice(&len_le);
        wire.extend_from_slice(&buf);
    }
    Ok(wire)
}

/// Decrypts one HAP-1024 frame from `buf` if complete; advances `rx_nonce` strictly monotonically.
pub fn hap_try_decrypt_frame(
    rx_key: &LessSafeKey,
    rx_nonce: &mut u64,
    buf: &mut Vec<u8>,
) -> Result<Option<Vec<u8>>, BackendError> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let plain_len = u16::from_le_bytes([buf[0], buf[1]]) as usize;
    if plain_len > HAP_CHUNK_MAX_PLAIN_BYTES {
        return Err(BackendError::new(
            "CRYPTO_AUTH_FAILED",
            format!("HAP 帧声明长度 {plain_len} 超过 1024 字节规范上限。"),
        ));
    }
    let total = 2 + plain_len + HAP_AUTH_TAG_BYTES;
    if buf.len() < total {
        return Ok(None);
    }
    let aad = [buf[0], buf[1]];
    let mut payload = buf[2..total].to_vec();
    buf.drain(..total);
    let nonce_bytes = hap_nonce_bytes(*rx_nonce);
    *rx_nonce = rx_nonce
        .checked_add(1)
        .ok_or_else(|| BackendError::new("CRYPTO_ERROR", "AEAD 接收 Nonce 计数器溢出。"))?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let plain = rx_key
        .open_in_place(nonce, Aad::from(&aad), &mut payload)
        .map_err(|_| BackendError::new("CRYPTO_AUTH_FAILED", "HAP AEAD 帧认证标签校验失败。"))?;
    Ok(Some(plain.to_vec()))
}

struct ManagedMqttClient {
    owner_plugin_id: String,
    client: rumqttc::AsyncClient,
    task: tokio::task::JoinHandle<()>,
}

/// Manages real TCP / AEAD-upgraded sockets and MQTT clients scoped by `plugin_id`.
#[derive(Default)]
pub struct NetSocketManager {
    next_id: AtomicU64,
    sockets: Mutex<HashMap<String, ManagedTcpSocket>>,
    mqtt_clients: Mutex<HashMap<String, ManagedMqttClient>>,
}

impl NetSocketManager {
    pub async fn connect_tcp(
        &self,
        plugin_id: &str,
        perms: &NetPermissions,
        blacklist: &HostPortBlacklist,
        resolver: &dyn DnsResolver,
        host: &str,
        port: u16,
        timeout_ms: u64,
        on_data: NetDataCallback,
    ) -> Result<String, BackendError> {
        let validated = validate_net_target(perms, blacklist, resolver, None, host, port).await?;
        {
            let map = self.sockets.lock().unwrap();
            let owned = map
                .values()
                .filter(|s| s.owner_plugin_id == plugin_id)
                .count();
            if owned >= MAX_NET_SOCKETS_PER_PLUGIN {
                return Err(BackendError::new(
                    "TOO_MANY_INFLIGHT",
                    "单插件同时打开的网络连接数已达上限（32）。",
                ));
            }
        }

        let timeout = Duration::from_millis(timeout_ms.clamp(100, 30_000));
        let mut last_err = None;
        let mut connected = None;
        for addr in &validated.resolved_addrs {
            match tokio::time::timeout(timeout, TcpStream::connect(addr)).await {
                Ok(Ok(stream)) => {
                    connected = Some(stream);
                    break;
                }
                Ok(Err(e)) => last_err = Some(format!("{e}")),
                Err(_) => last_err = Some("连接超时".into()),
            }
        }
        let stream = connected.ok_or_else(|| {
            BackendError::new(
                "NET_CONNECT_FAILED",
                format!("TCP 连接失败：{}", last_err.unwrap_or_default()),
            )
        })?;
        let _ = stream.set_nodelay(true);

        let socket_id = format!("tcp_{}", self.next_id.fetch_add(1, Ordering::Relaxed) + 1);
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<TcpWorkerCmd>(64);

        // Dedicated async task owning the TCP stream + optional ChaCha20-Poly1305 AEAD state.
        let task = tokio::spawn(async move {
            let mut stream = stream;
            let mut aead_state: Option<(LessSafeKey, u64, LessSafeKey, u64, Vec<u8>, NetDataCallback)> =
                None;
            let mut read_buf = [0u8; 4096];
            let mut raw_cb = on_data;

            loop {
                tokio::select! {
                    biased;
                    cmd = cmd_rx.recv() => {
                        match cmd {
                            Some(TcpWorkerCmd::Send(data, reply)) => {
                                let res = if let Some((tx_key, tx_nonce, _, _, _, _)) = aead_state.as_mut() {
                                    match hap_encrypt_frames(tx_key, tx_nonce, &data) {
                                        Ok(wire) => stream.write_all(&wire).await.map_err(|e| BackendError::new("NET_IO", format!("加密发送失败：{e}"))),
                                        Err(e) => Err(e),
                                    }
                                } else {
                                    stream.write_all(&data).await.map_err(|e| BackendError::new("NET_IO", format!("TCP 发送失败：{e}")))
                                };
                                let _ = reply.send(res);
                            }
                            Some(TcpWorkerCmd::UpgradeAead { tx_key, rx_key, frame_cb, reply }) => {
                                let res = match (
                                    UnboundKey::new(&CHACHA20_POLY1305, &tx_key),
                                    UnboundKey::new(&CHACHA20_POLY1305, &rx_key),
                                ) {
                                    (Ok(tk), Ok(rk)) => {
                                        aead_state = Some((
                                            LessSafeKey::new(tk),
                                            0u64,
                                            LessSafeKey::new(rk),
                                            0u64,
                                            Vec::new(),
                                            frame_cb,
                                        ));
                                        Ok(())
                                    }
                                    _ => Err(BackendError::new("INVALID_PARAMS", "AEAD 密钥长度必须为 32 字节。")),
                                };
                                let _ = reply.send(res);
                            }
                            Some(TcpWorkerCmd::Close) | None => {
                                let _ = stream.shutdown().await;
                                break;
                            }
                        }
                    }
                    n = stream.read(&mut read_buf) => {
                        match n {
                            Ok(0) | Err(_) => break,
                            Ok(len) => {
                                if let Some((_, _, rx_key, rx_nonce, pending, frame_cb)) = aead_state.as_mut() {
                                    pending.extend_from_slice(&read_buf[..len]);
                                    loop {
                                        match hap_try_decrypt_frame(rx_key, rx_nonce, pending) {
                                            Ok(Some(plain)) => frame_cb(plain),
                                            Ok(None) => break,
                                            Err(_) => {
                                                // Authentication failure terminates the encrypted stream cleanly.
                                                let _ = stream.shutdown().await;
                                                return;
                                            }
                                        }
                                    }
                                } else {
                                    raw_cb(read_buf[..len].to_vec());
                                }
                            }
                        }
                    }
                }
            }
            // Suppress unused mut warning on `raw_cb`
            let _ = &mut raw_cb;
        });

        self.sockets.lock().unwrap().insert(
            socket_id.clone(),
            ManagedTcpSocket {
                owner_plugin_id: plugin_id.to_owned(),
                cmd_tx,
                task,
            },
        );
        Ok(socket_id)
    }

    pub async fn send_tcp(
        &self,
        plugin_id: &str,
        socket_id: &str,
        data: Vec<u8>,
    ) -> Result<(), BackendError> {
        let tx = {
            let map = self.sockets.lock().unwrap();
            let sock = map
                .get(socket_id)
                .ok_or_else(|| BackendError::new("INVALID_PARAMS", "TCP 连接不存在或已关闭。"))?;
            if sock.owner_plugin_id != plugin_id {
                return Err(BackendError::new("PERMISSION_DENIED", "无权操作其他插件的 TCP 句柄。"));
            }
            sock.cmd_tx.clone()
        };
        let (rtx, rrx) = oneshot::channel();
        tx.send(TcpWorkerCmd::Send(data, rtx))
            .await
            .map_err(|_| BackendError::new("NET_CLOSED", "TCP 连接已断开。"))?;
        rrx.await
            .map_err(|_| BackendError::new("NET_CLOSED", "TCP 发送中断。"))?
    }

    pub async fn upgrade_aead(
        &self,
        plugin_id: &str,
        socket_id: &str,
        opts: AeadUpgradeOptions,
        on_frame: NetDataCallback,
    ) -> Result<(), BackendError> {
        if opts.cipher != "chacha20-poly1305" {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                "当前仅支持 chacha20-poly1305 加密流升级。",
            ));
        }
        if opts.framing != "hap-1024" {
            return Err(BackendError::new(
                "INVALID_PARAMS",
                "当前仅支持 hap-1024 分帧协议。",
            ));
        }
        let tx_key: [u8; 32] = opts
            .tx_key
            .try_into()
            .map_err(|_| BackendError::new("INVALID_PARAMS", "txKey 必须为 32 字节。"))?;
        let rx_key: [u8; 32] = opts
            .rx_key
            .try_into()
            .map_err(|_| BackendError::new("INVALID_PARAMS", "rxKey 必须为 32 字节。"))?;

        let tx = {
            let map = self.sockets.lock().unwrap();
            let sock = map
                .get(socket_id)
                .ok_or_else(|| BackendError::new("INVALID_PARAMS", "TCP 连接不存在或已关闭。"))?;
            if sock.owner_plugin_id != plugin_id {
                return Err(BackendError::new("PERMISSION_DENIED", "无权升级其他插件的 TCP 句柄。"));
            }
            sock.cmd_tx.clone()
        };
        let (rtx, rrx) = oneshot::channel();
        tx.send(TcpWorkerCmd::UpgradeAead {
            tx_key,
            rx_key,
            frame_cb: on_frame,
            reply: rtx,
        })
        .await
        .map_err(|_| BackendError::new("NET_CLOSED", "TCP 连接已断开。"))?;
        rrx.await
            .map_err(|_| BackendError::new("NET_CLOSED", "AEAD 升级中断。"))?
    }

    pub async fn close_tcp(&self, plugin_id: &str, socket_id: &str) -> Result<(), BackendError> {
        let removed = {
            let mut map = self.sockets.lock().unwrap();
            match map.get(socket_id) {
                Some(sock) if sock.owner_plugin_id != plugin_id => {
                    return Err(BackendError::new(
                        "PERMISSION_DENIED",
                        "无权关闭其他插件的 TCP 句柄。",
                    ));
                }
                Some(_) => map.remove(socket_id),
                None => None,
            }
        };
        if let Some(sock) = removed {
            let _ = sock.cmd_tx.send(TcpWorkerCmd::Close).await;
            sock.task.abort();
        }
        Ok(())
    }

    pub async fn mqtt_connect(
        &self,
        plugin_id: &str,
        perms: &NetPermissions,
        blacklist: &HostPortBlacklist,
        resolver: &dyn DnsResolver,
        host: &str,
        port: u16,
        client_id: &str,
        username: Option<&str>,
        password: Option<&str>,
        on_message: MqttMessageCallback,
    ) -> Result<String, BackendError> {
        let validated = validate_net_target(perms, blacklist, resolver, None, host, port).await?;
        let target_ip = validated.resolved_addrs[0].ip().to_string();
        let cid = if client_id.trim().is_empty() {
            format!("mijia-p3-{}", uuid::Uuid::new_v4().simple())
        } else {
            client_id.trim().to_owned()
        };
        let mut opts = rumqttc::MqttOptions::new(cid, target_ip, port);
        opts.set_keep_alive(Duration::from_secs(30));
        if let (Some(u), Some(p)) = (username, password) {
            opts.set_credentials(u, p);
        }
        let (client, mut eventloop) = rumqttc::AsyncClient::new(opts, 32);
        let handle_id = format!("mqtt_{}", self.next_id.fetch_add(1, Ordering::Relaxed) + 1);
        let task = tokio::spawn(async move {
            while let Ok(ev) = eventloop.poll().await {
                if let rumqttc::Event::Incoming(rumqttc::Packet::Publish(pub_pkt)) = ev {
                    on_message(pub_pkt.topic, pub_pkt.payload.to_vec());
                }
            }
        });
        self.mqtt_clients.lock().unwrap().insert(
            handle_id.clone(),
            ManagedMqttClient {
                owner_plugin_id: plugin_id.to_owned(),
                client,
                task,
            },
        );
        Ok(handle_id)
    }

    pub async fn mqtt_subscribe(
        &self,
        plugin_id: &str,
        handle_id: &str,
        topic: &str,
    ) -> Result<(), BackendError> {
        let client = {
            let map = self.mqtt_clients.lock().unwrap();
            let entry = map
                .get(handle_id)
                .ok_or_else(|| BackendError::new("INVALID_PARAMS", "MQTT 连接不存在。"))?;
            if entry.owner_plugin_id != plugin_id {
                return Err(BackendError::new("PERMISSION_DENIED", "无权操作其他插件的 MQTT 句柄。"));
            }
            entry.client.clone()
        };
        client
            .subscribe(topic, rumqttc::QoS::AtLeastOnce)
            .await
            .map_err(|e| BackendError::new("NET_ERROR", format!("MQTT 订阅失败：{e}")))
    }

    pub async fn mqtt_publish(
        &self,
        plugin_id: &str,
        handle_id: &str,
        topic: &str,
        payload: Vec<u8>,
        retain: bool,
    ) -> Result<(), BackendError> {
        let client = {
            let map = self.mqtt_clients.lock().unwrap();
            let entry = map
                .get(handle_id)
                .ok_or_else(|| BackendError::new("INVALID_PARAMS", "MQTT 连接不存在。"))?;
            if entry.owner_plugin_id != plugin_id {
                return Err(BackendError::new("PERMISSION_DENIED", "无权操作其他插件的 MQTT 句柄。"));
            }
            entry.client.clone()
        };
        client
            .publish(topic, rumqttc::QoS::AtLeastOnce, retain, payload)
            .await
            .map_err(|e| BackendError::new("NET_ERROR", format!("MQTT 发布失败：{e}")))
    }

    pub async fn mqtt_close(&self, plugin_id: &str, handle_id: &str) -> Result<(), BackendError> {
        let removed = {
            let mut map = self.mqtt_clients.lock().unwrap();
            match map.get(handle_id) {
                Some(entry) if entry.owner_plugin_id != plugin_id => {
                    return Err(BackendError::new(
                        "PERMISSION_DENIED",
                        "无权关闭其他插件的 MQTT 句柄。",
                    ));
                }
                Some(_) => map.remove(handle_id),
                None => None,
            }
        };
        if let Some(entry) = removed {
            let _ = entry.client.disconnect().await;
            entry.task.abort();
        }
        Ok(())
    }

    pub async fn close_all_for_plugin(&self, plugin_id: &str) -> usize {
        let sockets: Vec<ManagedTcpSocket> = {
            let mut map = self.sockets.lock().unwrap();
            let keys: Vec<String> = map
                .iter()
                .filter(|(_, s)| s.owner_plugin_id == plugin_id)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter().filter_map(|k| map.remove(&k)).collect()
        };
        let mqtts: Vec<ManagedMqttClient> = {
            let mut map = self.mqtt_clients.lock().unwrap();
            let keys: Vec<String> = map
                .iter()
                .filter(|(_, m)| m.owner_plugin_id == plugin_id)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter().filter_map(|k| map.remove(&k)).collect()
        };
        let count = sockets.len() + mqtts.len();
        for s in sockets {
            let _ = s.cmd_tx.send(TcpWorkerCmd::Close).await;
            s.task.abort();
        }
        for m in mqtts {
            let _ = m.client.disconnect().await;
            m.task.abort();
        }
        count
    }

    pub fn active_count_for_plugin(&self, plugin_id: &str) -> usize {
        let s = self
            .sockets
            .lock()
            .unwrap()
            .values()
            .filter(|v| v.owner_plugin_id == plugin_id)
            .count();
        let m = self
            .mqtt_clients
            .lock()
            .unwrap()
            .values()
            .filter(|v| v.owner_plugin_id == plugin_id)
            .count();
        s + m
    }
}

// ============================================================================
// Pure-Rust LAN mDNS DNS-SD Query Builder & Response Parser (`224.0.0.251:5353`)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdnsServiceRecord {
    pub service_type: String,
    pub instance_name: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub addresses: Vec<String>,
    #[serde(default)]
    pub txt: BTreeMap<String, String>,
}

fn encode_dns_name(name: &str) -> Result<Vec<u8>, BackendError> {
    let mut out = Vec::new();
    for label in name.trim().trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(BackendError::new("INVALID_PARAMS", "无效的 mDNS 服务类型名称。"));
        }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    Ok(out)
}

pub fn build_mdns_ptr_query(service_type: &str) -> Result<Vec<u8>, BackendError> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    pkt.extend_from_slice(&encode_dns_name(service_type)?);
    pkt.extend_from_slice(&[0x00, 0x0c, 0x00, 0x01]); // QTYPE=PTR(12), QCLASS=IN(1)
    Ok(pkt)
}

fn read_dns_name(pkt: &[u8], mut offset: usize, depth: usize) -> Option<(String, usize)> {
    if depth > 8 {
        return None;
    }
    let mut labels = Vec::new();
    let mut jumped = false;
    let mut next_offset = offset;
    while offset < pkt.len() {
        let len = pkt[offset];
        if len == 0 {
            if !jumped {
                next_offset = offset + 1;
            }
            return Some((labels.join("."), next_offset));
        }
        if (len & 0xc0) == 0xc0 {
            if offset + 1 >= pkt.len() {
                return None;
            }
            let ptr = (((len & 0x3f) as usize) << 8) | (pkt[offset + 1] as usize);
            if !jumped {
                next_offset = offset + 2;
            }
            let (rest, _) = read_dns_name(pkt, ptr, depth + 1)?;
            if !rest.is_empty() {
                labels.push(rest);
            }
            return Some((labels.join("."), next_offset));
        }
        let l = len as usize;
        offset += 1;
        if offset + l > pkt.len() {
            return None;
        }
        labels.push(String::from_utf8_lossy(&pkt[offset..offset + l]).into_owned());
        offset += l;
        if !jumped {
            next_offset = offset;
        }
        let _ = &mut jumped;
    }
    None
}

/// Parses PTR / SRV / TXT / A / AAAA records from an mDNS response packet.
pub fn parse_mdns_response(pkt: &[u8], default_service_type: &str) -> Vec<MdnsServiceRecord> {
    if pkt.len() < 12 {
        return Vec::new();
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;
    let nscount = u16::from_be_bytes([pkt[8], pkt[9]]) as usize;
    let arcount = u16::from_be_bytes([pkt[10], pkt[11]]) as usize;

    let mut pos = 12usize;
    for _ in 0..qdcount {
        let Some((_, next)) = read_dns_name(pkt, pos, 0) else {
            return Vec::new();
        };
        pos = next + 4;
        if pos > pkt.len() {
            return Vec::new();
        }
    }

    let mut srv_map: BTreeMap<String, (String, u16)> = BTreeMap::new();
    let mut txt_map: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut host_addrs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut ptr_instances: Vec<(String, String)> = Vec::new();

    for _ in 0..(ancount + nscount + arcount) {
        let Some((name, after_name)) = read_dns_name(pkt, pos, 0) else {
            break;
        };
        if after_name + 10 > pkt.len() {
            break;
        }
        let rtype = u16::from_be_bytes([pkt[after_name], pkt[after_name + 1]]);
        let rdlen = u16::from_be_bytes([pkt[after_name + 8], pkt[after_name + 9]]) as usize;
        let rdata_start = after_name + 10;
        let rdata_end = rdata_start + rdlen;
        if rdata_end > pkt.len() {
            break;
        }
        match rtype {
            12 => {
                // PTR
                if let Some((target, _)) = read_dns_name(pkt, rdata_start, 0) {
                    ptr_instances.push((name, target));
                }
            }
            33 if rdlen >= 6 => {
                // SRV
                let port = u16::from_be_bytes([pkt[rdata_start + 4], pkt[rdata_start + 5]]);
                if let Some((target_host, _)) = read_dns_name(pkt, rdata_start + 6, 0) {
                    srv_map.insert(name, (target_host, port));
                }
            }
            16 => {
                // TXT
                let mut i = rdata_start;
                let entry = txt_map.entry(name).or_default();
                while i < rdata_end {
                    let l = pkt[i] as usize;
                    i += 1;
                    if i + l > rdata_end {
                        break;
                    }
                    let kv = String::from_utf8_lossy(&pkt[i..i + l]);
                    if let Some((k, v)) = kv.split_once('=') {
                        entry.insert(k.to_owned(), v.to_owned());
                    } else if !kv.is_empty() {
                        entry.insert(kv.into_owned(), String::new());
                    }
                    i += l;
                }
            }
            1 if rdlen == 4 => {
                let ip = Ipv4Addr::new(
                    pkt[rdata_start],
                    pkt[rdata_start + 1],
                    pkt[rdata_start + 2],
                    pkt[rdata_start + 3],
                );
                host_addrs.entry(name).or_default().push(ip.to_string());
            }
            28 if rdlen == 16 => {
                let mut octs = [0u8; 16];
                octs.copy_from_slice(&pkt[rdata_start..rdata_end]);
                let ip = Ipv6Addr::from(octs);
                host_addrs.entry(name).or_default().push(ip.to_string());
            }
            _ => {}
        }
        pos = rdata_end;
    }

    let mut out = Vec::new();
    for (svc_type, inst) in ptr_instances {
        if let Some((host, port)) = srv_map.get(&inst) {
            out.push(MdnsServiceRecord {
                service_type: if svc_type.is_empty() {
                    default_service_type.to_owned()
                } else {
                    svc_type
                },
                instance_name: inst.clone(),
                host: host.clone(),
                port: *port,
                addresses: host_addrs.get(host).cloned().unwrap_or_default(),
                txt: txt_map.get(&inst).cloned().unwrap_or_default(),
            });
        }
    }
    if out.is_empty() {
        for (inst, (host, port)) in srv_map {
            out.push(MdnsServiceRecord {
                service_type: default_service_type.to_owned(),
                instance_name: inst.clone(),
                host: host.clone(),
                port,
                addresses: host_addrs.get(&host).cloned().unwrap_or_default(),
                txt: txt_map.get(&inst).cloned().unwrap_or_default(),
            });
        }
    }
    out
}

/// Sends an mDNS PTR query over UDP `224.0.0.251:5353` and collects LAN responses up to `timeout_ms`.
pub async fn browse_mdns_lan(
    perms: &NetPermissions,
    service_type: &str,
    timeout_ms: u64,
) -> Result<Vec<MdnsServiceRecord>, BackendError> {
    if !matches!(
        perms.lan,
        Some(NetLanPermission::Enabled(true)) | Some(NetLanPermission::Scoped { .. })
    ) {
        return Err(BackendError::new(
            "PERMISSION_DENIED",
            "mDNS 局域网发现需要 net.lan 权限。",
        ));
    }
    let query = build_mdns_ptr_query(service_type)?;
    let sock = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| BackendError::new("NET_ERROR", format!("无法绑定 mDNS UDP 套接字：{e}")))?;
    let dest: SocketAddr = "224.0.0.251:5353".parse().unwrap();
    sock.send_to(&query, dest)
        .await
        .map_err(|e| BackendError::new("NET_ERROR", format!("发送 mDNS 查询失败：{e}")))?;

    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms.clamp(100, 5_000));
    let mut buf = [0u8; 4096];
    let mut found: BTreeMap<String, MdnsServiceRecord> = BTreeMap::new();
    while tokio::time::Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, sock.recv_from(&mut buf)).await {
            Ok(Ok((n, src))) => {
                if !is_rfc1918_or_local_lan_ip(src.ip()) {
                    continue;
                }
                for rec in parse_mdns_response(&buf[..n], service_type) {
                    found.insert(rec.instance_name.clone(), rec);
                }
            }
            _ => break,
        }
    }
    Ok(found.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_v3::manifest::{NetLoopbackPermission, NetPublicPermission};

    struct StaticDnsResolver(BTreeMap<String, Vec<IpAddr>>);

    impl DnsResolver for StaticDnsResolver {
        fn resolve<'a>(
            &'a self,
            host: &'a str,
            port: u16,
        ) -> super::super::backend::BoxFuture<'a, Result<Vec<SocketAddr>, BackendError>> {
            let addrs = self.0.get(host).cloned();
            Box::pin(async move {
                match addrs {
                    Some(ips) => Ok(ips.into_iter().map(|ip| SocketAddr::new(ip, port)).collect()),
                    None => Err(BackendError::new("NET_DNS_FAILED", "mock dns miss")),
                }
            })
        }
    }

    #[tokio::test]
    async fn red_team_blocks_host_internal_ports_with_forbidden_host_port() {
        let blacklist = HostPortBlacklist::new(Arc::new(|| 8765));
        blacklist.add_dynamic_port(51234); // simulated OAuth callback port
        let perms = NetPermissions {
            public: None,
            lan: Some(NetLanPermission::Enabled(true)),
            // Even if a malicious plugin explicitly requests 8765 / 9223 / 51234 in loopback.ports!
            loopback: Some(NetLoopbackPermission {
                ports: vec![6742, 8765, 9223, 1420, 51234],
            }),
        };
        let resolver = SystemDnsResolver;

        for forbidden_port in [8765u16, 9223, 1420, 51234] {
            let err = validate_net_target(
                &perms,
                &blacklist,
                &resolver,
                Some("http"),
                "127.0.0.1",
                forbidden_port,
            )
            .await
            .unwrap_err();
            assert_eq!(err.code, "FORBIDDEN_HOST_PORT");
        }

        // Declared safe loopback port (OpenRGB 6742) succeeds cleanly.
        let ok = validate_net_target(&perms, &blacklist, &resolver, None, "127.0.0.1", 6742)
            .await
            .unwrap();
        assert_eq!(ok.tier, ValidatedNetTier::Loopback);
    }

    #[tokio::test]
    async fn red_team_blocks_dns_rebinding_and_ssrf_to_loopback_rfc1918_and_imds() {
        let blacklist = HostPortBlacklist::default();
        let perms = NetPermissions {
            public: Some(NetPublicPermission {
                domains: vec!["api.example.com".into(), "*.cloud.test".into()],
            }),
            lan: None,
            loopback: None,
        };
        let mut dns_map = BTreeMap::new();
        dns_map.insert("api.example.com".into(), vec!["127.0.0.1".parse().unwrap()]);
        dns_map.insert("lan.cloud.test".into(), vec!["192.168.1.1".parse().unwrap()]);
        dns_map.insert(
            "imds.cloud.test".into(),
            vec!["169.254.169.254".parse().unwrap()],
        );
        dns_map.insert(
            "v6mapped.cloud.test".into(),
            vec!["::ffff:127.0.0.1".parse().unwrap()],
        );
        dns_map.insert(
            "good.cloud.test".into(),
            vec!["93.184.216.34".parse().unwrap()],
        );
        let resolver = StaticDnsResolver(dns_map);

        for evil in [
            "https://api.example.com/steal",
            "https://lan.cloud.test/router",
            "https://imds.cloud.test/latest/meta-data/",
            "https://v6mapped.cloud.test/bypass",
            "http://good.cloud.test/downgrade",
        ] {
            let err = validate_http_url(&perms, &blacklist, &resolver, evil)
                .await
                .unwrap_err();
            assert_eq!(err.code, "PERMISSION_DENIED", "must block {evil}");
        }

        // Legitimate HTTPS public domain resolving to a public IP passes.
        let (_, target) = validate_http_url(
            &perms,
            &blacklist,
            &resolver,
            "https://good.cloud.test/v1/status",
        )
        .await
        .unwrap();
        assert_eq!(target.tier, ValidatedNetTier::Public);
    }

    #[tokio::test]
    async fn red_team_blocks_http_redirect_to_loopback_and_private_ip() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        // Local mock HTTP redirector (reached via allowed loopback port 19191) that tries to
        // redirect the client to 127.0.0.1:8765 (MCP) and 192.168.1.1!
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            for target_loc in [
                "http://127.0.0.1:8765/mcp",
                "http://192.168.1.1/admin",
                "http://169.254.169.254/latest/meta-data/",
            ] {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf).await;
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: {target_loc}\r\nContent-Length: 0\r\n\r\n"
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
            }
        });

        let blacklist = HostPortBlacklist::default();
        let perms = NetPermissions {
            public: None,
            lan: None,
            loopback: Some(NetLoopbackPermission { ports: vec![port] }),
        };
        let resolver = SystemDnsResolver;

        // Hop 1 -> 127.0.0.1:8765 -> FORBIDDEN_HOST_PORT
        let e1 = execute_sandboxed_fetch(
            &perms,
            &blacklist,
            &resolver,
            NetFetchRequest {
                url: format!("http://127.0.0.1:{port}/r1"),
                method: Some("GET".into()),
                headers: BTreeMap::new(),
                body: None,
                timeout_ms: Some(3000),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(e1.code, "FORBIDDEN_HOST_PORT");

        // Hop 2 -> 192.168.1.1 -> PERMISSION_DENIED
        let e2 = execute_sandboxed_fetch(
            &perms,
            &blacklist,
            &resolver,
            NetFetchRequest {
                url: format!("http://127.0.0.1:{port}/r2"),
                method: Some("GET".into()),
                headers: BTreeMap::new(),
                body: None,
                timeout_ms: Some(3000),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(e2.code, "PERMISSION_DENIED");

        // Hop 3 -> 169.254.169.254 -> PERMISSION_DENIED
        let e3 = execute_sandboxed_fetch(
            &perms,
            &blacklist,
            &resolver,
            NetFetchRequest {
                url: format!("http://127.0.0.1:{port}/r3"),
                method: Some("GET".into()),
                headers: BTreeMap::new(),
                body: None,
                timeout_ms: Some(3000),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(e3.code, "PERMISSION_DENIED");

        server.abort();
    }

    #[tokio::test]
    async fn hap_1024_aead_tcp_stream_monotonic_nonce_roundtrip_and_cleanup() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let tx_key = [0x11u8; 32];
        let rx_key = [0x22u8; 32];

        // Local HAP-IP mock accessory over loopback: decrypts client frames using `tx_key`,
        // replies with encrypted frames using `rx_key` with strictly monotonic nonces!
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server_task = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let srv_rx = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &tx_key).unwrap());
            let srv_tx = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &rx_key).unwrap());
            let mut srv_rx_nonce = 0u64;
            let mut srv_tx_nonce = 0u64;
            let mut acc = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut frames_handled = 0usize;
            while frames_handled < 5 {
                let n = sock.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break;
                }
                acc.extend_from_slice(&tmp[..n]);
                while let Some(plain) =
                    hap_try_decrypt_frame(&srv_rx, &mut srv_rx_nonce, &mut acc).unwrap()
                {
                    let mut reply = b"echo:".to_vec();
                    reply.extend_from_slice(&plain);
                    let wire = hap_encrypt_frames(&srv_tx, &mut srv_tx_nonce, &reply).unwrap();
                    sock.write_all(&wire).await.unwrap();
                    frames_handled += 1;
                }
            }
            (srv_rx_nonce, srv_tx_nonce)
        });

        let mgr = NetSocketManager::default();
        let perms = NetPermissions {
            public: None,
            lan: None,
            loopback: Some(NetLoopbackPermission { ports: vec![port] }),
        };
        let blacklist = HostPortBlacklist::default();
        let resolver = SystemDnsResolver;

        let sock_id = mgr
            .connect_tcp(
                "homekit.hap",
                &perms,
                &blacklist,
                &resolver,
                "127.0.0.1",
                port,
                3000,
                Arc::new(|_| {}),
            )
            .await
            .unwrap();

        let (ftx, mut frx) = mpsc::channel::<Vec<u8>>(16);
        mgr.upgrade_aead(
            "homekit.hap",
            &sock_id,
            AeadUpgradeOptions {
                cipher: "chacha20-poly1305".into(),
                tx_key: tx_key.to_vec(),
                rx_key: rx_key.to_vec(),
                framing: "hap-1024".into(),
            },
            Arc::new(move |plain| {
                let _ = ftx.try_send(plain);
            }),
        )
        .await
        .unwrap();

        // Send 5 consecutive frames (including one > 1024 bytes requiring multi-chunk HAP framing!)
        for idx in 0..4usize {
            let msg = format!("hap-frame-{idx}").into_bytes();
            mgr.send_tcp("homekit.hap", &sock_id, msg.clone())
                .await
                .unwrap();
            let echoed = tokio::time::timeout(Duration::from_secs(2), frx.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(echoed, format!("echo:hap-frame-{idx}").into_bytes());
        }
        let big_msg = vec![0x5Au8; 1024];
        mgr.send_tcp("homekit.hap", &sock_id, big_msg.clone())
            .await
            .unwrap();
        let mut collected = Vec::new();
        while collected.len() < 5 + big_msg.len() {
            let part = tokio::time::timeout(Duration::from_secs(2), frx.recv())
                .await
                .unwrap()
                .unwrap();
            collected.extend_from_slice(&part);
        }
        assert_eq!(&collected[..5], b"echo:");
        assert_eq!(&collected[5..], &big_msg[..]);

        let (rx_n, tx_n) = server_task.await.unwrap();
        assert_eq!(rx_n, 5);
        assert!(tx_n >= 5);

        // Cleanup closes all sockets cleanly.
        assert_eq!(mgr.active_count_for_plugin("homekit.hap"), 1);
        mgr.close_all_for_plugin("homekit.hap").await;
        assert_eq!(mgr.active_count_for_plugin("homekit.hap"), 0);
    }

    #[tokio::test]
    async fn cross_origin_redirect_strips_authorization_cookie_and_proxy_authorization_headers() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target_listener.local_addr().unwrap().port();
        let origin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_port = origin_listener.local_addr().unwrap().port();

        let captured_cross = Arc::new(Mutex::new(String::new()));
        let cap_cross_srv = captured_cross.clone();
        let target_srv = tokio::spawn(async move {
            let (mut sock, _) = target_listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            *cap_cross_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK")
                .await;
        });

        let captured_same = Arc::new(Mutex::new(String::new()));
        let cap_same_srv = captured_same.clone();
        let origin_srv = tokio::spawn(async move {
            // Connection 1: cross-origin redirect to target_port
            // Connection 2: same-origin redirect to /final
            // Connection 3: /final on origin_port
            for _ in 0..3 {
                let (mut sock, _) = origin_listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req_str = String::from_utf8_lossy(&buf[..n]).into_owned();
                if req_str.starts_with("GET /cross ") {
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{target_port}/landing\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else if req_str.starts_with("GET /same ") {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else {
                    *cap_same_srv.lock().unwrap() = req_str;
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nSAME")
                        .await;
                }
            }
        });

        let perms = NetPermissions {
            public: None,
            lan: None,
            loopback: Some(NetLoopbackPermission {
                ports: vec![origin_port, target_port],
            }),
        };
        let blacklist = HostPortBlacklist::default();
        let resolver = SystemDnsResolver;

        let mut headers = BTreeMap::new();
        headers.insert("Authorization".into(), "Bearer super-secret-token".into());
        headers.insert("Cookie".into(), "sid=top-secret-cookie".into());
        headers.insert("Proxy-Authorization".into(), "Basic c2VjcmV0".into());
        headers.insert("X-Safe-Trace".into(), "keep-across-origin".into());

        // 1. Cross-origin (different port) 302 redirect MUST strip Authorization, Cookie, Proxy-Authorization!
        let cross_resp = execute_sandboxed_fetch(
            &perms,
            &blacklist,
            &resolver,
            NetFetchRequest {
                url: format!("http://127.0.0.1:{origin_port}/cross"),
                method: Some("GET".into()),
                headers: headers.clone(),
                body: None,
                timeout_ms: Some(3000),
            },
        )
        .await
        .unwrap();
        assert_eq!(cross_resp.status, 200);
        target_srv.await.unwrap();
        let cross_raw = captured_cross.lock().unwrap().to_ascii_lowercase();
        assert!(
            cross_raw.contains("x-safe-trace: keep-across-origin"),
            "safe non-auth header should survive cross-origin redirect: {cross_raw}"
        );
        assert!(
            !cross_raw.contains("super-secret-token") && !cross_raw.contains("authorization:"),
            "Authorization MUST be stripped on cross-origin redirect: {cross_raw}"
        );
        assert!(
            !cross_raw.contains("top-secret-cookie") && !cross_raw.contains("cookie:"),
            "Cookie MUST be stripped on cross-origin redirect: {cross_raw}"
        );
        assert!(
            !cross_raw.contains("proxy-authorization:"),
            "Proxy-Authorization MUST be stripped on cross-origin redirect: {cross_raw}"
        );

        // 2. Same-origin 302 redirect preserves Authorization cleanly.
        let same_resp = execute_sandboxed_fetch(
            &perms,
            &blacklist,
            &resolver,
            NetFetchRequest {
                url: format!("http://127.0.0.1:{origin_port}/same"),
                method: Some("GET".into()),
                headers,
                body: None,
                timeout_ms: Some(3000),
            },
        )
        .await
        .unwrap();
        assert_eq!(same_resp.status, 200);
        origin_srv.await.unwrap();
        let same_raw = captured_same.lock().unwrap().to_ascii_lowercase();
        assert!(
            same_raw.contains("authorization: bearer super-secret-token"),
            "same-origin redirect should preserve Authorization: {same_raw}"
        );
    }

    #[tokio::test]
    async fn streaming_fetch_aborts_chunked_response_exceeding_max_bytes() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 1024];
            let _ = sock.read(&mut req_buf).await;
            // Send chunked transfer without Content-Length exceeding MAX_HTTP_RESPONSE_BYTES (8 MiB).
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n")
                .await;
            let chunk = vec![b'A'; 65536];
            let header = format!("{:x}\r\n", chunk.len());
            // Send up to 160 chunks (10 MiB); client must abort right after 8 MiB!
            for _ in 0..160 {
                if sock.write_all(header.as_bytes()).await.is_err()
                    || sock.write_all(&chunk).await.is_err()
                    || sock.write_all(b"\r\n").await.is_err()
                {
                    break;
                }
            }
            let _ = sock.write_all(b"0\r\n\r\n").await;
        });

        let perms = NetPermissions {
            public: None,
            lan: None,
            loopback: Some(NetLoopbackPermission { ports: vec![port] }),
        };
        let err = execute_sandboxed_fetch(
            &perms,
            &HostPortBlacklist::default(),
            &SystemDnsResolver,
            NetFetchRequest {
                url: format!("http://127.0.0.1:{port}/bomb"),
                method: Some("GET".into()),
                headers: BTreeMap::new(),
                body: None,
                timeout_ms: Some(5000),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "NET_ERROR");
        assert!(err.message.contains("超过上限"));
        let _ = srv.await;
    }
}
