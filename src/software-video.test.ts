import {afterEach,expect,it,vi} from 'vitest';
import {CompatVideo} from './software-video';
import {invoke} from '@tauri-apps/api/core';

vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(async()=>{})}));
afterEach(()=>{vi.unstubAllGlobals();vi.clearAllMocks();});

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
  id:'fixture-mp4',count:0,rate:1,base:0,started:0,pausedValue:false,options:{format:'mp4',duration:10},reported:new Set(),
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
});
