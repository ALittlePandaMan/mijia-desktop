import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const SITE_ORIGIN = 'https://mijia.panda626.site';
export const SITE_HOST = 'mijia.panda626.site';
export const INDEXNOW_KEY = 'c8f43e91a7b24d609e51c3a87f204b6d';
export const INDEXNOW_KEY_FILE = `${INDEXNOW_KEY}.txt`;
export const INDEXNOW_KEY_LOCATION = `${SITE_ORIGIN}/${INDEXNOW_KEY_FILE}`;
export const INDEXNOW_MANIFEST_FILE = 'indexnow-pages.json';
export const INDEXNOW_ENDPOINT = 'https://api.indexnow.org/indexnow';

export function sha256Hex(input) {
  return createHash('sha256').update(input).digest('hex');
}

/**
 * Normalize static HTML so substantive SEO/page updates (titles, descriptions,
 * canonicals, structured data, headings, copy, release tags, download URLs)
 * change the digest, while daily CI rebuilds and GitHub star/download counters
 * produce an identical digest.
 */
export function normalizeHtmlForDigest(html) {
  assert.equal(typeof html, 'string');
  return html
    .replace(/\r\n/g, '\n')
    // Remove Next.js internal RSC flight hydration scripts while keeping JSON-LD.
    .replace(/<script\b(?![^>]*type="application\/ld\+json")[^>]*>self\.__next_f[\s\S]*?<\/script>/g, '')
    .replace(/<script\b[^>]*\bsrc="[^"]*\/_next\/static\/[^"]+"[^>]*><\/script>/g, '')
    // Normalize Next.js and Vite hashed asset filenames.
    .replace(/\/_next\/static\/chunks\/[A-Za-z0-9._-]+\.(js|css)/g, '/_next/static/chunks/[chunk].$1')
    .replace(/\/_next\/static\/[A-Za-z0-9_-]+\/_(build|ssg)Manifest\.js/g, '/_next/static/[build]/_$1Manifest.js')
    .replace(/(\.\/assets\/[A-Za-z0-9_-]+)-[A-Za-z0-9_-]+\.(js|css)/g, '$1-[hash].$2')
    // Normalize volatile GitHub star and cumulative download counts in GithubStats.
    .replace(/(aria-label="GitHub 星标数 )[0-9,]+(")/g, '$1[count]$2')
    .replace(/(aria-label="GitHub stars )[0-9,]+(")/g, '$1[count]$2')
    .replace(/(aria-label="GitHub 正式版安装包和便携版累计下载 )[0-9,]+( 次")/g, '$1[count]$2')
    .replace(/(aria-label="GitHub (?:Windows )?release downloads )[0-9,]+(")/g, '$1[count]$2')
    .replace(/(<ul class="github-stats"[\s\S]*?<\/ul>)/g, block =>
      block.replace(/<strong>[0-9.,kKmM]+<\/strong>/g, '<strong>[count]</strong>'),
    )
    .replace(/[ \t]+/g, ' ')
    .trim();
}

export function extractSitemapUrls(sitemapXml, siteOrigin = SITE_ORIGIN) {
  const urls = [...sitemapXml.matchAll(/<loc>([^<\s]+)<\/loc>/g)].map(match => match[1].trim());
  assert.ok(urls.length > 0, 'Expected at least one <loc> in sitemap.xml');
  const unique = [...new Set(urls)];
  for (const url of unique) {
    const parsed = new URL(url);
    assert.equal(parsed.origin, siteOrigin, `Sitemap URL outside ${siteOrigin}: ${url}`);
  }
  return unique;
}

export function urlToExportPath(outDir, pageUrl, siteOrigin = SITE_ORIGIN) {
  const parsed = new URL(pageUrl);
  assert.equal(parsed.origin, siteOrigin);
  const cleanPath = parsed.pathname.replace(/^\/+/, '');
  if (!cleanPath || cleanPath.endsWith('/')) {
    return path.join(outDir, cleanPath, 'index.html');
  }
  return path.join(outDir, cleanPath);
}

