import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {PeripheralControls,type PluginModel} from './plugins';

const model:PluginModel={id:'mock',name:'Mock',interfaces:[],reports:[],controls:[
 {id:'dpi',label:'DPI',kind:'range',ranges:[{min:100,max:6400,step:100}]},
 {id:'rate',label:'回报率',kind:'enum',options:[{value:500,label:'500 Hz'},{value:1000,label:'1000 Hz'}]},
]};
const tick=()=>vi.advanceTimersByTimeAsync(0);
const connectionModel:PluginModel={...model,view:{connection:"connection",online:"在线",summary:[],sections:[],rules:{}},controls:[
 {id:'connection',label:'连接状态',kind:'reading'},model.controls[0],
]};
describe('peripheral display and ordered submission',()=>{
 beforeEach(()=>{vi.useFakeTimers();});
 afterEach(()=>{vi.useRealTimers();});
 it('keeps detail loading until a repeated connection read succeeds',async()=>{
  let attempts=0;
  const view=new PeripheralControls(connectionModel,'mock',async<T>(action:{type:string;[key:string]:unknown})=>{
   expect(action.type).toBe('read');
   if(action.controlId==='connection'&&++attempts<3)throw {kind:'timeout'};
   return {value:action.controlId==='connection'?'在线':800,options:null} as T;
  },()=>{});
  const opened=view.loadDetail(true);
  await tick();
  expect(view.detailState).toBe('loading');
  await vi.advanceTimersByTimeAsync(500);
  expect(attempts).toBe(2);
  expect(view.detailState).toBe('loading');
  await vi.advanceTimersByTimeAsync(1000);
  await opened;
  expect(attempts).toBe(3);
  expect(view.detailState).toBe('ready');
  expect(view.display('dpi')).toBe(800);
  view.dispose();
 });
 it('stops retrying after three failures and cancels a retry when the detail closes',async()=>{
  let attempts=0;
  const view=new PeripheralControls(connectionModel,'mock',async()=>{
   attempts++;
   throw {kind:'timeout'};
  },()=>{});
  const opened=view.loadDetail(true);
  await vi.advanceTimersByTimeAsync(1500);
  await opened;
  expect(view.detailState).toBe('unavailable');
  expect(attempts).toBe(3);
  const reopened=view.loadDetail(true);
  await tick();
  view.stopDetailReads();
  await vi.advanceTimersByTimeAsync(1500);
  await reopened;
  expect(view.detailState).toBe('unread');
  expect(attempts).toBe(4);
  view.dispose();
 });
 it('projects immediately and skips a superseded queued property without removing another write',async()=>{
  let release!:()=>void;
  const writes:string[]=[];
  const call=async<T>(a:{type:string;[key:string]:unknown}):Promise<T>=>{
   if(a.type==='read')return {value:a.controlId==='dpi'?800:500,options:null} as T;
   writes.push(a.controlId+':'+a.value);
   if(writes.length===1)await new Promise<void>(resolve=>{release=resolve;});
   return null as T;
  };
  const view=new PeripheralControls(model,'mock',call,()=>{});
  await view.load();
  view.write(model.controls[1],1000);
  await tick();
  view.write(model.controls[0],1600);
  view.write(model.controls[0],2400);
  expect(view.display('dpi')).toBe(2400);
  expect(view.display('rate')).toBe(1000);
  expect(writes).toEqual(['rate:1000']);
  release();await tick();
  expect(writes).toEqual(['rate:1000','dpi:2400']);
  view.dispose();
 });
 it('ignores mismatching live reads, then rolls back on the first read error',async()=>{
  let writes=0,reads=0;
  const call=async<T>(a:{type:string;[key:string]:unknown}):Promise<T>=>{
   if(a.type==='write'){writes++;return null as T;}
   if(a.controlId==='dpi'&&++reads===3)throw {kind:'offline'};
   return {value:a.controlId==='dpi'?800:500,options:null} as T;
  };
  const view=new PeripheralControls(model,'mock',call,()=>{});
  await view.load();view.write(model.controls[0],1600);
  expect(view.display('dpi')).toBe(1600);
  await vi.advanceTimersByTimeAsync(1000);
  expect(view.display('dpi')).toBe(1600);
  expect(view.observed.get('dpi')?.value).toBe(800);
  await vi.advanceTimersByTimeAsync(2500);
  expect(view.display('dpi')).toBe(800);
  expect(writes).toBe(1);
  view.dispose();
 });

 it('never confirms a matching rate from a different active profile',async()=>{
  let scope='profile-0',rate=500,writes=0;
  const surface=new PeripheralControls(model,'mock',async<T>(request:{type:string;[key:string]:unknown})=>{
   if(request.type==='write'){writes++;return {scope} as T;}
   if(request.controlId==='rate')return {value:rate,options:[500,1000],scope} as T;
   return {value:800,options:null} as T;
  },()=>{});
  await surface.load();
  surface.write(model.controls[1],1000);
  await tick();
  expect(surface.display('rate')).toBe(1000);
  scope='profile-1';rate=1000;
  await vi.advanceTimersByTimeAsync(1000);
  expect(surface.display('rate')).toBe(500);
  expect(surface.observed.get('rate')?.scope).toBe('profile-0');
  expect(writes).toBe(1);
  await surface.load();
  expect(surface.display('rate')).toBe(1000);
  surface.dispose();
 });
 it('accepts only polling rates offered by the actual endpoint',async()=>{
  const cap={...model.controls[1],options:[...model.controls[1].options!,{value:8000,label:'8000 Hz'}]};
  let rate=500;
  const writes:number[]=[];
  const handset={...model,controls:[cap]};
  const makeDevice=(id:string,options:number[])=>new PeripheralControls(handset,id,async<T>(action:{type:string;[key:string]:unknown})=>{
   if(action.type==='write'){rate=Number(action.value);writes.push(rate);return null as T;}
   return {value:rate,options} as T;
  },()=>{});
  const standard=makeDevice('1k',[500,1000]);
  const high=makeDevice('8k',[500,1000,8000]);
  await Promise.all([standard.load(),high.load()]);
  standard.write(cap,8000);
  expect(standard.display('rate')).toBe(500);
  high.write(cap,8000);
  expect(high.display('rate')).toBe(8000);
  await tick();
  expect(writes).toEqual([8000]);
  standard.dispose();high.dispose();
 });
 it('does not publish a DPI list when its slots come from a different active profile',async()=>{
  const mouse:PluginModel={...model,view:{summary:[],sections:[],rules:{},stages:{value:'dpi',active:'dpi-stage',count:'dpi-stage-count',remove:'dpi-stage-remove',slots:['dpi-stage-1','dpi-stage-2']}},controls:[
   {id:'dpi-stage-count',label:'DPI 挡位数量',kind:'range',ranges:[{min:1,max:6,step:1}]},
   {id:'dpi-stage',label:'DPI 挡位',kind:'enum'},
   {id:'dpi-stage-1',label:'第 1 挡 DPI',kind:'range'},
   {id:'dpi-stage-2',label:'第 2 挡 DPI',kind:'range'},
   {id:'dpi-stage-remove',label:'删除当前挡位',kind:'range'},
  ]};
  let written=false;
  const view=new PeripheralControls(mouse,'mock',async<T>(action:{type:string;[key:string]:unknown})=>{
   if(action.type==='write'){
    written=true;
    return {scope:'profile-0'} as T;
   }
   if(action.controlId==='dpi-stage-count')return {value:written?2:1,options:null,scope:'profile-0'} as T;
   if(action.controlId==='dpi-stage')return {value:1,options:written?[1,2]:[1],scope:'profile-0'} as T;
   return {value:written?1600:800,options:null,scope:written?'profile-1':'profile-0'} as T;
  },()=>{});
  await view.load();
  view.write(mouse.controls[0],2);
  expect(view.display('dpi-stage-count')).toBe(2);
  await vi.advanceTimersByTimeAsync(1000);
  expect(view.display('dpi-stage-count')).toBe(1);
  expect(view.display('dpi-stage-1')).toBe(800);
  expect(view.observed.get('dpi-stage-1')?.scope).toBe('profile-0');
  view.dispose();
 });
 it('drops an unsent write that expires behind another property',async()=>{
  let release!:()=>void;
  const writes:unknown[]=[];
  const view=new PeripheralControls(model,'fixture',async<T>(request:{type:string;[key:string]:unknown})=>{
   if(request.type==='read')return {value:request.controlId==='dpi'?800:500,options:null} as T;
   writes.push(request.controlId);
   await new Promise<void>(resolve=>{release=resolve;});
   return null as T;
  },()=>{});
  await view.load();
  view.write(model.controls[0],1600);
  await tick();
  view.write(model.controls[1],1000);
  await vi.advanceTimersByTimeAsync(30001);
  release();
  await tick();
  expect(writes).toEqual(['dpi']);
  expect(view.display('rate')).toBe(500);
  view.dispose();
 });
 it('reads only summary properties until detail opens and refreshes per-effect values after confirmation',async()=>{
  const keyboard:PluginModel={view:{summary:['polling-rate'],readiness:'polling-rate',sections:[],rules:{'lighting-speed':{source:'lighting-mode',allowed:[2,3],scoped:true},'backlight-brightness':{source:'lighting-mode',allowed:[1,2,3],scoped:true}}},id:'g87-24g',name:'G87',interfaces:[],reports:[],controls:[
   {id:'polling-rate',label:'回报率',kind:'enum'},
   {id:'lighting-mode',label:'灯效',kind:'enum'},
   {id:'backlight-brightness',label:'亮度',kind:'range'},
   {id:'lighting-speed',label:'速度',kind:'range'},
  ]};
  const calls:string[]=[];
  const writes:string[]=[];
  let effect=2;
  let speed=2;
  let acknowledge!:()=>void;
  const call=async<T>(action:{type:string;[key:string]:unknown}):Promise<T>=>{
   calls.push(String(action.controlId));
   if(action.type==='write'){
    writes.push(action.controlId+':'+action.value);
    if(action.controlId==='lighting-mode'){
     await new Promise<void>(resolve=>{acknowledge=resolve;});
     effect=Number(action.value);
    }else speed=Number(action.value);
    return null as T;
   }
   const value=action.controlId==='polling-rate'?1000:action.controlId==='lighting-mode'?effect:
    action.controlId==='backlight-brightness'?effect===2?75:25:speed;
   return {value,options:null} as T;
  };
  const view=new PeripheralControls(keyboard,'fixture',call,()=>{},true);
  await view.load('summary');
  expect(calls).toEqual(['polling-rate']);
  await view.load();
  expect(view.display('backlight-brightness')).toBe(75);
  view.write(keyboard.controls[1],3);
  expect(view.display('lighting-mode')).toBe(3);
  expect(view.display('backlight-brightness')).toBeUndefined();
  view.write(keyboard.controls[3],4);
  expect(view.display('lighting-speed')).toBe(4);
  await tick();
  expect(writes).toEqual(['lighting-mode:3']);
  acknowledge();await tick();
  expect(writes).toEqual(['lighting-mode:3','lighting-speed:4']);
  await vi.advanceTimersByTimeAsync(1000);
  expect(view.display('backlight-brightness')).toBe(25);
  expect(view.display('lighting-speed')).toBe(4);
  view.dispose();
 });
 it('rolls back a dependent lighting adjustment without sending it when the mode is refused',async()=>{
  const keyboard:PluginModel={view:{summary:['polling-rate'],readiness:'polling-rate',sections:[],rules:{'lighting-speed':{source:'lighting-mode',allowed:[2,3],scoped:true},'backlight-brightness':{source:'lighting-mode',allowed:[1,2,3],scoped:true}}},...model,id:'g87-24g',controls:[
   {id:'lighting-mode',label:'灯效',kind:'enum'},
   {id:'lighting-speed',label:'速度',kind:'range'},
  ]};
  const writes:unknown[]=[];
  let reject!:()=>void;
  const view=new PeripheralControls(keyboard,'fixture',async<T>(action:{type:string;[key:string]:unknown})=>{
   if(action.type==='read')return {value:1,options:null} as T;
   writes.push(action.controlId);
   await new Promise<never>((_,refuse)=>{reject=()=>refuse({kind:'invalidValue'});});
   throw Error('Unexpected accepted write');
  },()=>{});
  await view.load();
  view.write(keyboard.controls[0],2);
  view.write(keyboard.controls[1],4);
  expect(view.display('lighting-speed')).toBe(4);
  await tick();reject();await tick();
  expect(writes).toEqual(['lighting-mode']);
  expect(view.display('lighting-mode')).toBe(1);
  expect(view.display('lighting-speed')).toBeUndefined();
  view.dispose();
 });
 it('stops detail queries when the receiver does not answer and reloads once it becomes reachable',async()=>{
  const keyboard:PluginModel={view:{connection:'connection',online:'在线',summary:['connection','polling-rate'],readiness:'polling-rate',sections:[],rules:{'lighting-speed':{source:'lighting-mode',allowed:[2,3],scoped:true},'backlight-brightness':{source:'lighting-mode',allowed:[1,2,3],scoped:true}}},id:'g87-24g',name:'G87',interfaces:[],reports:[],controls:[
   {id:'connection',label:'连接状态',kind:'reading'},
   {id:'polling-rate',label:'回报率',kind:'enum'},
   {id:'lighting-mode',label:'灯效',kind:'enum'},
   {id:'backlight-brightness',label:'亮度',kind:'range'},
  ]};
  let reachable=false;
  const reads:unknown[]=[];
  const view=new PeripheralControls(keyboard,'fixture',async<T>(request:{type:string;[key:string]:unknown})=>{
   reads.push(request.controlId);
   if(!reachable)throw {kind:'timeout'};
   const value=request.controlId==='connection'?'在线':request.controlId==='polling-rate'?1000:request.controlId==='lighting-mode'?2:75;
   return {value,options:null} as T;
  },()=>{},true);
  await view.load();
  expect(reads).toEqual(['connection']);
  expect(view.needsConnectionCheck).toBe(true);
  reachable=true;
  await view.load();
  expect(reads).toEqual(['connection','connection','polling-rate','lighting-mode','backlight-brightness']);
  expect(view.display('backlight-brightness')).toBe(75);
  expect(view.needsConnectionCheck).toBe(false);
  reachable=false;
  await view.load();
  expect(view.display('backlight-brightness')).toBeUndefined();
  view.dispose();
 });
});
