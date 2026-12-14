import {afterEach,describe,it,expect,vi} from 'vitest';
import {fryerModes,fryerMode,fryerDraft,fryerRange,fryerRemaining,fryerFinish,fryerClock,fryerReservationProblem,fryerSettingsProblem,projectFryer,fryerMatches,anchorFryerClock,FryerState,type FryerSnapshot,type FryerChange} from './fryer';
import {cookingCommandAllowed,cookingPanel} from './cooking';
import steamSpec from './fixtures/fryer-steam-spec.json';
import originalSteamSpec from './fixtures/fryer-st701-v1-spec.json';
import type {DevicePanel,Json} from './types';

it.each([originalSteamSpec,steamSpec])('validates start and scheduled recipes with live guards on $type',spec=>{
 const value:Record<string,Json>={'2:2':0,'2:3':0,'2:4':0,'2:5':15,'2:7':80,'9:9':false,'9:17':true,'10:1':true};
 const name=(type:string)=>type.split(':')[3];
 const panel:DevicePanel={did:'fixture',model:'xiaomi.fryer.st701',specType:spec.type,services:spec.services.map(s=>({
   siid:s.iid,name:name(s.type),description:s.description,
   properties:s.properties.map(p=>({siid:s.iid,piid:p.iid,name:name(p.type),description:'description' in p?p.description:name(p.type),format:p.format,access:p.access,
     unit:'unit' in p?p.unit:undefined,valueRange:'value-range' in p?p['value-range']:undefined,
     valueList:'value-list' in p?p['value-list']:undefined,value:value[`${s.iid}:${p.iid}`],code:0})),
   actions:(s.actions??[]).map(a=>({siid:s.iid,aiid:a.iid,name:name(a.type),description:a.description,in:a.in,out:a.out})),
 }))};
 const state=cookingPanel(panel)!;
 const recipe=state.fryerRecipe!(2)!;
 expect(state.phase).toBe('ready');
 expect(recipe.settings).toEqual({minutes:17,temperature:200,keepWarm:true});
 const start=recipe.command(recipe.settings,0)!;
 const reserve=recipe.command(recipe.settings,45)!;
 expect(start.inputs).toEqual([17,200,'M2',true,0,500,0,0]);
 expect(reserve.kind).toBe('reserve');
 expect(cookingCommandAllowed(panel,start)).toBe(true);
 expect(cookingCommandAllowed(panel,reserve)).toBe(true);
 expect(cookingCommandAllowed(panel,{...start,inputs:[17,80,'M2',true,0,500,0,0]})).toBe(false);
 const steak=state.fryerRecipe!(5)!;
 for(const delay of [0,60]){
  const request=steak.command(steak.settings,delay)!;
  expect(request.inputs).toEqual([10,230,'M5',true,delay,500,1,0]);
  expect(cookingCommandAllowed(panel,request)).toBe(true);
 }
 const fields=panel.services.flatMap(s=>s.properties);
 const shrimp=state.fryerRecipe!(7)!;
 expect(shrimp.settings).toEqual({minutes:10,temperature:200,keepWarm:true});
 const guarded=fields.filter(p=>['fault','pot-switch',spec===originalSteamSpec?'authorized-switch':'remote-controllable'].includes(p.name));
 expect(guarded).toHaveLength(3);
 for(const p of guarded){
  p.code=-704083036;
  p.lastReported={value:p.value!,updatedAt:1,retrievedAt:2};
 }
 const unread=cookingPanel(panel)!.fryerRecipe!(7)!;
 for(const delay of [0,45]){
  expect(unread.canRecheck(shrimp.settings,delay)).toBe(true);
  expect(unread.command(shrimp.settings,delay)).toBeUndefined();
  expect(cookingCommandAllowed(panel,shrimp.command(shrimp.settings,delay)!)).toBe(false);
 }
 expect(unread.canRecheck(shrimp.settings,10)).toBe(false);
 expect(unread.canRecheck({...shrimp.settings,temperature:300},0)).toBe(false);
 for(const p of guarded)p.code=0;
 const status=fields.find(p=>p.name==='status')!;
 for(const code of [-704002000,-704083036,-704220043,-1,0]){
  status.code=code;status.value=undefined;
  status.lastReported={value:0,updatedAt:1,retrievedAt:2};
  const retry=cookingPanel(panel)!.fryerRecipe!(7)!;
  for(const delay of [0,45]){
   expect(retry.canRecheck(shrimp.settings,delay)).toBe(true);
   expect(retry.command(shrimp.settings,delay)).toBeUndefined();
  }
 }
 status.code=-704010000;
 expect(cookingPanel(panel)!.fryerRecipe!(7)!.canRecheck(shrimp.settings,0)).toBe(false);
 status.code=0;
 for(const value of [4,9,12,123]){
  status.value=value;
  const blocked=cookingPanel(panel)!.fryerRecipe!(7)!;
  expect(blocked.canRecheck(shrimp.settings,0)).toBe(false);
  expect(blocked.command(shrimp.settings,0)).toBeUndefined();
 }
 status.value=0;
 for(const delay of [0,45]){
  const refreshed=cookingPanel(panel)!.fryerRecipe!(7)!;
  expect(refreshed.command(shrimp.settings,delay)?.inputs).toEqual([10,200,'M7',true,delay,500,1,0]);
 }
 for(const key of ['fault','pot-switch',spec===originalSteamSpec?'authorized-switch':'remote-controllable']){
  const guard=fields.find(p=>p.name===key)!;
  const saved=guard.value;
  guard.code=-704083036;
  expect(cookingCommandAllowed(panel,start)).toBe(false);
  expect(cookingCommandAllowed(panel,reserve)).toBe(false);
  guard.code=0;
  guard.value=key==='fault'?1:!saved;
  expect(cookingCommandAllowed(panel,start)).toBe(false);
  expect(cookingPanel(panel)!.fryerRecipe!(7)!.canRecheck(shrimp.settings,0)).toBe(false);
  guard.code=-704010000;
  expect(cookingPanel(panel)!.fryerRecipe!(7)!.canRecheck(shrimp.settings,0)).toBe(false);
  guard.code=0;
  guard.value=saved;
 }
});
const now=new Date(2026,10,7,0,7).getTime()/1000;
const report=(patch:Partial<FryerSnapshot>={}):FryerSnapshot=>({did:'fixture',model:'xiaomi.fryer.maf16',revision:'original',fetchedAt:now,status:4,fault:0,mode:0,minutes:15,temperature:180,leftMinutes:15,autoKeepWarm:true,keepWarm:true,recipeId:'M0',reservationMinutes:0,...patch});
afterEach(()=>vi.useRealTimers());
describe('maf16 cooking clock and mode constraints',()=>{
 it('retains all thirteen modes with the referenced first page',()=>{expect(fryerModes.slice(0,6).map(m=>m.label)).toEqual(['手动模式','披萨','冷冻薯条','鸡翅','蜜薯','蛋挞']);expect(new Set(fryerModes.map(m=>m.mode)).size).toBe(13);});
 for(const m of fryerModes)it(`keeps verified ${m.recipeId} defaults inside model ranges`,()=>{expect(fryerSettingsProblem(fryerDraft(m,report()))).toBeUndefined();expect(fryerRange(m,m.temperature).temperature[2]).toBe(5);});
 it('changes total 15→16 by exactly one minute, including after elapsed time',()=>{const r=report(),updated=projectFryer(r,{operation:'adjust',minutes:16,temperature:180,keepWarm:true});expect(fryerFinish(updated,now+300)).toBe(now+960);expect(fryerFinish(r,now+300)).toBe(now+900);expect(fryerRemaining(updated,now+300)).toBe(660);});
 it('shows 00:22→00:23 in the user example',()=>{expect(fryerClock(fryerFinish(report(),now)!,now)).toBe('00:22');expect(fryerClock(fryerFinish(projectFryer(report(),{operation:'adjust',minutes:16,temperature:180,keepWarm:true}),now)!,now)).toBe('00:23');});
 it('does not add the duration delta twice after confirmed readback',()=>{const c:FryerChange={operation:'adjust',minutes:16,temperature:180,keepWarm:true};const r=report({minutes:16,leftMinutes:11,fetchedAt:now+300});expect(projectFryer(r,c).leftMinutes).toBe(11);expect(fryerFinish(projectFryer(r,c),now+330)).toBe(now+960);});
 it('temperature changes preserve finish and the real report',()=>{const r=report(),before=JSON.stringify(r);expect(fryerFinish(projectFryer(r,{operation:'adjust',minutes:15,temperature:185,keepWarm:true}),now)).toBe(now+900);expect(JSON.stringify(r)).toBe(before);});
 it('does not drift the clock when minute-only readings stay unchanged between polls',()=>{let r=anchorFryerClock(undefined,report());for(let seconds=5;seconds<=70;seconds+=5){r=anchorFryerClock(r,report({fetchedAt:now+seconds,leftMinutes:seconds>=60?14:15}));expect(fryerFinish(r,now+seconds)).toBe(now+900);}const adjusted=anchorFryerClock(r,report({fetchedAt:now+75,minutes:16,leftMinutes:15}));expect(fryerFinish(adjusted,now+75)).toBe(now+960);});
 it('adopts materially changed external remaining time instead of preserving a stale estimate',()=>{const old=anchorFryerClock(undefined,report());const r=anchorFryerClock(old,report({fetchedAt:now+30,leftMinutes:5}));expect(fryerFinish(r,now+30)).toBe(now+330);});
 it('computes latest target directly against baseline for repeated changes',()=>{let r=report();for(const minutes of[16,18,17,16])r=projectFryer(r,{operation:'adjust',minutes,temperature:180,keepWarm:true});expect(fryerFinish(r,now)).toBe(now+960);});
 it('freezes paused remaining time and recalculates after resume',()=>{vi.setSystemTime((now+300)*1000);const paused=projectFryer(report(),{operation:'pause'});expect(fryerRemaining(paused,now+900)).toBe(600);expect(fryerFinish(paused,now+900)).toBeUndefined();vi.setSystemTime((now+900)*1000);expect(fryerFinish(projectFryer(paused,{operation:'resume'}),now+900)).toBe(now+1500);});
 it('applies low temperature duration and mode-specific restrictions',()=>{expect(fryerRange(fryerMode(0)!,75).minutes[1]).toBe(1440);expect(fryerRange(fryerMode(0)!,80).minutes[1]).toBe(60);expect(fryerMode(10)?.reservation).toBe(false);expect(fryerMode(11)?.keepWarm).toBe(false);expect(fryerSettingsProblem({mode:0,minutes:61,temperature:180,keepWarm:false})).toBeDefined();});
 it('rejects shortening to an already elapsed total',()=>{expect(fryerSettingsProblem({mode:0,minutes:5,temperature:180,keepWarm:true},report({leftMinutes:10}),now)).toBeDefined();});
 it('treats reservation as completion time within 24 hours',()=>{expect(fryerReservationProblem(now+900,15,now)).toBeUndefined();expect(fryerReservationProblem(now+899,15,now)).toBeDefined();expect(fryerReservationProblem(now+86401,15,now)).toBeDefined();const r=report({status:3,reservationMinutes:45});expect(fryerFinish(r,now)).toBe(now+3600);});
 it('uses tomorrow only across the local day boundary',()=>{const start=new Date(2026,10,7,23,58).getTime()/1000;expect(fryerClock(start+300,start)).toBe('明天 00:03');});
 it('zero remaining does not claim the device completed',()=>{const r=report({leftMinutes:1});expect(fryerRemaining(r,now+90)).toBe(0);expect(r.status).toBe(4);expect(fryerMatches(r,{operation:'stop'})).toBe(false);});
});
describe('fryer ordered reports',()=>{
 it('coalesces queued edits and keeps the latest total visible over an older reply',async()=>{
  vi.useFakeTimers();vi.setSystemTime(now*1000);let actual=report(),release!:()=>void;const sent:number[]=[];
  const state=new FryerState({read:async()=>actual,change:async(_c,_b,c)=>{if(c.operation!=='adjust')throw Error('wrong command');sent.push(c.minutes);if(sent.length===1)await new Promise<void>(resolve=>release=resolve);actual=projectFryer(actual,c);return{report:actual,confirmed:true};}},()=>{},()=>{});
  state.bind({homeId:'home',generation:1,did:'fixture'},'scope');await state.read();void state.change({operation:'adjust',minutes:16,temperature:180,keepWarm:true});await vi.advanceTimersByTimeAsync(0);void state.change({operation:'adjust',minutes:18,temperature:180,keepWarm:true});void state.change({operation:'adjust',minutes:17,temperature:180,keepWarm:true});expect(state.report?.minutes).toBe(17);expect(fryerFinish(state.report!,now)).toBe(now+1020);release();await vi.advanceTimersByTimeAsync(1);expect(sent).toEqual([16,17]);expect(state.report?.minutes).toBe(17);state.close();
 });
 it('does not confirm an early cook start for a future reservation',()=>{const c:FryerChange={operation:'start',mode:0,minutes:15,temperature:180,keepWarm:true,finishAt:now+3600};expect(fryerMatches(report(),c)).toBe(false);expect(fryerMatches(report({status:3,reservationMinutes:45}),c)).toBe(true);});
 it('sends an uncertain start once and verifies only through reads',async()=>{vi.useFakeTimers();vi.setSystemTime(now*1000);const send=vi.fn(async()=>{throw{kind:'network',message:'timeout'};}),state=new FryerState({read:async()=>report({status:1}),change:send},()=>{},()=>{});state.bind({homeId:'home',generation:1,did:'fixture'},'scope');await state.read();void state.change({operation:'start',mode:0,minutes:15,temperature:180,keepWarm:true,finishAt:null});await vi.advanceTimersByTimeAsync(25000);expect(send).toHaveBeenCalledTimes(1);state.close();});
 it('does not retain reports across account or household changes',async()=>{vi.useFakeTimers();const state=new FryerState({read:async c=>report({did:c.did}),change:async()=>{throw Error('unused');}},()=>{},()=>{});state.bind({homeId:'home',generation:1,did:'fixture'},'one');await state.read();expect(state.report).toBeDefined();state.bind({homeId:'other',generation:2,did:'second'},'two');expect(state.report).toBeUndefined();await state.read();expect(state.report?.did).toBe('second');state.close();});
});
