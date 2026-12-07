import {api} from './api';
import {pluginDigest,type AssetRef,type DeviceView,type Extensions} from './plugin-extensions';
import {pluginEndpointModel} from './peripheral-model';
import {PropertyOperations,type PropertyReply} from './property-operations';
import type {Json} from './types';
import type {CompositeControl} from './ui/plugin-controls';
import {showToast} from './ui/toast';

function equalControlValue(a:Json|undefined,b:Json):boolean {
 return a===b||Array.isArray(a)&&Array.isArray(b)&&a.length===b.length&&a.every((value,index)=>value===b[index]);
}

export interface PluginReport {
 direction:'getFeature'|'setFeature'|'input'|'output';
 id:number;length:number;operations:('read'|'write')[];prefix?:number[];
}
export interface PluginControl extends CompositeControl {
 kind:'switch'|'enum'|'range'|'reading'|'curve'|'color'|'palette'|'action';
 minimumControl?:string;maximumControl?:string;configuration?:string[];readOnly?:boolean;
 metric?:string;hostInfo?:'cpuName'|'cpuSpecs'|'motherboardName'|'biosVersion'|'memorySummary'|'gpuSummary'|'storageSummary'|'osVersion'|'batterySummary';
 ranges?:{min:number;max:number;step:number}[];options?:{label:string;value:number}[];
}
export function boundControlIds(control:PluginControl):string[]{
 return [...new Set([control.minimumControl,control.maximumControl??control.curve?.maximumControl]
  .filter((id):id is string=>id!==undefined))];
}

export function declaredRanges(control:PluginControl, display:(id:string)=>Json|undefined, minimum=-Infinity){
 const lower=control.minimumControl?display(control.minimumControl):-Infinity;
 const upper=control.maximumControl?display(control.maximumControl):Infinity;
 if(typeof lower!=='number'||typeof upper!=='number'||lower>upper)return [];
 return (control.ranges??[]).flatMap(range=>{
  const min=range.min+Math.ceil((Math.max(range.min,minimum,lower)-range.min)/range.step)*range.step;
  const max=range.min+Math.floor((Math.min(range.max,upper)-range.min)/range.step)*range.step;
  return min<=max?[{...range,min,max}]:[];
 });
}

export interface PluginTick {
 label:string;intervalMs:number;reads:string[];writes:string[];stopOn?:string[];
 guard?:{control:string;value:Json};replyOnly?:boolean;afterControl?:string;
}
export interface PluginModel {
 view?:DeviceView; artwork?:AssetRef;
 id:string;name:string;interfaces:{vendorId:number;productId:number;usagePage:number;usage:number;productName?:string}[];
 reports:PluginReport[];controls:PluginControl[];probe?:string;
 tick?:PluginTick;ticks?:Record<string,PluginTick>;
 system?:unknown;authorizationControls?:string[];
 deviceType?:'mouse'|'keyboard'|'controller'|'audio'|'keypad'|'ups'|'other';connection?:'usb'|'receiver'|'bluetooth';bluetoothNames?:string[];
}
export function pluginTasks(model:PluginModel):[string,PluginTick][] {
 return [...(model.tick?[['default',model.tick] as [string,PluginTick]]:[]),...Object.entries(model.ticks??{})];
}
export function internalAutomationControl(model:PluginModel,id:string):boolean {
 return pluginTasks(model).some(([,tick])=>tick.replyOnly&&tick.writes.includes(id));
}
interface Manifest {
 extensions?:Extensions;
 id:string;name:string;version:string;description:string;host:string;devices:PluginModel[];
 probes?:{id:string;reports:PluginReport[]}[];
}
type Origin={kind:'gitHub';source:{repo:string;tag:string;digest:string;curated:boolean}}|{kind:'file';digest:string};
export interface InstalledPlugin {manifest:Manifest;origin:Origin;enabled:boolean;rollback:boolean;settings?:Record<string,Json>}
function bindViews(list:InstalledList):InstalledList {
 for(const plugin of list.installed)for(const model of plugin.manifest.devices){
  const views=plugin.manifest.extensions?.views;
  const view=views&&Object.hasOwn(views,model.id)?views[model.id]:undefined;
  if(view){view.rules=Object.assign(Object.create(null),view.rules);model.view=view;if(view.image)model.artwork={id:plugin.manifest.id,digest:pluginDigest(plugin),path:view.image};}
 }
 return list;
}
interface InstalledList {installed:InstalledPlugin[];broken:{id:string;issue:{kind:string;message:string}}[]}
export interface PluginPreview {id:string;manifest:Manifest;origin:Origin;confirmation?:string|null;restrictedHid?:boolean;bleGattWrite?:boolean;systemAccess?:boolean}
export interface PluginDirectoryEntry {iconPng?:string;id:string;name:string;repo:string;tag:string;version:string;digest:string;description?:string;category?:string}
export interface PluginReleaseVersion {tag:string;version:string}
interface PluginUpdate {id:string;installedDigest:string;latest:PluginReleaseVersion}
interface VersionSelection {
 latest?:PluginReleaseVersion;history:boolean;selected?:string;incompatible?:boolean;
 releases?:PluginReleaseVersion[];loading?:boolean;error?:string;
}
interface UpdateDialog extends VersionSelection {plugin:InstalledPlugin;focusKey:string}
interface InstallDialog extends VersionSelection {
 entry?:PluginDirectoryEntry;preview?:PluginPreview;focusKey:string;step:'select'|'risk'|'type';typed:string;updating?:boolean;
}
export interface PluginEndpoint {id:string;cardId?:string;pluginId:string;modelId:string;bluetooth?:boolean;systemBroker?:boolean;systemAccess?:{read:string[];write:string[];authorize?:string[]}}
export const isPeripheralCardId=(id:string)=>/^@peripheral:[a-f0-9]{64}$/.test(id);
interface Observation {value:Json;options:number[]|null;scope?:string}
interface PluginSubmission {scope:string}
const rejection=():PropertyReply=>({outcome:'rejected',message:''});
const detailRetryDelays=[0,500,1000] as const;
type Action={type:string;[key:string]:unknown};
type PluginTransport=<T>(action:Action)=>Promise<T>;

