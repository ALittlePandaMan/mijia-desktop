import {afterEach,expect,it,vi} from 'vitest';
import {CompatVideo,decodeFramePacket} from './software-video';
import {invoke} from '@tauri-apps/api/core';

let nextChannelId=1;
vi.mock('@tauri-apps/api/core',()=>({
 invoke:vi.fn(async()=>{}),
 Channel:class MockChannel<T>{
  id=nextChannelId++;
  onmessage:(message:T)=>void;
  constructor(cb?:(message:T)=>void){this.onmessage=cb??(()=>{});}
 },
}));
vi.mock('@tauri-apps/api/event',()=>({
 listen:vi.fn(async()=>()=>{}),
}));
afterEach(()=>{vi.unstubAllGlobals();vi.clearAllMocks();nextChannelId=1;});

it('acks discarded preview buffers without reporting a first frame until the first successful draw',()=>{
 const releaseBuffer=vi.fn(),draw=vi.fn(),progress=vi.fn();
 const page={hidden:true};
 vi.stubGlobal('window',{chrome:{webview:{releaseBuffer}}});
 vi.stubGlobal('document',page);
 let paint:FrameRequestCallback=()=>{};
 vi.stubGlobal('requestAnimationFrame',(cb:FrameRequestCallback)=>{paint=cb;return 1;});
 const surface:CompatVideo=Object.assign(Object.create(CompatVideo.prototype),{
  id:'fixture',count:0,options:{format:'mpegts',progress},reported:new Set(),
  video:new EventTarget(),renderer:{draw}
 });
 function send(seq:number){
  surface.frame({kind:1,width:1,height:1,sourceWidth:1,sourceHeight:1,pts:seq,duration:1,bytes:4,rate:0},new ArrayBuffer(4),seq);
 }
 send(1);surface.progress('frame');send(2);
 page.hidden=false;send(3);page.hidden=true;paint(0);
 expect(draw).not.toHaveBeenCalled();
 expect(progress).not.toHaveBeenCalled();
 expect(releaseBuffer).toHaveBeenCalledTimes(3);
 page.hidden=false;send(4);paint(1);surface.progress('frame');send(5);paint(2);
 expect(draw).toHaveBeenCalledTimes(2);
 expect(progress.mock.calls).toEqual([['frame']]);
 expect(vi.mocked(invoke).mock.calls.map(([,args])=>args)).toEqual([1,2,3,4,5].map(sequence=>({id:'fixture',sequence})));
});

it('resyncs the software mp4 clock after a late frame instead of bursting subsequent frames',()=>{
 const releaseBuffer=vi.fn(),draw=vi.fn();
 vi.stubGlobal('window',{chrome:{webview:{releaseBuffer}}});
 vi.stubGlobal('document',{hidden:false});
 let now=1000;
 vi.spyOn(performance,'now').mockImplementation(()=>now);
 const paints:FrameRequestCallback[]=[];
 vi.stubGlobal('requestAnimationFrame',(cb:FrameRequestCallback)=>{paints.push(cb);return paints.length;});
 const surface:CompatVideo=Object.assign(Object.create(CompatVideo.prototype),{
  id:'fixture-mp4',count:0,rate:1,base:0,started:0,pausedValue:false,options:{format:'mp4',duration:10},reported:new Set(),audio:new Set(),
  video:new EventTarget(),renderer:{draw}
 });
 const send=(seq:number,pts:number)=>{
  surface.frame({kind:1,width:1,height:1,sourceWidth:1,sourceHeight:1,pts,duration:0.066,bytes:4,rate:0},new ArrayBuffer(4),seq);
  paints.shift()?.(now);
 };
 send(1,0);
 // Simulate a 1.0s decode stall before frame 2 arrives at pts=0.066.
 now=2000;
 send(2,0.066);
 expect(surface.currentTime).toBeCloseTo(0.066,3);
 // Frame 3 at pts=0.132 arrives 10ms later -> paced cleanly instead of bursting immediately.
 now=2010;
 surface.frame({kind:1,width:1,height:1,sourceWidth:1,sourceHeight:1,pts:0.132,duration:0.066,bytes:4,rate:0},new ArrayBuffer(4),3);
 paints.shift()?.(now);
 expect(draw).toHaveBeenCalledTimes(2);
 surface.pause();
});

