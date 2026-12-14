import type {DevicePanel,EnergyReport} from '../types';
import {climateEnergyCounter,currentMonthEnergySelection,meterAddress,meterBindings,meterRows,meterValue,type MeterBinding} from '../energy';
import {dateKey} from '../history';
import {propertyReading} from '../panel-layout';
import {missingReadingText,reportedTime} from '../logic';
import {element} from './dom';

function metric(value: number | null | undefined, label: string, precision = 1): HTMLElement {
  const known = typeof value === 'number' && Number.isFinite(value) && value >= 0;
  const text = known ? value.toLocaleString('en-US',{useGrouping:false,minimumFractionDigits:precision,maximumFractionDigits:6}) : missingReadingText;
  return element('div','energy-metric',
    element('strong','reading-summary-value'+(known?'':' reading-unavailable'),text),
    element('span','reading-summary-label',label));
}

function read(binding: MeterBinding) {
  const p = binding.property;
  const reading = propertyReading(p);
  const source = reading.source === 'reported' ? '云端记录 · '+reportedTime(p)
    : reading.source === 'recent' ? '上次读取' : undefined;
  return {value:meterValue(binding,reading.value),source,origin:reading.source};
}

export function powerReading(panel?: DevicePanel) {
  const power = meterBindings(panel).find(b => b.kind === 'power');
  return power ? read(power) : {value:null,source:undefined};
}

const labels = {power:'当前功率(W)',energy:'用电量(度)',current:'电流(A)',voltage:'电压(V)'};

function readingMetric(binding: MeterBinding, month: boolean): HTMLElement {
  const {property,kind} = binding;
  const reading = read(binding);
  const label = month && kind === 'energy' ? '总共用电(度)' :
    property.name === 'total-power' ? '总功率(W)' : labels[kind];
  const view = metric(reading.value,label,kind === 'energy'?2:1);
  Object.assign(view.dataset,{control:'Status',siid:String(property.siid),piid:String(property.piid),
    propertyName:property.name,readingSource:reading.origin});
  if (reading.source && reading.value !== null) {
    view.append(element('span','reading-summary-label',reading.source));
  }
  return view;
}

export function energyEntrance(report:EnergyReport|undefined,panel:DevicePanel|undefined,hasHistory:boolean,loading:boolean,readingsOnly=false):HTMLElement {
  const month = !!climateEnergyCounter(panel);
  const expected = month ? currentMonthEnergySelection() : {period:'week',date:dateKey(new Date())};
  const summary = report && report.did === panel?.did && report.model === panel.model &&
    report.selection.period === expected.period && report.selection.date === expected.date ? report.summary : undefined;
  const metrics:HTMLElement[] = [];
  if (hasHistory && !readingsOnly) {
    const total = summary?.complete ? summary.month : null;
    if (month) metrics.push(metric(total,'当月用电(度)',2));
    else metrics.push(metric(summary?.today,'今日用电(度)'),metric(total,'近一月用电(度)'));
  }
  const rows = meterRows(panel);
  const order: MeterBinding['kind'][] = month ? ['energy','power','voltage','current'] : ['power','energy','voltage','current'];
  for (const kind of order) {
    if (!rows.has(kind)) continue;
    const binding = rows.get(kind);
    const node=binding ? readingMetric(binding,month) : metric(null,labels[kind]);
    const unresolved=!binding && panel && meterAddress(panel,kind);
    if (unresolved) Object.assign(node.dataset,{siid:String(unresolved.siid),piid:String(unresolved.piid),
      propertyName:unresolved.name,readingSource:'missing'});
    metrics.push(node);
  }
  const card = element('section','native-card outlet-energy-card reading-summary-card device-control-unit ui-card');
  card.setAttribute('aria-label','用电信息');
  const values = element('div','reading-summary-grid',...metrics);
  const columns = metrics.length === 4 ? 2 : Math.min(3,metrics.length);
  values.style.setProperty('--reading-columns',String(columns || 1));
  card.append(element('h3','reading-summary-title','用电信息'),values);
  card.dataset.historyAvailable = String(hasHistory);
  if (loading) card.setAttribute('aria-description','正在读取云端统计…');
  card.dataset.energyLoading = String(loading);
  return card;
}
