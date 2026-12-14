import {validReading} from './reading-units';
import type {Device,DevicePanel,Property} from './types';
import {detailProperty,detailServices,matchingPanel} from './appliance-details';
import {propertyReading} from './panel-layout';

export function purifierReadings(device:Device,candidate:DevicePanel|undefined){
 const panel=matchingPanel(device,candidate);
 const services=detailServices(panel);
 const numeric=(role:string,serviceNames:string[],units:string[])=>{
  const matches=services.flatMap(service=>{
   if(!serviceNames.includes(service.name))return [];
   const p=detailProperty(service,role);
   return p&&/^(u?int(8|16|32|64)|float|double)$/.test(p.format)&&units.includes(p.unit??'')?[p]:[];
  });
  return matches.length===1?matches[0]:undefined;
 };
 const tds=numeric('tds-out',['tds-sensor','water-purifier'],['','none','ppm']);
 const temperature=numeric('temperature',['water-purifier'],['celsius']);
 const report=device.model==='xiaomi.waterpuri.lx32'&&!panel?.unsupportedReason?panel?.purifier:undefined;
 const read=(property:Property|undefined,fallback:number|null|undefined,valid:(value:number)=>boolean)=>{
  // A fresh cloud report has its own provenance and outranks an in-memory
  // value from an earlier UI poll when the live request does not succeed.
  if(property?.lastReported)property={...property,recentObservation:undefined};
  if(!device.online)return {value:undefined,source:'missing'} as const;
  const reading=propertyReading(property);
  if(property && reading.value!=null && !validReading(property,reading.value))return {value:undefined,source:'missing'} as const;
  const value=reading.value??fallback;
  return typeof value==='number'&&Number.isFinite(value)&&valid(value)?
   {value,source:reading.source==='missing'?'live':reading.source}:{value:undefined,source:'missing'} as const;
 };
 const filters=services.flatMap(service=>{
  if(service.name!=='filter')return [];
  const property=detailProperty(service,'filter-life-level');
  if(!property||!['percentage','%'].includes(property.unit??'')||!/^(u?int(8|16|32|64)|float|double)$/.test(property.format))return [];
  const guide=report?.filters.find(filter=>filter.siid===service.siid);
  const description=service.description.trim();
  const name=guide?.name??(/复合|composite/i.test(description)?'复合滤芯':/反渗透|\bRO\b/i.test(description)?'RO滤芯':
   description&& !/^(?:filter(?: service)?|滤芯)$/i.test(description)?description:'滤芯');
  const reading=read(property,guide?.percent,value=>value>=0&&value<=100);
  const antiFake=detailProperty(service,'anti-fake');
  const blocked=guide?.antiFake===true||antiFake?.code===0&&antiFake.value===true;
  return [{siid:service.siid,name,percent:blocked?undefined:reading.value,source:reading.source}];
 }).sort((a,b)=>a.siid-b.siid);
 return {
  tds,temperature,report,filters,
  tdsReading:read(tds,report?.tds,value=>value>=0&&value<10000),
  temperatureReading:read(temperature,report?.temperature,()=>true),
 };
}
export interface PurifierCup {id:number;volumeMl:number}
export interface PurifierSnapshot {status:'idle'|'busy'|'waiting'|'unknown';tds:number|null;temperature:number|null;fault:number|null;cups:PurifierCup[];cupSource:string|null;cupError:string|null;canEditCups:boolean;editReason:string|null;filters:{siid:number;name:string;description:string;percent:number|null;days:number|null;antiFake:boolean|null}[]}