export function buildPagesManifest(outDir, siteOrigin = SITE_ORIGIN) {
  const resolvedOut = path.resolve(outDir);
  const keyFile = path.join(resolvedOut, INDEXNOW_KEY_FILE);
  assert.ok(fs.existsSync(keyFile), `Missing IndexNow verification file: ${keyFile}`);
  assert.equal(fs.readFileSync(keyFile, 'utf8').trim(), INDEXNOW_KEY, 'IndexNow key file contents mismatch');

  const sitemapPath = path.join(resolvedOut, 'sitemap.xml');
  const urls = extractSitemapUrls(fs.readFileSync(sitemapPath, 'utf8'), siteOrigin);
  const pages = {};
  for (const url of urls) {
    const htmlPath = urlToExportPath(resolvedOut, url, siteOrigin);
    assert.ok(fs.existsSync(htmlPath), `Sitemap URL missing from static export: ${url} (${htmlPath})`);
    const html = fs.readFileSync(htmlPath, 'utf8');
    assert.ok(!/<meta\b[^>]*name="robots"[^>]*content="[^"]*noindex/i.test(html), `Indexable URL contains noindex: ${url}`);
    pages[url] = sha256Hex(normalizeHtmlForDigest(html));
  }
  return {
    version: 1,
    host: new URL(siteOrigin).host,
    key: INDEXNOW_KEY,
    pages,
  };
}

export function diffPagesManifest(previousPages, nextPages, siteOrigin = SITE_ORIGIN) {
  const prev = previousPages && typeof previousPages === 'object' ? previousPages : {};
  const next = nextPages && typeof nextPages === 'object' ? nextPages : {};
  const validUrl = value => {
    try {
      return new URL(value).origin === siteOrigin;
    } catch {
      return false;
    }
  };

  const added = [];
  const updated = [];
  const deleted = [];

  for (const [url, digest] of Object.entries(next)) {
    if (!validUrl(url) || typeof digest !== 'string') continue;
    if (!(url in prev)) added.push(url);
    else if (prev[url] !== digest) updated.push(url);
  }
  for (const url of Object.keys(prev)) {
    if (!validUrl(url)) continue;
    if (!(url in next)) deleted.push(url);
  }

  const urlList = [...new Set([...added, ...updated, ...deleted])];
  return { added, updated, deleted, urlList };
}

export async function fetchLivePagesSnapshot(fetchImpl = fetch, siteOrigin = SITE_ORIGIN) {
  const headers = {
    'User-Agent': 'mijia-desktop-indexnow',
    'Cache-Control': 'no-cache',
  };
  try {
    const manifestResp = await fetchImpl(`${siteOrigin}/${INDEXNOW_MANIFEST_FILE}`, {
      headers,
      signal: AbortSignal.timeout(15_000),
    });
    if (manifestResp.ok) {
      const data = await manifestResp.json();
      if (data && typeof data === 'object' && data.pages && typeof data.pages === 'object') {
        return { source: 'manifest', pages: data.pages, lastmod:data.lastmod };
      }
    }
  } catch {
    // Fall back to live sitemap inspection below.
  }

  try {
    const sitemapResp = await fetchImpl(`${siteOrigin}/sitemap.xml`, {
      headers,
      signal: AbortSignal.timeout(15_000),
    });
    if (!sitemapResp.ok) return { source: 'unavailable', pages: {} };
    const urls = extractSitemapUrls(await sitemapResp.text(), siteOrigin);
    const pages = {};
    for (const url of urls) {
      const pageResp = await fetchImpl(url, { headers, signal: AbortSignal.timeout(15_000) });
      if (pageResp.ok) {
        pages[url] = sha256Hex(normalizeHtmlForDigest(await pageResp.text()));
      }
    }
    return { source: 'live-sitemap', pages };
  } catch {
    return { source: 'unavailable', pages: {} };
  }
}

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

