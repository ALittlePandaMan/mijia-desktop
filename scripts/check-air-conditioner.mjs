// 从生产首页进入空调详情；仅在页面启动前安装离线 IPC，不导入模拟版 App。
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { connect, pages, until } from './perf/cdp.mjs';

const resultPath = path.resolve(process.argv[2] ?? '.cache/browser-regression/air-conditioner.json');
const evidenceDir = path.join(path.dirname(resultPath), 'air-conditioner');
await mkdir(evidenceDir, { recursive: true });
const targets = await pages(9444);
const target = process.env.MIJIA_FIXTURE_TARGET
  ? targets.find(page => page.id === process.env.MIJIA_FIXTURE_TARGET) : targets[0];
assert.ok(target, '缺少离线浏览器测试页面');
const browser = await connect(target);
const checks = [], scenarios = [], screenshots = [], errors = [];
const check = (name, passed, details) => {
  checks.push({ name, passed: !!passed, ...(details === undefined ? {} : { details }) });
  assert.ok(passed, name);
};
const evaluate = expression => browser.evaluate(expression);
const state = () => evaluate('airConditionerFixture.snapshot()');
const ui = () => evaluate('airConditionerFixture.readUi()');
const control = name => `.page-air-conditioner [data-property-name="${name}"]`;
const power = `${control('on')}[data-siid="7"][data-piid="4"]`;
const temperature = control('target-temperature');
const plus = `${temperature} .air-temperature-step:last-child`;
const minus = `${temperature} .air-temperature-step:first-child`;
const choice = (piid, value) => `.page-air-conditioner [data-focus-key="choice-7-${piid}-${value}"]`;

