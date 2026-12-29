use crate::{
    client_identity, cloud_backoff,
    error::{AppError, Result},
    models::{epoch_secs, id, QrView, SessionView},
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use reqwest::{cookie::Jar, Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{ops::Deref, sync::Arc, time::Duration};
use tokio::sync::Mutex;
use zeroize::{Zeroize, Zeroizing};
fn user_agent(sid: &str, device_id: &str) -> String {
    if sid == "oauth2.0" {
        crate::cloud_assistant::protocol::USER_AGENT.to_owned()
    } else {
        client_identity::user_agent(device_id)
    }
}

const CREDENTIAL_SERVICE: &str = "io.mijiadesktop.client.session.v1";
const CREDENTIAL_ACCOUNT: &str = "active";
const AUTH_RESPONSE_LIMIT: usize = 1_000_000;
const QR_IMAGE_LIMIT: usize = 2_000_000;

// Intentionally no Debug: these fields must never reach logs, errors or the frontend.
#[derive(Serialize, Deserialize, schemars::JsonSchema)]
pub struct Credentials {
    pub user_id: String,
    pub security: String,
    pub service_token: String,
    pub region: String,
    pub device_id: String,
    pub service_id: String,
    pub c_user_id: String,
}
impl Drop for Credentials {
    fn drop(&mut self) {
        self.user_id.zeroize();
        self.security.zeroize();
        self.service_token.zeroize();
        self.device_id.zeroize();
        self.c_user_id.zeroize();
    }
}
impl Credentials {
    pub(crate) fn copy_secret(&self) -> Self {
        Self {user_id:self.user_id.clone(),security:self.security.clone(),service_token:self.service_token.clone(),region:self.region.clone(),device_id:self.device_id.clone(),service_id:self.service_id.clone(),c_user_id:self.c_user_id.clone()}
    }
    pub fn view(&self) -> SessionView {
        SessionView {
            logged_in: true,
            user_id: Some(self.user_id.clone()),
            region: self.region.clone(),
        }
    }
    pub(crate) fn validate(&self) -> Result<()> {
        validate_region(&self.region)?;
        if self.user_id.is_empty()
            || !self.user_id.bytes().all(|b| b.is_ascii_digit())
            || self.service_token.is_empty()
            || self.device_id.is_empty()
            || !["mijia", "xiaomiio"].contains(&self.service_id.as_str())
            || !cookie_value(&self.service_token)
            || !cookie_value(&self.c_user_id)
            || !cookie_value(&self.device_id)
            || !matches!(B64.decode(&self.security).map(Zeroizing::new), Ok(v) if !v.is_empty())
        {
            return Err(AppError::auth());
        }
        Ok(())
    }
}

fn cookie_value(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b',' | b';' | b'\\'))
}

pub fn validate_region(region: &str) -> Result<()> {
    if ["cn", "de", "us", "ru", "tw", "sg", "in", "i2"].contains(&region) {
        Ok(())
    } else {
        Err(AppError::invalid("不支持的云服务地区。"))
    }
}

/// The application store uses a fixed target in the current operating-system user's secure store.
/// Verification stores have a separate, UUID-qualified target and cannot select it.
pub struct CredentialStore {
    entry: keyring::Entry,
}
impl CredentialStore {
    pub(crate) fn production() -> Result<Self> {
        Self::open(CREDENTIAL_SERVICE)
    }
    pub fn for_verification(id: uuid::Uuid) -> Result<Self> {
        Self::open(&format!("{CREDENTIAL_SERVICE}.verification.{id}"))
    }
    fn open(service: &str) -> Result<Self> {
        Ok(Self {
            entry: keyring::Entry::new(service, CREDENTIAL_ACCOUNT)
                .map_err(|_| AppError::new("credentialStore", "无法打开 系统凭据存储。", false))?,
        })
    }
    pub fn load(&self) -> Result<Option<Credentials>> {
        match self.entry.get_password() {
            Ok(raw) => {
                let raw = Zeroizing::new(raw);
                let parsed = serde_json::from_str::<Credentials>(&raw);
                let credentials = parsed.map_err(|_| {
                    AppError::new(
                        "credentialStore",
                        "保存的会话损坏，请退出登录后重新扫码。",
                        false,
                    )
                })?;
                credentials.validate()?;
                Ok(Some(credentials))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(AppError::new(
                "credentialStore",
                "读取 系统凭据存储失败。",
                false,
            )),
        }
    }
    pub fn save(&self, credentials: &Credentials) -> Result<()> {
        credentials.validate()?;
        let raw =
            Zeroizing::new(serde_json::to_string(credentials).map_err(|_| AppError::protocol())?);
        self.entry
            .set_password(&raw)
            .map_err(|_| AppError::new("credentialStore", "保存会话到 系统凭据存储失败。", false))
    }
    pub fn delete(&self) -> Result<()> {
        match self.entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(AppError::new(
                "credentialStore",
                "删除 Windows 保存的会话失败，请重试退出登录。",
                true,
            )),
        }
    }
}
pub fn load() -> Result<Option<Credentials>> {
    let saved = CredentialStore::production()?.load()?;
    if let Some(c) = &saved {
        // Migration is best effort. A vault write failure must not invalidate a
        // working session. A fresh sign-in must successfully persist its ID.
        let _ = client_identity::device_id(Some(&c.device_id));
    }
    Ok(saved)
}
pub fn save(credentials: &Credentials) -> Result<()> {
    CredentialStore::production()?.save(credentials)
}
pub fn delete() -> Result<()> {
    CredentialStore::production()?.delete()
}