export async function waitForLiveDeployment(
  { siteOrigin = SITE_ORIGIN, key = INDEXNOW_KEY, expectedManifestSha256 },
  fetchImpl = fetch,
  { maxAttempts = 24, intervalMs = 20_000, waitImpl = sleep } = {},
) {
  const headers = {
    'User-Agent': 'mijia-desktop-indexnow',
    'Cache-Control': 'no-cache',
    Pragma: 'no-cache',
  };
  for (let attempt = 1; attempt <= maxAttempts; attempt++) {
    try {
      const [manifestResp, keyResp] = await Promise.all([
        fetchImpl(`${siteOrigin}/${INDEXNOW_MANIFEST_FILE}?t=${Date.now()}`, {
          headers,
          signal: AbortSignal.timeout(15_000),
        }),
        fetchImpl(`${siteOrigin}/${key}.txt?t=${Date.now()}`, {
          headers,
          signal: AbortSignal.timeout(15_000),
        }),
      ]);
      if (manifestResp.ok && keyResp.ok) {
        const manifestBytes = await manifestResp.text();
        const keyText = (await keyResp.text()).trim();
        const liveSha = sha256Hex(manifestBytes);
        if (liveSha === expectedManifestSha256 && keyText === key) {
          return { verified: true, attempts: attempt };
        }
      }
    } catch {
      // Retry until budget is exhausted.
    }
    if (attempt < maxAttempts) await waitImpl(intervalMs);
  }
  return { verified: false, attempts: maxAttempts };
}

export async function submitIndexNow(
  { host = SITE_HOST, key = INDEXNOW_KEY, keyLocation = INDEXNOW_KEY_LOCATION, urlList },
  fetchImpl = fetch,
  { endpoint = INDEXNOW_ENDPOINT, maxAttempts = 3, baseDelayMs = 2_000, waitImpl = sleep } = {},
) {
  const deduplicated = [...new Set((urlList ?? []).filter(Boolean))];
  if (deduplicated.length === 0) {
    return { skipped: true, reason: 'no-substantive-changes', attempts: 0, status: null, urlList: [] };
  }

  const payload = JSON.stringify({
    host,
    key,
    keyLocation,
    urlList: deduplicated,
  });

  let lastStatus = null;
  let lastError = null;

  for (let attempt = 1; attempt <= maxAttempts; attempt++) {
    try {
      const response = await fetchImpl(endpoint, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json; charset=utf-8',
          'User-Agent': 'mijia-desktop-indexnow',
        },
        body: payload,
        signal: AbortSignal.timeout(15_000),
      });
      lastStatus = response.status;
      if (response.status === 200 || response.status === 202) {
        return {
          skipped: false,
          ok: true,
          attempts: attempt,
          status: response.status,
          urlList: deduplicated,
        };
      }
      // Permanent client validation errors must not be retried.
      if (response.status >= 400 && response.status < 500 && response.status !== 429) {
        const detail = (await response.text().catch(() => '')).slice(0, 200);
        return {
          skipped: false,
          ok: false,
          attempts: attempt,
          status: response.status,
          error: detail || `HTTP ${response.status}`,
          urlList: deduplicated,
        };
      }
      const retryAfterHeader = Number(response.headers?.get?.('retry-after'));
      const retryMs =
        Number.isFinite(retryAfterHeader) && retryAfterHeader > 0
          ? Math.min(30_000, retryAfterHeader * 1_000)
          : baseDelayMs * 2 ** (attempt - 1);
      if (attempt < maxAttempts) await waitImpl(retryMs);
    } catch (error) {
      lastError = error instanceof Error ? error.message : String(error);
      if (attempt < maxAttempts) await waitImpl(baseDelayMs * 2 ** (attempt - 1));
    }
  }

  return {
    skipped: false,
    ok: false,
    attempts: maxAttempts,
    status: lastStatus,
    error: lastError ?? (lastStatus ? `HTTP ${lastStatus}` : 'Unknown IndexNow failure'),
    urlList: deduplicated,
  };
}

