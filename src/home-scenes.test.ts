import {describe,it,expect,vi,afterEach} from 'vitest';
import {HomeScenesState,environmentCandidate,sceneRooms,sceneShortcutGroups,historyHasRecentMeasurement,selectRoomEnvironmentReadings,environmentSeries,environmentLegend,latestEnvironment,type SceneTransport, type HomeSceneReport} from './home-scenes';
import type {Device,HomeCardEntry,DevicePanel,SensorHistory} from './types';
const device=(did:string,category:string,extra:Partial<Device>={}):Device=>({did,name:did,model:'test.model',online:true,roomId:'r',roomName:'客厅',specType:`urn:miot-spec-v2:device:${category}:0000:test:1`,...extra});
const card=(did:string,extra:Partial<HomeCardEntry>={}):HomeCardEntry=>({did,kind:'power',selected:false,enabled:true,reason:null,visible:true,highlight:false,binding:{siid:2,piid:1},action:'on',cardType:1,...extra});
const deferred=<T>()=>{let resolve!:(v:T)=>void;const promise=new Promise<T>(r=>resolve=r);return{promise,resolve};};
const report:HomeSceneReport={homeId:'h',generation:1,scenes:[{id:'one',name:'回家',roomIds:['r'],common:true,icon:null},{id:'two',name:'离家',roomIds:[],common:false,icon:null}]};
function state(overrides:Partial<SceneTransport>={}){const transport:SceneTransport={usage:vi.fn(),consumables:vi.fn(),list:vi.fn(async()=>report),run:vi.fn(async()=>{}),panel:vi.fn(),history:vi.fn(),write:vi.fn(),refresh:vi.fn(async()=>{}),...overrides};const s=new HomeScenesState(transport,vi.fn(),vi.fn());s.connect({homeId:'h',generation:1});return{s,transport};}
describe('home scene grouping and readings',()=>{
 it('groups choices in room order, retains global and unassigned tasks, and includes multi-room tasks in each room',()=>{
  const scene=(id:string,roomIds:string[])=>({id,roomIds,name:id,icon:null,common:false});
  const scenes=[scene('global',[]),scene('living',['a']),scene('both',['a','b']),scene('unknown',['removed'])],rooms=[{id:'b',name:'次卧'},{id:'a',name:'客厅'},{id:'empty',name:'厨房'}];
  expect(sceneShortcutGroups(scenes,rooms).map(g=>[g.name,g.scenes.map(s=>s.id)])).toEqual([['全屋',['global']],['次卧',['both']],['客厅',['living','both']],['未分配',['unknown']]]);
  expect(scenes[2].roomIds).toEqual(['a','b']);expect(sceneShortcutGroups([],rooms)).toEqual([]);
 });
 it('groups only lights and wired switches; excludes outlets, camera power, wireless channels',()=>{
  const devices=[device('a','light'),device('b','switch'),device('c','outlet'),device('d','camera'),device('e','switch'),device('f','curtain',{roomId:'other'})];
  const cards=devices.map(d=>card(d.did,d.did==='e'?{modeAllowed:false}:d.did==='f'?{kind:'curtain'}:{}));
  expect(sceneRooms(devices,[{id:'r',name:'客厅'}],cards,'light')[0].devices.map(d=>d.did)).toEqual(['a','b']);
  expect(sceneRooms(devices,[{id:'r',name:'客厅'}],cards,'curtain').map(r=>[r.id,r.devices[0].did])).toEqual([['?','f']]);
 });
 it('keeps first-card permissions, inventory order and unknown-room membership when indexed',()=>{
  const devices=[device('second','light',{roomId:'b'}),device('missing','light',{roomId:'removed'}),device('first','light',{roomId:'b'}),device('blocked','light',{roomId:'b'})];
  const cards=[card('blocked',{modeAllowed:false}),card('blocked'),card('first'),card('second')];
  expect(sceneRooms(devices,[{id:'empty',name:'空房间'},{id:'b',name:'卧室'}],cards,'light').map(g=>[g.name,g.devices.map(d=>d.did)])).toEqual([['卧室',['second','first']],['未分配',['missing']]]);
 });
 it('does not duplicate a task with repeated room IDs or misclassify a partly unknown assignment',()=>{
  const scenes=[{id:'a',name:'重复房间',roomIds:['r','r','missing'],icon:null,common:false}];
  expect(sceneShortcutGroups(scenes,[{id:'r',name:'客厅'}]).map(g=>[g.name,g.scenes.map(s=>s.id)])).toEqual([['客厅',['a']]]);
 });
 it('keeps zero readings across missing hours, rejects failed properties',()=>{
  const p={did:'t',model:'test.model',specType:device('t','temperature-humidity-sensor').specType,services:[{siid:2,name:'temperature-humidity-sensor',properties:[{siid:2,piid:1,unit:'celsius',format:'float',name:'temperature',access:['read'],value:0,code:0},{name:'humidity',access:['read'],value:55,code:-1}]}]} as unknown as DevicePanel;
  expect(latestEnvironment(p,'temperature')).toBe(0);expect(latestEnvironment(p,'humidity')).toBeNull();
  const reported={did:'t',model:'test.model',specType:device('t','temperature-humidity-sensor').specType,services:[{siid:2,name:'temperature-humidity-sensor',properties:[{siid:2,piid:1,unit:'celsius',format:'float',name:'temperature',access:['read'],value:null,code:-704010000,lastReported:{value:23.8,updatedAt:100,retrievedAt:120}},{siid:2,piid:2,unit:'percentage',format:'float',name:'relative-humidity',access:['read'],value:null,code:-704010000,lastReported:{value:36.5,updatedAt:100,retrievedAt:120}}]}]} as unknown as DevicePanel;
  expect(latestEnvironment(reported,'temperature')).toBe(23.8);expect(latestEnvironment(reported,'humidity')).toBe(36.5);
  const h={start:0,end:7400,channels:[{name:'temperature',unit:'℃',points:[{time:100,low:0,high:0},{time:7400,low:20,high:22}]}]} as SensorHistory;
  expect(environmentSeries(h,'temperature')).toEqual([[0,0],[3600000,0],[7200000,21]]);expect(environmentSeries(undefined,'temperature')).toEqual([]);
 });
});

