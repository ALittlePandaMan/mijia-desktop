import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { connect, delay, pages, until } from './perf/cdp.mjs';

// Run the real app shell with local-only IPC fixtures and a disposable browser profile.
function installFixture() {
  const params = new URLSearchParams(location.search);
  const version = params.get('version') ?? '0.1.7';
  const label = params.get('window') ?? 'main';
  const listeners = new Map();
  const callbacks = new Map();
  const calls = [];
  let loggedIn = !params.has('signed-out');
  let account = 'fixture-account';
  let next = 0;
  const device = { did: 'fixture-light', name: '测试灯', model: 'fixture.light.test', roomId: '', roomName: '', online: false };
  const snapshot = { homeId: 'fixture-home', generation: 1, devices: params.has('device') ? [device] : [] };
  const settings = {
    autostart: false, mcpStatus: { state: 'stopped' },
    settings: { startupMonitor: params.has('startup'), startupHome: { scope: account, homeId: snapshot.homeId },
      closeToTray: true, keepAwake: false, mcp: { enabled: false, localPort: 8765, excludedHomes: [] } },
    desktopOptions: { autoCheckUpdates: false, monitorSeparateWindow: params.has('startup') },
    update: { state: 'idle', revision: 0, currentVersion: version, supported: false },
  };
  const session = () => ({ loggedIn, region: 'cn', userId: loggedIn ? account : undefined });
  window.isTauri = true;
  window.guideCalls = calls;
  window.fixtureErrors = [];
  addEventListener('error', event => fixtureErrors.push(event.message));
  addEventListener('unhandledrejection', event => fixtureErrors.push(String(event.reason)));
  window.setTheme = theme => document.documentElement.dataset.theme = theme;
  window.emit = (event, payload) => callbacks.get(listeners.get(event))?.({ event, id: 1, payload });
  window.expire = () => { loggedIn = false; account = 'second-fixture-account'; window.emit('desktop-session-expired'); };
  window.confirmScan = false;
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label }, currentWebview: { label } },
    transformCallback(callback) { callbacks.set(++next, callback); return next; },
    unregisterCallback(id) { callbacks.delete(id); },
    async invoke(command, args = {}) {
      calls.push(command);
      switch (command) {
        case 'plugin:event|listen': listeners.set(args.event, args.handler); return args.handler;
        case 'session': return session();
        case 'start_login': return { attemptId: 'offline', qrDataUrl: '', expiresAt: Date.now() + 90_000 };
        case 'poll_login':
          if (!window.confirmScan) return { status: 'pending' };
          loggedIn = true;
          return { status: 'success', session: session() };
        case 'list_homes': return [{ id: snapshot.homeId, name: '测试家庭', rooms: [] }];
        case 'select_home': case 'refresh_devices': return snapshot;
        case 'home_preferences': return { cardSizes: {}, roomOrders: {}, hiddenDeviceIds: [], homeHiddenDeviceIds: [],
          monitor: { enabled: false, excludedDeviceIds: [] } };
        case 'home_cards': return { ...snapshot, cards: [], statuses: [] };
        case 'home_scenes': return { ...snapshot, scenes: [] };
        case 'home_card_presentations': return { ...snapshot, presentations: [] };
        case 'account_profile': return { displayName: '离线账号', avatarUrl: null };
        case 'application_settings': return { ...settings, scope: loggedIn ? account : null };
        case 'desktop_bootstrap': return { reveal: true, startupMonitorTicket: params.has('startup') ? 'fixture-ticket' : null };
        case 'open_detached_monitor': await new Promise(resolve => window.finishMonitor = resolve); return false;
        case 'desktop_resource_snapshot': return { version: 1, revision: 1, visible: true };
        case 'desktop_widget_support': return { supported: false, enabledDisplays: 0, pins: [] };
        case 'plugins_action':
          if (args.action.type === 'inventory' || args.action.type === 'open') return { installed: [], broken: [] };
          return [];
        case 'app_update_result':
          if (!params.has('updated')) return null;
          await new Promise(resolve => window.finishUpdateRead = resolve);
          return { id: 'fixture', previousVersion: '0.1.6', version, notes: '- 新增反馈引导' };
        case 'acknowledge_app_update':
          await new Promise(resolve => window.finishUpdateAck = resolve);
          return;
        case 'feedback_guide_status':
          if (params.has('hold-status')) await new Promise(resolve => window.finishStatus = resolve);
          return localStorage.getItem('fixture-guide-completed') === 'yes';
        case 'complete_feedback_guide': localStorage.setItem('fixture-guide-completed', 'yes'); return;
        case 'preview_device_feedback':
        case 'send_device_feedback':
          throw Error('Feedback submission is outside this test');
        default: return null;
      }
    },
  };
}

