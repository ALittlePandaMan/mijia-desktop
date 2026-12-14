import {durationMinutes} from './reading-units';
import policy from './cooking-policy.json';
import steamProfile from './fryer-steam-profile.json';
import {detailProperty,detailPropertyAt,detailServices} from './appliance-details';
import {capabilityCategory,validChoices,validRange} from './device-capabilities';
import {deviceModeLabel} from './device-labels';
import {isReadableValue,numericValue} from './panel-layout';
import type {Action,DevicePanel,Json,Property,Service} from './types';
import {coercePropertyInput} from './logic';
import {powerSwitchBinding} from './water-heating';

const fryerCategories=['air-fryer','multifunction-cooking-pot','electric-steamer','microwave-oven','oven'] as const;
type FryerCategory=typeof fryerCategories[number];
export type CookingCategory='cooker'|'pressure-cooker'|'induction-cooker'|'juicer'|FryerCategory;
export type CookingPhase='ready'|'cooking'|'warming'|'scheduled'|'paused';
export interface CookingCommand{action:Action;inputs:Json[];kind:'start'|'stop'|'resume'|'pause'|'reserve';mode?:Json;prepareMode?:Property;expectedMode?:Json}
export type CookingView={mode:Json}|{task:true}|undefined;

export function fryerStyleCategory(category:string|undefined):category is FryerCategory {
  return (fryerCategories as readonly string[]).includes(category??'');
}

export function cookingCategory(type:string|null|undefined):CookingCategory|undefined {
  const category=capabilityCategory(type);
  if(category==='cooker'||category==='pressure-cooker'||category==='induction-cooker'||category==='juicer'||fryerStyleCategory(category))return category;
}

function standardCookingCategory(category:string|undefined):boolean {
  return fryerStyleCategory(category)||policy.programAppliances.includes(category??'');
}

const key=(label:string)=>label.toLowerCase().trim().replace(/[\s_-]+/g,'');
const phases:CookingPhase[]=['ready','cooking','warming','scheduled','paused'];
function choice(property:Property|undefined){
  return isReadableValue(property)?property.valueList?.find(v=>v.value===property.value):undefined;
}

export function cookingPhase(option:Pick<NonNullable<Property['valueList']>[number],'description'|'localizedDescription'>|undefined,category?:string):CookingPhase|undefined {
  if(!option)return;
  const labels=[key(option.description),key(option.localizedDescription??'')];
  const extra=policy.programAppliances.includes(category??'')?phases.find(phase=>labels.some(label=>(policy.appliancePhases[phase] as readonly string[]).includes(label))):undefined;
  return extra??phases.find(phase=>labels.some(label=>policy[phase].includes(label)||standardCookingCategory(category)&&(policy.standardFryer[phase] as readonly string[]).includes(label)));
}

function serviceFor(panel:DevicePanel):Service|undefined {
  const category=cookingCategory(panel.specType);
  const matches=detailServices(panel).filter(service=>service.name===category);
  if(matches.length===1)return matches[0];
}

function actionFor(service:Service,name:string):Action|undefined {
  const matches=service.actions.filter(action=>action.name===name);
  const action=matches[0];
  if(matches.length===1&&action.siid===service.siid&&Number.isSafeInteger(action.aiid)&&action.aiid>0&&
    !action.unsupportedReason&&service.actions.filter(a=>a.aiid===action.aiid).length===1
    && new Set(action.in).size===action.in.length && action.in.every(id=>Number.isSafeInteger(id)&&id>0
      &&service.properties.filter(p=>p.piid===id).length===1
      &&service.properties.some(p=>p.piid===id&&p.siid===service.siid&&!p.unsupportedReason)))return action;
}

