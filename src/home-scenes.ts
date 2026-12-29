import {deviceUnit,validReading} from './reading-units';
import {localHour,pointBucket,validHistoryPoint} from './history';
import type {AppError,Device,DeviceContext,DevicePanel,HomeCardEntry,HomeCardIntent,HomeSnapshot,HistoryPoint,Room,SensorHistory} from './types';
import {miotCategory,propertyReading} from './panel-layout';
import {normalizeError} from './logic';
import type {ConsumablesRead} from './scene-consumables';
import {SceneUsageState,type UsageRead} from './scene-usage';

export interface HomeScene {id:string;name:string;roomIds:string[];icon:string|null;common:boolean}
export interface HomeSceneReport {homeId:string;generation:number;scenes:HomeScene[]}
export interface SceneRoom {id:string;name:string;devices:Device[]}
export type EnvironmentMetric='temperature'|'humidity';
export interface EnvironmentReading {
 device:Device;
 temperature:number|null;
 humidity:number|null;
 history?:SensorHistory;
 error?:AppError;
 sources?:Partial<Record<EnvironmentMetric,string>>;
 /** Whether panel inspection confirmed readable temperature/humidity capability (undefined before panel settles). */
 capable?:boolean;
 /** True when verified battery telemetry reports 0% or empty status. */
 batteryDepleted?:boolean;
 /** True when all observed readings are stale (>24h old reported values with no live or recent history). */
 stale?:boolean;
}
export function thermometer(device:Device):boolean {
 return miotCategory(device.specType)==='temperature-humidity-sensor'||['miaomiaoce.sensor_ht.t1','miaomiaoce.sensor_ht.t2'].includes(device.model);
}
const ENVIRONMENT_CANDIDATE_CATEGORIES=new Set([
 'temperature-humidity-sensor','thermometer','weather-sensor',
 'air-monitor','air-quality-sensor','air-quality-monitor',
 'fan','ceiling-fan','air-purifier','humidifier','dehumidifier',
 'air-fresh','fresh-air','ventilator','heater','air-conditioner','thermostat',
]);
const ENVIRONMENT_CANDIDATE_FAMILIES=new Set([
 'sensor_ht','fan','airp','airpurifier','humidifier','derh','airfresh','heater','aircondition','airc','airrtc',
]);
/** Devices that may carry verified temperature/humidity readings in Scenes (online devices only). */
export function environmentCandidate(device:Device):boolean {
 if(!device.online||device.unsupportedReason||device.controlServiceId!=null||device.groupMembers?.length)return false;
 if(thermometer(device))return true;
 const category=miotCategory(device.specType);
 if(category)return ENVIRONMENT_CANDIDATE_CATEGORIES.has(category);
 const family=device.model.split('.')[1]??'';
 return ENVIRONMENT_CANDIDATE_FAMILIES.has(family);
}
export function panelBatteryDepleted(panel:DevicePanel):boolean {
 if(panel.unsupportedReason)return false;
 for(const service of panel.services){
  if(!['battery','single-use-battery','battery-service','ble-battery'].includes(service.name))continue;
  for(const prop of service.properties){
   if(prop.pending||!prop.access.includes('read'))continue;
   const {value}=propertyReading(prop);
   if(prop.name==='battery-level'||prop.name==='ble-battery-level'){
    if(typeof value==='number'&&Number.isFinite(value)&&value<=0)return true;
   }
   if(prop.name==='status'&&typeof value==='number'&&prop.valueList?.length){
    const label=prop.valueList.find(v=>v.value===value)?.description?.toLowerCase()??'';
    if(label.includes('empty')||label.includes('exhaust')||label.includes('no battery'))return true;
   }
  }
 }
 return false;
}
export function consumableBatteryDepleted(consumables:import('./scene-consumables').ConsumablesReport|undefined,did:string):boolean {
 if(!consumables)return false;
 return consumables.items.some(item=>
  item.did===did&&item.kind==='battery'&&item.reading!=null&&
  (item.reading.status==='empty'||(item.reading.unit==='percent'&&item.reading.value!=null&&item.reading.value<=0))
 );
}
function panelEnvironmentBinding(panel:DevicePanel,metric:EnvironmentMetric){
 if(panel.unsupportedReason)return;
 const names=metric==='humidity'?['relative-humidity','humidity']:['temperature'];
 for(const name of ['temperature-humidity-sensor','environment']){
  const bindings=panel.services.filter(s=>s.name===name).flatMap(s=>s.properties
    .filter(p=>names.includes(p.name)&&p.access.includes('read')).map(p=>({s,p})));
  if(!bindings.length)continue;
  if(bindings.length!==1)return;
  const {s,p}=bindings[0];
  if(!Number.isSafeInteger(s.siid)||s.siid<=0||s.siid!==p.siid||!Number.isSafeInteger(p.piid)||p.piid<=0||
    panel.services.filter(other=>other.siid===s.siid).length!==1||s.properties.filter(other=>other.piid===p.piid).length!==1||
    p.pending||p.valueList?.length||deviceUnit(p.unit)!==(metric==='humidity'?'%':'℃'))return;
  return p;
 }
}
export function panelHasEnvironmentCapability(panel:DevicePanel):boolean {
 return !!panelEnvironmentBinding(panel,'temperature')||!!panelEnvironmentBinding(panel,'humidity');
}
function propertyReportedStale(p:import('./types').Property):boolean {
 const reported=p.lastReported;
 if(!reported)return false;
 if(typeof reported.updatedAt==='number'&&typeof reported.retrievedAt==='number'&&
    Number.isFinite(reported.updatedAt)&&Number.isFinite(reported.retrievedAt)&&
    reported.updatedAt>0&&reported.retrievedAt>reported.updatedAt){
  return reported.retrievedAt-reported.updatedAt>24*3600;
 }
 return false;
}
export function historyHasRecentMeasurement(history:SensorHistory|undefined,metric?:EnvironmentMetric,now=Date.now()):boolean {
 if(!history)return false;
 const cutoff=Math.min(history.end,localHour(now/1000)+3600);
 const floor=Math.max(history.start,(Number.isFinite(history.end)?history.end:now/1000)-24*3600);
 for(const channel of history.channels){
  if(metric&&channel.name!==metric)continue;
  for(const point of channel.points){
   if(!validHistoryPoint(channel,point,cutoff))continue;
   if(channel.name==='temperature'&&(point.low< -80||point.high>100))continue;
   if(pointBucket(point)>=floor)return true;
  }
 }
 return false;
}
/** Picks at most one active, connected, non-dead-battery device per room (the first eligible device in room/device order). */
export function selectRoomEnvironmentReadings(
 devices:readonly Device[],
 rooms:readonly Room[],
 readings:ReadonlyMap<string,EnvironmentReading>,
 consumables?:import('./scene-consumables').ConsumablesReport,
 metric?:EnvironmentMetric,
 now=Date.now(),
):EnvironmentReading[] {
 const knownRooms=new Set(rooms.map(r=>r.id));
 const roomKey=(d:Device)=>knownRooms.has(d.roomId)?d.roomId:'?';
 const seenRooms=new Set<string>();
 const selected:EnvironmentReading[]=[];
 for(const device of devices){
  if(!environmentCandidate(device))continue;
  if(consumableBatteryDepleted(consumables,device.did))continue;
  const reading=readings.get(device.did);
  if(!reading||reading.device.model!==device.model||reading.device.specType!==device.specType)continue;
  if(reading.capable===false||reading.batteryDepleted)continue;
  // Wait for non-thermometer appliances (fans, purifiers, etc.) to confirm sensor capability from panel.
  if(!thermometer(device)&&reading.capable!==true)continue;
  const merged:EnvironmentReading={...reading,device};
  if(metric){
   const hasLegend=!!environmentLegend(merged,metric,now);
   const hasCurve=historyHasRecentMeasurement(merged.history,metric,now);
   if(reading.stale&&!hasCurve)continue;
   // If panel already settled without this metric and no recent curve exists, skip so another device in the same room can supply it.
   if(reading.capable===true&&!hasLegend&&!hasCurve)continue;
  }else if(reading.stale&&!historyHasRecentMeasurement(merged.history,undefined,now)){
   continue;
  }
  const key=roomKey(device);
  if(seenRooms.has(key))continue;
  seenRooms.add(key);
  selected.push(merged);
 }
 return selected;
}
export function sceneRooms(devices:readonly Device[],rooms:readonly Room[],cards:readonly HomeCardEntry[],kind:'light'|'curtain'):SceneRoom[]{
 const byCard=new Map<string,HomeCardEntry>();for(const card of cards)if(!byCard.has(card.did))byCard.set(card.did,card);
 const targets=devices.filter(device=>{
  const category=miotCategory(device.specType),card=byCard.get(device.did);
  if(card?.modeAllowed===false)return false;
  return kind==='curtain'?category==='curtain'||card?.kind==='curtain':
    ['light','light-group','switch','relay','control-panel'].includes(category??'')&&card?.kind!=='curtain';
 });
 const known=new Set(rooms.map(r=>r.id)),groups=new Map<string,Device[]>();
 for(const device of targets){const key=known.has(device.roomId)?device.roomId:'?',group=groups.get(key)??[];group.push(device);groups.set(key,group);}
 return [...rooms,{id:'?',name:'未分配'}].flatMap(room=>{const devices=groups.get(room.id);return devices?.length?[{...room,devices}]:[];});
}
export function sceneControlAvailable(device:Device,card:HomeCardEntry|undefined,intent:HomeCardIntent):boolean{
 const kind=intent==='on'||intent==='off'?'power':'curtain';
 return device.online&&!device.sharedReadOnly&&card?.did===device.did&&card.kind===kind&&card.enabled&&card.modeAllowed!==false;
}
export function sceneShortcutGroups(scenes:readonly HomeScene[],rooms:readonly Room[]):{id:string;name:string;scenes:HomeScene[]}[]{
 const known=new Set(rooms.map(room=>room.id)),groups=new Map<string,HomeScene[]>(),global:HomeScene[]=[],unassigned:HomeScene[]=[];
 for(const scene of scenes){
  if(!scene.roomIds.length){global.push(scene);continue;}
  let matched=false;
  for(const id of new Set(scene.roomIds)){if(!known.has(id))continue;matched=true;const group=groups.get(id)??[];group.push(scene);groups.set(id,group);}
  if(!matched)unassigned.push(scene);
 }
 return [{id:'@home',name:'全屋',scenes:global},...rooms.map(room=>({...room,scenes:groups.get(room.id)??[]})),{id:'@unassigned',name:'未分配',scenes:unassigned}].filter(group=>group.scenes.length>0);
}
function environmentSample(panel:DevicePanel,metric:EnvironmentMetric) {
 const p=panelEnvironmentBinding(panel,metric);
 if(!p)return;
 const {value,source}=propertyReading(p);
 if(!validReading(p,value)||(metric==='temperature'&&(value< -80||value>100)))return;
 if(source==='reported'&&propertyReportedStale(p))return;
 return {value,source};
}
export function latestEnvironment(panel:DevicePanel,metric:EnvironmentMetric):number|null {
 return environmentSample(panel,metric)?.value??null;
}
export function environmentSeries(history:SensorHistory|undefined,metric:EnvironmentMetric):[number,number|null][]{
 return environmentHours(history,metric).map(p=>[p.time,p.value]);
}
export function environmentHours(history:SensorHistory|undefined,metric:EnvironmentMetric){
 const channels=history?.channels.filter(c=>c.name===metric);
 if(channels?.length!==1)return [];
 const [channel]=channels;
 const interval=60*60*1000,buckets=new Map<number,{sum:number;count:number}>();
 for(const point of channel.points){
  if(!validHistoryPoint(channel,point,history!.end)||
     (metric==='temperature'&&(point.low< -80||point.high>100)))continue;
  const time=localHour(pointBucket(point))*1000,bucket=buckets.get(time)??{sum:0,count:0};
  bucket.sum+=point.low/2+point.high/2;
  ++bucket.count;
  buckets.set(time,bucket);
 }
 const ordered=[...buckets].sort((a,b)=>a[0]-b[0]);if(!ordered.length)return [];
 const first=ordered[0][0],last=ordered.at(-1)![0];
 const end=Number.isFinite(history?.end)?localHour(history!.end)*1000:last;
 const start=Math.max(first,Number.isFinite(history?.start)?localHour(history!.start)*1000:first,end-24*interval);
 const series:{time:number;value:number|null;carried:boolean}[]=[];let prior:number|null=null;
 for(const [time,bucket]of ordered){if(time>=start)break;if(time+interval<=history!.start*1000)continue;if(bucket.count)prior=Number((bucket.sum/bucket.count).toFixed(1));}
 for(let time=start;time<=end;time+=interval){
  const bucket=buckets.get(time);if(bucket?.count)prior=Number((bucket.sum/bucket.count).toFixed(1));
  series.push({time,value:prior,carried:!bucket?.count&&prior!==null});
 }
 return series;
}

