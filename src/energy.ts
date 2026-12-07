import type { Device,DevicePanel } from './types';
import { capabilityCategory } from './device-capabilities';

export function meterProperty(panel: DevicePanel | undefined, name: 'electric-power' | 'power-consumption') {
  const services = panel?.services.filter(s => s.name === 'power-consumption') ?? [];
  if (services.length !== 1 || panel?.services.filter(s => s.siid === services[0].siid).length !== 1) return;
  const fields = services[0].properties.filter(p => p.name === name);
  if (fields.length !== 1) return;
  const p = fields[0];
  if (p.siid === services[0].siid && p.piid > 0 && services[0].properties.filter(item => item.piid === p.piid).length === 1 &&
      p.access.includes('read') && !p.unsupportedReason && /^(u?int(8|16|32|64)|float|double)$/.test(p.format) &&
      (name !== 'electric-power' || p.unit === 'watt')) return p;
}
function meterContext(device: Device, panel: DevicePanel | undefined): panel is DevicePanel {
  return !!panel && panel.did === device.did && panel.model === device.model && !panel.unsupportedReason && !device.controlServiceId;
}
function legacyPartner(device: Device, panel: DevicePanel): boolean {
  return device.model === 'lumi.acpartner.mcn02' && capabilityCategory(panel.specType) === 'air-conditioner';
}
export function climateMeter(device: Device, panel: DevicePanel | undefined): boolean {
  return meterContext(device, panel) && ['air-conditioner','air-condition-outlet'].includes(capabilityCategory(panel.specType)??'')
    && !!(meterProperty(panel,'electric-power')||meterEnergyProperty(panel));
}
export function meterEnergyProperty(panel: DevicePanel | undefined) {
  const property=meterProperty(panel,'power-consumption');
  if(property&&['kilowatt-hour','kWh','watt-hour','Wh'].includes(property.unit??''))return property;
}
export function energySupported(device:Device,panel:DevicePanel|undefined):boolean {
  if (!meterContext(device, panel) || !panel.specType?.startsWith('urn:miot-spec-v2:device:') || !meterProperty(panel, 'electric-power')) return false;
  if (legacyPartner(device, panel)) return true;
  const energy = meterProperty(panel, 'power-consumption');
  const verifiedModel=['cuco.plug.cp1m','cuco.plug.cp1md','cuco.plug.cp2','cuco.plug.cp2d','cuco.plug.v3','zimi.plug.zncz01','chuangmi.plug.212a01','qmi.plug.psv3'].includes(device.model);
  return panel.specType.startsWith('urn:miot-spec-v2:device:outlet:') && !!energy && (verifiedModel||['kilowatt-hour','kWh','watt-hour','Wh'].includes(energy.unit??''));
}
/** APK 14846 maps power separately from energy statistics. Never scale both alike. */
export function outletPowerDivisor(model:string):number {
  return ['cuco.plug.cp1m','cuco.plug.cp2'].includes(model)?10:model==='zimi.plug.zncz01'?100:1;
}
