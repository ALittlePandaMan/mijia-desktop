import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {
  applyModifiedDates,
  buildPagesManifest,
  diffPagesManifest,
  INDEXNOW_KEY,
  INDEXNOW_KEY_FILE,
  INDEXNOW_MANIFEST_FILE,
  normalizeHtmlForDigest,
  sha256Hex,
  SITE_ORIGIN,
  submitIndexNow,
  waitForLiveDeployment,
} from './indexnow.mjs';
import {writeRedirects} from './pages-redirects.mjs';

test('normalizeHtmlForDigest ignores daily GitHub star/download counters and bundler hashes', () => {
  const buildA = `<!doctype html><html lang="zh-CN"><head>
    <link rel="stylesheet" href="/_next/static/chunks/3v866ohl18wh9.css"/>
    <title>米家桌面版 Mijia Desktop</title>
    <script type="application/ld+json">{"@type":"SoftwareApplication","softwareVersion":"0.1.5"}</script>
  </head><body>
    <h1>米家Desktop</h1>
    <ul class="github-stats" aria-label="GitHub 项目数据">
      <li><a href="https://github.com/ALittlePandaMan/mijia-desktop/stargazers" aria-label="GitHub 星标数 421"><strong>421</strong><span>星标</span></a></li>
      <li><a href="https://github.com/ALittlePandaMan/mijia-desktop/releases" aria-label="GitHub 正式版安装包和便携版累计下载 6,001 次"><strong>6k</strong><span>GitHub 下载</span></a></li>
    </ul>
    <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/download/v0.1.5/mijia-desktop-v0.1.5-windows-x64-setup.exe">下载 Windows 版</a>
    <script src="/_next/static/chunks/0j1we3cwg31qe.js"></script>
    <script>self.__next_f.push([1,"build-id-day-1-stars-421"])</script>
  </body></html>`;

  const buildB = `<!doctype html><html lang="zh-CN"><head>
    <link rel="stylesheet" href="/_next/static/chunks/9z999xyz00abc.css"/>
    <title>米家桌面版 Mijia Desktop</title>
    <script type="application/ld+json">{"@type":"SoftwareApplication","softwareVersion":"0.1.5"}</script>
  </head><body>
    <h1>米家Desktop</h1>
    <ul class="github-stats" aria-label="GitHub 项目数据">
      <li><a href="https://github.com/ALittlePandaMan/mijia-desktop/stargazers" aria-label="GitHub 星标数 1,280"><strong>1.3k</strong><span>星标</span></a></li>
      <li><a href="https://github.com/ALittlePandaMan/mijia-desktop/releases" aria-label="GitHub 正式版安装包和便携版累计下载 18,450 次"><strong>18.5k</strong><span>GitHub 下载</span></a></li>
    </ul>
    <a href="https://github.com/ALittlePandaMan/mijia-desktop/releases/download/v0.1.5/mijia-desktop-v0.1.5-windows-x64-setup.exe">下载 Windows 版</a>
    <script src="/_next/static/chunks/8k2ab9def12gh.js"></script>
    <script>self.__next_f.push([1,"build-id-day-2-stars-1280"])</script>
  </body></html>`;

  assert.equal(sha256Hex(normalizeHtmlForDigest(buildA)), sha256Hex(normalizeHtmlForDigest(buildB)));

  const newReleaseBuild = buildB.replaceAll('v0.1.5', 'v0.1.6').replace('"0.1.5"', '"0.1.6"');
  assert.notEqual(
    sha256Hex(normalizeHtmlForDigest(buildA)),
    sha256Hex(normalizeHtmlForDigest(newReleaseBuild)),
  );
});

test('diffPagesManifest reports only added, substantively updated, and deleted pages', () => {
  const prev = {
    'https://mijia.panda626.site/': 'hash-home-v1',
    'https://mijia.panda626.site/demo/': 'hash-demo-v1',
    'https://mijia.panda626.site/old/': 'hash-old-v1',
  };
  const next = {
    'https://mijia.panda626.site/': 'hash-home-v2',
    'https://mijia.panda626.site/en/': 'hash-en-v1',
    'https://mijia.panda626.site/demo/': 'hash-demo-v1',
  };
  const diff = diffPagesManifest(prev, next);
  assert.deepEqual(diff.added, ['https://mijia.panda626.site/en/']);
  assert.deepEqual(diff.updated, ['https://mijia.panda626.site/']);
  assert.deepEqual(diff.deleted, ['https://mijia.panda626.site/old/']);
  assert.deepEqual(diff.urlList, [
    'https://mijia.panda626.site/en/',
    'https://mijia.panda626.site/',
    'https://mijia.panda626.site/old/',
  ]);
});

