import {api} from './api';
import {pluginEndpointModel,usesModernLighting} from './peripheral-model';
import {PropertyOperations,type PropertyReply} from './property-operations';
import {isLightingValue,keyboardLightingAvailable,lightingValues} from './mchose-lighting';
import type {Json} from './types';
import {showToast} from './ui/toast';

export interface PluginReport {
 direction:'getFeature'|'setFeature'|'input'|'output';
 id:number;length:number;operations:('read'|'write')[];prefix?:number[];
}
export interface PluginControl {
 id:string;label:string;kind:'switch'|'enum'|'range'|'reading';unit?:string;
 ranges?:{min:number;max:number;step:number}[];options?:{label:string;value:number}[];
}
export interface PluginModel {
 id:string;name:string;interfaces:{vendorId:number;productId:number;usagePage:number;usage:number;productName?:string}[];
 reports:PluginReport[];controls:PluginControl[];probe?:string;
 deviceType?:'mouse'|'keyboard';connection?:'usb'|'receiver';bluetoothNames?:string[];
}
interface Manifest {
 id:string;name:string;version:string;description:string;host:string;devices:PluginModel[];
 probes?:{id:string;reports:PluginReport[]}[];
}
type Origin={kind:'gitHub';source:{repo:string;tag:string;digest:string;curated:boolean}}|{kind:'file';digest:string};
export interface InstalledPlugin {manifest:Manifest;origin:Origin;enabled:boolean;rollback:boolean}
interface InstalledList {installed:InstalledPlugin[];broken:{id:string}[]}
export interface PluginPreview {id:string;manifest:Manifest;origin:Origin;confirmation?:string|null}
export interface PluginDirectoryEntry {id:string;name:string;repo:string;tag:string;version:string;digest:string;description?:string;category?:string}
export interface PluginReleaseVersion {tag:string;version:string}
interface PluginUpdate {id:string;installedDigest:string;latest:PluginReleaseVersion}
interface VersionSelection {
 latest?:PluginReleaseVersion;history:boolean;selected?:string;
 releases?:PluginReleaseVersion[];loading?:boolean;error?:string;
}
interface UpdateDialog extends VersionSelection {plugin:InstalledPlugin;focusKey:string}
interface InstallDialog extends VersionSelection {
 entry?:PluginDirectoryEntry;preview?:PluginPreview;focusKey:string;step:'select'|'risk'|'type';typed:string;
}
export interface PluginEndpoint {id:string;cardId?:string;pluginId:string;modelId:string;bluetooth?:boolean}
export const isPeripheralCardId=(id:string)=>/^@peripheral:[a-f0-9]{64}$/.test(id);
interface Observation {value:Json;options:number[]|null;scope?:string}
interface PluginSubmission {scope:string}
const rejection=():PropertyReply=>({outcome:'rejected',message:''});
const detailRetryDelays=[0,500,1000] as const;
const isDpiStage=(id:string)=>id==='dpi-stage'||id.startsWith('dpi-stage-');
const supportsDpiStages=(model:PluginModel)=>model.controls.some(control=>control.id==='dpi-stage-remove');
const supportsMchoseLighting=(model:PluginModel)=>model.id==='g87-24g'||model.deviceType==='keyboard'||model.probe==='legacy-keyboard-receiver';

type Action={type:string;[key:string]:unknown};
type PluginTransport=<T>(action:Action)=>Promise<T>;

