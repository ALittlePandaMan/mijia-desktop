import {afterEach,expect,it,vi} from 'vitest';
import {ReportOperations,type ReportAdapter} from './report-operations';
import {backgroundWork} from './background-work';
import type {DeviceContext} from './types';
type R={did:string;a:number;b:boolean;revision:number};type C={field:'a';value:number}|{field:'b';value:boolean};
const c:DeviceContext={homeId:'home',generation:1,did:'one'},raw=(a=100,b=false):R=>({did:c.did,a,b,revision:1});
const deferred=<T>()=>{let resolve!:(v:T)=>void;let reject!:(e:unknown)=>void;const promise=new Promise<T>((r,j)=>{resolve=r;reject=j;});return{promise,resolve,reject};};
const tick=async()=>{for(let i=0;i<50;i++)await Promise.resolve();};
function fixture(extra:Partial<ReportAdapter<R,C>>={}){const adapter:ReportAdapter<R,C>={read:vi.fn(async()=>raw()),send:vi.fn(async(_c,r)=>({report:r,confirmed:false})),validate:(r,c)=>{if(r.did!==c.did)throw {kind:'protocol',message:'wrong device'};},key:i=>i.field,project:(r,i)=>({...r,[i.field]:i.value}),matches:(r,i)=>r[i.field]===i.value,...extra};const s=new ReportOperations(adapter,vi.fn(),vi.fn());s.bind(c,'account');s.seed(raw());return {s,adapter};}
afterEach(()=>{backgroundWork.setPaused(false);vi.useRealTimers();});
it('a fresh observation on reopening supersedes a retained read error',async()=>{
 const {s}=fixture({read:async()=>{throw {kind:'network',message:'',retryable:true};}});
 await s.read();
 expect(s.error?.kind).toBe('network');
 s.close();
 expect(s.bind(c,'account')).toBe(true);
 s.observe(raw(12));
 expect(s.error).toBeUndefined();
 expect(s.actual?.a).toBe(12);
 s.reset();
});
it('pauses automatic reads while preserving explicit control and readback',async()=>{vi.useFakeTimers();const{s,adapter}=fixture({interval:1000});backgroundWork.setPaused(true);await vi.advanceTimersByTimeAsync(10000);expect(adapter.read).not.toHaveBeenCalled();await s.read();expect(adapter.read).toHaveBeenCalledTimes(1);backgroundWork.setPaused(false);await vi.advanceTimersByTimeAsync(1000);expect(adapter.read).toHaveBeenCalledTimes(2);s.reset();});
it('bounds inactive contexts across repeated inventory generations',()=>{const{s}=fixture();for(let n=2;n<102;n++){s.bind({...c,generation:n},'account');s.seed(raw());}expect(s.retainedContexts).toBeLessThanOrEqual(32);expect(s.report?.a).toBe(100);s.reset();});
it('projects every field immediately without modifying the raw report or using it as a command baseline',async()=>{const one=deferred<{report:R;confirmed:boolean}>(),send=vi.fn().mockReturnValueOnce(one.promise).mockResolvedValue({report:raw(41,true),confirmed:true});const{s}=fixture({send});void s.change({field:'a',value:41});void s.change({field:'b',value:true});expect(s.report).toMatchObject({a:41,b:true});expect(s.actual).toEqual(raw());await tick();expect(send).toHaveBeenCalledTimes(1);one.resolve({report:raw(41),confirmed:true});await tick();expect(send).toHaveBeenCalledTimes(2);expect(send.mock.calls[1][1]).toEqual(raw(41));expect(s.report).toMatchObject({a:41,b:true});s.reset();});
it('coalesces unsent intermediate values and isolates mutable caller input',async()=>{const first=deferred<{report:R;confirmed:boolean}>(),send=vi.fn().mockReturnValueOnce(first.promise).mockResolvedValue({report:raw(35),confirmed:true});const{s}=fixture({send});void s.change({field:'a',value:41});await tick();const draft:C={field:'a',value:50};void s.change(draft);draft.value=90;void s.change({field:'a',value:35});expect(s.report?.a).toBe(35);first.resolve({report:raw(41),confirmed:true});await tick();expect(send.mock.calls.map(v=>v[2].value)).toEqual([41,35]);expect(s.report?.a).toBe(35);s.reset();});
it('preserves a timed out intent through repeated old reports and adopts the actual device state without resending',async()=>{vi.useFakeTimers();const{s,adapter}=fixture();void s.change({field:'a',value:41});await tick();for(const ms of[1000,2500,5000,15000]){await vi.advanceTimersByTimeAsync(ms);await tick();}expect(s.report?.a).toBe(41);expect(s.actual?.a).toBe(100);expect(s.uncertain).toBe(true);expect(adapter.send).toHaveBeenCalledTimes(1);s.adopt();expect(s.report?.a).toBe(100);expect(s.pending).toBe(false);s.reset();});
it('does not let an obsolete verification query block the latest send or overwrite its newer raw result',async()=>{vi.useFakeTimers();const old=deferred<R>(),send=vi.fn().mockResolvedValueOnce({report:raw(),confirmed:false}).mockResolvedValue({report:raw(35),confirmed:true}),read=vi.fn().mockReturnValue(old.promise);const{s}=fixture({send,read});void s.change({field:'a',value:41});await tick();await vi.advanceTimersByTimeAsync(1000);expect(read).toHaveBeenCalledTimes(1);void s.change({field:'a',value:35});await tick();expect(send).toHaveBeenCalledTimes(2);expect(s.report?.a).toBe(35);old.resolve(raw());await tick();expect(s.actual?.a).toBe(35);expect(s.report?.a).toBe(35);s.reset();});
it('rolls back only an explicit rejection of the latest intent',async()=>{const first=deferred<{report:R;confirmed:boolean}>(),send=vi.fn().mockReturnValueOnce(first.promise).mockRejectedValue({kind:'permissionDenied',message:'refused'});const{s}=fixture({send});void s.change({field:'a',value:41});await tick();void s.change({field:'a',value:55});first.reject({kind:'invalidInput',message:'old refusal'});await tick();expect(s.pending).toBe(false);expect(s.report?.a).toBe(100);s.reset();});
it('retains same-device uncertain state on reopen but never projects across a device, household, or account',async()=>{const{s}=fixture();void s.change({field:'a',value:41});await tick();s.close();s.bind(c,'account');expect(s.report?.a).toBe(41);s.bind({...c,did:'two'},'account');expect(s.report).toBeUndefined();s.seed({...raw(),did:'two'});expect(s.report?.a).toBe(100);s.bind({...c,homeId:'other'},'account');expect(s.report).toBeUndefined();s.bind(c,'other-account');expect(s.report).toBeUndefined();s.reset();});
it('rechecks live device restrictions before sending a queued setting',async()=>{const first=deferred<{report:R;confirmed:boolean}>(),send=vi.fn().mockReturnValue(first.promise);const{s}=fixture({send,allowed:r=>!r.b});void s.change({field:'a',value:41});await tick();void s.change({field:'a',value:35});first.resolve({report:raw(41,true),confirmed:true});await tick();expect(send).toHaveBeenCalledTimes(1);expect(s.pending).toBe(false);expect(s.report?.a).toBe(41);s.reset();});
it('sends using a confirmed baseline while an older ordinary refresh is still waiting',async()=>{const stale=deferred<R>(),send=vi.fn().mockResolvedValue({report:raw(41),confirmed:true});const{s}=fixture({read:()=>stale.promise,send});const reading=s.read();void s.change({field:'a',value:41});await tick();expect(send).toHaveBeenCalledTimes(1);expect(s.actual?.a).toBe(41);stale.resolve(raw());await reading;expect(s.report?.a).toBe(41);expect(s.actual?.a).toBe(41);s.reset();});
it('does not allow an earlier transport read to replace a newly observed external report',async()=>{const stale=deferred<R>();const{s}=fixture({read:()=>stale.promise});const reading=s.read();s.observe(raw(75));stale.resolve(raw());await reading;expect(s.actual?.a).toBe(75);s.reset();});