function installFixture(realSpec) {
  const caseName = new URLSearchParams(location.search).get('air-conditioner-case');
  const missing = caseName === 'missing', continuous = caseName === 'continuous', named = caseName === 'named';
  const shortSpeed = caseName === 'short-speed';
  const vendorSpeed = caseName === 'vendor-speed';
  const real = caseName === 'real-1r04r1';
  const ma2 = caseName === 'ma2';
  const homeId = 'offline-ac-home', generation = 17, did = 'offline-ac-device';
  const model = real ? 'xiaomi.airc.1r04r1' : ma2 ? 'xiaomi.aircondition.ma2' : 'fixture.airc.offline';
  const specType = real ? realSpec.type : ma2 ? 'urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-ma2:3' : 'urn:miot-spec-v2:device:air-conditioner:0000A004:fixture-offline:1';
  const device = { did, model, specType, name: real ? '真实面板空调' : '离线回归空调', online: true,
    roomId: 'offline-room', roomName: '客厅' };
  const property = (siid, piid, name, format, value, extra = {}) => ({
    siid, piid, name, description: name, format, access: ['read', 'write'], value, code: 0, ...extra,
  });
  const modeChoices = [
    { value: 41, description: 'Cool' }, { value: 67, description: 'Heat' },
    { value: 31, description: 'Fan' }, { value: 5, description: 'Dry' },
    { value: 93, description: 'Auto' }, { value: 77, description: 'Mode7' },
    { value: 88, description: 'Off' },
  ];
  const fanChoices = [1, 2, 3, 4, 5].map((level, index) => ({ value: 2 ** (index + 1), description: `Level${level}` }));
  fanChoices.push({ value: 0, description: 'Auto' });
  const panel = real ? (() => {
    const urnName = (type, kind) => String(type ?? '').match(new RegExp(`${kind}:([^:]+):`))?.[1] ?? '';
    const defaults = { on: false, mode: 5, 'target-temperature': 25, 'fan-level': 0,
      heater: true, 'vertical-swing': false, 'sleep-mode': false, eco: false };
    return { did, model, specType, services: realSpec.services.map(service => ({
      siid: service.iid,
      name: urnName(service.type, 'service'),
      description: service.description ?? '',
      actions: [],
      properties: (service.properties ?? []).map(property => {
        const name = urnName(property.type, 'property');
        return { siid: service.iid, piid: property.iid, name,
          description: property.description ?? '', format: property.format, access: property.access,
          value: defaults[name] ?? property.value ?? null, valueList: property['value-list'] ?? null,
          valueRange: property['value-range'] ?? null, unit: property.unit ?? null, code: 0 };
      }),
    })) };
  })() : { did, model, specType, services: [
    // 插座继电器故意排在空调之前，任何对它的写入都会使测试失败。
    { siid: ma2 ? 9 : 2, name: 'air-condition-outlet', description: '插座', actions: [],
      properties: [property(ma2 ? 9 : 2, 1, 'on', 'bool', true)] },
    { siid: ma2 ? 2 : 7, name: 'air-conditioner', description: '空调', actions: [], properties: [
      property(7, 4, 'on', 'bool', missing || continuous || named || shortSpeed || vendorSpeed || ['expanded', 'features', 'modes'].includes(caseName)),
      property(7, 8, 'mode', 'uint8', missing ? null : ['expanded', 'short-speed', 'vendor-speed'].includes(caseName) ? 67 : 41, { valueList: modeChoices, code: missing ? -4001 : 0 }),
      property(7, 11, 'target-temperature', 'float', missing ? null : 22.5,
        { unit: 'celsius', valueRange: [16, 31, 0.5], code: missing ? -4001 : 0 }),
      ...(!ma2 ? [property(7, 13, 'fan-level', 'uint8', missing ? null : continuous ? 35 : shortSpeed || vendorSpeed ? 2 : named ? 1 : 2,
        { ...(continuous ? { valueRange: [0, 100, 5], unit: 'percentage' }
          : vendorSpeed ? { valueList: [
            { value: 1, description: 'Breeze' }, { value: 2, description: 'VendorMid' },
            { value: 3, description: 'Storm' },
          ] } : shortSpeed ? { valueList: [
            { value: 0, description: '自动' }, { value: 1, description: '静音' },
            { value: 2, description: '低' }, { value: 3, description: '中' },
            { value: 4, description: '高' }, { value: 5, description: '强劲' },
          ] } : named ? { valueList: [
            { value: 1, description: 'Low' }, { value: 2, description: 'Medium' },
            { value: 3, description: 'High' }, { value: 0, description: 'Auto' },
          ] } : { valueList: fanChoices }), code: missing ? -4001 : 0 })] : []),
      property(7, 17, 'eco', 'bool', missing ? null : false, { code: missing ? -4001 : 0 }),
      property(7, 19, 'heater', 'bool', missing ? null : false, { code: missing ? -4001 : 0 }),
      property(7, 21, 'sleep-mode', 'bool', missing ? null : false, { code: missing ? -4001 : 0 }),
      property(7, 22, 'dryer', 'bool', missing ? null : false, { code: missing ? -4001 : 0 }),
      property(7, 23, 'vertical-swing', 'bool', missing ? null : false, { code: missing ? -4001 : 0 }),
      ...(caseName === 'layout' ? [property(7, 24, 'horizontal-swing', 'bool', true)] : []),
      property(7, 25, 'soft-wind', 'uint8', missing ? null : 0,
        { valueList: [{ value: 0, description: 'Off' }, { value: 1, description: 'All Soft' }], code: missing ? -4001 : 0 }),
      property(7, 27, 'target-humidity', 'uint8', missing ? null : 45,
        { valueRange: [0, 100, 1], unit: 'percentage', code: missing ? -4001 : 0 }),
      property(7, 29, 'off-delay-time', 'uint16', missing ? null : 0,
        { valueRange: [0, 720, 1], unit: 'minutes', code: missing ? -4001 : 0 }),
    ] },
    { siid: 12, name: 'environment', description: '环境', actions: [], properties: [
      property(12, 6, 'temperature', 'float', missing ? null : 0,
        { unit: 'celsius', access: ['read'], code: missing ? -4001 : 0 }),
      property(12, 9, 'pm2.5-density', 'float', null, { access: ['read'], code: -4001 }),
    ] },
  ] };
  const snapshot = { homeId, generation, devices: [device] };
  if (ma2) {
    const ac = panel.services.find(service => service.name === 'air-conditioner');
    for (const field of ac.properties) field.siid = 2;
    ac.properties.find(field => field.name === 'on').value = true;
    ac.properties.find(field => field.name === 'mode').value = 67;
    panel.services.push({ siid: 3, name: 'fan-control', description: 'Fan Control', actions: [], properties: [
      property(3, 1, 'fan-level', 'uint8', 1, { valueList: [
        { value: 0, description: 'Auto' },
        ...Array.from({ length: 7 }, (_, index) => ({ value: index + 1, description: 'Level' + (index + 1) })),
      ] }),
      property(3, 3, 'fan-level', 'uint8', 1, { valueRange: [1, 101, 1] }),
    ] });
  }

  const calls = [], events = [], operationMessages = [], runtimeErrors = [], blockedRequests = [];
  const writes = [], confirmations = [], waitingWrites = [], waitingReads = [];
  const callbacks = new Map(), listeners = new Map();
  let serial = 0, activeWrites = 0, maxActiveWrites = 0, acknowledgements = 0, readReplies = 0;
  const clone = value => structuredClone(value);
  const readUi = () => {
    const view = document.querySelector('.air-conditioner-content');
    const target = view?.querySelector('[data-property-name="target-temperature"]');
    const input = target?.querySelector('input');
    const fan = view?.querySelector('[data-property-name="fan-level"]');
    return {
      hero: view?.querySelector('.air-conditioner-temperature strong')?.textContent,
      text: view?.innerText,
      modeSummary: view?.querySelector('.air-conditioner-mode-summary')?.textContent ?? null,
      targetCaption: view?.querySelector('.air-conditioner-target-caption')?.textContent ?? null,
      temperatureRange: [...(view?.querySelectorAll('.air-temperature-bound') ?? [])].map(node => node.textContent),
      power: view?.querySelector('[data-property-name="on"][data-siid="7"]')?.getAttribute('aria-pressed'),
      off: view?.classList.contains('device-is-off'),
      features: Object.fromEntries(['eco', 'heater', 'sleep-mode', 'soft-wind', 'vertical-swing'].flatMap(name => {
        const node = view?.querySelector(`[data-property-name="${name}"][data-siid="7"]`);
        return node ? [[name, node.disabled]] : [];
      })),
      featureStates: Object.fromEntries(['eco', 'heater', 'sleep-mode', 'soft-wind', 'vertical-swing'].flatMap(name => {
        const node = view?.querySelector(`[data-property-name="${name}"][data-siid="7"]`);
        return node ? [[name, node.getAttribute('aria-checked')]] : [];
      })),
      featurePresence: Object.fromEntries(['eco', 'heater', 'sleep-mode', 'dryer', 'soft-wind', 'vertical-swing']
        .map(name => [name, !!view?.querySelector(`[data-property-name="${name}"][data-siid="7"]`)])),
      humidityDisabled: view?.querySelector('[data-property-name="target-humidity"] input')?.disabled,
      offDelayDisabled: view?.querySelector('[data-property-name="off-delay-time"][data-siid="7"]')?.disabled,
      delayLabel: view?.querySelector('[data-property-name="off-delay-time"] .air-conditioner-switch-copy > span')?.textContent ?? null,
      delayChecked: view?.querySelector('[data-property-name="off-delay-time"][data-siid="7"]')?.getAttribute('aria-checked') ?? null,
      temperature: input ? { value: input.value, min: input.min, max: input.max, step: input.step,
        disabled: input.disabled, valueText: input.getAttribute('aria-valuetext') } : null,
      fanCaption: fan?.querySelector('.native-slider-value')?.textContent ?? null,
      fanAutomatic: view?.querySelector('[data-property-name="fan-level"] .slider-automatic')?.getAttribute('aria-label') ?? null,
      fanAutomaticPressed: view?.querySelector('[data-property-name="fan-level"] .slider-automatic')?.getAttribute('aria-pressed') ?? null,
      fanAutomaticDisabled: view?.querySelector('[data-property-name="fan-level"] .slider-automatic')?.disabled ?? null,
      stepsDisabled: [...(target?.querySelectorAll('.air-temperature-step') ?? [])].map(button => button.disabled),
      trackCaption: target?.querySelector('.air-temperature-current')?.textContent ?? null,
      mode: [...(view?.querySelectorAll('[data-property-name="mode"] button[aria-pressed="true"]') ?? [])].map(button => button.textContent),
      fan: fan ? { text: fan.innerText, control: fan.dataset.control,
        selected: [...fan.querySelectorAll('button[aria-pressed="true"]')].map(button => button.textContent),
        input: fan.querySelector('input') ? { value: fan.querySelector('input').value,
          min: fan.querySelector('input').min, max: fan.querySelector('input').max,
          step: fan.querySelector('input').step, disabled: fan.querySelector('input').disabled } : null } : null,
    };
  };
  const capture = () => {
    const text = document.querySelector('.device-stage')?.innerText ?? '';
    if (/待确认|正在确认|操作成功|操作失败|设备状态尚未确认|离线控制回执不应显示/.test(text)) {
      if (!operationMessages.includes(text)) operationMessages.push(text);
    }
  };
  new MutationObserver(capture).observe(document, { subtree: true, childList: true, characterData: true });
  document.addEventListener('click', capture);
  window.addEventListener('error', event => runtimeErrors.push(event.message));
  window.addEventListener('unhandledrejection', event => runtimeErrors.push(String(event.reason?.message ?? event.reason)));

  // 除本地 Vite 资源外，浏览器请求均拒绝；所有 Tauri IPC 都在下方模拟。
  const allow = url => new URL(url, location.href).host === location.host;
  const refuse = url => { blockedRequests.push(String(url)); throw Error('离线测试禁止外部网络请求'); };
  const fetchLocal = window.fetch.bind(window);
  window.fetch = (input, options) => {
    const url = typeof input === 'string' || input instanceof URL ? input : input.url;
    return allow(url) ? fetchLocal(input, options) : Promise.reject(new Error((blockedRequests.push(String(url)), '离线测试禁止外部网络请求')));
  };
  const open = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function(method, url, ...args) {
    if (!allow(url)) refuse(url);
    return open.call(this, method, url, ...args);
  };
  const LocalWebSocket = window.WebSocket;
  window.WebSocket = class extends LocalWebSocket {
    constructor(url, protocols) { if (!allow(url)) refuse(url); super(url, protocols); }
  };
  window.isTauri = true;
  const fixtures = {
    session: { loggedIn: true, region: 'cn', userId: 'offline-ac-account' },
    account_profile: { displayName: '离线测试账号', avatarUrl: null, fetchedAt: 0 },
    list_homes: [{ id: homeId, name: '离线测试家庭', ownerId: 'offline-ac-account', shared: false,
      rooms: [{ id: 'offline-room', name: '客厅' }] }],
    select_home: snapshot, refresh_devices: snapshot,
    home_preferences: { cardSizes: {}, roomOrders: {}, hiddenDeviceIds: [], homeHiddenDeviceIds: [],
      monitor: { enabled: false, excludedDeviceIds: [] } },
    home_scenes: { homeId, generation, scenes: [] },
    home_cards: { homeId, generation, cards: [], statuses: [], presentations: [] },
    home_card_presentations: [], home_card_large_available: false,
    desktop_bootstrap: { reveal: true, startupMonitorTicket: null },
    desktop_resource_snapshot: { version: 1, revision: 1, visible: true },
    desktop_widget_support: { supported: false, enabledDisplays: 0, pins: [] },
    application_settings: { scope: 'offline-ac-account', autostart: false, mcpStatus: { state: 'stopped' },
      settings: { startupMonitor: false, startupHome: null, closeToTray: true, keepAwake: false,
        mcp: { enabled: false, localPort: 8765, excludedHomes: [] } },
      desktopOptions: { autoCheckUpdates: false, monitorSeparateWindow: false },
      update: { state: 'idle', revision: 0, currentVersion: 'fixture', supported: false } },
  };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
    transformCallback(callback) { callbacks.set(++serial, callback); return serial; },
    unregisterCallback(id) { callbacks.delete(id); },
    async invoke(command, args = {}) {
      calls.push({ command, args: clone(args) });
      if (command === 'plugin:event|listen') { listeners.set(args.event, args.handler); return args.handler; }
      if (command === 'plugin:event|unlisten') return null;
      if (command === 'plugins_action') return ['catalog', 'checkUpdates'].includes(args.action.type) ? [] : { installed: [], broken: [] };
      if (command === 'device_panel') return clone(panel);
      if (command === 'device_preview') return null;
      if (command === 'device_ui_resources') return { did, model, specType, instance: null, i18n: null, customConfig: null,
        route: { kind: 'standard' }, fetchedAt: 0, cacheState: 'fresh', diagnostics: [] };
      if (command === 'read_properties') {
        events.push({ type: 'read', observed: args.observed === true });
        if (missing) throw { kind: 'network', message: '离线状态刷新失败', retryable: true };
        return clone(panel);
      }
      if (command === 'set_property' || command === 'confirm_property') {
        const binding = `${args.siid}:${args.piid}`;
        if (args.did !== did || args.homeId !== homeId || args.generation !== generation
          || !['7:4', '7:8', '7:11', '7:13', '7:17', '7:19', '7:21', '7:22', '7:23', '7:25', '7:27', '7:29',
            '2:1', '2:2', '2:4', '2:7', '2:9', '2:10', '2:11', '2:18', '3:2', '3:3', '3:4', ...(ma2 ? ['3:1'] : [])].includes(binding)) {
          events.push({ type: 'invalid-write', command, args: clone(args) });
          throw { kind: 'permissionDenied', message: '离线测试拒绝错误的控制绑定', retryable: false };
        }
        if (command === 'confirm_property') {
          confirmations.push(clone(args));
          events.push({ type: 'confirm', binding, value: args.value });
          return new Promise(resolve => waitingReads.push(() => {
            readReplies++;
            resolve({ verified: false, message: '离线控制回执不应显示', panel: clone(panel) });
          }));
        }
        writes.push(clone(args));
        activeWrites++;
        maxActiveWrites = Math.max(maxActiveWrites, activeWrites);
        events.push({ type: 'submit', binding, value: args.value });
        return new Promise((resolve, reject) => waitingWrites.push(fail => {
          activeWrites--; acknowledgements++;
          events.push({ type: fail ? 'reject' : 'ack', binding, value: args.value });
          if (fail) reject({ kind: 'permissionDenied', message: '离线控制回执不应显示', retryable: false });
          else resolve({ verified: false, message: '离线控制回执不应显示', panel: clone(panel) });
        }));
      }
      if (Object.hasOwn(fixtures, command)) return clone(fixtures[command]);
      if (/^(run_action|home_card_control|switch_group_control|desktop_widget_control|miot_ask_assistant)$/.test(command)) {
        events.push({ type: 'invalid-write', command, args: clone(args) });
        throw { kind: 'permissionDenied', message: '离线测试拒绝非空调属性命令', retryable: false };
      }
      return null;
    },
  };
  window.airConditionerFixture = {
    caseName, readUi,
    releaseWrite(fail = false) {
      const next = waitingWrites.shift();
      if (!next) throw Error('没有等待中的模拟提交');
      next(fail);
    },
    releaseReads() { for (const resolve of waitingReads.splice(0)) resolve(); },
    snapshot: () => clone({ caseName, calls, events, writes, confirmations, operationMessages,
      runtimeErrors, blockedRequests, activeWrites, maxActiveWrites, acknowledgements, readReplies,
      pendingReads: waitingReads.length, confirmedPanel: panel }),
  };
}