const profile = await mkdtemp(join(tmpdir(), 'mijia-feedback-guide-'));
const launch = (exe, args) => spawn(exe, args, { windowsHide: true, stdio: 'ignore' });
const vite = launch(process.execPath, ['node_modules/vite/bin/vite.js', '--host', '127.0.0.1', '--port', '1421', '--strictPort']);
const chrome = launch(process.env.MIJIA_TEST_BROWSER ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe', [
  '--headless=new', '--disable-background-networking', '--disable-component-update', '--disable-sync',
  '--no-first-run', '--remote-debugging-port=0', '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
  '--user-data-dir=' + profile, 'about:blank',
]);
const base = 'http://127.0.0.1:1421/';
let browser;
try {
  for (let attempt = 0; attempt < 100; attempt++) {
    if (vite.exitCode !== null || chrome.exitCode !== null) throw Error('Offline fixture exited');
    try {
      const port = Number((await readFile(join(profile, 'DevToolsActivePort'), 'utf8')).split('\n')[0]);
      const available = await fetch(base, { signal: AbortSignal.timeout(500) });
      if (available.ok) {
        browser = await connect((await pages(port))[0]);
        break;
      }
    } catch { /* Wait for the temporary local servers to bind. */ }
    await delay(100);
  }
  assert.ok(browser, 'Isolated browser and Vite must start');
  await browser.call('Page.enable');
  await browser.call('Page.bringToFront');
  await browser.call('Network.enable');
  await browser.call('Network.setBlockedURLs', { urls: ['https://*'] });
  await browser.call('Page.addScriptToEvaluateOnNewDocument', { source: '(' + installFixture.toString() + ')()' });
  const evaluate = expression => browser.evaluate(expression);
  const query = selector => 'document.querySelector(' + JSON.stringify(selector) + ')';
  const wait = expression => until(browser, expression);
  const guide = query('.feedback-guide');
  const step = n => wait(guide + '?.dataset.step===' + JSON.stringify(n) + '&&!' + query('.feedback-guide-bubble') + '.hidden')
    .catch(async error => { throw Error(await evaluate('JSON.stringify({step:document.querySelector(".feedback-guide")?.dataset.step,errors:fixtureErrors,calls:guideCalls,text:document.body.innerText.slice(0,400)})'), { cause: error }); });
  const click = selector => evaluate(query(selector) + '.click()');
  async function clickAt(x, y) {
    await browser.call('Input.dispatchMouseEvent', { type: 'mousePressed', button: 'left', x, y, clickCount: 1 });
    await browser.call('Input.dispatchMouseEvent', { type: 'mouseReleased', button: 'left', x, y, clickCount: 1 });
  }
  async function pointClick(selector) {
    const { x, y, hit } = await evaluate('(()=>{const el=' + query(selector)
      + ',r=el.getBoundingClientRect();const x=r.x+r.width/2,y=r.y+r.height/2;return{x,y,hit:r.width>0&&r.height>0&&el.contains(document.elementFromPoint(x,y))};})()');
    if (!hit) return false;
    await clickAt(x, y);
    return true;
  }
  const key = (key, code, modifiers = 0) => browser.call('Input.dispatchKeyEvent', {
    type: 'keyDown', key, code: key, windowsVirtualKeyCode: code, modifiers,
  });
  async function open(params = '', reset = true) {
    if (reset && await evaluate('location.origin') === new URL(base).origin) {
      await evaluate('localStorage.removeItem("fixture-guide-completed")');
    }
    await evaluate('window.oldFixture = true');
    await browser.call('Page.navigate', { url: base + '?' + params + '&fixture=' + Math.random() });
    await wait('!window.oldFixture&&window.guideCalls?.includes("session")').catch(async error => {
      const details = await evaluate('JSON.stringify({errors:window.fixtureErrors,calls:window.guideCalls,text:document.body?.innerText.slice(0,700)})');
      throw Error('App did not start: ' + details, { cause: error });
    });
  }
  const resize = (width, height, deviceScaleFactor = 1) => browser.call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor, mobile: false });
  const noGuide = async () => {
    await delay(510);
    assert.ok(await evaluate('!' + guide));
  };
  const finished = async () => {
    await wait('!' + guide + '&&localStorage.getItem("fixture-guide-completed")==="yes"');
    assert.equal(await evaluate('guideCalls.filter(command=>command==="complete_feedback_guide").length'), 1);
    assert.deepEqual(await evaluate('guideCalls.filter(command=>/^(preview|send)_device_feedback$/.test(command))'), []);
  };
  const next = '.feedback-guide-primary';
  const targetSelectors = ['.home-account', '[data-focus-key="account-menu-settings"]', '#settings-nav-about', '[data-focus-key="device-feedback"]'];
  async function checkSpotlight(index) {
    await delay(350);
    const result = await evaluate(`(() => {
      const cue = document.querySelector('.feedback-guide-bubble');
      const mask = document.querySelector('.feedback-guide-shade');
      const path = document.querySelector('.feedback-guide-arrow path');
      const target = ${query(targetSelectors[index])};
      const b = cue.getBoundingClientRect(), f = mask.getBoundingClientRect(), t = target.getBoundingClientRect();
      const arrow = path.getBoundingClientRect();
      const tip = new DOMPoint(0, 0).matrixTransform(path.getScreenCTM());
      const distance = Math.hypot(Math.max(0,t.left-tip.x,tip.x-t.right), Math.max(0,t.top-tip.y,tip.y-t.bottom));
      const fits = r => r.left>=f.left && r.top>=f.top && r.right<=f.right && r.bottom<=f.bottom;
      const separate = (a,c) => a.right<=c.left || a.left>=c.right || a.bottom<=c.top || a.top>=c.bottom;
      return {
        mask: f.left===0 && f.right===innerWidth && f.bottom===innerHeight && f.top===document.querySelector('.desktop-titlebar').getBoundingClientRect().bottom
          && getComputedStyle(mask).backgroundColor!=='rgba(0, 0, 0, 0)' && getComputedStyle(mask).clipPath!=='none',
        target: target.contains(document.elementFromPoint(t.x+t.width/2,t.y+t.height/2)),
        cue: fits(b) && separate(b,t) && cue.scrollHeight<=cue.clientHeight && cue.scrollWidth<=cue.clientWidth,
        arrow: fits(arrow) && separate(arrow,b) && separate(arrow,t) && path.getTotalLength()>60 && distance>=8 && distance<=18,
        frame: !!document.elementFromPoint(innerWidth-20,20)?.closest('.desktop-window-close'),
      };
    })()`);
    assert.deepEqual(result, {mask:true, target:true, cue:true, arrow:true, frame:true}, 'Spotlight at step ' + (index+1));
  }

  await resize(1050, 680);
  await open('version=0.1.6');
  await wait('!!' + query('.home-account'));
  await noGuide();
  await click('.home-account');
  await click(targetSelectors[1]);
  await wait('!!' + query(targetSelectors[2]));
  await click(targetSelectors[2]);
  await click(targetSelectors[3]);
  await wait('!!' + query('.feedback-dialog'));
  await finished();
  await open('version=0.1.8', false);
  await noGuide();

  await open('signed-out&hold-status');
  await wait('!!' + query('.login-screen .login-action'));
  await noGuide();
  await click('.login-screen .login-action');
  await wait('!!' + query('.account-scan-status'));
  await noGuide();
  await evaluate('window.confirmScan=true');
  await wait('!!' + query('.home-account'));
  await noGuide();
  await evaluate('finishStatus()');
  await step('1');
  await checkSpotlight(0);
  await click(next);
  await step('2');
  await checkSpotlight(1);
  for (const selector of ['.feedback-guide-bubble', '#feedback-guide-title', '#feedback-guide-description', '.feedback-guide-progress']) {
    await click(selector);
    assert.ok(await evaluate('!!' + query('.account-menu')));
  }
  for (const [x,y] of [[928,72], [415,152], [1035,152], [930,630]]) {
    assert.ok(await evaluate(`document.elementFromPoint(${x},${y}).matches(".feedback-guide-shade")`));
    await clickAt(x, y);
    assert.ok(await evaluate('!!' + query('.account-menu')));
  }
  await key('Tab', 9);
  assert.ok(await evaluate('document.activeElement.matches(".feedback-guide-skip")'));
  await key('Tab', 9);
  assert.ok(await evaluate('document.activeElement.matches(".feedback-guide-primary")'));
  await click(next);
  await step('3');
  await checkSpotlight(2);
  await click(next);
  await step('4');
  await checkSpotlight(3);
  assert.deepEqual(await evaluate('Array.from(document.querySelectorAll(".feedback-guide-actions button"),b=>b.textContent)'), ['完成']);
  await click(next);
  await finished();
  assert.ok(await evaluate('!!' + query('[data-settings-category=about]') + '&&!' + query('.feedback-dialog')));

  await open('updated');
  await wait('!!window.finishUpdateRead&&!!' + query('.home-account'));
  await noGuide();
  await evaluate('finishUpdateRead()');
  await wait('!!' + query('.app-update-dialog'));
  await noGuide();
  await click('.app-update-result-primary');
  await noGuide();
  await evaluate('finishUpdateAck()');
  await step('1');
  await resize(480, 420, 1.5);
  await evaluate('setTheme("dark")');
  for (let i = 0; i < targetSelectors.length; i++) {
    await step(String(i + 1));
    await checkSpotlight(i);
    assert.ok(await pointClick(targetSelectors[i]), 'Real target is clickable at step ' + (i + 1));
  }
  await wait('!!' + query('.feedback-dialog'));
  await finished();

  await resize(1050, 680);
  for (const [last, skip] of [[1, false], [1, true], [2, true], [2, false], [3, true], [3, false], [4, false]]) {
    await open('version=0.1.8');
    for (let i = 1; i <= last; i++) {
      await step(String(i));
      if (i !== last) await click(next);
    }
    if (skip) await click('.feedback-guide-skip');
    else await key('Escape', 27);
    await finished();
    assert.ok(await evaluate('!' + query('.account-menu') + '&&!' + query('.feedback-dialog')));
    if (last === 2) assert.ok(await evaluate('document.activeElement.matches(".home-account")'));
  }

  await open('startup');
  await wait('!!window.finishMonitor&&!!' + query('.home-account'));
  await noGuide();
  await evaluate('finishMonitor()');
  await step('1');
  await click(next);
  await step('2');
  await evaluate('emit("desktop-action","settings")');
  await wait('!' + guide + '&&!!' + query('#settings-nav-about'));
  await click('.settings-back');
  await wait('!!' + query('.home-account'));
  await noGuide();
  assert.ok(await evaluate('!localStorage.getItem("fixture-guide-completed")'));
  await evaluate('expire()');
  await wait('!!' + query('.login-screen .login-action'));
  await click('.login-screen .login-action');
  await evaluate('window.confirmScan=true');
  await step('1');
  await evaluate('expire()');
  await wait('!' + guide + '&&!!' + query('.login-screen .login-action'));
  assert.ok(await evaluate('!localStorage.getItem("fixture-guide-completed")'));

  await open('device');
  await step('1');
  await click(next);
  await step('2');
  await evaluate('emit("desktop-widget-open",{homeId:"fixture-home",did:"fixture-light"})');
  await wait('!' + guide + '&&!!' + query('.device-page'));
  assert.ok(await evaluate('!localStorage.getItem("fixture-guide-completed")'));
  assert.deepEqual(await evaluate('fixtureErrors'), []);
  for (const label of ['monitor-fixture', 'widget-fixture']) {
    await open('window=' + label);
    await wait('!!' + query('.home-account'));
    await noGuide();
    assert.ok(await evaluate('!guideCalls.includes("feedback_guide_status")'));
  }
  console.log('Feedback guide passed with local IPC fixtures · version gate, login and update priority, four steps, menu protection, narrow layout, focus, persistence and interruptions.');
} finally {
  browser?.close();
  await Promise.all([chrome, vite].map(async process => {
    if (process.exitCode !== null || process.signalCode !== null) return;
    const exited = once(process, 'exit');
    process.kill();
    await exited;
  }));
  await rm(profile, { recursive: true, force: true, maxRetries: 8, retryDelay: 250 }).catch(error => console.warn(error.code));
}
