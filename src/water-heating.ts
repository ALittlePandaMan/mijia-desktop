import {capabilityCategory,validChoices,validRange} from './device-capabilities';
import {detailProperty,detailPropertyAt,detailServices} from './appliance-details';
import type {DevicePanel,Json,Property} from './types';

export type WaterHeatingCategory='kettle'|'health-pot'|'water-dispenser'|'teabar';

const numeric=(p:Property)=>/^(u?int(8|16|32|64)|float|double)$/.test(p.format);
export function waterTemperature(p:Property|undefined):Property|undefined {
  if(p&&numeric(p)&&p.unit==='celsius')return p;
}

export function powerSwitchBinding(p:Property|undefined):{property:Property;values?:readonly [Json,Json]}|undefined {
  if(!p?.access.includes('write'))return;
  if(p.format==='bool'&&!p.valueList&&!p.valueRange)return {property:p};
  if(!validChoices(p)||p.valueList?.length!==2)return;
  const find=(pattern:RegExp)=>p.valueList?.find(option=>pattern.test(option.description.trim())||pattern.test(option.localizedDescription?.trim()??''));
  const off=find(/^(off|close|power[ -]?off|关|关闭|关机)$/i),on=find(/^(on|open|power[ -]?on|开|开启|开机)$/i);
  if(off&&on&&off.value!==on.value)return {property:p,values:[off.value,on.value]};
}

export function waterHeatingBindings(panel:DevicePanel|undefined,category:WaterHeatingCategory) {
  const services=capabilityCategory(panel?.specType)===category?detailServices(panel):[];
  const primary=services.filter(s=>s.name===category);
  const service=primary.length===1?primary[0]:undefined;
  const get=(name:string)=>service&&detailProperty(service,name);
  const healthPot=category==='health-pot';
  const target=healthPot?undefined:waterTemperature(get(category==='teabar'?'boiling-point':'target-temperature'));
  if(category==='water-dispenser')return {target};
  let warm=waterTemperature(get('keep-warm-temperature'));
  const kettle=category==='kettle';
  const spec=panel?.specType??'';
  const known=(model:string,versions:string[])=>panel?.model==='xiaomi.kettle.'+model&&versions.some(v=>spec==='urn:miot-spec-v2:device:kettle:0000A009:xiaomi-'+model+':'+v);
  if(kettle&&service?.siid===2&&!warm){
    const id=known('mek01',['1','2'])||known('mek02',['1'])?8:known('mek21',['1','2','3'])?29:undefined;
    const exact=id&&detailPropertyAt(service,id,'keep-warm-temperature');
    if(exact&&exact.access.includes('read'))warm=waterTemperature(exact);
  }
  const auto=get('auto-keep-warm');
  const on=get('on');
  const power=powerSwitchBinding(on);
  const remoteId=panel?.model==='xiaomi.kettle.mek101'?9:known('mek21',['3','4'])?8:undefined;
  const remote=services.filter(s=>s.name==='recommended-standard'&&s.siid===remoteId);
  const guards=services.flatMap(s=>s.properties.filter(p=>s===service&&['fault','status'].includes(p.name)||p.name==='remote-controllable'));
  const status=get('status');
  const powerOff=service?.siid===2&&status?.piid===1&&on?.code===0&&on.format==='bool'&&on.value===false&&(
    known('mek02',['1'])&&on.piid===19&&status.value===0||
    known('mek21',['1','2','3','4'])&&on.piid===23&&status.value===10);
  const checkGuards=(operation:'settings'|'power'|'cancel')=>{
    if(panel?.model.startsWith('xiaomi.kettle.mek')&&(!status||!get('fault')))return true;
    if(remoteId!==undefined&&(!remote[0]||detailPropertyAt(remote[0],1,'remote-controllable')?.format!=='bool'))return true;
    if(new Set(guards.map(p=>p.name)).size!==guards.length)return true;
    return guards.some(p=>{
      if(p.code!==0||p.unsupportedReason||!p.access.includes('read'))return true;
      if(p.name==='remote-controllable')return p.value!==true;
      if(p.name==='fault')return p.value!==0&&p.value!==false;
      const choice=p.valueList?.find(o=>o.value===p.value);
      if(!choice)return true;
      if(operation==='cancel')return p.value!==2||!/^heating$/i.test(choice.description);
      if(/^(power off|off)$/i.test(choice.description))return operation!=='power'||!powerOff;
      return !/^(standby|heat finished|idle|keep warm|keeping warm|ready)$/i.test(choice.description);
    });
  };
  const locked=kettle&&checkGuards('settings');
  const powerLocked=kettle&&checkGuards('power');
  const stopId=known('mek01',['1','2'])||known('mek02',['1'])?2:known('mek21',['1','2','3','4'])?1:undefined;
  const stops=service?.actions.filter(a=>a.aiid===stopId||a.name==='cancel-cooking');
  const stop=stops?.length===1?stops[0]:undefined;
  const cancel=kettle&&stopId&&service?.siid===2&&stop?.siid===2&&stop.aiid===stopId&&stop.name==='cancel-cooking'&&
    !stop.in.length&&!stop.out.length&&!stop.unsupportedReason&&!checkGuards('cancel')?stop:undefined;
  const mode=healthPot?get(panel?.model==='xiaomi.health_pot.p1pro'?'cook-mode':'mode')??get('cook-mode')
    :category==='teabar'?get('cook-mode'):kettle?get('mode'):undefined;
  if(healthPot&&panel?.model==='viomi.health_pot.c2'){
    const custom=services.filter(s=>s.name==='custom-keep-warm');
    if(custom.length===1)warm??=waterTemperature(detailProperty(custom[0],'keep-warm'));
  }
  return {power:kettle&&power?.values?undefined:power,powerLocked,target:kettle&&known('mek21',['4'])?undefined:target,warm,locked,cancel,
    automatic:kettle&&auto?.format==='bool'&&auto.access.includes('write')?auto:undefined,
    mode:mode&&validChoices(mode)&&(healthPot||mode.access.includes('write'))?mode:undefined};
}

export function adjustableWaterTemperature(property:Property):boolean {
  return property.access.includes('write')&&(validRange(property)||
    validChoices(property)&&property.valueList!.every(option=>typeof option.value==='number'));
}