fn allowed_auth_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none_or(|p| p == 443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| {
            host == "xiaomi.com"
                || host.ends_with(".xiaomi.com")
                || host == "mi.com"
                || host.ends_with(".mi.com")
                || host == "mijia.tech"
                || host.ends_with(".mijia.tech")
        })
}
fn auth_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_| AppError::protocol())?;
    if allowed_auth_url(&url) {
        Ok(url)
    } else {
        Err(AppError::protocol())
    }
}
pub fn json_body(text: &str) -> Result<Value> {
    serde_json::from_str(
        text.trim()
            .strip_prefix("&&&START&&&")
            .unwrap_or(text.trim()),
    )
    .map_err(|_| AppError::protocol())
}

// The account response may contain passToken. Only account_sso may retain it in
// the OS credential store. It is never part of the active-session or UI DTO.
// Clear all JSON string values as well as the response buffer on every return path.
struct LoginResponse(Value);
impl Deref for LoginResponse {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.0
    }
}
impl Drop for LoginResponse {
    fn drop(&mut self) {
        fn clear(value: &mut Value) {
            match value {
                Value::String(text) => text.zeroize(),
                Value::Array(values) => values.iter_mut().for_each(clear),
                Value::Object(values) => values.values_mut().for_each(clear),
                _ => (),
            }
        }
        clear(&mut self.0);
    }
}
async fn bounded_bytes(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Zeroizing<Vec<u8>>> {
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(AppError::protocol());
    }
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(AppError::network)? {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err(AppError::protocol());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
// Only inspect a small error envelope, even when an intermediary sends HTML.
// Never include response text, cookies or URLs in diagnostics.
pub(crate) async fn rejection_code(response: reqwest::Response) -> bool {
    let Ok(bytes) = bounded_bytes(response, 4096).await else { return false; };
    std::str::from_utf8(&bytes).ok()
        .and_then(|text| json_body(text).ok()).map(LoginResponse)
        .is_some_and(|data| cloud_backoff::check_code(&data).is_err())
}

async fn login_response(response: reqwest::Response) -> Result<LoginResponse> {
    let bytes = bounded_bytes(response, AUTH_RESPONSE_LIMIT).await?;
    let text = std::str::from_utf8(&bytes).map_err(|_| AppError::protocol())?;
    let data = LoginResponse(json_body(text)?);
    cloud_backoff::check_code(&data)?;
    Ok(data)
}
fn successful_code(data: &Value) -> Result<()> {
    match data["code"].as_i64() {
        Some(0) => Ok(()),
        Some(code) => {
            login_security_status(data)?;
            Err(AppError::new("loginRejected", format!("小米账号暂未接受登录请求（代码 {code}）。"), true))
        }
        None => Err(AppError::protocol()),
    }
}
fn login_security_status(data: &Value) -> Result<()> {
    let status = match data.get("securityStatus") {
        None => 0,
        Some(Value::Number(number)) => number.as_i64().ok_or_else(AppError::protocol)?,
        Some(Value::String(text)) => text.parse::<i64>().map_err(|_| AppError::protocol())?,
        Some(_) => return Err(AppError::protocol()),
    };
    if status != 0 {
        return Err(AppError::new(
            "loginVerification",
            "小米账号要求额外验证，请在手机上完成后重新扫码。",
            false,
        ));
    }
    Ok(())
}
fn login_ready(data: &Value) -> Result<bool> {
    successful_code(data)?;
    login_security_status(data)?;
    Ok(data.get("location").is_some())
}
fn sso_login_ready(data: &Value) -> Result<()> {
    login_security_status(data)?;
    // Unknown business refusals do not prove the account credential expired.
    if data["code"].as_i64()!=Some(0) {
        return Err(AppError::new("assistantAuthorizationRequired","助手连接暂未被小米服务接受，请重试。",true));
    }
    if data["location"].as_str().is_none_or(|s|s.is_empty()) {
        return Err(AppError::new("assistantSsoVerificationRequired","请重新验证当前小米账号。",false));
    }
    Ok(())
}
fn poll_timeout(expires_at: u64, now: u64) -> Option<Duration> {
    let remaining = expires_at.saturating_sub(now);
    (remaining > 0).then(|| Duration::from_secs(remaining.min(12)))
}

pub struct LoginAttempt {
    pub id: String,
    pub expires_at: u64,
    pub region: String,
    client: Client,
    route:crate::network::Route,
    jar: Arc<Jar>,
    polling_url: Url,
    device_id: String,
    service_id: String,
    pub poll_lock: Mutex<()>,
}

pub enum PollResult {
    Pending,
    Expired,
    Success(Credentials, Option<Zeroizing<String>>),
}
// A distinct SID credential. It cannot be loaded as the active MIoT session.
#[derive(Serialize, Deserialize)]
pub struct OAuthCredentials {
    pub user_id: String,
    pub service_token: String,
}
impl Drop for OAuthCredentials {
    fn drop(&mut self) { self.service_token.zeroize(); }
}
pub enum OAuthPollResult { Pending, Expired, Success(OAuthCredentials) }
fn match_oauth_user(expected:&str,received:&str)->Result<()> {if expected.is_empty()||expected!=received{Err(AppError::new("assistantAccountMismatch","请使用与当前米家登录相同的小米账号扫码。",false))}else{Ok(())}}

fn login_pass_token(data:&Value,supported:bool)->Option<Zeroizing<String>>{
    supported.then(||data["passToken"].as_str()).flatten().filter(|v|!v.is_empty()&&v.len()<=32768&&cookie_value(v)).map(|v|Zeroizing::new(v.to_owned()))
}
fn sts_exchange_url(
    service_id: &str,
    raw_location: &str,
    security: &str,
    nonce: Option<i64>,
) -> Result<Url> {
    let mut location = auth_url(raw_location)?;
    let has_client_sign = location.query_pairs().any(|(k, _)| k == "clientSign");
    if matches!(service_id, "mijia" | "oauth2.0") {
        let nonce = nonce.ok_or_else(AppError::protocol)?;
        if !has_client_sign {
            location
                .query_pairs_mut()
                .append_pair("clientSign", &crate::crypto::sts_signature(nonce, security));
        }
        if service_id == "mijia"
            && !location
                .query_pairs()
                .any(|(k, _)| k == "_userIdNeedEncrypt")
        {
            location
                .query_pairs_mut()
                .append_pair("_userIdNeedEncrypt", "true");
        }
    } else if service_id == "xiaomiio" && !has_client_sign {
        if let Some(nonce) = nonce {
            location
                .query_pairs_mut()
                .append_pair("clientSign", &crate::crypto::sts_signature(nonce, security));
        }
    }
    Ok(location)
}

fn next_sts_redirect(base: &Url, response: &reqwest::Response) -> Option<Url> {
    if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
        return None;
    }
    let raw = response
        .headers()
        .get(reqwest::header::LOCATION)?
        .to_str()
        .ok()?;
    let next = base.join(raw).ok()?;
    allowed_auth_url(&next).then_some(next)
}

fn extract_service_token(service_id: &str, response: &reqwest::Response) -> Option<String> {
    let mut primary = None;
    let mut fallback = None;
    for cookie in response.cookies() {
        if cookie.value().is_empty() {
            continue;
        }
        if cookie.name() == format!("{service_id}_serviceToken") {
            primary = Some(cookie.value().to_owned());
        }
        if cookie.name() == "serviceToken" {
            fallback = Some(cookie.value().to_owned());
        }
    }
    primary.or(fallback).filter(|s| cookie_value(s))
}

fn extract_c_user_id_from_cookie_header(raw: &str) -> Option<String> {
    raw.split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| name.trim() == "cUserId")
        .map(|(_, value)| value.trim().to_owned())
        .filter(|value| !value.is_empty() && cookie_value(value))
}