// Only fill gaps in incomplete channels. Never average a cached sample into
// an hour that has already been replaced by this response.
function mergeEnvironmentHistory(previous:SensorHistory|undefined,next:SensorHistory,only?:EnvironmentMetric):SensorHistory {
 if(!previous||previous.did!==next.did||previous.model!==next.model)return next;
 const channels=next.channels.map(channel=>{
  if(channel.complete||!channel.retryable)return channel;
  const old=previous.channels.find(c=>c.name===channel.name&&c.unit===channel.unit);
  if(!old)return channel;
  const bucket=(point:HistoryPoint)=>localHour(pointBucket(point));
  const observed=new Set(channel.points.map(bucket));
  const retained=old.points.filter(p=>p.time>=next.start&&validHistoryPoint(channel,p,next.end)&&!observed.has(bucket(p)));
  return retained.length?{...channel,points:[...retained,...channel.points]}:channel;
 });
 if(only)for(const channel of previous.channels)if(channel.name!==only)channels.push(channel);
 return {...next,channels};
}

// The legend uses one measurement at or before the latest local hour.
// Gateway samples already carry their display hour in bucketTime. Neither
// a carried chart value nor the midpoint of a summary is a measurement.
export function environmentLegend(reading:EnvironmentReading,metric:EnvironmentMetric,now=Date.now()){
 const {device,history}=reading;
 const source=reading.sources?.[metric],value=reading[metric];
 const live=source==='live'&&value!=null&&Number.isFinite(value);
 const channels=history?.channels.filter(c=>c.name===metric);
 if(history&&history.did===device.did&&history.model===device.model&&channels?.length===1){
  const [channel]=channels;
  const cutoff=Math.min(history.end,localHour(now/1000));
  const start=Math.max(history.start,now/1000-86400);
  let latest:HistoryPoint|undefined;
  for(const point of channel.points){
   if(point.low!==point.high||!validHistoryPoint(channel,point,cutoff)||
      (metric==='temperature'&&(point.low< -80||point.high>100)))continue;
   const time=pointBucket(point);
   if(time<start||point.time<history.start)continue;
   if(!latest||time>pointBucket(latest)||(time===pointBucket(latest)&&point.time>latest.time))latest=point;
  }
  const failed=!!reading.error||channel.complete===false||!!channel.error;
  if(live&&(failed||!latest||localHour(pointBucket(latest))<localHour(now/1000)))return {value,label:''};
  if(latest)return {value:latest.low,label:failed?'上次读取':''};
 }
 if(value!=null&&Number.isFinite(value))return {value,label:source==='recent'?'上次读取':''};
}
export interface SceneTransport {
 usage:UsageRead;
 consumables:ConsumablesRead;
 list:(homeId:string,generation:number)=>Promise<HomeSceneReport>;
 run:(homeId:string,generation:number,sceneId:string,requestId:string)=>Promise<void>;
 panel:(context:DeviceContext)=>Promise<DevicePanel>;
 history:(context:DeviceContext,metric?:EnvironmentMetric)=>Promise<SensorHistory>;
 /** Queue an optimistic device intent synchronously, using the same controller as its card. */
 write:(device:Device,intent:HomeCardIntent)=>void;
 refresh:()=>Promise<void>;
}
export class HomeScenesState {
 private epoch=0;private context?:Pick<HomeSnapshot,'homeId'|'generation'>;private listRead?:Promise<void>;private listSettledAt?:number;private environmentRead?:Promise<void>;private environmentTimer?:ReturnType<typeof setTimeout>;private environmentDevices:readonly Device[]=[];
 scenes:HomeScene[]=[];loading=false;error?:AppError;environmentLoading=false;environment=new Map<string,EnvironmentReading>();environmentRevision=0;
 taskStates=new Map<string,{pending:boolean;sent?:boolean;error?:AppError}>();private taskTickets=new Map<string,Set<string>>();roomMessage?:string;
 readonly usage:SceneUsageState;
 constructor(private transport:SceneTransport,private changed:()=>void,private sessionError:(error:AppError)=>void){
  this.usage=new SceneUsageState(transport.usage,changed,transport.consumables,sessionError);
 }
 get pending(){return [...this.taskStates.values()].some(s=>s.pending);}
 private resourcePaused=false;
 setResourcePaused(paused:boolean):void{if(this.resourcePaused===paused)return;this.resourcePaused=paused;this.usage.pause(paused);if(paused)this.stopEnvironment();else if(this.environmentDevices.length)void this.loadEnvironment(this.environmentDevices);}
 reset(){this.usage.reset();++this.epoch;clearTimeout(this.environmentTimer);this.environmentTimer=undefined;this.environmentDevices=[];this.context=undefined;this.listRead=undefined;this.environmentRead=undefined;this.listSettledAt=undefined;this.stopEnvironment();this.environmentDue.clear();this.scenes=[];this.loading=false;this.error=undefined;this.environmentLoading=false;this.environment.clear();++this.environmentRevision;this.taskStates.clear();this.taskTickets.clear();this.roomMessage=undefined;}
 connect(snapshot:Pick<HomeSnapshot,'homeId'|'generation'>){if(this.context?.homeId===snapshot.homeId&&this.context.generation===snapshot.generation)return;this.reset();this.context={homeId:snapshot.homeId,generation:snapshot.generation};}
 async load(force=false):Promise<void>{
  if(!this.context||this.resourcePaused&&!force)return;
  if(this.listRead)return this.listRead;
  if(!force&&this.listSettledAt!==undefined&&Date.now()-this.listSettledAt<60_000)return;
  const context={...this.context},epoch=this.epoch;this.loading=true;this.error=undefined;this.changed();
  const run=async()=>{
   try{
    const report=await this.transport.list(context.homeId,context.generation);
    if(epoch!==this.epoch)return;
    if(report.homeId!==context.homeId||report.generation!==context.generation)
     throw {kind:'staleContext',message:'家庭已切换，请刷新后重试。',retryable:false};
    this.scenes=report.scenes;
   }catch(error){
    if(epoch===this.epoch){this.error=normalizeError(error);this.sessionError(this.error);}
   }finally{
    if(epoch===this.epoch){this.listSettledAt=Date.now();this.loading=false;this.listRead=undefined;this.changed();}
   }
  };
  return this.listRead=run();
 }
 async run(scene:HomeScene):Promise<void>{
  if(!this.context||!this.scenes.some(s=>s.id===scene.id))return;
  const context={...this.context},epoch=this.epoch,ticket=crypto.randomUUID(),tickets=this.taskTickets.get(scene.id)??new Set<string>();
  tickets.add(ticket);this.taskTickets.set(scene.id,tickets);this.taskStates.set(scene.id,{pending:true});
  // Every deliberate click has its own nonce. Acknowledgements never gate another click.
  try{await this.transport.run(context.homeId,context.generation,scene.id,ticket);if(epoch!==this.epoch)return;this.taskStates.set(scene.id,{pending:true,sent:true});void this.transport.refresh();}
  catch(error){if(epoch!==this.epoch)return;const e=normalizeError(error);this.taskStates.set(scene.id,{pending:true,error:e});this.sessionError(e);}
  finally{if(epoch===this.epoch){tickets.delete(ticket);this.taskStates.set(scene.id,{...this.taskStates.get(scene.id),pending:tickets.size>0});if(!tickets.size)this.taskTickets.delete(scene.id);}}
 }
 control(devices:readonly Device[],intent:HomeCardIntent,cards:readonly HomeCardEntry[]):void{
  if(!this.context)return;
  const byId=new Map<string,HomeCardEntry>();
  for(const card of cards)if(!byId.has(card.did))byId.set(card.did,card);
  const targets=devices.filter(d=>sceneControlAvailable(d,byId.get(d.did),intent));if(!targets.length)return;
  const epoch=this.epoch;this.roomMessage=undefined;
  for(const device of targets){if(epoch!==this.epoch)break;this.transport.write(device,intent);}
 }
 private environmentDue=new Map<string,{at:number;retry:boolean;metric?:EnvironmentMetric}>();
 private environmentRun?:AbortController;
 private stopEnvironment(){
  this.environmentRun?.abort();
  this.environmentRun=undefined;
  clearTimeout(this.environmentTimer);
  this.environmentTimer=undefined;
  this.environmentRead=undefined;
  this.environmentLoading=false;
 }
 hideEnvironment(){
  this.environmentDevices=[];
  this.stopEnvironment();
 }
 async loadEnvironment(devices:readonly Device[]):Promise<void>{
  if(!this.context)return;
  const targets=devices.filter(d=>environmentCandidate(d)&&!consumableBatteryDepleted(this.usage.consumables,d.did));
  const identity=(d:Device)=>JSON.stringify([d.did,d.model,d.specType]);
  const keys=new Set(targets.map(identity));
  const unchanged=targets.length===this.environmentDevices.length&&this.environmentDevices.every(d=>keys.has(identity(d)));
  this.environmentDevices=targets;
  if(!unchanged){
   this.stopEnvironment();
   const keep=new Set(targets.flatMap(d=>[identity(d)+'panel',identity(d)+'history']));
   for(const id of this.environmentDue.keys())if(!keep.has(id))this.environmentDue.delete(id);
   for(const [id,reading] of this.environment)if(!keys.has(identity(reading.device)))this.environment.delete(id);
   ++this.environmentRevision;
  }
  // A room move or rename does not invalidate samples or in-flight reads.
  for(const device of targets){
   const reading=this.environment.get(device.did);
   if(reading)this.environment.set(device.did,{...reading,device});
  }
  if(this.resourcePaused||!targets.length)return;
  if(this.environmentRead)return this.environmentRead;
  const context=this.context,controller=new AbortController(),signal=controller.signal;
  this.environmentRun=controller;
  const now=Date.now(),nextHour=(Math.floor(now/3600000)+1)*3600000;
  const due=(key:string)=>(this.environmentDue.get(key)?.at??0)<=now;
  const work=targets.filter(d=>due(identity(d)+'panel')||(due(identity(d)+'history')&&this.environment.get(d.did)?.capable!==false&&!this.environment.get(d.did)?.batteryDepleted));
  const schedule=()=>{
   clearTimeout(this.environmentTimer);
   let at=nextHour;
   for(const d of targets){
    const rec=this.environment.get(d.did);
    at=Math.min(at,this.environmentDue.get(identity(d)+'panel')?.at??nextHour);
    if(rec?.capable!==false&&!rec?.batteryDepleted){
     at=Math.min(at,this.environmentDue.get(identity(d)+'history')?.at??nextHour);
    }
   }
   this.environmentTimer=setTimeout(()=>void this.loadEnvironment(this.environmentDevices),Math.max(0,at-Date.now()));
  };
  if(!work.length){schedule();return;}
  this.environmentLoading=true;
  let cursor=0,halt=false,notified=false;
  const notify=()=>{
   ++this.environmentRevision;
   if(notified)return;
   notified=true;
   queueMicrotask(()=>{notified=false;if(!signal.aborted)this.changed();});
  };
  // Reserve slots up front so slow dedicated sensors keep stable order.
  for(const device of targets)if(!this.environment.has(device.did))
   this.environment.set(device.did,{device,temperature:null,humidity:null});
  notify();
  const read=async(device:Device,part:'panel'|'history')=>{
   const key=identity(device)+part;
   if(!due(key))return;
   const request={...context,did:device.did};
   const scheduled=this.environmentDue.get(key);
   const retry=scheduled?.retry&&scheduled.at>=nextHour-3600000;
   const only=retry?scheduled.metric:undefined;
   let retryMetric:EnvironmentMetric|undefined;
   let again=false;
   try{
    const result=await boundedEnvironmentRead(()=>only?this.transport.history(request,only):this.transport[part](request),signal);
    if(signal.aborted)return;
    const old=this.environment.get(device.did)!;
    if(result.did!==device.did||result.model!==device.model)throw {kind:'staleContext',message:''};
    if(part==='history'&&'channels' in result){
     if(only&&(result.channels.length!==1||result.channels[0].name!==only))throw {kind:'protocol',message:''};
     const failed=result.channels.filter(c=>!c.complete&&c.retryable);
     again=!retry&&failed.length>0;
     if(failed.length===1)retryMetric=failed[0].name;
     const merged=mergeEnvironmentHistory(old.history,result,only);
     this.environment.set(device.did,{...old,history:merged,error:undefined});
    }else if('services' in result&&(!device.specType||result.specType===device.specType)){
     const capable=panelHasEnvironmentCapability(result);
     const batteryDepleted=panelBatteryDepleted(result);
     const t=environmentSample(result,'temperature'),h=environmentSample(result,'humidity');
     const tp=panelEnvironmentBinding(result,'temperature'),hp=panelEnvironmentBinding(result,'humidity');
     const stale=capable&&t===undefined&&h===undefined&&((!!tp&&propertyReportedStale(tp))||(!!hp&&propertyReportedStale(hp)));
     this.environment.set(device.did,{
      ...old,
      temperature:batteryDepleted?null:(t?.value??null),
      humidity:batteryDepleted?null:(h?.value??null),
      sources:batteryDepleted?undefined:{temperature:t?.source,humidity:h?.source},
      capable,
      batteryDepleted,
      stale,
     });
    }else throw {kind:'staleContext',message:''};
   }catch(reason){
    if(signal.aborted)return;
    const error=normalizeError(reason);
    const transient=error.retryable&&['network','timeout','protocol'].includes(error.kind);
    if(['authExpired','permissionDenied','rateLimited','clientWithdrawn'].includes(error.kind))halt=true;
    if(error.kind==='authExpired'){this.stopEnvironment();this.changed();this.sessionError(error);return;}
    again=transient&&!retry;
    const old=this.environment.get(device.did)!;
    if(part==='history'){
     if(only&&old.history&&error.kind!=='staleContext'){
      // The failed channel is already marked incomplete. A failed retry
      // must not poison the healthy sibling or change its legend.
      if(!transient)this.environment.set(device.did,{...old,history:{...old.history,channels:old.history.channels.filter(c=>c.name!==only)}});
     }else this.environment.set(device.did,{...old,history:transient?old.history:undefined,error});
    }
    else this.environment.set(device.did,{...old,temperature:transient?old.temperature:null,humidity:transient?old.humidity:null,
     sources:transient?{temperature:'recent',humidity:'recent'}:undefined});
   }
   if(signal.aborted)return;
   const at=again?Math.min(nextHour,Date.now()+60_000):nextHour;
   this.environmentDue.set(key,{at,retry:at<nextHour,metric:retryMetric});
   notify();
  };
  const worker=async()=>{
   while(cursor<work.length&&!signal.aborted&&!halt){
    const device=work[cursor++];
    if(thermometer(device)){
     await Promise.all([read(device,'panel'),read(device,'history')]);
    }else{
     // Non-thermometer appliances (fans, purifiers, etc.): inspect panel first,
     // and only query cloud history if the device actually exposes temp/humidity and has battery.
     await read(device,'panel');
     const rec=this.environment.get(device.did);
     if(!signal.aborted&&!halt&&rec?.capable&&!rec.batteryDepleted&&!rec.stale){
      await read(device,'history');
     }else if(!signal.aborted){
      this.environmentDue.set(identity(device)+'history',{at:nextHour,retry:false});
     }
    }
   }
  };
  return this.environmentRead=Promise.all([worker(),worker(),worker()]).then(()=>{
   if(signal.aborted)return;
   if(halt)for(const d of targets)for(const part of ['panel','history'])
    this.environmentDue.set(identity(d)+part,{at:nextHour,retry:false});
   this.environmentLoading=false;this.environmentRead=undefined;
   schedule();notify();
  });
 }
}

async function boundedEnvironmentRead(read:()=>Promise<DevicePanel|SensorHistory>,signal:AbortSignal){
 let timer:ReturnType<typeof setTimeout>|undefined;
 let cancel:()=>void=()=>{};
 const deadline=new Promise<never>((_,reject)=>{
  cancel=()=>reject({kind:'staleContext',message:''});
  signal.addEventListener('abort',cancel,{once:true});
  timer=setTimeout(()=>reject({kind:'timeout',message:'读取超时'}),25_000);
 });
 try{return await Promise.race([read(),deadline]);}
 finally{clearTimeout(timer);signal.removeEventListener('abort',cancel);}
}