export class PeripheralControls {
 readonly observed=new Map<string,Observation>();
 private readonly revisions=new Map<string,number>();
 private observationEpoch=0;
 private readonly scopedReadings=new Map<string,Map<string,Observation>>();
 private readonly submitted=new Map<string,{revision:number;scope?:string}>();
 private readonly submissionWaiters=new Set<()=>void>();
 private dpiRemoval?:{stage:number;remaining:number};
 private serial:Promise<unknown>=Promise.resolve();
 private actions=new Set<string>();
 actionPending(id:string){return this.actions.has(id);}
 trigger(control:PluginControl){
  const id=control.id,rule=this.model.view?.rules[id];
  if(control.kind!=='action'||this.needsHardwareAuthorization(id)||this.disposed||this.offline||!this.observed.size||this.actions.has(id)||
   rule&&!this.allowed(id,this.display(rule.source)))return;
  const prerequisites=(control.configuration??[]).flatMap(key=>{
   const state=this.operations.get(key);
   return state?.pending?[{key,revision:state.revision}]:[];
  });
  const prepared=()=>{
   if(this.disposed)return false;
   let waiting=false;
   for(const {key,revision} of prerequisites){
    const state=this.operations.get(key);
    if(!state||state.revision!==revision||state.outcome==='rejected')return false;
    if(this.submitted.get(key)?.revision!==revision){
     if(!state.pending)return false;
     waiting=true;
    }
   }
   return waiting?undefined:true;
  };
  this.actions.add(id);this.changed();
  void this.awaitSubmission(prepared).then(async ready=>{
   if(!ready)return;
   const queued=this.serial.then(async()=>{
    if(!prepared()||this.offline||rule&&!this.allowed(id,this.display(rule.source)))return;
    this.stopTasksFor(id);
    await this.call({type:'write',deviceId:this.id,controlId:id,value:null});
   }).catch(()=>{});
   this.serial=queued;
   await queued;
  }).finally(()=>{
   this.actions.delete(id);
   if(!this.disposed)this.changed();
  });
 }
 private disposed=false;
 hardwareAuthorized=false;
 needsHardwareAuthorization(id:string){return !this.hardwareAuthorized&&!!this.model.authorizationControls?.includes(id);}

 hardwareBusy=false;
 hardwareError='';
 async authorizeHardware(){
  if(this.disposed||this.hardwareBusy)return;
  this.hardwareBusy=true;this.hardwareError='';this.changed();
  try{
   await this.call({type:'authorizeSystem',deviceId:this.id});
   if(!this.disposed){this.hardwareAuthorized=true;void this.loadDetail();}
  }catch(error){
   if(!this.disposed)this.hardwareError=message(error);
  }finally{
   this.hardwareBusy=false;
   if(!this.disposed)this.changed();
  }
 }
 private activeTasks=new Set<string>();
 private busyTasks=new Set<string>();
 get automationActive(){return this.taskActive('default');}
 get automationBusy(){return this.taskBusy('default');}
 taskActive(id:string){return this.activeTasks.has(id);}
 taskBusy(id:string){return this.busyTasks.has(id);}
 private automationTimer?:ReturnType<typeof setTimeout>;
 private observingAutomation=false;
 private automationRevision=0;
 private taskRevisions=new Map<string,number>();
 async setAutomation(active:boolean,id='default'){
  const task=pluginTasks(this.model).find(([key])=>key===id)?.[1];
  if(this.disposed||this.taskBusy(id)||!task||active&&task.writes.some(control=>this.needsHardwareAuthorization(control)))return;
  const revision=(this.taskRevisions.get(id)??0)+1;
  this.taskRevisions.set(id,revision);this.automationRevision++;
  this.busyTasks.add(id);this.changed();
  try{
   const confirmed=await this.call<boolean>({type:'setAutomation',deviceId:this.id,active,
    ...(id==='default'?{}:{taskId:id})});
   if(!this.disposed&&revision===this.taskRevisions.get(id)){
    if(confirmed)this.activeTasks.add(id);else this.activeTasks.delete(id);
   }
  }catch{}finally{
   this.busyTasks.delete(id);
   if(!this.disposed){this.changed();this.scheduleAutomationCheck();}
  }
 }
 observeAutomation(observe:boolean){
  if(this.observingAutomation!==observe)this.automationRevision++;
  this.observingAutomation=observe;
  clearTimeout(this.automationTimer);
  if(observe&&(pluginTasks(this.model).length||this.hasTelemetryToRefresh))
   void this.checkAutomation();
 }
 private async checkAutomation(){
  const revision=this.automationRevision;
  try{
   const states=await Promise.all(pluginTasks(this.model).filter(([id])=>!this.taskBusy(id))
    .map(async ([id])=>[id,await this.call<boolean>({type:'automationStatus',deviceId:this.id,
     ...(id==='default'?{}:{taskId:id})})] as const));
   if(this.disposed||!this.observingAutomation||revision!==this.automationRevision)return;
   let changed=false;
   for(const [id,active] of states){
    if(this.taskActive(id)===active)continue;
    if(active)this.activeTasks.add(id);else this.activeTasks.delete(id);
    changed=true;
   }
   if(changed)this.changed();
   this.refreshTelemetry();
   if(this.activeTasks.size)void this.load('summary',true);
  }catch{}finally{this.scheduleAutomationCheck();}
 }
 private scheduleAutomationCheck(){
  clearTimeout(this.automationTimer);
  if(this.observingAutomation&&!this.disposed&&(this.activeTasks.size||this.hasTelemetryToRefresh)){
   const intervals=pluginTasks(this.model).filter(([id])=>this.taskActive(id)).map(([,task])=>task.intervalMs);
   this.automationTimer=setTimeout(()=>void this.checkAutomation(),Math.max(2000,Math.min(3000,...intervals)));
  }
 }
 private stopTasksFor(control:string){
  for(const [id,task] of pluginTasks(this.model)){
   if(!(task.stopOn?.includes(control)||task.writes.includes(control)))continue;
   this.activeTasks.delete(id);
   this.taskRevisions.set(id,(this.taskRevisions.get(id)??0)+1);
   this.automationRevision++;
  }
  this.scheduleAutomationCheck();
 }
 private loading?:Promise<void>;
 private readonly queuedReads=new Set<string>();
 private readonly quietReads=new Set<string>();
 private readonly staticReads=new Set<string>();
 private readonly hostInfoControls:ReadonlySet<string>;
 private readonly summaryControls:readonly string[];
 private readonly hasSettings:boolean;
 initialReadComplete=false;
 detailState:'unread'|'loading'|'ready'|'unavailable'='unread';
 private detailRevision=0;
 private detailTask?:Promise<void>;
 private cancelDetailWait?:()=>void;
 private readonly drafts=new Map<string,string>();
 private readonly operations:PropertyOperations;