fn extract_c_user_id(response: &reqwest::Response, jar: &Jar, url: &Url) -> Option<String> {
    use reqwest::cookie::CookieStore;
    if let Some(value) = response
        .cookies()
        .find(|c| c.name() == "cUserId" && !c.value().is_empty())
        .map(|c| c.value().to_owned())
        .filter(|value| cookie_value(value))
    {
        return Some(value);
    }
    jar.cookies(url)
        .and_then(|header| header.to_str().ok().map(str::to_owned))
        .and_then(|raw| extract_c_user_id_from_cookie_header(&raw))
}

fn login_query_params(service_id: &str, device_id: &str, now_ms: u64) -> Vec<(&'static str, String)> {
    let mut query = vec![("sid", service_id.to_owned())];
    if service_id == "oauth2.0" {
        query.extend([
            ("_json", "true".into()),
            ("_hasLogo", "true".into()),
            ("_locale", "zh_CN".into()),
            ("deviceId", device_id.to_owned()),
        ]);
    }
    if service_id == "xiaomiio" {
        query.extend([
            ("_qrsize", "480".to_owned()),
            ("qs", "?sid=xiaomiio&_json=true".to_owned()),
            ("callback", "https://sts.api.io.mi.com/sts".to_owned()),
            ("_hasLogo", "false".to_owned()),
            ("serviceParam", String::new()),
            ("_locale", "zh_CN".to_owned()),
            ("_dc", now_ms.to_string()),
        ]);
    }
    query
}

