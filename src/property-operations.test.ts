import {describe,it,expect,vi} from 'vitest';
import {PropertyOperations,type PropertyReply} from './property-operations';
const tick=async()=>{for(let i=0;i<20;i++)await Promise.resolve();};
const done=(actual:boolean):PropertyReply=>({outcome:'confirmed',actual,message:'confirmed'});
const deferred=()=>{let resolve!:(value:PropertyReply)=>void;const promise=new Promise<PropertyReply>(r=>resolve=r);return{promise,resolve};};
describe('property operation ordering and confirmation',()=>{
 it.each(['switchModeUnavailable','switchModeRestricted'])('rolls back %s and its dependent immediately without reading',async kind=>{
  const read=vi.fn(),pending=deferred();
  const ops=new PropertyOperations(key=>key==='relay'?Promise.reject({kind}):pending.promise,read,vi.fn(),async()=>{});
  ops.write('relay',true,false);
  ops.write('dependent',true,false,[{key:'relay',revision:ops.get('relay')!.revision}]);
  await tick();
  expect(ops.pendingCount).toBe(0);
  pending.resolve(done(true));await tick();
  for(const key of ['relay','dependent'])expect(ops.display(key,false).value).toBe(false);
  expect(read).not.toHaveBeenCalled();
  ops.reset();
 });
 it('settles a write-only command after submission without recording a device confirmation',async()=>{
  const send=vi.fn().mockResolvedValue({outcome:'submitted',message:''}),read=vi.fn();
  const ops=new PropertyOperations(send,read,vi.fn());
  ops.write('motor',2,null);
  expect(ops.display('motor',null).value).toBe(2);
  await tick();
  expect(ops.get('motor')).toMatchObject({pending:false,confirmed:null,outcome:undefined});
  expect(read).not.toHaveBeenCalled();
  expect(send).toHaveBeenCalledTimes(1);
 });
 it('expires prerequisite and dependent projections together without touching an unrelated field',async()=>{vi.useFakeTimers();try{const ops=new PropertyOperations(()=>new Promise(()=>{}),vi.fn(),vi.fn());ops.write('power',true,false);const revision=ops.get('power')!.revision;await vi.advanceTimersByTimeAsync(100);ops.write('brightness',60,30,[{key:'power',revision}]);ops.write('other',8,7);await vi.advanceTimersByTimeAsync(29900);expect(ops.get('power')?.pending).toBe(false);expect(ops.get('brightness')?.pending).toBe(false);expect(ops.get('brightness')?.target).toBe(30);expect(ops.get('other')?.pending).toBe(true);ops.reset();}finally{vi.useRealTimers();}});
 it('silently rolls back on the first verification read error',async()=>{const ops=new PropertyOperations(async()=>({outcome:'pending',message:'accepted'}),async()=>{throw{kind:'offline',message:'query offline'};},vi.fn(),async()=>{});ops.write('position',41,100);await tick();expect(ops.get('position')?.target).toBe(100);expect(ops.get('position')?.pending).toBe(false);expect(ops.get('position')?.outcome).toBe('rejected');ops.reset();});
 it('does not let an obsolete query block a newer write or adopt its late failure',async()=>{const old=deferred(),send=vi.fn().mockResolvedValue({outcome:'pending',message:'accepted'}),read=vi.fn().mockImplementationOnce(()=>old.promise).mockResolvedValue(done(false));const ops=new PropertyOperations(send,read,vi.fn(),async()=>{});ops.write('switch',true,false);await tick();expect(read).toHaveBeenCalledTimes(1);ops.write('switch',false,false);await tick();expect(send).toHaveBeenCalledTimes(2);expect(ops.get('switch')?.pending).toBe(false);old.resolve({outcome:'rejected',actual:true,message:'old refusal'});await tick();expect(ops.display('switch',false).value).toBe(false);expect(ops.get('switch')?.outcome).toBe('confirmed');ops.reset();});
 it('adopts only a queried device value and supersedes a late acknowledgement',async()=>{const old=deferred();const ops=new PropertyOperations(async()=>({outcome:'pending',actual:20,message:'accepted'}),()=>old.promise,vi.fn(),async()=>{});ops.write('position',41,100);await tick();ops.adopt('position');const revision=ops.get('position')!.revision;expect(ops.get('position')?.confirmed).toBe(20);expect(ops.pendingCount).toBe(0);ops.write('position',55,20);await tick();expect(ops.get('position')!.revision).toBeGreaterThan(revision);old.resolve({outcome:'confirmed',actual:41,message:'late'});await tick();expect(ops.get('position')?.target).toBe(55);ops.reset();});
 it('queries an opaque device error rather than treating it as an explicit rejection',async()=>{const read=vi.fn().mockResolvedValue(done(true));const send=vi.fn().mockRejectedValue({kind:'deviceError',message:'opaque status'});const ops=new PropertyOperations(send,read,vi.fn(),async()=>{});ops.write('switch',true,false);await tick();expect(send).toHaveBeenCalledTimes(1);expect(read).toHaveBeenCalledTimes(1);expect(ops.get('switch')?.confirmed).toBe(true);});
 it('does not resend duplicate pending targets',async()=>{const pending=deferred(),send=vi.fn(()=>pending.promise);const ops=new PropertyOperations(send,vi.fn(),vi.fn());ops.write('switch',true,false);ops.write('switch',true,false);pending.resolve(done(true));await tick();expect(send).toHaveBeenCalledTimes(1);});
 it('treats an unknown response error as uncertain until a real query confirms it',async()=>{const read=vi.fn().mockResolvedValue(done(true));const ops=new PropertyOperations(async()=>{throw Error('unrecognized response');},read,vi.fn(),async()=>{});ops.write('switch',true,false);await tick();expect(read).toHaveBeenCalledTimes(1);expect(ops.get('switch')?.confirmed).toBe(true);});
 it('uses a newly observed confirmed baseline for a later rejected operation',async()=>{let calls=0;const ops=new PropertyOperations(async()=>++calls===1?done(true):{outcome:'rejected',message:'denied'},vi.fn(),vi.fn());ops.write('switch',true,false);await tick();ops.write('switch',true,false);await tick();expect(ops.get('switch')?.confirmed).toBe(false);});
 it('shows the target immediately and confirms only from the transport readback',async()=>{const pending=deferred(),changed=vi.fn();const ops=new PropertyOperations(()=>pending.promise,vi.fn(),changed);ops.write('switch',true,false);expect(ops.display('switch',false)).toEqual({value:true,phase:'sending'});expect(ops.pendingCount).toBe(1);pending.resolve(done(true));await tick();expect(ops.pendingCount).toBe(0);expect(ops.get('switch')?.confirmed).toBe(true);});
 it('rolls back explicit rejection and protects rollback from an older poll',async()=>{const old=0;const ops=new PropertyOperations(async()=>({outcome:'rejected',message:'permission denied'}),vi.fn(),vi.fn());ops.write('switch',true,false);await tick();expect(ops.get('switch')?.confirmed).toBe(false);expect(ops.display('switch',true,old).value).toBe(false);});
 it('coalesces consecutive input while preserving the latest visible target',async()=>{const first=deferred(),second=deferred(),calls:boolean[]=[];const ops=new PropertyOperations(async(_,target)=>{calls.push(target as boolean);return calls.length===1?first.promise:second.promise;},vi.fn(),vi.fn());ops.write('switch',true,false);ops.write('switch',false,false);expect(calls).toEqual([true]);expect(ops.display('switch',true).value).toBe(false);first.resolve(done(true));await tick();expect(calls).toEqual([true,false]);expect(ops.display('switch',true).phase).toBe('sending');second.resolve(done(false));await tick();expect(ops.get('switch')?.confirmed).toBe(false);});
 it('silently rolls back a network timeout without repeating the write',async()=>{const send=vi.fn().mockRejectedValue({kind:'network',message:'timeout'}),read=vi.fn().mockResolvedValue(done(true));const ops=new PropertyOperations(send,read,vi.fn(),async()=>{});ops.write('switch',true,false);await tick();expect(send).toHaveBeenCalledTimes(1);expect(read).not.toHaveBeenCalled();expect(ops.get('switch')?.confirmed).toBe(false);});
 it('keeps the latest intent pending after repeated old readings without inventing rejection',async()=>{const read=vi.fn().mockResolvedValue({outcome:'pending',actual:false,message:'mismatch'});const ops=new PropertyOperations(async()=>({outcome:'pending',message:'accepted'}),read,vi.fn(),async()=>{});ops.write('switch',true,false);await tick();expect(read).toHaveBeenCalledTimes(3);expect(ops.get('switch')?.pending).toBe(true);expect(ops.get('switch')?.target).toBe(true);expect(ops.get('switch')?.confirmed).toBe(false);ops.reset();});
 it('sends the latest queued target without waiting for obsolete confirmation',async()=>{vi.useFakeTimers();try{const send=vi.fn().mockResolvedValue({outcome:'pending',message:'timeout'});const ops=new PropertyOperations(send,async()=>({outcome:'pending',message:'unavailable'}),vi.fn(),async()=>{});ops.write('switch',true,false);ops.write('switch',false,false);await tick();expect(send).toHaveBeenCalledTimes(2);expect(ops.get('switch')?.target).toBe(false);expect(ops.get('switch')?.phase).toBe('uncertain');expect(ops.get('switch')?.pending).toBe(true);ops.reset();}finally{vi.useRealTimers();}});
 it('ignores late responses after household/account/device context reset',async()=>{const pending=deferred(),changed=vi.fn();const ops=new PropertyOperations(()=>pending.promise,vi.fn(),changed);ops.write('old-device',true,false);ops.reset();const before=changed.mock.calls.length;pending.resolve(done(true));await tick();expect(ops.get('old-device')).toBeUndefined();expect(changed.mock.calls.length).toBe(before);});
 it('allows independent properties to proceed and masks stale polling values',async()=>{const a=deferred(),b=deferred();const ops=new PropertyOperations(key=>key==='a'?a.promise:b.promise,vi.fn(),vi.fn());const poll=ops.version;ops.write('a',true,false);ops.write('b',true,false);a.resolve(done(true));await tick();expect(ops.display('a',false,poll).value).toBe(true);expect(ops.display('b',false,poll).value).toBe(true);b.resolve(done(true));await tick();expect(ops.pendingCount).toBe(0);});
});