test('buildPagesManifest validates key file, sitemap URLs, and rejects noindex pages', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mijia-indexnow-'));
  try {
    fs.writeFileSync(path.join(dir, INDEXNOW_KEY_FILE), INDEXNOW_KEY + '\n');
    fs.writeFileSync(
      path.join(dir, 'sitemap.xml'),
      `<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><url><loc>${SITE_ORIGIN}/</loc></url><url><loc>${SITE_ORIGIN}/en/</loc></url></urlset>`,
    );
    fs.writeFileSync(path.join(dir, 'index.html'), '<!doctype html><html><head><title>Home</title></head><body>Hi</body></html>');
    fs.mkdirSync(path.join(dir, 'en'));
    fs.writeFileSync(path.join(dir, 'en', 'index.html'), '<!doctype html><html lang="en"><head><title>EN</title></head><body>Hello</body></html>');

    const manifest = buildPagesManifest(dir);
    assert.equal(Object.keys(manifest.pages).length, 2);
    const first = applyModifiedDates(dir,manifest,{pages:{}},'2026-12-23');
    const home = SITE_ORIGIN+'/';
    const second = applyModifiedDates(dir,manifest,{...first,pages:{...first.pages,[home]:'prior'}},'2026-12-24');
    assert.deepEqual(second.lastmod,{[home]:'2026-12-24',[home+'en/']:'2026-12-23'});
    assert.equal(fs.readFileSync(path.join(dir,'sitemap.xml'),'utf8').match(/<lastmod>/g).length,2);

    fs.writeFileSync(
      path.join(dir, 'en', 'index.html'),
      '<!doctype html><html><head><meta name="robots" content="noindex, follow"></head><body>Hidden</body></html>',
    );
    assert.throws(() => buildPagesManifest(dir), /noindex/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('submitIndexNow deduplicates URLs, retries transient failures, and handles permanent errors', async () => {
  const skipped = await submitIndexNow({ urlList: [] }, async () => {
    throw new Error('Must not call network for empty list');
  });
  assert.equal(skipped.skipped, true);

  const calls = [];
  const retried = await submitIndexNow(
    {
      urlList: [
        'https://mijia.panda626.site/',
        'https://mijia.panda626.site/en/',
        'https://mijia.panda626.site/',
      ],
    },
    async (_url, init) => {
      calls.push(JSON.parse(init.body));
      if (calls.length === 1) return { status: 503, headers: new Map(), text: async () => 'Service Unavailable' };
      return { status: 202, headers: new Map(), text: async () => '' };
    },
    { waitImpl: async () => {} },
  );
  assert.equal(retried.ok, true);
  assert.equal(retried.attempts, 2);
  assert.equal(retried.status, 202);
  assert.deepEqual(calls[0].urlList, [
    'https://mijia.panda626.site/',
    'https://mijia.panda626.site/en/',
  ]);

  let clientErrorCalls = 0;
  const rejected = await submitIndexNow(
    { urlList: ['https://mijia.panda626.site/'] },
    async () => {
      clientErrorCalls++;
      return { status: 422, headers: new Map(), text: async () => 'Invalid URL' };
    },
    { waitImpl: async () => {} },
  );
  assert.equal(rejected.ok, false);
  assert.equal(clientErrorCalls, 1, '422 must not be retried');
});

test('waitForLiveDeployment waits until live manifest hash and key file match', async () => {
  const expectedManifest = '{"version":1}\n';
  const expectedSha = sha256Hex(expectedManifest);
  let round = 0;
  const result = await waitForLiveDeployment(
    { expectedManifestSha256: expectedSha },
    async url => {
      if (url.includes(INDEXNOW_MANIFEST_FILE)) {
        round++;
        return {
          ok: true,
          text: async () => (round < 2 ? '{"version":0}\n' : expectedManifest),
        };
      }
      return { ok: true, text: async () => INDEXNOW_KEY + '\n' };
    },
    { maxAttempts: 4, intervalMs: 1, waitImpl: async () => {} },
  );
  assert.deepEqual(result, { verified: true, attempts: 2 });
});

test('Pages holds three fixed redirects and the unmodified VPS feed', t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mijia-pages-'));
  t.after(()=>fs.rmSync(dir,{recursive:true,force:true}));
  const feed = path.join(dir,'vps-sync');
  fs.mkdirSync(feed);
  const data = Buffer.from('example payload');
  const sha256 = sha256Hex(data);
  const file = 'site-'+sha256+'.tar.gz';
  fs.writeFileSync(path.join(feed,file),data);
  fs.writeFileSync(path.join(feed,'manifest.json'),JSON.stringify({file,sha256,bytes:data.length}));
  writeRedirects(dir);
  for (const name of ['', 'en/', 'demo/']) {
    const html = fs.readFileSync(path.join(dir,name,'index.html'),'utf8');
    assert.ok(html.includes('content="0;url='+SITE_ORIGIN+'/'+name+'"'));
    assert.ok(html.includes('rel="canonical" href="'+SITE_ORIGIN+'/'+name+'"'));
    assert.ok(html.includes('location.replace(next.href)'));
  }
  assert.deepEqual(fs.readFileSync(path.join(feed,file)),data);
});
