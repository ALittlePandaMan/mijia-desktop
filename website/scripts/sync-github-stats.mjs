// Read public GitHub data. --use-gh uses the existing CLI authentication.
import { execFile } from 'node:child_process';
import { writeFile } from 'node:fs/promises';
import { promisify } from 'node:util';
import {
  countDownloads, fetchPublicReleases, latestReleaseEndpoint, project,
  releasesEndpoint, repositoryEndpoint, repositoryStars, desktopRelease,
} from '../app/windows-release.ts';

const run = promisify(execFile);
const useGh = process.argv.includes('--use-gh');
const headers = {
  Accept: 'application/vnd.github+json',
  'User-Agent': 'mijia-desktop-website',
  'X-GitHub-Api-Version': '2026-03-10',
};
const signal = AbortSignal.timeout(20_000);
const cliOptions = { windowsHide: true, maxBuffer: 20 * 1024 * 1024, timeout: 20_000 };

async function api(endpoint, paginate = false) {
  if (useGh) {
    try {
      const { pathname, search } = new URL(endpoint);
      const args = ['api', pathname.slice(1) + search];
      if (paginate) args.push('--paginate', '--slurp');
      const { stdout } = await run('gh', args, cliOptions);
      return JSON.parse(stdout);
    } catch (error) {
      if (endpoint === latestReleaseEndpoint && /\(HTTP 404\)/.test(error.stderr ?? '')) return null;
      throw error;
    }
  }

  const response = await fetch(endpoint, { headers, signal });
  if (endpoint === latestReleaseEndpoint && response.status === 404) return null;
  if (!response.ok) throw new Error('GitHub metadata request failed: ' + response.status);
  return response.json();
}

async function publicReleases() {
  if (useGh) {
    const pages = await api(releasesEndpoint, true);
    if (!Array.isArray(pages) || !pages.every(Array.isArray)) throw new Error('Invalid release response');
    return pages.flat();
  }

  return fetchPublicReleases(api);
}

const [repo, releases, latest] = await Promise.all([api(repositoryEndpoint), publicReleases(), api(latestReleaseEndpoint)]);
const stars = repositoryStars(repo), downloads = countDownloads(releases);
if (stars === null || downloads === null) throw new Error('Invalid GitHub statistics');

const stats = {
  repository: project,
  stars,
  downloads,
  published: releases.filter(r => desktopRelease(r)).map(r => r.tag_name),
  latestRelease: desktopRelease(latest),
  updatedAt: new Date().toISOString(),
};
await writeFile(new URL('../data/github-stats.json', import.meta.url), JSON.stringify(stats, null, 2) + '\n');
console.log(JSON.stringify(stats));