describe('environment hourly display',()=>{
 it('shows the latest hourly observation without a timestamp on either legend',()=>{
  const now=new Date(2026,11,20,9,40).getTime(), nine=now/1000-40*60;
  const sensor=device('sensor','temperature-humidity-sensor');
  const history={did:sensor.did,model:sensor.model,start:nine-86400,end:now/1000,channels:[
    {name:'temperature',unit:'℃',points:[
      {time:nine+1200,low:29,high:29},{time:nine,low:18.2,high:18.2},
      {time:nine-30,low:16,high:16,gateway:true,bucketTime:nine},
      {time:nine,low:15,high:25},{time:nine-3600,low:12,high:12}]},
    {name:'humidity',unit:'%',points:[
      {time:nine-30,low:0,high:0,gateway:true,bucketTime:nine},
      {time:nine-900,low:60,high:60,gateway:true,bucketTime:nine},
      {time:nine+300,low:85,high:85,gateway:true,bucketTime:nine+3600}]}]} as SensorHistory;
  const reading={device:sensor,temperature:23,humidity:null,history};
  expect(environmentLegend(reading,'temperature',now)).toEqual({value:18.2,label:''});
  expect(environmentLegend(reading,'humidity',now)).toEqual({value:0,label:''});
  expect(reading.temperature).toBe(23);
 });
 it('keeps earlier observations free of timestamps and preserves fallback source labels',()=>{
  const now=new Date(2026,11,20,0,30).getTime(), midnight=now/1000-1800;
  const sensor=device('sensor','temperature-humidity-sensor');
  const history={did:sensor.did,model:sensor.model,start:midnight-86400,end:now/1000,channels:[
    {name:'temperature',unit:'℃',points:[{time:midnight-3600,low:19,high:19},{time:midnight,low:105,high:105}]},
    {name:'humidity',unit:'%',points:[{time:midnight,low:40,high:60}]}]} as SensorHistory;
  const reading={device:sensor,temperature:null,humidity:null,history};
  expect(environmentLegend(reading,'temperature',now)).toEqual({value:19,label:''});
  expect(environmentLegend(reading,'humidity',now)).toBeUndefined();
  expect(environmentLegend({...reading,humidity:0},'humidity',now)).toEqual({value:0,label:''});
  expect(environmentLegend({...reading,humidity:0,sources:{humidity:'reported'}},'humidity',now)).toEqual({value:0,label:''});
  expect(environmentLegend({...reading,humidity:0,sources:{humidity:'recent'}},'humidity',now)).toEqual({value:0,label:'上次读取'});
  expect(environmentLegend({...reading,history:{...history,did:'other'}},'temperature',now)).toBeUndefined();
  expect(environmentLegend(reading,'temperature',now+86400000)).toBeUndefined();
 });
 const start=Date.parse('2026-11-10T00:00:00Z')/1000;
 const point=(offset:number,low:number,high=low)=>({time:start+offset,low,high,gateway:false});
 const history=(points:SensorHistory['channels'][number]['points']):SensorHistory=>({start,end:Math.max(start,...points.map(p=>p.time).filter(Number.isFinite)),channels:[{name:'temperature',unit:'℃',points}]} as SensorHistory);
 it('averages each hour independently and aligns irregular reports to clock hours',()=>{
  const source=history([point(3599,26),point(1799,24),point(0,20,24),point(1800,24),point(3600,28)]),original=structuredClone(source);
  expect(environmentSeries(source,'temperature')).toEqual([[start*1000,24],[(start+3600)*1000,28]]);
  expect(source).toEqual(original);
 });
 it('extends the last hourly average through missing hours',()=>{
  expect(environmentSeries(history([point(600,20),point(7200,24)]),'temperature')).toEqual([[start*1000,20],[(start+3600)*1000,20],[(start+7200)*1000,24]]);
 });
 it('preserves zero through invalid hours without poisoning other samples',()=>{
  const source=history([point(0,0),point(100,NaN),point(3600,Infinity),point(7200,22.2),point(7210,22.3),{...point(0,99),time:NaN}]);
  expect(environmentSeries(source,'temperature')).toEqual([[start*1000,0],[(start+3600)*1000,0],[(start+7200)*1000,22.3]]);
 });
 it('aggregates humidity separately and leaves an absent channel empty',()=>{
  const source=history([point(0,22)]);source.end=start+3600;source.channels.push({name:'humidity',unit:'%',points:[point(0,30),point(1200,40),point(1800,0),point(3600,60)],error:null,complete:true});
  expect(environmentSeries(source,'humidity')).toEqual([[start*1000,23.3],[(start+3600)*1000,60]]);
  expect(environmentSeries(history([]),'humidity')).toEqual([]);
 });
});
describe('home scene request lifecycle',()=>{
 afterEach(()=>vi.useRealTimers());
 it('deduplicates concurrent reads and ignores a previous household reply',async()=>{const read=deferred<HomeSceneReport>(),{s,transport}=state({list:vi.fn(()=>read.promise)});const a=s.load(),b=s.load();expect(transport.list).toHaveBeenCalledTimes(1);s.connect({homeId:'other',generation:2});read.resolve(report);await Promise.all([a,b]);expect(s.scenes).toEqual([]);});
 it('backs off a failed list for 60 seconds, with immediate manual retry and a fresh household context',async()=>{
  vi.useFakeTimers();
  const list=vi.fn<SceneTransport['list']>().mockRejectedValue({kind:'network',message:'offline',retryable:true});
  const {s}=state({list});
  await s.load();
  await vi.advanceTimersByTimeAsync(30_000);
  await s.load();await s.load();
  expect(list).toHaveBeenCalledTimes(1);
  expect(s.error?.kind).toBe('network');
  await s.load(true);
  expect(list).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(59_999);
  await s.load();
  expect(list).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(1);
  await s.load();
  expect(list).toHaveBeenCalledTimes(3);
  s.connect({homeId:'other',generation:2});
  list.mockResolvedValueOnce({homeId:'other',generation:2,scenes:[]});
  await s.load();
  expect(list).toHaveBeenLastCalledWith('other',2);
  expect(s.error).toBeUndefined();
 });
 it('accepts every explicit task click while cloud replies are delayed, without retries',async()=>{
  const first=deferred<void>(),second=deferred<void>();let n=0;const{s,transport}=state({run:vi.fn(()=>++n===1?first.promise:second.promise)});await s.load();
  const a=s.run(report.scenes[0]),b=s.run(report.scenes[0]);expect(transport.run).toHaveBeenCalledTimes(2);expect((transport.run as ReturnType<typeof vi.fn>).mock.calls[0][3]).not.toEqual((transport.run as ReturnType<typeof vi.fn>).mock.calls[1][3]);
  first.resolve();await a;expect(s.taskStates.get('one')?.pending).toBe(true);second.resolve();await b;expect(s.taskStates.get('one')?.pending).toBe(false);
  const failed=state({run:vi.fn(async()=>{throw{kind:'sceneUncertain',message:'待确认',retryable:false};})});await failed.s.load();await failed.s.run(report.scenes[0]);expect(failed.transport.run).toHaveBeenCalledTimes(1);
 });
 it('queues every room target locally in the same turn and accepts immediate reverse and other-room intents',()=>{
  const{s,transport}=state();const devices=[device('a','light'),device('b','light'),device('c','light'),device('offline','light',{online:false}),device('shared','light',{sharedReadOnly:true})],cards=devices.map(d=>card(d.did));
  s.control(devices,'off',cards);expect(transport.write).toHaveBeenCalledTimes(3);s.control(devices,'on',cards);expect(transport.write).toHaveBeenCalledTimes(6);s.control([device('other','light')],'on',[card('other')]);expect(transport.write).toHaveBeenCalledTimes(7);
  expect(transport.refresh).not.toHaveBeenCalled();expect(s.pending).toBe(false);
 });
 it('stops dispatching a batch immediately when the household changes',()=>{
  const{s,transport}=state();(transport.write as ReturnType<typeof vi.fn>).mockImplementationOnce(()=>s.connect({homeId:'other',generation:2}));const devices=[device('a','light'),device('b','light')];s.control(devices,'off',devices.map(d=>card(d.did)));expect(transport.write).toHaveBeenCalledTimes(1);
 });
 it('does not adopt environment replies from the previous home',async()=>{const panel=deferred<DevicePanel>(),history=deferred<SensorHistory>(),{s}=state({panel:()=>panel.promise,history:()=>history.promise});const pending=s.loadEnvironment([device('t','temperature-humidity-sensor')]);s.connect({homeId:'other',generation:2});panel.resolve({services:[]} as unknown as DevicePanel);history.resolve({did:'t',model:'test.model',channels:[]} as unknown as SensorHistory);await pending;expect(s.environment.size).toBe(0);});
});