impl LoginAttempt {
    pub async fn start(region: &str) -> Result<(Self, QrView)> {
        let permit = cloud_backoff::LOGIN.enter(true)?;
        permit.finish(Self::start_sid(region, if region == "cn" { "mijia" } else { "xiaomiio" }).await)
    }
    pub async fn start_oauth() -> Result<(Self, QrView)> {
        Self::start_sid("cn", "oauth2.0").await
    }
    async fn start_sid(region: &str, service_id: &str) -> Result<(Self, QrView)> {
        validate_region(region)?;
        let jar = Arc::new(Jar::default());
        let device_id = if service_id == "oauth2.0" {
            uuid::Uuid::new_v4().simple().to_string()
        } else {
            client_identity::device_id(None)?
        };
        jar.add_cookie_str(
            &format!("deviceId={device_id}; Path=/; Secure"),
            &Url::parse("https://account.xiaomi.com").unwrap(),
        );
        let route=crate::network::route()?;
        let client = route.configure(Client::builder())?
            .user_agent(user_agent(service_id, &device_id))
            .retry(reqwest::retry::never())
            .cookie_provider(jar.clone())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(35))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() > 8 || !allowed_auth_url(attempt.url()) {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
            .build()
            .map_err(AppError::network)?;
        let issued_at = epoch_secs();
        let query = login_query_params(service_id, &device_id, issued_at * 1000);
        let response = client
            .get("https://account.xiaomi.com/longPolling/loginUrl")
            .query(&query)
            .send()
            .await
            .map_err(AppError::network)?;
        let response = cloud_backoff::check_response(response).await?;
        if !response.status().is_success() {
            return Err(AppError::new(
                "login",
                "无法获取扫码登录入口，请稍后重试。",
                true,
            ));
        }
        let data = login_response(response).await?;
        successful_code(&data)?;
        let qr_url = auth_url(data["qr"].as_str().ok_or_else(AppError::protocol)?)?;
        let polling_url = auth_url(data["lp"].as_str().ok_or_else(AppError::protocol)?)?;
        let image = client.get(qr_url).send().await.map_err(AppError::network)?;
        let image = cloud_backoff::check_response(image).await?;
        if !image.status().is_success() {
            return Err(AppError::new("login", "二维码加载失败。", true));
        }
        let mime = image
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|x| x.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .to_owned();
        if !["image/png", "image/jpeg", "image/gif", "image/webp"].contains(&mime.as_str()) {
            cloud_backoff::check_envelope(image).await?;
            return Err(AppError::protocol());
        }
        let bytes = bounded_bytes(image, QR_IMAGE_LIMIT).await?;
        let expires_at = issued_at.saturating_add(data["timeout"].as_u64().unwrap_or(180).min(600));
        if epoch_secs() >= expires_at {
            return Err(AppError::new("login", "二维码已过期，请重新获取。", true));
        }
        let attempt = Self {
            id: uuid::Uuid::new_v4().to_string(),
            expires_at,
            region: region.into(),
            client,
            route,
            jar,
            polling_url,
            device_id,
            service_id: service_id.into(),
            poll_lock: Mutex::new(()),
        };
        let view = QrView {
            attempt_id: attempt.id.clone(),
            qr_data_url: format!("data:{mime};base64,{}", B64.encode(bytes.as_slice())),
            expires_at,
        };
        Ok((attempt, view))
    }

    pub async fn poll(&self) -> Result<PollResult> {
        let permit = cloud_backoff::LOGIN.enter(false)?;
        permit.finish(self.poll_once().await)
    }

