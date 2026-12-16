import type {Device,DevicePanel,EnergySelection,Property,Service} from './types';
import {capabilityCategory} from './device-capabilities';
import {dateKey} from './history';
import {validNumericValue} from './property-values';
import profiles from './energy-profiles.json';

const climateMonthSpecs = new Map([
  ['xiaomi.airc.h39h00', 'urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h39h00:2'],
  ['xiaomi.airc.rr1r00', 'urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3'],
]);

type Kind = keyof typeof profiles.units;
export interface MeterBinding {
  property: Property;
  kind: Kind;
  divisor: number;
}

function fieldValid(panel: DevicePanel, service: Service, p: Property): boolean {
  return Number.isSafeInteger(service.siid) && service.siid > 0 && p.siid === service.siid &&
    Number.isSafeInteger(p.piid) && p.piid > 0 && !p.unsupportedReason && !p.valueList &&
    p.access.includes('read') && !p.access.includes('write') && /^(u?int(8|16|32|64)|float|double)$/.test(p.format) &&
    panel.services.filter(s => s.siid === service.siid || s.name === service.name).length === 1 &&
    service.properties.filter(v => v.piid === p.piid || v.name === p.name).length === 1;
}

function exact(panel: DevicePanel, s: Service, p: Property) {
  return profiles.bindings.find(b => b.model === panel.model && b.siid === s.siid && b.piid === p.piid &&
    b.service === s.name && b.name === p.name && b.format === p.format && b.unit === (p.unit ?? '') &&
    !!panel.specType && b.specs.includes(panel.specType));
}

function lookup<T>(table: Record<string,T>, key: string): T | undefined {
  return Object.hasOwn(table,key) ? table[key] : undefined;
}

function conversion(panel: DevicePanel, s: Service, p: Property): MeterBinding | undefined {
  if (p.name === 'power-consumption' && profiles.conflictingCounters.includes(panel.model)) return;
  const bound = exact(panel,s,p);
  if (bound) {
    if (bound.kind === 'statistics' || !bound.divisor) return;
    return {property:p,kind:bound.kind as Kind,divisor:bound.divisor};
  }
  const service = lookup<Record<string,string>>(profiles.standard,s.name);
  const kind = service && lookup(service,p.name) as Kind | undefined;
  if (!kind || !p.unit) return;
  const unit = lookup<number>(profiles.units[kind],p.unit);
  if (!unit) return;
  // Never apply a model-specific scale to a changed firmware binding.
  if (profiles.bindings.some(b => b.model === panel.model &&
    (b.kind === kind || (kind === 'energy' && b.kind === 'statistics')))) return;
  return {property:p,kind,divisor:unit};
}

function meterKind(panel:DevicePanel,s:Service,p:Property) {
  const bound=exact(panel,s,p);
  if (bound) return bound.kind as Kind|'statistics';
  const service=lookup<Record<string,string>>(profiles.standard,s.name);
  if (!service) return;
  // A gas heater can publish volume under the same consumption property.
  if (s.name==='water-heater' && !lookup(profiles.units.energy,p.unit??'')) return;
  return lookup(service,p.name) as Kind|undefined;
}

// A placeholder retains an address only if it is unique. Never take the first
// channel when more than one reading competes for the same slot.
export function meterAddress(panel:DevicePanel,kind:Kind): Property|undefined {
  let found: Property|undefined;
  for(const s of panel.services) for(const p of s.properties) {
    if(meterKind(panel,s,p)!==kind||!p.access.includes('read')||p.access.includes('write')) continue;
    if(found||!fieldValid(panel,s,p))return;
    found=p;
  }
  return found;
}

// Suppress a second unscaled copy in the generic properties section.
export function meterField(panel:DevicePanel,p:Property):boolean {
  const service=panel.services.find(s=>s.siid===p.siid);
  return !!service && !!meterKind(panel,service,p) && !p.access.includes('write') && !p.valueList?.length;
}

// Keep an unresolved row in its original slot. Only validated, unambiguous
// bindings may supply a number or contribute to statistics.
export function meterRows(panel?: DevicePanel): Map<Kind, MeterBinding | undefined> {
  const rows = new Map<Kind, MeterBinding | undefined>();
  if (!panel || panel.unsupportedReason) return rows;
  for (const s of panel.services) for (const p of s.properties) {
    if (!p.access.includes('read') || p.access.includes('write') || p.unsupportedReason || p.valueList ||
      !validNumericValue(0,p.format)) continue;
    const kind=meterKind(panel,s,p);
    if (!kind || kind==='statistics') continue;
    const binding = !rows.has(kind) && fieldValid(panel,s,p) ? conversion(panel,s,p) : undefined;
    rows.set(kind,binding);
  }
  return rows;
}