it('decodes aligned MJCB binary channel packets and rejects malformed frames',()=>{
 const payload=new Uint8Array([10,20,30,255,40,50,60,255]);
 const packet=new ArrayBuffer(64+payload.byteLength);
 const bytes=new Uint8Array(packet);
 bytes.set([0x4d,0x4a,0x43,0x42],0);
 const view=new DataView(packet);
 view.setUint32(4,1,true);
 view.setUint32(8,2,true);
 view.setUint32(12,1,true);
 view.setFloat64(16,12.5,true);
 view.setFloat64(24,0.066,true);
 view.setBigUint64(32,42n,true);
 view.setBigUint64(40,3n,true);
 view.setUint32(48,payload.byteLength,true);
 view.setUint32(52,0,true);
 view.setUint32(56,1920,true);
 view.setUint32(60,1080,true);
 bytes.set(payload,64);
 const decoded=decodeFramePacket(packet);
 expect(decoded).not.toBeNull();
 expect(decoded!.sequence).toBe(42);
 expect(decoded!.frame).toEqual({
  kind:1,width:2,height:1,sourceWidth:1920,sourceHeight:1080,
  pts:12.5,duration:0.066,bytes:8,rate:0,droppedFrames:3
 });
 expect([...new Uint8Array(decoded!.payload)]).toEqual([...payload]);
 expect(decodeFramePacket(packet.slice(0,63))).toBeNull();
 expect(decodeFramePacket(packet.slice(0,68))).toBeNull();
 const wrongMagic=packet.slice(0);
 new Uint8Array(wrongMagic)[0]=0x58;
 expect(decodeFramePacket(wrongMagic)).toBeNull();
});

it('creates a fresh channel on decodeCapacity retry and releases unused callbacks on non-Windows',async()=>{
 vi.resetModules();
 vi.doMock('./platform',()=>({windowsClient:false}));
 let availableListener:(()=>void)|undefined;
 const listenMock=vi.fn(async(event:string,cb:()=>void)=>{
  if(event==='camera-decoder-available')availableListener=cb;
  return ()=>{};
 });
 const channels:Array<{id:number}>=[];
 const invokeMock=vi.fn(async(cmd:string,args?:Record<string,unknown>)=>{
  if(cmd==='camera_decode_open'){
   const ch=args?.channel as {id:number}|undefined;
   expect(ch).toBeDefined();
   channels.push(ch!);
   if(channels.length===1){
    queueMicrotask(()=>availableListener?.());
    throw {kind:'decodeCapacity'};
   }
  }
 });
 vi.doMock('@tauri-apps/api/core',()=>({
  invoke:invokeMock,
  Channel:class MockChannel<T>{
   id=nextChannelId++;
   onmessage:(message:T)=>void;
   constructor(cb?:(message:T)=>void){this.onmessage=cb??(()=>{});}
  },
 }));
 vi.doMock('@tauri-apps/api/event',()=>({listen:listenMock}));
 const unregisterCallback=vi.fn();
 vi.stubGlobal('window',{__TAURI_INTERNALS__:{transformCallback:()=>1,unregisterCallback},addEventListener:vi.fn(),removeEventListener:vi.fn()});
 vi.stubGlobal('devicePixelRatio',1);
 vi.stubGlobal('matchMedia',()=>({addEventListener:vi.fn(),removeEventListener:vi.fn()}));
 vi.stubGlobal('ResizeObserver',class{observe(){}disconnect(){}});
 const fakeCanvas={style:{cssText:''},dataset:{},width:0,height:0,getContext:(kind:string)=>kind==='2d'?{putImageData:vi.fn()}:null,cloneNode(){return this;},replaceWith:vi.fn(),addEventListener:vi.fn(),removeEventListener:vi.fn(),setAttribute:vi.fn(),remove:vi.fn()};
 vi.stubGlobal('document',{
  hidden:false,
  fullscreenElement:null,
  createElement:()=>fakeCanvas,
  addEventListener:vi.fn(),
  removeEventListener:vi.fn(),
 });
 const {setMediaContext}=await import('./media-surface');
 const {CompatVideo:UnixCompatVideo}=await import('./software-video');
 const video=Object.assign(new EventTarget(),{
  clientWidth:640,clientHeight:360,playbackRate:1,autoplay:true,muted:true,
  style:{cssText:'',visibility:''},dataset:{},
  after:vi.fn(),getAttribute:()=>'camera',closest:()=>null,
 }) as unknown as HTMLVideoElement;
 setMediaContext(video,()=>({homeId:'h',generation:1,did:'d'}));
 const surface=await UnixCompatVideo.open(video,{format:'mpegts',error:vi.fn()});
 expect(channels.map(c=>c.id)).toEqual([1,2]);
 expect(unregisterCallback).toHaveBeenCalledTimes(1);
 expect(unregisterCallback).toHaveBeenCalledWith(1);
 surface.dispose();
 vi.doUnmock('./platform');
});

it('never falls back to Tauri Channel on Windows when WebView2 bridge is absent',async()=>{
 vi.resetModules();
 vi.doMock('./platform',()=>({windowsClient:true}));
 vi.stubGlobal('window',{__TAURI_INTERNALS__:{transformCallback:()=>1}});
 const {setMediaContext}=await import('./media-surface');
 const {CompatVideo:WinCompatVideo}=await import('./software-video');
 const video=new EventTarget() as unknown as HTMLVideoElement;
 setMediaContext(video,()=>({homeId:'h',generation:1,did:'d'}));
 await expect(WinCompatVideo.open(video,{format:'mpegts',error:vi.fn()})).rejects.toThrow('兼容播放器暂不可用');
 vi.doUnmock('./platform');
});