async function nodeId(selector) {
  const { root } = await browser.call('DOM.getDocument', { depth: 0 });
  const { nodeId } = await browser.call('DOM.querySelector', { nodeId: root.nodeId, selector });
  assert.ok(nodeId, `缺少生产界面元素：${selector}`);
  return nodeId;
}
async function click(selector, allowDisabled = false) {
  await browser.call('DOM.scrollIntoViewIfNeeded', { nodeId: await nodeId(selector) });
  const point = await evaluate(`(() => {
    const node = document.querySelector(${JSON.stringify(selector)}), rect = node.getBoundingClientRect();
    const x = rect.x + rect.width / 2, y = rect.y + rect.height / 2, hit = document.elementFromPoint(x, y);
    return { x, y, disabled: node.disabled === true, visible: rect.width > 0 && rect.height > 0 && !!hit && node.contains(hit) };
  })()`);
  assert.ok(point.visible && (allowDisabled || !point.disabled), `控件不可操作：${selector}`);
  for (const type of ['mousePressed', 'mouseReleased']) {
    await browser.call('Input.dispatchMouseEvent', { type, x: point.x, y: point.y,
      button: 'left', buttons: type === 'mousePressed' ? 1 : 0, clickCount: 1 });
  }
}
async function screenshot(name) {
  const file = path.join(evidenceDir, `${name}.png`);
  const { data } = await browser.call('Page.captureScreenshot', { format: 'png' });
  await writeFile(file, Buffer.from(data, 'base64'));
  screenshots.push(file);
}
async function load(name) {
  await browser.call('Page.navigate', { url: `http://127.0.0.1:1421/?air-conditioner-case=${name}` });
  await until(browser, `window.airConditionerFixture?.caseName === ${JSON.stringify(name)} && !!document.querySelector('.home-screen [data-focus-key="device-offline-ac-device"]')`);
  await click('[data-focus-key="device-offline-ac-device"]');
  await until(browser, '!!document.querySelector(".page-air-conditioner .air-temperature-card input")');
  check(`${name}：从真实生产首页进入空调详情`, await evaluate(`location.pathname === '/' && !!document.querySelector('script[src*="/src/main-entry.ts"]')`));
}
async function runScenario(name, run) {
  try { await load(name); await run(); }
  catch (error) {
    errors.push({ scenario: name, message: error.stack ?? String(error) });
    if (checks.at(-1)?.passed !== false) checks.push({ name: `${name}：测试执行完成`, passed: false, details: error.message });
    await screenshot(`${name}-failure`).catch(() => {});
  } finally {
    const snapshot = await state().catch(() => null);
    scenarios.push({ name, snapshot });
    if (snapshot) {
      check(`${name}：只调用模拟空调绑定且不写插座继电器`, !snapshot.events.some(event => event.type === 'invalid-write'), snapshot.writes);
      check(`${name}：没有操作通知文案或未捕获的页面错误`, !snapshot.operationMessages.length && !snapshot.runtimeErrors.length,
        { messages: snapshot.operationMessages, errors: snapshot.runtimeErrors });
    }
  }
}

