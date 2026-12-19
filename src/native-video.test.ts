import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {LiveGop,loadVideoEngine,nativeVideoPlayer,SOFTWARE_FIRST_FRAME_MS,SYSTEM_FIRST_FRAME_MS} from './native-video';
import {CameraLensRecovery} from './camera-lens-recovery';
import {PlaybackTrace} from './camera-playback-trace';

const mock=vi.hoisted(()=>({
 frames:new Map<number,VideoFrameRequestCallback>(),
 views:new WeakMap<object,unknown>(),
 open:vi.fn(),feed:vi.fn(),createSystem:vi.fn(),presenters:0,
 system:{on:vi.fn(),attachMediaElement:vi.fn(),load:vi.fn(),pause:vi.fn(),
  unload:vi.fn(),detachMediaElement:vi.fn(),destroy:vi.fn()},
}));
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>true}));
vi.mock('mpegts.js',()=>({default:{
 isSupported:()=>true,LoggingControl:{applyConfig:()=>{}},
 createPlayer:mock.createSystem,Events:{ERROR:'error'},
}}));
vi.mock('./media-surface',()=>({
 mediaView:(video:HTMLVideoElement)=>mock.views.get(video)??video,
 detachSurface:(video:HTMLVideoElement,surface?:unknown)=>{
  if(!surface||mock.views.get(video)===surface)mock.views.delete(video);
 },
 requestMediaFrame:(_video:HTMLVideoElement,callback:VideoFrameRequestCallback)=>{
  const id=++mock.presenters;mock.frames.set(id,callback);return id;
 },
 cancelMediaFrame:(_video:HTMLVideoElement,id:number)=>mock.frames.delete(id),
}));
vi.mock('./software-video',()=>({CompatVideo:{open:mock.open}}));

function video():HTMLVideoElement{
 return Object.assign(new EventTarget(),{
  autoplay:true,paused:false,playbackRate:1,requestVideoFrameCallback:()=>1,
  removeAttribute:()=>{},load:()=>{},play:async()=>{},pause:()=>{},
 }) as unknown as HTMLVideoElement;
}
function present(){
 const frames=[...mock.frames.values()];mock.frames.clear();
 for(const callback of frames)callback(0,{width:640,height:360,presentedFrames:1} as VideoFrameCallbackMetadata);
}
const frame=(byte:number)=>Uint8Array.of(byte).buffer;
const decoder={feed:mock.feed,play:async()=>{},pause:()=>{}};
const tasks=async()=>{await vi.dynamicImportSettled();await Promise.resolve();};
function pendingPlay(){
 let reject!:(issue:unknown)=>void;
 const promise=new Promise<void>((_,fail)=>{reject=fail;});
 return {promise,reject};
}

beforeEach(async()=>{
 vi.stubGlobal('chrome',{webview:new EventTarget()});
 vi.useFakeTimers();mock.frames.clear();
 mock.open.mockReset().mockImplementation(async source=>{mock.views.set(source,decoder);return decoder;});
 mock.feed.mockReset().mockResolvedValue(undefined);
 mock.createSystem.mockReset().mockReturnValue(mock.system);
 await loadVideoEngine();
});
afterEach(()=>{vi.useRealTimers();vi.unstubAllGlobals();});

