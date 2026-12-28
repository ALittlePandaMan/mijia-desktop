// Offline UI fixture: every IPC is mocked; device and assistant execution are denied.
import '../src/style.css';
import '../src/theme.css';
import '../src/ui/app-font.css';
import thermometer from '../website/public/devices/thermo.png?inline';
import type { Device, DevicePanel, Home } from '../src/types';
import { ApplicationSettingsController } from '../src/ui/application-settings';
import {
  settingsPage,
  createSettingsViewState,
  captureSettingsView,
  restoreSettingsView,
  type SettingsCategory,
} from '../src/ui/settings-page';
import type { DesktopGridSettings } from '../src/desktop-widgets';
import { projectPreferences, type LocalPreferences } from '../src/local-preferences';

const params = new URLSearchParams(location.search);
const root = document.querySelector<HTMLElement>('#app')!;
const view = createSettingsViewState((params.get('category') ?? 'mcp') as SettingsCategory);
const calls: { command: string; args: any }[] = [];
let auth = params.get('auth') ?? 'authorized';
let failSave = false;
let qrCount = 0;
let clipboard = '';
let delay = 30;

const homes: Home[] = [
  {
    id: 'mock-one',
    name: '我的家',
    ownerId: 'mock-account',
    shared: false,
    rooms: [
      { id: 'r1', name: '客厅' },
      { id: 'r2', name: '卧室' },
    ],
  },
  {
    id: 'mock-two',
    name: '父母家',
    ownerId: 'mock-owner',
    shared: true,
    rooms: [{ id: 'r3', name: '客厅' }],
  },
  { id: 'mock-three', name: '办公室', ownerId: 'mock-account', shared: false, rooms: [] },
  { id: '@shared', name: '共享设备', ownerId: '', shared: true, rooms: [], virtualShared: true },
];
if (params.has('manyRooms')) {
  homes[0].rooms.push(...Array.from({ length: 16 }, (_, n) => ({ id: `room-${n}`, name: `房间 ${n + 1}` })));
}

const ordinaryDevice: Device = {
  did: 'mock-light',
  name: '客厅灯',
  online: true,
  model: 'fixture.light.mock',
  roomId: 'r1',
  roomName: '客厅',
  icon: 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7',
  specType: 'urn:miot-spec-v2:device:light:0000A001:fixture-mock:1',
};
const ordinaryPanel: DevicePanel = {
  did: ordinaryDevice.did,
  model: ordinaryDevice.model,
  specType: ordinaryDevice.specType,
  services: [
    {
      siid: 2,
      name: 'light',
      description: '灯',
      actions: [],
      properties: [
        { siid: 2, piid: 1, name: 'on', description: '开关', format: 'bool', access: ['read', 'write'], value: true },
      ],
    },
  ],
};

const displays: DesktopGridSettings = {
  supported: true,
  displays: [
    {
      id: 'one',
      name: '显示器 1 · 主屏幕',
      primary: true,
      width: 2560,
      height: 1440,
      scale: 1.25,
      enabled: true,
      padding: { top: 16, right: 24, bottom: 80, left: 24 },
      preset: '6x4',
      available: ['6x4', '8x6'],
    },
    {
      id: 'two',
      name: '显示器 2 · 竖屏',
      primary: false,
      width: 1080,
      height: 1920,
      scale: 1,
      enabled: false,
      padding: { top: 0, right: 0, bottom: 0, left: 0 },
      preset: '6x4',
      available: ['6x4'],
    },
  ],
};

const status = () => ({
  state: auth,
  expiresAt: auth === 'authorized' ? 1893456000 : null,
  authorizationGeneration: 1,
  regionSupported: auth !== 'assistantRegionUnsupported',
  scopeGuarantee: 'householdDelegationUnverified',
  simpleAvailable: auth === 'authorized',
  complexAvailable: auth === 'authorized',
  unavailableReason: '',
  clientIdentity: 'mock',
  skillVersion: 'mock-v1',
  ssoAvailable: !['authorizationRequired', 'disabled'].includes(auth),
  reverifyRequired: auth === 'authorizationRequired',
  autoReconnect: auth !== 'disabled',
});