it('shares one original deadline across an IPC delay and ignores late self echoes',async()=>{
 vi.useFakeTimers();
 const noop=vi.fn(),source=new PropertyOperations(async()=>({outcome:'submitOnly',message:''}),noop,()=>{});
 const other=new PropertyOperations(noop,noop,()=>{});
 try{
  source.write('brightness',20,null);await tick();
  const first=source.submission('brightness')!;
  source.write('brightness',80,null);await tick();
  await vi.advanceTimersByTimeAsync(4900);
  source.reflect('brightness',20,null,1,[],{...first,confirmationPolicy:'submitOnly'});
  expect(source.display('brightness',null).value).toBe(80);
  other.reflect('brightness',80,null,2,[],{...source.submission('brightness')!,confirmationPolicy:'submitOnly'});
  expect(other.get('brightness')?.createdAt).toBe(source.get('brightness')?.createdAt);
  await vi.advanceTimersByTimeAsync(25100);
  expect([source.pendingCount,other.pendingCount]).toEqual([0,0]);
  expect(noop).not.toHaveBeenCalled();
 }finally{source.reset();other.reset();vi.useRealTimers();}
});

it('keeps an accepted group target for the original deadline without polling or confirming a prediction',async()=>{
 vi.useFakeTimers();
 try{
  const read=vi.fn(),ops=new PropertyOperations(async()=>({outcome:'submitOnly',message:''}),read,()=>{});
  ops.write('brightness',80,null);await tick();
  ops.setActive(false);ops.setActive(true);ops.rejectReadback(new Set(['brightness']),Date.now(),k=>k);
  expect(ops.get('brightness')).toMatchObject({pending:true,confirmed:null,target:80});
  ops.observe('brightness',32);
  await vi.advanceTimersByTimeAsync(29999);
  expect(ops.display('brightness',32).value).toBe(80);
  await vi.advanceTimersByTimeAsync(1);
  expect(ops.get('brightness')).toMatchObject({pending:false,confirmed:32});
  ops.reflect('brightness',20,32,1,[],{confirmationPolicy:'submitOnly',expiresAt:Date.now()+1500});
  ops.resume(); await vi.advanceTimersByTimeAsync(1500);
  expect(ops.get('brightness')?.pending).toBe(false);
  ops.write('brightness',40,32);await tick();ops.observe('brightness',40);
  expect(ops.get('brightness')).toMatchObject({pending:false,confirmed:40});
  ops.reset();expect(read).not.toHaveBeenCalled();
 }finally{vi.useRealTimers();}
});
