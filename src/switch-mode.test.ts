import {expect,it} from 'vitest';
import {switchPolicy} from './switch-mode';
import type {DevicePanel,Property} from './types';
const on:Property={siid:7,piid:4,name:'on',description:'',format:'bool',access:['read','write'],value:true,code:0};
function panel(value:number|null,code=0):DevicePanel{return {did:'fixture',model:'yeelink.switch.ylsw6',services:[{siid:7,name:'switch',description:'',actions:[],properties:[on,{...on,piid:9,name:'mode',format:'uint8',value,code,valueList:[{value:0,description:'Wired And Wireless'},... [1,2,3].map(value=>({value,description:'Wireless'}))]}]}]}}
it('labels every wireless variant and prevents toggling, including paused-power-on flex',()=>{
 for(const [value,label] of [[1,'无线开关'],[2,'灵动开关'],[3,'无线开关']] as const){const p=switchPolicy(panel(value),on);expect(p.label).toBe(label);expect(p.reason).toContain('不能切断供电')}
 expect(switchPolicy(panel(0),on)).toEqual({});
});
it('requires the current successful same-channel mode read, never a reported record',()=>{
 for(const p of [panel(null),panel(0,-1),panel(99)]){p.services[0].properties[1].lastReported={value:0,updatedAt:1,retrievedAt:1};expect(switchPolicy(p,on).reason).toBeTruthy()}
 const p=panel(1);p.services.unshift({...p.services[0],siid:6,properties:[{...on,siid:6}]});expect(switchPolicy(p,{...on,siid:6})).toEqual({});
});
it('does not call another brand mode 2 flex without evidence',()=>{const p=panel(2);p.model='other.switch.model';expect(switchPolicy(p,on).label).toBe('无线开关')});
it('allows verified Wired Switch mode on bean.switch.bl04 while blocking wireless, flex, scene and unknown modes',()=>{
 const bl04On:Property={siid:2,piid:1,name:'on',description:'',format:'bool',access:['read','write','notify'],value:false,code:0};
 const bl04=(value:number|null,code=0):DevicePanel=>({did:'fixture',model:'bean.switch.bl04',services:[{siid:2,name:'switch',description:'',actions:[],properties:[bl04On,{...bl04On,piid:2,name:'mode',format:'uint8',value,code,valueList:[{value:0,description:'Wired Switch'},{value:1,description:'Wireless Switch'},{value:2,description:'Flex Switch'},{value:3,description:'Scene Switch'}]}]}]});
 expect(switchPolicy(bl04(0),bl04On)).toEqual({});
 for(const [value,label] of [[1,'无线开关'],[2,'灵动开关'],[3,'场景开关']] as const){
  const policy=switchPolicy(bl04(value),bl04On);
  expect(policy.label).toBe(label);
  expect(policy.reason).toContain('不能切断供电');
 }
 for(const bad of [bl04(null),bl04(0,-1),bl04(9)])expect(switchPolicy(bad,bl04On).reason).toBeTruthy();
 const ambiguous:DevicePanel={did:'fixture',model:'bean.switch.bl04',services:[{siid:2,name:'switch',description:'',actions:[],properties:[bl04On,{...bl04On,piid:2,name:'mode',format:'uint8',value:0,code:0,valueList:[{value:0,description:'Wired Switch'},{value:1,description:'Wired And Wireless'}]}]}]};
 expect(switchPolicy(ambiguous,bl04On).reason).toBeTruthy();
});
it('allows verified Normal mode on babai.switch.304ml while blocking wireless, atom, scene and unknown modes',()=>{
 const babaiOn:Property={siid:2,piid:1,name:'on',description:'Switch Status',format:'bool',access:['read','write','notify'],value:false,code:0};
 const babai=(value:number|null,code=0):DevicePanel=>({did:'fixture',model:'babai.switch.304ml',services:[{siid:2,name:'switch',description:'Left Switch Service',actions:[],properties:[babaiOn,{...babaiOn,piid:2,name:'mode',format:'uint8',value,code,valueList:[{value:0,description:'Normal'},{value:1,description:'Wireless'},{value:2,description:'Atom'},{value:3,description:'Scene'}]}]}]});
 expect(switchPolicy(babai(0),babaiOn)).toEqual({});
 for(const [value,label] of [[1,'无线开关'],[2,'灵动开关'],[3,'场景开关']] as const){
  const policy=switchPolicy(babai(value),babaiOn);
  expect(policy.label).toBe(label);
  expect(policy.reason).toContain('不能切断供电');
 }
 for(const bad of [babai(null),babai(0,-1),babai(9)])expect(switchPolicy(bad,babaiOn).reason).toBeTruthy();
 const ambiguous:DevicePanel={did:'fixture',model:'babai.switch.304ml',services:[{siid:2,name:'switch',description:'',actions:[],properties:[babaiOn,{...babaiOn,piid:2,name:'mode',format:'uint8',value:0,code:0,valueList:[{value:0,description:'Normal'},{value:1,description:'Wired Switch'}]}]}]};
 expect(switchPolicy(ambiguous,babaiOn).reason).toBeTruthy();
});
