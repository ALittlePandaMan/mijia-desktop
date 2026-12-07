import type { Device, DevicePanel, Property } from '../src/types';
import { fixtureProperty } from './ui-kit-fixture';

export function statusPanel(device: Device, name: string, properties: Property[]): DevicePanel {
  return { did: device.did, model: device.model, specType: device.specType,
    services: [{ siid: 2, name, description: name, actions: [], properties }] };
}

export function purifierPanel(device: Device): DevicePanel {
  const panel = statusPanel(device, 'tds-sensor', [fixtureProperty(2, 1, 'tds-out', 5, 'ppm')]);
  panel.services.push({ siid: 3, name: 'filter', description: 'RO Filter Service', actions: [],
    properties: [fixtureProperty(3, 1, 'filter-life-level', 65, 'percentage')] });
  return panel;
}

export function disposerPanel(device: Device): DevicePanel {
  return { ...statusPanel(device, 'water-dispenser', []), dispenser: { temperature: 45,
    modes: [{ id: 5, name: '温水', temperature: 45, volumes: [150, 250] }] } as DevicePanel['dispenser'] };
}