 constructor(readonly model:PluginModel,private readonly id:string,private readonly call:PluginTransport,private readonly changed:()=>void,summaryOnly=false){
  const ids=model.controls.filter(control=>control.kind!=='action'&&!internalAutomationControl(model,control.id)).map(control=>control.id);
  const summary=[model.view?.connection,model.view?.battery,...(model.view?.summary??[])].filter((id):id is string=>id!==undefined);
  this.summaryControls=summaryOnly?(summary.length?[...new Set(summary)]:ids.slice(0,1)):ids;
  this.hostInfoControls=new Set(model.controls.filter(control=>control.hostInfo).map(control=>control.id));
  this.hasSettings=model.controls.some(control=>!control.hostInfo&&control.id!==this.link&&control.id!==model.view?.battery);
  this.operations=new PropertyOperations((key,value)=>this.submit(key,value),(key,target)=>this.confirm(key,target),()=>{
   this.notifySubmission();changed();
  });
 }
 private get stages(){return this.model.view?.stages;}
 private get link(){return this.model.view?.connection;}
 private get live(){return this.model.view?.online;}
 get offline(){const link=this.link;return link!==undefined&&this.observed.has(link)&&this.observed.get(link)?.value!==this.live;}
 private stageKey(id:string){const s=this.stages;return !!s&&(id===s.active||id===s.count||id===s.remove||s.slots.includes(id));}
 private dependencies(source:string){
  return Object.entries(this.model.view?.rules??{}).filter(([,r])=>r.source===source).map(([key])=>key);
 }
 private allowed(id:string,value:Json|undefined){return this.model.view?.rules[id]?.allowed.some(v=>v===value)??true;}
 private scopedKey(id:string,confirmed=false){
  const rule=this.model.view?.rules[id];if(!rule?.scoped)return;
  const value=confirmed?this.observed.get(rule.source)?.value:this.display(rule.source);
  return value===undefined?undefined:JSON.stringify([rule.source,value]);
 }
 get needsConnectionCheck(){
  const key=this.model.view?.readiness;
  return this.initialReadComplete&&!this.loading&&!this.detailTask&&(!this.observed.size||this.offline||!!key&&!this.observed.has(key));
 }
 controlObservation(id:string){
  if(!this.model.view?.rules[id]?.scoped)return this.observed.get(id);
  const key=this.scopedKey(id);
  return key?this.scopedReadings.get(key)?.get(id):undefined;
 }
 detailControl(id:string){
  const control=this.model.controls.find(control=>control.id===id);
  if(!control)return;
  const rule=this.model.view?.rules[id];
  const observation=this.controlObservation(id);
  const displayed=this.display(id);
  return {control,displayed,confirmed:observation?.value,pending:!!this.operations.get(id)?.pending,
   options:observation?.options,
   ranges:control.kind==='range'?declaredRanges(control,key=>this.display(key)):undefined,
   maximum:this.display(control.curve?.maximumControl??''),
   blocked:this.disposed||this.offline||this.needsHardwareAuthorization(id)||!!control.readOnly||
    !!rule&&!this.allowed(id,this.display(rule.source))||
    (control.kind==='action'?this.actionPending(id)||!this.observed.size:!rule?.scoped&&displayed===undefined)};
 }
 requestDetailRead(ids:string[]){
  if(this.disposed||this.detailState!=='ready')return;
  return this.load('all',true,ids);
 }
 display(id:string):Json|undefined{
  const cell=this.operations.get(id);
  const rule=this.model.view?.rules[id];
  if(rule?.scoped){
   if(!this.allowed(id,this.display(rule.source)))return;
   return cell?.pending?cell.target:this.scopedReadings.get(this.scopedKey(id)!)?.get(id)?.value;
  }
  const removal=this.dpiStageListUpdating?this.dpiRemoval:undefined;
  const stages=this.stages;
  if(removal && stages){
   if(id===stages.active)return Math.min(removal.stage,removal.remaining);
   const stage=stages.slots.indexOf(id)+1;
   if(stage>=removal.stage&&stage<=removal.remaining)return this.observed.get(stages.slots[stage])?.value;
  }
  return cell?.pending?cell.target:this.observed.get(id)?.value;
 }
 get dpiStageListUpdating(){return !!this.stages?.count && !!this.operations.get(this.stages.count)?.pending;}
 get canChangeDpiStageList(){
  return !this.operations.entries().some(([id,cell])=>cell.pending&&(id===this.stages?.value||this.stageKey(id)));
 }
 removeDpiStage(){
  const binding=this.stages;if(!binding?.count||!binding.remove)return;
  const stage=this.display(binding.active),count=this.display(binding.count);
  if(this.disposed||!this.canChangeDpiStageList||this.offline||

    typeof stage!=='number'||typeof count!=='number'||count<=1||stage<1||stage>count)return;
  this.dpiRemoval={stage,remaining:count-1};
  this.operations.write(binding.count,count-1,count);
 }
 loadDetail(opening=false):Promise<void>{
  if(this.disposed)return Promise.resolve();
  if(this.detailTask)return this.detailTask;
  if(opening){
   this.detailRevision++;
   this.staticReads.clear();
   this.detailState='loading';
  }
  const task=this.readDetail(this.detailRevision).finally(()=>{
   if(this.detailTask===task)this.detailTask=undefined;
  });
  this.detailTask=task;
  return task;
 }
 private async readDetail(revision:number){
  const delays=this.detailState==='loading'?detailRetryDelays:[0];
  const link=this.link;
  const current=()=>!this.disposed&&this.detailRevision===revision;
  for(const delay of delays){
   if(delay)await this.waitForDetailRetry(delay);
   if(!current())return;
   await this.load('all',this.detailState==='ready');
   if(!current()||this.detailState==='ready')return;
   const readable=(!link||this.display(link)===this.live)&&(!this.hasSettings||this.model.controls.some(control=>
    control.id!==this.link&&control.id!==this.model.view?.battery&&this.observed.has(control.id)));
   if(readable){this.detailState='ready';this.changed();return;}
  }
  if(this.detailState!=='unavailable'){this.detailState='unavailable';this.changed();}
 }
 private waitForDetailRetry(delay:number):Promise<void>{
  return new Promise(resolve=>{
   const finish=()=>{clearTimeout(timer);this.cancelDetailWait=undefined;resolve();};
   const timer=setTimeout(finish,delay);
   this.cancelDetailWait=finish;
  });
 }
 private cancelDetailLoad(){
  this.detailRevision++;
  this.cancelDetailWait?.();
  this.detailTask=undefined;
 }
 pauseDetailLoad(){
  if(this.detailState==='loading')this.cancelDetailLoad();
 }
 load(scope:'summary'|'all'='all',quiet=false,selected?:string[]):Promise<void>{
  if(this.disposed)return Promise.resolve();
  const keys=selected??(scope==='summary'?this.summaryControls:this.model.controls.filter(control=>control.kind!=='action'&&!internalAutomationControl(this.model,control.id)).map(control=>control.id));
  const ordered=new Set<string>();
  const add=(key:string)=>{if(ordered.has(key))return;const rule=this.model.view?.rules[key];if(rule)add(rule.source);ordered.add(key);};
  if(this.link)add(this.link);
  for(const key of keys)add(key);
  for(const id of ordered){
   if(id===this.stages?.remove||this.staticReads.has(id))continue;
   if(!quiet)this.quietReads.delete(id);
   else if(!this.queuedReads.has(id))this.quietReads.add(id);
   this.queuedReads.add(id);
  }
  return this.loading??=this.drainReads();
 }
 private get hasTelemetryToRefresh(){
  return this.model.controls.some(control=>control.metric);
 }
 private refreshTelemetry(){
  if(this.offline)return;
  for(const control of this.model.controls){
   if(!control.metric)continue;
   if(!this.queuedReads.has(control.id))this.quietReads.add(control.id);
   this.queuedReads.add(control.id);
  }
  if(this.queuedReads.size&&!this.loading)this.loading=this.drainReads();
 }
 private async drainReads(){
  // Defer the first read until the shared promise is assigned, even for an empty manifest.
  await Promise.resolve();
  let quietChanged=false;
  try{
   while(!this.disposed&&this.queuedReads.size){
    const id=this.queuedReads.values().next().value!;
    this.queuedReads.delete(id);
    const quiet=this.quietReads.delete(id);
    if(this.dpiStageListUpdating&&this.stageKey(id))continue;
    const staticField=this.hostInfoControls.has(id);
    const detailRevision=this.detailRevision;
    if(staticField){
     if(this.staticReads.has(id))continue;
     this.staticReads.add(id);
    }
    try{
     const result=await this.read(id,quiet?()=>{quietChanged=true;}:undefined);
     if(id===this.link&&result&&result.value!==this.live)this.clearDisconnectedReadings();
    }
    catch(error){
     if(staticField&&detailRevision!==this.detailRevision)continue;
     if(!this.disposed&&(!quiet||this.model.controls.some(control=>control.id===id&&(control.metric||control.hostInfo))||id===this.link&&(error as {kind?:string})?.kind!=='staleContext')){
      if(id===this.link){
       const hadConnection=this.observed.delete(id);
       this.clearDisconnectedReadings();
       if(hadConnection)this.readingsChanged();
      }else if(!this.operations.get(id)?.pending&&this.observed.delete(id)){
       const key=this.scopedKey(id,true);
       if(key)this.scopedReadings.get(key)?.delete(id);
       this.readingsChanged();
      }
     }
     if(id===this.link&&quiet){this.queuedReads.clear();this.quietReads.clear();}
    }
    if(!this.initialReadComplete&&!this.disposed&&!this.summaryControls.some(key=>this.queuedReads.has(key))){
     this.initialReadComplete=true;this.readingsChanged();
    }
   }
  }finally{
   this.loading=undefined;
   if(!this.initialReadComplete&&!this.disposed){this.initialReadComplete=true;this.readingsChanged();}
   else if(quietChanged&&!this.disposed)this.readingsChanged();
  }
 }
 private readingsChanged(){if(this.detailState!=='loading')this.changed();}
 private clearDisconnectedReadings(){
  ++this.observationEpoch;
  this.queuedReads.clear();
  this.quietReads.clear();
  const changed=[...this.observed.keys()].some(key=>key!==this.link)||!!this.operations.pendingCount;
  for(const key of this.observed.keys())if(key!==this.link)this.observed.delete(key);
  this.scopedReadings.clear();
  this.submitted.clear();
  this.dpiRemoval=undefined;
  this.operations.reset();
  this.notifySubmission();
  if(changed)this.readingsChanged();
 }
 stopDetailReads(){
  this.cancelDetailLoad();this.detailState='unread';
  for(const id of this.queuedReads)if(!this.summaryControls.includes(id)){this.queuedReads.delete(id);this.quietReads.delete(id);}
 }
 write(control:PluginControl,value:Json){
  const id=control.id,current=this.display(id);
  const rule=this.model.view?.rules[id],scope=this.scopedKey(id);
  const observed=scope?this.scopedReadings.get(scope)?.get(id):this.observed.get(id);
  if(this.disposed||this.offline||control.readOnly||this.needsHardwareAuthorization(id)||control.kind==='reading'||control.kind==='action'||equalControlValue(current,value)||
   rule&&!this.allowed(id,this.display(rule.source))||
   internalAutomationControl(this.model,id)||
   control.kind==='enum'&&observed?.options&&(typeof value!=='number'||!observed.options.includes(value))||
   (!rule?.scoped && (!observed||current===undefined)))return;
  if(control.kind==='range'&&boundControlIds(control).length&&
   (typeof value!=='number'||!declaredRanges(control,id=>this.display(id)).some(range=>
    value>=range.min&&value<=range.max&&(value-range.min)%range.step===0)))return;
  if(id===this.stages?.count){
   if(!this.canChangeDpiStageList)return;
   this.dpiRemoval=undefined;
  }else if(this.dpiStageListUpdating&&(id===this.stages?.value||this.stageKey(id)))return;
  this.stopTasksFor(id);
  const dependencies=[...new Set([...(rule?[rule.source]:[]),...boundControlIds(control)])];
  const pending=dependencies.flatMap(key=>{
   const revision=this.operations.get(key);
   return revision?.pending?[{key,revision:revision.revision}]:[];
  });
  {
   for(const key of this.dependencies(id)){
    const previous=this.operations.get(key);
    if(previous?.pending)this.operations.reject(key,previous.revision);
   }
  }
  this.operations.write(id,value,observed?.value??null,pending);
 }
 numericDraft(id:string){return this.drafts.get(id);}
 setNumericDraft(id:string,value:string|undefined){if(value===undefined)this.drafts.delete(id);else this.drafts.set(id,value);}
 dispose(){this.disposed=true;this.observeAutomation(false);this.cancelDetailLoad();this.operations.reset();this.notifySubmission();this.observed.clear();this.revisions.clear();this.drafts.clear();this.queuedReads.clear();this.quietReads.clear();this.scopedReadings.clear();this.submitted.clear();}
 private notifySubmission(){for(const notify of this.submissionWaiters)notify();}
 private submissionReady(id:string,revision:number):boolean|undefined{
  const current=this.operations.get(id);
  if(this.disposed||!current?.pending||revision!==current.revision)return false;
  let waiting=false;
  for(const dependency of current.dependencies??[]){
   const prerequisite=this.operations.get(dependency.key);
   if(prerequisite?.revision!==dependency.revision||prerequisite.outcome==='rejected')return false;
   if(this.submitted.get(dependency.key)?.revision!==dependency.revision){
    if(!prerequisite.pending)return false;
    waiting=true;
   }
  }
  return waiting?undefined:true;
 }
 private waitForSubmission(id:string,revision:number):Promise<boolean>{
  return this.awaitSubmission(()=>this.submissionReady(id,revision));
 }
 private awaitSubmission(check:()=>boolean|undefined):Promise<boolean>{
  return new Promise(resolve=>{
   const notify=()=>{
    const state=check();
    if(state===undefined)return;
    this.submissionWaiters.delete(notify);
    resolve(state);
   };
   this.submissionWaiters.add(notify);
   notify();
  });
 }
 private async submit(id:string,value:Json):Promise<PropertyReply>{
  const revision=this.operations.get(id)?.revision;
  if(revision===undefined)return rejection();
  const ready=this.submissionReady(id,revision);
  if(ready===false||ready===undefined&&!await this.waitForSubmission(id,revision))return rejection();
  const run=this.serial.then(async()=>{
   if(!this.submissionReady(id,revision))return rejection();
   const removal=id===this.stages?.count?this.dpiRemoval:undefined;
   try{
    const receipt=await this.call<PluginSubmission|null>({type:'write',deviceId:this.id,
     controlId:removal?this.stages!.remove:id,value:removal?removal.stage:value});
    this.submitted.set(id,{revision,scope:receipt?.scope});
    // A linked action consumes the configuration only after its local write was accepted.
    const item=this.model.view?.sections?.flatMap(section=>section.items).find(item=>item.controls[0]===id);
    if(item && !this.disposed && this.operations.get(id)?.revision===revision){
     const task=item.taskOption;
     if(task && this.taskActive(task.id)!==(value===task.value)){
      await this.setAutomation(value===task.value,task.id);
     }
     if(item.applyAction && value!==task?.value && !this.disposed){
      const action=this.model.controls.find(c=>c.id===item.applyAction && c.kind==='action');
      const rule=action&&this.model.view?.rules[action.id];
      if(action && !this.needsHardwareAuthorization(action.id) && (!rule||this.allowed(action.id,this.display(rule.source)))){
       this.stopTasksFor(action.id);
       await this.call({type:'write',deviceId:this.id,controlId:action.id,value:null});
      }
     }
    }
   }catch{this.operations.reject(id,revision);return rejection();}
   this.notifySubmission();
   return {outcome:'pending',message:''} satisfies PropertyReply;
  });
  this.serial=run;
  return run;
 }
 private async read(id:string,notify=()=>this.readingsChanged(),scope?:string):Promise<Observation|undefined>{
  const epoch=this.observationEpoch;
  const detailRevision=this.hostInfoControls.has(id)?this.detailRevision:undefined;
  const version=(this.revisions.get(id)??0)+1;
  const started=this.operations.get(id)?.revision;
  const stageRevision=this.stageKey(id)?this.operations.get(this.stages?.count??'')?.revision:undefined;
  const rule=this.model.view?.rules[id];
  const effect=this.scopedKey(id,true);
  if(rule?.scoped && (!effect||effect!==this.scopedKey(id)||!this.allowed(id,this.display(rule.source))))return;
  this.revisions.set(id,version);
  let reading:Observation;
  try{reading=await this.call<Observation>({type:'read',deviceId:this.id,controlId:id});}
  catch(error){
   if(!this.disposed&&this.hardwareAuthorized&&(error as {kind?:string})?.kind==='pluginHardwareAuthorization'){
    this.hardwareAuthorized=false;this.changed();
   }
   throw error;
  }
  if(this.disposed||epoch!==this.observationEpoch||detailRevision!==undefined&&detailRevision!==this.detailRevision||
   version!==this.revisions.get(id)||started!==this.operations.get(id)?.revision||
   this.stageKey(id)&&(this.dpiStageListUpdating||stageRevision!==this.operations.get(this.stages?.count??'')?.revision)||
   rule?.scoped&&(effect!==this.scopedKey(id,true)||effect!==this.scopedKey(id)))return;
  if(scope!==undefined&&reading.scope!==scope)throw {kind:'staleContext'};
  let previous=this.observed.get(id);
  if(effect){
   let readings=this.scopedReadings.get(effect);
   if(!readings){readings=new Map();this.scopedReadings.set(effect,readings);}
   previous=readings.get(id);readings.set(id,reading);
  }
  this.observed.set(id,reading);
  if(!previous||JSON.stringify(previous)!==JSON.stringify(reading))notify();
  return reading;
 }
 private async confirmDpiStages(target:Json,scope?:string):Promise<PropertyReply>{
  const revision=this.operations.get(this.stages?.count??'')?.revision;
  const read=async(controlId:string)=>{
   const reading=await this.call<Observation>({type:'read',deviceId:this.id,controlId});
   if(scope!==undefined&&reading.scope!==scope)throw {kind:'staleContext'};
   return reading;
  };
  const binding=this.stages!;
  const count=await read(binding.count!);
  if(count.value!==target||typeof count.value!=='number'||!Number.isInteger(count.value)||count.value<1||count.value>binding.slots.length)return {outcome:'pending',actual:count.value,message:''};
  const keys=[binding.active,...binding.slots.slice(0,count.value)];
  const readings=await Promise.all(keys.map(read));
  const current=this.operations.get(binding.count!);
  if(this.disposed||!current?.pending||current.revision!==revision)return {outcome:'pending',message:''};
  this.observed.set(binding.count!,count);
  for(const [i,key] of keys.entries())this.observed.set(key,readings[i]);
  for(const key of binding.slots.slice(count.value))this.observed.delete(key);
  this.dpiRemoval=undefined;
  return {outcome:'confirmed',actual:count.value,message:''};
 }
 private async confirm(id:string,target:Json):Promise<PropertyReply>{
  const submission=this.submitted.get(id);
  const scope=submission?.revision===this.operations.get(id)?.revision?submission?.scope:undefined;
  if(this.stages?.count===id)return this.confirmDpiStages(target,scope);
  const reading=await this.read(id,undefined,scope);
  if(!reading)return {outcome:'pending',message:''};
  const actual=reading.value;
  if(equalControlValue(actual,target)){
   const dependent=this.dependencies(id);
   for(const key of dependent){
    if(!this.model.controls.some(control=>control.id===key)||this.operations.get(key)?.pending)continue;
    void this.read(key).catch(()=>{});
   }
  }
  return {outcome:equalControlValue(actual,target)?'confirmed':'pending',actual,message:''};
 }
}

