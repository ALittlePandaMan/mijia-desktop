import type {DevicePanel,EnergyReport} from '../types';
import {meterBindings,meterRows,meterValue,type MeterBinding} from '../energy';
import {dateKey} from '../history';
import {propertyReading} from '../panel-layout';
import {reportedTime} from '../logic';
import {element} from './dom';

function knownNumber(value: number | null | undefined): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0;
}

function metric(value: number, label: string, precision = 1): HTMLElement {
  const text = value.toLocaleString('en-US',{useGrouping:false,minimumFractionDigits:precision,maximumFractionDigits:6});
  return element('div','energy-metric',
    element('strong','reading-summary-value',text),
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

function powerMetric(binding: MeterBinding): HTMLElement | null {
  const {property} = binding;
  const reading = read(binding);
  if (!knownNumber(reading.value)) return null;
  const view = metric(reading.value,'当前功率(W)',1);
  Object.assign(view.dataset,{control:'Status',siid:String(property.siid),piid:String(property.piid),
    propertyName:property.name,readingSource:reading.origin});
  if (reading.source) {
    view.append(element('span','reading-summary-label',reading.source));
  }
  return view;
}

export function energyEntrance(report:EnergyReport|undefined,panel:DevicePanel|undefined,hasHistory:boolean,loading:boolean,readingsOnly=false):HTMLElement | null {
  const expected = {period:'week',date:dateKey(new Date())};
  const summary = report && report.did === panel?.did && report.model === panel.model &&
    report.selection.period === expected.period && report.selection.date === expected.date ? report.summary : undefined;
  const metrics:HTMLElement[] = [];
  if (hasHistory && !readingsOnly && summary) {
    if (knownNumber(summary.today)) metrics.push(metric(summary.today,'今日用电(度)'));
    if (summary.complete && knownNumber(summary.month)) metrics.push(metric(summary.month,'近一月用电(度)'));
  }
  const power = meterRows(panel).get('power');
  const powerView = power ? powerMetric(power) : null;
  if (powerView) metrics.push(powerView);
  if (!metrics.length) return null;
  const card = element('section','native-card outlet-energy-card reading-summary-card device-control-unit ui-card');
  card.setAttribute('aria-label','用电信息');
  const values = element('div','reading-summary-grid',...metrics);
  values.style.setProperty('--reading-columns',String(metrics.length));
  card.append(element('h3','reading-summary-title','用电信息'),values);
  card.dataset.historyAvailable = String(hasHistory);
  if (loading) card.setAttribute('aria-description','正在读取云端统计…');
  card.dataset.energyLoading = String(loading);
  return card;
}
