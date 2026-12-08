import type {Device,Home,MonitorHome} from './types';
import {api} from './api';
import {normalizeError} from './logic';
import {mergeVisibleOrder,type LocalPreferences} from './local-preferences';
import {monitorEligible} from './monitor';
import {monitorPaneExcluded,monitorPanes,orderMonitorPanes,projectMonitorSelection} from './monitor-panes';
export interface MonitorHousehold{home:Home;devices:Device[];excludedDeviceIds:string[];deviceOrder?:string[];orderRevision?:number;error?:{message:string}|null}
export interface MonitorCatalog{scope:string;generation:number;allHomes:boolean;deviceOrder?:string[];orderRevision?:number;splitLenses?:boolean;homes:MonitorHousehold[];availableHomes?:MonitorHome[];incomplete:boolean;sharedIncomplete?:boolean}
/** Manual browsing includes cameras that were deselected for automatic wall playback. */
export function cameraGroupMembers(view:MonitorCatalog):{home:Home;device:Device}[]{
 const seen=new Set<string>();
 return view.homes.filter(h=>!h.error).flatMap(({home,devices})=>devices.filter(device=>{
  if(seen.has(device.did))return false;
  seen.add(device.did);return true;
 }).map(device=>({home,device})));
}
type MonitorMember={home:Home;device:Device;excluded:boolean;excludedIds:readonly string[]};
export interface MonitorOrderContext {
 scope:string;generation:number;homeId:string|null;homeGeneration?:number;
 deviceIds:readonly string[];savedOrder:readonly string[];revision:number;
}
export interface MonitorOrderRequest {
 scope:string;generation:number;homeId:string|null;homeGeneration?:number;
 deviceIds:string[];baseRevision:number;
}
export interface MonitorOrderUpdate {
 scope:string;generation:number;homeId:string|null;deviceIds:string[];revision:number;saved:boolean;
}

export function orderMonitorIds(availableIds:readonly string[],savedOrder:readonly string[]):string[]{
 const remaining=new Set(availableIds);
 return [...savedOrder.filter(id=>remaining.delete(id)),...remaining];
}

export function monitorMembers(view:MonitorCatalog,homeId?:string,savedOrder?:readonly string[]):MonitorMember[]{
 const homes=view.homes.filter(h=>!h.error&&(homeId===undefined||h.home.id===homeId));
 const members=new Map<string,MonitorMember>();
 for(const {home,devices,excludedDeviceIds} of homes){
  for(const device of devices){
   const previous=members.get(device.did);
   const hidden=excludedDeviceIds.includes(device.did);
   // Use the same first selected route as the backend, even with duplicate membership.
   if(!previous||previous.excluded&&!hidden)members.set(device.did,{home,device,excluded:hidden,excludedIds:excludedDeviceIds});
  }
 }
 const saved=savedOrder??(homeId===undefined?view.deviceOrder:homes[0]?.deviceOrder)??[];
 return orderMonitorIds([...members.keys()],saved).map(id=>members.get(id)!);
}
export function selectedMonitorMembers(view:MonitorCatalog,homeId?:string,savedOrder?:readonly string[],split=false):MonitorMember[]{
 return monitorMembers(view,homeId,savedOrder).filter(({device,excludedIds})=>
  monitorPanes(device,split).some(pane=>!monitorPaneExcluded(device,pane.selection,excludedIds)));
}
export function catalogOrderContext(view:MonitorCatalog,homeId:string|null):MonitorOrderContext|undefined{
 const home=homeId===null?undefined:view.homes.find(row=>row.home.id===homeId);
 if(view.sharedIncomplete||(homeId===null?view.incomplete:!home||home.error))return;
 return {scope:view.scope,generation:view.generation,homeId,
  deviceIds:monitorMembers(view,homeId??undefined,[]).flatMap(({device})=>monitorPanes(device,true).map(pane=>pane.id)),
  savedOrder:(homeId===null?view.deviceOrder:home?.deviceOrder)??[],
  revision:(homeId===null?view.orderRevision:home?.orderRevision)??0};
}
export function snapshotOrderContext(
 scope:string|undefined,generation:number|undefined,homeId:string,homeGeneration:number,devices:readonly Device[],
 savedOrder:readonly string[]=[],revision=0,
):MonitorOrderContext|undefined{
 if(!scope||generation===undefined)return;
 return {scope,generation,homeId,homeGeneration,deviceIds:devices.filter(monitorEligible).flatMap(device=>monitorPanes(device,true).map(pane=>pane.id)),savedOrder,revision};
}

