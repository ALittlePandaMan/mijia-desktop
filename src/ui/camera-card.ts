import {directInput} from './touch-input';
import {deviceArtwork,deviceArtworkKey} from './device-artwork';
import {element} from './dom';
import {icon} from '../icons';
import {cameraOutlineIcon} from './camera-outline-icons';
import {cameraSoundIcon} from './camera-sound-icons';
import {CameraFullscreenZoom} from './camera-fullscreen-zoom';
import {normalizeError} from '../logic';
import {cameraViewMessage} from '../playback-error';
import {CameraStreamRetry,isCameraInterruption} from '../camera-stream-retry';
import {cameraQualityButtonLabel,type CameraQualitySizes} from '../camera-quality';
import type {CameraFeatures,CameraMediaEvidence} from '../camera-types';
import {renderCameraQualityDialog} from './camera-control-view';
import {dismissOnBackdrop} from './dialog-dismiss';
import type {AppError,Device,DeviceContext} from '../types';
import './camera-card.css';
import type {CameraLensRecovery} from '../camera-lens-recovery';

export type CameraCardSource={target:DeviceContext}|{widgetId:string};
type RestingState='idle'|'paused';
type State=RestingState|'loading'|'playing'|'error';
export interface CameraCardHandoff {
 frame:HTMLCanvasElement;
 lensId?:number;
 take:()=>Promise<{id:string;quality?:string;videoOnly?:boolean;transport?:CameraMediaEvidence;recoveries?:ReadonlyMap<number,CameraLensRecovery>}|undefined>;
 discard:()=>void;
}
interface CameraPreviewQuality {id:string;profiles:CameraFeatures['qualities'];sizes:CameraQualitySizes}
export interface CameraPreview {
 lensId?:number;
 close:()=>Promise<void>;
 setSound:(enabled:boolean)=>Promise<void>;
 redraw?:()=>void;
 capture?:()=>HTMLCanvasElement|undefined;
 quality?:()=>CameraPreviewQuality;
 setQuality?:(quality:string)=>Promise<void>;
 handoff?:CameraCardHandoff['take'];
 stopDetail?:(sessionId:string)=>Promise<void>;
}
export interface CameraPreviewView {
 signal:AbortSignal;
 surface:HTMLElement;
 lensId?:number;
 fit?:()=>'cover'|'contain';
 frame:(canListen:boolean,qualityChanged?:boolean)=>void;
 manualRetry?:boolean;
 userInitiated?:boolean;
 waiting:(issue?:AppError)=>void;
 ended:()=>void;
 fail:(failure:AppError)=>void;
}
export type CameraPreviewDriver=(view:CameraPreviewView)=>Promise<CameraPreview>;

function control(label:string,glyph:SVGSVGElement,activate:()=>void,className=''):HTMLButtonElement{
 const node=element('button',`camera-card-button card-control ${className}`,glyph);
 node.type='button';
 node.setAttribute('aria-label',label);
 node.addEventListener('click',event=>{event.stopPropagation();if(!node.disabled&&event.detail<=1)activate();});
 node.addEventListener('pointerdown',event=>event.stopPropagation());
 return node;
}

function pausedPoster(surface:HTMLElement,frame?:HTMLCanvasElement):HTMLCanvasElement|undefined {
 const previous=surface.querySelector<HTMLCanvasElement>(':scope > .camera-card-poster')??undefined;
 if(!frame)return previous;
 // Keep just the colors on the card. The detail gets the original frame.
 const scale=Math.min(1,20/Math.max(frame.width,frame.height));
 const thumbnail=document.createElement('canvas');
 thumbnail.className='camera-card-poster';
 thumbnail.width=Math.max(1,Math.round(frame.width*scale));
 thumbnail.height=Math.max(1,Math.round(frame.height*scale));
 const context=thumbnail.getContext('2d');
 if(!context)return previous;
 context.imageSmoothingQuality='high';
 context.drawImage(frame,0,0,thumbnail.width,thumbnail.height);
 return thumbnail;
}

