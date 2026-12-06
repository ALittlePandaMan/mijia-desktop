use super::{
    invalid,
    package::{digest_valid, identifier, MAX_ZIP},
    AppError, Result,
};
use reqwest::{Client, Response, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;

const INDEX: &str =
    "https://raw.githubusercontent.com/ALittlePandaMan/mijia-desktop-plugin-registry/main/registry-v1.json";
const ASSET: &str = "mijia-plugin.zip";
const MAX_INDEX: usize = 256 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Source {
    pub repo: String,
    pub tag: String,
    pub asset_id: u64,
    pub digest: String,
    pub curated: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub catalog_history: bool,
}
impl Source {
    pub fn follows_catalog(&self) -> bool {
        self.curated || self.catalog_history
    }
    pub fn valid(&self) -> bool {
        !(self.curated && self.catalog_history)
            && parse_repository(&self.repo).is_ok()
            && component(&self.tag, 96)
            && self.asset_id != 0
            && digest_valid(&self.digest)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub icon_png:Option<String>,
    pub id: String,
    pub name: String,
    pub repo: String,
    pub tag: String,
    pub version: String,
    pub digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}
impl Entry {
    fn valid(&self) -> bool {
        self.icon_png.as_ref().is_none_or(|s|{
                use base64::Engine;
                s.len()<=22000 && base64::engine::general_purpose::STANDARD.decode(s).is_ok_and(|data|
                    image::ImageReader::with_format(std::io::Cursor::new(data),image::ImageFormat::Png)
                    .into_dimensions().is_ok_and(|(w,h)|(1..=256).contains(&w)&&(1..=256).contains(&h)))
            })
            && identifier(&self.id)
            && !self.name.trim().is_empty()
            && self.name.chars().count() <= 72
            && !self.name.chars().any(char::is_control)
            && parse_repository(&self.repo).is_ok()
            && component(&self.tag, 96)
            && self.version.len() <= 64
            && semver::Version::parse(&self.version).is_ok()
            && digest_valid(&self.digest)
            && self.description.as_deref().is_none_or(|text| display_text(text, 300))
            && self.category.as_deref().is_none_or(|text| display_text(text, 24))
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Directory {
    plugin_api: u16,
    plugins: Vec<serde_json::Value>,
}
fn parse_catalog(bytes: &[u8]) -> Result<Vec<Entry>> {
    let index: Directory =
        serde_json::from_slice(bytes).map_err(|_| invalid("插件目录格式无效。"))?;
    let plugins = index.plugins.into_iter().map(|mut value| {
        if let Some(entry) = value.as_object_mut() {
            entry.remove("reviewedHidDigests");
        }
        serde_json::from_value::<Entry>(value).map_err(|_| invalid("插件目录包含无效条目。"))
    }).collect::<Result<Vec<_>>>()?;
    let mut ids = std::collections::HashSet::new();
    if index.plugin_api != 1
        || plugins.len() > 200
        || !plugins
            .iter()
            .all(|entry| entry.valid() && ids.insert(&entry.id))
    {
        return Err(invalid("插件目录包含无效条目。"));
    }
    Ok(plugins)
}
fn display_text(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}
fn component(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && !matches!(text, "." | "..")
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
}
pub(super) fn parse_repository(repo: &str) -> Result<(&str, &str)> {
    let (owner, name) = repo
        .split_once('/')
        .ok_or_else(|| invalid("请输入公开的 GitHub 仓库链接。"))?;
    if !component(owner, 39)
        || !component(name, 100)
        || !owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(invalid("GitHub 仓库地址无效。"));
    }
    Ok((owner, name))
}
pub(super) fn project_url(repo: &str, tag: Option<&str>) -> Result<String> {
    let (owner, name) = parse_repository(repo)?;
    match tag {
        None => Ok(format!("https://github.com/{owner}/{name}")),
        Some(tag) if component(tag, 96) => {
            Ok(format!("https://github.com/{owner}/{name}/releases/tag/{tag}"))
        }
        Some(_) => Err(invalid("GitHub Release 链接无效。")),
    }
}
pub(super) fn parse_link(link: &str) -> Result<(String, Option<String>)> {
    if link.len() > 512 {
        return Err(invalid("GitHub 链接过长。"));
    }
    let url = Url::parse(link.trim()).map_err(|_| invalid("请输入公开的 GitHub 仓库链接。"))?;
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid("请输入公开的 GitHub 仓库或 Release 链接。"));
    }
    let parts: Vec<_> = url
        .path()
        .trim_end_matches('/')
        .split('/')
        .skip(1)
        .collect();
    let (owner, name, tag) = match parts.as_slice() {
        [owner, name] | [owner, name, "releases"] | [owner, name, "releases", "latest"] => {
            (*owner, *name, None)
        }
        [owner, name, "releases", "tag", tag] if component(tag, 96) => {
            (*owner, *name, Some((*tag).to_owned()))
        }
        _ => return Err(invalid("请输入公开的 GitHub 仓库或 Release 链接。")),
    };
    let repo = format!("{owner}/{}", name.strip_suffix(".git").unwrap_or(name));
    parse_repository(&repo)?;
    Ok((repo.to_ascii_lowercase(), tag))
}
fn network() -> AppError {
    AppError::new("pluginNetwork", "暂时无法从 GitHub 读取插件。", true)
}
fn allowed_origin(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some(
                "api.github.com"
                    | "github.com"
                    | "raw.githubusercontent.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
pub(super) fn client() -> Result<Client> {
    Client::builder()
        .user_agent(concat!("mijia-desktop/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let same_repository = attempt.previous().first().is_none_or(|initial| {
                initial.host_str() != Some("api.github.com")
                    || (initial.host_str() == attempt.url().host_str()
                        && initial.path().eq_ignore_ascii_case(attempt.url().path()))
            });
            if same_repository && attempt.previous().len() < 4 && allowed_origin(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("unexpected download redirect")
            }
        }))
        .build()
        .map_err(|_| network())
}
async fn bytes(mut response: Response, limit: usize) -> Result<Vec<u8>> {
    if !response.status().is_success() || !allowed_origin(response.url()) {
        return Err(network());
    }
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(invalid("GitHub 文件超过大小限制。"));
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| network())? {
        if chunk.len() > limit - data.len() {
            return Err(invalid("GitHub 文件超过大小限制。"));
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}
pub(super) fn bundled_catalog() -> Vec<Entry> {
    parse_catalog(include_bytes!("../../../plugins/compat/registry-v1.json"))
        .expect("bundled plugin registry")
}
pub(super) async fn catalog(client: &Client) -> Result<Vec<Entry>> {
    let response = client.get(INDEX).send().await.map_err(|_| network())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(bundled_catalog());
    }
    parse_catalog(&bytes(response, MAX_INDEX).await?)
}

