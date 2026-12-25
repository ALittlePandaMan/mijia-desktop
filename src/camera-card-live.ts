import {watchCamera} from './feedback-camera';
import {CameraAttempt} from './camera-diagnostic';
import {invoke} from '@tauri-apps/api/core';
import {CameraAudio} from './camera-audio';
import {CameraLensPlayer} from './camera-lens-player';
import {CameraLensRecovery} from './camera-lens-recovery';
import {CameraQualityReadings} from './camera-quality-readings';
import {loadVideoEngine} from './native-video';
import {mediaSource,mediaView,setMediaContext} from './media-surface';
import {normalizeError} from './logic';
import {cameraViewMessage,playbackIssue} from './playback-error';
import {CAMERA_READ_BATCH,type CameraEvent,type CameraFeatures,type CameraReply} from './camera-types';
import type {AppError,DeviceContext} from './types';
import type {CameraCardSource,CameraPreview,CameraPreviewDriver,CameraPreviewView} from './ui/camera-card';

/** Paint the desktop card into a transparent, rounded frame. Video overlays
 * in the transparent native host can bypass the surrounding CSS clip. */
function desktopFrames(surface:HTMLElement,video:HTMLVideoElement,getFit:()=>'cover'|'contain'=()=>'cover'){
 const canvas=document.createElement('canvas');
 canvas.className='camera-card-frame';
 canvas.setAttribute('role','img');
 canvas.setAttribute('aria-label',video.getAttribute('aria-label')??'摄像机实时画面');
 const context=canvas.getContext('2d');
 let width=0,height=0,radius=0,nextPaint=0,lastFit:'cover'|'contain'|undefined;
 const measure=()=>{
  const bounds=surface.getBoundingClientRect();
  if(bounds.width<=0||bounds.height<=0||surface.clientWidth<=0)return;
  const scale=Math.min(devicePixelRatio,1280/Math.max(bounds.width,bounds.height));
  width=Math.max(1,Math.round(bounds.width*scale));height=Math.max(1,Math.round(bounds.height*scale));
  const logicalRadius=parseFloat(getComputedStyle(surface).getPropertyValue('--home-card-radius'))||20;
  radius=logicalRadius*width/surface.clientWidth;
 };
 const observer=new ResizeObserver(measure);
 observer.observe(surface);
 return {
  draw(){
   if(!context)return false;
   if(!width||!height)measure();
   const fit=getFit();
   const now=performance.now(),resized=canvas.width!==width||canvas.height!==height||lastFit!==fit;
   if(!width||!height)return false;
   if(canvas.isConnected&&!resized&&now<nextPaint)return true;
   const source=mediaSource(video),[sourceWidth,sourceHeight]=source instanceof HTMLCanvasElement
    ?[source.width,source.height]:[video.videoWidth,video.videoHeight];
   if(!sourceWidth||!sourceHeight)return false;
   if(canvas.width!==width||canvas.height!==height){canvas.width=width;canvas.height=height;}
   lastFit=fit;
   const scale=fit==='contain'?Math.min(width/sourceWidth,height/sourceHeight):Math.max(width/sourceWidth,height/sourceHeight);
   const drawWidth=sourceWidth*scale,drawHeight=sourceHeight*scale;
   context.clearRect(0,0,width,height);
   context.save();
   try{
    context.beginPath();context.roundRect(0,0,width,height,radius);context.clip();
    if(fit==='contain'){context.fillStyle='#000';context.fillRect(0,0,width,height);}
    context.drawImage(source,(width-drawWidth)/2,(height-drawHeight)/2,drawWidth,drawHeight);
   }catch{return false;}
   finally{context.restore();}
   if(!canvas.isConnected)surface.append(canvas);
   nextPaint=Math.max(nextPaint+1000/30,now);
   return true;
  },
  dispose(){observer.disconnect();canvas.remove();canvas.width=canvas.height=0;},
 };
}

function captureFrame(video?:HTMLVideoElement):HTMLCanvasElement|undefined{
 if(!video)return;
 const {readyState,videoWidth,videoHeight}=mediaView(video);
 if(readyState<2||!videoWidth||!videoHeight)return;
 const scale=Math.min(1,960/Math.max(videoWidth,videoHeight));
 const canvas=document.createElement('canvas');
 canvas.width=Math.max(1,Math.round(videoWidth*scale));
 canvas.height=Math.max(1,Math.round(videoHeight*scale));
 const context=canvas.getContext('2d');
 if(!context)return;
 try{context.drawImage(mediaSource(video),0,0,canvas.width,canvas.height);return canvas;}
 catch{return;}
}