    async fn poll_once(&self) -> Result<PollResult> {
        let Some(timeout) = poll_timeout(self.expires_at, epoch_secs()) else {
            return Ok(PollResult::Expired);
        };
        let response = match self
            .client
            .get(self.polling_url.clone())
            .timeout(timeout)
            .send()
            .await
        {
            Ok(r) => r,
            Err(error) if error.is_timeout() => {
                return Ok(if epoch_secs() >= self.expires_at {
                    PollResult::Expired
                } else {
                    PollResult::Pending
                })
            }
            Err(error) => return Err(AppError::network(error)),
        };
        let response = cloud_backoff::check_response(response).await?;
        if !response.status().is_success() {
            return Err(AppError::new(
                "loginConfirmation",
                format!("扫码确认请求失败（HTTP {}），请检查网络和代理。", response.status().as_u16()),
                true,
            ));
        }
        let data = login_response(response).await?;
        if epoch_secs() >= self.expires_at {
            return Ok(PollResult::Expired);
        }
        if !login_ready(&data)? {
            return Ok(PollResult::Pending);
        }
        let credentials=self.finish_login(&data).await?;
        let pass=login_pass_token(&data,self.region=="cn"&&self.service_id=="mijia");
        Ok(PollResult::Success(credentials,pass))
    }