function readyToHeat(panel:DevicePanel,service:Service):boolean {
  const guards:Record<string,readonly (boolean|string)[]>=policy.applianceInterlocks;
  if(policy.programAppliances.includes(service.name)||service.name==='air-fryer'){
    for(const section of panel.services){
      for(const candidate of section.properties){
        const keyName=`${section.name}/${candidate.name}`;
        const allowed=guards[keyName];
        if(!allowed)continue;
        const field=detailProperty(section,candidate.name);
        if(!isReadableValue(field)||field.code!==0||panel.services.filter(s=>s.siid===section.siid).length!==1)return false;
        const entry=choice(field);
        if(!(typeof field.value==='boolean'&&allowed.includes(field.value))&&![entry?.description,entry?.localizedDescription]
          .some(text=>text!==undefined&&allowed.includes(key(text))))return false;
      }
    }
  }
  const fault=detailProperty(service,'fault');
  if(service.properties.some(p=>p.name==='fault')&&(!isReadableValue(fault)||
    (fault.valueList?!['nofault','nofaults','无故障'].some(label=>[choice(fault)?.description,choice(fault)?.localizedDescription].some(text=>text!=null&&key(text)===label)):fault.value!==0)))return false;
  const locked=detailServices(panel).filter(s=>s.name==='physical-controls-locked')
    .flatMap(s=>s.properties.filter(p=>['current-physical-control-lock','physical-controls-locked'].includes(p.name)&&p.access.includes('read')));
  if(locked.some(p=>!isReadableValue(p)||p.value!==false))return false;
  if(fryerStyleCategory(service.name)&&!policy.programAppliances.includes(service.name)){
    for(const name of ['door-state','lid-status','pan-status']){
      if(!service.properties.some(p=>p.name===name))continue;
      const state=choice(detailProperty(service,name));
      if(!state||![state.description,state.localizedDescription].some(label=>label!=null&&['closed','close','closedinplace','已关闭','关闭','已合盖'].includes(key(label))))return false;
    }
  }
  if(service.name!=='pressure-cooker')return true;
  const lid=Object.hasOwn(policy.pressureLids,panel.model)?policy.pressureLids[panel.model as keyof typeof policy.pressureLids]:undefined;
  if(!lid||lid.specType!==panel.specType)return false;
  const lidService=detailServices(panel).find(s=>s.siid===lid.siid&&s.name===lid.service);
  const lidState=lidService&&detailProperty(lidService,lid.property);
  return isReadableValue(lidState)&&lidState.piid===lid.piid&&lidState.value===lid.closed;
}

const modeLabels:Record<string,string>={finecook:'精煮饭',quickcook:'快煮饭',cookcongee:'煮粥',keepwarm:'保温',
  soup:'煲汤',multigrainrice:'杂粮饭',rice:'煮饭',steam:'蒸煮',stew:'炖煮',claypotrice:'煲仔饭',
  redmeat:'牛羊肉',poultry:'禽肉',tendons:'豆类／蹄筋',reheat:'热饭',hotmeal:'热饭',custom:'自定义烹饪'};

const fryerLabels:Record<string,string>={...modeLabels,manual:'自定义',optional:'自选',boiled:'烧水',convection:'热风循环',
  lambchops:'羊排',fish:'鱼',chicken:'整鸡',tart:'蛋挞',sausage:'香肠',peanut:'花生',yogurt:'酸奶',
  hotpot:'火锅',barbecue:'烧烤',panfry:'煎炒',steamboil:'蒸煮',beefsteak:'牛排',porridge:'煮粥',noodles:'煮面',
  customizerecipe:'自定义食谱',reservation:'预约',afcustom:'自定义空炸',stmcustom:'自定义蒸煮'};