const qr =
  'data:image/svg+xml,' +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><rect width="200" height="200" fill="white"/><text x="20" y="100">MOCK QR ONLY</text></svg>'
  );

let callbackId = 0;
const callbacks = new Map<number, (event: unknown) => void>();
const listeners = new Map<string, number>();
let route: { mode: string; address?: string; username?: string; hasPassword?: boolean } = { mode: 'system' };
let routeFailure: string | undefined;
const notice = { scope: 'mock', revision: 0, settings: { enabled: false, background: false, private: false, rules: [] } };
let noticeHome = 0;
const noticeHomes = Array.from({ length: 5 }, (_, h) => ({
  id: 'h' + h,
  name: ['11楼', '9楼', '办公室', '公寓', '工作室'][h],
  devices: Array.from({ length: 11 }, (_, i) => ({
    id: 'd' + h + '-' + i,
    name: i === 0 ? '客厅温湿度计' : i === 1 ? '玄关门铃' : '门窗传感器 ' + i,
    artwork:
      i === 0
        ? { model: 'fixture.sensor', productIcon: thermometer }
        : i === 1
          ? { model: 'fixture.camera.ring' }
          : { model: 'fixture.magnet' },
    roomId: i === 0 ? 'r1' : i === 10 ? '' : i % 2 ? 'r2' : 'r4',
    room: i === 0 ? '客厅' : i === 10 ? '未分配' : i % 2 ? '玄关' : '书房',
    signals:
      i === 0
        ? [
            { id: 'temp', label: '温度', unit: '°C', range: [-30, 60], low: null, high: null },
            { id: 'battery', label: '低电量', unit: '%', range: [0, 100], low: 10, high: null },
          ]
        : [{ id: 'ring', label: i === 1 ? '有人按响门铃' : '门窗已打开', unit: '', range: null, low: null, high: null }],
  })),
}));