const action=(session:string)=> <T>(request:Action)=>api.pluginAction<T>(session,request);
export class PluginsController {
 installed:InstalledList={installed:[],broken:[]};
 directory:PluginDirectoryEntry[]=[];
 endpoints:PluginEndpoint[]=[];
 tab:'installed'|'discover'='installed';
 sessions=new Map<string,PeripheralControls>();
 installDialog?:InstallDialog;
 confirmation?:{message:string;label:string;apply:()=>void;focusKey?:string;modal:boolean};
 updateDialog?:UpdateDialog;
 private readonly updates=new Map<string,PluginUpdate>();
 private readonly manualChecks=new Set<string>();
 private checkedStartup=false;
 settingsPluginId?:string;
 settingsFocusKey?:string;
 search={installed:'',discover:''};
 error='';
 discoveryError='';
 scanError='';
 private surface?:{kind:'settings'|'workspace'|'room'};
 private lifecycle:Promise<unknown>=Promise.resolve();
 private inventoryRevision=0;
 ready=false;
 busy=false;
 directoryLoading=false;
 scanned=false;
 private directoryRequested=false;
 private token?:string;
 private scanTimer?:ReturnType<typeof setTimeout>;
 private linkTimer?:ReturnType<typeof setTimeout>;
 private scanBusy=false;
 private scanAgain=false;
 private watching=false;
 private watchAvailable=true;
 private settingsEpoch=0;
 private detailId?:string;
 private paused=false;

