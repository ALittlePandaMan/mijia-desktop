import type mpegts from 'mpegts.js';
import {isTauri} from '@tauri-apps/api/core';
import {cancelMediaFrame,detachSurface,mediaView,requestMediaFrame} from './media-surface';
import {canUseSoftware,decoderRuntimeMissing,playFailure,systemPlaybackFailure,type PlaybackFailure} from './playback-error';
import {REPLAY_FORWARD_BYTES} from './camera-replay-buffer';
let engine:typeof mpegts|undefined;
let loading:Promise<typeof mpegts>|undefined;
/** One shared, retryable feature load; does not create a transport or decoder. */
export function loadVideoEngine():Promise<typeof mpegts>{
 return loading??=import('mpegts.js').then(module=>engine=module.default).catch(error=>{loading=undefined;throw error;});
}
export function nativeVideoSupported():boolean{return isTauri()||!!engine?.isSupported();}

export interface NativeVideoPlayer {
 readonly waitingForDecoder:boolean;
 readonly canPresent:boolean;
 readonly awaitingFirstFrame:boolean;
 setPresentationHidden(hidden:boolean):void;
 resumeAfterMove():void;
 feed(data:ArrayBuffer,keyframe?:boolean):void;
 play():Promise<void>;
 pause():void;
 destroy():void;
}
/** Shared inert MPEG-TS IPC loader for the detail viewer and monitor tiles. */
function systemVideoPlayer(video:HTMLVideoElement,attach:(feed:(buffer:ArrayBuffer)=>void)=>()=>void,error:(type:string,detail:string)=>void,live=true):mpegts.Player {
 const mpegts=engine;if(!mpegts)throw Error('视频组件尚未加载，请重试。');
 class IpcLoader implements mpegts.BaseLoader {
  _status=0;_needStash=false;readonly type='xiaomi-native-session';get status(){return this._status}get needStashBuffer(){return false}
  onContentLengthKnown!:(length:number)=>void;onURLRedirect!:(url:string)=>void;onDataArrival!:(data:ArrayBuffer,start:number,length?:number)=>void;onError!:(type:mpegts.LoaderErrors,error:mpegts.LoaderErrorMessage)=>void;onComplete!:(from:number,to:number)=>void;
  private offset=0;private detach?:()=>void;
  isWorking(){return this._status===2}
  open(){this._status=2;this.detach=attach(buffer=>{if(this._status!==2)return;const start=this.offset;this.offset+=buffer.byteLength;this.onDataArrival(buffer,start,this.offset);});}
  abort(){this._status=4;this.detach?.();this.detach=undefined;}
  destroy(){this.abort();}
 }
 mpegts.LoggingControl.applyConfig({enableAll:false,enableDebug:false,enableInfo:false,enableWarn:false,enableError:false});
 const player=mpegts.createPlayer({type:'mpegts',isLive:live,hasAudio:false,hasVideo:true,url:'native-session'},{customLoader:IpcLoader,enableWorker:false,enableStashBuffer:false,lazyLoad:false,liveBufferLatencyChasing:live,liveBufferLatencyMaxLatency:2,liveBufferLatencyMinRemain:.5,autoCleanupSourceBuffer:true,autoCleanupMaxBackwardDuration:live?30:8,autoCleanupMinBackwardDuration:live?15:4});
 player.on(mpegts.Events.ERROR,error);player.attachMediaElement(video);player.load();return player;
}

export const SYSTEM_FIRST_FRAME_MS=12000;
export const SOFTWARE_FIRST_FRAME_MS=15000;
const LIVE_GOP_LIMIT=4*1024*1024;

export class LiveGop {
 private packets:ArrayBuffer[]=[];
 private size=0;
 private gap=true;
 private initial=true;
 constructor(private limit=LIVE_GOP_LIMIT){}
 push(data:ArrayBuffer,keyframe?:boolean):void{
  if(keyframe===true){this.clear();this.gap=false;}
  else if(keyframe===undefined&&this.initial)this.gap=false;
  this.initial=false;
  if(this.gap)return;
  if(this.size+data.byteLength>this.limit){this.gap=true;return;}
  this.packets.push(data);this.size+=data.byteLength;
 }
 take():{packets:ArrayBuffer[];needsKeyframe:boolean}{
  const result={packets:this.packets,needsKeyframe:this.gap||!this.packets.length};
  this.clear();return result;
 }
 clear():void{this.packets=[];this.size=0;this.gap=true;this.initial=true;}
}