interface OpenedPreview { context:DeviceContext; model:string; lensIds:number[]; listen:boolean; qualities:CameraFeatures['qualities']; quality:string }
interface PreviewViewer {
 view:CameraPreviewView;
 abort:()=>void;
 audible:boolean;
 player?:CameraLensPlayer;
 desktop?:ReturnType<typeof desktopFrames>;
 deadline?:ReturnType<typeof setTimeout>;
 recoveryDeadline?:ReturnType<typeof setTimeout>;
}

/** One scoped device stream feeds whichever of its lens cards are playing. */
class CameraPreviewSession {
 private attempt=new CameraAttempt();
 private finishObservation?:()=>void;
 private readonly id=crypto.randomUUID();
 private readonly audio=new CameraAudio();
 private readonly viewers=new Set<PreviewViewer>();
 private readonly lenses=new Map<number,CameraLensRecovery>();
 private readonly opening:Promise<OpenedPreview>;
 private reading?:Promise<CameraEvent[]>;
 private timer?:ReturnType<typeof setTimeout>;
 private soundTask=Promise.resolve();
 private qualityTask?:Promise<void>;
 private quality='sd';
 private qualityReadings=new CameraQualityReadings();
 private videoOnly=false;
 private transport?:CameraEvent['evidence'];
 private listening=false;
 private started=false;
 private retired=false;
 closing?:Promise<void>;

 constructor(private source:CameraCardSource,allLenses:boolean,manual:boolean){
  this.opening=this.open(allLenses,manual);
 }

 private async open(allLenses:boolean,manual:boolean):Promise<OpenedPreview>{
  await loadVideoEngine().catch(()=>{ /* Existing compatibility decoder is available on desktop. */ });
  if(this.retired)throw new DOMException('Preview closed','AbortError');
  const result=await invoke<OpenedPreview>('camera_card_preview_open',{id:this.id,...this.source,allLenses,manual});
  if(this.retired){await this.release();throw new DOMException('Preview closed','AbortError');}
  this.attempt.begin();
  this.finishObservation=watchCamera({target:result.context,previewId:this.id},this.attempt,()=>{
   const players=[...this.viewers].map(item=>item.player);
   return [players.find(player=>player?.lensId===0)?.playback,players.find(player=>player?.lensId===10)?.playback];
  });
  this.quality=result.quality;
  this.qualityReadings.bind(result.context,result.model);this.qualityReadings.reset(this.quality);
  return result;
 }