try {
  await browser.call('Page.enable');
  await browser.call('DOM.enable');
  await browser.call('Network.enable');
  await browser.call('Network.setBlockedURLs', { urls: ['https://*', 'wss://*'] });
  await browser.call('Emulation.setFocusEmulationEnabled', { enabled: true });
  await browser.call('Emulation.setDeviceMetricsOverride', { width: 1280, height: 1200, deviceScaleFactor: 1, mobile: false });
  const realAcSpec = JSON.parse(await readFile(path.resolve('src-tauri/src/fixtures/compatibility/air-conditioner--xiaomi.airc.1r04r1.json'), 'utf8'));
  await browser.call('Page.addScriptToEvaluateOnNewDocument', { source: `(${installFixture.toString()})(${JSON.stringify(realAcSpec)})` });

  // 环境准备完成，开始通过生产控件执行测试；模拟提交及回读由测试显式放行。
  await runScenario('normal', async () => {
    let view = await ui();
    check('关机时显示目标 22.5℃、模式制冷和室内 0℃', view.hero === '22.5' && view.modeSummary === '制冷'
      && /室内环境信息/.test(view.text) && /0/.test(view.text) && view.power === 'false', view);
    check('温度保留真实 16..31/0.5 范围，关机时禁用', view.temperature.min === '16' && view.temperature.max === '31'
      && view.temperature.step === '0.5' && view.temperature.disabled && view.stepsDisabled.every(Boolean), view.temperature);
    check('温度轨道标注设备真实上下限', JSON.stringify(view.temperatureRange) === JSON.stringify(['16℃', '31℃']), view.temperatureRange);
    check('模式展示 Auto 并跳过没有识别语义的 Mode7/Off', await evaluate(`${JSON.stringify([41, 67, 31, 5, 93])}.every(value => document.querySelector('[data-focus-key="choice-7-8-' + value + '"]')) && !document.querySelector('[data-focus-key="choice-7-8-77"],[data-focus-key="choice-7-8-88"]')`));
    check('模式按官方顺序排列且忽略未知和关闭项', await evaluate(`(() => {
      const labels = [...document.querySelectorAll('[data-property-name="mode"] .air-choice')].map(node => node.innerText.trim());
      return JSON.stringify(labels) === JSON.stringify(['制冷','除湿','风扇','制热','自动'])
        && !document.querySelector('[data-focus-key="choice-7-8-77"],[data-focus-key="choice-7-8-88"]');
    })()`));
    check('制冷模式保留模式、温度和风速，不显示辅热和柔风', await evaluate(`(() => {
      const card = document.querySelector('.air-conditioner-adjustment-card');
      const content = document.querySelector('.air-conditioner-content');
      return !!card && ['mode','target-temperature','fan-level'].every(name => card.querySelector('[data-property-name="' + name + '"]'))
        && !content.querySelector('[data-property-name="heater"]') && !content.querySelector('[data-property-name="soft-wind"]')
        && !content.querySelector('[data-property-name="dryer"]');
    })()`));
    check('室内读数卡保持被动，不生成无效导航入口', await evaluate(`(() => {
      const card = document.querySelector('.air-conditioner-indoor-card');
      return !!card && !card.matches('button,a,[tabindex]') && /温度\\(℃\\)/.test(card.innerText);
    })()`));
    check('Level1..5 使用共享档位滑块，Auto 保留独立选项', view.fan.control === 'Slider'
      && view.fan.input.min === '0' && view.fan.input.max === '4' && view.fan.input.step === '1'
      && view.fan.input.value === '0' && view.fan.input.disabled && view.fanAutomatic === '自动风', { fan: view.fan, automatic: view.fanAutomatic });
    check('节能、睡眠、上下扫风、目标湿度与延时开关按能力显示', await evaluate(`${JSON.stringify(['eco', 'sleep-mode', 'vertical-swing', 'target-humidity', 'off-delay-time'])}.every(name => document.querySelector('[data-property-name="' + name + '"][data-siid="7"]'))`), {text:view.text, markup:await evaluate(`document.querySelector('.air-conditioner-content').innerHTML`)});
    check('关机时延时打开显示且默认可操作，其他依赖功能保持禁用',
      view.delayLabel === '延时打开' && view.delayChecked === 'false'
        && Object.values(view.features).every(value => value === true) && view.humidityDisabled && !view.offDelayDisabled, view);
    await screenshot('normal-off');

    await click(power);
    const afterPowerClick = await state(), afterPowerUi = await ui();
    check('开机控件在提交回执到达前立即更新状态、温度可用性和延时文案', afterPowerClick.acknowledgements === 0
      && afterPowerClick.writes.length === 1 && afterPowerUi.power === 'true' && afterPowerUi.off === false
      && /关闭/.test(afterPowerUi.text) && !afterPowerUi.temperature.disabled
      && afterPowerUi.delayLabel === '延时关闭' && !afterPowerUi.offDelayDisabled
      && afterPowerUi.stepsDisabled.every(value => !value), { events: afterPowerClick.events, ui: afterPowerUi });
    await click(plus);
    check('加号立即按原始 0.5 步长显示 23℃并标注本地目标', (await ui()).hero === '23'
      && (await ui()).trackCaption === '23℃' && (await ui()).targetCaption === '目标温度');
    await click(minus);
    check('减号立即按原始 0.5 步长返回 22.5℃', (await ui()).hero === '22.5');
    await click(plus);
    await click(plus);
    await click(choice(8, 93));
    const fanInput = `${control('fan-level')} input`;
    await browser.call('DOM.focus', { nodeId: await nodeId(fanInput) });
    for (const type of ['keyDown', 'keyUp']) await browser.call('Input.dispatchKeyEvent', {
      type, key: 'ArrowRight', code: 'ArrowRight', windowsVirtualKeyCode: 39, nativeVirtualKeyCode: 39,
    });
    view = await ui();
    check('快速温度修改、Auto 与 2档在云端旧值下立即显示', view.hero === '23.5' && view.modeSummary === '自动'
      && view.fan.input.value === '1'
      && await evaluate(`document.querySelector('${choice(8, 93)}').getAttribute('aria-pressed') === 'true'`), view);
    let trace = await state();
    check('开机提交确认前，所有依赖修改留在共享队列', trace.writes.length === 1
      && trace.writes[0].siid === 7 && trace.writes[0].piid === 4 && trace.writes[0].value === true);
    await screenshot('normal-local-targets');

    for (const count of [2, 3, 4]) {
      await evaluate('airConditionerFixture.releaseWrite()');
      await until(browser, `airConditionerFixture.snapshot().writes.length === ${count}`);
    }
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().activeWrites === 0');
    trace = await state();
    const dependentWrites = trace.writes.slice(1).map(write => [write.siid, write.piid, write.value]).sort((a, b) => a[1] - b[1]);
    check('开机提交确认后发送三个依赖属性，未发送温度合并为最新目标', JSON.stringify(dependentWrites)
      === JSON.stringify([[7, 8, 93], [7, 11, 23.5], [7, 13, 4]]) && trace.maxActiveWrites === 1, trace.events);
    check('每次依赖提交都等到上一条提交确认，确认回读不占用提交队列',
      trace.events.filter(event => ['submit', 'ack'].includes(event.type)).map(event => event.type).join(',')
        === 'submit,ack,submit,ack,submit,ack,submit,ack');
    await until(browser, 'airConditionerFixture.snapshot().pendingReads > 0');
    check('依赖温度、模式和风速无需等待云端开机读回', (await ui()).hero === '23.5'
      && !(await ui()).temperature.disabled && (await state()).confirmedPanel.services[1].properties[0].value === false);
    await evaluate('airConditionerFixture.releaseReads()');
    await until(browser, 'airConditionerFixture.snapshot().readReplies > 0');
    check('延迟旧值回读不能覆盖最新目标和普通依赖控件', (await ui()).hero === '23.5' && !(await ui()).temperature.disabled
      && await evaluate(`document.querySelector('${choice(8, 93)}').getAttribute('aria-pressed') === 'true' && airConditionerFixture.readUi().fan.input.value === '1'`));

    await until(browser, 'airConditionerFixture.snapshot().pendingReads > 0');
    await evaluate('airConditionerFixture.releaseReads()');
    await until(browser, 'airConditionerFixture.snapshot().readReplies > 0');
    const automaticSelector = `${control('fan-level')} .slider-automatic`;
    const automatic = await evaluate(`[...document.querySelectorAll(${JSON.stringify(automaticSelector)})].map(node => ({label:node.getAttribute('aria-label'), pressed:node.getAttribute('aria-pressed'), disabled:node.disabled}))`);
    check('档位滑块提供可访问的圆形 A 自动风按钮', automatic.length === 1
      && automatic[0].label === '自动风' && automatic[0].pressed === 'false' && automatic[0].disabled === false,
    { automatic, markup: await evaluate(`document.querySelector('${control('fan-level')}').innerHTML`) });
    await evaluate(`document.querySelector(${JSON.stringify(automaticSelector)}).click()`);
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 5');
    check('风速 Auto 使用设备枚举原始 wire 值 0 并显示自动文案', (await state()).writes[4].piid === 13 && (await state()).writes[4].value === 0
      && (await ui()).fanAutomatic === '自动风' && (await ui()).fanAutomaticPressed === 'true'
      && (await ui()).fanCaption === '自动');
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().acknowledgements === 5');
    await click(plus);
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 6');
    await evaluate('airConditionerFixture.releaseWrite(true)');
    await until(browser, 'airConditionerFixture.readUi().hero === "22.5"');
    check('明确拒绝温度写入后静默恢复确认值，其他最新目标保留', (await state()).writes.length === 6 && (await ui()).power === 'true'
      && await evaluate(`document.querySelector('${choice(8, 93)}').getAttribute('aria-pressed') === 'true'`));
  });

  await runScenario('named', async () => {
    const view = await ui();
    const automatic = `${control('fan-level')} .slider-automatic`;
    check('命名档位风速使用共享滑块并显示圆形 A 自动风速', view.fan.control === 'Slider'
      && view.fan.input?.min === '0' && view.fan.input.max === '2' && view.fan.input.step === '1'
      && view.fan.input.value === '0' && view.fanCaption === '低速'
      && view.fanAutomatic === '自动风' && view.fanAutomaticDisabled === false, view);
    await screenshot('named-fan-slider');
    await click(automatic);
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 1');
    check('命名档位自动风写入设备发布的枚举值并显示自动文案',
      (await state()).writes[0].siid === 7 && (await state()).writes[0].piid === 13
      && (await state()).writes[0].value === 0 && (await ui()).fanAutomaticPressed === 'true'
      && (await ui()).fanCaption === '自动', { write: (await state()).writes[0], ui: await ui() });
  });

  await runScenario('off-delay', async () => {
    const view = await ui();
    check('关机时延时打开默认可操作且显示正确文案',
      view.delayLabel === '延时打开' && view.delayChecked === 'false' && !view.offDelayDisabled, view);
    await click(control('off-delay-time'));
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 1');
    const trace = await state(), after = await ui();
    check('关机时延时打开只写共享属性且不开启设备', trace.writes[0].siid === 7
      && trace.writes[0].piid === 29 && trace.writes[0].value === 30
      && after.power === 'false' && after.delayLabel === '延时打开' && after.delayChecked === 'true',
    { write: trace.writes[0], ui: after });
  });

  await runScenario('expanded', async () => {
    const enabled = await ui();
    const switchStates = await evaluate(`${JSON.stringify(['eco', 'heater', 'sleep-mode', 'vertical-swing'])}.every(name => {
      const control = document.querySelector('.page-air-conditioner [data-property-name="' + name + '"][data-siid="7"]');
      return control?.disabled === false && control.getAttribute('role') === 'switch'
        && control.getAttribute('aria-checked') === 'false';
    })`);
    check('制热模式下可见功能立即可操作且不显示干燥和柔风', enabled.power === 'true'
      && enabled.modeSummary === '制热' && enabled.featurePresence.dryer === false
      && enabled.featurePresence['soft-wind'] === false
      && Object.values(enabled.features).every(value => value === false)
      && Object.values(enabled.featureStates).every(value => value === 'false')
      && !enabled.humidityDisabled && !enabled.offDelayDisabled && switchStates, enabled);
    await screenshot('expanded-controls-enabled');
    await evaluate(`document.querySelector('.air-conditioner-function-card')?.scrollIntoView({ block: 'center' })`);
    await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
    await screenshot('expanded-feature-controls-enabled');
    await evaluate(`document.querySelector('.device-page-scroll')?.scrollTo(0, 0)`);
    const expandedWrites = [];
    for (const piid of [17, 19, 21, 23]) {
      await click(`button[data-piid="${piid}"]`);
      await until(browser, `airConditionerFixture.snapshot().writes.length === ${expandedWrites.length + 1}`);
      const write = (await state()).writes.at(-1);
      expandedWrites.push([write.siid, write.piid, write.value]);
      await evaluate('airConditionerFixture.releaseWrite()');
      await until(browser, `airConditionerFixture.snapshot().acknowledgements === ${expandedWrites.length}`);
    }
    check('节能、辅热、睡眠与上下摆风按真实 IID 提交', JSON.stringify(expandedWrites)
      === JSON.stringify([[7,17,true],[7,19,true],[7,21,true],[7,23,true]]), expandedWrites);
  });

  await runScenario('modes', async () => {
    const visibleLayout = () => evaluate(`(() => {
      const content = document.querySelector('.air-conditioner-content');
      const has = name => !!content.querySelector('[data-property-name="' + name + '"][data-siid="7"]');
      return {target:has('target-temperature'), fan:has('fan-level'), heater:has('heater'),
        eco:has('eco'), sleep:has('sleep-mode'), softWind:has('soft-wind'), dryer:has('dryer')};
    })()`);
    const expected = (value) => JSON.stringify(value);
    let layout = await visibleLayout();
    check('制冷模式隐藏辅热与柔风', expected(layout) === expected({target:true, fan:true, heater:false,
      eco:true, sleep:true, softWind:false, dryer:false}), layout);
    await click(choice(8, 67));
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 1');
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().activeWrites === 0');
    layout = await visibleLayout();
    check('制热模式恢复辅热但不显示柔风和干燥', expected(layout) === expected({target:true, fan:true, heater:true,
      eco:true, sleep:true, softWind:false, dryer:false}), layout);
    await click(choice(8, 5));
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 2');
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().activeWrites === 0');
    layout = await visibleLayout();
    check('除湿模式隐藏风速和辅热', expected(layout) === expected({target:true, fan:false, heater:false,
      eco:true, sleep:true, softWind:false, dryer:false}), layout);
    await click(choice(8, 31));
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 3');
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().activeWrites === 0');
    layout = await visibleLayout();
    check('风扇模式隐藏温度但保留风速', expected(layout) === expected({target:false, fan:true, heater:false,
      eco:true, sleep:true, softWind:false, dryer:false}), layout);
  });

  await runScenario('features', async () => {
    let view = await ui();
    check('开机时延时开关显示延时关闭', view.power === 'true' && view.delayLabel === '延时关闭', view);
    check('智能场景入口显示截图副文案', await evaluate(`
      !!document.querySelector('[data-air-feature="scenes"]') &&
      document.querySelector('[data-air-feature="scenes"]').innerText.includes('体验更多设备联动场景')`));
    await click(control('off-delay-time'));
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 1');
    check('开启延时写入共享属性的 30 分钟档位', (await state()).writes[0].piid === 29
      && (await state()).writes[0].value === 30 && (await ui()).delayChecked === 'true');
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().activeWrites === 0');
    await click(control('off-delay-time'));
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 2');
    check('关闭延时写回共享属性范围下限', (await state()).writes[1].piid === 29
      && (await state()).writes[1].value === 0 && (await ui()).delayChecked === 'false');
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().activeWrites === 0');

    await click('[data-air-feature="timer"]');
    await until(browser, '!!document.querySelector(".air-timer-dialog")');
    const timerDialog = await evaluate(`(() => {
      const dialog = document.querySelector('.air-timer-dialog');
      return {found: !!dialog, text: dialog?.textContent ?? null,
        addLabel: dialog?.querySelector('.air-feature-add')?.getAttribute('aria-label') ?? null};
    })()`);
    check('定时入口打开本地定时面板', timerDialog.found
      && timerDialog.text.includes('定时开关') && timerDialog.addLabel === '添加定时', timerDialog);
    await click('.air-timer-dialog .air-feature-add');
    await click('.air-timer-dialog .air-feature-sheet button:first-of-type');
    check('本地定点开关表单提供时间和重复选项', await evaluate(`(() => {
      const dialog = document.querySelector('.air-timer-dialog');
      return !!dialog && dialog.innerText.includes('定点开关设备')
        && dialog.innerText.includes('开关时间') && dialog.innerText.includes('重复');
    })()`));
    await click('.air-timer-dialog .air-feature-save');
    check('保存后本地定时列表显示新增项', await evaluate(`
      !!document.querySelector('.air-timer-dialog .air-feature-entry') &&
      document.querySelector('.air-timer-dialog').innerText.includes('定点')`));
    await click('.air-timer-dialog .air-feature-back');

    await click('[data-air-feature="scenes"]');
    check('智能场景入口打开本地联动面板', await evaluate(`
      !!document.querySelector('.air-scene-dialog') &&
      document.querySelector('.air-scene-dialog').innerText.includes('智能场景')`));
    await click('.air-scene-dialog .air-feature-back');

    await click('[data-air-feature="self-clean"]');
    check('自清洁入口打开本地面板', await evaluate(`
      !!document.querySelector('.air-clean-dialog') &&
      document.querySelector('.air-clean-dialog').innerText.includes('自清洁')`));
    await click('.air-clean-dialog .air-feature-save');
    check('自清洁开始后仅切换本地按钮', await evaluate(`
      document.querySelector('.air-clean-dialog').innerText.includes('停止')`));
    await click('.air-clean-dialog .air-feature-back');

    check('本地入口不发送设备或云端命令', (await state()).writes.length === 2
      && !(await state()).events.some(event => event.type === 'invalid-write'), await state());
  });

  await runScenario('off-presets-rejected', async () => {
    const view = await ui();
    check('拒绝场景从关机及关闭的节能状态开始', view.power === 'false' && view.featureStates.eco === 'false'
      && Object.values(view.features).every(value => value === true), view);
    await click(power);
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 1');
    await click(`${control('eco')}[data-siid="7"]`);
    const projected = await ui(), beforeRejection = await state();
    check('开机回执未到时节能立即投影，但仍等待开机提交', projected.power === 'true'
      && projected.featureStates.eco === 'true' && beforeRejection.writes.length === 1
      && beforeRejection.writes[0].piid === 4 && beforeRejection.acknowledgements === 0,
      { ui: projected, events: beforeRejection.events });
    await evaluate('airConditionerFixture.releaseWrite(true)');
    await until(browser, 'airConditionerFixture.readUi().power === "false" && airConditionerFixture.readUi().featureStates.eco === "false"');
    const rolledBack = await ui(), afterRejection = await state();
    check('开机被拒绝时节能投影静默级联回滚且没有发送节能命令', rolledBack.power === 'false'
      && rolledBack.featureStates.eco === 'false' && Object.values(rolledBack.features).every(value => value === true)
      && rolledBack.humidityDisabled && !rolledBack.offDelayDisabled && afterRejection.writes.length === 1
      && afterRejection.writes[0].piid === 4 && afterRejection.acknowledgements === 1,
      { ui: rolledBack, events: afterRejection.events });
  });

  await runScenario('off-presets', async () => {
    let view = await ui();
    check('关机时新增开关和湿度滑块禁用，延时打开保持可操作', view.power === 'false'
      && Object.values(view.features).every(value => value === true)
      && view.humidityDisabled && !view.offDelayDisabled, view);
    for (const name of Object.keys(view.features)) {
      await click(`${control(name)}[data-siid="7"]`, true);
    }
    check('关机时尝试切换新开关不会发送设备命令', (await state()).writes.length === 0);
    await click(power);
    view = await ui();
    check('本地开机投影在提交回执前立即启用可见功能', view.power === 'true'
      && Object.values(view.features).every(value => value === false)
      && !view.humidityDisabled && !view.offDelayDisabled && (await state()).acknowledgements === 0, view);
    await click(`${control('eco')}[data-siid="7"]`);
    view = await ui();
    check('开机回执未到时节能目标立即显示且提交仍排在开机之后', view.featureStates.eco === 'true'
      && (await state()).writes.length === 1 && (await state()).acknowledgements === 0, view);
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 2');
    check('开机提交确认后发送先前投影的节能操作', (await state()).writes[1].piid === 17
      && (await state()).writes[1].value === true);
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().acknowledgements === 2');
    await click(power);
    view = await ui();
    check('本地关机投影在同一帧禁用新增开关', view.power === 'false' && Object.values(view.features).every(value => value === true), view);
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().acknowledgements === 3');
  });

  await runScenario('missing', async () => {
    let view = await ui();
    check('缺读不伪造温度、室温或默认档位', view.hero === '—' && !/室内温度/.test(view.text)
      && view.mode.length === 0 && view.fan.selected.length === 0 && view.fan.input.disabled, view);
    check('已开机但目标缺读时仍保留禁用的真实温度范围，轨道不显示默认值', view.power === 'true'
      && view.temperature.disabled && view.temperature.min === '16' && view.temperature.max === '31'
      && view.temperature.step === '0.5' && view.stepsDisabled.every(Boolean) && view.trackCaption === null, view);
    check('开机读数缺失时新增开关仍禁用，不能借门控假造状态', Object.values(view.features).every(value => value === true)
      && view.humidityDisabled && view.offDelayDisabled, view);
    await screenshot('missing-readings');
    await click(plus, true);
    await click(choice(8, 93), true);
    check('缺读控件不能发出温度或模式写入', (await state()).writes.length === 0);
    await until(browser, 'airConditionerFixture.snapshot().events.some(event => event.type === "read")', 180);
    view = await ui();
    check('真实状态刷新读取失败后仍保持缺读和禁用，不伪造温度', view.hero === '—'
      && view.temperature.disabled && view.stepsDisabled.every(Boolean) && view.trackCaption === null
      && (await state()).writes.length === 0, view);
    await screenshot('missing-after-read-failure');
  });

  await runScenario('continuous', async () => {
    let view = await ui();
    check('连续风速使用共享 Slider，并保留真实 0..100/5 范围与 35 读数', view.fan.control === 'Slider'
      && view.fan.input?.min === '0' && view.fan.input.max === '100' && view.fan.input.step === '5'
      && view.fan.input.value === '35' && !view.fan.input.disabled, view.fan);
    await browser.call('DOM.focus', { nodeId: await nodeId(`${control('fan-level')} input`) });
    for (const type of ['keyDown', 'keyUp']) await browser.call('Input.dispatchKeyEvent', {
      type, key: 'ArrowRight', code: 'ArrowRight', windowsVirtualKeyCode: 39, nativeVirtualKeyCode: 39,
    });
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 1');
    view = await ui();
    check('连续风速交互即时更新值和说明并发送原始 IID 与步长', view.fan.input.value === '40' && /40/.test(view.fan.text)
      && (await state()).writes[0].siid === 7 && (await state()).writes[0].piid === 13 && (await state()).writes[0].value === 40, view.fan);
    await screenshot('continuous-local-target');
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().activeWrites === 0');
    check('连续风速收到旧值提交回执后仍显示本地目标', (await ui()).fan.input.value === '40' && /40/.test((await ui()).fan.text));
  });

  await load('layout');
  for (const theme of ['light', 'dark']) {
    await browser.call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: theme }] });
    for (const width of [480, 1280]) {
      for (const deviceScaleFactor of [1, 2]) {
        await browser.call('Emulation.setDeviceMetricsOverride', {
          width, height: 1000, deviceScaleFactor, mobile: false,
        });
        await until(browser, `document.documentElement.dataset.theme === ${JSON.stringify(theme)}`);
        await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
        const layout = await evaluate(`(() => {
          const content = document.querySelector('.air-conditioner-content');
          const mode = content?.querySelector('.air-conditioner-mode-control');
          const grid = mode?.querySelector('.air-choices');
          const choices = [...(grid?.querySelectorAll('.air-choice') ?? [])];
          const contentRect = content?.getBoundingClientRect();
          const gridRect = grid?.getBoundingClientRect();
          const cardRects = [...content.querySelectorAll(':scope > .device-card-stack > :is(.native-card,.air-conditioner-hero)')]
            .map(node => node.getBoundingClientRect());
          const rect = (selector, root = content) => root.querySelector(selector).getBoundingClientRect();
          const cx = box => (box.left + box.right) / 2;
          const cy = box => (box.top + box.bottom) / 2;
          const rows = [...content.querySelectorAll('.air-conditioner-feature-switch-row')];
          const icons = [cx(rect('.native-power')), ...rows.map(row => cx(rect('.icon', row)))];
          const labels = [rect('.detail-power-label').left, ...rows.map(row => rect('.air-conditioner-switch-copy > span', row).left)];
          const switches = [rect('.slider-automatic'), ...rows.map(row => rect('.ui-switch-track', row))];
          const inputs = [...content.querySelectorAll('.air-temperature-controls, .round-slider-track, .device-slider-card > .native-slider')]
            .map(node => node.getBoundingClientRect());
          const headings = [...content.querySelectorAll('.input-card-heading > strong, .air-conditioner-function-card > h3')];
          const spread = values => Math.max(...values) - Math.min(...values);
          const alignment = {
            cardEdges: spread(cardRects.map(box => box.left)) + spread(cardRects.map(box => box.right)),
            cardGaps: spread(cardRects.slice(1).map((box, i) => box.top - cardRects[i].bottom)),
            iconCenters: spread(icons), labelStarts: spread(labels), switchEnds: spread(switches.map(box => box.right)),
            rowHeights: spread([rect('.detail-power-card').height, ...rows.map(row => row.getBoundingClientRect().height)]),
            rowCenters: Math.max(...rows.map(row => spread([cy(rect('.icon', row)), cy(rect('.air-conditioner-switch-copy > span', row)), cy(rect('.ui-switch-track', row))]))),
            inputStarts: spread([...headings.map(node => node.getBoundingClientRect().left), ...inputs.map(box => box.left), gridRect.left]),
            inputEnds: spread([gridRect.right, ...inputs.map(box => box.right)]),
            inputHeights: spread(inputs.map(box => box.height)),
            bounds: Math.max(Math.abs(rect('.air-temperature-bound-min').left - rect('.air-temperature-track').left),
              Math.abs(rect('.air-temperature-bound-max').right - rect('.air-temperature-track').right)),
          };
          const choiceRects = choices.map(node => node.getBoundingClientRect());
          const columns = grid ? getComputedStyle(grid).gridTemplateColumns.trim().split(/\\s+/).filter(Boolean).length : 0;
          return {
            theme: document.documentElement.dataset.theme, width: innerWidth,
            deviceScaleFactor: ${deviceScaleFactor}, documentWidth: document.documentElement.scrollWidth,
            contentWidth: content?.clientWidth ?? 0, contentScrollWidth: content?.scrollWidth ?? 0,
            alignment, cards: cardRects.length, rows: rows.length, inputs: inputs.length, headings: headings.length,
            gridWidth: gridRect?.width ?? 0, columns, choiceCount: choices.length,
            cardsFit: !!contentRect && cardRects.every(rect => rect.left >= contentRect.left - 1 && rect.right <= contentRect.right + 1),
            choicesFit: !!gridRect && choiceRects.every(rect => rect.left >= gridRect.left - 1 && rect.right <= gridRect.right + 1),
            modePresent: !!mode && mode.getBoundingClientRect().width > 0,
          };
        })()`);
        const expectedColumns = layout.gridWidth >= 310 ? 5 : 4;
        check(`${theme} ${width}px @${deviceScaleFactor}x：卡片、五项模式和页面不横向溢出`,
          layout.theme === theme && layout.width === width && layout.deviceScaleFactor === deviceScaleFactor
            && layout.documentWidth <= width + 1 && layout.contentScrollWidth <= layout.contentWidth + 1
            && layout.cardsFit && layout.choicesFit && layout.modePresent && layout.choiceCount === 5
            && layout.columns === expectedColumns,
          { ...layout, expectedColumns });
        check(`${theme} ${width}px @${deviceScaleFactor}x：卡片边缘、行图标与文字、开关及输入轨道对齐`,
          layout.cards === 10 && layout.rows === 3 && layout.inputs === 3 && layout.headings === 4
            && Object.values(layout.alignment).every(delta => Number.isFinite(delta) && delta <= 1), layout);
        await screenshot(`layout-${theme}-${width}-scale-${deviceScaleFactor}`);
      }
      if (width === 480) {
        await browser.call('Emulation.setDeviceMetricsOverride', {
          width, height: 1000, deviceScaleFactor: 1, mobile: false,
        });
        for (const [name, selector] of [
          ['features', '.air-conditioner-function-card'],
          ['off-delay', '[data-property-name="off-delay-time"]'],
        ]) {
          await evaluate(`document.querySelector(${JSON.stringify(selector)})?.scrollIntoView({ block: 'center' })`);
          await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
          const visible = await evaluate(`(() => {
            const target = document.querySelector(${JSON.stringify(selector)});
            const rect = target?.getBoundingClientRect();
            return !!rect && rect.width > 0 && rect.top >= 0 && rect.bottom <= innerHeight
              && document.documentElement.scrollWidth <= innerWidth + 1;
          })()`);
          check(`${theme} 480px：${name}区域滚动后完整显示`, visible);
          await screenshot(`layout-${theme}-480-${name}`);
        }
        await evaluate(`document.querySelector('.device-page-scroll')?.scrollTo(0, 0)`);
      }
    }
  }

  await runScenario('vendor-speed', async () => {
    const view = await ui();
    check('未知风速描述仍显示滑杆且不伪造自动风速',
      view.fan?.control === 'Slider' && view.fan.input?.max === '2' && view.fan.input?.value === '1'
        && view.fanAutomatic === null, { fan: view.fan, automatic: view.fanAutomatic });
    await evaluate(`document.querySelector('.page-air-conditioner [data-property-name="fan-level"]')?.scrollIntoView({ block: 'center' })`);
    await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
    await screenshot('vendor-speed-fan');
  });

  await runScenario('short-speed', async () => {
    const view = await ui();
    check('中文短风速枚举显示风速滑动杆与 A 自动风速',
      view.fan?.control === 'Slider' && view.fan.input?.max === '4' && view.fan.input?.value === '1'
        && view.fanCaption === '低速' && view.fanAutomatic === '自动风' && view.fanAutomaticDisabled === false,
      { fan: view.fan, caption: view.fanCaption, automatic: view.fanAutomatic });
    await evaluate(`document.querySelector('.page-air-conditioner [data-property-name="fan-level"]')?.scrollIntoView({ block: 'center' })`);
    await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
    await screenshot('short-speed-fan');
  });

  await browser.call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }] });
  await browser.call('Emulation.setDeviceMetricsOverride', { width: 500, height: 680, deviceScaleFactor: 1, mobile: false });
  await runScenario('ma2', async () => {
    const view = await ui();
    check('MA2 同名属性分别提供 1–100% 滑杆及圆形 A', view.fan?.input?.min === '1'
      && view.fan.input.max === '100' && view.fanCaption === '1%' && view.fanAutomaticPressed === 'false', view.fan);
    const fan = control('fan-level') + '[data-siid="3"][data-piid="3"]';
    const automatic = fan + ' .slider-automatic';
    await browser.call('DOM.scrollIntoViewIfNeeded', { nodeId: await nodeId(automatic) });
    await screenshot('ma2-manual-fan');
    await click(automatic);
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 1');
    check('MA2 A 按钮写入 3.1 自动枚举并立即更新显示', (await state()).writes[0].piid === 1
      && (await state()).writes[0].value === 0 && (await ui()).fanCaption === '自动');
    await click(fan + ' input');
    await until(browser, 'airConditionerFixture.readUi().fanAutomaticPressed === "false"');
    check('MA2 手动风速立即取消自动选中并等候提交回执', (await state()).writes.length === 1);
    await evaluate('airConditionerFixture.releaseWrite()');
    await until(browser, 'airConditionerFixture.snapshot().writes.length === 2');
    check('MA2 手动风速提交到独立的 3.3', (await state()).writes[1].piid === 3 && (await state()).writes[1].value > 1);
    await evaluate('airConditionerFixture.releaseWrite(true); airConditionerFixture.releaseReads()');
    await screenshot('ma2-automatic-fan');
  });
  await browser.call('Emulation.setDeviceMetricsOverride', { width: 1280, height: 1200, deviceScaleFactor: 1, mobile: false });

  await runScenario('real-1r04r1', async () => {
    const visible = await evaluate(`(() => {
      const card = document.querySelector('.air-conditioner-adjustment-card');
      const names = [...(card?.querySelectorAll('[data-property-name]') ?? [])].map(node => node.dataset.propertyName);
      const fan = document.querySelector('.page-air-conditioner [data-property-name="fan-level"][data-siid="3"]');
      return { names, text: card?.innerText ?? '', fan: !!fan,
        mode: document.querySelector('.air-conditioner-mode-summary')?.textContent ?? null };
    })()`);
    check('真实 1r04r1 制热面板仍显示独立 fan-control 风速',
      visible.fan && visible.names.includes('fan-level') && /风速/.test(visible.text), visible);
    await evaluate(`document.querySelector('.page-air-conditioner [data-property-name="fan-level"]')?.scrollIntoView({ block: 'center' })`);
    await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
    await screenshot('real-1r04r1-fan');
  });
} catch (error) {
  errors.push({ message: error.stack ?? String(error) });
  checks.push({ name: '离线空调回归完整执行', passed: false, details: error.message });
} finally {
  await writeFile(resultPath, JSON.stringify({ mockOnly: true, deviceWrites: 0, checks, errors, scenarios, screenshots,
    nativeMouseVerified: false,
    limitations: ['普通空调详情没有手动刷新入口；本脚本验证真实定时状态刷新读取失败后的缺读禁用。',
      '浏览器模拟不验证 Rust 后端的核心属性隔离读取，也不替代原生 Windows 鼠标验收。'] }, null, 2));
  browser.close();
}
console.log(JSON.stringify({ report: resultPath, mockOnly: true, deviceWrites: 0,
  checks: checks.length, passed: checks.filter(item => item.passed).length }));
if (errors.length || checks.some(item => !item.passed)) process.exitCode = 1;
