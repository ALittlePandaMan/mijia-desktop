export const project = 'ALittlePandaMan/mijia-desktop';
export const repository = `https://github.com/${project}`;
export const releasesPage = `${repository}/releases`;
export const latestReleasePage = `${releasesPage}/latest`;
export const repositoryEndpoint = `https://api.github.com/repos/${project}`;
export const latestReleaseEndpoint = `${repositoryEndpoint}/releases/latest`;
const releasePageSize = 100;
export const releasesEndpoint = `${repositoryEndpoint}/releases?per_page=${releasePageSize}`;

export type Download = { platform: string; label: string; url: string; size?: number; sha256?: string };
export type DesktopRelease = {
  downloads: Download[];
  tag: string;
  publishedAt?: string;
  installer: string | null;
  portable: string | null;
};

function releaseFields(release: unknown) {
  if (!release || typeof release !== 'object') return null;
  const { tag_name, draft, prerelease, assets, published_at } = release as Record<string, unknown>;
  if (typeof draft !== 'boolean' || typeof prerelease !== 'boolean'
      || typeof tag_name !== 'string' || !Array.isArray(assets)) return null;
  return { tag: tag_name, publishedAt: typeof published_at === "string" && Number.isFinite(Date.parse(published_at)) ? published_at : undefined, official: !draft && !prerelease && /^v\d+\.\d+\.\d+$/.test(tag_name), assets: assets as unknown[] };
}

const formats: Record<string,readonly string[]> = {
  'windows-x64':['-setup.exe','-portable.zip'], 'windows-arm64':['-setup.exe','-portable.zip'],
  'macos-arm64':['.dmg','.app.tar.gz'], 'macos-x64':['.dmg','.app.tar.gz'],
  'linux-x64':['.deb','.rpm'], 'linux-arm64':['.deb','.rpm'],
};

function packageAssets(tag: string, assets: readonly unknown[]) {
  const legacy = /^v0\.(?:0\.\d+|1\.[0-8])$/.test(tag);
  const packages: (Download & {asset: Record<string,unknown>})[] = [];
  for (const [platform,suffixes] of Object.entries(formats)) {
    if (legacy && platform !== 'windows-x64') continue;
    for (const suffix of suffixes) {
      const name = `mijia-desktop-${tag}-${platform}${suffix}`;
      const url = `${releasesPage}/download/${tag}/${name}`;
      const asset = assets.find((item):item is Record<string,unknown> => {
        if (!item || typeof item !== 'object') return false;
        const data=item as Record<string,unknown>;
        return data.name===name && data.state==='uploaded' && data.browser_download_url===url;
      });
      if(asset) packages.push({platform,label:suffix.slice(1),url,asset});
    }
  }
  return packages;
}

function isCount(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

export function repositoryStars(value: unknown): number | null {
  if (!value || typeof value !== 'object') return null;
  const { full_name, stargazers_count } = value as Record<string, unknown>;
  return full_name === project && isCount(stargazers_count) ? stargazers_count : null;
}

export function desktopRelease(value: unknown): DesktopRelease | null {
  const release = releaseFields(value);
  if (!release?.official) return null;
  const { tag, assets } = release;
  const downloads = packageAssets(tag, assets).map(({platform, label, url, asset}) => ({
    platform, label, url,
    ...(isCount(asset.size) && asset.size > 0 && {size:asset.size}),
    ...(typeof asset.digest === 'string' && /^sha256:[0-9a-f]{64}$/.test(asset.digest) && {sha256:asset.digest.slice(7)}),
  }));
  const windows=(label:string)=>downloads.find(item=>item.platform==='windows-x64'&&item.label===label)?.url??null;
  return { tag, ...(release.publishedAt && {publishedAt:release.publishedAt}), installer:windows('setup.exe'), portable:windows('portable.zip'), downloads };
}

export function countDownloads(releases: readonly unknown[]): number | null {
  const counted = new Set<number>();
  let downloads = 0;
  for (const value of releases) {
    const release = releaseFields(value);
    if (!release) return null;
    if (!release.official) continue;
    const { tag, assets } = release;
    for (const {asset} of packageAssets(tag,assets)) {
      const { id, download_count } = asset;
      if (!isCount(id) || id === 0 || !isCount(download_count)) return null;
      if (counted.has(id)) continue;
      counted.add(id);
      downloads += download_count;
      if (!Number.isSafeInteger(downloads)) return null;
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