export class CameraCard {
 readonly root=element('section','camera-card-preview');
 private surface=element('div','camera-card-video');
 private zoom=new CameraFullscreenZoom(this.root,()=>document.fullscreenElement===this.root
  ?this.surface.querySelector<HTMLVideoElement>('video')??undefined:undefined);
 private artwork=element('span');
 private room=element('strong','device-card-title');
 private name=element('span','device-room');
 private status=element('span','camera-card-status');
 private spinner=element('span','camera-card-spinner');
 private entry=control('进入设备',icon('chevron','original-right-chevron'),()=>{void this.navigate(false);},'camera-card-entry');
 private qualityButton=control('切换画质',icon('chevron','original-right-chevron'),()=>this.openQuality(),'camera-card-quality');
 private qualityPanel=element('div','camera-quality-modal camera-quality-fullscreen');
 private play=control('播放实时画面',cameraOutlineIcon('play'),()=>{void this.start(true);},'camera-card-play');
 private pause=control('暂停播放',cameraOutlineIcon('pause'),()=>{void this.stop('paused');});
 private sound=control('开启声音',cameraSoundIcon(false),()=>{void this.toggleSound();});
 private fullscreen=control('全屏',cameraOutlineIcon('fullscreen'),()=>{void this.expand();});
 private tools=element('div','camera-card-tools',this.sound,this.pause,this.fullscreen);
 private state:State='idle';
 private fit:'cover'|'contain'='cover';
 private controller?:AbortController;
 private session?:CameraPreview;
 private cleanup?:Promise<void>;
 private opening?:Promise<CameraPreview>;
 private online=false;
 private resumeWhenOnline=false;
 private resumeInForeground=false;
 private enabled=true;
 private suspended=false;
 private visible=false;
 private canListen=false;
 private audible=false;
 private changingSound=false;
 private changingQuality=false;
 private streamRetry=new CameraStreamRetry();
 private navigating=false;
 private disposed=false;
 private observer?:IntersectionObserver;
 private lifetime=new AbortController();

 constructor(private options:{open:(fullscreen:boolean,prepare:()=>CameraCardHandoff|undefined)=>void|Promise<void>;detached?:boolean;regions?:()=>void;driver:CameraPreviewDriver;observeVisibility?:boolean;lens?:{id:number;label:string}}){
  this.entry.prepend('进入');this.status.setAttribute('role','status');this.spinner.setAttribute('aria-hidden','true');
  this.root.append(this.surface,element('div','camera-card-shade'),element('header','camera-card-header',this.artwork,element('div','camera-card-names',this.room,this.name),this.qualityButton,this.entry),
   element('div','camera-card-center',this.play,this.spinner,this.status),this.tools,this.qualityPanel);
  this.qualityPanel.hidden=true;
  this.qualityButton.setAttribute('aria-haspopup','dialog');
  dismissOnBackdrop(this.qualityPanel,()=>this.closeQuality(true));
  this.qualityPanel.addEventListener('keydown',event=>{
   if(event.key==='Escape'){event.preventDefault();event.stopPropagation();this.closeQuality(true);}
  });
  this.root.addEventListener('click',event=>{
   event.stopPropagation();
   if(event.detail>1||this.navigating||document.fullscreenElement===this.root)return;
   if(this.state==='playing')void this.navigate(false);
   else if(this.state!=='loading')void this.start(true);
  });
  if(!options.detached){
   this.root.addEventListener('pointerenter',e=>{if(!directInput(e))this.setHovered(true);});
   this.root.addEventListener('pointerleave',e=>{if(!directInput(e))this.setHovered(false);});
  }
  this.root.addEventListener('focusin',()=>this.options.regions?.());
  this.root.addEventListener('focusout',()=>this.options.regions?.());
  const signal=this.lifetime.signal;
  document.addEventListener('visibilitychange',()=>{
   if(document.hidden)this.pauseForBackground();else this.resumeVisible();
  },{signal});
  document.addEventListener('fullscreenchange',()=>this.update(),{signal});
  window.addEventListener('pagehide',()=>{void this.stop();},{signal});
  if(options.observeVisibility===false||typeof IntersectionObserver==='undefined')this.visible=true;
  else {
   this.observer=new IntersectionObserver(([entry])=>{
    this.visible=entry.isIntersecting;
    if(!this.visible&&this.root.isConnected){
     if(document.hidden||this.suspended)this.pauseForBackground();else void this.stop('paused');
    }else this.resumeVisible();
    this.update();
   });
   this.observer.observe(this.root);
  }
  this.update();
 }

