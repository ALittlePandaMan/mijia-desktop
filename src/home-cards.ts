import type {Device,HomeCardEntry,HomeCardIntent,HomeCardStatus,HomeCardStatusField,Json} from './types';
import {readOnlyCategory} from './device-capabilities';
import {batteryOnlyCleaner,cleanerBatteryCaption} from './cleaner-battery';
import {routerSpeedReading} from './router';
import {missingReadingText} from './logic';

export type CardCaption = string | {room:string; primary:string; extra:string};

function routerCaption(room:string, fields:NonNullable<HomeCardStatus['fields']>):CardCaption {
  const read = (key:'count'|'download'|'upload') => fields.find(f=>f.visible && f.live && f.format.routerMetric===key);
  const count = read('count')?.value;
  const connected = typeof count==='number' && Number.isInteger(count) && count>=0 && count<=65535
    ? '连接 '+count+' 台' : '';
  const rates:string[] = [];
  for (const key of ['download','upload'] as const) {
    const field = read(key);
    if (!field || typeof field.value!=='number') continue;
    const {value,unit} = routerSpeedReading({value:field.value,unit:field.format.unit});
    if (unit) rates.push((key==='download'?'↓':'↑')+value+' '+unit.replace('/S','/s'));
  }
  const primary = connected || rates.shift() || missingReadingText;
  return {room,primary,extra:rates.join('  ')};
}

export function cardCaption(device:Device,room:string,statuses:HomeCardStatus[]=[],projected?:string):CardCaption {
  const observed=statuses.find(status=>status.did===device.did);
  if(device.online && observed?.fields?.some(f=>f.format.routerMetric)) return routerCaption(room,observed.fields);
  if(device.online && device.model==='njcuk.enstor.ap01' && observed?.fields?.length) {
    const power=observed.fields.find(f=>f.id==='4:16' && f.visible && f.live && f.format.unit==='W');
    const text=typeof power?.value==='number' && power.text ? power.text : '总功率 '+missingReadingText;
    return [room,text].filter(Boolean).join(' | ');
  }
  if(batteryOnlyCleaner(device)){
    const battery=observed?.fields?.find(field=>field.live&&field.format.label==='电量'&&field.format.unit==='%');
    return [room,device.online?cleanerBatteryCaption(battery?.value):'离线'].filter(Boolean).join(' | ');
  }
  let status=device.online?(projected??observed?.text)?.trim():'离线';
  // A pre-update cached caption may still contain the old relay-mode summary.
  // Suppress only that obsolete switch caption until actual on/off reads arrive.
  if((device.specType?.split(':')[3]==='switch'||/\.switch\./.test(device.model))&&/^(?:无线开关|灵动开关)/.test(status??''))status=undefined;
  if((device.specType?.split(':')[3]==='switch'||/\.switch\./.test(device.model))&&/^[开关]{2,}$/.test(status??''))status=[...status!].join(' ');
  return [room,status].filter(Boolean).join(' | ');
}

/** Online is connectivity, never power. Unknown readings remain unselected. */
export function cardIntent(card:HomeCardEntry):HomeCardIntent {
  return card.kind==='power'?(card.selected?'off':'on'):card.action;
}
export function cardReportedIntent(card:HomeCardEntry):Json {
  return card.kind==='power'&&card.selected!==null?(card.selected?'on':'off'):null;
}
export function cardDisplay(card:HomeCardEntry,device:Device,value:Json|undefined,pending=false):HomeCardEntry {
  const selected=card.kind==='power'?(value==='on'?true:value==='off'?false:null):pending&&['open','close'].includes(String(value))?value==='open':card.selected;
  const visible=card.visible&&device.online&&!device.sharedReadOnly&&!readOnlyCategory(device.specType),enabled=card.enabled&&visible;
  return {...card,selected,visible,enabled,highlight:visible&&enabled&&card.kind==='power'&&selected===true,
    action:card.kind==='curtain'&&pending&&['open','close'].includes(String(value))?'pause':card.action};
}
export function cardActive(card:HomeCardEntry|undefined,device:Device):boolean {
  return !!card&&device.online&&!batteryOnlyCleaner(device)&&card.highlight;
}

function numeric(field:HomeCardStatusField|undefined,min:number,max:number):number|undefined{
  const value=field?.value;
  return typeof value==='number'&&Number.isFinite(value)&&value>=min&&value<=max?value:undefined;
}
const endedState=/预约|待机|保温|完成|关机|空闲|停止|idle|standby|off|delay|appointment|finish|done|keep.?warm/i;
function stateTextOf(field:HomeCardStatusField|undefined):string{
  if(!field)return '';
  const option=field.format.options.find(choice=>choice.value===field.value)?.text;
  return [option,field.text].filter(Boolean).join(' ');
}
const workingState=/烹饪|煮|洗衣|洗涤|脱水|漂洗|烘干|干燥|运行中|运行中|工作中|正在|制水|制冰|净化中|扫地|拖地|busy|running|cooking|washing|drying/i;
export function deviceCardWorking(device:Device,statuses:HomeCardStatus[]=[]):boolean {
  if(batteryOnlyCleaner(device))return false;
  const observed=statuses.find(status=>status.did===device.did);
  if(!observed||!observed.fields?.length)return false;
  const fields=observed.fields.filter(field=>field.live&&field.visible);
  if(!fields.length)return false;
  const stateText=[observed.text??'',...fields.map(field=>stateTextOf(field))].join(' ');
  if(endedState.test(stateText))return false;
  const remaining=fields.find(field=>field.format.label==='剩余时间');
  const minutes=numeric(remaining,1,600),unit=remaining?.format.unit??'';
  if(minutes!==undefined&&/分钟|hour|min|秒|second/i.test(unit))return true;
  if(workingState.test(observed.text??''))return true;
  return fields.some(field=>{
    if(field.format.kind!=='boolean'||field.value!==true)return false;
    const label=field.format.label.trim();
    return label===''||/^(开关|电源|开|on|power|主开关)$/i.test(label);
  });
}