export function adoptCatalogOrder(view:MonitorCatalog|undefined,update:MonitorOrderUpdate):void{
 if(!view||view.scope!==update.scope||view.generation!==update.generation)return;
 if(update.homeId===null){
  if((view.orderRevision??0)>=update.revision)return;
  view.deviceOrder=update.deviceIds;view.orderRevision=update.revision;
 }else{
  const home=view.homes.find(row=>row.home.id===update.homeId);
  if(!home||(home.orderRevision??0)>=update.revision)return;
  home.deviceOrder=update.deviceIds;home.orderRevision=update.revision;
 }
}

export class MonitorOrdering {
 private scope?:string;
 private generation?:number;
 private confirmed=new Map<string|null,MonitorOrderUpdate>();
 private pending=new Map<string|null,{baseRevision:number;deviceIds:string[]}>();
 constructor(private changed:()=>void,private accepted:(update:MonitorOrderUpdate)=>void,
  private save:(request:MonitorOrderRequest)=>Promise<MonitorOrderUpdate>=api.changeMonitorOrder){}
 account(scope?:string):void{
  if(scope===this.scope)return;
  this.scope=scope;this.generation=undefined;this.confirmed.clear();this.pending.clear();
 }
 private valid(scope:string,generation:number):boolean{return scope===this.scope&&generation===this.generation;}
 receive(update:MonitorOrderUpdate):void{
  if(!this.valid(update.scope,update.generation)||update.revision<=(this.confirmed.get(update.homeId)?.revision??0))return;
  this.confirmed.set(update.homeId,update);
  this.accepted(update);
  this.changed();
 }
 reconcile(view:MonitorCatalog):boolean{
  this.observe(view.scope,view.generation);
  if(!this.valid(view.scope,view.generation))return false;
  for(const update of this.confirmed.values())adoptCatalogOrder(view,update);
  this.remember(view.scope,view.generation,null,view.deviceOrder,view.orderRevision);
  for(const home of view.homes)this.remember(view.scope,view.generation,home.home.id,home.deviceOrder,home.orderRevision);
  return true;
 }
 reconcilePreferences(scope:string,view:LocalPreferences,homeId:string|undefined,apply:(update:MonitorOrderUpdate)=>void):void{
  const generation=view.monitorOrderGeneration;
  if(generation===undefined)return;
  this.observe(scope,generation);
  if(!this.valid(scope,generation))return;
  this.remember(scope,generation,null,view.monitorDeviceOrder,view.monitorOrderRevision);
  if(homeId)this.remember(scope,generation,homeId,view.monitor?.deviceOrder,view.monitor?.orderRevision);
  for(const update of this.confirmed.values())apply(update);
 }
 private observe(scope:string,generation:number):void{
  if(scope!==this.scope||this.generation!==undefined&&generation<=this.generation)return;
  this.generation=generation;this.confirmed.clear();this.pending.clear();
 }
 private remember(scope:string,generation:number,homeId:string|null,deviceIds:readonly string[]=[],revision=0):void{
  if(revision>(this.confirmed.get(homeId)?.revision??0)){
   this.confirmed.set(homeId,{scope,generation,homeId,deviceIds:[...deviceIds],revision,saved:true});
  }
 }
 private base(context:MonitorOrderContext):{deviceIds:readonly string[];revision:number}{
  const {scope,generation,homeId,savedOrder,revision}=context;
  this.observe(scope,generation);
  const valid=this.valid(scope,generation);
  if(valid)this.remember(scope,generation,homeId,savedOrder,revision);
  const saved=valid?this.confirmed.get(homeId):undefined;
  return saved&&saved.revision>=context.revision?saved:{deviceIds:context.savedOrder,revision:context.revision};
 }
 order(context:MonitorOrderContext):string[]{
  const base=this.base(context),pending=this.pending.get(context.homeId);
  return orderMonitorPanes(context.deviceIds,this.valid(context.scope,context.generation)&&pending?.baseRevision===base.revision?pending.deviceIds:base.deviceIds);
 }
 busy(context:MonitorOrderContext):boolean{
  return this.valid(context.scope,context.generation)&&this.pending.has(context.homeId);
 }
 async reorder(context:MonitorOrderContext,before:readonly string[],after:readonly string[]):Promise<void>{
  const {scope,generation,homeId,homeGeneration}=context,base=this.base(context);
  if(!this.valid(scope,generation)||this.busy(context)||before.every((id,index)=>id===after[index]))return;
  const all=orderMonitorPanes(context.deviceIds,base.deviceIds);
  const deviceIds=mergeVisibleOrder(all,before,after);
  if(!deviceIds)return;
  const draft={baseRevision:base.revision,deviceIds};
  this.pending.set(homeId,draft);this.changed();
  try{this.receive(await this.save({scope,generation,homeId,homeGeneration,...draft}));}
  catch{/* Restore the most recently confirmed order. */}
  finally{
   if(this.pending.get(homeId)===draft){this.pending.delete(homeId);this.changed();}
  }
 }
}