    async fn finish_login(&self, data: &Value) -> Result<Credentials> {
        if self.service_id == "oauth2.0" { return Err(AppError::auth()); }
        let (user_id, security, service_token, c_user_id) = self.finish_parts(data).await?;
        let credentials = Credentials { user_id, security:security.to_string(), service_token, region:self.region.clone(), device_id:self.device_id.clone(), service_id:self.service_id.clone(), c_user_id };
        credentials.validate()?;
        Ok(credentials)
    }
    pub async fn poll_oauth(&self, expected_user: &str) -> Result<OAuthPollResult> {
        if self.service_id != "oauth2.0" { return Err(AppError::auth()); }
        let Some(timeout)=poll_timeout(self.expires_at,epoch_secs()) else {return Ok(OAuthPollResult::Expired)};
        let response=match self.client.get(self.polling_url.clone()).timeout(timeout).send().await {
            Ok(response)=>response,
            Err(e) if e.is_timeout()=>return Ok(if epoch_secs()>=self.expires_at {OAuthPollResult::Expired}else{OAuthPollResult::Pending}),
            Err(_)=>return Err(AppError::new("assistantAuthorizationNetwork","助手扫码暂不可用。",true)),
        };
        if !response.status().is_success(){return Err(AppError::new("assistantAuthorizationNetwork","助手扫码暂不可用。",true));}
        let data=login_response(response).await?;
        if epoch_secs()>=self.expires_at{return Ok(OAuthPollResult::Expired)}
        if !login_ready(&data)?{return Ok(OAuthPollResult::Pending)}
        match_oauth_user(expected_user,&id(&data["userId"]))?;
        let (user_id,_,service_token,_)=self.finish_parts(&data).await?;
        Ok(OAuthPollResult::Success(OAuthCredentials{user_id,service_token}))
    }
    /// Exchanges an account SSO token for a separate business SID. This method
    /// cannot change or overwrite the active MIoT session.
    pub async fn oauth_from_login(c:&Credentials,pass:Zeroizing<String>)->Result<OAuthCredentials>{
        let (user_id,_,service_token,_)=Self::sid_from_login(c,pass,"oauth2.0").await?;
        Ok(OAuthCredentials{user_id,service_token})
    }
    pub async fn mijia_from_login(c:&Credentials,pass:Zeroizing<String>)->Result<Credentials>{
        let (user_id,security,service_token,c_user_id)=Self::sid_from_login(c,pass,"mijia").await?;
        let credentials=Credentials{user_id,security:security.to_string(),service_token,c_user_id,region:c.region.clone(),device_id:c.device_id.clone(),service_id:"mijia".into()};
        credentials.validate()?;Ok(credentials)
    }
    async fn sid_from_login(c:&Credentials,pass:Zeroizing<String>,sid:&str)->Result<(String,Zeroizing<String>,String,String)>{
        if c.region!="cn"||c.service_id!="mijia"||!cookie_value(&pass)||pass.is_empty(){return Err(AppError::auth());}
        if !["mijia","oauth2.0"].contains(&sid){return Err(AppError::auth());}
        let jar=Arc::new(Jar::default());let base=Url::parse("https://account.xiaomi.com/").unwrap();
        for cookie in [Zeroizing::new(format!("userId={}; Path=/; Secure",c.user_id)),Zeroizing::new(format!("passToken={}; Path=/; Secure",pass.as_str())),Zeroizing::new(format!("deviceId={}; Path=/; Secure",c.device_id))]{jar.add_cookie_str(&cookie,&base);}
        let route=crate::network::route()?;
        let client=route.configure(Client::builder())?.user_agent(user_agent(sid, &c.device_id)).retry(reqwest::retry::never()).cookie_provider(jar.clone()).timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::none()).build().map_err(AppError::network)?;
        let response=client.get("https://account.xiaomi.com/pass/serviceLogin").query(&[("sid",sid),("_json","true"),("_locale","zh_CN")]).send().await.map_err(AppError::network)?;
        let response = cloud_backoff::check_response(response).await?;
        if response.status().as_u16()==401{return Err(AppError::new("assistantSsoVerificationRequired","请重新验证当前小米账号。",false));}
        if !response.status().is_success(){return Err(AppError::new("assistantAuthorizationNetwork","助手连接暂不可用，请稍后重试。",true));}
        let data=login_response(response).await?;sso_login_ready(&data)?;
        match_oauth_user(&c.user_id,&id(&data["userId"]))?;
        drop(client);drop(jar);drop(pass);
        let jar=Arc::new(Jar::default());
        jar.add_cookie_str(&format!("deviceId={}; Path=/; Secure",c.device_id),&base);
        let client=route.configure(Client::builder())?.user_agent(user_agent(sid, &c.device_id)).retry(reqwest::retry::never()).cookie_provider(jar.clone()).timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::none()).build().map_err(AppError::network)?;
        let attempt=Self{id:uuid::Uuid::new_v4().to_string(),expires_at:epoch_secs()+30,region:"cn".into(),client,route,jar,polling_url:base,device_id:c.device_id.clone(),service_id:sid.into(),poll_lock:Mutex::new(())};
        attempt.finish_parts(&data).await
    }
    async fn finish_parts(&self, data: &Value) -> Result<(String, Zeroizing<String>, String, String)> {
        let raw_location = data["location"].as_str().ok_or_else(AppError::protocol)?;
        let security = Zeroizing::new(
            data["ssecurity"]
                .as_str()
                .ok_or_else(AppError::protocol)?
                .to_owned(),
        );
        let user_id = id(&data["userId"]);
        let nonce = data["nonce"]
            .as_i64()
            .or_else(|| data["nonce"].as_str().and_then(|s| s.parse().ok()));
        let mut location = sts_exchange_url(&self.service_id, raw_location, &security, nonce)?;
        // APK STS exchange accepts 200/302 and reads this response's cookies directly.
        // Overseas xiaomiio STS may bounce once to a regional Xiaomi STS host before
        // issuing serviceToken; follow at most 2 validated Xiaomi HTTPS hops if needed.
        let sts_client = self.route.configure(Client::builder())?
            .user_agent(user_agent(&self.service_id, &self.device_id))
            .retry(reqwest::retry::never())
            .cookie_provider(self.jar.clone())
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(AppError::network)?;
        let max_hops = if self.service_id == "xiaomiio" { 3 } else { 1 };
        let mut last_response = None;
        for hop in 0..max_hops {
            let response = sts_client
                .get(location.clone())
                .send()
                .await
                .map_err(AppError::network)?;
            let response = cloud_backoff::check_response(response).await?;
            let status = response.status().as_u16();
            if status != 200 && status != 302 {
                return Err(AppError::new(
                    "sessionExchange",
                    format!("登录会话交换失败（HTTP {status}），请检查网络和代理。"),
                    true,
                ));
            }
            if let Some(token) = extract_service_token(&self.service_id, &response) {
                let mut c_user_id = id(&data["cUserId"]);
                if c_user_id.is_empty() {
                    if let Some(from_cookie) = extract_c_user_id(&response, &self.jar, &location) {
                        c_user_id = from_cookie;
                    }
                }
                return Ok((user_id, security, token, c_user_id));
            }
            if hop + 1 < max_hops {
                if let Some(next) = next_sts_redirect(&location, &response) {
                    location = next;
                    continue;
                }
            }
            last_response = Some(response);
            break;
        }
        if let Some(response) = last_response {
            // STS can reject the client in a 200 JSON envelope without issuing
            // a cookie. Missing cookies alone do not prove session expiry.
            if response.status().is_success() {
                cloud_backoff::check_envelope(response).await?;
            }
        }
        Err(AppError::new(
            "sessionExchange",
            "登录服务未返回有效会话，请检查地区和代理后重试。",
            true,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sid_specific_identity_is_consistent_without_crossing_into_oauth() {
        let id = "mock-instance";
        let app = client_identity::user_agent(id);
        assert_eq!(user_agent("mijia", id), app);
        assert_eq!(user_agent("xiaomiio", id), app);
        assert_ne!(user_agent("oauth2.0", id), app);
        assert_eq!(user_agent("oauth2.0", id), crate::cloud_assistant::protocol::USER_AGENT);
    }

    #[test]
    fn sso_connection_refusal_is_not_automatically_a_scan_requirement() {
        assert_eq!(sso_login_ready(&serde_json::json!({"code":12345})).unwrap_err().kind,"assistantAuthorizationRequired");
        assert_eq!(sso_login_ready(&serde_json::json!({"code":0,"securityStatus":16})).unwrap_err().kind,"loginVerification");
        assert_eq!(sso_login_ready(&serde_json::json!({"code":0})).unwrap_err().kind,"assistantSsoVerificationRequired");
        assert!(sso_login_ready(&serde_json::json!({"code":0,"location":"https://sts.api.mijia.tech/sts"})).is_ok());
    }
    #[test]fn same_scan_pass_token_is_ephemeral_optional_and_not_a_session_field(){
        let data=serde_json::json!({"passToken":"mock-ephemeral"});
        assert_eq!(login_pass_token(&data,true).unwrap().as_str(),"mock-ephemeral");
        assert!(login_pass_token(&data,false).is_none());
        assert!(login_pass_token(&serde_json::json!({}),true).is_none());
        assert!(login_pass_token(&serde_json::json!({"passToken":"bad;cookie"}),true).is_none());
        assert!(!serde_json::to_value(credentials()).unwrap().as_object().unwrap().contains_key("passToken"));
    }
    #[test]
    fn oauth_qr_requires_the_existing_account_before_any_sts_exchange(){assert!(match_oauth_user("1","1").is_ok());assert_eq!(match_oauth_user("1","2").unwrap_err().kind,"assistantAccountMismatch");assert!(match_oauth_user("","").is_err());}
    #[test]
    fn sts_exchange_url_signs_missing_client_sign_without_duplicating_overseas_param() {
        let sec = B64.encode([7u8; 16]);
        let already = sts_exchange_url(
            "xiaomiio",
            "https://sts.api.io.mi.com/sts?ticket=abc&clientSign=existing",
            &sec,
            Some(42),
        )
        .unwrap();
        let signs: Vec<_> = already
            .query_pairs()
            .filter(|(k, _)| k == "clientSign")
            .map(|(_, v)| v.into_owned())
            .collect();
        assert_eq!(signs, vec!["existing"]);

        let signed = sts_exchange_url(
            "xiaomiio",
            "https://sts.api.io.mi.com/sts?ticket=abc",
            &sec,
            Some(42),
        )
        .unwrap();
        let expected = crate::crypto::sts_signature(42, &sec);
        assert!(signed
            .query_pairs()
            .any(|(k, v)| k == "clientSign" && v == expected));
        assert!(!signed.query_pairs().any(|(k, _)| k == "_userIdNeedEncrypt"));

        let mijia = sts_exchange_url(
            "mijia",
            "https://sts.api.mijia.tech/sts?ticket=abc",
            &sec,
            Some(42),
        )
        .unwrap();
        assert!(mijia
            .query_pairs()
            .any(|(k, v)| k == "clientSign" && v == expected));
        assert!(mijia
            .query_pairs()
            .any(|(k, v)| k == "_userIdNeedEncrypt" && v == "true"));
        assert!(sts_exchange_url("mijia", "https://sts.api.mijia.tech/sts", &sec, None).is_err());
        assert!(sts_exchange_url("xiaomiio", "https://evil.example/sts", &sec, Some(1)).is_err());
    }
    #[test]
    fn login_destinations_cannot_escape_xiaomi_tls_hosts() {
        for raw in [
            "https://account.xiaomi.com.evil.org/",
            "http://account.xiaomi.com/",
            "https://evilmi.com/",
            "https://user@account.xiaomi.com/",
            "https://account.xiaomi.com:8443/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://account.xiaomi.com@127.0.0.1/",
            "https://account.xiaomi.com./",
        ] {
            assert!(auth_url(raw).is_err());
        }
        assert!(auth_url("https://sts.api.io.mi.com/sts?ticket=test").is_ok());
        assert!(auth_url("https://account.xiaomi.com/longPolling/loginUrl").is_ok());
        assert!(auth_url("https://api.mijia.tech/sts").is_ok());
    }
    #[test]
    fn parses_xiaomi_json_prefix() {
        assert_eq!(json_body("&&&START&&&{\"code\":0}").unwrap()["code"], 0);
        assert_eq!(
            json_body(" \n&&&START&&&{\"code\":0}\n").unwrap()["code"],
            0
        );
        assert!(json_body("&&&START&&&not json").is_err());
    }
    #[test]
    fn polling_deadline_never_extends_the_qr_lifetime() {
        assert_eq!(poll_timeout(100, 88), Some(Duration::from_secs(12)));
        assert_eq!(poll_timeout(100, 99), Some(Duration::from_secs(1)));
        assert_eq!(poll_timeout(100, 100), None);
        assert_eq!(poll_timeout(100, 101), None);
    }
    #[test]
    fn polling_errors_or_verification_are_never_treated_as_pending_or_success() {
        for value in [
            serde_json::json!({}),
            serde_json::json!({"code": "0"}),
            serde_json::json!({"code": 1}),
            serde_json::json!({"code": 0, "securityStatus": 1}),
            serde_json::json!({"code": 0, "securityStatus": "1"}),
            serde_json::json!({"code": 0, "securityStatus": true}),
            serde_json::json!({"code": 0, "securityStatus": "unknown"}),
        ] {
            assert!(login_ready(&value).is_err());
        }
        assert!(!login_ready(&serde_json::json!({"code":0})).unwrap());
        assert!(login_ready(&serde_json::json!({
            "code":0,"securityStatus":"0","location":"https://api.mijia.tech/sts"
        }))
        .unwrap());
    }
    #[test]
    fn business_refusal_and_account_challenge_are_distinct() {
        let refusal = login_ready(&serde_json::json!({"code":42,"description":"secret"})).unwrap_err();
        assert_eq!(refusal.kind, "loginRejected");
        assert!(!refusal.message.contains("secret"));
        assert_eq!(login_ready(&serde_json::json!({"code":42,"securityStatus":1})).unwrap_err().kind, "loginVerification");
    }
    fn credentials() -> Credentials {
        Credentials {
            user_id: "0".into(),
            security: B64.encode([0; 16]),
            service_token: "isolated-test-token".into(),
            region: "cn".into(),
            device_id: uuid::Uuid::new_v4().simple().to_string(),
            service_id: "mijia".into(),
            c_user_id: "isolated-test-user".into(),
        }
    }
    #[cfg(windows)]
    #[test]
    fn windows_session_store_survives_reopening() {
        let id = uuid::Uuid::new_v4();
        let sample = credentials();
        CredentialStore::for_verification(id).unwrap().save(&sample).unwrap();
        let reopened = CredentialStore::for_verification(id).unwrap();
        let saved = reopened.load();
        reopened.delete().unwrap();
        assert!(saved.unwrap().is_some_and(|stored| stored.device_id == sample.device_id));
    }
    #[test]
    fn invalid_persisted_credentials_cannot_inject_cloud_cookies() {
        assert!(credentials().validate().is_ok());
        for value in [
            "x; serviceToken=other",
            "x\r\nCookie:other",
            "x y",
            "x\\y",
            "x,y",
            "x\"y",
            "设备",
        ] {
            let mut credentials = credentials();
            credentials.device_id = value.into();
            assert!(credentials.validate().is_err());
            credentials.device_id = "safe".into();
            credentials.service_token = value.into();
            assert!(credentials.validate().is_err());
            credentials.service_token = "safe".into();
            credentials.c_user_id = value.into();
            assert!(credentials.validate().is_err());
        }
    }
    #[test]
    fn persisted_credentials_require_identity_key_service_and_region() {
        let mut credentials = credentials();
        credentials.user_id = "not-numeric".into();
        assert!(credentials.validate().is_err());
        credentials.user_id = "0".into();
        credentials.security = "not-base64".into();
        assert!(credentials.validate().is_err());
        credentials.security = B64.encode([0; 16]);
        credentials.service_id = "unrelated-service".into();
        assert!(credentials.validate().is_err());
        credentials.service_id = "mijia".into();
        credentials.region = "evil.example".into();
        assert!(credentials.validate().is_err());
    }
    #[test]
    fn xiaomiio_login_query_avoids_double_encoding_qs_param() {
        let params = login_query_params("xiaomiio", "dev123", 1700000000000);
        let client = Client::builder().no_proxy().build().unwrap();
        let req = client
            .get("https://account.xiaomi.com/longPolling/loginUrl")
            .query(&params)
            .build()
            .unwrap();
        let query = req.url().query().unwrap();
        assert!(query.contains("qs=%3Fsid%3Dxiaomiio%26_json%3Dtrue"), "unexpected query: {query}");
        assert!(!query.contains("%253F"), "qs must not be double-encoded: {query}");
    }
    #[test]
    fn extracts_c_user_id_fallback_from_cookie_header() {
        assert_eq!(
            extract_c_user_id_from_cookie_header("serviceToken=abc; cUserId=enc-user-42; path=/"),
            Some("enc-user-42".into())
        );
        assert_eq!(extract_c_user_id_from_cookie_header("serviceToken=abc"), None);
        assert_eq!(extract_c_user_id_from_cookie_header("cUserId="), None);
        assert_eq!(extract_c_user_id_from_cookie_header("cUserId=bad value"), None);
    }
}