const applianceModeLabels:Record<string,string>={
  hotpot:'火锅',simmer:'汤粥',
  stirnfry:'炒菜',deepnfry:'煎炸',steamboil:'蒸煮',boil:'煮沸',
  fasthost:'快热',quickheat:'快热',recipe:'食谱',sterilization:'除菌',fastpulp:'快速豆浆',
  soymilk:'豆浆',cornjuice:'玉米汁',ricepaste:'米糊',congee:'煮粥',thicksoup:'浓汤',juice:'果汁',freeoptional:'自选',
  milkshake:'奶昔',clean:'清洁',microwave:'微波',puresteam:'纯蒸',nutritionalsteam:'营养蒸',quicksteam:'速蒸',
  freshtendersteam:'鲜嫩蒸',hightemperaturesteam:'高温蒸',lowtemperaturesteam:'低温蒸',lowoxygensteam:'低氧蒸',
  bake:'烘焙',roast:'烘烤',strongroast:'强烧烤',hotwindbake:'热风烘焙',hotwindroast:'热风烤',wetbake:'加湿烤',
  grillupanddown:'上下管烧烤',uppertubebake:'上管烤',freshtenderroast:'鲜嫩烤',airfry:'空气炸',
  ferment:'发酵',airdrying:'风干',cavitysterilize:'腔体除菌',descale:'除垢',dry:'干燥',default:'默认',
  gaowenzheng:'高温蒸',fajiao:'发酵',jiedong:'解冻',nenkao:'嫩烤',gaowenxiaodu:'高温消毒',baowen:'保温',
  yuanqizheng:'元气蒸',chunkao:'纯烤',yure:'预热',refengkao:'热风烤',qiangshaokao:'强烧烤',shaokao:'烧烤',
  fengshankao:'风扇烤',chuankao:'串烤',zhengqikao:'蒸汽烤',zhengpeikao:'蒸焙烤',huankao:'环烤',
  cuikao:'脆烤',chunzheng:'纯蒸',fengpeikao:'风焙烤',recai:'热菜',qingjie:'清洁',
  boilwater:'烧水',boilingwater:'烧水',heatwater:'烧水',herbaltea:'花草茶',fruittea:'水果茶',scentedtea:'花茶',
  blacktea:'红茶',redtea:'红茶',greentea:'绿茶',darktea:'黑茶',tea:'煮茶',warmmilk:'温奶',boiledmilk:'冲奶',
  powderedmilk:'冲奶',stewsoup:'炖汤',cooksoup:'煲汤',tremella:'银耳',tremellasoup:'银耳汤',yogurt:'酸奶',
  cubilose:'燕窝',cubilosee:'燕窝',birdsnest:'燕窝',hotspringegg:'温泉蛋',steamedegg:'蒸蛋',steamedeggs:'蒸蛋',
  medicinaldishes:'药膳',ganodermalucidum:'灵芝',glossyganoderma:'灵芝',decoctingmedicine:'煎药',
  disinfection:'消毒',disinfect:'消毒',sugarwater:'糖水',directdrinking:'直饮',boiling:'煮沸',firepower:'火力',power:'火力',
  mediumhigh:'中高火',mediumsmall:'中低火',small:'低火',vitalitystewed:'元气炖',specroast:'特色烤',friedroast:'炸烤',
  cheese:'芝士',wing:'鸡翅',seafood:'海鲜',cupcake:'纸杯蛋糕',butterbiscuit:'黄油饼干',
  grilledfish:'烤鱼',grilledwing:'烤鸡翅',roastpotato:'烤土豆',specialty:'特色烹饪',
};
export function applianceModeLabel(description:string,localized?:string):string|undefined {
  const name=key(description);
  return deviceModeLabel(localized&&/[\u3400-\u9fff]/.test(localized)?localized:undefined,
    Object.hasOwn(applianceModeLabels,name)?applianceModeLabels[name]:undefined,
    Object.hasOwn(fryerLabels,name)?fryerLabels[name]:undefined,localized,description);
}

function namedMode(option:NonNullable<Property['valueList']>[number],labels:Record<string,string>,appliance=false):CookingMode[]{
  const meaning=key(option.description);
  const label=appliance?applianceModeLabel(option.description,option.localizedDescription)
    :deviceModeLabel(option.localizedDescription,Object.hasOwn(labels,meaning)?labels[meaning]:undefined,option.description);
  return label&&label!=='无'&&!/^(none|null|unselected|off)$/.test(meaning)?[{value:option.value,meaning,label}]:[];
}

interface CookingMode { value:Json;label:string;meaning:string }
interface CookingPanelView {
  modes:CookingMode[];phase?:CookingPhase;active:boolean;selected?:CookingMode;
  remaining?:number;total?:number;temperature?:number;
  modeSetting?:Property;target?:Property;duration?:Property;warm?:Property;
  power?:ReturnType<typeof powerSwitchBinding>;status?:Property;temperatureReading?:Property;remainingReading?:Property;
  modeInput?:boolean;hasStart?:boolean;
  start:(value:Json)=>CookingCommand|undefined;stop?:CookingCommand;resume?:CookingCommand;pause?:CookingCommand;
  programMinutes?:(value:Json)=>number|undefined;
  reservation?:CookingReservation;
  fryerRecipe?:(value:Json)=>FryerRecipe|undefined;
}

