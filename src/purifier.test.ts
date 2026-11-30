import {describe,it,expect} from 'vitest';
import {PurifierCommands,cupDraft,cupLabel,purifierReadings,type PurifierSnapshot} from './purifier';
import type {ControlResult,Device,DeviceContext,DevicePanel,Property} from './types';
const snapshot:PurifierSnapshot={status:'idle',tds:21,temperature:29,fault:0,cups:[{id:1,volumeMl:300},{id:2,volumeMl:1200}],cupSource:'[1,300],[2,1200]',cupError:null,canEditCups:true,editReason:null,filters:[]};
const context:DeviceContext={homeId:'fixture-home',generation:1,did:'fixture-purifier'};
const panel=():DevicePanel=>({did:context.did,model:'xiaomi.waterpuri.lx32',services:[],purifier:structuredClone(snapshot)});
const draft=()=>cupDraft(snapshot,0)!;
const reply=(verified:boolean):ControlResult=>({verified,message:verified?'确认':'待确认',panel:panel()});
describe('净水器详情读数',()=>{
 const device:Device={did:'purifier',name:'净水器',model:'xiaomi.waterpuri.lx40',online:true,roomId:'room',roomName:'厨房'};
 const tds:Property={siid:4,piid:2,name:'tds-out',description:'出水水质',format:'uint16',access:['read'],value:null,code:-704042011,lastReported:{value:19,updatedAt:1700000000,retrievedAt:1700000005}};
 const makePanel=(property:Property,service='tds-sensor'):DevicePanel=>({did:device.did,model:device.model,services:[
  {siid:property.siid,name:service,description:'',properties:[property],actions:[]},
 ]});
 it('shows the last report when the live request fails, and replaces it with a genuine live zero',()=>{
  expect(purifierReadings(device,makePanel(tds)).tdsReading).toEqual({value:19,source:'reported'});
  expect(purifierReadings(device,makePanel({...tds,code:0,value:0})).tdsReading).toEqual({value:0,source:'live'});
  expect(purifierReadings(device,makePanel(tds)).tds?.code).toBe(-704042011);
 });
 it('shows filter names and genuine zero, rejects invalid readings and preserves cloud provenance',()=>{
  const cartridge={...tds,name:'filter-life-level',unit:'percentage',value:0,code:0};
  const p=makePanel(cartridge,'filter');
  p.services[0].description='Composite Filter Service';
  p.services.push({...p.services[0],siid:5,description:'RO Filter Service',properties:[
   {...cartridge,siid:5,value:null,code:-1,lastReported:{value:56,updatedAt:1700000000,retrievedAt:1700000005},recentObservation:{value:82,expiresAt:Date.now()+30000}},
  ]});
  expect(purifierReadings(device,p).filters).toEqual([
   {siid:4,name:'复合滤芯',percent:0,source:'live'},{siid:5,name:'RO滤芯',percent:56,source:'reported'},
  ]);
  p.services[0].properties[0].value=101;
  expect(purifierReadings(device,p).filters[0].percent).toBeUndefined();
  expect(purifierReadings({...device,online:false},p).filters.every(f=>f.percent===undefined)).toBe(true);
 });
 it('accepts the verified purifier service variant and rejects missing, ambiguous and foreign readings',()=>{
  expect(purifierReadings(device,makePanel(tds,'water-purifier')).tdsReading.value).toBe(19);
  const p=makePanel(tds);
  p.services.push({...p.services[0],siid:5,properties:[{...tds,siid:5}]});
  expect(purifierReadings(device,p).tds).toBeUndefined();
  expect(purifierReadings(device,{...makePanel(tds),did:'different'}).tdsReading.source).toBe('missing');
  expect(purifierReadings(device,makePanel({...tds,code:0,value:10000})).tdsReading.source).toBe('missing');
 });
});
describe('净水器杯量草稿与确认',()=>{
 it('进入编辑只复制当前杯量，新增使用空闲编号，取消不修改源',()=>{const d=draft();d.cups[0].volumeMl=500;expect(snapshot.cups[0].volumeMl).toBe(300);expect(cupDraft(snapshot,2)?.cups.at(-1)).toEqual({id:3,volumeMl:800});expect(cupDraft({...snapshot,canEditCups:false},0)).toBeUndefined();expect([300,1200,20000,999000].map(cupLabel)).toEqual(['300ml','1.2L','20L','999L']);});
 it('提交期间双击与未确认重开不会重复发送',async()=>{let send=0,finish!:(r:ControlResult)=>void;const commands=new PurifierCommands({save:async()=>{send++;return new Promise(r=>finish=r);},read:async()=>panel()},()=>{},()=>{},()=>{});commands.bind(context,'account');const operation=commands.save(context,draft());await commands.save(context,draft());expect(send).toBe(1);finish(reply(false));expect(await operation).toBe(false);commands.bind({...context,generation:2},'account');await commands.save({...context,generation:2},draft());expect(send).toBe(1);expect(commands.blocked).toBe(true);expect(await commands.refresh({...context,generation:2})).toBe(true);expect(commands.blocked).toBe(false);});
 it('保存确认后使用回读页面，传输失败仅允许读取',async()=>{let accepted=0,failed=0;const commands=new PurifierCommands({save:async()=>reply(true),read:async()=>panel()},()=>{},()=>accepted++,()=>failed++);commands.bind(context,'account');expect(await commands.save(context,draft())).toBe(true);expect(accepted).toBe(1);expect(failed).toBe(0);expect(commands.blocked).toBe(false);const lost=new PurifierCommands({save:async()=>{throw {kind:'network',message:'超时'};},read:async()=>panel()},()=>{},()=>{},()=>failed++);lost.bind(context,'account');await lost.save(context,draft());expect(lost.blocked).toBe(true);expect(lost.message).toBe('超时');expect(failed).toBe(1);});
 it('换家庭或账号后的晚到结果不改变当前面板或登录状态',async()=>{let finish!:(r:ControlResult)=>void,accepted=0;const commands=new PurifierCommands({save:()=>new Promise(r=>finish=r),read:async()=>panel()},()=>{},()=>accepted++,()=>{});commands.bind(context,'a');const operation=commands.save(context,draft());commands.bind({...context,generation:2,homeId:'other'},'b');finish(reply(true));expect(await operation).toBe(false);expect(accepted).toBe(0);});
 it('缺失、错误标识及无效杯量回读均不能解除未确认状态',async()=>{let current=panel();const commands=new PurifierCommands({save:async()=>reply(false),read:async()=>current},()=>{},()=>{},()=>{});commands.bind(context,'a');await commands.save(context,draft());current={...panel(),did:'wrong'};expect(await commands.refresh(context)).toBe(false);current={...panel(),purifier:{...snapshot,cupSource:null,cups:[]}};expect(await commands.refresh(context)).toBe(false);expect(commands.blocked).toBe(true);});
 it('即使返回确认标记，旧的杯量回读也不能作为保存成功',async()=>{const commands=new PurifierCommands({save:async()=>reply(true),read:async()=>panel()},()=>{},()=>{},()=>{});commands.bind(context,'a');const d=draft();d.cups[0].volumeMl=500;expect(await commands.save(context,d)).toBe(false);expect(commands.blocked).toBe(true);expect(commands.message).toContain('不一致');});
});