#[derive(Deserialize)]
struct Asset {
    id: u64,
    name: String,
    state: String,
    digest: Option<String>,
    size: usize,
}
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Version {
    pub tag: String,
    pub version: String,
    #[serde(skip)]
    pub digest: String,
}

impl Version {
    pub fn number(&self) -> semver::Version {
        semver::Version::parse(&self.version).expect("validated plugin version")
    }
}

impl From<&Entry> for Version {
    fn from(entry: &Entry) -> Self {
        Self {
            tag: entry.tag.clone(),
            version: entry.version.clone(),
            digest: entry.digest.clone(),
        }
    }
}

impl Release {
    fn asset(&self) -> Result<(&Asset, &str)> {
        let official = self.assets.iter().any(|asset| asset.name == ASSET);
        let mut assets = self.assets.iter().filter(|asset| {
            if official {
                asset.name == ASSET
            } else {
                asset.name.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("zip"))
            }
        });
        let asset = assets
            .next()
            .filter(|asset| asset.state == "uploaded" && asset.id != 0
                && (1..=MAX_ZIP).contains(&asset.size)
                && asset.name.len() <= 255
                && !asset.name.chars().any(|ch| ch.is_control() || matches!(ch, '/' | '\\')))
            .ok_or_else(|| invalid("此 Release 没有可安装的 ZIP 附件。"))?;
        if assets.next().is_some() {
            return Err(invalid("此 Release 有多个 ZIP 附件，请将插件包命名为 mijia-plugin.zip。"));
        }
        let digest = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .filter(|digest| digest_valid(digest))
            .ok_or_else(|| invalid("此 Release 资产缺少 SHA-256 摘要。"))?;
        Ok((asset, digest))
    }

    fn stable_version(&self) -> Option<Version> {
        if self.draft || self.prerelease || !component(&self.tag_name, 96) {
            return None;
        }
        let version = self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name);
        if version.len() > 64 || !semver::Version::parse(version).ok()?.pre.is_empty() {
            return None;
        }
        let (_, digest) = self.asset().ok()?;
        Some(Version {
            tag: self.tag_name.clone(),
            version: version.to_owned(),
            digest: digest.to_owned(),
        })
    }
}