const invoke = async (command: string, args: any = {}) => {
  const recorded = structuredClone(args);
  if (command === 'save_network_settings' && recorded.settings?.mode === 'custom') {
    recorded.settings.hasInput = !!recorded.settings.password;
    delete recorded.settings.password;
  }
  calls.push({ command, args: recorded });
  await new Promise((resolve) => setTimeout(resolve, delay));
  switch (command) {
    case 'plugin:device-notifications|settings':
      return structuredClone(notice);
    case 'plugin:device-notifications|status':
      return 'connected';
    case 'plugin:device-notifications|catalog': {
      if (args.account !== notice.scope) throw Error('stale');
      const home = structuredClone(noticeHomes.find((_, i) => args.homeId === 'home-' + i));
      if (!home) throw Error('unknown home');
      if (home.id === 'h2') {
        home.devices = [
          {
            id: 'y2',
            name: '小白智能摄像机 云台版Y2',
            roomId: 'r1',
            room: '宿舍',
            artwork: { model: 'chuangmi.camera.046b02' },
            signals: [
              ['7.1.event', '画面移动'],
              ['7.2.event', '检测到人形'],
              ['8.1.alert', '有人进入围栏'],
              ['8.2.alert', '有人离开围栏'],
              ['8.3.alert', '有人穿越围栏'],
              ['8.4.alert', '检测到越界'],
            ].map(([id, label]) => ({ id, label, unit: '', range: null, low: null, high: null })),
          },
        ];
      }
      if (home.id === 'h4') home.devices = [];
      home.devices.push({ id: 'lamp', name: '测试台灯', roomId: 'r3', room: '书房', signals: [] });
      return { homes: [home], incomplete: false };
    }
    case 'plugin:device-notifications|save':
      if (args.revision !== notice.revision || args.account !== notice.scope) throw Error('stale');
      notice.revision++;
      notice.settings = structuredClone(args.preferences);
      return structuredClone(notice);
    case 'plugin:event|listen':
      listeners.set(args.event, args.handler);
      return args.handler;
    case 'plugin:event|unlisten':
      return null;
    case 'session':
      return { loggedIn: !params.has('loggedOut'), region: 'cn', userId: 'mock-account' };
    case 'list_homes':
      return homes;
    case 'open_app_project':
      if (args.page === 'github') return;
      throw Error('Unknown project link');
    case 'select_home':
    case 'refresh_devices':
      return {
        homeId: args.homeId,
        generation: 1,
        devices: params.has('ordinaryDevice') && args.homeId === 'mock-one' ? [ordinaryDevice] : [],
      };
    case 'device_panel':
    case 'read_properties':
      if (params.has('ordinaryDevice') && args.homeId === 'mock-one' && args.did === ordinaryDevice.did) {
        return structuredClone(ordinaryPanel);
      }
      throw Error('Unknown mock device');
    case 'device_ui_resources':
      if (params.has('ordinaryDevice') && args.homeId === 'mock-one' && args.did === ordinaryDevice.did) {
        return {
          did: ordinaryDevice.did,
          model: ordinaryDevice.model,
          specType: ordinaryDevice.specType,
          instance: null,
          i18n: null,
          customConfig: null,
          route: { kind: 'standard' },
          fetchedAt: 0,
          cacheState: 'missing',
          diagnostics: [],
        };
      }
      throw Error('Unknown mock device');
    case 'home_preferences':
    case 'change_home_preferences': {
      const key = 'mijia.fixture.home-preferences.' + args.homeId;
      const stored = JSON.parse(sessionStorage.getItem(key) ?? 'null') as LocalPreferences | null;
      if (command === 'home_preferences') return stored ?? preferences;
      const next = projectPreferences(stored ?? preferences, args.change);
      sessionStorage.setItem(key, JSON.stringify(next));
      return next;
    }
    case 'home_scenes':
      return { homeId: args.homeId, generation: 1, scenes: [] };
    case 'home_cards':
      return { homeId: args.homeId, generation: 1, cards: [], statuses: [] };
    case 'account_profile':
      return { displayName: '模拟', avatarUrl: null, fetchedAt: 0 };
    case 'desktop_resource_snapshot':
      return { version: 1, revision: 1, visible: true };
    case 'desktop_widget_support':
      return { supported: false, enabledDisplays: 0, pins: [] };
    case 'app_update_result':
    case 'desktop_frontend_idle':
    case 'detached_monitor_status':
      return null;
    case 'plugin_v3_list':
      return [];
    case 'plugin_v3_cards_sync':
      return { reset: true, revision: 0, deltas: [], cards: [] };
    case 'network_settings':
    case 'save_network_settings': {
      if (routeFailure && routeFailure !== 'notificationRoute') {
        const kind = routeFailure;
        routeFailure = undefined;
        throw { kind };
      }
      if (command === 'network_settings') return structuredClone(route);
      const { mode, address, username, password, keepPassword } = args.settings;
      route = mode === 'custom' ? { mode, address, username, hasPassword: !!password || !!keepPassword } : { mode };
      if (routeFailure === 'notificationRoute') {
        routeFailure = undefined;
        throw { kind: 'notificationRoute' };
      }
      return structuredClone(route);
    }
    case 'application_settings':
      return structuredClone(storedData);
    case 'start_app_update':
      return {
        ...controller.data!.update,
        revision: controller.data!.update.revision + 1,
        state: 'downloading',
        downloadedBytes: 1048576,
        totalBytes: 2097152,
        message: '正在下载更新…',
      };
    case 'change_application_settings':
      if (failSave) {
        failSave = false;
        throw { message: '模拟保存失败' };
      }
      storedData.settings = structuredClone(args.value);
      if (typeof args.autostart === 'boolean') storedData.autostart = args.autostart;
      return structuredClone(storedData);
    case 'change_desktop_option':
      if (args.option === 'silentAutostart') {
        storedData.desktopOptions.silentAutostart = args.enabled;
        return structuredClone(storedData);
      }
      throw Error('Mock denied desktop option');
    case 'assistant_status':
      if (args.refresh) auth = 'authorized';
      return status();
    case 'start_assistant_authorization':
      qrCount++;
      return { attemptId: 'mock-only', qrDataUrl: qr, expiresAt: Math.floor(Date.now() / 1000) + 180 };
    case 'poll_assistant_authorization':
      return { status: 'pending', authorization: status() };
    case 'cancel_assistant_authorization':
      return;
    case 'revoke_assistant_authorization':
      auth = 'disabled';
      return;
    case 'mcp_connection_config':
      return JSON.stringify({
        mcpServers: {
          mijia: {
            url: `http://127.0.0.1:${storedData.settings.mcp.localPort}/mcp`,
            headers: { Authorization: 'Bearer mock-only' },
          },
        },
      });
    case 'mcp_rotate_key':
      return structuredClone(storedData);
    case 'desktop_widget_grids': {
      const activated = args.enabled === true && displays.displays.some((d) => d.id === args.monitor && !d.enabled);
      if (args.monitor) {
        if (failSave) {
          failSave = false;
          throw { message: '留白过大，已保留原设置' };
        }
        const screen = displays.displays.find((s) => s.id === args.monitor);
        if (screen) {
          for (const key of ['enabled', 'padding', 'preset'] as const) {
            if (args[key] !== undefined) (screen as any)[key] = structuredClone(args[key]);
          }
        }
      }
      return { ...structuredClone(displays), emptyEnabledMonitorId: activated ? args.monitor : undefined };
    }
    default:
      throw Error('Mock denied unsupported command: ' + command);
  }
};

