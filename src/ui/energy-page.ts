import type {DevicePanel,EnergyReport} from '../types';
import { meterEnergyProperty,meterProperty,outletPowerDivisor } from '../energy';
import { propertyReading } from '../panel-layout';
import { missingReadingText,reportedTime } from '../logic';
import { element } from './dom';

const metric=(value:number|null|undefined,label:string,precision=1)=>element('div','energy-metric',
  element('strong',value==null?'reading-unavailable':'',value==null?missingReadingText:value.toFixed(precision)),element('span','',label));
function boundMetric<T extends HTMLElement>(view:T,property:ReturnType<typeof meterProperty>):T{
 if(property){view.dataset.control='Status';view.dataset.siid=String(property.siid);view.dataset.piid=String(property.piid);view.dataset.propertyName=property.name;view.dataset.readingSource=propertyReading(property).source;}
 return view;
}
export function powerReading(panel:DevicePanel|undefined):{value:number|null;source?:string}{
  const prop=meterProperty(panel,'electric-power'),reading=propertyReading(prop);
  return {value:prop?.unit==='watt'&&typeof reading.value==='number'&&Number.isFinite(reading.value)&&reading.value>=0?reading.value/outletPowerDivisor(panel?.model??''):null,source:reading.source==='reported'&&prop?`功率为云端记录 · ${reportedTime(prop)}`:reading.source==='live'?'功率为本次直接读取':undefined};
}
export function energyEntrance(report:EnergyReport|undefined,panel:DevicePanel|undefined,hasHistory:boolean,loading:boolean,readingsOnly=false):HTMLElement {
  const power=powerReading(panel),card=element('section','native-card outlet-energy-card reading-summary-card device-control-unit ui-card');
  card.setAttribute('aria-label','用电信息');
  const consumption=meterProperty(panel,'power-consumption');
  const powerProperty=meterProperty(panel,'electric-power'),powerMetric=boundMetric(metric(power.value,'当前功率(W)'),powerProperty);
  // Every metering outlet uses the same three slots. A live counter's reset
  // semantics cannot be assumed to mean all-time energy or a daily statistic.
  const history = readingsOnly ? [] : [metric(report?.summary.today,'今日用电(度)'),metric(report?.summary.month,'近一月用电(度)')];
  const metrics=[...history];
  if(powerProperty)metrics.push(powerMetric);
  const meter=readingsOnly?meterEnergyProperty(panel):undefined;
  if(meter){
    const {value}=propertyReading(meter);
    const kwh=typeof value==='number'&&Number.isFinite(value)&&value>=0?value/(['watt-hour','Wh'].includes(meter.unit??'')?1000:1):null;
    metrics.push(boundMetric(metric(kwh,'用电量(度)',2),meter));
  }
  if(consumption)for(const view of history)boundMetric(view,consumption);
  if(!hasHistory)for(const view of history)view.setAttribute('aria-description','此型号的云端用电统计协议尚未核实。');
  for(const view of metrics){
    view.querySelector('strong')?.classList.add('reading-summary-value');
    view.querySelector('span')?.classList.add('reading-summary-label');
  }
  const values=element('div','reading-summary-grid',...metrics);
  values.style.setProperty('--reading-columns',String(metrics.length || 1));
  card.append(element('h3','reading-summary-title','用电信息'),values);
  card.dataset.historyAvailable=String(hasHistory);
  const description=loading?'正在读取云端统计…':power.source;
  if(description)card.setAttribute('aria-description',description);
  card.dataset.energyLoading=String(loading);return card;
}