describe('environment hourly refresh',()=>{
 afterEach(()=>{vi.useRealTimers();vi.clearAllMocks();});
 const thermometer=device('t','temperature-humidity-sensor');
 function observations(temperature:number,humidity:number|null,retryable=true):SensorHistory{
  const end=Date.now()/1000,time=Math.floor(end/3600)*3600;
  return {did:'t',model:thermometer.model,fetchedAt:end,start:end-30*3600,end,warnings:[],
   channels:(['temperature','humidity'] as const).map(name=>{
    const value=name==='temperature'?temperature:humidity;
    return {name,unit:name==='temperature'?'℃':'%',complete:value!==null,retryable:value===null&&retryable,
     error:value===null?'failed':null,completeness:value===null?'failed':'complete',
     points:value===null?[]:[{time,low:value,high:value,gateway:false}]};
   })};
 }
 const measuredPanel=async()=>({...thermometer,services:[{siid:2,name:'temperature-humidity-sensor',properties:[
  {siid:2,piid:1,unit:'celsius',format:'float',name:'temperature',access:['read'],value:23,code:0},
 ]}]} as unknown as DevicePanel);
 it('keeps prior humidity across a transient failure and retries only humidity once',async()=>{
  vi.useFakeTimers();vi.setSystemTime(new Date('2026-11-10T03:03:00Z'));
  const panel=vi.fn(measuredPanel);
  const history=vi.fn<SceneTransport['history']>().mockImplementationOnce(async()=>observations(25,55))
   .mockImplementationOnce(async()=>observations(26,null)).mockImplementationOnce(async()=>{
    const result=observations(0,0);result.channels.shift();return result;
   });
  const {s}=state({panel,history});await s.loadEnvironment([thermometer]);
  await vi.advanceTimersByTimeAsync(57*60_000);
  const reading=s.environment.get('t')!;
  expect(environmentLegend(reading,'humidity')).toEqual({value:55,label:'上次读取'});
  expect(environmentLegend(reading,'temperature')).toEqual({value:26,label:''});
  expect(environmentSeries(reading.history,'humidity')[0][1]).toBe(55);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(history).toHaveBeenLastCalledWith({homeId:'h',generation:1,did:'t'},'humidity');
  expect(environmentLegend(s.environment.get('t')!,'humidity')).toEqual({value:0,label:''});
  expect(environmentLegend(s.environment.get('t')!,'temperature')?.value).toBe(26);
  await vi.advanceTimersByTimeAsync(10*60_000);
  expect(history).toHaveBeenCalledTimes(3);expect(panel).toHaveBeenCalledTimes(2);s.reset();
 });
 it('merges only missing hours and cancels a pending channel retry when the household changes',async()=>{
  vi.useFakeTimers();vi.setSystemTime(new Date('2026-11-10T03:03:00Z'));
  const history=vi.fn<SceneTransport['history']>().mockImplementationOnce(async()=>{
   const old=observations(23,59);
   const point=old.channels[1].points[0];
   old.channels[1].points.push({...point,time:point.time-3600,low:51,high:51});
   return old;
  }).mockImplementationOnce(async()=>{
   const next=observations(22,54),humidity=next.channels[1];
   humidity.points[0].time-=3600;
   humidity.complete=false;humidity.completeness='partial';humidity.retryable=true;
   return next;
  });
  const {s}=state({panel:measuredPanel,history});await s.loadEnvironment([thermometer]);
  await vi.advanceTimersByTimeAsync(57*60_000);
  const reading=s.environment.get('t')!;
  expect(environmentSeries(reading.history,'humidity').map(p=>p[1])).toEqual([51,54,54]);
  expect(reading.history?.channels[1].points).toHaveLength(2);
  s.connect({homeId:'other',generation:2});await vi.advanceTimersByTimeAsync(90_000);
  expect(history).toHaveBeenCalledTimes(2);expect(s.environment.size).toBe(0);s.reset();
 });
 it('does not loop on partial errors, retry invalid rows, or erase the healthy sibling',async()=>{
  vi.useFakeTimers();vi.setSystemTime(new Date('2026-11-10T03:03:00Z'));
  const history=vi.fn<SceneTransport['history']>().mockImplementationOnce(async()=>observations(25,null))
   .mockRejectedValueOnce({kind:'timeout',message:'timeout'}).mockImplementation(async()=>observations(26,null,false));
  const {s}=state({panel:measuredPanel,history});await s.loadEnvironment([thermometer]);
  await vi.advanceTimersByTimeAsync(10*60_000);
  expect(history).toHaveBeenCalledTimes(2);
  expect(environmentLegend(s.environment.get('t')!,'temperature')).toEqual({value:25,label:''});
  await vi.advanceTimersByTimeAsync(55*60_000);
  expect(history).toHaveBeenCalledTimes(3);s.reset();
 });
 it('prefers a fresh panel over failed or stale history and never inserts the panel into the curve',async()=>{
  vi.useFakeTimers();vi.setSystemTime(new Date('2026-11-10T03:03:00Z'));
  const history=vi.fn<SceneTransport['history']>().mockResolvedValueOnce(observations(25,55))
   .mockRejectedValue({kind:'network',message:'offline'});
  const {s}=state({panel:measuredPanel,history});await s.loadEnvironment([thermometer]);
  await vi.advanceTimersByTimeAsync(57*60_000);
  const reading=s.environment.get('t')!;
  expect(environmentLegend(reading,'temperature')).toEqual({value:23,label:''});
  expect(environmentLegend({...reading,error:undefined},'temperature')?.value).toBe(23);
  expect(environmentLegend(reading,'humidity')).toEqual({value:55,label:'上次读取'});
  expect(environmentSeries(reading.history,'temperature').at(-1)?.[1]).toBe(25);s.reset();
 });
 it('updates room metadata during a read and on cache hits without additional transport',async()=>{
  vi.useFakeTimers();const reply=deferred<SensorHistory>(),history=vi.fn(()=>reply.promise);
  const {s}=state({panel:measuredPanel,history});
  const pending=s.loadEnvironment([thermometer]);
  const moved={...thermometer,roomId:'r2',roomName:'卧室'};
  const next=s.loadEnvironment([moved]);reply.resolve(observations(21,51));await Promise.all([pending,next]);
  expect(s.environment.get('t')!.device.roomId).toBe('r2');
  await s.loadEnvironment([{...moved,roomName:'主卧'}]);
  expect(s.environment.get('t')!.device.roomName).toBe('主卧');
  expect(history).toHaveBeenCalledTimes(1);s.reset();
 });
 const responses={panel:vi.fn(async()=>({services:[]} as unknown as DevicePanel)),history:vi.fn(async()=>({did:'t',model:'test.model',channels:[]} as unknown as SensorHistory))};
 it('fetches initially then exactly on clock hours, including after navigation',async()=>{
  vi.useFakeTimers();vi.setSystemTime(new Date('2026-11-10T03:42:10Z'));const {s,transport}=state(responses);
  await s.loadEnvironment([thermometer]);const first=(transport.history as ReturnType<typeof vi.fn>).mock.calls.length;
  await s.loadEnvironment([thermometer]);await vi.advanceTimersByTimeAsync(17*60000+49999);expect(transport.history).toHaveBeenCalledTimes(first);
  await vi.advanceTimersByTimeAsync(1);expect(transport.history).toHaveBeenCalledTimes(first+1);
  await s.loadEnvironment([thermometer]);expect(transport.history).toHaveBeenCalledTimes(first+1);
  await vi.advanceTimersByTimeAsync(3600000);expect(transport.history).toHaveBeenCalledTimes(first+2);s.reset();expect(vi.getTimerCount()).toBe(0);
 });
 it('publishes fast sensors, bounds stalled reads and retries only the failed channel once',async()=>{
  vi.useFakeTimers();vi.setSystemTime(new Date('2026-11-10T03:15:00Z'));
  const slow=deferred<SensorHistory>();
  const history=vi.fn(async({did}:{did:string})=>did==='slow'?slow.promise:{did,model:'test.model',channels:[]} as unknown as SensorHistory);
  const {s}=state({panel:responses.panel,history});
  const pending=s.loadEnvironment([device('slow','temperature-humidity-sensor'),thermometer]);
  await vi.advanceTimersByTimeAsync(0);
  expect(s.environment.get('t')?.history?.did).toBe('t');
  await vi.advanceTimersByTimeAsync(25_000);await pending;
  expect(s.environmentLoading).toBe(false);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(history.mock.calls.map(([r])=>r.did)).toEqual(['slow','t','slow']);
  await vi.advanceTimersByTimeAsync(90_000);
  expect(history).toHaveBeenCalledTimes(3);
  s.hideEnvironment();await vi.advanceTimersByTimeAsync(3600000);
  expect(history).toHaveBeenCalledTimes(3);
  expect(vi.getTimerCount()).toBe(0);
 });
 it('limits sensor concurrency and stops dispatching on permission failure',async()=>{
  const history=vi.fn(async()=>{throw {kind:'permissionDenied',message:'denied'};});
  const {s}=state({panel:responses.panel,history});
  await s.loadEnvironment(Array.from({length:8},(_,i)=>device(String(i),'temperature-humidity-sensor')));
  expect(history).toHaveBeenCalledTimes(3);s.reset();
 });
 it('deduplicates a slow hourly request and cancels the old household timer',async()=>{
  vi.useFakeTimers();vi.setSystemTime(new Date('2026-11-10T03:59:00Z'));const reply=deferred<SensorHistory>(),{s,transport}=state({panel:responses.panel,history:vi.fn(()=>reply.promise)});
  const first=s.loadEnvironment([thermometer]),second=s.loadEnvironment([thermometer]);
  reply.resolve({did:'t',model:'test.model',channels:[]} as unknown as SensorHistory);await Promise.all([first,second]);expect(transport.history).toHaveBeenCalledTimes(1);
  s.connect({homeId:'other',generation:2});await vi.advanceTimersByTimeAsync(2*3600000);expect(transport.history).toHaveBeenCalledTimes(1);expect(s.environment.size).toBe(0);
 });
 it('retains successful readings across a transient hourly failure and updates atomically',async()=>{
  vi.useFakeTimers();vi.setSystemTime(new Date('2026-11-10T03:30:00Z'));
  const panel={did:'t',model:'test.model',specType:device('t','temperature-humidity-sensor').specType,services:[{siid:2,name:'temperature-humidity-sensor',properties:[{siid:2,piid:1,unit:'celsius',format:'float',name:'temperature',access:['read'],value:24,code:0}]}]} as unknown as DevicePanel;
  const {s,transport}=state({panel:vi.fn(async()=>panel),history:vi.fn(async()=>({did:'t',model:'test.model',channels:[]} as unknown as SensorHistory))});await s.loadEnvironment([thermometer]);
  const previous=s.environment.get('t');(transport.panel as ReturnType<typeof vi.fn>).mockRejectedValue({kind:'network',message:'offline'});(transport.history as ReturnType<typeof vi.fn>).mockRejectedValue({kind:'network',message:'offline'});
  await vi.advanceTimersByTimeAsync(30*60000);expect(s.environment.get('t')?.temperature).toBe(24);expect(s.environment.get('t')?.history).toBe(previous?.history);s.reset();
 });
});