it('keeps local targets after a passive read failure and rolls back only the failed confirmation',async()=>{
 vi.useFakeTimers();
 const read=vi.fn()
  .mockRejectedValueOnce({kind:'network',message:'fixture passive refresh failed'})
  .mockResolvedValueOnce({...raw(),revision:0})
  .mockResolvedValueOnce(raw());
 const {s,adapter}=fixture({read,verifyRead:(report,change)=>change.field==='b'||report.revision!==0});
 try{
  void s.change({field:'a',value:41});void s.change({field:'b',value:true});await tick();
  await s.read();
  expect(s.report).toMatchObject({a:41,b:true});
  await vi.advanceTimersByTimeAsync(1000);
  expect(s.report).toMatchObject({a:100,b:true});
  expect(s.operation('a')?.outcome).toBe('rejected');
  expect(s.operation('b')?.pending).toBe(true);
  expect(adapter.send).toHaveBeenCalledTimes(2);
 }finally{s.reset();}
});

it('does not confirm from the saved report when an older live confirmation returns',async()=>{
 vi.useFakeTimers();
 const reply=deferred<R>();
 const {s}=fixture({read:()=>reply.promise});
 try{
  void s.change({field:'a',value:41});await tick();
  await vi.advanceTimersByTimeAsync(1000);
  s.observe(raw(41));
  reply.resolve(raw());await tick();
  expect(s.actual?.a).toBe(41);
  expect(s.operation('a')?.pending).toBe(true);
 }finally{s.reset();}
});
