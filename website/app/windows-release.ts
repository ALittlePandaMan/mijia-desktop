export const project = 'ALittlePandaMan/mijia-desktop';
export const repository = `https://github.com/${project}`;
export const releasesPage = `${repository}/releases`;
export const latestReleasePage = `${releasesPage}/latest`;
export const repositoryEndpoint = `https://api.github.com/repos/${project}`;
export const latestReleaseEndpoint = `${repositoryEndpoint}/releases/latest`;
const releasePageSize = 100;
export const releasesEndpoint = `${repositoryEndpoint}/releases?per_page=${releasePageSize}`;

export type WindowsRelease = {
  tag: string;
  installer: string | null;
  portable: string | null;
};

function releaseFields(release: unknown) {
  if (!release || typeof release !== 'object') return null;
  const { tag_name, draft, prerelease, assets } = release as Record<string, unknown>;
  if (typeof draft !== 'boolean' || typeof prerelease !== 'boolean'
      || typeof tag_name !== 'string' || !Array.isArray(assets)) return null;
  return { tag: tag_name, official: !draft && !prerelease && /^v\d+\.\d+\.\d+$/.test(tag_name), assets: assets as unknown[] };
}

function packageAssets(tag: string, assets: readonly unknown[], suffix: 'setup.exe' | 'portable.zip') {
  const name = `mijia-desktop-${tag}-windows-x64-${suffix}`;
  const url = `${releasesPage}/download/${tag}/${name}`;
  return assets.filter((asset): asset is Record<string, unknown> & { browser_download_url: string } => {
    if (!asset || typeof asset !== 'object') return false;
    const fields = asset as Record<string, unknown>;
    return fields.name === name && fields.state === 'uploaded' && fields.browser_download_url === url;
  });
}

function isCount(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

export function repositoryStars(value: unknown): number | null {
  if (!value || typeof value !== 'object') return null;
  const { full_name, stargazers_count } = value as Record<string, unknown>;
  return full_name === project && isCount(stargazers_count) ? stargazers_count : null;
}

export function windowsRelease(value: unknown): WindowsRelease | null {
  const release = releaseFields(value);
  if (!release?.official) return null;
  const { tag, assets } = release;
  return {
    tag,
    installer: packageAssets(tag, assets, 'setup.exe')[0]?.browser_download_url ?? null,
    portable: packageAssets(tag, assets, 'portable.zip')[0]?.browser_download_url ?? null,
  };
}

export function countWindowsDownloads(releases: readonly unknown[]): number | null {
  const counted = new Set<number>();
  let downloads = 0;
  for (const value of releases) {
    const release = releaseFields(value);
    if (!release) return null;
    if (!release.official) continue;
    const { tag, assets } = release;
    for (const suffix of ['setup.exe', 'portable.zip'] as const) {
      for (const asset of packageAssets(tag, assets, suffix)) {
        const { id, download_count } = asset;
        if (!isCount(id) || id === 0 || !isCount(download_count)) return null;
        if (counted.has(id)) continue;
        counted.add(id);
        downloads += download_count;
        if (!Number.isSafeInteger(downloads)) return null;
      }
    }
  }
  return downloads;
}

export async function fetchPublicReleases(request: (endpoint: string) => Promise<unknown>): Promise<unknown[]> {
  const releases: unknown[] = [];
  for (let page = 1; ; page++) {
    const batch = await request(`${releasesEndpoint}&page=${page}`);
    if (!Array.isArray(batch) || batch.length > releasePageSize) throw new Error('Invalid release response');
    releases.push(...batch);
    if (batch.length < releasePageSize) return releases;
  }
}