 constructor(private readonly changed:()=>void){}

 get enabledPlugins(){return this.installed.installed.filter(plugin=>plugin.enabled);}
 detailToken(id:string){return this.detailId===id&&!this.paused?this.token:undefined;}
 setDetail(id?:string){
  if(this.detailId===id)return;
  if(this.detailId){
   const previous=this.sessions.get(this.detailId);
   previous?.stopDetailReads();previous?.observeAutomation(false);
  }
  this.detailId=id;
  if(id){
   const current=this.sessions.get(id);
   current?.observeAutomation(true);
   void current?.loadDetail(true).then(()=>this.scheduleLinkCheck());
  }
 }
 setPaused(paused:boolean){
  if(this.paused===paused)return;
  this.paused=paused;
  clearTimeout(this.scanTimer);
  clearTimeout(this.linkTimer);this.linkTimer=undefined;
  if(paused){
   if(this.detailId)this.sessions.get(this.detailId)?.pauseDetailLoad();
   return;
  }
  if(!this.surface)return;
  if(!this.token){void this.open();return;}
  this.syncDiscovery();
  if(this.surface.kind!=='room')return;
  void Promise.all(this.endpoints.map(({id})=>{
   const session=this.sessions.get(id);
   return id===this.detailId?session?.loadDetail():session?.load('summary',true);
  })).then(()=>this.scheduleLinkCheck());
 }
 async loadInstalled(){
  const revision=++this.inventoryRevision;
  try{
   const list=await action(crypto.randomUUID())<InstalledList>({type:'inventory'});
   if(revision===this.inventoryRevision){this.installed=bindViews(list);this.changed();}
  }catch{/* Plugin settings can retry and show a local storage error. */}
  if(!this.checkedStartup){
   this.checkedStartup=true;
   void this.checkStartupUpdates();
  }
 }
 private async checkStartupUpdates(){
  try{
   const updates=await action(crypto.randomUUID())<PluginUpdate[]>({type:'checkUpdates'});
   for(const update of updates)if(!this.manualChecks.has(update.id))this.updates.set(update.id,update);
   if(updates.length&&this.surface?.kind==='settings')this.changed();
  }catch{/* Startup checks stay quiet while GitHub is unavailable. */}
 }
 availableUpdate(plugin:InstalledPlugin):PluginReleaseVersion|undefined{
  const digest=plugin.origin.kind==='gitHub'?plugin.origin.source.digest:plugin.origin.digest;
  const update=this.updates.get(plugin.manifest.id);
  return update?.installedDigest===digest?update.latest:undefined;
 }
 async checkUpdate(id:string){
  const epoch=this.settingsEpoch;
  await this.manage(async send=>{
   const [update]=await send<PluginUpdate[]>({type:'checkUpdates',id});
   this.manualChecks.add(id);
   this.acceptUpdate(id,update);
   if(epoch===this.settingsEpoch)showToast(document.body,update?'插件更新可用。':'已安装最新插件版本。');
  },true);
 }
 private acceptUpdate(id:string,update?:PluginUpdate){
  if(update)this.updates.set(id,update);
  else this.updates.delete(id);
 }
 showUpdate(plugin:InstalledPlugin,focusKey:string){
  const latest=this.availableUpdate(plugin);
  if(this.busy||(!latest&&plugin.origin.kind!=='gitHub'))return;
  const dialog={plugin,latest,focusKey,history:!latest};
  this.error='';this.installDialog=undefined;this.confirmation=undefined;this.updateDialog=dialog;
  if(latest)this.changed();
  else void this.loadReleaseHistory(dialog);
 }
 chooseReleaseHistory(history:boolean){
  const dialog=this.updateDialog??this.installDialog;
  if(!dialog||this.busy)return;
  dialog.history=history;dialog.error=undefined;dialog.incompatible=false;
  if(history&&!dialog.releases&&!dialog.loading)void this.loadReleaseHistory(dialog);
  else this.changed();
 }
 selectRelease(tag:string){
  const dialog=this.updateDialog??this.installDialog;
  if(!dialog||this.busy||!dialog.releases?.some(item=>item.tag===tag))return;
  if(dialog.selected===tag)return;
  dialog.selected=tag;dialog.error=undefined;dialog.incompatible=false;
  this.settingsFocusKey='plugins-release-select';this.changed();
 }
 private async loadReleaseHistory(dialog:UpdateDialog|InstallDialog){
  const token=this.token;
  if(!token)return;
  const current=()=>this.current(token)&&(this.updateDialog??this.installDialog)===dialog;
  dialog.loading=true;this.changed();
  try{
   const request='plugin' in dialog?{type:'releaseHistory',id:dialog.plugin.manifest.id}:
    {type:'catalogHistory',id:dialog.entry?.id};
   const releases=await action(token)<PluginReleaseVersion[]>(request);
   if(!current())return;
   dialog.releases=releases;
   dialog.selected=releases[0]?.tag;
  }catch(error){
   if(current()&&dialog.history)dialog.error=message(error);
  }finally{
   if(current()){
    if(document.activeElement instanceof HTMLElement&&document.activeElement.dataset.focusKey?.startsWith('plugins-release-'))
     this.settingsFocusKey=document.activeElement.dataset.focusKey;
    dialog.loading=false;this.changed();
   }
  }
 }
 closeUpdate(){
  if(!this.updateDialog||this.busy)return;
  this.settingsFocusKey=this.updateDialog.focusKey;
  this.updateDialog=undefined;this.changed();
 }
 async updatePlugin(){
  const dialog=this.updateDialog;
  const tag=dialog?.history?dialog.selected:dialog?.latest?.tag;
  if(!dialog||!tag||dialog.incompatible)return;
  dialog.error=undefined;
  const id=dialog.plugin.manifest.id;
  await this.manage(async send=>{
   try{
    const preview=await send<PluginPreview>({type:'previewVersion',id,tag,history:dialog.history});
    if(this.updateDialog!==dialog)return;
    if(preview.confirmation){
     this.updateDialog=undefined;
     this.installDialog={preview,focusKey:dialog.focusKey,step:'risk',typed:'',history:false,updating:true};
     return;
    }
    this.acceptInstalled(await send<InstalledList>({type:'install',previewId:preview.id}));
    this.clearDevices(id);
    this.updates.delete(id);
    if(this.updateDialog===dialog){
     this.updateDialog=undefined;this.settingsFocusKey=id+'-enable';
    }
    this.syncDiscovery();
    if(dialog.history)void this.refreshUpdateAfterInstall(send,id);
   }catch(error){
    if(this.updateDialog===dialog)versionIssue(dialog,error);
   }
  });
 }
 private async refreshUpdateAfterInstall(send:PluginTransport,id:string){
  try{
   const [update]=await send<PluginUpdate[]>({type:'checkUpdates',id});
   this.acceptUpdate(id,update);this.changed();
  }catch{/* The installed version stays in place. */}
 }
 setView(kind?:'settings'|'room'|'workspace'){
  if(this.surface?.kind===kind)return;
  if(this.surface?.kind==='settings'){
   ++this.settingsEpoch;this.actionResults.clear();
   this.tab='installed';this.installDialog=undefined;this.confirmation=undefined;this.updateDialog=undefined;
   this.error='';this.discoveryError='';this.directoryRequested=false;this.directoryLoading=false;
   this.directory=[];this.search={installed:'',discover:''};
   this.settingsPluginId=undefined;this.settingsFocusKey=undefined;
  }
  this.surface=kind?{kind}:undefined;
  clearTimeout(this.scanTimer);
  clearTimeout(this.linkTimer);this.linkTimer=undefined;
  if(kind){
   if(this.paused)return;
   if(!this.token)void this.open();
   else if(kind==='settings'&&!this.directoryRequested){
    queueMicrotask(()=>{if(this.surface?.kind==='settings'&&!this.directoryRequested)void this.discover();});
   }
   else if(kind==='room'){
    if(!this.watchAvailable||this.scanError)void this.scan();
    for(const endpoint of this.endpoints){
     const session=this.sessions.get(endpoint.id);
     if(session?.initialReadComplete&&(!session.observed.size||session.offline))
      void session.load('summary').then(()=>this.scheduleLinkCheck());
    }
    if(!this.scanBusy)this.scheduleScan();
    this.scheduleLinkCheck();
   }
   return;
  }
  const token=this.token;
  this.token=undefined;this.ready=false;this.busy=false;this.error='';this.scanError='';
  this.endpoints=[];this.scanBusy=false;this.scanAgain=false;this.scanned=false;
  this.watching=false;this.watchAvailable=true;
  for(const session of this.sessions.values())session.dispose();
  this.sessions.clear();
  if(token)this.lifecycle=this.lifecycle.then(()=>action(token)({type:'close'})).catch(()=>undefined);
 }
 async open(){
  const token=crypto.randomUUID();
  this.token=token;
  const operation=this.lifecycle.then(async()=>{
   if(!this.current(token))return;
   const list=await action(token)<InstalledList>({type:'open'});
   if(!this.current(token))return;
   this.acceptInstalled(list);this.ready=true;this.error='';
   this.syncDiscovery();
   if(this.surface?.kind==='settings'&&!this.directoryRequested)void this.discover();
  });
  this.lifecycle=operation.catch(()=>undefined);
  try{await operation;}
  catch(error){if(this.current(token))this.error=message(error);}
  if(this.current(token))this.changed();
 }
 private acceptInstalled(list:InstalledList){++this.inventoryRevision;this.installed=bindViews(list);}
 async configure(plugin:InstalledPlugin,key:string,value:Json){
  await this.manage(async send=>{
   await send({type:'configure',id:plugin.manifest.id,digest:pluginDigest(plugin),key,value});
   this.acceptInstalled(await send<InstalledList>({type:'list'}));
   void this.scan();
  });
 }
 actionResults=new Map<string,Json>();
 async invoke(plugin:InstalledPlugin,name:string){
  const epoch=this.settingsEpoch;
  await this.manage(async send=>{
   const result=await send<Json>({type:'invoke',id:plugin.manifest.id,digest:pluginDigest(plugin),name});
   if(this.settingsEpoch===epoch && this.settingsPluginId===plugin.manifest.id)this.actionResults.set(name,result);
  });
 }
 choose(tab:typeof this.tab){
  if(this.tab===tab||this.busy)return;
  this.tab=tab;this.error='';this.installDialog=undefined;this.confirmation=undefined;this.updateDialog=undefined;
  this.settingsPluginId=undefined;
  if(tab==='discover'&&!this.directoryRequested)void this.discover();
  this.changed();
 }
 get settingsPlugin(){
  return this.installed.installed.find(plugin=>plugin.manifest.id===this.settingsPluginId);
 }
 showPluginSettings(id?:string){
  if(this.busy||id===this.settingsPluginId)return;
  this.settingsFocusKey=id?'plugins-detail-back':this.settingsPluginId+'-settings';
  this.actionResults.clear();this.settingsPluginId=id;
  this.error='';this.installDialog=undefined;this.confirmation=undefined;this.updateDialog=undefined;
  this.changed();
 }
 async openProject(repo:string,tag?:string){
  const token=this.token,epoch=this.settingsEpoch;
  if(!token)return;
  try{await action(token)({type:'openProject',repo,tag});}
  catch(error){
   if(this.current(token)&&epoch===this.settingsEpoch){this.error=message(error);this.changed();}
  }
 }
 async discover(){
  if(this.directoryLoading||!this.ready||!this.token)return;
  const token=this.token,epoch=this.settingsEpoch;
  const current=()=>this.current(token)&&this.settingsEpoch===epoch;
  this.directoryRequested=true;this.directoryLoading=true;this.discoveryError='';this.changed();
  try{
   const result=await action(token)<PluginDirectoryEntry[]>({type:'catalog'});
   if(current())this.directory=result;
  }catch(error){if(current())this.discoveryError=message(error);}
  finally{if(current()){this.directoryLoading=false;this.changed();}}
 }
 confirm(message:string,label:string,apply:()=>void,focusKey?:string,modal=false){
  this.confirmation={message,label,apply,focusKey,modal};this.changed();
 }
 decide(accepted:boolean){
  const confirmation=this.confirmation;
  this.confirmation=undefined;
  if(accepted&&confirmation)confirmation.apply();
  else {this.settingsFocusKey=confirmation?.focusKey;this.changed();}
 }
 showInstall(entry:PluginDirectoryEntry,focusKey:string){
  if(this.busy)return;
  this.error='';this.confirmation=undefined;this.updateDialog=undefined;
  this.installDialog={entry,focusKey,step:'select',typed:'',history:false,latest:entry};
  this.changed();
 }
 closeInstall(){
  const dialog=this.installDialog;
  if(!dialog||this.busy)return;
  this.installDialog=undefined;
  this.settingsFocusKey=dialog.focusKey;
  if(dialog.preview&&this.token)
   void action(this.token)({type:'discardPreview',previewId:dialog.preview.id}).catch(()=>{});
  this.changed();
 }
 async requestPreview(request:Action,focusKey:string){
  const epoch=this.settingsEpoch;
  await this.manage(async send=>{
   const preview=await send<PluginPreview|null>(request);
   if(epoch!==this.settingsEpoch)return;
   if(preview)this.installDialog={preview,focusKey,step:'select',typed:'',history:false};
   else this.settingsFocusKey=focusKey;
  });
 }
 async acknowledgeInstallRisk(){
  const dialog=this.installDialog,preview=dialog?.preview;
  if(!dialog||dialog.step!=='risk'||!preview?.confirmation)return;
  await this.manage(async send=>{
   try{
    await send({type:'acknowledgeRisk',previewId:preview.id});
    if(this.installDialog===dialog){dialog.step='type';dialog.error=undefined;}
   }catch(error){if(this.installDialog===dialog)dialog.error=message(error);}
  });
 }
 async install(){
  const dialog=this.installDialog;
  if(!dialog||dialog.step==='risk'||dialog.incompatible)return;
  if(dialog.step==='type'&&(!dialog.preview?.confirmation||dialog.typed!==dialog.preview.confirmation))return;
  await this.manage(async send=>{
   dialog.error=undefined;
   try{
    const tag=dialog.history?dialog.selected:undefined;
    if(dialog.history&&!tag)return;
    const preview=dialog.entry&&dialog.step==='select'
     ?await send<PluginPreview>({type:'previewCatalog',id:dialog.entry.id,tag}):dialog.preview;
    if(!preview||this.installDialog!==dialog)return;
    dialog.preview=preview;
    if(preview.confirmation&&dialog.step==='select'){dialog.step='risk';return;}
    this.acceptInstalled(await send<InstalledList>({type:'install',previewId:preview.id,
     confirmation:dialog.step==='type'?dialog.typed:undefined}));
    this.clearDevices(preview.manifest.id);
    if(dialog.updating){
     this.updates.delete(preview.manifest.id);
     void this.refreshUpdateAfterInstall(send,preview.manifest.id);
    }
    if(this.installDialog===dialog){
     this.installDialog=undefined;
     this.tab='installed';
     this.settingsFocusKey=preview.manifest.id+'-enable';
    }
    this.syncDiscovery();
   }catch(error){if(this.installDialog===dialog)versionIssue(dialog,error);}
  });
 }
 async setInstalled(request:Action,id:string){
  await this.manage(async send=>{
   this.acceptInstalled(await send<InstalledList>(request));
   this.clearDevices(id);
   if(request.type==='uninstall'){
    this.updates.delete(id);
    this.settingsFocusKey='plugins-tab-installed';
   }
   if(this.settingsPluginId===id&&!this.settingsPlugin){
    this.settingsPluginId=undefined;this.settingsFocusKey='plugins-tab-installed';
   }
   this.syncDiscovery();
  });
 }
 private current(token:string){return !!this.surface&&this.token===token;}
 private clearDevices(pluginId:string){
  this.endpoints=this.endpoints.filter(endpoint=>{
   if(endpoint.pluginId!==pluginId)return true;
   this.sessions.get(endpoint.id)?.dispose();this.sessions.delete(endpoint.id);
   return false;
  });
 }
 private async manage(run:(send:PluginTransport)=>Promise<void>,checkingUpdate=false){
  if(!this.ready||!this.token||this.busy)return;
  const token=this.token,epoch=this.settingsEpoch;
  this.busy=true;this.error='';this.changed();
  const send:PluginTransport=async<T>(request:Action)=>{
   const value=await action(token)<T>(request);
   if(!this.current(token))throw {kind:'staleContext'};
   return value;
  };
  try{await run(send);}catch(error){
   if(this.current(token)&&epoch===this.settingsEpoch){
    if(checkingUpdate)showToast(document.body,message(error),false);
    else this.error=message(error);
   }
  }finally{
   if(this.current(token)){
    this.busy=false;
    this.changed();
   }
  }
 }
 private syncDiscovery(){
  if(this.paused||!this.ready||!this.token||!this.enabledPlugins.some(p=>p.manifest.devices.length))return;
  if(this.watchAvailable&&!this.watching)void this.watchDevices(this.token);
  else void this.scan();
 }
 private async watchDevices(token:string){
  let after:number|undefined;
  this.watching=true;
  try{
   while(!this.paused&&this.current(token)&&this.enabledPlugins.some(p=>p.manifest.devices.length)){
    const revision=await action(token)<number|null>({type:'watchDevices',after});
    if(this.paused||!this.current(token))return;
    if(revision===null){this.watchAvailable=false;void this.scan();return;}
    after=revision;
    void this.scan();
   }
  }catch{
   if(!this.paused&&this.current(token)){this.watchAvailable=false;void this.scan();}
  }finally{if(this.current(token))this.watching=false;}
 }
 private scheduleScan(){
  if(this.paused||this.surface?.kind!=='room')return;
  const periodic=this.enabledPlugins.some(plugin=>plugin.manifest.probes?.length||
   plugin.manifest.devices.some(model=>model.bluetoothNames?.length));
  if(!this.watchAvailable||this.scanError||periodic)
   this.scanTimer=setTimeout(()=>void this.scan(),periodic?8000:2500);
 }
 private scheduleLinkCheck(){
  const room=this.surface,token=this.token;
  if(this.paused||this.linkTimer||!token||room?.kind!=='room')return;
  const unanswered=this.endpoints.filter(endpoint=>this.sessions.get(endpoint.id)?.needsConnectionCheck);
  if(!unanswered.length)return;
  this.linkTimer=setTimeout(()=>{
   this.linkTimer=undefined;
   if(this.paused||this.surface!==room||!this.current(token))return;
   void Promise.all(unanswered.map(async ({id})=>{
    const session=this.sessions.get(id);
    if(session?.needsConnectionCheck)await (id===this.detailId?session.loadDetail():session.load('summary'));
   })).then(()=>this.scheduleLinkCheck());
  },8000);
 }
 async scan(){
  if(this.paused||!this.ready||!this.token||!this.enabledPlugins.some(p=>p.manifest.devices.length))return;
  if(this.scanBusy){this.scanAgain=true;return;}
  clearTimeout(this.scanTimer);
  const token=this.token,inventory=this.inventoryRevision;
  this.scanBusy=true;
  let changed=!this.scanned;
  try{
   const send=action(token),devices=await send<PluginEndpoint[]>({type:'scan'});
   if(this.paused||!this.current(token)||inventory!==this.inventoryRevision)return;
   const models=new Map(this.enabledPlugins.map(plugin=>[plugin.manifest.id,plugin.manifest.devices]));
   const matches=devices.flatMap(device=>{
    const model=pluginEndpointModel(models.get(device.pluginId),device);
    return model?[{device,model}]:[];
   });
   this.endpoints=matches.map(({device})=>device);
   const present=new Set(this.endpoints.map(endpoint=>endpoint.id));
   for(const [id,session] of this.sessions){
    if(present.has(id))continue;
    session.dispose();this.sessions.delete(id);changed=true;
   }
   for(const {device,model} of matches){
    const existing=this.sessions.get(device.id);
    const accessChanged=existing&&device.systemAccess&&JSON.stringify(existing.model.controls.map(({id,readOnly})=>[id,readOnly]))!==
     JSON.stringify(model.controls.map(({id,readOnly})=>[id,readOnly]));
    if(existing&&!accessChanged){
     if(device.bluetooth)void (device.id===this.detailId?existing.loadDetail():existing.load('summary'));
     continue;
    }
    existing?.dispose();
    const controls=new PeripheralControls(model,device.id,send,()=>{
     if(this.current(token)&&this.sessions.get(device.id)===controls&&this.surface?.kind==='room'){
      this.changed();
      this.scheduleLinkCheck();
     }
    },!!model.view);
    this.sessions.set(device.id,controls);changed=true;
    void (device.id===this.detailId?controls.loadDetail():controls.load('summary')).then(()=>this.scheduleLinkCheck());
   }
   if(this.scanError){this.scanError='';changed=changed||this.endpoints.length===0;}
  }catch(error){
   if(!this.paused&&this.current(token)){
    const failure=message(error);
    changed=changed||this.scanError!==failure&&this.endpoints.length===0;
    this.scanError=failure;
   }
  }finally{
   if(this.current(token)){
    this.scanBusy=false;
    if(!this.paused&&inventory===this.inventoryRevision){
     this.scanned=true;
     if(changed&&this.surface?.kind==='room')this.changed();
    }
    if(this.scanAgain){this.scanAgain=false;void this.scan();}
    else this.scheduleScan();
   }
  }
 }
}

const message=(error:unknown)=>(error as {message?:string})?.message??'插件请求未完成。';

function versionIssue(dialog:VersionSelection,error:unknown){
 dialog.error=message(error);
 const kind=(error as {kind?:string}|null)?.kind;
 dialog.incompatible=kind==='pluginLegacyApi'||kind==='pluginUnsupportedApi'||kind==='pluginHostVersion'||kind==='pluginRetiredCapability';
}
