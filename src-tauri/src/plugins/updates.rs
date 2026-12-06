use super::{
    github, invalid, scoped, AppError, InstallMode, Manifest, Origin, PluginHost, Result, Store,
};
use serde::Serialize;
use uuid::Uuid;

#[derive(Clone)]
struct Target {
    id: String,
    version: semver::Version,
    origin: Origin,
    repo: String,
    follows_catalog: bool,
}

impl Target {
    fn new(id: String, version: &str, origin: Origin, catalog: &[github::Entry]) -> Option<Self> {
        let (repo, follows_catalog) = match &origin {
            Origin::GitHub { source } => (
                source.repo.clone(),
                source.follows_catalog() || catalog.iter().any(|entry|
                    entry.id == id && entry.repo.eq_ignore_ascii_case(&source.repo)),
            ),
            Origin::File { .. } => (
                catalog.iter().find(|entry| entry.id == id)?.repo.clone(),
                true,
            ),
        };
        Some(Self {
            id,
            version: semver::Version::parse(version).ok()?,
            origin,
            repo,
            follows_catalog,
        })
    }

    fn entry<'a>(&self, catalog: &'a [github::Entry]) -> Option<&'a github::Entry> {
        catalog
            .iter()
            .find(|entry| entry.id == self.id && entry.repo.eq_ignore_ascii_case(&self.repo))
    }

    fn newer(&self, version: &github::Version) -> bool {
        let number = version.number();
        number.pre.is_empty() && number > self.version && version.digest != self.origin.digest()
    }

    async fn verify_origin(
        &self,
        client: &reqwest::Client,
        pinned: Option<&github::Entry>,
    ) -> Result<()> {
        if matches!(self.origin, Origin::GitHub { .. }) {
            return Ok(());
        }
        if pinned.is_some_and(|entry| {
            entry.digest == self.origin.digest() && entry.version == self.version.to_string()
        }) {
            return Ok(());
        }
        let tag = format!("v{}", self.version);
        if github::tagged_version(client, &self.repo, &tag)
            .await?
            .is_some_and(|version| version.digest == self.origin.digest())
        {
            return Ok(());
        }
        Err(invalid("此 ZIP 无法匹配已收录的 GitHub 发布包。"))
    }

    fn verify_installed(&self, store: &Store) -> Result<()> {
        if store
            .slot(&self.id)
            .is_none_or(|slot| slot.current != self.origin)
        {
            return Err(invalid("已安装版本已变化，请重新选择。"));
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AvailableUpdate {
    id: String,
    installed_digest: String,
    latest: github::Version,
}

pub(super) struct History {
    target: Target,
    versions: Vec<github::Version>,
}

pub(super) struct VersionPlan {
    target: Target,
    selected: github::Version,
    pub catalog_pin: Option<github::Entry>,
    history: bool,
}

impl VersionPlan {
    pub fn mode(&self) -> InstallMode {
        InstallMode::Release {
            history: self.history,
            verified_file: matches!(self.target.origin, Origin::File { .. }),
        }
    }

    pub fn verify_installed(&self, store: &Store) -> Result<()> {
        self.target.verify_installed(store)
    }

    pub fn verify_package(&self, manifest: &Manifest, origin: &Origin) -> Result<()> {
        if manifest.id != self.target.id
            || manifest.version != self.selected.version
            || origin.digest() != self.selected.digest
        {
            return Err(invalid("插件包与所选版本不一致。"));
        }
        Ok(())
    }
}

fn needs_catalog(origin: &Origin) -> bool {
    match origin {
        Origin::GitHub { source } => source.follows_catalog(),
        Origin::File { .. } => true,
    }
}

impl PluginHost {
    pub(super) async fn check_updates(&self, id: Option<&str>) -> Result<Vec<AvailableUpdate>> {
        let installed = {
            let inner = self.loaded()?;
            inner
                .store
                .as_ref()
                .unwrap()
                .installed_packages()
                .filter(|(manifest, _)| id.is_none_or(|id| manifest.id == id))
                .map(|(manifest, origin)| {
                    (
                        manifest.id.clone(),
                        manifest.version.clone(),
                        origin.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let client = self.client()?;
        let catalog = if !installed.is_empty() {
            match github::catalog(client).await {
                Ok(entries) => entries,
                Err(error) if id.is_some() && installed.iter().any(|(_, _, origin)| needs_catalog(origin)) => return Err(error),
                Err(_) => github::bundled_catalog(),
            }
        } else {
            Vec::new()
        };
        let mut targets = installed.into_iter().filter_map(|(id, version, origin)| {
            let target = Target::new(id, &version, origin, &catalog)?;
            let pinned = target.entry(&catalog).cloned();
            Some((target, pinned))
        });
        let mut result = Vec::new();
        let mut checks = tokio::task::JoinSet::new();
        loop {
            while checks.len() < 3 {
                let Some((target, pinned)) = targets.next() else {
                    break;
                };
                let client = client.clone();
                checks.spawn(async move {
                    let latest = check_target(&client, &target, pinned.as_ref()).await;
                    (target, latest)
                });
            }
            let Some(checked) = checks.join_next().await else {
                break;
            };
            match checked.map_err(|_| super::device::cancelled())? {
                (target, Ok(Some(latest))) => result.push(AvailableUpdate {
                    id: target.id,
                    installed_digest: target.origin.digest().to_owned(),
                    latest,
                }),
                (_, Err(error)) if id.is_some() => return Err(error),
                _ => (),
            }
        }
        Ok(result)
    }

    pub(super) async fn release_history(
        &self,
        session: Uuid,
        id: &str,
    ) -> Result<Vec<github::Version>> {
        let (target, pinned) = self.version_target(session, id).await?;
        let client = self.client()?;
        let latest = if let Some(entry) = pinned.as_ref() {
            Some(github::Version::from(entry))
        } else {
            github::latest_version(client, &target.repo).await?
        };
        let mut versions = github::release_versions(client, &target.repo).await?;
        if let Some(latest) = latest {
            versions.retain(|item| item.number() < latest.number());
        }
        versions.retain(|item| {
            item.number() != target.version && item.digest != target.origin.digest()
        });
        let mut inner = self.state()?;
        let (page, store) = scoped(&mut inner, session)?;
        target.verify_installed(store)?;
        page.history = Some(History {
            target,
            versions: versions.clone(),
        });
        Ok(versions)
    }

    async fn version_target(
        &self,
        session: Uuid,
        id: &str,
    ) -> Result<(Target, Option<github::Entry>)> {
        let (version, origin) = {
            let mut inner = self.state()?;
            let (_, store) = scoped(&mut inner, session)?;
            let manifest = store
                .manifest(id)
                .ok_or_else(|| invalid("找不到已安装的插件。"))?;
            let slot = store.slot(id).ok_or_else(super::storage_error)?;
            (manifest.version.clone(), slot.current.clone())
        };
        let client = self.client()?;
        let catalog = match github::catalog(client).await {
            Ok(entries) => entries,
            Err(error) if needs_catalog(&origin) => return Err(error),
            Err(_) => github::bundled_catalog(),
        };
        {
            let mut inner = self.state()?;
            let (page, _) = scoped(&mut inner, session)?;
            page.catalog.clone_from(&catalog);
        }
        let target = Target::new(id.to_owned(), &version, origin, &catalog)
            .ok_or_else(|| invalid("此插件没有 GitHub 更新来源。"))?;
        let pinned = target.entry(&catalog).cloned();
        if target.follows_catalog && pinned.is_none() {
            return Err(invalid("目录暂无此插件。"));
        }
        target.verify_origin(client, pinned.as_ref()).await?;
        Ok((target, pinned))
    }

    pub(super) async fn preview_version(
        &self,
        session: Uuid,
        id: String,
        tag: String,
        history: bool,
    ) -> Result<serde_json::Value> {
        let ticket = self.reserve_preview(session)?;
        let (target, pinned) = self.version_target(session, &id).await?;
        let client = self.client()?;
        let (version, pinned) = if history {
            let mut inner = self.state()?;
            let (page, _) = scoped(&mut inner, session)?;
            let version = page
                .history
                .as_ref()
                .filter(|list| {
                    list.target.id == id
                        && list.target.origin == target.origin
                        && list.target.repo.eq_ignore_ascii_case(&target.repo)
                })
                .and_then(|list| list.versions.iter().find(|version| version.tag == tag))
                .filter(|version| {
                    pinned.as_ref().is_none_or(|entry| {
                        version.number() < github::Version::from(entry).number()
                    })
                })
                .cloned()
                .ok_or_else(version_changed)?;
            (version, None)
        } else if let Some(entry) = pinned.filter(|entry| entry.tag == tag) {
            ((&entry).into(), Some(entry))
        } else if target.follows_catalog {
            return Err(version_changed());
        } else {
            let version = github::latest_version(client, &target.repo)
                .await?
                .filter(|version| version.tag == tag)
                .ok_or_else(version_changed)?;
            (version, None)
        };
        if !history && !target.newer(&version) {
            return Err(version_changed());
        }
        let (mut source, bytes) =
            github::resolve(client, &target.repo, Some(&tag), pinned.as_ref()).await?;
        source.catalog_history = history && target.follows_catalog;
        let plan = VersionPlan {
            target,
            selected: version,
            catalog_pin: pinned,
            history,
        };
        self.preview(
            session,
            ticket,
            bytes,
            Origin::GitHub { source },
            super::PreviewPolicy::Update(plan),
        )
        .await
    }
}

async fn check_target(
    client: &reqwest::Client,
    target: &Target,
    pinned: Option<&github::Entry>,
) -> Result<Option<github::Version>> {
    let latest = if target.follows_catalog {
        pinned.map(github::Version::from)
    } else {
        github::latest_version(client, &target.repo).await?
    };
    let latest = latest.filter(|version| target.newer(version));
    if latest.is_some() {
        target.verify_origin(client, pinned).await?;
    }
    Ok(latest)
}

fn version_changed() -> AppError {
    invalid("可用版本已变化，请重新检查。")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_installs_follow_the_matching_catalog_only() {
        let catalog = github::bundled_catalog();
        let entry = &catalog[0];
        let source = Origin::GitHub { source: github::Source {
            repo: entry.repo.clone(), tag: entry.tag.clone(), digest: entry.digest.clone(),
            asset_id: 1, curated: false, catalog_history: false,
        }};
        let direct = Target::new(entry.id.clone(), &entry.version, source.clone(), &[]).unwrap();
        assert!(!direct.follows_catalog);
        let listed = Target::new(entry.id.clone(), &entry.version, source.clone(), &catalog).unwrap();
        assert!(listed.follows_catalog);
        let other = Target::new("other.id".into(), &entry.version, source, &catalog).unwrap();
        assert!(!other.follows_catalog);
    }
}