export interface FryerRecipeSettings { minutes:number; temperature:number; keepWarm:boolean }
interface FryerRecipe {
  settings:FryerRecipeSettings;
  temperatureRange?:[number,number,number];
  timeLimit:(temperature:number)=>number;
  supportsWarm:boolean;
  reservationLimit?:number;
  confirmation?:'water'|'rack';
  available:boolean;
  canRecheck:(settings:FryerRecipeSettings,delay:number)=>boolean;
  command:(settings:FryerRecipeSettings,delay:number)=>CookingCommand|undefined;
}

interface CookingReservation {
  mode:Json;
  cookingMinutes:number;
  ventingMinutes:number;
  limitMinutes:number;
  schedulable:boolean;
  available:boolean;
  command:(finishInMinutes:number)=>CookingCommand|undefined;
}

function timeInMinutes(property:Property|undefined){
  return durationMinutes(property,numericValue(property));
}

function setting(property:Property|undefined){
  if(property?.access.includes('write')&&(validRange(property)||validChoices(property)))return property;
}

function argument(property:Property,value:Json):boolean {
  if(value===null)return false;
  const index=property.valueList?.findIndex(entry=>entry.value===value);
  try{return coercePropertyInput(property,String(index??value))===value;}catch{return false;}
}

const reservationSpecs:Readonly<Record<string,string>>=policy.recipeReservations;

export function cookingReservationModel(panel:DevicePanel):boolean {
  return Object.hasOwn(reservationSpecs,panel.model)&&panel.specType===reservationSpecs[panel.model];
}

function recipeBytes(value:Json|undefined):Uint8Array|undefined {
  if(typeof value!=='string'||!(/^[0-9a-f]{364}$/i.test(value)))return;
  return Uint8Array.from(value.match(/../g)!,pair=>Number.parseInt(pair,16));
}

export function cookingReservationMinutes(value:Json|undefined):number|undefined {
  const bytes=recipeBytes(value);
  if(bytes)return (bytes[14]&0x7f)*60+bytes[15]+bytes[28];
}

function recipeChecksum(bytes:Uint8Array):number {
  let crc=0;
  for(const byte of bytes.subarray(0,-2)){
    crc^=byte<<8;
    for(let bit=0;bit<8;bit++)crc=((crc<<1)^(crc&0x8000?0x1021:0))&0xffff;
  }
  return crc;
}

function reported(service:Service,name:string,piid:number):Json|undefined {
  const property=detailProperty(service,name);
  if(isReadableValue(property)&&property.piid===piid)return property.value;
}

function recipeReservation(panel:DevicePanel,service:Service,mode:CookingMode,ready:boolean):CookingReservation|undefined {
  // The manufacturer's cmby plug-ins carry the completion delay in the recipe
  // action. Bind it to the device-reported official recipe for this mode.
  if(!cookingReservationModel(panel)||service.siid!==2||
    reported(service,'recipe-type',13)!==0)return;
  const action=actionFor(service,'start-recipe-cook');
  if(action?.aiid!==4||action.in.length!==2||action.in[0]!==15||action.in[1]!==17)return;
  const source=recipeBytes(reported(service,'recipe-command',15));
  const id=reported(service,'recipe-id',12),name=reported(service,'recipe-name',17);
  if(!source||typeof id!=='string'||!(/^(?:0x)?[0-9a-f]{1,8}$/i.test(id))||
    new DataView(source.buffer).getUint32(3)!==Number.parseInt(id,16)||Number.parseInt(id,16)===0||
    recipeChecksum(source)!==((source.at(-2)!<<8)|source.at(-1)!))return;
  if(typeof name!=='string'||name.length>256||!(/^(?:[0-9a-f]{2})+$/i.test(name)))return;
  try{
    const title=new TextDecoder('utf-8',{fatal:true}).decode(Uint8Array.from(name.match(/../g)!,pair=>Number.parseInt(pair,16)));
    if(title!==mode.label)return;
  }catch{return;}
  if(source[9]>59)return;
  const cookingMinutes=source[8]*60+source[9],ventingMinutes=source[28];
  if(!cookingMinutes)return;
  const limitMinutes=policy.recipeReservationLimitMinutes;
  const remote=detailServices(panel).find(section=>section.siid===8&&section.name==='recommended-standard');
  const lid=reported(service,'temperature',19);
  const schedulable=!!(source[7]&0x40)&&cookingMinutes+ventingMinutes<limitMinutes;
  const available=schedulable&&ready&&typeof lid==='number'&&Number.isInteger(lid)&&lid>=0&&lid<=10&&
    (lid<6||lid>8)&&!!remote&&reported(remote,'remote-controllable',1)===true;
  return {mode:mode.value,cookingMinutes,ventingMinutes,limitMinutes,schedulable,available,command:finishInMinutes=>{
    if(!available||!Number.isInteger(finishInMinutes)||finishInMinutes<=cookingMinutes+ventingMinutes||finishInMinutes>limitMinutes)return;
    const minutes=finishInMinutes-ventingMinutes,bytes=source.slice();
    bytes[14]=0x80|Math.floor(minutes/60);
    bytes[15]=minutes%60;
    const checksum=recipeChecksum(bytes);
    bytes[bytes.length-2]=checksum>>8;
    bytes[bytes.length-1]=checksum&0xff;
    return {kind:'reserve',action,inputs:[Array.from(bytes,byte=>byte.toString(16).padStart(2,'0')).join(''),name]};
  }};
}