(window as any).isTauri = true;
(window as any).__TAURI_INTERNALS__ = {
  invoke,
  metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
  transformCallback(fn: (event: unknown) => void) {
    callbacks.set(++callbackId, fn);
    return callbackId;
  },
  unregisterCallback(id: number) {
    callbacks.delete(id);
  },
};
Object.defineProperty(navigator, 'clipboard', {
  configurable: true,
  value: {
    writeText: async (text: string) => {
      clipboard = text;
    },
  },
});

const controller = new ApplicationSettingsController(() => render());
controller.data = {
  settings: {
    version: 1,
    startupMonitor: false,
    startupHome: null,
    closeToTray: true,
    keepAwake: false,
    mcp: { enabled: true, localPort: 8765, excludedHomes: [{ scope: 'mock-account', homeId: 'mock-three' }] },
  },
  desktopOptions: { autoCheckUpdates: false, monitorSeparateWindow: false },
  autostart: false,
  scope: params.has('loggedOut') ? null : 'mock-account',
  mcpStatus: { state: 'running' },
  update: {
    revision: 1,
    state: 'idle',
    currentVersion: '1.0.0',
    latestVersion: null,
    notes: null,
    checkedAt: null,
    downloadedBytes: 0,
    totalBytes: null,
    message: '',
    packageKind: 'portable',
    supported: false,
    canInstall: false,
    canDownload: false,
  },
};
const storedData = structuredClone(controller.data);
const preferences: LocalPreferences = {
  hideOffline: true,
  dragLocked: false,
  splitSwitches: false,
  hiddenDeviceIds: [],
  homeHiddenDeviceIds: [],
  roomOrders: { r1: ['mock-device'] },
};

function render() {
  captureSettingsView(root, view);
  root.replaceChildren(
    settingsPage({
      homeAvailable: !!controller.data?.scope,
      notificationHomeId: 'home-' + noticeHome,
      homeName: noticeHomes[noticeHome].name,
      devices: [],
      preferences,
      loading: false,
      pending: false,
      view,
      changed: render,
      back() {},
      retry() {},
      change() {},
      artwork() {
        return document.createElement('span');
      },
      application: { card: (category, panel) => controller.card(category, panel, homes, 'mock-one') },
    })
  );
  restoreSettingsView(root, view);
}

(window as any).settingsFixture = {
  calls,
  controller,
  view,
  displays,
  homes,
  render,
  get qrCount() {
    return qrCount;
  },
  get clipboard() {
    return clipboard;
  },
  failNextSave() {
    failSave = true;
  },
  failNextRoute(kind = 'storage') {
    routeFailure = kind;
  },
  setDelay(value: number) {
    delay = value;
  },
  select(category: SettingsCategory) {
    captureSettingsView(root, view);
    view.category = category;
    view.focusKey = `settings-nav-${category}`;
    render();
  },
  async setAuth(value: string) {
    auth = value;
    await (controller as any).assistant.load();
  },
  loggedOut(value = true) {
    storedData.scope = controller.data!.scope = value ? null : 'mock-account';
    render();
  },
  switchHome(index: number) {
    noticeHome = index;
    render();
  },
};
if (params.get('theme') === 'dark') document.documentElement.dataset.theme = 'dark';
render();
