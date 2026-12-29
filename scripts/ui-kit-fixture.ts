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
import { PluginBlockTreeController } from '../src/ui/plugin-blocks';
import { controlRegion, detailPage } from '../src/ui-kit/layout/detail';
import type { Device, DevicePanel, Json, Property } from '../src/types';
import flydigiArt from '../plugins/flydigi-bs2-pro-v3/assets/bs2-pro.webp?url';

export const noAction = () => {};
export function fixtureDevice(name: string, kind: string, model = 'offline.sample'): Device {
  return {
    did: 'offline-' + kind,
    name,
    model,
    online: true,
    roomId: 'room',
    roomName: '客厅',
    specType: 'urn:miot-spec-v2:device:' + kind + ':0000A001:sample:1',
  };
}

export function fixtureProperty(
  siid: number,
  piid: number,
  name: string,
  value: Json,
  unit?: string,
  valueRange?: number[]
): Property {
  return {
    siid,
    piid,
    name,
    description: name,
    format: typeof value === 'boolean' ? 'bool' : 'uint16',
    value,
    unit,
    valueRange,
    access: ['read', 'write'],
    code: 0,
  };
}

export function fixturePage(className: string, content: HTMLElement): HTMLElement {
  const body = element('div', 'device-page-scroll', content);
  return element('div', 'device-stage', element('section', 'device-page ' + className, body));
}

const device = fixtureDevice('客厅开关', 'switch');
const render = (node: Parameters<typeof renderControl>[0]) =>
  renderControl(node, {
    device,
    busy: false,
    write: noAction,
    error: (error) => {
      throw error;
    },
  });

function switchPage(): HTMLElement {
  const panel: DevicePanel = {
    did: device.did,
    model: device.model,
    specType: device.specType,
    services: [true, false, true].map((on, index) => {
      const siid = index + 2;
      return {
        siid,
        name: 'switch',
        description: '开关 ' + (index + 1),
        actions: [],
        properties: [fixtureProperty(siid, 1, 'on', on)],
      };
    }),
  };
  const host = {
    panel,
    control: render,
    deviceArtwork: () => element('span', 'device-artwork'),
    linkedPanels: new Map(),
    linkedErrors: new Map(),
  } as unknown as DevicePresenterHost;
  return fixturePage('page-switch', renderSwitchPage.call(host, device));
}

function curtainPage(): HTMLElement {
  return fixturePage(
    'page-curtain',
    element(
      'div',
      'curtain-page-content',
      ...(['double', 'single-left', 'single-right'] as const).map((opening, index) =>
        render({
          name: 'Slider',
          props: {
            label: '窗帘开合',
            property: fixtureProperty(2, index + 1, 'target-position', 50, 'percentage', [0, 100, 5]),
            unit: '%',
            theme: 'curtain',
            curtainOpening: opening,
          },
        })
      )
    )
  );
}

function flydigiV3Detail(): HTMLElement {
  const container = element('div', 'peripheral-controls');
  const controller = new PluginBlockTreeController(container, {
    pluginId: 'flydigi.bs2-pro',
    reloadEpoch: 1,
    resolveAsset: () => flydigiArt,
    onAction: noAction,
  });
  controller.update([
    {
      id: 'mode',
      type: 'mode-card',
      title: '散热模式',
      value: 'manual',
      options: [
        { value: 'manual', label: '手动档位', icon: 'fan' },
        { value: 'smart', label: '智能变频', icon: 'thermometer' },
      ],
      action: 'setMode',
    },
    {
      id: 'curve',
      type: 'curve',
      title: '温控曲线',
      xLabel: '°C',
      yLabel: 'rpm',
      xRange: [40, 90],
      yRange: [1200, 4000],
      step: 100,
      points: [
        { x: 40, y: 1300 },
        { x: 60, y: 2100 },
        { x: 80, y: 3300 },
      ],
      action: 'setCurve',
    },
  ]);
  const page = detailPage(
    'peripheral-page declared-peripheral-detail',
    element('div', 'device-page-scroll', controlRegion(container))
  );
  return element('div', 'device-stage peripheral-stage', page);
}

const show = new URLSearchParams(location.search).get('case') ?? '';
const cases: Record<string, () => HTMLElement> = {
  switch: switchPage,
  curtain: curtainPage,
  'fryer-home': () =>
    fryerPage({
      device: fixtureDevice('空气炸锅', 'air-fryer'),
      state: { actual: true } as unknown as Parameters<typeof fryerPage>[0]['state'],
      view: {},
      changed: noAction,
      back: noAction,
    }),
  'fryer-settings': () =>
    fryerPage({
      device: fixtureDevice('空气炸锅', 'air-fryer'),
      state: { actual: true } as unknown as Parameters<typeof fryerPage>[0]['state'],
      view: { draft: fryerDraft(fryerModes[0]) },
      changed: noAction,
      back: noAction,
    }),
  'flydigi-product': flydigiV3Detail,
  ...washing,
  ...special,
  ...water,
};
if (!cases[show]) throw new Error('Unknown device surface ' + show);
document.querySelector('#app')!.append(deviceSurfaces(cases[show]()));
document.body.dataset.surfaceReady = show;