describe('live video first-frame fallback',()=>{
 it('uses system playback without a WebView2 bridge and never starts a Windows worker',async()=>{
  vi.stubGlobal('chrome',undefined);
  const source=video(),error=vi.fn();
  const player=nativeVideoPlayer(source,error,true,undefined,false,{software:true});
  try{
   expect(mock.createSystem).toHaveBeenCalledOnce();
   Object.defineProperty(source,'error',{value:{code:3}});
   source.dispatchEvent(new Event('error'));
   await tasks();
   expect(error).toHaveBeenCalledWith('decode');
   expect(mock.open).not.toHaveBeenCalled();
  }finally{player.destroy();}
 });
 it.each(['opening','presented'])('ignores a delayed system play rejection while software is %s',async phase=>{
  const source=video(),error=vi.fn(),failure=vi.fn();
  const pending=pendingPlay(),trace=new PlaybackTrace();
  source.play=()=>pending.promise;
  const player=nativeVideoPlayer(source,error,true,undefined,false,{software:false},failure,trace);
  try{
   player.feed(frame(1),true);
   const first=player.play();
   Object.defineProperty(source,'error',{value:{code:4}});
   source.dispatchEvent(new Event('error'));
   if(phase==='presented'){await tasks();present();}
   pending.reject(new DOMException('old MSE request','NotSupportedError'));
   await first;await tasks();
   expect(error).not.toHaveBeenCalled();expect(failure).not.toHaveBeenCalled();
   expect(mock.open).toHaveBeenCalledExactlyOnceWith(source,expect.anything());
   expect(trace.snapshot()?.last_ignored_play).toMatchObject({started_in:'system',returned_in:phase==='opening'?'opening':'software',rejected:true,ignored:true});
   expect(trace.snapshot()?.frame_presented).toBe(phase==='presented');
   if(phase==='opening')present();
   player.feed(frame(2),false);
   expect(mock.feed.mock.calls.map(call=>call[0])).toEqual([frame(1),frame(2)]);
   expect(player.canPresent).toBe(true);
  }finally{player.destroy();}
 });
 it('ignores stale callbacks after a new decoder generation reuses the same video and surface',async()=>{
  const source=video(),pending=pendingPlay(),error=vi.fn(),trace=new PlaybackTrace();
  const reused={...decoder,play:vi.fn().mockImplementationOnce(()=>pending.promise).mockResolvedValue(undefined)};
  mock.open.mockImplementation(async video=>{mock.views.set(video,reused);return reused;});
  const player=nativeVideoPlayer(source,error,true,undefined,false,{software:true},undefined,trace);
  try{
   player.feed(frame(1),true);await tasks();
   const original=trace.snapshot()!.generation,old=mock.open.mock.calls[0][1];
   old.error('','decodeFailed');expect(trace.snapshot()?.mode).toBe('keyframe');
   player.feed(frame(2),true);await tasks();present();
   old.error('','decodeFailed');old.capacity(true);old.yielded();old.progress('input');
   pending.reject(new DOMException('old software','NotSupportedError'));await tasks();
   expect(player.waitingForDecoder).toBe(false);expect(player.canPresent).toBe(true);
   expect(trace.snapshot()).toMatchObject({mode:'software',ffmpeg_input:false,frame_presented:true,
    last_ignored_play:{started_generation:original,returned_generation:trace.snapshot()?.generation,ignored:true}});
   expect(trace.snapshot()?.generation).toBeGreaterThan(original);
   expect(mock.open).toHaveBeenCalledTimes(2);expect(error).not.toHaveBeenCalled();
  }finally{player.destroy();}
 });
 it('invalidates old play promises when another player takes the video element',async()=>{
  const source=video(),pending=pendingPlay(),error=vi.fn();
  source.play=vi.fn().mockReturnValueOnce(pending.promise).mockResolvedValue(undefined);
  const first=nativeVideoPlayer(source,error),playing=first.play();
  const second=nativeVideoPlayer(source,error);
  try{
   await second.play();pending.reject(new DOMException('old','NotSupportedError'));await playing;await tasks();
   expect(mock.open).not.toHaveBeenCalled();expect(first.canPresent).toBe(false);
   expect(second.canPresent).toBe(true);expect(error).not.toHaveBeenCalled();
  }finally{first.destroy();second.destroy();}
 });
 it('bypasses MSE only when requested and distinguishes worker I/O from a presented frame',async()=>{
  vi.stubGlobal('__MIJIA_CAMERA_FORCE_SOFTWARE__',true);
  const source=video(),trace=new PlaybackTrace(),error=vi.fn();
  const player=nativeVideoPlayer(source,error,true,undefined,false,undefined,undefined,trace);
  try{
   expect(trace.snapshot()).toMatchObject({mode:'opening',ffmpeg_started:false,forced_software:true});
   player.feed(frame(3),true);await tasks();
   expect(mock.createSystem).not.toHaveBeenCalled();expect(mock.feed).toHaveBeenCalledWith(frame(3));
   const {progress}=mock.open.mock.calls[0][1];
   progress('started');expect(trace.snapshot()).toMatchObject({ffmpeg_started:true,ffmpeg_input:false});
   progress('input');expect(trace.snapshot()).toMatchObject({ffmpeg_input:true,ffmpeg_frame:false});
   progress('frame');expect(trace.snapshot()).toMatchObject({ffmpeg_frame:true,frame_presented:false});
   present();expect(trace.snapshot()).toMatchObject({mode:'software',frame_presented:true});
  }finally{player.destroy();}
 });
 it('preserves current autoplay rejection and ignores an older request on the same view',async()=>{
  const source=video(),pending=pendingPlay(),error=vi.fn();
  const policy=new DOMException('policy','NotAllowedError');
  source.play=vi.fn().mockReturnValueOnce(pending.promise).mockRejectedValueOnce(policy);
  const player=nativeVideoPlayer(source,error);
  try{
   const old=player.play();await expect(player.play()).rejects.toBe(policy);
   pending.reject(new DOMException('stale','NotSupportedError'));await old;
   expect(mock.open).not.toHaveBeenCalled();expect(error).not.toHaveBeenCalled();
  }finally{player.destroy();}
 });
 it('reports a failed worker admission as opening without inventing FFmpeg input',async()=>{
  const trace=new PlaybackTrace(),failure=vi.fn(),error=vi.fn();
  mock.open.mockRejectedValueOnce(new Error('fixture'));
  const player=nativeVideoPlayer(video(),error,true,undefined,false,{software:true},failure,trace);
  try{
   await tasks();expect(failure).toHaveBeenCalledExactlyOnceWith('opening','start');
   expect(trace.snapshot()).toMatchObject({mode:'failed',ffmpeg_started:false,ffmpeg_input:false,ffmpeg_frame:false,frame_presented:false});
  }finally{player.destroy();}
 });
 it.each([true,false])('recovers after synchronous demux failure, late loader %s',async late=>{
  let loader!:{onDataArrival:()=>void;open():void};
  mock.createSystem.mockImplementation((_src,config)=>{loader=new config.customLoader();return mock.system;});
  const source=video(),error=vi.fn();
  source.load=()=>{throw new Error('detached');};
  const player=nativeVideoPlayer(source,error);
  try{
   loader.onDataArrival=()=>{throw new Error('bad demux');};
   if(!late)loader.open();
   player.feed(frame(1),true);
   if(late)loader.open();
   player.feed(frame(2),false);
   await tasks();present();
   expect(mock.open).toHaveBeenCalledTimes(1);
   expect(mock.feed.mock.calls.map(([data])=>data)).toEqual([frame(1),frame(2)]);
   expect(error).not.toHaveBeenCalled();
  }finally{player.destroy();}
 });
 it('feeds each lens its own startup packets when the system loader opens late',()=>{
  type FixtureLoader={
   onDataArrival:(value:ArrayBuffer)=>void;
   open():void;
  };
  const loaders:FixtureLoader[]=[];
  const mainFeed=vi.fn(),fixedFeed=vi.fn();
  mock.createSystem.mockImplementation((_source,config)=>{
   loaders.push(new config.customLoader());
   return mock.system;
  });
  const main=nativeVideoPlayer(video(),vi.fn()),fixed=nativeVideoPlayer(video(),vi.fn());
  try{
   main.feed(frame(1),true);main.feed(frame(2),false);
   fixed.feed(frame(3),true);fixed.feed(frame(4),false);
   loaders[1].onDataArrival=fixedFeed;loaders[1].open();
   fixed.feed(frame(5),false);
   expect(mainFeed).not.toHaveBeenCalled();
   loaders[0].onDataArrival=mainFeed;loaders[0].open();
   main.feed(frame(6),false);
   expect(mainFeed.mock.calls.map(([bytes])=>bytes)).toEqual([frame(1),frame(2),frame(6)]);
   expect(fixedFeed.mock.calls.map(([bytes])=>bytes)).toEqual([frame(3),frame(4),frame(5)]);
   expect(mock.open).not.toHaveBeenCalled();
  }finally{main.destroy();fixed.destroy();}
 });
 it('does not let loadeddata mask a missing presented frame',async()=>{
  const source=video(),error=vi.fn(),player=nativeVideoPlayer(source,error);
  try{
   player.feed(frame(1),true);source.dispatchEvent(new Event('loadeddata'));
   await vi.advanceTimersByTimeAsync(SYSTEM_FIRST_FRAME_MS);await tasks();
   expect(mock.open).toHaveBeenCalledOnce();expect(mock.feed).toHaveBeenCalledWith(frame(1));
   expect(mock.open.mock.calls[0][0]).toBe(source);
   present();await vi.advanceTimersByTimeAsync(SOFTWARE_FIRST_FRAME_MS);
   expect(error).not.toHaveBeenCalled();expect(mock.open).toHaveBeenCalledOnce();
  }finally{player.destroy();}
 });
 it('cancels the fallback only when the system actually presents a frame',async()=>{
  const player=nativeVideoPlayer(video(),vi.fn());
  try{
   player.feed(frame(1),true);present();await vi.advanceTimersByTimeAsync(SYSTEM_FIRST_FRAME_MS);
   expect(mock.open).not.toHaveBeenCalled();
  }finally{player.destroy();}
 });
 it('stops the startup clock while hidden, then restarts it on foreground',async()=>{
  const player=nativeVideoPlayer(video(),vi.fn());
  try{
   player.setPresentationHidden(true);player.feed(frame(1),true);
   await vi.advanceTimersByTimeAsync(SYSTEM_FIRST_FRAME_MS*2);
   expect(mock.open).not.toHaveBeenCalled();
   player.setPresentationHidden(false);
   await vi.advanceTimersByTimeAsync(SYSTEM_FIRST_FRAME_MS);await tasks();
   expect(mock.open).toHaveBeenCalledOnce();
  }finally{player.destroy();}
 });
 it('starts the software deadline after capacity wait and ignores the dropped GOP tail',async()=>{
  let admit!:()=>void;
  mock.open.mockImplementation((_source,{capacity})=>{
   capacity(true);return new Promise(resolve=>{admit=()=>resolve(decoder);});
  });
  const error=vi.fn(),player=nativeVideoPlayer(video(),error);
  try{
   player.feed(frame(1),true);player.feed(new ArrayBuffer(4*1024*1024),false);
   player.feed(frame(2),false);
   await vi.advanceTimersByTimeAsync(SYSTEM_FIRST_FRAME_MS);await tasks();
   expect(player.waitingForDecoder).toBe(true);
   await vi.advanceTimersByTimeAsync(60_000);
   expect(error).not.toHaveBeenCalled();
   admit();await tasks();
   expect(player.waitingForDecoder).toBe(false);
   expect(mock.feed).toHaveBeenCalledExactlyOnceWith(frame(1));
   player.feed(frame(3),false);player.feed(frame(4),true);
   expect(mock.feed.mock.calls).toEqual([[frame(1)],[frame(4),true]]);
   await vi.advanceTimersByTimeAsync(SOFTWARE_FIRST_FRAME_MS);
   expect(error).toHaveBeenCalledExactlyOnceWith('timeout');expect(mock.open).toHaveBeenCalledOnce();
  }finally{player.destroy();}
 });
 it('reopens the live software decoder once from the next explicit keyframe after startup failure',async()=>{
  const error=vi.fn(),report=vi.fn(),retryFeed=vi.fn().mockResolvedValue(undefined);
  const recovery=new CameraLensRecovery();
  recovery.preference.software=true;
  mock.open.mockResolvedValueOnce(decoder).mockResolvedValueOnce({...decoder,feed:retryFeed});
  const player=nativeVideoPlayer(video(),error,true,undefined,false,recovery.preference,report);
  try{
   player.feed(frame(1),true);await tasks();
   const first=mock.open.mock.calls[0][1];
   first.error('first decoder stopped','decodeFailed');
   player.feed(frame(2),false);player.feed(frame(3),undefined);await tasks();
   expect(mock.open).toHaveBeenCalledTimes(1);
   expect(mock.feed).toHaveBeenCalledExactlyOnceWith(frame(1));
   expect(error).not.toHaveBeenCalled();
   expect(report).not.toHaveBeenCalled();
   player.feed(frame(4),true);player.feed(frame(5),false);await tasks();
   expect(mock.open).toHaveBeenCalledTimes(2);
   expect(retryFeed.mock.calls).toEqual([[frame(4)],[frame(5)]]);
   mock.open.mock.calls[1][1].error('second decoder stopped','decodeFailed');
   player.feed(frame(6),true);await tasks();
   expect(error).toHaveBeenCalledExactlyOnceWith('decode');
   expect(report).toHaveBeenCalledExactlyOnceWith('software','decodeFailed');
   expect(mock.open).toHaveBeenCalledTimes(2);
  }finally{player.destroy();}
 });
 it('expires a wait for the next keyframe and discards late frames after close',async()=>{
  const error=vi.fn(),report=vi.fn(),preference={software:true};
  const player=nativeVideoPlayer(video(),error,true,undefined,false,preference,report);
  try{
   player.feed(frame(1),true);await tasks();
   mock.open.mock.calls[0][1].error('decoder stopped','decodeFailed');
   await vi.advanceTimersByTimeAsync(SOFTWARE_FIRST_FRAME_MS);
   expect(error).toHaveBeenCalledExactlyOnceWith('decode');
   expect(report).toHaveBeenCalledExactlyOnceWith('keyframe','keyframeTimeout');
   player.destroy();player.feed(frame(2),true);await tasks();
   expect(mock.open).toHaveBeenCalledOnce();
  }finally{player.destroy();}
 });
 it('reuses the software route when the same lens receives a new media revision',async()=>{
  const preference={software:false};
  const first=nativeVideoPlayer(video(),vi.fn(),true,undefined,false,preference);
  first.feed(frame(1),true);
  await vi.advanceTimersByTimeAsync(SYSTEM_FIRST_FRAME_MS);await tasks();first.destroy();
  const second=nativeVideoPlayer(video(),vi.fn(),true,undefined,false,preference);
  try{second.feed(frame(2),true);await tasks();expect(mock.open).toHaveBeenCalledTimes(2);}
  finally{second.destroy();}
 });
 it('presents one lens in the system player while the other takes the software route',async()=>{
  const primary=video(),secondary=video();
  const mainRecovery=new CameraLensRecovery(),fixedRecovery=new CameraLensRecovery();
  const main=nativeVideoPlayer(primary,vi.fn(),true,undefined,false,mainRecovery.preference);
  main.feed(frame(1),true);present();
  const fixed=nativeVideoPlayer(secondary,vi.fn(),true,undefined,false,fixedRecovery.preference);
  try{
   fixed.feed(frame(2),true);
   await vi.advanceTimersByTimeAsync(SYSTEM_FIRST_FRAME_MS);await tasks();
   expect(mock.open).toHaveBeenCalledOnce();
   expect(mock.open.mock.calls[0][0]).toBe(secondary);
   expect([mainRecovery.preference.software,fixedRecovery.preference.software]).toEqual([false,true]);
  }finally{main.destroy();fixed.destroy();}
 });
 it('opens two independent software decoders when neither system lens presents',async()=>{
  const primary=video(),secondary=video();
  const mainFeed=vi.fn(),fixedFeed=vi.fn();
  mock.open.mockImplementation(source=>Promise.resolve({...decoder,feed:source===primary?mainFeed:fixedFeed}));
  const main=nativeVideoPlayer(primary,vi.fn()),fixed=nativeVideoPlayer(secondary,vi.fn());
  try{
   main.feed(frame(1),true);fixed.feed(frame(2),true);
   await vi.advanceTimersByTimeAsync(SYSTEM_FIRST_FRAME_MS);await tasks();
   expect(mock.open.mock.calls.map(([source])=>source)).toEqual([primary,secondary]);
   expect(mainFeed).toHaveBeenCalledExactlyOnceWith(frame(1));
   expect(fixedFeed).toHaveBeenCalledExactlyOnceWith(frame(2));
  }finally{main.destroy();fixed.destroy();}
 });
 it('resumes a browser-paused system video after a move and respects a later manual pause',async()=>{
  const play=vi.fn().mockResolvedValue(undefined);
  const source=Object.assign(video(),{isConnected:true,paused:true,play});
  let afterMove:FrameRequestCallback|undefined;
  vi.stubGlobal('requestAnimationFrame',(callback:FrameRequestCallback)=>{afterMove=callback;return 1;});
  const player=nativeVideoPlayer(source,vi.fn());
  try{
   player.resumeAfterMove();afterMove?.(0);await tasks();
   expect(play).toHaveBeenCalledOnce();
   player.resumeAfterMove();player.pause();afterMove?.(0);await tasks();
   expect(play).toHaveBeenCalledOnce();
  }finally{player.destroy();vi.unstubAllGlobals();}
 });
});