 async subscribe(view:CameraPreviewView):Promise<CameraPreview>{
  const viewer:PreviewViewer={view,audible:false,abort:()=>{void this.unsubscribe(viewer);}};
  this.viewers.add(viewer);
  view.signal.addEventListener('abort',viewer.abort,{once:true});
  try{
   const result=await this.opening;
   view.signal.throwIfAborted();
   if(this.retired)throw new DOMException('Preview closed','AbortError');
   const lensId=view.lensId??result.lensIds[0];
   if(lensId===undefined||!result.lensIds.includes(lensId))throw Error('此设备暂时没有该镜头的画面。');
   const shared=result.lensIds.length>1;
   const recovery=this.lenses.get(lensId)??new CameraLensRecovery();
   this.lenses.set(lensId,recovery);
   if(view.manualRetry)recovery.retry();
   const player=new CameraLensPlayer(lensId,()=>{
    if(viewer.desktop&&!viewer.desktop.draw()){
     viewer.deadline??=setTimeout(()=>view.fail(playbackIssue('render')),5000);return;
    }
    clearTimeout(viewer.deadline);viewer.deadline=undefined;
    const size=mediaView(player.video);
    this.attempt.rendered(size.videoWidth,size.videoHeight,lensId);
    const qualityChanged=this.qualityReadings.observe(lensId,{width:size.videoWidth,height:size.videoHeight},String(player.streamRevision),player.liveQuality);
    view.frame(!this.videoOnly&&result.listen,qualityChanged);
    if(!this.videoOnly&&!this.qualityTask&&this.qualityReadings.takeLowQualityRetry(lensId,result.qualities??[])){
     this.finishViews({kind:'videoQualityRestore',message:'未收到所选画质的画面。',retryable:true});
    }
   },issue=>{
    this.attempt.fail(issue,lensId);
    if(shared&&recovery.canRecover){
     if(viewer.recoveryDeadline!==undefined)return;
     view.waiting(issue);
     viewer.recoveryDeadline=setTimeout(()=>{
      viewer.recoveryDeadline=undefined;
      if(!view.signal.aborted&&!player.hasMediaInput&&!player.playing){
       recovery.interrupted(false);
       view.fail({...issue,retryable:false});
      }
     },18000);
    }else view.fail(shared?{...issue,retryable:false}:issue);
   },true,recovery);
   player.setStatusVisible(false);
   viewer.player=player;player.playback.changed=this.attempt.changed;
   setMediaContext(player.video,()=>({...result.context,previewLeaseId:this.id}));
   if('widgetId' in this.source){
    player.viewport.classList.add('camera-card-source');
    viewer.desktop=desktopFrames(view.surface,player.video,view.fit);
   }
   view.surface.append(player.viewport);
   // Native TUTK can try LAN, remote discovery and one bounded HLS start
   // before presenting media. Decoder progress uses its own watchdog.
   viewer.deadline=setTimeout(()=>{
    viewer.deadline=undefined;
    const issue={kind:'videoInputTimeout',message:'等待摄像机首帧超时。',retryable:true};
    if(shared)player.unavailable(issue.message,issue);
    else view.fail(issue);
   },45000);
   if(!this.started){this.started=true;void this.read();}
   const target='target' in this.source?this.source.target:undefined;
   return {lensId,close:()=>this.unsubscribe(viewer),capture:()=>captureFrame(player.video),
    redraw:()=>{viewer.desktop?.draw();},
    setSound:enabled=>this.setSound(viewer,enabled),
    quality:()=>({id:this.quality,profiles:this.videoOnly?[]:result.qualities??[],sizes:this.qualityReadings.sizes(lensId)}),
    setQuality:quality=>this.setQuality(quality,result.qualities),
    handoff:target&&(()=>this.handoff(target)),
    stopDetail:target&&(sessionId=>invoke<void>('stop_camera',{...target,sessionId})),
   };
  }catch(error){await this.unsubscribe(viewer);throw error;}
 }

 private async read():Promise<void>{
  if(this.retired)return;
  const request=this.reading=invoke<CameraEvent[]>('camera_card_preview_read',{id:this.id});
  try{
   const events=await request;
   for(const event of events){
    if(this.retired)return;
    this.attempt.observeTransport(event.evidence);
    if(event.state==='authenticated'){this.attempt.mark('authenticated');this.attempt.retainPrior(event.prior);}
    if(event.state==='media'){this.attempt.mark('firstMedia');this.attempt.format(event.codec);}
    if(event.state==='audio')this.attempt.format(undefined,event.sampleRate);
    if(event.error&&event.lensId!==undefined)this.attempt.fail(event.error,event.lensId);
    if(event.state==='authenticated'||event.evidence?.controls){
     const {protocolId,tutkVersion,route,controls,videoOnly}=event.evidence??{};
     this.transport={protocolId,tutkVersion,route,controls,videoOnly};
    }
    if(event.evidence?.route==='cloud'&&event.evidence.videoOnly)this.videoOnly=true;
    if(event.lensId===undefined){
     if(event.error){this.finishViews(event.error);return;}
     if(event.state==='stopped'){this.finishViews();return;}
    }
    if(event.state==='audio'){
     if(this.listening)this.audio.receive(event,()=>{});
     continue;
    }
    const lensId=event.lensId??0;
    for(const viewer of this.viewers){
     const {view,player}=viewer;
     if(!player||player.lensId!==lensId||(event.streamRevision??0)<player.streamRevision)continue;
     if(event.state==='lens-unavailable'||event.state==='error'&&event.lensId!==undefined){
      clearTimeout(viewer.deadline);viewer.deadline=undefined;
      const issue=event.error??{kind:'videoFrameTimeout',message:'此镜头暂时没有画面。',retryable:true};
      player.unavailable(cameraViewMessage(issue,'此镜头暂时没有画面。'),issue);
     }else if(event.error||event.state==='stopped')view.fail(event.error??{kind:'videoDisconnected',message:'此镜头已停止。',retryable:true});
     else if(event.state==='media'||event.state==='waiting-frame'){
      const firstInput=!player.hasMediaInput;
      player.feed(event);
      if(firstInput&&player.hasMediaInput){
       clearTimeout(viewer.deadline);viewer.deadline=undefined;
       clearTimeout(viewer.recoveryDeadline);viewer.recoveryDeadline=undefined;
      }
     }
    }
   }
   if(!this.retired)this.timer=setTimeout(()=>{void this.read();},events.length>=CAMERA_READ_BATCH?0:70);
  }catch(error){
   if(this.retired)return;
   const failure=normalizeError(error);
   this.finishViews(failure.kind==='cameraPreviewReleased'?undefined:failure);
  }finally{
   if(this.reading===request)this.reading=undefined;
  }
 }