 setDevice(device:Device,room?:string):void{
  const key=deviceArtworkKey(device,3,true);
  if(this.artwork.dataset.artworkKey!==key){
   const next=deviceArtwork(device,'camera-card-artwork',3,true);
   this.artwork.replaceWith(next);this.artwork=next;
  }
  const location=room||device.roomName||'未分配',lens=this.options.lens;
  this.room.textContent=lens?`${lens.label} · ${location}`:location;
  this.name.textContent=device.name;this.root.setAttribute('aria-label',`${device.name}${lens?' '+lens.label:''}实时预览`);
  this.online=device.online;
  if(!this.online&&(this.controller||this.state!=='idle')){
   const resume=this.state==='loading'||this.state==='playing'||this.resumeInForeground||this.resumeWhenOnline;
   void this.stop();this.resumeWhenOnline=resume;
  }else{this.resumeVisible();this.update();}
 }

 setFit(fit:'cover'|'contain'):void{
  if(this.fit===fit)return;
  this.fit=fit;
  this.root.dataset.cameraFit=fit;
  this.session?.redraw?.();
 }

 setHovered(hovered:boolean):void{
  if(this.root.hasAttribute('data-hover')===hovered)return;
  this.root.toggleAttribute('data-hover',hovered);
  this.options.regions?.();
 }

 setEnabled(enabled:boolean):void{
  if(this.enabled===enabled)return;
  this.enabled=enabled;this.root.hidden=!enabled;
  if(!enabled)void this.stop();else this.update();
 }

 setSuspended(suspended:boolean,resumeOnShow=true):void{
  if(this.suspended===suspended){
   if(suspended&&!resumeOnShow)this.resumeInForeground=this.resumeWhenOnline=false;
   return;
  }
  this.suspended=suspended;
  if(suspended){
   if(resumeOnShow)this.pauseForBackground();else void this.stop('paused');
  }else this.resumeVisible();
  this.update();
 }

 private pauseForBackground():void{
  if(this.state!=='loading'&&this.state!=='playing')return;
  void this.stop('paused');this.resumeInForeground=true;
 }

 private resumeVisible():void{
  if(this.resumeInForeground||this.resumeWhenOnline)void this.start();
 }

 private canStart():boolean{
  return this.enabled&&!this.suspended&&this.visible&&this.online&&!this.controller&&!this.navigating&&!this.disposed&&this.root.isConnected&&!document.hidden;
 }
 async start(userInitiated=false):Promise<void>{
  if(!this.canStart())return;
  const manualRetry=userInitiated&&this.state==='error';
  this.resumeInForeground=this.resumeWhenOnline=false;
  this.state='loading';this.status.textContent='';this.update();
  const controller=new AbortController();this.controller=controller;
  const current=()=>this.controller===controller&&!controller.signal.aborted;
  try{
   await this.cleanup;
   if(!current())return;
   this.opening=this.options.driver({
    signal:controller.signal,surface:this.surface,lensId:this.options.lens?.id,fit:()=>this.fit,manualRetry,userInitiated,
    frame:(canListen,qualityChanged)=>{
     if(!current())return;
     if(this.state==='playing'){if(qualityChanged)this.updateQuality();return;}
     this.streamRetry.reset();
     this.surface.querySelector('.camera-card-poster')?.remove();
     this.canListen=canListen;this.state='playing';this.status.textContent='';this.update();
    },
    waiting:issue=>{if(current()){
     this.state='loading';this.status.textContent=issue?cameraViewMessage(issue,'此镜头暂时没有画面。'):'';
     this.closeQuality();this.update();
    }},
    ended:()=>{if(current())void this.stop('paused');},
    fail:failure=>{if(current())this.streamFailed(failure);},
   });
   const session=await this.opening;
   if(!current()){await session.close();return;}
   this.opening=undefined;
   this.session=session;this.update();
  }catch(error){
   if(!current())return;
   const failure=normalizeError(error);
   if(failure.kind==='cameraPreviewReleased')await this.stop('paused');
   else this.streamFailed(failure);
  }
 }