const steamInputs=[5,7,12,18,20,21,24,25];
const steamSpecs:Readonly<Record<string,readonly unknown[]>>=steamProfile.specs;
const steamRecipes:Readonly<Record<string,{minutes:number;temperature:number;temperatureRange:number[]|null;timeLimit:number}>>=steamProfile.recipes;
export function steamFryerModel(panel:DevicePanel):boolean {
  return panel.model==='xiaomi.fryer.st701'&&Object.hasOwn(steamSpecs,panel.specType??'');
}

export function steamFryerGuards(panel:DevicePanel):'ready'|'retry'|'blocked' {
  if(!steamFryerModel(panel))return 'blocked';
  const [siid,piid,name,keyName]=steamSpecs[panel.specType!];
  const auth=detailServices(panel).find(s=>s.siid===siid&&s.name===name);
  const extra=detailServices(panel).find(s=>s.siid===9&&s.name==='custom');
  const authorized=auth&&detailProperty(auth,String(keyName)),localBusy=extra&&detailProperty(extra,'pot-switch');
  const service=serviceFor(panel),fault=service&&detailProperty(service,'fault'),status=service&&detailProperty(service,'status');
  if(!authorized||authorized.piid!==piid||authorized.format!=='bool'||localBusy?.piid!==9||localBusy.format!=='bool'||
    service?.siid!==2||fault?.piid!==3||!validChoices(fault)||status?.piid!==2||!validChoices(status))return 'blocked';
  let needsRead=false;
  for(const field of [authorized,localBusy,fault,status]){
    if(field.pending||!field.access.includes('read'))return 'blocked';
    if(field.code===-704083036||field.code===-704220043||field.code===-704002000||field.code===-1||
      field.code===0&&field.value==null){needsRead=true;continue;}
    if(field.code!==0)return 'blocked';
    if(field===status){
      if(!choice(status))return 'blocked';
    }else if(field===fault){
      if(!['nofault','nofaults'].includes(key(choice(field)?.description??'')))return 'blocked';
    }else if(field.value!==(field===authorized))return 'blocked';
  }
  return needsRead?'retry':'ready';
}