 private finishViews(failure?:AppError):void {
  if(failure)this.attempt.fail(failure);
  for(const {view} of [...this.viewers])failure?view.fail(failure):view.ended();
 }

 private detach({view,player,desktop,deadline,recoveryDeadline,abort}:PreviewViewer):void{
  clearTimeout(deadline);
  clearTimeout(recoveryDeadline);
  view.signal.removeEventListener('abort',abort);
  player?.dispose();player?.viewport.remove();desktop?.dispose();
 }

 private unsubscribe(viewer:PreviewViewer):Promise<void>{
  if(this.viewers.size===1&&this.viewers.has(viewer))this.finishObservation?.();
  if(!this.viewers.delete(viewer))return this.closing??Promise.resolve();
  this.detach(viewer);
  if(this.viewers.size)return viewer.audible?this.setSound(viewer,false).catch(()=>{}):Promise.resolve();
  this.retire();
  this.closing=Promise.allSettled([this.release(),this.opening,this.soundTask,this.qualityTask]).then(()=>{});
  return this.closing;
 }

 private retire():void{
  this.finishObservation?.();this.finishObservation=undefined;
  this.retired=true;
  clearTimeout(this.timer);
  this.audio.dispose();
  for(const viewer of this.viewers)this.detach(viewer);
  this.viewers.clear();
 }

 private release():Promise<void>{
  return invoke<void>('camera_card_preview_close',{id:this.id}).catch(()=>{});
 }

 private handoff(target:DeviceContext):ReturnType<NonNullable<CameraPreview['handoff']>>{
  if(this.retired)return Promise.resolve(undefined);
  this.retire();
  const transfer=(async()=>{
   await Promise.allSettled([this.reading,this.soundTask,this.qualityTask]);
   try{
    if(this.listening)await invoke('camera_card_preview_listen',{id:this.id,enabled:false});
    const id=await invoke<string>('camera_card_preview_adopt',{id:this.id,target});
    return {id,quality:this.quality,videoOnly:this.videoOnly,transport:this.transport,recoveries:this.lenses};
   }catch{await this.release();return;}
  })();
  this.closing=transfer.then(()=>{});
  return transfer;
 }

 private async setQuality(quality:string,profiles:CameraFeatures['qualities']):Promise<void>{
  if(this.retired||this.qualityTask||!profiles?.some(profile=>profile.id===quality))return;
  this.qualityReadings.begin(quality);
  const task=invoke<CameraReply>('camera_card_preview_quality',{id:this.id,quality}).then(reply=>{
   if(reply.state==='confirmed'){
    if(this.quality!==quality)for(const recovery of this.lenses.values())recovery.newCycle();
    this.quality=quality;this.qualityReadings.confirm(quality);
   }
   else this.qualityReadings.cancel();
  },error=>{this.qualityReadings.cancel();throw error;});
  this.qualityTask=task;
  try{await task;}finally{if(this.qualityTask===task)this.qualityTask=undefined;}
 }

 private setSound(viewer:PreviewViewer,enabled:boolean):Promise<void>{
  this.soundTask=this.soundTask.catch(()=>{}).then(async()=>{
   if(this.retired)return;
   const previous=viewer.audible;
   viewer.audible=enabled&&this.viewers.has(viewer);
   const listening=()=>[...this.viewers].some(entry=>entry.audible);
   const next=listening();
   if(next===this.listening)return;
   try{
    await this.audio.listen(next);
    if(this.retired)return;
    await invoke('camera_card_preview_listen',{id:this.id,enabled:next});
    this.listening=next;
   }catch(error){
    viewer.audible=previous;
    if(!this.retired)await this.audio.listen(listening()).catch(()=>{});
    throw error;
   }
  });
  return this.soundTask;
 }
}

export function cameraPreview(source:CameraCardSource,allLenses:boolean):CameraPreviewDriver{
 let active:CameraPreviewSession|undefined;
 return async view=>{
  while(active?.closing){
   const old=active;
   await old.closing;
   if(active===old)active=undefined;
  }
  view.signal.throwIfAborted();
  active??=new CameraPreviewSession(source,allLenses,view.userInitiated===true);
  return active.subscribe(view);
 };
}
