import {invoke} from '@tauri-apps/api/core';
import {listen} from '@tauri-apps/api/event';
import type {DetailPage} from '../plugin-extensions';
import type {Json} from '../types';
import {internalAutomationControl,pluginTasks,type PeripheralControls,type PluginControl} from '../plugins';

function writeValue(control:PluginControl,value:unknown,state:NonNullable<ReturnType<PeripheralControls['detailControl']>>):value is Json{
 switch(control.kind){
 case 'switch':return typeof value==='boolean';
 case 'enum':return typeof value==='number'&&Number.isInteger(value)&&!!control.options?.some(o=>o.value===value)
  &&(!state.options||state.options.includes(value));
 case 'range':return typeof value==='number'&&Number.isInteger(value)&&!!state.ranges?.some(r=>value>=r.min&&value<=r.max&&(value-r.min)%r.step===0);
 case 'curve':{
  const curve=control.curve;
  if(!curve||!Array.isArray(value)||value.length!==curve.x.length)return false;
  const max=curve.maximumControl?state.maximum:curve.y.max;
  return typeof max==='number'&&value.every((point,i)=>Number.isInteger(point)&&point>=curve.y.min&&point<=Math.min(max,curve.y.max)
   &&(point-curve.y.min)%curve.y.step===0&&(!i||!curve.monotonic
    ||(curve.monotonic==='increasing'?point>=value[i-1]:point<=value[i-1])));
 }
 case 'color':return typeof value==='string'&&/^#[0-9a-f]{6}$/.test(value);
 case 'palette':return !!control.palette&&Array.isArray(value)&&value.length>=control.palette.minColors&&value.length<=control.palette.maxColors
  &&value.every(color=>typeof color==='string'&&/^#[0-9a-f]{6}$/.test(color));
 default:return false;
 }
}

export class DetailBridge {
 private readonly read:Set<string>;
 private readonly write:Set<string>;
 private readonly actions:Set<string>;
 private readonly tasks:Set<string>;
 private readAt=-Infinity;
 private lastAction=-1;
 constructor(private readonly session:PeripheralControls,private readonly page:DetailPage,private readonly close:()=>void){
  this.read=new Set(page.read);this.write=new Set(page.write);this.actions=new Set(page.actions??[]);
  this.tasks=new Set(page.tasks??[]);
 }
 snapshot(theme:string){
  const controls=Object.fromEntries([...this.read,...this.actions].flatMap(id=>{
   const state=this.session.detailControl(id);
   if(!state)return [];
   const {control,displayed,confirmed,pending,options,ranges,maximum,blocked}=state;
   const {label,kind,unit,curve,palette}=control;
   return [[id,{label,kind,unit,curve,palette,choices:control.options,options,ranges,maximum,
    displayed,confirmed,pending,blocked:blocked||!this.write.has(id)&&!this.actions.has(id)}]];
  }));
  const model=this.session.model, image=model.view?.image;
  const artwork=image&&this.page.files.includes(image)&&this.page.entry.split('/').length===2?'../'+image:undefined;
  const connection=model.view?.connection;
  return {type:'state',theme,name:model.name,deviceType:model.deviceType,artwork,
   connection:model.connection,online:connection?this.session.display(connection)===model.view?.online:!this.session.offline,
   battery:model.view?.battery,
   ready:this.session.detailState==='ready',controls,
   layout:this.session.model.view?.sections,stages:this.session.model.view?.stages,
   tasks:Object.fromEntries(pluginTasks(this.session.model).filter(([id])=>this.tasks.has(id)).map(([id,task])=>[id,{
    active:this.session.taskActive(id),busy:this.session.taskBusy(id),label:task.label,
    blocked:this.session.offline||!!task.guard&&this.session.display(task.guard.control)!==task.guard.value
     ||task.writes.some(key=>this.session.needsHardwareAuthorization(key)),
   }]))};
 }
 accept(message:unknown){
  if(!message||typeof message!=='object'||Array.isArray(message))return;
  const request=message as Record<string,unknown>;
  const {type,id,value,sequence}=request;
  if(type==='close'&&Object.keys(request).length===1){this.close();return;}
  if(this.session.detailState!=='ready'||this.session.offline)return;
  if(type==='read'&&Object.keys(request).length===2&&Array.isArray(request.ids)&&request.ids.length<=16
   &&request.ids.every(id=>typeof id==='string'&&this.read.has(id))&&performance.now()-this.readAt>=1000){
   this.readAt=performance.now();void this.session.requestDetailRead(request.ids);return;
  }
  if(typeof id!=='string'||id.length>64)return;
  if(type==='task'&&Object.keys(request).length===3&&this.tasks.has(id)&&typeof value==='boolean'){
   const task=pluginTasks(this.session.model).find(([key])=>key===id)?.[1];
   if(task&&(!value||!task.guard||this.session.display(task.guard.control)===task.guard.value))
    void this.session.setAutomation(value,id);
   return;
  }
  const state=this.session.detailControl(id);
  if(!state||state.blocked)return;
  if(type==='write'&&Object.keys(request).length===3&&this.write.has(id)&&!internalAutomationControl(this.session.model,id)&&writeValue(state.control,value,state)){
   this.session.write(state.control,value);return;
  }
  if(type==='action'&&Object.keys(request).length===3&&this.actions.has(id)&&state.control.kind==='action'&&
   typeof sequence==='number'&&Number.isSafeInteger(sequence)&&sequence>this.lastAction){
   this.lastAction=sequence;
   if(id===this.session.model.view?.stages?.remove)this.session.removeDpiStage();
   else this.session.trigger(state.control);
  }
 }
}

export class CustomPluginDetail {
 private opened?:{id:string;token:string;session:PeripheralControls;bridge:DetailBridge;
  ready:boolean;sent:string;cleanup:()=>void};
 private failure?:PeripheralControls;
 private nativeClose:Promise<unknown>=Promise.resolve();
 available(session:PeripheralControls){return this.failure!==session;}
 private release(){
  const prior=this.opened;
  if(!prior)return;
  this.opened=undefined;
  prior.cleanup();
  this.nativeClose=invoke('plugin_detail_close',{view:prior.id}).catch(()=>{});
 }
 reset(){this.release();this.failure=undefined;}
 suspend(){this.release();}
 sync(element:HTMLElement|null,token:string|undefined,session:PeripheralControls|undefined,
  page:DetailPage|undefined,close:()=>void,fallback:()=>void){
  if(!element||!token||!session||!page){this.release();return;}
  if(this.opened?.session===session&&this.opened.token===token)return;
  this.release();
  const id=crypto.randomUUID(),bridge=new DetailBridge(session,page,close);
  const view={id,token,session,bridge,ready:false,sent:'',cleanup:()=>{}};
  this.opened=view;
  const bounds=()=>{
   const {left,top,width,height}=element.getBoundingClientRect();
   return {left:Math.max(0,left),top:Math.max(0,top),width,height:document.hidden?0:height};
  };
  const fail=()=>{
   if(this.opened!==view)return;
   this.failure=session;this.release();fallback();
  };
  const timer=setTimeout(fail,10000);
  let remove:undefined|(()=>void);
  const observer=new ResizeObserver(()=>this.publish(element));
  observer.observe(element);
  const theme=new MutationObserver(()=>this.publish(element));
  theme.observe(document.documentElement,{attributes:true,attributeFilter:['data-theme']});
  const publish=()=>this.publish(element);
  window.addEventListener('resize',publish);
  document.addEventListener('visibilitychange',publish);
  view.cleanup=()=>{
   clearTimeout(timer);remove?.();observer.disconnect();theme.disconnect();
   window.removeEventListener('resize',publish);document.removeEventListener('visibilitychange',publish);
  };
  void this.nativeClose.then(async()=>{
   if(this.opened!==view)return;
   remove=await listen<{view:string;message:unknown}>('plugin-detail-message',({payload})=>{
    if(this.opened!==view||payload.view!==id)return;
    if(!view.ready){
     if((payload.message as {type?:string}|null)?.type!=='ready')return;
     view.ready=true;clearTimeout(timer);this.publish(element);
    }else bridge.accept(payload.message);
   });
   if(this.opened!==view){remove();return;}
   const nativeReady=await invoke<boolean>('plugin_detail_open',{session:token,endpoint:element.dataset.endpoint,view:id,bounds:bounds()});
   if(this.opened!==view){if(nativeReady)await invoke('plugin_detail_close',{view:id}).catch(()=>{});return;}
   if(!nativeReady)fail();
  }).catch(fail);
 }
 publish(element:HTMLElement){
  const view=this.opened;
  if(!view?.ready||!element.isConnected)return;
  const {left,top,width,height}=element.getBoundingClientRect();
  const bounds={left:Math.max(0,left),top:Math.max(0,top),width,height:document.hidden?0:height};
  const snapshot=view.bridge.snapshot(document.documentElement.dataset.theme==='dark'?'dark':'light');
  const next=JSON.stringify([bounds,snapshot]);
  if(next===view.sent)return;
  view.sent=next;
  void invoke('plugin_detail_update',{view:view.id,bounds,snapshot}).catch(()=>{});
 }
}
