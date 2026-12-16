import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createServer} from 'node:http';
import {access, mkdir, mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {connect, delay, pages, until} from '../../scripts/perf/cdp.mjs';
import rules from './device-icons.json' with {type: 'json'};
import glyphs from './device-glyphs.json' with {type: 'json'};

const base = new URL('./', import.meta.url);
const reports = [];
const extra = [];
const time = Date.UTC(2026, 11, 12) / 1000;
const sampleNumbers = ['A1B2C3D4E5F6', 'B2C3D4E5F6A7', 'C3D4E5F6A7B8', 'D4E5F6A7B8C9'];
const rows = [
  ['chuangmi.camera.046c04', '小米智能摄像机 云台版SE+', '切换清晰度后，直播画面偶发黑屏', 'function', 'processing', undefined],
  ['yeelink.light.dnlight2', 'Yeelight LED筒灯', '调节亮度后，首页卡片仍短暂显示旧值', 'function', 'resolved', undefined],
  ['zhimi.airp.mp4a', '米家空气净化器 4', '设备实际在线，但列表刷新后偶发显示离线', 'connection', 'confirmed', undefined],
  ['dmaker.fan.p5', '米家直流变频落地扇1X', '希望在电脑端直接设定左右摆风具体角度', 'missing', 'unsupported', undefined],
];

function row(index, [model, product, summary, category, status, deviceIcon]) {
  const created = time - index * 172800;
  return {
    number: sampleNumbers[index] ?? index.toString(16).toUpperCase().padStart(12, '0'),
    model, product, summary, category, status, deviceIcon,
    created, updated: created + 172800, replyUpdated: created + 172800,
    reply: index === 1 ? '已修复首页卡片亮度显示滞后的问题。更新后调节亮度，卡片会立即显示新的亮度值。' : '',
    history: [0, 1, 2, 3].map((step) => ({
      status: ['confirmed', 'processing', status, status][step],
      updated: created + Math.min(step, 2) * 86400,
      version: '8.99.99',
    })),
    version: '8.99.99',
  };
}

reports.push(...rows.map((fields, n) => row(n, fields)));
extra.push(...rules.icons.map((kind, n) => row(n + 4, [
  'demo.' + kind + '.fixture', kind, '设备图标示例', 'other', 'confirmed', kind,
])));
const privateSnapshots = Object.fromEntries(await Promise.all(['curtain', 'outlet', 'camera'].map(async name =>
  [name, JSON.parse(await readFile(new URL('fixtures/' + name + '.json', base), 'utf8'))]
)));
let shots = [];
let dataset = reports;
let publicListGate;
let count = 2;
let authorized = false;
let approved = [];
let lastReview;
const revisions = new Map();
const adminDetailGets = new Map();
let privateOnly = false;
let published = true;
let serverError;

const server = createServer(async (request, response) => {
  try {
    const url = new URL(request.url, 'http://127.0.0.1');
    const pathname = url.pathname;
    const json = (data, status = 200) => {
      response.writeHead(status, {'Content-Type': 'application/json', 'Cache-Control': 'no-store'});
      response.end(JSON.stringify(data));
    };
    if (pathname === '/api/feedback/v1/admin/session') {
      if (request.method === 'POST') authorized = true;
      return authorized ? json({csrf: 'fixture'}) : json({}, 401);
    }
    const match = pathname.match(/^\/api\/feedback\/v1\/(public|admin)\/reports(?:\/([A-F0-9]{12}))?$/);
    if (match) {
      const admin = match[1] === 'admin';
      if (admin && !authorized) return json({}, 401);
      if (match[2]) {
        const report = [...reports, ...extra].find(item => item.number === match[2]);
        if (!report || (!admin && !published)) return json({}, 404);
        if (request.method === 'PATCH') {
          assert.equal(request.headers['x-csrf-token'], 'fixture');
          let body = '';
          for await (const chunk of request) body += chunk;
          lastReview = JSON.parse(body);
          const revision = revisions.get(report.number) ?? 0;
          if (lastReview.revision !== revision) return json({}, 409);
          revisions.set(report.number, revision + 1);
          approved = lastReview.publicImageIndices;
          published = lastReview.published;
          return json({ok: true});
        }
        if (request.method === 'DELETE') {
          privateOnly = url.searchParams.get('private') === 'true';
          revisions.set(report.number, (revisions.get(report.number) ?? 0) + 1);
          return json({ok: true});
        }
        const images = report === reports[1] ? shots.slice(0, count) : [];
        if (!admin) return json({...report, images: privateOnly ? approved.map(slot => shots[slot]) : images});
        const snapshot = [privateSnapshots.curtain, privateSnapshots.outlet, privateSnapshots.camera,
          {...privateSnapshots.camera, model: 'dmaker.fan.p5', specType: null, camera: undefined, uiTemplate: null}][reports.indexOf(report)];
        response.once('finish', () => {
          adminDetailGets.set(report.number, (adminDetailGets.get(report.number) ?? 0) + 1);
        });
        return json({...report, revision: revisions.get(report.number) ?? 0,
          published: Number(published), duplicateOf: '',
          ...(privateOnly ? {} : {description: '私有测试原文', snapshot, images: shots, notes: ''}),
          publicImages: approved.map(slot => ({slot, image: shots[slot]})),
        });
      }
      if (!admin && publicListGate) await publicListGate;
      const q = url.searchParams.get('q')?.toLowerCase();
      const category = url.searchParams.get('category');
      const status = url.searchParams.get('status');
      const matches = dataset.filter(item => (!q || [item.product, item.model, item.summary, item.number]
        .some(text => text.toLowerCase().includes(q))) && (!category || item.category === category));
      const counts = {all: matches.length, processing: 0, confirmed: 0, resolved: 0, unsupported: 0};
      for (const item of matches) counts[item.status] += 1;
      const items = status ? matches.filter(item => item.status === status) : matches;
      const offset = (Number(url.searchParams.get('page') ?? 1) - 1) * 20;
      return json({items: items.slice(offset, offset + 20), total: items.length, counts});
    }
    if (pathname === '/app-icon.png') {
      response.setHeader('Content-Type', 'image/png');
      return response.end(await readFile(new URL('../public/app-icon.png', base)));
    }
    if (pathname === '/demo/fonts/MiSansVF.ttf') {
      response.setHeader('Content-Type', 'font/ttf');
      return response.end(await readFile(new URL('../../src/assets/fonts/MiSansVF.ttf', base)));
    }
    if (/^\/feedback\/(?:admin\/|assets\/[a-zA-Z0-9_-]+\.(css|js))?$/.test(pathname)) {
      const name = pathname.slice(10) + (pathname.endsWith('/') ? 'index.html' : '');
      response.setHeader('Content-Type', pathname.endsWith('/') ? 'text/html; charset=utf-8'
        : pathname.endsWith('.js') ? 'text/javascript' : 'text/css');
      response.setHeader('Content-Security-Policy', "default-src 'self'; img-src 'self' data:; object-src 'none'");
      return response.end(await readFile(new URL('dist/' + name, base)));
    }
    response.writeHead(404).end();
  } catch (err) {
    serverError = err;
    response.writeHead(500).end();
  }
});

const browsers = [
  process.env.FEEDBACK_CHROME,
  'C:/Program Files/Google/Chrome/Application/chrome.exe',
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
].filter(Boolean);
let browser;
for (const app of browsers) {
  try { await access(app); browser = app; break; } catch {}
}
assert.ok(browser, 'Set FEEDBACK_CHROME to the Chromium executable');
const output = process.env.FEEDBACK_SCREENSHOTS ? resolve(process.env.FEEDBACK_SCREENSHOTS) : undefined;
if (output) await mkdir(output, {recursive: true});
const profile = await mkdtemp(join(tmpdir(), 'feedback-v3-chromium-'));
const child = spawn(browser, ['--headless=new', '--remote-debugging-port=0', '--disable-background-networking',
  '--disable-component-update', '--no-first-run', '--no-default-browser-check',
  '--user-data-dir=' + profile, 'about:blank'], {windowsHide: true, stdio: 'ignore'});
let client;
try {
  const portFile = join(profile, 'DevToolsActivePort');
  for (let retry = 0; retry < 100 && !client; retry++) {
    try {
      const port = Number((await readFile(portFile, 'utf8')).split('\n')[0]);
      client = await connect((await pages(port))[0]);
    } catch {
      await delay(100);
    }
  }
  assert.ok(client, 'Chromium did not expose a test page');
  const {call, evaluate} = client;
  await call('Page.enable');
  await call('Network.enable');
  const motion = value => call('Emulation.setEmulatedMedia', {features: [
    {name: 'prefers-color-scheme', value: 'light'}, {name: 'prefers-reduced-motion', value},
  ]});
  await motion('no-preference');
  await call('Emulation.setTimezoneOverride', {timezoneId: 'Asia/Shanghai'});
  await call('Network.setBlockedURLs', {urls: ['https://*']});
  await new Promise(done => server.listen(0, '127.0.0.1', done));
  const origin = 'http://127.0.0.1:' + server.address().port;
  const open = (path = '') => call('Page.navigate', {url: origin + '/feedback/' + path});
  const wait = expr => until(client, 'Boolean(' + expr + ')', 70);
  const click = selector => evaluate('document.querySelector(' + JSON.stringify(selector) + ').click()');
  const type = (selector, value) => evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el,${JSON.stringify(value)});
    el.dispatchEvent(new Event('input',{bubbles:true}));
  })()`);
  const viewport = (width, height) => call('Emulation.setDeviceMetricsOverride', {
    width, height, deviceScaleFactor: 1, mobile: false,
  });
  const settle = () => evaluate('Promise.allSettled(document.getAnimations().map(a => a.finished)).then(() => true)');
  const screenshot = async name => {
    if (!output) return;
    await evaluate(`Promise.all([document.fonts.ready, ...[...document.images].map(img => img.decode())]).then(() => true)`);
    await settle();
    const {data} = await call('Page.captureScreenshot', {format: 'png'});
    await writeFile(join(output, name + '.png'), Buffer.from(data, 'base64'));
  };
  const checkStyles = async (selector, expected) => {
    const actual = await evaluate(`(() => {
      const style = getComputedStyle(document.querySelector(${JSON.stringify(selector)}));
      return Object.fromEntries(${JSON.stringify(Object.keys(expected))}.map(k => [k, style[k]]));
    })()`);
    assert.deepEqual(actual, expected, selector);
  };
  const checkGutter = async () => {
    const {width, edge} = await evaluate('({width: innerWidth, edge: document.body.getBoundingClientRect().right})');
    if (edge === width) return; // Overlay scrollbars do not reserve a gutter.
    const {data} = await call('Page.captureScreenshot', {format: 'png',
      clip: {x: edge - 2, y: 8, width: width - edge + 2, height: 1, scale: 1}});
    assert.ok(await evaluate(`(async () => {
      const image = new Image();
      image.src = 'data:image/png;base64,${data}';
      await image.decode();
      const context = document.createElement('canvas').getContext('2d');
      context.drawImage(image, 0, 0);
      const pixels = context.getImageData(0, 0, image.width, 1).data;
      return pixels.every((value, index) => Math.abs(value - pixels[index % 4]) <= 2);
    })()`), 'The header background must fade to the gutter color');
  };
  const checkCenter = async () => {
    const bounds = await evaluate(`['.nav-shell', '.feedback-main', '.feedback-board', '.report-detail', '.detail-lower']
      .flatMap(selector => {
        const node = document.querySelector(selector);
        if (!node) return [];
        const {left, right} = node.getBoundingClientRect();
        return [{selector, left, right: innerWidth - right}];
      })`);
    for (const {selector, left, right} of bounds) {
      assert.ok(Math.abs(left - right) <= 0.5, `${selector} margins differ: ${left} / ${right}`);
    }
    return bounds[0].left;
  };
  const checkDates = async () => {
    const dates = await evaluate('[...document.querySelectorAll(".public-feedback time")].map(t => [t.dateTime, t.textContent])');
    assert.ok(dates.length);
    for (const [stamp, label] of dates) {
      assert.match(label, /^\d{4}-\d{2}-\d{2}$/);
      assert.equal(label, stamp);
    }
  };

  shots = await evaluate(`Array.from({length:3}, (_,i) => {
    const c=document.createElement('canvas'),ctx=c.getContext('2d');
    c.width=640;c.height=400;
    ctx.fillStyle=['#eef3fc','#e2eafe','#e2f3ec'][i];ctx.fillRect(0,0,640,400);
    ctx.fillStyle='#ffffff';ctx.beginPath();ctx.roundRect(42,42,556,316,20);ctx.fill();
    ctx.fillStyle='#28364f';ctx.font='600 28px system-ui';ctx.fillText('Yeelight LED',75,103);
    ctx.fillStyle='#eff3fa';ctx.beginPath();ctx.roundRect(75,145,490,140,12);ctx.fill();
    ctx.fillStyle='#28364f';ctx.font='20px system-ui';ctx.fillText('Brightness',97,190);
    ctx.fillText(['30%','85%','100%'][i],460,190);
    ctx.fillStyle='#ffd273';ctx.beginPath();ctx.roundRect(97,221,130+i*112,25,12);ctx.fill();
    ctx.fillStyle='#94a4ba';ctx.font='16px system-ui';ctx.fillText('Offline test screenshot',75,329);
    return c.toDataURL('image/jpeg',0.88).split(',')[1];
  })`);

  await viewport(1280, 822);
  await open();
  await wait('document.querySelectorAll(".report-row").length===4');
  const checkNavigation = async en => {
    const home = en ? '/en/' : '/';
    const repo = 'https://github.com/ALittlePandaMan/mijia-desktop/blob/main/';
    const expected = [home, home + '#features', '/demo/', home + '#mcp',
      repo + (en ? 'README.en.md#download-and-get-started' : 'README.md#下载与使用'),
      repo + 'CHANGELOG.md', '/feedback/' + (en ? '?lang=en' : ''), home + '#download'];
    assert.equal(await evaluate('document.querySelector(".header-actions .language-link").getAttribute("href")'),
      en ? '/feedback/' : '/feedback/?lang=en');
    assert.equal(await evaluate('document.querySelector(".language-link").getAttribute("aria-label")'),
      en ? '简体中文' : 'English');
    for (const nav of ['.desktop-nav', '.mobile-menu-nav']) {
      assert.deepEqual(await evaluate(`[...document.querySelectorAll('${nav} a:not(.mobile-menu-github)')].map(a=>a.getAttribute('href'))`), expected);
      assert.equal(await evaluate(`document.querySelector('${nav} [aria-current="page"]').textContent`), en ? 'Feedback' : '问题反馈');
    }
  };
  const checkSelection = async () => {
    await settle();
    assert.ok(await evaluate(`(() => {
      const pill = document.querySelector('.status-indicator').getBoundingClientRect();
      const tab = document.querySelector('.status-tabs button[aria-pressed=true]').getBoundingClientRect();
      return ['left', 'right', 'top', 'bottom'].every(edge => Math.abs(pill[edge] - tab[edge]) < .5);
    })()`), 'Status indicator should fit the selected button');
  };
  const clickStatus = async selector => {
    assert.ok(await evaluate(`(async () => {
      const pill = document.querySelector('.status-indicator');
      const target = document.querySelector(${JSON.stringify(selector)});
      const start = pill.getBoundingClientRect().left;
      const end = target.getBoundingClientRect().left;
      target.click();
      await Promise.resolve();
      const slide = pill.getAnimations().find(a => a.transitionProperty === 'transform');
      if (!slide) return false;
      // Sample the animation directly, independent of browser rendering speed.
      slide.currentTime = slide.effect.getTiming().duration / 2;
      const middle = pill.getBoundingClientRect().left;
      return Math.min(start, end) < middle && middle < Math.max(start, end);
    })()`), 'Status indicator should slide towards ' + selector);
  };
  const checkAlignment = async () => {
    await evaluate('document.fonts.ready.then(() => true)');
    await checkCenter();
    await checkSelection();
    assert.ok(await evaluate(`(() => {
      const rect = s => document.querySelector(s).getBoundingClientRect();
      const nav = rect('.nav-shell'), board = rect('.feedback-board');
      const width = Math.min(1440, document.body.clientWidth - (innerWidth <= 600 ? 32 : 64));
      const language = rect('.header-actions .language-link'), theme = rect('.theme-toggle');
      return !document.querySelector('.feedback-main > h1, footer .language-link')
        && board.top - nav.bottom <= 16 && board.top >= nav.bottom
        && !document.querySelector('.language-link').textContent.trim()
        && rect('.language-link svg').width === 20
        && parseFloat(getComputedStyle(document.querySelector('.language-link svg')).strokeWidth) >= 2.5
        && language.width >= 40 && language.right <= theme.left && language.top === theme.top
        && rect('.header-actions').right === nav.right
        && nav.left === board.left && nav.right === board.right && nav.width === width
        && (innerWidth < 1024 || (rect('.desktop-nav').right < rect('.header-actions').left
          && rect('.desktop-nav').height <= 44 && rect('.desktop-nav').height > 40));
    })()`), 'Navigation and board alignment at ' + await evaluate('innerWidth'));
  };
  await checkNavigation(false);
  await checkAlignment();
  assert.deepEqual(await evaluate('[...document.querySelectorAll(".report-row [data-device-icon]")].map(el=>el.dataset.deviceIcon)'),
    ['camera', 'light', 'air-purifier', 'fan']);
  assert.ok(await evaluate('!document.body.innerText.includes("8.99.99")'));
  await checkDates();
  await checkStyles('.status-tabs .all', {color: 'rgb(15, 23, 42)', fontWeight: '600'});
  await checkStyles('.status-count', {borderRadius: '999px', padding: '1px 6px'});
  await checkStyles('.report-meta .category-label', {borderWidth: '1px', borderRadius: '5px', fontSize: '11.5px'});
  assert.ok(await evaluate(`[...document.querySelectorAll('.feedback-search, .category-tabs button')].every(
    el => el.offsetHeight === 42 && el.offsetTop === document.querySelector('.feedback-search').offsetTop)`));
  await screenshot('01-public-light');
  await viewport(1699, 847);
  await checkAlignment();
  assert.equal(await checkCenter(), 129.5);
  await checkGutter();
  await click('.theme-toggle');
  await settle();
  await checkGutter();
  await click('.theme-toggle');
  await screenshot('01-public-wide');
  await viewport(1699, 655);
  assert.equal(await checkCenter(), 129.5);
  await viewport(1510, 655);
  await evaluate('window.scrollTo(0, 78)');
  const filterPositions = () => evaluate(`[...document.querySelectorAll('.status-tabs button, .category-tabs button')]
    .map(button => {const {x, y, width} = button.getBoundingClientRect(); return [x, y, width]})`);
  const initialPositions = await filterPositions();
  assert.equal(await evaluate('scrollY'), 78);
  const checkFilter = async (selector, rows, total) => {
    const before = await evaluate('document.querySelector(".feedback-board").innerText');
    const gate = Promise.withResolvers();
    publicListGate = gate.promise;
    try {
      if (selector.startsWith('.status-tabs')) await clickStatus(selector);
      else await click(selector);
      await wait('document.querySelector(".feedback-board[aria-busy=true] .report-list[inert]")');
      assert.equal(await evaluate('document.querySelector(".feedback-board").innerText'), before);
      assert.deepEqual(await filterPositions(), initialPositions);
    } finally {
      publicListGate = undefined;
      gate.resolve();
    }
    await wait(`document.querySelector(".feedback-board[aria-busy=false] .report-list:not([inert])")
      && document.querySelectorAll(".report-row").length===${rows}
      && document.querySelector(".status-count").textContent==="${total}"`);
    assert.deepEqual(await filterPositions(), initialPositions);
    await checkCenter();
    await checkSelection();
  };
  await checkFilter('.status-tabs .resolved', 1, 4);
  await checkStyles('.report-list', {animationName: 'feedback-enter'});
  await clickStatus('.status-tabs .all');
  await wait('document.querySelectorAll(".report-row").length===4');
  await click('.theme-toggle');
  await checkFilter('.category-tabs button:nth-child(3)', 2, 2);
  await evaluate('window.scrollTo(0, 0)');
  assert.equal(await evaluate('document.documentElement.dataset.siteTheme'), 'dark');
  await viewport(1280, 588);
  await screenshot('02-public-dark-filtered');
  await viewport(1280, 822);
  await type('.feedback-search input', 'NO-MATCH');
  await wait('document.querySelector(".feedback-empty")?.textContent.includes("暂无匹配结果")');
  await screenshot('03-empty-search');
  dataset = [];
  await open('?empty=1');
  await wait('document.querySelector(".feedback-empty")?.textContent.includes("暂无公开反馈")');
  await click('.theme-toggle');
  await viewport(1280, 569);
  await checkStyles('.feedback-empty h2', {fontSize: '18px', fontWeight: '700', color: 'rgb(15, 23, 42)'});
  for (const selector of ['.compact-category', '.empty-status']) {
    await checkStyles(selector, {height: '42px', minWidth: '136px', borderRadius: '11px'});
  }
  await screenshot('03-empty');
  dataset = reports;

  await viewport(1280, 807);
  await open('?detail=1');
  await wait('document.querySelectorAll(".report-row").length===4');
  await click('.category-tabs button:nth-child(3)');
  await wait('document.querySelectorAll(".report-row").length===2');
  await click('a[href="#' + reports[1].number + '"]');
  await wait('document.querySelectorAll(".screenshot-grid button").length===2');
  await checkStyles('.report-detail', {animationName: 'feedback-enter'});
  await checkStyles('.detail-lower', {animationDelay: '0.06s'});
  await settle();
  await checkCenter();
  await evaluate(`document.querySelector('.report-detail').addEventListener('animationstart', event => {
    if (event.target === event.currentTarget) window.detailReplayed = true;
  })`);
  assert.ok(await evaluate('!document.body.innerText.includes("8.99.99") && document.querySelectorAll(".feedback-progress li").length===3'));
  await checkDates();
  await checkStyles('.detail-device .device-glyph', {width: '54px', height: '54px', borderRadius: '14px'});
  await checkStyles('.detail-device .device-glyph svg', {width: '26px'});
  await checkStyles('.detail-device .resolved svg', {width: '14px'});
  await checkStyles('.detail-reply h2 svg', {width: '15px'});
  await checkStyles('.feedback-progress', {width: '340px'});
  await checkStyles('.step-marker', {width: '22px', height: '22px'});
  await checkStyles('.step-marker svg', {width: '12px'});
  await checkStyles('.step-marker .status-dot', {width: '7px'});
  assert.ok(await evaluate(`document.querySelector('.feedback-progress').offsetHeight === document.querySelector('.detail-reply').offsetHeight
    && document.querySelector('.detail-body').offsetWidth < document.querySelector('.report-detail').offsetWidth`));
  await screenshot('04-detail');
  assert.equal(await evaluate('document.querySelector(".language-link").getAttribute("href")'),
    '/feedback/?lang=en#' + reports[1].number);
  assert.equal(await evaluate('document.querySelectorAll(".screenshot-grid svg").length'), 0);
  await click('.screenshot-grid img');
  await wait('document.querySelector(".feedback-lightbox").open');
  await checkStyles('.feedback-lightbox', {height: '807px', maxWidth: 'none'});
  await checkStyles('.lightbox-inner img', {animationName: 'picture-in'});
  assert.ok(await evaluate('document.querySelector(".feedback-lightbox").offsetWidth >= document.body.clientWidth'));
  await call('Input.dispatchKeyEvent', {type: 'keyDown', key: 'ArrowRight', code: 'ArrowRight', windowsVirtualKeyCode: 39});
  await wait('document.querySelector(".lightbox-bar span").textContent==="2 / 2"');
  await screenshot('05-lightbox');
  await call('Input.dispatchKeyEvent', {type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27});
  await wait('!document.querySelector(".feedback-lightbox").open && document.activeElement.matches(".screenshot-grid button")');
  await checkCenter();
  await evaluate("document.querySelector('.back-link').focus()");
  await settle();
  assert.equal(await evaluate('!!window.detailReplayed'), false, 'Changing focus must not replay detail entry');
  await click('.back-link');
  await wait('document.querySelectorAll(".report-row").length===2 && document.activeElement.matches(".report-row")');
  for (const size of [0, 1, 3]) {
    count = size;
    await open('?shots=' + size + '#' + reports[1].number);
    await wait('document.querySelector(".detail-body p") && document.querySelectorAll(".screenshot-grid button").length===' + size);
    if (size) await screenshot('04-detail-' + size);
    else assert.equal(await evaluate('document.querySelectorAll(".screenshot-grid, .feedback-lightbox").length'), 0);
  }
  await open('?#' + reports[0].number);
  await wait('document.querySelector(".feedback-progress") && !document.querySelector(".detail-reply")');
  await checkStyles('.detail-device .status-dot', {width: '6px'});
  assert.ok(await evaluate('document.querySelector(".feedback-progress").offsetWidth === document.querySelector(".report-detail").offsetWidth'));
  await checkGutter();
  await screenshot('09-detail-no-image');
  await click('.header-actions .language-link');
  await wait('document.documentElement.lang==="en" && document.querySelector(".feedback-progress")');
  assert.equal(await evaluate('location.hash'), '#' + reports[0].number);
  assert.equal(await evaluate('document.querySelector(".header-actions .language-link").getAttribute("href")'),
    '/feedback/#' + reports[0].number);

  for (const width of [390, 320, 640, 641, 768, 1024, 1101, 1160, 1280]) {
    await viewport(width, width === 320 ? 1024 : 855);
    await open('?lang=' + (width === 390 ? 'zh' : 'en') + '&width=' + width);
    await wait('document.querySelectorAll(".report-row").length===4');
    assert.ok(await evaluate('document.documentElement.scrollWidth <= innerWidth'), 'Horizontal overflow at ' + width);
    await checkAlignment();
    await checkDates();
    if (width <= 640) {
      await checkStyles('.status-indicator', {borderRadius: '999px', backgroundColor: 'rgb(37, 99, 235)'});
      await checkStyles('.report-row .device-glyph', {width: '48px', height: '48px', borderRadius: '12px'});
      await checkStyles('.report-row .device-glyph svg', {width: '24px'});
      assert.ok(await evaluate(`(() => {
        const rect = s => document.querySelector(s).getBoundingClientRect();
        const search = rect('.feedback-search'), category = rect('.compact-category');
        return search.top === category.top && search.height === 40 && category.height === 40
          && search.bottom <= rect('.status-tabs').top && rect('.report-meta').top > rect('.report-copy').bottom;
      })()`), 'Search and filters at ' + width);
    }
    if (width === 390) {
      await checkStyles('.desktop-nav', {display: 'none'});
      assert.ok(await evaluate('document.querySelector(".status-tabs").offsetWidth <= document.querySelector(".feedback-search").parentElement.clientWidth'));
      assert.ok(await evaluate('document.querySelector(".compact-category").getBoundingClientRect().width>0'));
      await screenshot('06-mobile-390');
      await click('.nav-toggle');
      await wait('document.querySelector("main").inert && document.activeElement.matches(".mobile-menu-link")');
      await wait('getComputedStyle(document.querySelector(".mobile-menu-footer")).opacity==="1"');
      await screenshot('06-mobile-menu');
      await call('Input.dispatchKeyEvent', {type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27});
      await wait('!document.querySelector("main").inert && document.activeElement.matches(".nav-toggle")');
      await wait('getComputedStyle(document.querySelector(".mobile-menu")).visibility==="hidden"');
      await click('.theme-toggle');
      await settle();
      await checkStyles('.status-tabs .all .status-count', {color: 'rgb(219, 234, 254)'});
      await screenshot('06-mobile-390-dark');
      await click('.theme-toggle');
      await evaluate(`(() => {
        const select = document.querySelector('.compact-category');
        select.value = 'missing';
        select.dispatchEvent(new Event('change', {bubbles: true}));
      })()`);
      await wait('document.querySelectorAll(".report-row").length===1 && document.querySelector(".report-state .unsupported")');
    }
    if (width === 320) await screenshot('06-mobile-320-en');
    if (width === 390 || width === 320) {
      await open('?lang=' + (width === 390 ? 'zh' : 'en') + '#' + reports[1].number);
      await wait('document.querySelectorAll(".screenshot-grid button").length===3');
      await checkCenter();
      assert.ok(await evaluate(`document.documentElement.scrollWidth <= innerWidth &&
        document.querySelector('.detail-reply').getBoundingClientRect().bottom <
        document.querySelector('.feedback-progress').getBoundingClientRect().top`), 'Detail at ' + width);
      await checkDates();
      await screenshot('06-detail-' + width);
      await click('.screenshot-grid button:last-child img');
      await wait('document.querySelector(".feedback-lightbox[open] .lightbox-bar span")?.textContent==="3 / 3"');
      assert.ok(await evaluate(`(() => {
        const box = document.querySelector('.feedback-lightbox');
        return box.offsetHeight === innerHeight && box.scrollWidth <= box.clientWidth && box.scrollHeight <= box.clientHeight;
      })()`), 'Full viewport screenshot at ' + width);
      await click('.lightbox-bar button');
      await wait('!document.querySelector(".feedback-lightbox").open');
    }
    if (width === 641) await checkNavigation(true);
  }
  await motion('reduce');
  await checkStyles('.report-list', {animationName: 'none'});
  await checkStyles('.category-tabs button', {transitionDuration: '0s'});
  await click('.status-tabs .resolved');
  await wait('document.querySelectorAll(".report-row").length===1');
  await checkStyles('.status-indicator', {transitionDuration: '0s'});
  await checkSelection();
  await click('.report-row');
  await wait('document.querySelector(".screenshot-grid img")');
  await checkStyles('.report-detail', {animationName: 'none'});
  await click('.screenshot-grid img');
  await wait('document.querySelector(".feedback-lightbox[open]")');
  await checkStyles('.lightbox-inner img', {animationName: 'none'});
  await click('.lightbox-bar button');
  await motion('no-preference');
  await viewport(1280, 900);
  dataset = extra;
  await open('?icons=1');
  await wait('document.querySelectorAll(".report-row [data-device-icon]").length===20');
  assert.deepEqual(await evaluate('[...document.querySelectorAll(".report-row [data-device-icon]")].map(el=>el.dataset.deviceIcon).sort()'),
    [...rules.icons].sort());
  for (const theme of ['light', 'dark']) {
    if (theme === 'dark') await click('.theme-toggle');
    await settle();
    const icons = await evaluate(`[...document.querySelectorAll('.report-row .device-glyph')].map(el => {
      const svg = el.querySelector('svg'), style = getComputedStyle(el);
      return {icon: el.dataset.deviceIcon, path: svg.querySelector('path').getAttribute('d'),
        stroke: getComputedStyle(svg).stroke, background: style.backgroundColor, border: style.borderTopColor,
        width: el.offsetWidth, height: el.offsetHeight, size: svg.getBoundingClientRect().width};
    })`);
    for (const {icon, path, ...style} of icons) {
      assert.equal(path, glyphs[icon]);
      assert.deepEqual(style, {
        stroke: theme === 'dark' ? 'rgb(220, 231, 250)' : 'rgb(15, 23, 42)',
        background: theme === 'dark' ? 'rgb(32, 46, 69)' : 'rgb(241, 245, 252)',
        border: theme === 'dark' ? 'rgb(42, 59, 87)' : 'rgb(237, 242, 250)',
        width: 60, height: 60, size: 30,
      }, icon);
    }
    if (output) {
      await evaluate(`(() => {
        const section = document.createElement('section');
        section.className = 'feedback-panel';
        const layout = document.createElement('div');
        Object.assign(layout.style,{display:'grid',gridTemplateColumns:'repeat(5,1fr)',gap:'18px',padding:'24px'});
        for (const original of document.querySelectorAll('.report-row [data-device-icon]')) {
          const swatch=document.createElement('div');
          Object.assign(swatch.style,{display:'grid',justifyItems:'center',gap:'8px'});
          const label=document.createElement('code');label.textContent=original.dataset.deviceIcon;
          swatch.append(original.cloneNode(true),label);layout.append(swatch);
        }
        section.append(layout);document.querySelector('.feedback-main').replaceChildren(section);
      })()`);
      await screenshot('07-icons-' + theme);
      await open('?icons=' + theme);
      await wait('document.querySelectorAll(".report-row").length===20');
    }
  }
  await click('.theme-toggle');
  await open('admin/#' + reports[0].number);
  await wait('document.querySelector("input[name=password]")');
  await type('input[name=password]', 'offline-demo');
  await click('.login .primary');
  await wait('document.querySelector(".diagnostic-summary")?.textContent.includes("lumi.curtain.acn006")');
  await type('.admin-main input[type=search]', 'target-position');
  await wait('document.querySelector("pre").textContent.includes("target-position") && !document.querySelector("pre").textContent.includes("current-position")');
  await evaluate(`Object.defineProperty(navigator,'clipboard',{configurable:true,value:{
    writeText:async text=>{window.fixtureCopy=text;}
  }}) && true`);
  await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='复制 JSON').click()`);
  await wait('window.fixtureCopy?.includes("current-position")');
  assert.deepEqual(await evaluate('JSON.parse(window.fixtureCopy)'), privateSnapshots.curtain);
  for (const [index, expected] of [[2, 'cloudPlaylist'], [3, 'dmaker.fan.p5']]) {
    await open('admin/#' + reports[index].number);
    await wait('document.querySelector(".diagnostic-summary")?.textContent.includes(' + JSON.stringify(expected) + ')');
  }

  await open('admin/#' + reports[1].number);
  await wait('document.querySelectorAll(".review-image").length===3');
  assert.ok(await evaluate('![...document.querySelectorAll(".review-images input")].some(el=>el.checked)'));
  await evaluate('window.confirm = () => true');
  const reviewNumber = reports[1].number;
  async function refreshReview(action, ready) {
    const before = adminDetailGets.get(reviewNumber) ?? 0;
    await evaluate('void (window.previousReviewForm = document.querySelector(".admin-main form"))');
    await action();
    // React can re-enable the old form before the refresh effect replaces it.
    for (let n = 0; n < 70; n++) {
      if ((adminDetailGets.get(reviewNumber) ?? 0) > before
          && await evaluate('Boolean(!window.previousReviewForm.isConnected && document.querySelector(".admin-main form") && (' + ready + '))')) {
        return;
      }
      await delay(200);
    }
    throw Error('Admin review did not remount after refresh');
  }

  await click('.review-image:first-child input');
  await refreshReview(() => click('form .primary'),
    'document.querySelector(".review-image input")?.checked && document.querySelector(".review-image summary")');
  assert.deepEqual(lastReview.publicImageIndices, [0]);
  await click('.review-image summary');
  await evaluate('document.querySelector(".review-images").scrollIntoView()');
  await screenshot('08-admin-review');
  await refreshReview(
    () => evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='清除原始资料').click()`),
    'document.querySelectorAll(".review-image").length===1 && !document.querySelector(".diagnostic-summary")');
  await click('.review-image input');
  await refreshReview(() => click('form .primary'), '!document.querySelector(".review-image")');
  assert.deepEqual(lastReview.publicImageIndices, []);
  assert.equal(serverError, undefined);
  console.log('Feedback V3 browser checks passed using loopback fixtures.');
} finally {
  client?.close();
  if (child.exitCode === null) {
    await new Promise(done => {
      child.once('exit', done);
      child.kill();
    });
  }
  server.closeAllConnections();
  await new Promise(done => server.close(done));
  await rm(profile, {recursive: true, force: true, maxRetries: 5, retryDelay: 300}).catch(error => {
    console.warn('Temporary Chromium profile cleanup:', error.code);
  });
}
