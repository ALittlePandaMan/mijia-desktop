import type {DevicePanel,Property} from './types';
export interface SwitchPolicy {label?:string;reason?:string}
/** Same-service read dependency. Do not infer modes from room/device names. */
export function switchPolicy(panel:DevicePanel|undefined,on:Property|undefined):SwitchPolicy {
 const service=panel?.services.find(s=>s.name==='switch'&&s.siid===on?.siid);
 const mode=service?.properties.find(p=>p.name==='mode'&&p.access.includes('read'));
 if(panel?.model==='giot.switch.v6oodm'){
  const liveOff=(siid:number,piid:number,name:string)=>{
   const p=panel.services.find(s=>s.siid===siid)?.properties.find(p=>p.piid===piid&&p.name===name);
   return p?.format==='bool'&&p.code===0&&p.value===false;
  };
  const ordinary=panel.specType==='urn:miot-spec-v2:device:switch:0000A003:giot-v6oodm:1:0000D00D'&&
   on?.siid===2&&on.piid===1&&mode?.piid===5&&mode.code===0&&mode.value===0&&
   mode.valueList?.some(c=>c.value===0&&c.description==='Ordinary');
  return ordinary&&liveOff(3,1,'inching-switch')&&liveOff(5,1,'switch')&&liveOff(5,2,'flexswitch-status')
   ?{}:{reason:'无法确认普通开关模式。'};
 }
 if(!mode)return {};
 if(mode.code!==0||mode.value==null)return {reason:'开关模式未读取，暂不能操作此按键。'};
 const name=mode.valueList?.find(c=>c.value===mode.value)?.description.toLowerCase().replace(/[\s_-]/g,'');
 const label=panel?.model==='yeelink.switch.ylsw6'&&mode.value===2&&name==='wireless'?'灵动开关'
  :name==='wireless'||name==='wirelessswitch'?'无线开关'
  :name==='flex'||name==='flexswitch'||name==='atom'||name==='atomswitch'?'灵动开关'
  :name==='scene'||name==='sceneswitch'?'场景开关'
  :undefined;
 if(label)return {label,reason:`此按键已转为${label}，不能切断供电。`};
 const normalChoices=mode.valueList?.filter(c=>{
  const normalized=c.description.toLowerCase().replace(/[\s_-]/g,'');
  return normalized==='wiredandwireless'||normalized==='wiredswitch'||normalized==='normal';
 });
 return normalChoices?.length===1&&normalChoices[0].value===mode.value?{}:{reason:'无法确认开关模式，暂不能操作此按键。'};
}