describe('live lens recovery budget',()=>{
 it('waits for a keyframe and uses only one repair until the cycle is renewed',()=>{
  const lens=new CameraLensRecovery();
  lens.interrupted(true);
  expect(lens.accept(false)).toBe(false);
  expect(lens.accept(undefined)).toBe(false);
  expect(lens.accept(true)).toBe(true);
  expect(lens.accept(false)).toBe(true);
  lens.interrupted(true);
  expect(lens.accept(true)).toBe(false);
  lens.interrupted(true);
  expect(lens.accept(true)).toBe(false);
  lens.newCycle();lens.interrupted(true);
  expect(lens.accept(true)).toBe(true);
 });
 it('keeps permanent errors and decoder preference scoped to their lens',()=>{
  const primary=new CameraLensRecovery(),secondary=new CameraLensRecovery();
  secondary.preference.software=true;secondary.interrupted(false);secondary.interrupted(true);
  expect(secondary.accept(true)).toBe(false);
  expect(primary.accept(true)).toBe(true);
  secondary.newCycle();
  expect([primary.preference.software,secondary.preference.software]).toEqual([false,true]);
  secondary.newCycle(true);
  expect(secondary.preference.software).toBe(false);
 });
});

describe('bounded live GOP',()=>{
 it('keeps only the contiguous prefix for the newest keyframe',()=>{
  const gop=new LiveGop(3);
  gop.push(frame(1),true);gop.push(frame(2),false);gop.push(new ArrayBuffer(4),false);
  gop.push(frame(3),false);
  expect(gop.take()).toEqual({packets:[frame(1),frame(2)],needsKeyframe:true});
  gop.push(new ArrayBuffer(4),true);gop.push(frame(4),false);
  expect(gop.take()).toEqual({packets:[],needsKeyframe:true});
  gop.push(frame(5),true);gop.push(frame(6),false);
  expect(gop.take()).toEqual({packets:[frame(5),frame(6)],needsKeyframe:false});
 });
});