export class PeripheralControls {
 readonly observed=new Map<string,Observation>();
 private readonly revisions=new Map<string,number>();
 private observationEpoch=0;
 private readonly lightingReadings=new Map<number,Map<string,Observation>>();
 private readonly submitted=new Map<string,{revision:number;scope?:string}>();
 private readonly submissionWaiters=new Set<()=>void>();
 private dpiRemoval?:{stage:number;remaining:number};
 private serial:Promise<unknown>=Promise.resolve();
 private disposed=false;
 private loading?:Promise<void>;
 private readonly queuedReads=new Set<string>();
 private readonly quietReads=new Set<string>();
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
  this.summaryControls=model.controls.map(control=>control.id).filter(id=>!summaryOnly||['connection','dpi','polling-rate','polling-rate-reading','battery'].includes(id));
  this.hasSettings=model.controls.some(control=>control.id!=='connection'&&control.id!=='battery');
  this.operations=new PropertyOperations((key,value)=>this.submit(key,value),(key,target)=>this.confirm(key,target),()=>{
   this.notifySubmission();changed();
  });
 }
 get needsConnectionCheck(){
  return this.initialReadComplete&&!this.loading&&!this.detailTask&&(!this.observed.size||this.display('connection')==='离线'
   ||this.model.id==='g87-24g'&&!this.observed.has('polling-rate'));
 }
 display(id:string):Json|undefined{
  const cell=this.operations.get(id);
  if(supportsMchoseLighting(this.model)&&isLightingValue(id)){
   const mode=this.display('lighting-mode');
   if(typeof mode!=='number'||!keyboardLightingAvailable(id,mode,usesModernLighting(this.model)))return undefined;
   return cell?.pending?cell.target:this.lightingReadings.get(mode)?.get(id)?.value;
  }
  const removal=this.dpiStageListUpdating?this.dpiRemoval:undefined;
  if(removal){
   if(id==='dpi-stage')return Math.min(removal.stage,removal.remaining);
   const stage=Number(id.match(/^dpi-stage-([1-6])$/)?.[1]);
   if(stage>=removal.stage&&stage<=removal.remaining)return this.observed.get('dpi-stage-'+(stage+1))?.value;
  }
  return cell?.pending?cell.target:this.observed.get(id)?.value;
 }
 get dpiStageListUpdating(){return !!this.operations.get('dpi-stage-count')?.pending;}
 get canChangeDpiStageList(){
  return !this.operations.entries().some(([id,cell])=>cell.pending&&(id==='dpi'||isDpiStage(id)));
 }
 removeDpiStage(){
  const stage=this.display('dpi-stage'),count=this.display('dpi-stage-count');
  if(this.disposed||!this.canChangeDpiStageList||this.display('connection')==='离线'||
    !this.model.controls.some(control=>control.id==='dpi-stage-remove')||
    typeof stage!=='number'||typeof count!=='number'||count<=1||stage<1||stage>count)return;
  this.dpiRemoval={stage,remaining:count-1};
  this.operations.write('dpi-stage-count',count-1,count);
 }
 loadDetail(opening=false):Promise<void>{
  if(this.disposed)return Promise.resolve();
  if(this.detailTask)return this.detailTask;
  if(opening)this.detailState='loading';
  const task=this.readDetail(this.detailRevision).finally(()=>{
   if(this.detailTask===task)this.detailTask=undefined;
  });
  this.detailTask=task;
  return task;
 }
 private async readDetail(revision:number){
  const delays=this.detailState==='loading'?detailRetryDelays:[0];
  const link=this.model.controls.some(control=>control.id==='connection');
  const current=()=>!this.disposed&&this.detailRevision===revision;
  for(const delay of delays){
   if(delay)await this.waitForDetailRetry(delay);
   if(!current())return;
   await this.load('all',this.detailState==='ready');
   if(!current()||this.detailState==='ready')return;
   const readable=(!link||this.display('connection')==='在线')&&(!this.hasSettings||this.model.controls.some(control=>
    control.id!=='connection'&&control.id!=='battery'&&this.observed.has(control.id)));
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
 load(scope:'summary'|'all'='all',quiet=false):Promise<void>{
  if(this.disposed)return Promise.resolve();
  for(const id of scope==='summary'?this.summaryControls:this.model.controls.map(control=>control.id)){
   if(id==='dpi-stage-remove')continue;
   if(!quiet)this.quietReads.delete(id);
   else if(!this.queuedReads.has(id))this.quietReads.add(id);
   this.queuedReads.add(id);
  }
  return this.loading??=this.drainReads();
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
    if(this.dpiStageListUpdating&&isDpiStage(id))continue;
    try{
     const result=await this.read(id,quiet?()=>{quietChanged=true;}:undefined);
     if(id==='connection'&&result?.value==='离线')this.clearDisconnectedReadings();
    }
    catch(error){
     if(!this.disposed&&(!quiet||id==='connection'&&(error as {kind?:string})?.kind!=='staleContext')){
      if(id==='connection'){
       const hadConnection=this.observed.delete(id);
       this.clearDisconnectedReadings();
       if(hadConnection)this.readingsChanged();
      }else if(!this.operations.get(id)?.pending&&this.observed.delete(id)){
       const mode=this.observed.get('lighting-mode')?.value;
       if(typeof mode==='number')this.lightingReadings.get(mode)?.delete(id);
       this.readingsChanged();
      }
     }
     if(id==='connection'&&quiet){this.queuedReads.clear();this.quietReads.clear();}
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
  const changed=[...this.observed.keys()].some(key=>key!=='connection')||!!this.operations.pendingCount;
  for(const key of this.observed.keys())if(key!=='connection')this.observed.delete(key);
  this.lightingReadings.clear();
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
  const lighting=supportsMchoseLighting(this.model)&&isLightingValue(id);
  const mode=this.display('lighting-mode');
  const observed=lighting&&typeof mode==='number'?this.lightingReadings.get(mode)?.get(id):this.observed.get(id);
  if(this.disposed||this.display('connection')==='离线'||control.kind==='reading'||current===value||
   control.kind==='enum'&&observed?.options&&(typeof value!=='number'||!observed.options.includes(value))||
   (lighting?!keyboardLightingAvailable(id,mode,usesModernLighting(this.model)):!observed||current===undefined))return;
  if(id==='dpi-stage-count'){
   if(!this.canChangeDpiStageList)return;
   this.dpiRemoval=undefined;
  }else if(this.dpiStageListUpdating&&(id==='dpi'||isDpiStage(id)))return;
  const dependencies=supportsDpiStages(this.model)
   ?control.id==='sensor-sleep-time'?['sensor-sleep-enabled']:control.id.startsWith('dpi-light-')&&control.id!=='dpi-light-mode'?['dpi-light-mode']:[]
   :lighting?['lighting-mode']:control.id==='win-lock'&&this.model.controls.some(item=>item.id==='os-mode')?['os-mode']:[];
  const pending=dependencies.flatMap(key=>{
   const revision=this.operations.get(key);
   return revision?.pending?[{key,revision:revision.revision}]:[];
  });
  if(supportsMchoseLighting(this.model)&&control.id==='lighting-mode'){
   for(const key of lightingValues){
    const previous=this.operations.get(key);
    if(previous?.pending)this.operations.reject(key,previous.revision);
   }
  }
  this.operations.write(id,value,observed?.value??null,pending);
 }
 numericDraft(id:string){return this.drafts.get(id);}
 setNumericDraft(id:string,value:string|undefined){if(value===undefined)this.drafts.delete(id);else this.drafts.set(id,value);}
 dispose(){this.disposed=true;this.cancelDetailLoad();this.operations.reset();this.notifySubmission();this.observed.clear();this.revisions.clear();this.drafts.clear();this.queuedReads.clear();this.quietReads.clear();this.lightingReadings.clear();this.submitted.clear();}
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
  return new Promise(resolve=>{
   const notify=()=>{
    const state=this.submissionReady(id,revision);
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
   const removal=id==='dpi-stage-count'?this.dpiRemoval:undefined;
   try{
    const receipt=await this.call<PluginSubmission|null>({type:'write',deviceId:this.id,
     controlId:removal?'dpi-stage-remove':id,value:removal?removal.stage:value});
    this.submitted.set(id,{revision,scope:receipt?.scope});
   }catch{this.operations.reject(id,revision);return rejection();}
   this.notifySubmission();
   return {outcome:'pending',message:''} satisfies PropertyReply;
  });
  this.serial=run;
  return run;
 }
 private async read(id:string,notify=()=>this.readingsChanged(),scope?:string):Promise<Observation|undefined>{
  const epoch=this.observationEpoch;
  const version=(this.revisions.get(id)??0)+1;
  const started=this.operations.get(id)?.revision;
  const stageRevision=isDpiStage(id)?this.operations.get('dpi-stage-count')?.revision:undefined;
  const lighting=supportsMchoseLighting(this.model)&&isLightingValue(id);
  const effect=lighting?this.observed.get('lighting-mode')?.value:undefined;
  if(lighting&&(effect!==this.display('lighting-mode')||!keyboardLightingAvailable(id,effect,usesModernLighting(this.model))))return;
  this.revisions.set(id,version);
  const reading=await this.call<Observation>({type:'read',deviceId:this.id,controlId:id});
  if(this.disposed||epoch!==this.observationEpoch||version!==this.revisions.get(id)||started!==this.operations.get(id)?.revision||
   isDpiStage(id)&&(this.dpiStageListUpdating||stageRevision!==this.operations.get('dpi-stage-count')?.revision)||
   lighting&&(effect!==this.observed.get('lighting-mode')?.value||effect!==this.display('lighting-mode')))return;
  if(scope!==undefined&&reading.scope!==scope)throw {kind:'staleContext'};
  let previous=this.observed.get(id);
  if(lighting&&typeof effect==='number'){
   let readings=this.lightingReadings.get(effect);
   if(!readings){readings=new Map();this.lightingReadings.set(effect,readings);}
   previous=readings.get(id);readings.set(id,reading);
  }
  this.observed.set(id,reading);
  if(!previous||JSON.stringify(previous)!==JSON.stringify(reading))notify();
  return reading;
 }
 private async confirmDpiStages(target:Json,scope?:string):Promise<PropertyReply>{
  const revision=this.operations.get('dpi-stage-count')?.revision;
  const read=async(controlId:string)=>{
   const reading=await this.call<Observation>({type:'read',deviceId:this.id,controlId});
   if(scope!==undefined&&reading.scope!==scope)throw {kind:'staleContext'};
   return reading;
  };
  const count=await read('dpi-stage-count');
  if(count.value!==target||typeof count.value!=='number')return {outcome:'pending',actual:count.value,message:''};
  const keys=['dpi-stage',...Array.from({length:count.value},(_,i)=>'dpi-stage-'+(i+1))];
  const readings=await Promise.all(keys.map(read));
  const current=this.operations.get('dpi-stage-count');
  if(this.disposed||!current?.pending||current.revision!==revision)return {outcome:'pending',message:''};
  this.observed.set('dpi-stage-count',count);
  for(const [i,key] of keys.entries())this.observed.set(key,readings[i]);
  for(let stage=count.value+1;stage<=6;stage++)this.observed.delete('dpi-stage-'+stage);
  this.dpiRemoval=undefined;
  return {outcome:'confirmed',actual:count.value,message:''};
 }
 private async confirm(id:string,target:Json):Promise<PropertyReply>{
  const submission=this.submitted.get(id);
  const scope=submission?.revision===this.operations.get(id)?.revision?submission?.scope:undefined;
  if(supportsDpiStages(this.model)&&id==='dpi-stage-count')return this.confirmDpiStages(target,scope);
  const reading=await this.read(id,undefined,scope);
  if(!reading)return {outcome:'pending',message:''};
  const actual=reading.value;
  if(actual===target){
   const dependent=id==='os-mode'?['win-lock']:id==='lighting-mode'&&supportsMchoseLighting(this.model)?lightingValues:[];
   for(const key of dependent){
    if(!this.model.controls.some(control=>control.id===key)||this.operations.get(key)?.pending)continue;
    void this.read(key).catch(()=>{});
   }
  }
  return {outcome:actual===target?'confirmed':'pending',actual,message:''};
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
 setDetail(id?:string){
  if(this.detailId===id)return;
  if(this.detailId)this.sessions.get(this.detailId)?.stopDetailReads();
  this.detailId=id;
  if(id)void this.sessions.get(id)?.loadDetail(true).then(()=>this.scheduleLinkCheck());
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
   if(revision===this.inventoryRevision){this.installed=list;this.changed();}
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
  dialog.history=history;dialog.error=undefined;
  if(history&&!dialog.releases&&!dialog.loading)void this.loadReleaseHistory(dialog);
  else this.changed();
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
  if(!dialog||!tag)return;
  dialog.error=undefined;
  const id=dialog.plugin.manifest.id;
  await this.manage(async send=>{
   try{
    const preview=await send<PluginPreview>({type:'previewVersion',id,tag,history:dialog.history});
    if(this.updateDialog!==dialog)return;
    this.acceptInstalled(await send<InstalledList>({type:'install',previewId:preview.id}));
    this.clearDevices(id);
    this.updates.delete(id);
    if(this.updateDialog===dialog){
     this.updateDialog=undefined;this.settingsFocusKey=id+'-enable';
    }
    this.syncDiscovery();
    if(dialog.history)void this.refreshUpdateAfterInstall(send,id);
   }catch(error){
    if(this.updateDialog===dialog)dialog.error=message(error);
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
   ++this.settingsEpoch;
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
     if(session?.initialReadComplete&&(!session.observed.size||session.display('connection')==='离线'))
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
 private acceptInstalled(list:InstalledList){++this.inventoryRevision;this.installed=list;}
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
  this.settingsPluginId=id;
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
  if(!dialog||dialog.step==='risk')return;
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
    if(this.installDialog===dialog){
     this.installDialog=undefined;
     this.tab='installed';
     this.settingsFocusKey=preview.manifest.id+'-enable';
    }
    this.syncDiscovery();
   }catch(error){if(this.installDialog===dialog)dialog.error=message(error);}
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
  if(this.paused||!this.ready||!this.token||!this.enabledPlugins.length)return;
  if(this.watchAvailable&&!this.watching)void this.watchDevices(this.token);
  else void this.scan();
 }
 private async watchDevices(token:string){
  let after:number|undefined;
  this.watching=true;
  try{
   while(!this.paused&&this.current(token)&&this.enabledPlugins.length){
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
  const unanswered=this.endpoints.filter(endpoint=>endpoint.pluginId==='mchose.hub'&&this.sessions.get(endpoint.id)?.needsConnectionCheck);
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
  if(this.paused||!this.ready||!this.token||!this.enabledPlugins.length)return;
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
    if(existing){
     if(device.bluetooth)void (device.id===this.detailId?existing.loadDetail():existing.load('summary'));
     continue;
    }
    const controls=new PeripheralControls(model,device.id,send,()=>{
     if(this.current(token)&&this.sessions.get(device.id)===controls&&this.surface?.kind==='room'){
      this.changed();
      this.scheduleLinkCheck();
     }
    },device.pluginId==='mchose.hub');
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