async fn metadata(client: &Client, repo: &str, path: &str, limit: usize) -> Result<Vec<u8>> {
    parse_repository(repo)?;
    let response = client
        .get(format!("https://api.github.com/repos/{repo}/releases{path}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| network())?;
    bytes(response, limit).await
}

pub(super) async fn latest_version(client: &Client, repo: &str) -> Result<Option<Version>> {
    let data = metadata(client, repo, "/latest", MAX_INDEX).await?;
    let release: Release = serde_json::from_slice(&data).map_err(|_| network())?;
    Ok(release.stable_version())
}

pub(super) async fn tagged_version(client: &Client, repo: &str, tag: &str) -> Result<Option<Version>> {
    if !component(tag, 96) {
        return Ok(None);
    }
    let data = metadata(client, repo, &format!("/tags/{tag}"), MAX_INDEX).await?;
    let release: Release = serde_json::from_slice(&data).map_err(|_| network())?;
    Ok((release.tag_name == tag).then(|| release.stable_version()).flatten())
}

pub(super) async fn release_versions(client: &Client, repo: &str) -> Result<Vec<Version>> {
    let mut versions = Vec::new();
    for page in 1..=4 {
        let data = metadata(client, repo, &format!("?per_page=25&page={page}"), MAX_INDEX * 4).await?;
        let releases: Vec<Release> = serde_json::from_slice(&data).map_err(|_| network())?;
        versions.extend(releases.iter().filter_map(Release::stable_version));
        if releases.len() < 25 {
            break;
        }
    }
    versions.sort_by_cached_key(|version| std::cmp::Reverse(version.number()));
    versions.dedup_by(|a, b| a.tag == b.tag);
    Ok(versions)
}
pub(super) async fn resolve(
    client: &Client,
    repo: &str,
    tag: Option<&str>,
    pinned: Option<&Entry>,
) -> Result<(Source, Vec<u8>)> {
    resolve_with(repo, tag, pinned, |url, limit| async move {
        let mut request = client.get(url);
        if limit == MAX_INDEX {
            request = request.header("Accept", "application/vnd.github+json");
        }
        bytes(request.send().await.map_err(|_| network())?, limit).await
    })
    .await
}
async fn resolve_with<F, Fut>(
    repo: &str,
    tag: Option<&str>,
    pinned: Option<&Entry>,
    fetch: F,
) -> Result<(Source, Vec<u8>)>
where
    F: Fn(String, usize) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<u8>>>,
{
    parse_repository(repo)?;
    if tag.is_some_and(|tag| !component(tag, 96)) {
        return Err(invalid("GitHub Release 标签无效。"));
    }
    let path = tag
        .map(|tag| format!("tags/{tag}"))
        .unwrap_or_else(|| "latest".into());
    let metadata = fetch(
        format!("https://api.github.com/repos/{repo}/releases/{path}"),
        MAX_INDEX,
    )
    .await?;
    let release: Release = serde_json::from_slice(&metadata).map_err(|_| network())?;
    if release.draft
        || !component(&release.tag_name, 96)
        || tag.is_some_and(|tag| release.tag_name != tag)
    {
        return Err(invalid("GitHub Release 无效。"));
    }
    let (asset, digest) = release.asset()?;
    if pinned.is_some_and(|entry| {
        !entry.repo.eq_ignore_ascii_case(repo)
            || entry.tag != release.tag_name
            || entry.digest != digest
    }) {
        return Err(invalid("Release 资产与插件目录锁定的版本不一致。"));
    }
    let mut url = Url::parse(&format!("https://github.com/{repo}/releases/download/"))
        .map_err(|_| network())?;
    url.path_segments_mut().map_err(|_| network())?.pop_if_empty()
        .extend([release.tag_name.as_str(), asset.name.as_str()]);
    let data = fetch(url.into(), MAX_ZIP).await?;
    if data.len() != asset.size || sha256(&data) != digest {
        return Err(invalid("插件包 SHA-256 校验失败。"));
    }
    Ok((
        Source {
            repo: repo.to_ascii_lowercase(),
            tag: release.tag_name.clone(),
            asset_id: asset.id,
            digest: digest.to_owned(),
            curated: pinned.is_some(),
            catalog_history: false,
        },
        data,
    ))
}
pub(super) fn sha256(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_published_stable_tags_with_one_verified_asset_are_listed() {
        let mut release: Release = serde_json::from_value(serde_json::json!({
            "tag_name":"v2.1.0","draft":false,"prerelease":false,"assets":[{
                "id":24,"name":ASSET,"state":"uploaded","digest":format!("sha256:{}", "a".repeat(64)),"size":8
            }]
        })).unwrap();
        assert_eq!(release.stable_version().unwrap().version, "2.1.0");
        release.prerelease = true;
        assert!(release.stable_version().is_none());
        release.prerelease = false;
        release.tag_name = "v2.2.0-beta.1".into();
        assert!(release.stable_version().is_none());
        release.tag_name = "v2.2.0".into();
        release.draft = true;
        assert!(release.stable_version().is_none());
        release.draft = false;
        release.assets[0].digest = None;
        assert!(release.stable_version().is_none());
    }

    #[test]
    fn zip_selection_prefers_canonical_name_and_rejects_ambiguity() {
        let asset = |id, name: &str| Asset {
            id, name: name.into(), state: "uploaded".into(), size: 10,
            digest: Some(format!("sha256:{}", "0".repeat(64))),
        };
        let mut release = Release {
            tag_name: "v1.0.0".into(), draft: false, prerelease: false,
            assets: vec![asset(1, "插件 beta.ZIP"), asset(2, "notes.txt")],
        };
        assert_eq!(release.asset().unwrap().0.id, 1);
        release.assets.push(asset(3, "also.zip"));
        assert!(release.asset().is_err());
        release.assets.push(asset(4, ASSET));
        assert_eq!(release.asset().unwrap().0.id, 4);
    }

    #[tokio::test]
    async fn github_release_and_catalog_paths_both_pin_verified_bytes() {
        use axum::{routing::get, Router};
        let package = b"plugin fixture".to_vec();
        let digest = sha256(&package);
        let metadata = serde_json::json!({"tag_name":"v1.0.0","draft":false,"assets":[{
            "id":24,"name":ASSET,"state":"uploaded","digest":format!("sha256:{digest}"),"size":package.len()
        }]});
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let download = package.clone();
        let server = tokio::spawn(async move {
            let app = Router::new()
                .route(
                    "/repos/demo/adapter/releases/{tag}",
                    get({
                        let metadata = metadata.to_string();
                        move || {
                            let metadata = metadata.clone();
                            async move { metadata }
                        }
                    }),
                )
                .route(
                    "/repos/demo/adapter/releases/tags/v1.0.0",
                    get({
                        let metadata = metadata.to_string();
                        move || {
                            let metadata = metadata.clone();
                            async move { metadata }
                        }
                    }),
                )
                .route(
                    "/demo/adapter/releases/download/v1.0.0/mijia-plugin.zip",
                    get(move || {
                        let bytes = download.clone();
                        async move { bytes }
                    }),
                );
            axum::serve(listener, app).await.unwrap();
        });
        let client = Client::new();
        let fetch = |url: String, limit: usize| {
            let path = Url::parse(&url).unwrap().path().to_owned();
            let client = client.clone();
            let url = format!("{base}{path}");
            async move {
                let mut sent = client
                    .get(url)
                    .send()
                    .await
                    .unwrap()
                    .error_for_status()
                    .unwrap();
                let mut body = Vec::new();
                while let Some(chunk) = sent.chunk().await.unwrap() {
                    assert!(chunk.len() <= limit - body.len());
                    body.extend_from_slice(&chunk);
                }
                Ok(body)
            }
        };
        let (source, data) = resolve_with("demo/adapter", None, None, fetch)
            .await
            .unwrap();
        assert!(!source.curated);
        assert_eq!(data, package);
        let mut entry = Entry {
            id: "demo.hid".into(),
            name: "Demo".into(),
            repo: "demo/adapter".into(),
            tag: "v1.0.0".into(),
            version: "1.0.0".into(),
            digest,
            description: None,
            category: None,icon_png:None,
        };
        let (source, data) = resolve_with("demo/adapter", Some(&entry.tag), Some(&entry), fetch)
            .await
            .unwrap();
        assert!(source.curated);
        assert_eq!(data, package);
        entry.digest = "0".repeat(64);
        assert!(
            resolve_with("demo/adapter", Some(&entry.tag), Some(&entry), fetch)
                .await
                .is_err()
        );
        server.abort();
    }
    #[test]
    fn accepts_only_public_github_release_links() {
        assert_eq!(
            project_url("SomeUser/Example", None).unwrap(),
            "https://github.com/SomeUser/Example"
        );
        assert_eq!(
            project_url("SomeUser/Example", Some("v1.2.3")).unwrap(),
            "https://github.com/SomeUser/Example/releases/tag/v1.2.3"
        );
        assert!(project_url("github.com@evil.test/example", None).is_err());
        assert!(project_url("someuser/example", Some("../other")).is_err());
        assert_eq!(
            parse_link("https://github.com/SomeUser/Example/releases/tag/v1.2.3").unwrap(),
            ("someuser/example".into(), Some("v1.2.3".into()))
        );
        for url in [
            "https://github.com.evil.test/b/c",
            "https://github.com@evil.test/a/b",
            "http://github.com/a/b",
            "https://github.com/a/b/releases/tag/v1%2f..",
            "https://github.com/a/b?x=1",
            "https://github.com/a/b/blob/main/file",
        ] {
            assert!(parse_link(url).is_err(), "{url}");
        }
    }
}