it('carries each environment channel only forward through the requested final hour',()=>{
 const start=Date.parse('2026-11-10T00:00:00Z')/1000;
 const source={start,end:start+4*3600+1200,channels:[{name:'temperature',unit:'℃',points:[{time:start+3600,low:0,high:0},{time:start+3*3600,low:22,high:24},{time:start+5*3600,low:99,high:99}]},{name:'humidity',unit:'%',points:[{time:start+2*3600,low:40,high:40}]}]} as SensorHistory;
 expect(environmentSeries(source,'temperature')).toEqual([[start*1000+3600000,0],[start*1000+7200000,0],[start*1000+10800000,23],[start*1000+14400000,23]]);
 expect(environmentSeries(source,'humidity')).toEqual([[start*1000+7200000,40],[start*1000+10800000,40],[start*1000+14400000,40]]);
});

describe('environment sensor filtering and per-room first-device selection',()=>{
 afterEach(()=>{vi.useRealTimers();vi.clearAllMocks();});

 it('auto-hides offline, zero-battery, and stale (>24h) devices without polling offline sensors',async()=>{
  const nowSec=Math.floor(Date.now()/1000);
  const offlineSensor=device('offline-ht','temperature-humidity-sensor',{online:false,roomId:'r1',roomName:'卧室'});
  const deadPanelSensor=device('dead-bat','temperature-humidity-sensor',{online:true,roomId:'r2',roomName:'书房'});
  const deadSupplySensor=device('dead-supply','temperature-humidity-sensor',{online:true,roomId:'r3',roomName:'次卧'});
  const staleSensor=device('stale-ble','temperature-humidity-sensor',{online:true,roomId:'r4',roomName:'阳台'});
  const healthySensor=device('healthy','temperature-humidity-sensor',{online:true,roomId:'r5',roomName:'客厅'});

  const makeHistory=(did:string,recent:boolean):SensorHistory=>({
   did,model:'test.model',fetchedAt:nowSec,start:nowSec-30*3600,end:nowSec,warnings:[],
   channels:[{
    name:'temperature',unit:'℃',complete:true,retryable:false,error:null,completeness:'complete',
    points:[{time:recent?nowSec-1800:nowSec-28*3600,low:22,high:22,gateway:false}],
   },{
    name:'humidity',unit:'%',complete:true,retryable:false,error:null,completeness:'complete',
    points:[{time:recent?nowSec-1800:nowSec-28*3600,low:45,high:45,gateway:false}],
   }],
  });

  const panel=vi.fn(async({did}:{did:string}):Promise<DevicePanel>=>{
   const base=did==='offline-ht'?offlineSensor:did==='dead-bat'?deadPanelSensor:did==='dead-supply'?deadSupplySensor:did==='stale-ble'?staleSensor:healthySensor;
   if(did==='dead-bat'){
    return {...base,services:[
     {siid:2,name:'temperature-humidity-sensor',properties:[
      {siid:2,piid:1,unit:'celsius',format:'float',name:'temperature',access:['read'],value:24,code:0},
      {siid:2,piid:2,unit:'percentage',format:'float',name:'relative-humidity',access:['read'],value:50,code:0},
     ]},
     {siid:3,name:'battery',properties:[
      {siid:3,piid:1,unit:'percentage',format:'uint8',name:'battery-level',access:['read'],value:0,code:0},
     ]},
    ]} as unknown as DevicePanel;
   }
   if(did==='stale-ble'){
    return {...base,services:[
     {siid:2,name:'temperature-humidity-sensor',properties:[
      {siid:2,piid:1,unit:'celsius',format:'float',name:'temperature',access:['read'],value:null,code:-704010000,lastReported:{value:21.5,updatedAt:nowSec-48*3600,retrievedAt:nowSec}},
      {siid:2,piid:2,unit:'percentage',format:'float',name:'relative-humidity',access:['read'],value:null,code:-704010000,lastReported:{value:40,updatedAt:nowSec-48*3600,retrievedAt:nowSec}},
     ]},
    ]} as unknown as DevicePanel;
   }
   return {...base,services:[
    {siid:2,name:'temperature-humidity-sensor',properties:[
     {siid:2,piid:1,unit:'celsius',format:'float',name:'temperature',access:['read'],value:25.2,code:0},
     {siid:2,piid:2,unit:'percentage',format:'float',name:'relative-humidity',access:['read'],value:48,code:0},
    ]},
   ]} as unknown as DevicePanel;
  });

  const history=vi.fn(async({did}:{did:string})=>makeHistory(did,did!=='stale-ble'));
  const {s}=state({panel,history});
  const devices=[offlineSensor,deadPanelSensor,deadSupplySensor,staleSensor,healthySensor];
  const rooms=[{id:'r1',name:'卧室'},{id:'r2',name:'书房'},{id:'r3',name:'次卧'},{id:'r4',name:'阳台'},{id:'r5',name:'客厅'}];
  await s.loadEnvironment(devices);

  // Offline sensor MUST NOT be polled at all.
  expect(panel.mock.calls.map(([c])=>c.did)).not.toContain('offline-ht');
  expect(history.mock.calls.map(([c])=>c.did)).not.toContain('offline-ht');

  const consumables={
   homeId:'h',generation:1,incomplete:false,
   items:[{did:'dead-supply',kind:'battery' as const,label:'电池',reading:{value:0,unit:'percent' as const,status:'empty' as const,source:'reported' as const,updatedAt:nowSec}}],
  };
  const tempSelected=selectRoomEnvironmentReadings(devices,rooms,s.environment,consumables,'temperature');
  const humSelected=selectRoomEnvironmentReadings(devices,rooms,s.environment,consumables,'humidity');
  expect(tempSelected.map(r=>r.device.did)).toEqual(['healthy']);
  expect(humSelected.map(r=>r.device.did)).toEqual(['healthy']);
  s.reset();
 });

 it('selects per metric without reserving a failed or pending thermometer over a valid zero',()=>{
  const a=device('a','temperature-humidity-sensor'),b=device('b','temperature-humidity-sensor');
  const rooms=[{id:'r',name:'客厅'}],now=Date.now(),old=now/1000-48*3600;
  const history:SensorHistory={did:'a',model:a.model,start:old-3600,end:old,fetchedAt:old,warnings:[],
   channels:[{name:'temperature',unit:'℃',complete:true,retryable:false,error:null,completeness:'complete',
    points:[{time:old,low:0,high:0,gateway:false}]}]};
  expect(historyHasRecentMeasurement(history,'temperature',now)).toBe(false);
  const readings=new Map([['a',{device:a,temperature:null,humidity:51,history}],['b',{device:b,temperature:0,humidity:0}]]);
  expect(selectRoomEnvironmentReadings([a,b],rooms,readings,undefined,'temperature',now).map(r=>r.device.did)).toEqual(['b']);
  const selected=selectRoomEnvironmentReadings([a,b],rooms,readings,undefined,'humidity',now);
  expect(selected.map(r=>r.device.did)).toEqual(['a']);
  expect(selected[0].history).toBeUndefined();
  const fresh=now/1000-3600;
  const other={...history,did:'b',end:now/1000,channels:[{...history.channels[0],points:[{time:fresh,low:5,high:5,gateway:false}]}]};
  expect(historyHasRecentMeasurement(other,'temperature',now)).toBe(true);
  const mismatched=new Map([['a',{device:a,temperature:0,humidity:0,history:other}]]);
  expect(selectRoomEnvironmentReadings([a],rooms,mismatched,undefined,'temperature',now)[0].history).toBeUndefined();
  expect(mismatched.get('a')?.history).toBe(other);
 });

 it('defaults to the first capable online device per room (e.g. fan + thermometer in living room) and skips fans without sensors',async()=>{
  const nowSec=Math.floor(Date.now()/1000);
  const plainFan=device('plain-fan','fan',{online:true,roomId:'r1',roomName:'客厅'});
  const sensorFan=device('sensor-fan','fan',{online:true,roomId:'r1',roomName:'客厅'});
  const livingHt=device('living-ht','temperature-humidity-sensor',{online:true,roomId:'r1',roomName:'客厅'});
  const bedDeadHt=device('bed-dead','temperature-humidity-sensor',{online:false,roomId:'r2',roomName:'卧室'});
  const bedLiveHt=device('bed-live','temperature-humidity-sensor',{online:true,roomId:'r2',roomName:'卧室'});

  expect(environmentCandidate(sensorFan)).toBe(true);
  expect(environmentCandidate(bedDeadHt)).toBe(false);

  const panel=vi.fn(async({did}:{did:string}):Promise<DevicePanel>=>{
   if(did==='plain-fan'){
    return {...plainFan,services:[{siid:2,name:'fan',properties:[{siid:2,piid:1,format:'bool',name:'on',access:['read','write'],value:true,code:0}]}]} as unknown as DevicePanel;
   }
   if(did==='sensor-fan'){
    return {...sensorFan,services:[
     {siid:2,name:'fan',properties:[{siid:2,piid:1,format:'bool',name:'on',access:['read','write'],value:true,code:0}]},
     {siid:4,name:'environment',properties:[
      {siid:4,piid:1,unit:'celsius',format:'float',name:'temperature',access:['read'],value:26.1,code:0},
      {siid:4,piid:2,unit:'percentage',format:'uint8',name:'relative-humidity',access:['read'],value:52,code:0},
     ]},
    ]} as unknown as DevicePanel;
   }
   const base=did==='living-ht'?livingHt:bedLiveHt;
   return {...base,services:[
    {siid:2,name:'temperature-humidity-sensor',properties:[
     {siid:2,piid:1,unit:'celsius',format:'float',name:'temperature',access:['read'],value:did==='living-ht'?24.5:21.0,code:0},
     {siid:2,piid:2,unit:'percentage',format:'float',name:'relative-humidity',access:['read'],value:did==='living-ht'?49:60,code:0},
    ]},
   ]} as unknown as DevicePanel;
  });

  const history=vi.fn(async({did}:{did:string}):Promise<SensorHistory>=>({
   did,model:'test.model',fetchedAt:nowSec,start:nowSec-30*3600,end:nowSec,warnings:[],
   channels:[
    {name:'temperature',unit:'℃',complete:true,retryable:false,error:null,completeness:'complete',points:[{time:nowSec-1200,low:25,high:25,gateway:false}]},
    {name:'humidity',unit:'%',complete:true,retryable:false,error:null,completeness:'complete',points:[{time:nowSec-1200,low:50,high:50,gateway:false}]},
   ],
  }));

  const {s}=state({panel,history});
  const devices=[plainFan,sensorFan,livingHt,bedDeadHt,bedLiveHt];
  const rooms=[{id:'r1',name:'客厅'},{id:'r2',name:'卧室'}];
  await s.loadEnvironment(devices);

  // Plain fan without environment service MUST NOT trigger a wasted cloud history query!
  expect(history.mock.calls.map(([c])=>c.did)).not.toContain('plain-fan');
  expect(history.mock.calls.map(([c])=>c.did)).toContain('sensor-fan');

  // Living room picks the FIRST capable online device (sensor-fan), NOT duplicate living room entries!
  // Bedroom skips the offline thermometer and picks the online one.
  const tempSelected=selectRoomEnvironmentReadings(devices,rooms,s.environment,undefined,'temperature');
  const humSelected=selectRoomEnvironmentReadings(devices,rooms,s.environment,undefined,'humidity');
  expect(tempSelected.map(r=>[r.device.roomId,r.device.did])).toEqual([['r1','sensor-fan'],['r2','bed-live']]);
  expect(humSelected.map(r=>[r.device.roomId,r.device.did])).toEqual([['r1','sensor-fan'],['r2','bed-live']]);
  expect(environmentLegend(tempSelected[0],'temperature')?.value).toBe(26.1);
  expect(environmentLegend(humSelected[0],'humidity')?.value).toBe(52);
  s.reset();
 });
});
