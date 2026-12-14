import rules from './reading-units.json';
import {validNumericValue} from './property-values';
import type {DevicePanel,Property} from './types';

export function deviceUnit(unit?: string | null): string {
  const raw = unit?.trim() ?? '';
  return Object.hasOwn(rules.symbols,raw) ? rules.symbols[raw as keyof typeof rules.symbols] : raw;
}

export function compatibleUnit(p: Pick<Property,'name'|'unit'>): boolean {
  if (!Object.hasOwn(rules.allowed,p.name)) return true;
  const allowed = rules.allowed[p.name as keyof typeof rules.allowed];
  return allowed.includes(deviceUnit(p.unit));
}

// Display validation only. Never project or convert an incoming transport value.
function scalar(p:Property,value:unknown):value is number {
  if (p.unsupportedReason || typeof value !== 'number' || !validNumericValue(value,p.format)) return false;
  if (p.valueList?.length) return p.valueList.some(entry => entry.value === value);
  if (p.valueRange) {
    const [min,max,step] = p.valueRange;
    if (![min,max,step].every(Number.isFinite) || step < 0 || value < min || value > max) return false;
  }
  return true;
}

export type Correction = typeof rules.overrides[number];
// Match Xiaomi Home spec_modify corrections only within an exact, read-only
// service. A conflicting declaration has no output symbol and stays unavailable.
export function readingCorrection(panel:DevicePanel,p:Property):Correction|undefined {
  if (!panel.specType || panel.unsupportedReason || p.unsupportedReason || p.valueList ||
      !p.access.includes('read') || p.access.includes('write')) return;
  const rule=rules.overrides.find(r=>r.model===panel.model && r.specs.includes(panel.specType!) &&
    r.siid===p.siid && r.piid===p.piid && r.name===p.name && r.format===p.format && r.unit===(p.unit??''));
  if (!rule) return;
  const services=panel.services.filter(s=>s.siid===p.siid);
  if (services.length===1 && services[0].name===rule.service &&
      services[0].properties.filter(v=>v.piid===p.piid||v.name===p.name).length===1) return rule;
}

export function correctedReading(p:Property,raw:unknown,rule:Correction):number|undefined {
  if (!rule.symbol || !scalar(p,raw)) return;
  const result=raw*rule.factor;
  if (!Number.isFinite(result) || result<0 || (rule.symbol==='ppm' && result>=10000)) return;
  if (rule.symbol==='%') return Math.round(result)<=100 ? Math.round(result) : undefined;
  return result;
}

export function validReading(p: Property, value: unknown): value is number {
  if (!scalar(p,value)) return false;
  if (p.valueList?.length) return true;
  if (!compatibleUnit(p)) return false;
  if (p.name === 'tds-in' || p.name === 'tds-out') return value >= 0 && value < 10000;
  if (!Object.hasOwn(rules.allowed,p.name)) return true;
  const unit = deviceUnit(p.unit);
  return unit === '℃' || unit === '℉' || (value >= 0 && (unit !== '%' || value <= 100));
}

const minuteFactors = new Map([['毫秒',1/60000],['秒',1/60],['分钟',1],['小时',60],['天',1440]]);
export function durationMinutes(p: Property | undefined, value: unknown): number | undefined {
  if (!p || p.valueList?.length || !validReading(p,value) || value < 0) return;
  const factor = minuteFactors.get(deviceUnit(p.unit));
  if (factor !== undefined && Number.isFinite(value * factor)) return value * factor;
}
