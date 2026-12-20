import {capabilityCategory,validChoices,validRange} from './device-capabilities';
import {detailProperty,detailPropertyAt,detailServices} from './appliance-details';
import type {DevicePanel,Json,Property,Service} from './types';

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

const heatInputs=[17,5,7,8,10,12,13,14];
const waterTypes=['自来水','纯净水','凉白开'];

// Reuse the current program only. An opaque mode ID does not identify a recipe name.
function currentProgram(service:Service,lock:Property|undefined) {
  const matches=service.actions.filter(a=>a.aiid===1||a.name==='start-cook');
  const action=matches[0];
  if(matches.length!==1||action.siid!==2||action.aiid!==1||action.name!=='start-cook'||action.unsupportedReason||
    action.out.length||action.in.join(',')!==heatInputs.join(','))return;
  const read=(piid:number,name:string,format:string)=>{
    const p=detailPropertyAt(service,piid,name);
    if(p?.code===0&&!p.pending&&p.format===format&&p.access.includes('read'))return p;
  };
  const temperature=(id:number,name:string,min:number,max:number)=>{
    const p=read(id,name,'uint16');
    if(p?.unit==='celsius'&&p.valueRange?.join(',')===[min,max,1].join(',')&&
      typeof p.value==='number'&&Number.isInteger(p.value)&&p.value>=min&&p.value<=max)return p.value;
  };
  const mode=read(3,'mode','uint8');
  const water=mode?.value;
  const status=read(1,'status','uint8');
  const id=read(17,'mode-id','string')?.value;
  if(typeof id!=='string'||!/^[a-zA-Z0-9_-]{1,64}$/.test(id)||typeof water!=='number'||
    !Number.isInteger(water)||water<1||water>3||
    mode?.valueList?.find(c=>c.value===water)?.description.toLowerCase()!==['tap water','purified water','cooled boiled water'][water-1]||
    status?.value!==1||status.valueList?.find(c=>c.value===1)?.description.toLowerCase()!=='standby'||
    read(4,'fault','uint8')?.value!==0||temperature(6,'temperature',0,100)===undefined||
    !lock||lock.siid!==4||lock.piid!==2||lock.pending||lock.format!=='bool'||lock.code!==0||lock.value!==false)return;
  const target=temperature(5,'target-temperature',1,100);
  const args=[id,target,read(7,'auto-keep-warm','bool')?.value,temperature(8,'keep-warm-temperature',40,95),
    read(10,'dechlorination','bool')?.value,read(12,'rapid-cooling','bool')?.value,
    temperature(13,'keep-warm-temperature',40,90),temperature(14,'keep-warm-temperature',40,90)];
  if(args.some((v,i)=>[2,4,5].includes(i)?typeof v!=='boolean':v==null))return;
  return {action,inputs:args as Json[],water,label:waterTypes[water-1]+' · '+target+'℃'};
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
  const lockServices=services.filter(s=>s.name==='physical-controls-locked');
  const lock=lockServices.length===1?detailProperty(lockServices[0],'current-physical-control-lock'):undefined;
  const guards=services.flatMap(s=>s.properties.filter(p=>s===service&&['fault','status'].includes(p.name)||p.name==='remote-controllable'||s.name==='physical-controls-locked'&&['current-physical-control-lock','physical-controls-locked'].includes(p.name)));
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
      if(p.name==='current-physical-control-lock'||p.name==='physical-controls-locked')
        return p.format!=='bool'||typeof p.value!=='boolean'||operation!=='cancel'&&p.value;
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
  const mek01=kettle&&known('mek01',['1','2'])&&service?.siid===2;
  const program=mek01&&!locked&&service?currentProgram(service,lock):undefined;
  return {program,lock:kettle?lock:undefined,status:kettle?status:undefined,
    current:kettle?waterTemperature(get('temperature')):undefined,
    waterMode:mek01||known('mek02',['1']),power:kettle&&power?.values?undefined:power,powerLocked,target:kettle&&known('mek21',['4'])?undefined:target,warm,locked,cancel,
    automatic:kettle&&auto?.format==='bool'&&auto.access.includes('write')?auto:undefined,
    mode:mode&&validChoices(mode)&&(healthPot||mode.access.includes('write'))?mode:undefined};
}

export function adjustableWaterTemperature(property:Property):boolean {
  return property.access.includes('write')&&(validRange(property)||
    validChoices(property)&&property.valueList!.every(option=>typeof option.value==='number'));
}
