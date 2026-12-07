import '../src/style.css';
import '../src/theme.css';
import '../src/ui/quiet-feedback.css';
import { element } from '../src/ui/dom';
import { deviceSurfaces } from '../src/ui/device-surfaces';
import { renderControl } from '../src/ui/controls';
import { renderSwitchPage, type DevicePresenterHost } from '../src/ui/device-presenters';
import { fryerPage } from '../src/ui/fryer-page';
import { fryerDraft, fryerModes } from '../src/fryer';
import { washing, special, water } from './ui-kit-special-fixtures';
import { declaredPeripheralDetail } from '../src/ui/peripheral-room';
import type { PluginModel } from '../src/plugins';
import type { Device, DevicePanel, Json, Property } from '../src/types';
import { mchoseSample } from '../src/fixtures/mchose-detail';
import mchose from '../plugins/mchose-hub/manifest.json';
import flydigi from '../plugins/flydigi-cooler/manifest.json';
import flydigiArt from '../plugins/flydigi-cooler/assets/bs2-pro.webp?url';

export const noAction = () => {};
export function fixtureDevice(name: string, kind: string, model = 'offline.sample'): Device {
  return { did: 'offline-' + kind, name, model, online: true, roomId: 'room', roomName: '客厅',
    specType: 'urn:miot-spec-v2:device:' + kind + ':0000A001:sample:1' };
}

export function fixtureProperty(siid: number, piid: number, name: string, value: Json, unit?: string, valueRange?: number[]): Property {
  return { siid, piid, name, description: name, format: typeof value === 'boolean' ? 'bool' : 'uint16',
    value, unit, valueRange, access: ['read', 'write'], code: 0 };
}

export function fixturePage(className: string, content: HTMLElement): HTMLElement {
  const body = element('div', 'device-page-scroll', content);
  return element('div', 'device-stage', element('section', 'device-page ' + className, body));
}

const device = fixtureDevice('客厅开关', 'switch');
const render = (node: Parameters<typeof renderControl>[0]) => renderControl(node, {
  device, busy: false, write: noAction, error: error => { throw error; },
});

function switchPage(): HTMLElement {
  const panel: DevicePanel = { did: device.did, model: device.model, specType: device.specType,
    services: [true, false, true].map((on, index) => {
      const siid = index + 2;
      return { siid, name: 'switch', description: '开关 ' + (index + 1), actions: [], properties: [fixtureProperty(siid, 1, 'on', on)] };
    }) };
  const host = { panel, control: render, deviceArtwork: () => element('span', 'device-artwork'),
    linkedPanels: new Map(), linkedErrors: new Map() } as unknown as DevicePresenterHost;
  return fixturePage('page-switch', renderSwitchPage.call(host, device));
}

function curtainPage(): HTMLElement {
  return fixturePage('page-curtain', element('div', 'curtain-page-content', ...(['double', 'single-left', 'single-right'] as const).map((opening, index) => render({
    name: 'Slider', props: { label: '窗帘开合', property: fixtureProperty(2, index + 1, 'target-position', 50, 'percentage', [0, 100, 5]),
      unit: '%', theme: 'curtain', curtainOpening: opening },
  }))));
}

function coolerValue(id: string, unit: string | undefined, fallback: Json): Json {
  const values: Record<string, Json> = {
    connection: '在线', 'cpu-temperature': 59.3, 'gpu-temperature': 42, 'actual-rpm': 2300, 'input-voltage': 20,
    'fan-curve': [1200, 1500, 1800, 2100, 2400, 2700, 3000], 'rgb-palette': ['#1255ff', '#22bbdd'],
  };
  return values[id] ?? (unit === 'rpm' ? 2300 : fallback);
}

function peripheral(id: string, product: boolean): HTMLElement {
  const manifest = id === 'bs2-pro' ? flydigi : mchose;
  const base = manifest.devices.find(model => model.id === id)!;
  const view = structuredClone((manifest.extensions.views as Record<string, PluginModel['view']>)[id]);
  if (id === 'bs2-pro' && view?.productHeader && !product) {
    view.headerLayout = view.productHeader;
    delete view.productHeader;
  }
  const model = { ...base, view } as unknown as PluginModel;
  const observed = new Map(model.controls.map(control => {
    if (id !== 'bs2-pro') return [control.id, mchoseSample(control)] as const;
    const fallback = control.id === view?.connection ? view.online ?? '在线'
      : control.curve ? control.curve.x.map(() => control.curve!.y.min)
      : control.kind === 'color' ? '#348afa' : control.kind === 'palette' ? ['#1255ff', '#22bbdd']
      : control.kind === 'switch' ? true : control.options?.[0]?.value ?? control.ranges?.[0]?.min ?? 0;
    return [control.id, { value: coolerValue(control.id, control.unit, fallback), options: null }] as const;
  }));
  const page = declaredPeripheralDetail(model, {
    observed, display: key => observed.get(key)?.value, initialReadComplete: true,
    load: async () => {}, write: noAction, numericDraft: () => undefined, setNumericDraft: noAction,
  }, noAction);
  if (id === 'bs2-pro') {
    const image = element('img', 'device-product-image peripheral-product-image');
    image.src = flydigiArt;
    const art = page.querySelector('.peripheral-product-hero .peripheral-artwork');
    art?.classList.add('has-product');
    art?.replaceChildren(image);
  }
  return element('div', 'device-stage peripheral-stage', page);
}

const show = new URLSearchParams(location.search).get('case') ?? '';
const cases: Record<string, () => HTMLElement> = {
  switch: switchPage, curtain: curtainPage,
  'fryer-home': () => fryerPage({device:fixtureDevice('空气炸锅','air-fryer'),state:{actual:true} as unknown as Parameters<typeof fryerPage>[0]['state'],view:{},changed:noAction,back:noAction}),
  'fryer-settings': () => fryerPage({device:fixtureDevice('空气炸锅','air-fryer'),state:{actual:true} as unknown as Parameters<typeof fryerPage>[0]['state'],view:{draft:fryerDraft(fryerModes[0])},changed:noAction,back:noAction}),
  'mchose-mouse': () => peripheral('a5-pro-max-24g', false), 'mchose-keyboard': () => peripheral('g87-24g', false),
  'flydigi-product': () => peripheral('bs2-pro', true), 'flydigi-grouped': () => peripheral('bs2-pro', false),
  ...washing, ...special, ...water,
};
if (!cases[show]) throw new Error('Unknown device surface ' + show);
document.querySelector('#app')!.append(deviceSurfaces(cases[show]()));
document.body.dataset.surfaceReady = show;