/** A decoder switch only consumes packets already delivered to this lens. */
export function nativeVideoPlayer(video:HTMLVideoElement,error:(kind:PlaybackFailure)=>void,live=true,capacityChanged?:(waiting:boolean)=>void,preview=false,preference={software:false}):NativeVideoPlayer{
 let system:mpegts.Player|undefined,soft:import('./software-video').CompatVideo|undefined,push:((data:ArrayBuffer)=>void)|undefined;
 let mode:'system'|'opening'|'software'|'failed'='system';
 let closed=false,hidden=false,wantsPlayback=video.autoplay,presented=false,received=false;
 let timer:ReturnType<typeof setTimeout>|undefined,frame:number|undefined;
 let waitingForDecoder=false,needsKeyframe=false;
 let moveResumePending=false;
 const gop=new LiveGop();
 let replayCache:ArrayBuffer[]=[],replayBytes=0;
 const lifetime=new AbortController();
 const setDecoderWaiting=(waiting:boolean)=>{
  if(waitingForDecoder===waiting)return;
  waitingForDecoder=waiting;
  if(!closed)capacityChanged?.(waiting);
 };
 const clearInput=()=>{gop.clear();replayCache=[];replayBytes=0;};
 const stopWatching=()=>{
  clearTimeout(timer);timer=undefined;
  if(frame!==undefined)cancelMediaFrame(video,frame);
  frame=undefined;
 };
 const arm=()=>{
  if(closed||hidden||presented||timer!==undefined)return;
  const current=mode;
  if(current!=='software'&&(current!=='system'||!received))return;
  timer=setTimeout(()=>{
   timer=undefined;
   if(closed||hidden||presented||mode!==current)return;
   if(current==='system')void fallback('timeout');
   else fail('timeout');
  },current==='system'?SYSTEM_FIRST_FRAME_MS:SOFTWARE_FIRST_FRAME_MS);
 };
 const watch=()=>{
  if(closed||hidden||presented||frame!==undefined)return;
  frame=requestMediaFrame(video,(_now,metadata)=>{
   frame=undefined;
   if(closed||hidden||mode==='opening'||mode==='failed')return;
   if(metadata.width<=0||metadata.height<=0||metadata.presentedFrames<=0){watch();return;}
   presented=true;clearInput();stopWatching();
  });
 };
 const cache=(data:ArrayBuffer,keyframe?:boolean)=>{
  if(live){gop.push(data,keyframe);return;}
  if(data.byteLength>REPLAY_FORWARD_BYTES)return;
  while(replayBytes+data.byteLength>REPLAY_FORWARD_BYTES&&replayCache.length)replayBytes-=replayCache.shift()!.byteLength;
  replayCache.push(data);replayBytes+=data.byteLength;
 };
 const feed=(data:ArrayBuffer,keyframe?:boolean)=>{
  if(closed||mode==='failed'||!data.byteLength)return;
  if(soft){
   if(needsKeyframe&&keyframe===false)return;
   needsKeyframe=false;void soft.feed(data,keyframe).catch(()=>{});return;
  }
  if(!presented)cache(data,keyframe);
  received=true;arm();push?.(data);
 };
 const clearSystem=()=>{
  push=undefined;const player=system;system=undefined;
  if(player)for(const command of [()=>player.pause(),()=>player.unload(),()=>player.detachMediaElement(),()=>player.destroy()]){
   try{command();}catch{/* Failed MSE paths may already be detached. */}
  }
 };
 const fail=(kind:PlaybackFailure)=>{
  if(closed||mode==='failed')return;
  mode='failed';stopWatching();clearInput();setDecoderWaiting(false);error(kind);
 };
 const openSoftware=async()=>{
  mode='opening';presented=false;stopWatching();
  try{
   const {CompatVideo}=await import('./software-video');if(closed)return;
   const next=await CompatVideo.open(video,{
    format:'mpegts',preserveSource:live&&!preview,replay:!live,signal:lifetime.signal,
    error:(_message,kind)=>fail(kind==='decodeRender'?'render':'decode'),
    capacity:waiting=>{if(waiting)setDecoderWaiting(true);},
    yielded:live?()=>{
     if(closed||mode!=='software')return;
     soft=undefined;setDecoderWaiting(true);void openSoftware();
    }:undefined,
   });
   if(closed){detachSurface(video,next);return;}
   soft=next;mode='software';setDecoderWaiting(false);
   const pending=live?gop.take():{packets:replayCache,needsKeyframe:false};
   clearInput();needsKeyframe=pending.needsKeyframe;
   watch();arm();
   for(const data of pending.packets)void next.feed(data).catch(()=>{});
   if(wantsPlayback)await next.play();else next.pause();
  }catch(reason){if(!closed)fail(decoderRuntimeMissing(reason)?'runtime':'start');}
 };
 const fallback=async(reason:PlaybackFailure='unsupported')=>{
  if(closed||mode!=='system')return;
  if(!isTauri()){fail(reason);return;}
  preference.software=true;mode='opening';
  const rate=video.playbackRate;wantsPlayback||=!video.paused;
  stopWatching();clearSystem();video.removeAttribute('src');video.load();video.playbackRate=rate;
  await openSoftware();
 };
 const failed=()=>{
  if(closed||mode!=='system')return;
  const kind=systemPlaybackFailure(video.error?.code);
  if(kind&&canUseSoftware(kind))void fallback(kind);else if(kind)fail(kind);
 };
 video.addEventListener('error',failed);
 try{
  if(preference.software||!engine?.isSupported()||!video.requestVideoFrameCallback)void fallback();
  else{
   system=systemVideoPlayer(video,next=>{push=next;return()=>{push=undefined;};},(type,detail)=>{
    if(closed||mode!=='system')return;
    const kind=systemPlaybackFailure(video.error?.code);
    if(type===engine?.ErrorTypes.NETWORK_ERROR||kind==='network')fail('network');
    else if(detail===engine?.ErrorDetails.MEDIA_CODEC_UNSUPPORTED||detail===engine?.ErrorDetails.MEDIA_MSE_ERROR||live)void fallback('format');
    else fail('format');
   },live);
   if(mode!=='system')clearSystem();else watch();
  }
 }catch{void fallback();}
 const destroy=()=>{
  if(closed)return;
  closed=true;lifetime.abort();stopWatching();video.removeEventListener('error',failed);
  clearSystem();detachSurface(video);soft=undefined;clearInput();
 };
 const play=async()=>{
  wantsPlayback=true;
  if(closed||mode==='opening'||mode==='failed')return;
  try{await mediaView(video).play();}
  catch(issue){
   if(closed)return;
   const kind=playFailure(issue,video.error?.code);
   if(!kind||kind==='policy')throw issue;
   if(mode==='system'&&canUseSoftware(kind)){await fallback(kind);return;}
   fail(kind);
  }
 };
 const resumeAfterMove=()=>{
  if(moveResumePending||closed||mode!=='system'||!wantsPlayback)return;
  moveResumePending=true;
  // A legacy DOM move can pause the media asynchronously. Wait until the moved
  // element is attached again and check the same player's current play intent.
  requestAnimationFrame(()=>{
   moveResumePending=false;
   if(!closed&&mode==='system'&&wantsPlayback&&!hidden&&video.isConnected&&video.paused)void play().catch(()=>{});
  });
 };
 const setPresentationHidden=(value:boolean)=>{
  if(hidden===value)return;
  hidden=value;
  if(hidden)stopWatching();else{watch();arm();}
 };
 return {get waitingForDecoder(){return waitingForDecoder;},get canPresent(){return mode==='system'||mode==='software';},get awaitingFirstFrame(){return !presented&&mode!=='failed';},setPresentationHidden,resumeAfterMove,feed,play,pause:()=>{wantsPlayback=false;mediaView(video).pause();},destroy};
}
