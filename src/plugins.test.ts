import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {declaredRanges} from './plugin-control-bindings';
import {PeripheralControls,type PluginControl,type PluginModel} from './plugins';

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
 it('refreshes visible telemetry without requiring an active task or dispatching a write',async()=>{
  const telemetryModel:PluginModel={...model,controls:[
   {id:'cpu-temperature',label:'CPU',kind:'reading',metric:'cpuTemperature'},
   {id:'cpu-name',label:'CPU',kind:'reading',hostInfo:'cpuName'},
  ]};
  const calls:{type:string;controlId?:string}[]=[];
  let reading:number|undefined=72;
  const session=new PeripheralControls(telemetryModel,'fixture',async<T>(request:{type:string;controlId?:string})=>{
   calls.push(request);
   if(request.controlId==='cpu-name')return {value:'Example CPU',options:null} as T;
   if(reading===undefined)throw Error('unavailable');
   return {value:reading,options:null} as T;
  },()=>{});
  await session.loadDetail(true);
  session.observeAutomation(true);
  await tick();
  expect(session.display('cpu-temperature')).toBe(72);
  expect(session.display('cpu-name')).toBe('Example CPU');
  reading=undefined;
  await vi.advanceTimersByTimeAsync(3000);
  expect(session.display('cpu-temperature')).toBeUndefined();
  session.observeAutomation(false);
  const stopped=calls.length;
  await vi.advanceTimersByTimeAsync(6000);
  expect(calls).toHaveLength(stopped);
  expect(calls.every(command=>command.type==='read')).toBe(true);
  expect(calls.filter(command=>command.controlId==='cpu-name')).toHaveLength(1);
  session.dispose();
 });
 it('refreshes both header battery readings while the detail is open',async()=>{
  const batteryModel:PluginModel={...model,controls:[
   {id:'level',label:'电量',kind:'reading',unit:'%'},
   {id:'charging',label:'充电状态',kind:'reading'},
  ],view:{summary:['level','charging'],rules:{},sections:[],
   productHeader:{metrics:[],status:[],icons:{},battery:{level:'level',charging:'charging'}}}};
  const calls:{type:string;controlId?:string}[]=[];
  let level=0,charging:boolean|undefined=false;
  const session=new PeripheralControls(batteryModel,'fixture',async<T>(request:{type:string;controlId?:string})=>{
   calls.push(request);
   const value=request.controlId==='level'?level:charging;
   if(value===undefined)throw Error('unavailable');
   return {value,options:null} as T;
  },()=>{});
  await session.loadDetail(true);
  session.observeAutomation(true);
  await tick();
  expect(session.display('level')).toBe(0);
  expect(session.display('charging')).toBe(false);
  level=1;charging=true;
  await vi.advanceTimersByTimeAsync(3000);
  expect(session.display('level')).toBe(1);
  expect(session.display('charging')).toBe(true);
  charging=undefined;
  await vi.advanceTimersByTimeAsync(3000);
  expect(session.display('level')).toBe(1);
  expect(session.display('charging')).toBeUndefined();
  session.observeAutomation(false);
  const stopped=calls.length;
  await vi.advanceTimersByTimeAsync(6000);
  expect(calls).toHaveLength(stopped);
  expect(calls.every(command=>command.type==='read')).toBe(true);
  session.dispose();
 });
 it('attempts missing battery information once per detail session despite active task refreshes',async()=>{
  const battery={id:'battery-info',label:'电池',kind:'reading',hostInfo:'batterySummary'} as const;
  const telemetryModel:PluginModel={...model,controls:[battery,model.controls[0],
   {id:'temperature',label:'温度',kind:'reading',metric:'cpuTemperature'}],
   tick:{label:'温控',intervalMs:10000,reads:['dpi'],writes:['dpi']},
   view:{summary:[battery.id,'temperature'],rules:{},sections:[]}};
  const calls:{type:string;controlId?:string}[]=[];
  const session=new PeripheralControls(telemetryModel,'desktop',async<T>(request:{type:string;controlId?:string})=>{
   calls.push(request);
   if(request.type==='automationStatus')return true as T;
   if(request.controlId===battery.id)throw {kind:'offline'};
   return {value:request.controlId==='temperature'?70:800,options:null} as T;
  },()=>{});
  await session.loadDetail(true);
  session.observeAutomation(true);
  await vi.advanceTimersByTimeAsync(12000);
  expect(session.display(battery.id)).toBeUndefined();
  expect(session.detailState).toBe('ready');
  expect(calls.filter(request=>request.controlId===battery.id)).toHaveLength(1);
  expect(calls.filter(request=>request.controlId==='temperature').length).toBeGreaterThan(1);
  session.stopDetailReads();
  await session.loadDetail(true);
  await vi.advanceTimersByTimeAsync(6000);
  expect(calls.filter(request=>request.controlId===battery.id)).toHaveLength(2);
  session.dispose();
 });
 it('submits a linked action once after a setting is accepted and never after refusal',async()=>{
  const property=model.controls[0];
  const linked:PluginModel={...model,controls:[property,{kind:'action',id:'apply',label:'应用',configuration:[property.id]}],
   view:{summary:[],rules:{},sections:[{items:[{kind:'range',controls:[property.id],applyAction:'apply'}]}]}};
  const writes:string[]=[];
  let setting=800,refuse=false;
  const session=new PeripheralControls(linked,'fixture',async<T>(request:{type:string;controlId?:string;value?:unknown})=>{
   if(request.type==='read')return {value:setting,options:null} as T;
   writes.push(request.controlId!);
   if(request.controlId===property.id){if(refuse)throw Error('refused');setting=Number(request.value);}
   return null as T;
  },()=>{});
  session.observed.set(property.id,{value:setting,options:null});
  session.write(property,1000);
  expect(session.display(property.id)).toBe(1000);
  await vi.advanceTimersByTimeAsync(1000);
  expect(writes).toEqual(['dpi','apply']);
  refuse=true;
  session.write(property,1200);
  await vi.advanceTimersByTimeAsync(1000);
  expect(session.display(property.id)).toBe(1000);
  expect(writes).toEqual(['dpi','apply','dpi']);
  session.dispose();
 });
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
 it('keeps hardware reads usable until explicit authorization and handles UAC cancellation',async()=>{
  const limit:PluginControl={id:'power-limit',label:'功耗上限',kind:'range',ranges:[{min:50,max:150,step:5}],unit:'W'};
  const gpu:PluginModel={...model,controls:[limit],authorizationControls:[limit.id]};
  const calls:string[]=[];
  let refuse=true, watts=100;
  const view=new PeripheralControls(gpu,'gpu',async<T>(action:{type:string;[key:string]:unknown})=>{
   calls.push(action.type);
   if(action.type==='read')return {value:watts,options:null} as T;
   if(action.type==='authorizeSystem'&&refuse)throw {kind:'hardwarePermission',message:'已取消 Windows 硬件控制授权。'};
   if(action.type==='write')watts=Number(action.value);
   return null as T;
  },()=>{});
  await view.load();
  expect(view.display(limit.id)).toBe(100);
  expect(calls).toEqual(['read']);
  view.write(limit,110);
  await tick();
  expect(calls).toEqual(['read']);
  await view.authorizeHardware();
  expect(view.needsHardwareAuthorization(limit.id)).toBe(true);
  expect(view.display(limit.id)).toBe(100);
  expect(view.hardwareError).toContain('已取消');
  refuse=false;
  await view.authorizeHardware();
  await tick();
  view.write(limit,110);
  await tick();
  expect(calls.filter(type=>type==='authorizeSystem')).toHaveLength(2);
  expect(calls.filter(type=>type==='write')).toHaveLength(1);
  expect(view.display(limit.id)).toBe(110);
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

describe('dynamic peripheral bounds',()=>{
 it('clips disjoint ranges to valid steps and preserves the original grids',()=>{
  const control:PluginControl={id:'power',label:'功耗',kind:'range',minimumControl:'floor',maximumControl:'ceiling',
   ranges:[{min:10,max:20,step:5},{min:32,max:48,step:8}]};
  expect(declaredRanges(control,id=>id==='floor'?13:47)).toEqual([{min:15,max:20,step:5},{min:32,max:40,step:8}]);
  expect(declaredRanges(control,id=>id==='floor'?25:30)).toEqual([]);
  expect(declaredRanges(control,id=>id==='floor'?25:undefined)).toEqual([]);
 });

 it('keeps independent tasks running when a manual write stops the default task',async()=>{
  const taskModel:PluginModel={...model,
   tick:{label:'自动调节',intervalMs:2000,reads:['dpi'],writes:['dpi']},
   ticks:{light:{label:'温度联动灯效',intervalMs:2000,reads:['dpi'],writes:['light-level'],replyOnly:true}}};
  const calls:unknown[]=[];
  const session=new PeripheralControls(taskModel,'fixture',async<T>(request:{type:string})=>{
   calls.push(request);
   if(request.type==='setAutomation')return true as T;
   if(request.type==='read')return {value:800,options:null} as T;
   return null as T;
  },()=>{});
  await Promise.all([session.setAutomation(true),session.setAutomation(true,'light')]);
  expect(calls).toContainEqual({type:'setAutomation',deviceId:'fixture',active:true,taskId:'light'});
  session.observed.set('dpi',{value:800,options:null});
  session.write(taskModel.controls[0],1000);
  expect(session.automationActive).toBe(false);
  expect(session.taskActive('light')).toBe(true);
  session.dispose();
 });

 it('ignores a status reply issued before a manual override',async()=>{
  let resolveStatus:(active:boolean)=>void=()=>{};
  const tickModel:PluginModel={...model,tick:{label:'自动',intervalMs:2000,reads:['dpi'],writes:['dpi']}};
  const session=new PeripheralControls(tickModel,'fixture',async<T>({type}: {type:string})=>{
   if(type==='automationStatus')return await new Promise<boolean>(resolve=>{resolveStatus=resolve;}) as T;
   if(type==='setAutomation')return true as T;
   if(type==='read')return {value:800,options:null} as T;
   return null as T;
  },()=>{});
  await session.setAutomation(true);
  session.observed.set('dpi',{value:800,options:null});
  session.observeAutomation(true);
  session.write(tickModel.controls[0],1000);
  resolveStatus(true);
  await Promise.resolve();
  expect(session.automationActive).toBe(false);
  session.dispose();
 });
});