export function meterBindings(panel?: DevicePanel): MeterBinding[] {
  return [...meterRows(panel).values()].filter((b): b is MeterBinding => !!b);
}

export function meterValue({property:p,divisor}: MeterBinding, value: unknown): number | null {
  if (typeof value !== 'number' || !validNumericValue(value,p.format) || value < 0) return null;
  if (p.valueRange) {
    const [min,max,step] = p.valueRange;
    if (![min,max,step].every(Number.isFinite) || step < 0 || value < min || value > max) return null;
  }
  if (!Number.isFinite(divisor) || divisor <= 0) return null;
  const scaled = value / divisor;
  return Number.isFinite(scaled) ? scaled : null;
}

function meterContext(device: Device, panel: DevicePanel | undefined): panel is DevicePanel {
  return !!panel && panel.did === device.did && panel.model === device.model &&
    !panel.unsupportedReason && device.controlServiceId == null &&
    (!device.specType || panel.specType === device.specType) &&
    !!panel.specType?.startsWith('urn:miot-spec-v2:device:') &&
    !['camera','lock','video-doorbell','doorbell'].includes(capabilityCategory(panel.specType) ?? '');
}
// Previously unavailable detail pages may open a read-only meter. Do not
// route them through the generic control renderer or expose charger actions.
export function meterOnlyCandidate(category: string | undefined, model: string): boolean {
  return category === 'electric-power' || category === 'charging-pile' || category === 'electronic-valve' ||
    ['enstor','evc'].includes(model.split('.')[1]);
}

export function hasMeter(device: Device, panel: DevicePanel | undefined): boolean {
  return meterContext(device,panel) && (meterRows(panel).size > 0 || energySupported(device,panel));
}
export function chargingStationPower(device: Device, panel?: DevicePanel): number | null {
  if (!device.online || device.model !== 'njcuk.enstor.ap01' || !meterContext(device,panel)) return null;
  const power = meterRows(panel).get('power');
  if (!power || power.property.name !== 'total-power' || power.property.code !== 0) return null;
  return meterValue(power,power.property.value);
}

export function climateMeter(device: Device, panel: DevicePanel | undefined): boolean {
  return hasMeter(device,panel) && ['air-conditioner','air-condition-outlet'].includes(capabilityCategory(panel?.specType) ?? '');
}

export function statisticsProperty(panel?: DevicePanel) {
  if (!panel || panel.unsupportedReason || profiles.conflictingCounters.includes(panel.model)) return;
  const fields = panel.services.flatMap(s => s.properties.filter(p => p.name === 'power-consumption' &&
    (s.name === 'power-consumption' || exact(panel,s,p)?.kind === 'statistics' || (Object.hasOwn(profiles.statistics,panel.model) && exact(panel,s,p)?.kind === 'energy')) && fieldValid(panel,s,p)));
  if (fields.length !== 1) return;
  const field = fields[0];
  const service = panel.services.find(s => s.siid === field.siid)!;
  if (Object.hasOwn(profiles.statistics,panel.model) && !exact(panel,service,field)) return;
  return field;
}

export function climateEnergyCounter(panel: DevicePanel | undefined) {
  if (!panel?.specType || climateMonthSpecs.get(panel.model) !== panel.specType) return;
  const counter = statisticsProperty(panel);
  if (counter?.siid === 20 && counter.piid === 1 && counter.format === 'float' &&
    (counter.unit === 'kWh' || counter.unit === 'kilowatt-hour')) return counter;
}

export function currentMonthEnergySelection(now = new Date()): EnergySelection {
  return { period: 'currentMonth', date: dateKey(new Date(now.getFullYear(), now.getMonth(), 1)) };
}

export function detailEnergySelection(device: Device, panel: DevicePanel | undefined): EnergySelection | undefined {
  if (!meterContext(device,panel)) return;
  if (climateEnergyCounter(panel)) return currentMonthEnergySelection();
  if (energySupported(device,panel)) return {period:'week',date:dateKey(new Date())};
}

export function energySupported(device: Device, panel: DevicePanel | undefined): boolean {
  if (!meterContext(device,panel)) return false;
  if (device.model === 'lumi.acpartner.mcn02') {
    return capabilityCategory(panel.specType) === 'air-conditioner' &&
      meterBindings(panel).some(b => b.kind === 'power' && b.property.unit === 'watt');
  }
  const energy = statisticsProperty(panel);
  return !!panel.specType?.startsWith('urn:miot-spec-v2:device:outlet:') && !!energy &&
    (Object.hasOwn(profiles.statistics,device.model) || Object.hasOwn(profiles.units.energy,energy.unit ?? ''));
}