// Keep lastmod tied to page content. A daily rebuild or a changed star count
// alone should not cause the same URLs to be resubmitted.
export function applyModifiedDates(outDir, manifest, live, today = new Date().toISOString().slice(0,10)) {
  const sitemap = path.join(outDir, 'sitemap.xml');
  const lastmod = {};
  const xml = fs.readFileSync(sitemap, 'utf8').replace(/<loc>([^<]+)<\/loc>(?:\s*<lastmod>[^<]*<\/lastmod>)?/g, (_,url) => {
    const old = live.lastmod?.[url];
    const valid = /^\d{4}-\d\d-\d\d$/.test(old) && old <= today;
    const changed = live.source !== 'unavailable' && live.pages[url] !== manifest.pages[url];
    const date = changed ? today : valid ? old : null;
    if (!date) return `<loc>${url}</loc>`;
    lastmod[url] = date;
    return `<loc>${url}</loc>\n<lastmod>${date}</lastmod>`;
  });
  fs.writeFileSync(sitemap,xml);
  return {...manifest, lastmod};
}

async function runCli() {
  const [command, arg1, arg2] = process.argv.slice(2);
  if (command === 'write-manifest') {
    assert.ok(arg1, 'Expected export directory argument');
    const outDir = path.resolve(arg1);
    const manifest = buildPagesManifest(outDir);
    const content = JSON.stringify(manifest, null, 2) + '\n';
    fs.writeFileSync(path.join(outDir, INDEXNOW_MANIFEST_FILE), content);
    console.log(
      JSON.stringify({
        action: 'write-manifest',
        pages: Object.keys(manifest.pages).length,
        sha256: sha256Hex(content),
      }),
    );
    return;
  }

  if (command === 'plan') {
    assert.ok(arg1 && arg2, 'Expected <outDir> and <planOutputFile>');
    const outDir = path.resolve(arg1);
    const manifestPath = path.join(outDir, INDEXNOW_MANIFEST_FILE);
    const live = await fetchLivePagesSnapshot();
    const nextManifest = applyModifiedDates(outDir,buildPagesManifest(outDir),live);
    const manifestBytes = JSON.stringify(nextManifest,null,2)+'\n';
    fs.writeFileSync(manifestPath,manifestBytes);
    const diff = diffPagesManifest(live.pages, nextManifest.pages);
    const plan = {
      host: SITE_HOST,
      key: INDEXNOW_KEY,
      keyLocation: INDEXNOW_KEY_LOCATION,
      previousSource: live.source,
      expectedManifestSha256: sha256Hex(manifestBytes),
      ...diff,
    };
    fs.mkdirSync(path.dirname(path.resolve(arg2)), { recursive: true });
    fs.writeFileSync(path.resolve(arg2), JSON.stringify(plan, null, 2) + '\n');
    console.log(
      JSON.stringify({
        action: 'plan',
        previousSource: plan.previousSource,
        added: plan.added.length,
        updated: plan.updated.length,
        deleted: plan.deleted.length,
        urlList: plan.urlList,
      }),
    );
    return;
  }

  if (command === 'notify') {
    assert.ok(arg1, 'Expected <planFile>');
    const plan = JSON.parse(fs.readFileSync(path.resolve(arg1), 'utf8'));
    if (!Array.isArray(plan.urlList) || plan.urlList.length === 0) {
      console.log(JSON.stringify({ action: 'notify', skipped: true, reason: 'no-substantive-changes' }));
      return;
    }
    const syncResult = await waitForLiveDeployment({
      siteOrigin: SITE_ORIGIN,
      key: plan.key,
      expectedManifestSha256: plan.expectedManifestSha256,
    });
    if (!syncResult.verified) {
      console.warn(
        JSON.stringify({
          action: 'notify',
          skipped: true,
          reason: 'live-deployment-not-yet-synced',
          pollAttempts: syncResult.attempts,
          pendingUrls: plan.urlList,
        }),
      );
      return;
    }
    const result = await submitIndexNow(plan);
    console.log(
      JSON.stringify({
        action: 'notify',
        liveSyncAttempts: syncResult.attempts,
        ...result,
      }),
    );
    return;
  }

  throw new Error(`Unknown indexnow command: ${command ?? '(none)'}`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await runCli();
}