export async function readMonitorCatalog(force=false,homeId?:string|null):Promise<MonitorCatalog>{
 let view:MonitorCatalog;
 try{view=await api.monitorCatalog(force,homeId);}
 catch(error){
  if(normalizeError(error).kind!=='monitorSessionRenewed')throw error;
  view=await api.monitorCatalog(force,homeId);
 }
 if(typeof homeId==='string'){
  const home=view.homes.find(item=>item.home.id===homeId);
  if(!home)throw {kind:'staleContext',message:'当前账号无法访问此家庭。',retryable:false};
  if(home.error)throw home.error;
 }
 return view;
}
export class MonitorCatalogController{
 data?:MonitorCatalog;loading=false;pending=0;error='';private scope:string|null=null;private epoch=0;private version=0;private flight?:Promise<void>;private queue=Promise.resolve();
 private lastReadAt=0;
 constructor(private changed:()=>void,private transport={load:readMonitorCatalog,change:api.changeMonitorSelection},
  private reconcile:(view:MonitorCatalog)=>boolean=()=>true){}
 setAccount(scope:string|null):void{if(scope===this.scope)return;this.scope=scope;++this.epoch;++this.version;this.data=undefined;this.flight=undefined;this.loading=false;this.pending=0;this.error='';this.lastReadAt=0;}
 loadIfDue():void{
  if(!this.loading&&(!this.data&&!this.error||Date.now()-this.lastReadAt>=300_000))void this.load();
 }
 load(force=false):Promise<void>{
  if(!this.scope)return Promise.resolve();if(this.flight)return this.flight;
  const epoch=this.epoch,version=this.version,scope=this.scope;this.loading=true;this.error='';this.lastReadAt=Date.now();
  const flight=this.transport.load(force).then(data=>{
   if(epoch!==this.epoch||version!==this.version)return;
   if(data.scope!==scope){this.data=undefined;throw new Error('Account changed');}
   if(this.reconcile(data))this.data=data;
  }).catch(()=>{if(epoch===this.epoch)this.error='摄像头列表读取失败，请重试';}).finally(()=>{if(epoch===this.epoch){this.loading=false;if(this.flight===flight)this.flight=undefined;this.changed();}});
  this.flight=flight;this.changed();return flight;
 }
 select(homeId:string,did:string,excluded:boolean):void{
  if(!this.data||!this.scope)return;const before=structuredClone(this.data),epoch=this.epoch,version=++this.version,scope=this.scope;
  const home=this.data.homes.find(h=>h.home.id===homeId);if(!home||!home.devices.some(device=>monitorPanes(device,true).some(pane=>pane.selection===did||device.did===did)))return;
  home.excludedDeviceIds=projectMonitorSelection(home.excludedDeviceIds,did,excluded,home.devices);++this.pending;this.error='';this.changed();
  this.queue=this.queue.catch(()=>{}).then(async()=>{if(epoch!==this.epoch)return;try{const data=await this.transport.change(scope,homeId,did,excluded);if(epoch===this.epoch&&version===this.version&&data.scope===scope&&this.reconcile(data))this.data=data;}catch{if(epoch===this.epoch&&version===this.version){this.reconcile(before);this.data=before;try{const confirmed=await this.transport.load(false);if(epoch===this.epoch&&version===this.version&&confirmed.scope===scope&&this.reconcile(confirmed))this.data=confirmed;}catch{/* Keep the last display until an explicit retry. */}this.error='监控选择保存失败，请重试';}}finally{if(epoch===this.epoch){--this.pending;this.changed();}}});
 }
}