function steamRecipe(panel:DevicePanel,service:Service,value:Json,ready:boolean,retry:boolean):FryerRecipe|undefined {
  if(!steamFryerModel(panel)||service.siid!==2||typeof value!=='number'||!Object.hasOwn(steamRecipes,String(value)))return;
  const action=actionFor(service,'start-recipe-cook'),mode=detailProperty(service,'mode');
  if(action?.aiid!==4||action.in.join()!==steamInputs.join()||mode?.piid!==4||!validChoices(mode)||!mode.valueList?.some(c=>c.value===value))return;
  const inputs=steamInputs.map(id=>service.properties.find(p=>p.piid===id));
  if(inputs.some(p=>!p||detailPropertyAt(service,p.piid,p.name)!==p))return;
  const available=ready;
  const recipe=steamRecipes[String(value)],temperatureRange=recipe.temperatureRange as [number,number,number]|null;
  const timeLimit=(temperature:number)=>value===1&&temperature<=80?1440:recipe.timeLimit;
  const supportsWarm=value<=31||value===37||value===41;
  const reservationLimit=supportsWarm?steamProfile.reservationLimit:undefined;
  const argumentsFor=(settings:FryerRecipeSettings,delay:number)=>{
      const {minutes,temperature,keepWarm}=settings;
      const [min,max,step]=temperatureRange??[recipe.temperature,recipe.temperature,1];
      if(!Number.isInteger(minutes)||minutes<1||minutes>timeLimit(temperature)
        ||value>=43&&minutes!==recipe.minutes||temperature<min||temperature>max||(temperature-min)%step!==0
        ||keepWarm&&!supportsWarm||!Number.isInteger(delay)||delay<0||delay!==0&&(!reservationLimit||delay<=minutes||delay>reservationLimit))return;
      const values=[minutes,temperature,`M${value}`,keepWarm,delay,500,value===2?0:1,value===41?1:0];
      if(!inputs.every((field,index)=>field&&argument(field,values[index])))return;
      return values;
  };
  return {
    settings:{minutes:recipe.minutes,temperature:recipe.temperature,keepWarm:supportsWarm},
    temperatureRange:temperatureRange??undefined,timeLimit,supportsWarm,reservationLimit,
    confirmation:steamProfile.waterCheck.includes(value)?'water':steamProfile.rackCheck.includes(value)?'rack':undefined,available,
    canRecheck:(settings,delay)=>retry&&!!argumentsFor(settings,delay),
    command:(settings,delay)=>{
      const values=available&&argumentsFor(settings,delay);
      if(!values)return;
      return {kind:delay?'reserve':'start',action,inputs:values,mode:value};
    },
  };
}

export function steamFryerRequest(inputs:Json[]):{mode:number;settings:FryerRecipeSettings;delay:number}|undefined {
  const [minutes,temperature,id,keepWarm,delay]=inputs;
  if(typeof id!=='string'||!/^M[1-9][0-9]?$/.test(id)||typeof minutes!=='number'||typeof temperature!=='number'
    ||typeof keepWarm!=='boolean'||typeof delay!=='number')return;
  return {mode:Number(id.slice(1)),settings:{minutes,temperature,keepWarm},delay};
}

