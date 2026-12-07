import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {PeripheralControls,type PluginModel} from '../plugins';
import {DetailBridge} from './custom-plugin-detail';

const model:PluginModel={id:'test',name:'Example device',interfaces:[],reports:[],controls:[
 {id:'power',label:'电源',kind:'switch'},
 {id:'cap',label:'上限',kind:'reading'},
 {id:'speed',label:'速度',kind:'range',ranges:[{min:0,max:100,step:10}],maximumControl:'cap'},
 {id:'temperature',label:'温度',kind:'reading',metric:'cpuTemperature',unit:'°C'},
 {id:'private',label:'未授权',kind:'reading'},
 {id:'apply',label:'应用',kind:'action'},
],view:{summary:[],sections:[],rules:{speed:{source:'power',allowed:[true]}}},
 tick:{label:'温控',intervalMs:1000,reads:['temperature'],writes:['speed']}};

function fixture(){
 const live:Record<string,unknown>={power:false,cap:70,speed:30,temperature:58,private:'private-value'};
 const refused=new Set<string>();
 const requests:Record<string,unknown>[]=[];
 const session=new PeripheralControls(model,'offline',async<T>(request:{type:string;controlId?:string;value?:unknown;active?:boolean})=>{
  const id=request.controlId??'';
  if(request.type==='read'){
   if(refused.has(id))throw {kind:'offline'};
   return {value:live[id],options:null} as T;
  }
  requests.push(request);
  if(request.type==='setAutomation')return request.active as T;
  return null as T;
 },()=>{});
 const close=vi.fn(()=>session.dispose());
 const bridge=new DetailBridge(session,{bridgeVersion:1,entry:'detail/index.html',files:[],
  read:['power','cap','speed','temperature'],write:['power','speed'],actions:['apply'],tasks:['default']},close);
 return {bridge,session,requests,refused,close};
}

describe('isolated detail bridge',()=>{
 beforeEach(()=>vi.useFakeTimers());
 afterEach(()=>vi.useRealTimers());
 it('projects dependent values immediately and silently restores confirmed values after the first failed read',async()=>{
  const {bridge,session,requests,refused}=fixture();
  await session.loadDetail(true);
  expect(Object.keys(bridge.snapshot('dark').controls)).not.toContain('private');
  expect(bridge.snapshot('dark')).toMatchObject({theme:'dark',controls:{temperature:{confirmed:58}}});
  expect(bridge.snapshot('light').controls.speed.blocked).toBe(true);
  bridge.accept({type:'write',id:'speed',value:60});
  bridge.accept({type:'write',id:'power',value:true});
  expect(bridge.snapshot('light').controls.power).toMatchObject({displayed:true,confirmed:false,pending:true});
  expect(bridge.snapshot('light').controls.speed.blocked).toBe(false);
  bridge.accept({type:'write',id:'speed',value:80});
  bridge.accept({type:'write',id:'speed',value:60,deviceId:'other'});
  bridge.accept({type:'write',id:'temperature',value:1});
  bridge.accept({type:'write',id:'speed',value:60});
  expect(bridge.snapshot('dark').controls.speed).toMatchObject({displayed:60,confirmed:30});
  await vi.advanceTimersByTimeAsync(0);
  expect(requests.map(r=>r.controlId)).toEqual(['power','speed']);
  refused.add('power');
  await vi.advanceTimersByTimeAsync(1100);
  expect(bridge.snapshot('dark').controls).toMatchObject({power:{displayed:false,pending:false},speed:{displayed:30,pending:false}});
  session.dispose();
 });
 it('deduplicates actions, syncs task state, and refuses work after disposal',async()=>{
  const {bridge,session,requests,close}=fixture();
  await session.loadDetail(true);
  bridge.accept({type:'task',id:'default',value:true});
  await vi.advanceTimersByTimeAsync(0);
  expect(bridge.snapshot('dark').tasks.default.active).toBe(true);
  bridge.accept({type:'action',id:'apply',sequence:1});
  await vi.advanceTimersByTimeAsync(0);
  bridge.accept({type:'action',id:'apply',sequence:1});
  bridge.accept({type:'close'});
  bridge.accept({type:'write',id:'power',value:true});
  await vi.advanceTimersByTimeAsync(0);
  expect(requests.filter(r=>r.controlId==='apply')).toHaveLength(1);
  expect(requests.some(r=>r.controlId==='power')).toBe(false);
  expect(close).toHaveBeenCalledOnce();
 });
});
