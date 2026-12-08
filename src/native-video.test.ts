import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {LiveGop,loadVideoEngine,nativeVideoPlayer,SOFTWARE_FIRST_FRAME_MS,SYSTEM_FIRST_FRAME_MS} from './native-video';

const mock=vi.hoisted(()=>({
 frames:new Map<number,VideoFrameRequestCallback>(),
 open:vi.fn(),feed:vi.fn(),presenters:0,
 system:{on:vi.fn(),attachMediaElement:vi.fn(),load:vi.fn(),pause:vi.fn(),
  unload:vi.fn(),detachMediaElement:vi.fn(),destroy:vi.fn()},
}));
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>true}));
vi.mock('mpegts.js',()=>({default:{
 isSupported:()=>true,LoggingControl:{applyConfig:()=>{}},
 createPlayer:()=>mock.system,Events:{ERROR:'error'},
}}));
vi.mock('./media-surface',()=>({
 mediaView:(video:HTMLVideoElement)=>video,
 detachSurface:()=>{},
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

beforeEach(async()=>{
 vi.useFakeTimers();mock.frames.clear();mock.open.mockReset().mockResolvedValue(decoder);
 mock.feed.mockReset().mockResolvedValue(undefined);
 await loadVideoEngine();
});
afterEach(()=>vi.useRealTimers());

describe('live video first-frame fallback',()=>{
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
 it('reuses the software route when the same lens receives a new media revision',async()=>{
  const preference={software:false};
  const first=nativeVideoPlayer(video(),vi.fn(),true,undefined,false,preference);
  first.feed(frame(1),true);
  await vi.advanceTimersByTimeAsync(SYSTEM_FIRST_FRAME_MS);await tasks();first.destroy();
  const second=nativeVideoPlayer(video(),vi.fn(),true,undefined,false,preference);
  try{second.feed(frame(2),true);await tasks();expect(mock.open).toHaveBeenCalledTimes(2);}
  finally{second.destroy();}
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
