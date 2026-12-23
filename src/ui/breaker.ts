import type {Device,DevicePanel} from '../types';
import {cardStack,controlRegion,detailPage} from '../ui-kit/layout/detail';
import {readingCard} from '../ui-kit/layout/readings';
import {deviceDetailHeader} from './device-loading';
import {element} from './dom';

const spec='urn:miot-spec-v2:device:electronic-valve:0000A0A7:fiser-bhq2p:1';
export const isBreaker=(device:Device,panel?:DevicePanel)=>device.model==='fiser.valve.bhq2p'&&
 (device.specType??panel?.specType)===spec;
const alarms=[
 ['No Faults','无告警'],['Leakage Alarm','漏电报警'],['Overcurrent Alarm','过流报警'],
 ['Overvoltage Alarm','过压报警'],['Undervoltage Alarm','欠压报警'],['Overtemperature Alarm','过温报警'],
 ['Low-power Alarm','低功率报警'],['Smoke-detector Alarm','烟雾报警'],['Power-outage Alarm','断电报警'],
 ['Charging Protection Alarm','充电保护报警'],
];
const fields=[
 [2,1,'valve-switch','通断状态',null,''],
 [3,3,'electric-power','功率','watt','W'],[3,2,'electric-current','电流','A','A'],
 [3,1,'power-consumption','用电量','kWh','kWh'],[5,9,'temperature','温度','celsius','℃'],
 [5,36,'humidity','湿度','percentage','%'],[5,47,'alert','告警状态',null,''],
] as const;
export function breakerReadings(device:Device,panel?:DevicePanel){
 const current=device.online&&isBreaker(device,panel)&&panel?.specType===spec&&panel.did===device.did&&panel.model===device.model?panel:undefined;
 return fields.map(([siid,piid,name,label,wireUnit,unit])=>{
  const props=current?.services.filter(s=>s.siid===siid).flatMap(s=>s.properties.filter(p=>p.siid===siid&&p.piid===piid));
  const p=props?.length===1?props[0]:undefined;
  const raw=p?.name===name&&p.code===0&&p.access.includes('read')&&!p.pending&&!p.unsupportedReason&&(p.unit??null)===wireUnit?p.value:null;
  let value:number|string|null=null;
  if(name==='valve-switch'&&typeof raw==='boolean')value=raw?'接通':'断开';
  if(typeof raw==='number'&&Number.isFinite(raw)){
   if(name==='alert'){
    const alarm=alarms[raw];
    if(alarm&&p?.valueList?.some(c=>c.value===raw&&c.description===alarm[0]))value=alarm[1];
   }else if(p?.valueRange&&raw>=p.valueRange[0]&&raw<=p.valueRange[1])value=raw;
  }
  return {label,unit,value};
 });
}
export function breakerPage(device:Device,panel:DevicePanel|undefined,back:()=>void){
 const readings=cardStack('',...breakerReadings(device,panel).map(row=>readingCard(row).root));
 return element('div','device-stage',detailPage('page-breaker',deviceDetailHeader(device.name,back,'返回家庭'),controlRegion(null,readings)));
}
