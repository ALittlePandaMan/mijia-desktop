import type {AppError,ControlResult,Device,DeviceContext,DevicePanel,Property} from './types';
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
export const cupLabel=(ml:number):string=>ml<1000?`${ml}ml`:`${ml/1000}L`;
export interface PurifierDraft {expected:string;cups:PurifierCup[];index:number;sort:boolean}
export interface PurifierView {page:'home'|'cup'|'sort'|'filter'|'functions'|'compatibility'|'pipeline'|'water-mode'|'guide';filter:number;draft?:PurifierDraft;deleteIndex?:number;picker?:{liters:number;ml:number};confirm?:'leave'|'sort'|{delete:number};settingDialog?:{kind:'pipeline'}|{kind:'cup';selected:number}}
export const newPurifierView=():PurifierView=>({page:'home',filter:0});
export function cupDraft(snapshot:PurifierSnapshot,index:number,sort=false):PurifierDraft|undefined{
 if(!snapshot.canEditCups||snapshot.cupSource===null||index<0||index>snapshot.cups.length)return;
 const cups=snapshot.cups.map(c=>({...c}));
 if(!sort&&index===cups.length){const id=[1,2,3,4,5,6].find(id=>!cups.some(c=>c.id===id));if(!id)return;cups.push({id,volumeMl:800});}
 return{expected:snapshot.cupSource,cups,index,sort};
}
interface Transport {save:(context:DeviceContext,expected:string,cups:PurifierCup[])=>Promise<ControlResult>;read:(context:DeviceContext)=>Promise<DevicePanel>}
interface Receipt {pending:boolean;message:string}
const identity=(c:DeviceContext)=>JSON.stringify([c.homeId,c.generation,c.did]);
const error=(e:unknown):AppError=>e&&typeof e==='object'&&'message'in e?e as AppError:{kind:'unknown',message:'杯量保存结果暂未确认。',retryable:true};
/** Drafts never write. Exactly one save per explicit submit; an uncertain result
 * survives closing/reopening and only an explicit live read unlocks editing. */
export class PurifierCommands {
 private records=new Map<string,Receipt>();private key='';private context='';
 constructor(private transport:Transport,private changed:()=>void,private accept:(context:DeviceContext,panel:DevicePanel)=>void,private failed:(e:AppError)=>void){}
 bind(c:DeviceContext,scope:string):void{this.key=JSON.stringify([scope,c.homeId,c.did]);this.context=identity(c);}
 get pending():boolean{return !!this.records.get(this.key)?.pending;}
 get blocked():boolean{return this.records.has(this.key);}
 get message():string{return this.records.get(this.key)?.message??'';}
 async save(context:DeviceContext,draft:PurifierDraft):Promise<boolean>{
  if(this.blocked||identity(context)!==this.context)return false;
  const key=this.key,id=this.context,target=draft.cups.map(c=>({...c})),receipt={pending:true,message:''};this.records.set(key,receipt);this.changed();
  try{const result=await this.transport.save(context,draft.expected,target);
   if(result.panel.did!==context.did||result.panel.model!=='xiaomi.waterpuri.lx32')throw Error('设备标识不匹配，请重新读取。');
   if(this.records.get(key)!==receipt)return false;
   if(this.key===key&&this.context===id)this.accept(context,result.panel);
   if(result.verified&&JSON.stringify(result.panel.purifier?.cups)===JSON.stringify(target)){this.records.delete(key);return this.key===key&&this.context===id;}
   if(result.verified){receipt.message='回读杯量与目标不一致，请重新读取。';return false;}
   receipt.message=result.message;
  }catch(e){const failure=error(e);receipt.message=failure.message;if(this.key===key&&this.context===id)this.failed(failure);}
  finally{receipt.pending=false;this.changed();}return false;
 }
 async refresh(context:DeviceContext):Promise<boolean>{
  if(this.pending||this.context!==identity(context))return false;
  const key=this.key,id=this.context,receipt={pending:true,message:''};this.records.set(key,receipt);this.changed();
  try{const panel=await this.transport.read(context);
   if(panel.did!==context.did||panel.model!=='xiaomi.waterpuri.lx32'||panel.purifier?.cupSource===null||!panel.purifier?.cups.length)throw Error('未能读取当前杯量，请检查设备后重试。');
   this.records.delete(key);if(this.key===key&&this.context===id){this.accept(context,panel);return true;}
  }catch(e){receipt.message=error(e).message;if(this.key===key&&this.context===id)this.failed(error(e));}
  finally{receipt.pending=false;this.changed();}return false;
 }
}