function standardFryerPanel(panel:DevicePanel,service:Service):CookingPanelView {
  const get=(name:string)=>detailProperty(service,name);
  const appliance=policy.programAppliances.includes(service.name);
  const start=actionFor(service,'start-cook');
  const inputModes=appliance?service.properties.filter(p=>p.name==='cook-mode'&&start?.in.includes(p.piid)
    &&detailPropertyAt(service,p.piid,p.name)===p&&validChoices(p)):[];
  const auxiliaryOven=service.name==='oven'&&panel.model.startsWith('viomi.oven.')
    ?detailServices(panel).find(s=>s.name==='custom-oven'&&s.siid===3):undefined;
  const rawMode=get(appliance?'cook-mode':'mode')??get(appliance?'mode':'cook-mode')
    ??(inputModes.length===1?inputModes[0]:undefined)
    ??(auxiliaryOven&&detailProperty(auxiliaryOven,'mode'));
  const mode=rawMode&&validChoices(rawMode)?rawMode:undefined;
  const modeSetting=mode?.access.includes('read')?setting(mode):undefined;
  const target=setting(get('target-temperature'));
  const duration=panel.model==='xiaomi.oven.ym03v'?undefined:setting(get('target-time'));
  const warm=get('auto-keep-warm');
  const temperature=target?.unit==='celsius'?target:undefined;
  const time=duration&&['minutes','seconds'].includes(duration.unit??'')?duration:undefined;
  const named=mode?.valueList?.flatMap(option=>namedMode(option,fryerLabels,appliance))??[];
  const canStartWithCurrent=appliance&&!mode&&start?.in.length===0;
  const modes=named.length?named:appliance
    ?canStartWithCurrent?[{value:null,label:'设备当前设置',meaning:'manual'}]:[]
    :temperature||time||start?[{value:null,label:mode?'当前程序':'自定义烹饪',meaning:'manual'}]:[];
  const reportedMode=choice(mode);
  const selected=mode?modes.find(item=>item.value===reportedMode?.value):undefined;
  const status=get('status'),temperatureReading=get('temperature'),remainingReading=get('left-time');
  const steam=steamFryerModel(panel),guards=steam?steamFryerGuards(panel):'ready',remoteAllowed=guards==='ready';
  const phase=steam&&status?.piid===2&&status.code===0&&key(choice(status)?.description??'')==='off'
    ?'ready':cookingPhase(choice(status),service.name);
  const active=phase!==undefined&&phase!=='ready';
  const power=appliance?powerSwitchBinding(get('on')):undefined;
  const canHeat=remoteAllowed&&(phase==='ready'||phase==='paused')&&(!appliance||status?.code===0)&&readyToHeat(panel,service)
    &&(!power||isReadableValue(power.property)&&power.property.value===(power.values?.[1]??true));
  const statusOption=choice(status);
  const resumeNeedsDevice=appliance&&!!statusOption&&[statusOption.description,statusOption.localizedDescription].some(label=>
    label!=null&&policy.localResumeOnly.includes(key(label)));
  const action=(kind:CookingCommand['kind'],name:string,allowed:boolean)=>{
    const binding=remoteAllowed&&allowed&&actionFor(service,name);
    return binding&&binding.in.length===0?{kind,action:binding,inputs:[]}:undefined;
  };
  const args=[mode,temperature,time,setting(get('heat-level'))].filter((field):field is Property=>!!field&&field.siid===service.siid);
  const hasStart=!!start&&modes.length>0&&start.in.every(id=>args.some(field=>field.piid===id));
  const takesMode=!!start&&mode?.siid===service.siid&&start.in.includes(mode.piid);
  return {modes,phase,active,selected,remaining:timeInMinutes(get('left-time')),total:timeInMinutes(duration),
    power,status,temperatureReading,remainingReading,hasStart,modeInput:hasStart&&takesMode,
    fryerRecipe:steam?value=>steamRecipe(panel,service,value,phase==='ready'&&canHeat,
      guards==='retry'&&(phase==='ready'||phase===undefined&&!isReadableValue(status))):undefined,
    temperature:get('temperature')?.unit==='celsius'?numericValue(get('temperature')):undefined,modeSetting,target:temperature,duration:time,
    warm:warm?.format==='bool'&&warm.access.includes('write')&&!warm.valueList&&!warm.valueRange?warm:undefined,
    start:value=>{
      if(phase!=='ready'||!canHeat||!hasStart||!modes.some(item=>item.value===value))return;
      const expectedMode=service.name==='air-fryer'&&mode&&named.length&&!takesMode?value:undefined;
      const prepareMode=expectedMode!==undefined&&selected?.value!==value?modeSetting:undefined;
      if(mode&&named.length&&!takesMode&&selected?.value!==value
        &&(!prepareMode||!isReadableValue(prepareMode)||prepareMode.code!==0))return;
      const inputs:Json[]=[];
      for(const id of start.in){
        const field=args.find(property=>property.piid===id);
        if(!field)return;
        const chosen=field===mode?value:isReadableValue(field)?field.value:null;
        if(!argument(field,chosen))return;
        inputs.push(chosen);
      }
      return {kind:'start',action:start,inputs,mode:value,prepareMode,expectedMode};
    },
    stop:action('stop','cancel-cooking',active),pause:action('pause','pause',phase==='cooking'),
    resume:action('resume','resume-cook',phase==='paused'&&canHeat&&!resumeNeedsDevice),
  };
}

