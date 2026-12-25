import { describe, expect, it } from 'vitest';
import { genericFallbackActionLabel, genericFallbackPanel, genericFallbackReadOnly } from './daily-scope';
import { hasCapabilityCategory, readOnlyCategory, resolveDeviceCapabilities } from './device-capabilities';
import { classifyDeviceDiagnostic } from './device-diagnostics';
import { compilePanelDocument, type ComponentNode } from './ui-schema';
import type { Device, DevicePanel } from './types';

const flatten = (items: ComponentNode[]): ComponentNode[] =>
  items.flatMap(item => (item.name === 'Container' ? flatten(item.items) : [item]));

const baseDevice = (overrides: Partial<Device> = {}): Device => ({
  did: 'compat-test-1',
  model: 'test.vendor.v1',
  name: '兼容性测试设备',
  online: true,
  roomId: 'room-1',
  roomName: '客厅',
  ...overrides,
});

describe('full-category capability expansion, tiered generic fallback, and diagnostics', () => {
  it('recognizes all 12 newly added official MIoT categories with strict read-only safety on high-risk ones', () => {
    const readOnlyCats = ['car', 'phone', 'smart-stove', 'gesture', 'module', 'photography-video', 'uwb'];
    const controllableCats = ['garbage-can', 'phone-holder', 'split-tv', 'insect-killer', 'hand-dryer'];
    for (const cat of [...readOnlyCats, ...controllableCats]) {
      expect(hasCapabilityCategory(cat)).toBe(true);
    }
    for (const cat of readOnlyCats) {
      expect(readOnlyCategory(`urn:miot-spec-v2:device:${cat}:0000A000:test-v1:1`)).toBe(true);
    }
    for (const cat of controllableCats) {
      expect(readOnlyCategory(`urn:miot-spec-v2:device:${cat}:0000A000:test-v1:1`)).toBe(false);
    }
  });

  it('resolves garbage-can, phone-holder, electronic-valve, and BLE remote-control standard capabilities', () => {
    const canPanel: DevicePanel = {
      did: 'can-1',
      model: 'townew.can.t1',
      specType: 'urn:miot-spec-v2:device:garbage-can:0000A000:townew-t1:1',
      services: [
        {
          siid: 2,
          name: 'garbage-can',
          description: 'Garbage Can',
          properties: [
            { siid: 2, piid: 1, name: 'on', description: 'Switch Status', format: 'bool', access: ['read', 'write', 'notify'] },
            { siid: 2, piid: 2, name: 'status', description: 'Status', format: 'uint8', access: ['read', 'notify'], valueList: [{ value: 1, description: 'Idle' }, { value: 2, description: 'Busy' }] },
          ],
          actions: [{ siid: 2, aiid: 1, name: 'package', description: 'Package', in: [], out: [] }],
        },
        {
          siid: 3,
          name: 'battery',
          description: 'Battery',
          properties: [
            { siid: 3, piid: 1, name: 'battery-level', description: 'Battery Level', format: 'uint8', unit: 'percentage', valueRange: [0, 100, 1], access: ['read', 'notify'] },
          ],
          actions: [],
        },
      ],
    };
    const canCaps = resolveDeviceCapabilities(canPanel);
    expect(canCaps.profile).toBe('standard');
    expect(canCaps.properties.map(p => `${p.role}:${p.kind}`)).toEqual([
      'garbage-can.on:power',
      'garbage-can.status:reading',
      'battery.battery-level:reading',
    ]);
    expect(canCaps.actions.map(a => a.role)).toEqual(['garbage-can.package']);

    const remotePanel: DevicePanel = {
      did: 'remote-1',
      model: 'lumi.remote.b186acn01',
      specType: 'urn:miot-spec-v2:device:remote-control:0000A021:lumi-b186acn01:1',
      services: [
        { siid: 2, name: 'switch-sensor-for-ble', description: 'Switch', properties: [], actions: [] },
        {
          siid: 3,
          name: 'battery',
          description: 'Battery',
          properties: [
            { siid: 3, piid: 1, name: 'battery-level', description: 'Battery Level', format: 'uint8', unit: 'percentage', valueRange: [0, 100, 1], access: ['read', 'notify'] },
          ],
          actions: [],
        },
      ],
    };
    const remoteCaps = resolveDeviceCapabilities(remotePanel);
    expect(remoteCaps.profile).toBe('standard');
    expect(remoteCaps.readOnly).toBe(true);
    expect(genericFallbackReadOnly(remotePanel)).toBe(true);
    expect(remoteCaps.properties.map(p => `${p.role}:${p.kind}`)).toEqual(['battery.battery-level:reading']);

    // phone-holder is controllable (not misclassified as high-risk "phone")
    const holderPanel: DevicePanel = {
      did: 'holder-1',
      model: 'vendor.holder.h1',
      specType: 'urn:miot-spec-v2:device:phone-holder:0000A000:vendor-h1:1',
      services: [
        {
          siid: 2,
          name: 'phone-holder',
          description: '车载支架',
          properties: [
            { siid: 2, piid: 1, name: 'charge-switch', description: '无线充电', format: 'bool', access: ['read', 'write'], value: true, code: 0 },
          ],
          actions: [],
        },
      ],
    };
    expect(genericFallbackReadOnly(holderPanel)).toBe(false);
    const holderDoc = compilePanelDocument({
      device: baseDevice({ did: holderPanel.did, model: holderPanel.model, specType: holderPanel.specType }),
      panel: genericFallbackPanel(holderPanel),
      includeModelFallback: true,
    });
    expect(flatten(holderDoc.items).map(node => node.name)).toEqual(['Power']);
  });

  it('builds safe Tier-4 generic fallback controls for long-tail custom services while stripping sensitive fields', () => {
    const panel: DevicePanel = {
      did: 'compat-test-1',
      model: 'vendor.cup.c1',
      specType: 'urn:miot-spec-v2:device:cup:0000A000:vendor-c1:1',
      services: [
        { siid: 1, name: 'device-information', description: 'Device Info', properties: [{ siid: 1, piid: 1, name: 'model', description: 'Model', format: 'string', access: ['read'] }], actions: [] },
        {
          siid: 2,
          name: 'electric-cup',
          description: '电热杯',
          properties: [
            { siid: 2, piid: 1, name: 'on-off', description: '电源开关', format: 'bool', access: ['read', 'write'], value: true, code: 0 },
            { siid: 2, piid: 2, name: 'target-temp', description: '目标温度', format: 'uint8', unit: 'celsius', valueRange: [40, 100, 1], access: ['read', 'write'], value: 55, code: 0 },
            { siid: 2, piid: 3, name: 'current-temp', description: '当前温度', format: 'float', unit: 'celsius', access: ['read'], value: 52.5, code: 0 },
            { siid: 2, piid: 4, name: 'wifi-ssid', description: 'Wi-Fi', format: 'string', access: ['read', 'write'] },
            { siid: 2, piid: 5, name: 'ble-wifi-mac', description: 'MAC', format: 'string', access: ['read'] },
          ],
          actions: [
            { siid: 2, aiid: 1, name: 'start-work', description: '开始加热', in: [], out: [] },
            { siid: 2, aiid: 2, name: 'factory-reset', description: '恢复出厂', in: [], out: [] },
          ],
        },
      ],
    };
    expect(genericFallbackReadOnly(panel)).toBe(false);
    const filtered = genericFallbackPanel(panel);
    expect(filtered.services).toHaveLength(1);
    expect(filtered.services[0].properties.map(p => p.name)).toEqual(['on-off', 'target-temp', 'current-temp']);
    expect(filtered.services[0].actions.map(a => a.name)).toEqual(['start-work']);
    expect(genericFallbackActionLabel(panel, panel.services[1], panel.services[1].actions[0])).toBe('开始');
    expect(genericFallbackActionLabel(panel, panel.services[1], panel.services[1].actions[1])).toBeUndefined();

    const device = baseDevice({ model: panel.model, specType: panel.specType });
    const doc = compilePanelDocument({ device, panel: filtered, includeModelFallback: true });
    const nodes = flatten(doc.items);
    expect(nodes.map(node => node.name)).toEqual(['Power', 'Slider', 'Status', 'Action']);
  });

  it('forces high-risk, switch, and read-only categories into strictly read-only status cards in Tier-4 fallback', () => {
    const doorPanel: DevicePanel = {
      did: 'compat-test-1',
      model: 'vendor.door.d1',
      specType: 'urn:miot-spec-v2:device:door:0000A000:vendor-d1:1',
      services: [
        {
          siid: 2,
          name: 'settings',
          description: '状态',
          properties: [
            { siid: 2, piid: 1, name: 'door-status', description: '门状态', format: 'bool', access: ['read', 'write'], value: false, code: 0 },
            { siid: 2, piid: 2, name: 'device-location', description: '位置', format: 'string', access: ['read'] },
            { siid: 2, piid: 3, name: 'write-only-secret', description: '密钥', format: 'bool', access: ['write'] },
          ],
          actions: [{ siid: 2, aiid: 1, name: 'open', description: '开门', in: [], out: [] }],
        },
      ],
    };
    expect(genericFallbackReadOnly(doorPanel)).toBe(true);
    const filtered = genericFallbackPanel(doorPanel);
    expect(filtered.services[0].properties.map(p => p.name)).toEqual(['door-status']);
    expect(filtered.services[0].properties[0].access).toEqual(['read']);
    expect(filtered.services[0].actions).toEqual([]);

    const device = baseDevice({ model: doorPanel.model, specType: doorPanel.specType });
    const doc = compilePanelDocument({ device, panel: filtered, includeModelFallback: true });
    const nodes = flatten(doc.items);
    expect(nodes.map(node => node.name)).toEqual(['Status']);
  });

  it('classifies missing spec, fetch/parse/comm errors, permission denial, offline, and proprietary protocols distinctly', () => {
    const dev = baseDevice();
    expect(classifyDeviceDiagnostic({ device: dev, error: { kind: 'specUnavailable', message: '规格不可用', retryable: true } }).kind).toBe('specFetchFailed');
    expect(classifyDeviceDiagnostic({ device: dev, error: { kind: 'protocol', message: '格式错误', retryable: true } }).kind).toBe('specParseFailed');
    expect(classifyDeviceDiagnostic({ device: dev, error: { kind: 'permissionDenied', message: '无权限', retryable: false } }).kind).toBe('permissionDenied');
    expect(classifyDeviceDiagnostic({ device: dev, error: { kind: 'network', message: '网络超时', retryable: true } }).kind).toBe('communicationFailed');
    expect(classifyDeviceDiagnostic({ device: baseDevice({ online: false }) }).kind).toBe('offline');
    expect(
      classifyDeviceDiagnostic({
        device: dev,
        panel: { did: dev.did, model: dev.model, services: [], unsupportedReason: '此型号没有公开的MIoT描述，需要设备插件协议适配；当前无法提供可靠控制。' },
      }).kind,
    ).toBe('noPublishedSpec');
    expect(
      classifyDeviceDiagnostic({
        device: dev,
        panel: {
          did: dev.did,
          model: 'ayzn.aircondition.i1',
          specType: 'urn:miot-spec-v2:device:air-conditioner:0000A004:ayzn-i1:1',
          services: [{ siid: 2, name: 'ir-aircondition-control', description: 'IR', properties: [], actions: [{ siid: 2, aiid: 1, name: 'turn-on', description: 'Turn On', in: [], out: [] }] }],
        },
      }).kind,
    ).toBe('proprietaryOnly');
    expect(
      classifyDeviceDiagnostic({
        device: dev,
        panel: {
          did: dev.did,
          model: 'vendor.empty.e1',
          specType: 'urn:miot-spec-v2:device:watch:0000A000:vendor-e1:1',
          services: [{ siid: 1, name: 'device-information', description: 'Info', properties: [], actions: [] }],
        },
      }).kind,
    ).toBe('proprietaryOnly');
  });
});
