import './ui/input-modality';
import {invoke} from '@tauri-apps/api/core';
import {listen} from '@tauri-apps/api/event';
import {Tile} from './ui/monitor-tile';
import {bindTouchWindow} from './ui/touch-window';
import {videoControl} from './ui/touch-taps';
import {button,element} from './ui/dom';
import {showToast} from './ui/toast';
import {normalizeError} from './logic';
import {mediaView} from './media-surface';
import type {Device} from './types';
import type {CameraFeatures,CameraEvent} from './camera-types';
import './style.css';
import './theme.css';
import './ui/monitor-wall.css';
import './ui/camera-mini.css';

interface MiniInfo {
 homeId:string;generation:number;sessionId:string;device:Device;
 features:CameraFeatures;quality:string;lensId:number;pinned:boolean;ready:boolean;
}
const mount=document.querySelector<HTMLElement>('#app')!;
const native=(action:string,aspect?:number)=>invoke<boolean>('camera_mini_window',{action,aspect});
function iconButton(name:string,d:string,click:()=>void){
 const control=button('','monitor-tile-button',click);
 control.setAttribute('aria-label',name);
 const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');
 svg.setAttribute('viewBox','0 0 24 24');svg.setAttribute('aria-hidden','true');
 const path=document.createElementNS(svg.namespaceURI,'path');
 path.setAttribute('d',d);svg.append(path);control.append(svg);return control;
}
async function start(){
 const info=await invoke<MiniInfo>('camera_mini_info');
 const {homeId,generation,device,features}=info;
 const context={homeId,generation,did:device.did};
 let {sessionId,ready}=info;
 let revision=1,retrying=false,pending=false,fullscreen=false,entering=false,closed=false;
 const id=(n:number)=>{if(closed||n!==revision)throw Error('播放会话已改变。');return sessionId;};
 const notice=(error:unknown)=>showToast(mount,normalizeError(error).message,false);
 const full=async()=>{
  if(entering)return;
  entering=true;touch.cancel();
  try{fullscreen=await native('fullscreen');tile.setWallFullscreen(tile.root,fullscreen);}
  catch(error){notice(error);}finally{entering=false;}
 };
 const retry=async()=>{
  if(!ready||retrying||closed)return;
  retrying=true;
  const quality=tile.page.controls.quality;
  try{
   sessionId=await invoke<string>('camera_mini_retry',{sessionId,quality});
   if(closed)return;
   revision++;
   play(quality);
  }catch(error){notice(error);}finally{retrying=false;}
 };
 const tile:Tile=new Tile(device,()=>{void retry();},()=>{
  if(!ready&&!pending)void native('close').catch(notice);
 },{
  context,mini:{lensId:info.lensId,read:n=>invoke<CameraEvent[]>('camera_mini_read',{sessionId:id(n)})},
  open:()=>{void full();},fullscreenInWall:()=>{void full();return true;},
  command:(n,operation)=>invoke('camera_mini_action',{sessionId:id(n),operation}),
  microphone:(n,packet)=>invoke('camera_mini_microphone',{sessionId:id(n),packet}),
  screenshot:(n,png)=>invoke('camera_mini_shot',{sessionId:id(n),png}),
 });
 const root=tile.root;
 const pin=iconButton('取消置顶','M8 3h8l-1 7 4 4v1H5v-1l4-4zM12 15v7',()=>{
  pin.disabled=true;
  void native('pin').then(paintPin).catch(notice).finally(()=>{pin.disabled=false;});
 });
 const paintPin=(enabled:boolean)=>{
  pin.setAttribute('aria-label',enabled?'取消置顶':'置顶');
  pin.setAttribute('aria-pressed',String(enabled));
 };
 paintPin(info.pinned);
 const close=iconButton('关闭小窗','M5 5l14 14M5 19L19 5',()=>{void native('close').catch(notice);});
 const top=element('div','mini-top',pin,close);
 root.append(top);
 const diagnostic=button('脱敏诊断','monitor-retry mini-diagnostic',()=>{void tile.page.previewDiagnostic(root);});
 root.querySelector('.monitor-state')!.append(diagnostic);
 mount.replaceChildren(root);
 const touch=bindTouchWindow(root,{
  accepts:e=>!fullscreen&&!entering&&!closed&&!videoControl(e.target)&&
   !(e.target as Element).closest('.mini-top,.monitor-quality-menu,.camera-diagnostic-backdrop,.monitor-state span:not(:empty)')&&
   !root.querySelector('dialog[open],.monitor-quality-menu:not([hidden])'),
  started:()=>tile.clearTools(),
  error:()=>touch.cancel(),
 });
 let drag:{x:number;y:number;id:number}|undefined;
 root.addEventListener('pointerdown',e=>{
  if(e.pointerType!=='mouse'||fullscreen||!e.isPrimary||e.button!==0||(e.target as Element).closest('button,.monitor-quality-menu,.monitor-tile-tools,.camera-diagnostic-backdrop'))return;
  drag={id:e.pointerId,x:e.clientX,y:e.clientY};
 });
 root.addEventListener('pointermove',e=>{
  if(!drag||drag.id!==e.pointerId||!(e.buttons&1)||fullscreen)return;
  if(Math.hypot(e.clientX-drag.x,e.clientY-drag.y)<6)return;
  drag=undefined;void native('drag').catch(notice);
 });
 for(const event of ['pointerup','pointercancel','blur'])window.addEventListener(event,()=>{drag=undefined;});
 window.addEventListener('keydown',e=>{
  if(e.key==='Escape'&&fullscreen&&!e.defaultPrevented&&!root.querySelector('dialog[open]'))void full();
 });
 let lastAspect=0,restoreSound=false;
 const sound=()=>{
  if(!restoreSound||tile.page.videoOnly)return;
  restoreSound=false;
  if(!tile.page.audioControls.listening)void tile.page.toggleSound();
 };
 // The native window stays hidden until its first frame completes the handoff.
 const visibility=()=>{if(ready&&!closed)tile.setResourcePaused(false,document.hidden);};
 document.addEventListener('visibilitychange',visibility);
 tile.page.stage.addEventListener('camera-live-role',sound);
 const syncFrame=()=>{
  if(!tile.page.primaryFramePresented||closed)return;
  const video=mediaView(tile.page.primaryVideo);
  const aspect=video.videoWidth/video.videoHeight;
  if(Number.isFinite(aspect)&&aspect>0&&Math.abs(lastAspect-aspect)>.002){
   lastAspect=aspect;void native('aspect',aspect).catch(notice);
  }
  if(ready||pending)return;
  pending=true;
  void invoke<boolean>('camera_mini_ready',{sessionId}).then(listening=>{
   ready=true;restoreSound=listening;sound();visibility();
  }).catch(()=>native('close')).catch(notice);
 };
 tile.page.stage.addEventListener('camera-lens-change',syncFrame);
 tile.page.stage.addEventListener('camera-frame',syncFrame);
 const play=(quality:string)=>{
  tile.update({did:device.did,state:'connecting',revision,events:[],preferredQuality:quality,features,qualities:features.qualities});
 };
 const unlisten=await listen<boolean>('mini-close-error',({payload:recording})=>{
  tile.page.syncControls(tile.page.controls.quality,recording);
  void tile.page.stopTalk();
  showToast(mount,'未能结束通话或保存录像，请检查后重试。',false);
 });
 window.addEventListener('pagehide',()=>{closed=true;document.removeEventListener('visibilitychange',visibility);touch.dispose();unlisten();tile.dispose();},{once:true});
 play(info.quality);visibility();
}
void start().catch(()=>{void native('close').catch(()=>{});});