export function cookingPanel(panel:DevicePanel|undefined):CookingPanelView|undefined {
  const service=panel&&serviceFor(panel);
  if(!service||!panel)return;
  if(standardCookingCategory(service.name))return standardFryerPanel(panel,service);
  const start=actionFor(service,'start-cook');
  const candidates=service.properties.filter(p=>p.name==='cook-mode'&&p.siid===service.siid&&
    Number.isSafeInteger(p.piid)&&p.piid>0&&service.properties.filter(q=>q.piid===p.piid).length===1&&!p.unsupportedReason&&validChoices(p));
  const input=start?.in.length===1?candidates.find(p=>p.piid===start.in[0]):undefined;
  const mode=input??(candidates.length===1?candidates[0]:undefined);
  const modes=mode?.valueList?.flatMap(item=>namedMode(item,modeLabels))??[];
  const status=detailProperty(service,'status');
  const phase=cookingPhase(choice(status));
  const active=phase!==undefined&&phase!=='ready';
  const liveMode=detailProperty(service,'cook-mode');
  const currentMode=choice(liveMode);
  const selected=currentMode?modes.find(m=>m.value===currentMode.value):undefined;
  const canHeat=(phase==='ready'||phase==='paused')&&readyToHeat(panel,service);
  const cancel=actionFor(service,'cancel-cooking'),resume=actionFor(service,'resume-cook');
  const pause=actionFor(service,'pause');
  const reservation=selected&&recipeReservation(panel,service,selected,phase==='ready'&&canHeat);
  const timing=(name:string)=>{
    const primary=detailProperty(service,name);
    if(primary)return timeInMinutes(primary);
    const extra=detailServices(panel).filter(s=>s.name==='custom-property'||s.name==='custom')
      .flatMap(s=>detailProperty(s,name)??[]);
    if(extra.length===1)return timeInMinutes(extra[0]);
  };
  const temperature=detailProperty(service,'temperature');
  const targetTime=detailProperty(service,'target-time');
  const exactTargetTime=panel.model==='xiaomi.cooker.cmc301'&&
    panel.specType==='urn:miot-spec-v2:device:cooker:0000A00B:xiaomi-cmc301:1:0000D06B'&&service.siid===2&&targetTime?.piid===20?targetTime:undefined;
  const total=timing('cook-total-time')??timeInMinutes(exactTargetTime);
  return {modes,phase,active,selected,remaining:(phase==='scheduled'?timing('reservation-left-time'):undefined)??timing('left-time'),total,
    temperature:temperature?.unit==='celsius'?numericValue(temperature):undefined,reservation,
    programMinutes:value=>phase==='ready'&&!liveMode?.pending&&selected?.value===value?(reservation?.cookingMinutes??total):undefined,
    modeSetting:start?.in.length===0&&canHeat?setting(liveMode):undefined,
    start: (value:Json):CookingCommand|undefined=>{
      if(phase!=='ready'||!canHeat||!start||!modes.some(m=>m.value===value))return;
      if(input)return {kind:'start',action:start,inputs:[value],mode:value};
      if(!start.in.length&&selected?.value===value)return {kind:'start',action:start,inputs:[],mode:value};
    },
    stop:active&&cancel?.in.length===0?{kind:'stop',action:cancel,inputs:[]} as CookingCommand:undefined,
    pause:phase==='cooking'&&pause?.in.length===0?{kind:'pause',action:pause,inputs:[]} as CookingCommand:undefined,
    resume:phase==='paused'&&canHeat&&resume?.in.length===0?{kind:'resume',action:resume,inputs:[]} as CookingCommand:undefined,
  };
}

export function cookingCommandAllowed(panel:DevicePanel,command:CookingCommand):boolean {
  const state=cookingPanel(panel);
  if(!state)return false;
  if(steamFryerModel(panel)&&(command.kind==='start'||command.kind==='reserve')&&command.action.name==='start-recipe-cook'){
    const input=steamFryerRequest(command.inputs);
    const expected=input&&state.fryerRecipe?.(input.mode)?.command(input.settings,input.delay);
    return expected?.kind===command.kind&&expected.action.siid===command.action.siid&&expected.action.aiid===command.action.aiid
      &&JSON.stringify(expected.inputs)===JSON.stringify(command.inputs);
  }
  if(command.kind==='reserve'){
    const booking=state.reservation,minutes=cookingReservationMinutes(command.inputs[0]);
    if(!booking||minutes===undefined)return false;
    const expected=booking.command(minutes);
    return expected?.action.siid===command.action.siid&&expected.action.aiid===command.action.aiid&&
      JSON.stringify(expected.inputs)===JSON.stringify(command.inputs);
  }
  const expected=command.kind==='start'?state.modes.filter(mode=>command.mode===undefined||mode.value===command.mode).map(mode=>state.start(mode.value)):[state[command.kind]];
  return expected.some(item=>item&&item.action.siid===command.action.siid&&item.action.aiid===command.action.aiid&&
    JSON.stringify(item.inputs)===JSON.stringify(command.inputs));
}
