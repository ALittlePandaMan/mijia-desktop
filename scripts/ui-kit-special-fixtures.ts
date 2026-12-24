import { element } from '../src/ui/dom';
import { fixtureDevice, fixturePage, fixtureProperty, noAction } from './ui-kit-fixture';
import { laundrySample, washerConfigSample } from '../src/fixtures/laundry-sample';
import { washerPrograms } from '../src/washer';
import { washerPage } from '../src/ui/washer-page';
import { washerRuntimeFrame } from '../src/ui/washer-runtime-page';
import { cookingPage } from '../src/ui/cooking-page';
import { renderControl } from '../src/ui/controls';
import { disposerPanel, purifierPanel, statusPanel } from './ui-kit-panel-data';
import { purifierPage } from '../src/ui/purifier-page';
import { dispenserPage, dispenserTemperaturePage } from '../src/ui/dispenser-page';
import { scalePage } from '../src/ui/scale-page';
import { ScaleHistoryState, type ScaleMeasurement } from '../src/scale-history';
import { RouterState } from '../src/router';
import { routerPage } from '../src/ui/router-page';
import { vacuumPage } from '../src/ui/vacuum-page';
import { VacuumMapViewport } from '../src/vacuum-map-view';
import { DoorbellState } from '../src/doorbell';
import { doorbellPage } from '../src/ui/doorbell-page';
import { remoteControlPage } from '../src/ui/remote-control-page';
import { energyEntrance } from '../src/ui/energy-page';
import { dateKey } from '../src/history';
import type { EnergyReport, RouterReport } from '../src/types';

const art = () => element('span', 'device-artwork');

export const washing = {
  washer() {
    const device = fixtureDevice('洗衣机', 'washer', 'midjd8.washer.42');
    const panel = laundrySample('washer', device.did);
    const report = washerConfigSample(device.did);
    return washerPage({ device, panel, report, programs: washerPrograms(report, panel), view: 'home', loading: false,
      back: noAction, home: noAction, more: noAction, select: noAction, change: noAction, refresh: noAction,
      commands: {} as Parameters<typeof washerPage>[0]['commands'], start: noAction, confirm: noAction });
  },
  dryer() {
    return washerRuntimeFrame({ title: '干衣机', kind: 'dryer', back: noAction }).stage;
  },
  cooker() {
    const device = fixtureDevice('电饭煲', 'cooker');
    const power = fixtureProperty(2, 1, 'on', true);
    const mode = { ...fixtureProperty(2, 2, 'cook-mode', 0), valueList: [{ value: 0, description: 'Quick Cook' }, { value: 1, description: 'Rice' }] };
    return cookingPage({ device, panel: statusPanel(device, 'cooker', [power, mode]), category: 'cooker', view: undefined,
      select: noAction, execute: noAction, busy: false, animationOwner: {}, back: noAction, editor: {}, changed: noAction,
      write: noAction, control: node => renderControl(node, { device, busy: false, write: noAction, error: noAction }) });
  },
};

export const water = {
  purifier() {
    const device = fixtureDevice('净水器', 'water-purifier');
    return purifierPage({ device, panel: purifierPanel(device), back: noAction });
  },
  softener() {
    const device = fixtureDevice('软水机', 'water-softener');
    return purifierPage({ device, panel: statusPanel(device, 'water-softener', [fixtureProperty(2, 1, 'water-hardness', 124, 'ppm')]), back: noAction, softener: true });
  },
  dispenser() {
    const device = fixtureDevice('管线机', 'water-dispenser');
    return dispenserTemperaturePage(device, statusPanel(device, 'water-dispenser', [fixtureProperty(2, 1, 'target-temperature', 45, 'celsius')]), noAction);
  },
  'dispenser-cups'() {
    const device = fixtureDevice('管线机', 'water-dispenser');
    return dispenserPage({ device, panel: disposerPanel(device), view: { page: 'cups', modeId: 5, volumes: [150, 250] },
      commands: { blocked: false, opening: { showing: false } } as Parameters<typeof dispenserPage>[0]['commands'],
      cached: false, busy: false, artwork: art, back: noAction, navigate: noAction, changed: noAction,
      change: async () => true, refresh: noAction, compatibility: noAction });
  },
};

export const special = {
  scale() {
    const state = new ScaleHistoryState(async () => { throw Error('Offline scale fixture has a fixed report'); }, noAction, noAction);
    state.view = 'report';
    state.reportRecord = { key: 'sample', timeMs: 1_790_000_000_000, weight: 64.5,
      metrics: { bmi: 22.5, bodyFat: 22, water: 56, visceralFat: 4 } } as ScaleMeasurement;
    return scalePage(fixtureDevice('米家体脂秤', 'scale'), state, art, noAction);
  },
  router() {
    const device = fixtureDevice('路由器', 'router', 'xiaomi.router.cr5508');
    const report: RouterReport = {did:device.did, model:device.model, fetchedAt:0, network:'ok',
      upload:{value:1280000, unit:'B/s'}, download:{value:9302000, unit:'B/s'}, wifi7:true};
    const state = new RouterState(async () => report, noAction, noAction);
    state.report = report;
    return routerPage({ device, state, back: noAction });
  },
  vacuum() {
    const device = fixtureDevice('扫地机', 'vacuum');
    return vacuumPage({ device, back: noAction, mapSupported: false, state: {
      report: { did: device.did, model: device.model, baseline: 'sample', status: 2, battery: 78, mode: 0, suction: 1, water: -5,
        inStation: false, cleaning: false, paused: false, washStation: 0, dustStatus: 0, dustEnable: 1, childLock: false },
      loading: false, pending: false, stationOpen: false, manualOpen: false, manualWater: 10, viewport: new VacuumMapViewport(),
      redraw: noAction, read: async () => {}, change: async () => {}, showStation: noAction, showManual: noAction, setManualWater: noAction,
    } });
  },
  doorbell() {
    const state = new DoorbellState(async () => { throw Error('Offline doorbell fixture has a fixed report'); }, noAction, noAction);
    state.report = { date: state.date, complete: true, retentionDays: 31, availableFrom: null, playbackAvailable: true, reason: '',
      events: [{ id: 'bell', time: 1_790_000_000, kind: '有人按门铃', type: 'Bell', duration: 15 }] };
    return doorbellPage({ device: fixtureDevice('智能门铃', 'doorbell'), state, back: noAction, live: noAction });
  },
  remote() {
    return remoteControlPage({ device: fixtureDevice('红外遥控器', 'television'), template: 'television', back: noAction,
      keys: { power: { press: noAction }, menu: { press: noAction } } });
  },
  energy() {
    const device = fixtureDevice('插座', 'outlet');
    const panel = statusPanel(device, 'power-consumption', [fixtureProperty(2, 1, 'electric-power', 0, 'watt')]);
    const report: EnergyReport = {
      did: device.did, model: device.model, fetchedAt: 0,
      selection: { period: 'week', date: dateKey(new Date()) },
      start: 0, end: 0, points: [], complete: true, error: null, warnings: [],
      summary: { today: 0.8, yesterday: 1.2, month: 24.1, switches: null, switchesMore: false, complete: true },
    };
    return fixturePage('page-outlet', element('div', 'outlet-page-content', energyEntrance(report, panel, true, false)));
  },
};