 private showPausedCover(frame?:HTMLCanvasElement):void{
  const poster=pausedPoster(this.surface,frame);
  this.surface.replaceChildren(...(poster?[poster]:[]));
  this.state=poster?'paused':'idle';
 }

 private releasePreview():void{
  this.controller?.abort();this.controller=undefined;
  if(this.session){
   this.cleanup=this.session.close().catch(()=>{});
   this.session=undefined;
  }else if(this.opening){
   this.cleanup=this.opening.then(session=>session.close()).catch(()=>{});
   this.opening=undefined;
  }
  this.canListen=this.audible=this.changingSound=false;
  this.changingQuality=false;this.closeQuality();
 }

 private stop(next:RestingState='idle',message?:string):Promise<void>{
  const frame=next==='paused'?this.session?.capture?.():undefined;
  this.streamRetry.reset();this.resumeWhenOnline=this.resumeInForeground=false;this.releasePreview();
  if(next==='paused')this.showPausedCover(frame);
  else {this.surface.replaceChildren();this.state=message?'error':'idle';}
  this.status.textContent=message??'';
  if(document.fullscreenElement===this.root)void document.exitFullscreen().catch(()=>{});
  this.update();return this.cleanup??Promise.resolve();
 }
 private streamFailed(failure:AppError):void{
  if(isCameraInterruption(failure)&&this.streamRetry.schedule(()=>{void this.start();})){
   this.releasePreview();this.surface.replaceChildren();this.state='loading';this.status.textContent='';this.update();
  }else void this.stop('idle',cameraViewMessage(failure,'摄像机视频连接失败。'));
 }

 private updateQuality():void{
  const quality=this.session?.quality?.(),full=document.fullscreenElement===this.root;
  this.qualityButton.hidden=!full||this.state!=='playing'||!quality?.profiles.length;
  this.qualityButton.disabled=this.changingQuality;
  if(this.qualityButton.hidden){this.closeQuality();return;}
  const {id,profiles,sizes}=quality!;
  const label=cameraQualityButtonLabel(profiles,id,sizes);
  if(this.qualityButton.textContent!==label)this.qualityButton.textContent=label;
  this.qualityButton.setAttribute('aria-label',`切换画质：${label}`);
  if(!this.qualityPanel.hidden)renderCameraQualityDialog(this.qualityPanel,profiles,id,next=>{void this.changeQuality(next);},sizes);
 }
 private openQuality():void{
  this.qualityPanel.hidden=false;this.qualityButton.setAttribute('aria-expanded','true');this.updateQuality();
  this.qualityPanel.querySelector<HTMLButtonElement>('[aria-checked=true],button')?.focus({preventScroll:true});
 }
 private closeQuality(focus=false):void{
  if(this.qualityPanel.hidden)return;
  this.qualityPanel.hidden=true;this.qualityButton.setAttribute('aria-expanded','false');
  if(focus&&!this.qualityButton.hidden)this.qualityButton.focus({preventScroll:true});
 }
 private async changeQuality(quality:string):Promise<void>{
  const session=this.session;
  if(!session?.setQuality||this.changingQuality)return;
  this.closeQuality(true);this.changingQuality=true;this.updateQuality();
  try{await session.setQuality(quality);}
  catch(error){
   if(this.session===session&&normalizeError(error).kind==='cameraQualityUncertain'){
    this.streamFailed({kind:'videoDisconnected',message:'画质切换未确认。',retryable:true});
   }
  }finally{
   if(this.session===session){this.changingQuality=false;this.updateQuality();}
  }
 }

 private async toggleSound():Promise<void>{
  const session=this.session;
  if(!session||!this.canListen||this.changingSound)return;
  this.changingSound=true;this.update();
  try{await session.setSound(!this.audible);if(this.session===session)this.audible=!this.audible;}
  catch{/* Keep the previous audible state if sound could not be started. */}
  finally{if(this.session===session){this.changingSound=false;this.update();}}
 }

 private async navigate(fullscreen:boolean):Promise<void>{
  if(!this.enabled||this.suspended||this.disposed||this.navigating||this.changingQuality)return;
  this.navigating=true;
  try{
   if(this.options.detached){
    // A desktop pin has its own scoped session. Wait for its release before
    // allowing the detail viewer to connect, including while the pin is loading.
    await this.stop('paused');
    if(!this.enabled||this.suspended||this.disposed)return;
   }
   await this.options.open(fullscreen,()=>this.prepareNavigation());
  }finally{
   this.navigating=false;
   if(!this.disposed)this.update();
  }
 }

 private prepareNavigation():CameraCardHandoff|undefined{
  const session=this.session,frame=session?.capture?.();
  if(!session?.handoff||!session.stopDetail||!frame){
   void this.stop('paused');
   return;
  }
  const transfer=session.handoff();
  this.session=undefined;
  this.controller?.abort();this.controller=undefined;
  this.canListen=this.audible=this.changingSound=false;
  frame.classList.add('camera-handoff-frame');
  this.showPausedCover(frame);this.update();
  let consumed=false;
  return {frame,lensId:session.lensId,
   take:()=>{consumed=true;return transfer;},
   discard:()=>{if(!consumed){consumed=true;void transfer.then(result=>result?session.stopDetail?.(result.id):undefined).catch(()=>{});}},
  };
 }

 private async expand():Promise<void>{
  if(this.options.detached){await this.navigate(true);return;}
  try{
   if(document.fullscreenElement===this.root)await document.exitFullscreen();
   else await this.root.requestFullscreen();
  }catch{/* Fullscreen availability is platform-dependent. */}
 }

 private update():void{
  this.zoom.sync();
  const focused=document.activeElement;
  if(this.root.dataset.previewState!==this.state)this.root.dataset.previewState=this.state;
  const playing=this.state==='playing',loading=this.state==='loading';
  this.play.hidden=playing||loading;
  this.play.disabled=!this.enabled||this.suspended||!this.online||!this.visible||this.navigating;
  this.entry.disabled=this.navigating||this.changingQuality;
  this.spinner.hidden=!loading;
  this.root.setAttribute('aria-busy',String(loading));
  this.root.inert=this.suspended;
  if(this.state==='idle')this.status.textContent=this.online?'':'设备离线';
  this.status.hidden=!this.status.textContent;
  this.tools.hidden=!playing;
  this.sound.disabled=!this.canListen||!this.session||this.changingSound;
  this.sound.setAttribute('aria-label',this.audible?'静音':'开启声音');
  this.sound.setAttribute('aria-pressed',String(this.audible));
  if(this.sound.dataset.audible!==String(this.audible)){
   this.sound.replaceChildren(cameraSoundIcon(this.audible));this.sound.dataset.audible=String(this.audible);
  }
  this.fullscreen.setAttribute('aria-label',document.fullscreenElement===this.root?'退出全屏':'全屏');
  this.updateQuality();
  if(focused instanceof HTMLElement&&focused.matches(':focus-visible')&&this.root.contains(focused)&&focused.closest('[hidden]')){
   (playing?this.pause:loading?this.entry:this.play).focus({preventScroll:true});
  }
  this.options.regions?.();
 }

 dispose():void{
  this.disposed=true;this.observer?.disconnect();this.lifetime.abort();void this.stop();this.zoom.close();this.root.remove();
 }
}
