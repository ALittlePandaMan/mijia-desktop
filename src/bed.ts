import {detailPropertyAt,detailServices} from './appliance-details';
import {capabilityCategory,validChoices,validRange} from './device-capabilities';
import type {Action,DevicePanel,Json,Property,Service} from './types';

type Side=''|'左侧'|'右侧';
type Part='背部'|'腿部'|'腹部'|'腰部';
export type BedCommand={property:Property;value:Json;momentary?:boolean}|{action:Action;inputs:Json[]};
type Choice={label:string;command:BedCommand};
type Axis={part:Part;side:Side;property:Property;unit:string};
type Memory={side:Side;slot:number;recall:BedCommand};
export interface BedControls {
  ready:boolean;
  axes:Axis[];
  groups:{label:string;choices:Choice[];directional?:boolean}[];
  memories:Memory[];
}

// Mode acknowledgement is independent of motor travel. Only compare readings,
// never derive a physical position from a preset or a remembered slot.
export class BedPositionWatch {
  private last?:string;
  private stableSince?:number;
  private samples=0;
  constructor(private started=Date.now()){}
  delay(now=Date.now()){
    if(now-this.started>=30_000||this.stableSince!==undefined&&now-this.stableSince>=3500)return;
    return this.samples?750:250;
  }
  observe(panel:DevicePanel,now=Date.now()){
    this.samples++;
    const {axes}=bedControls(panel);
    if(!axes.length||axes.some(({property:p})=>p.pending||p.code!==0||typeof p.value!=='number'||!Number.isFinite(p.value))){
      this.last=this.stableSince=undefined;
      return;
    }
    const values=JSON.stringify(axes.map(({property:p})=>[p.siid,p.piid,p.value]));
    if(values!==this.last)this.stableSince=now;
    this.last=values;
  }
}

const key=(s:string)=>s.trim().toLowerCase().replace(/[\s_-]/g,'');
const sideOf=(name:string):Side=>/(^left-|-left$)/.test(name)?'左侧':/(^right-|-right$)/.test(name)?'右侧':'';
const partOf=(name:string):Part=>name.includes('back')?'背部':name.includes('leg')?'腿部':name.includes('abdom')?'腹部':'腰部';
const numericAxes=new Set([
  'backrest-control.backrest-angle','leg-rest-control.leg-rest-angle','bed.backrest-angle','bed.leg-rest-angle',
  'bed.lumbar-angle','bed.lumbar-height','waist-control.waist-angle','waist-control.waist-height',
  'bed-ctrl.lumbar-hgt','bed-ctrl.left-lumbar-hgt','bed-ctrl.right-lumbar-hgt',
  'left-bed.left-backrest-angle','left-bed.left-leg-rest-angle','right-bed.right-backrest-angle','right-bed.right-leg-rest-angle',
  'mattress-control.left-waist','mattress-control.right-waist','real.waist-left','real.waist-right',
  'customize.back-adjustment','customize.leg-adjustment',
  ...['abdominal','abdomen'].flatMap(part=>['bed','mattress',part+'-control'].flatMap(service=>
    ['angle','height'].map(kind=>service+'.'+part+'-'+kind))),
]);
function axisUnit(panel:DevicePanel,p:Property):string {
  const unit=p.unit?.toLowerCase();
  if(unit&&unit!=='none'){
    if(['degree','degrees','arcdegrees','arcdegress'].includes(unit))return '°';
    if(unit==='percentage')return '%';
    if(unit==='millimeter')return 'mm';
    return unit;
  }
  if(p.name==='lumbar-angle'&&p.siid===2&&p.piid===6){
    if(panel.specType==='urn:miot-spec-v2:device:bed:0000A06A:qushui-okin1:1'&&panel.model==='qushui.bed.okin1')return 'mm';
    if(panel.model==='rmt.bed.zhsbd2')return 'cm';
    if(['tfc.bed.001','tfc.bed.002'].includes(panel.model))return '';
  }
  return p.name.endsWith('-angle')?'°':'';
}

const postureLabels:Record<string,string>={
  reading:'阅读',read:'阅读',zerogravity:'零重力',zerogravitymodel:'零重力',zero:'零重力',
  antisnoring:'防打鼾',antisnore:'防打鼾',anitsnore:'防打鼾',snore:'防打鼾',tv:'电视',cinema:'影院',
  lieflat:'平躺',lyingflat:'平躺',lie:'一键躺平',flat:'平躺',lielow:'平躺',propuplumbar:'撑腰模式',lumbar:'撑腰模式',
  onekeyflat:'一键平躺',watchingmovie:'观影',stopsnoring:'防打鼾',
  spinecare:'护脊模式',curing:'养护模式',waistrelief:'舒腰',stretch:'拉伸',yoga:'瑜伽',
  sleep:'睡眠',deepsleep:'深睡',nightsleep:'夜间睡眠',sleepaid:'助眠',helpsleep:'助眠',liesleep:'躺睡',
  leisure:'休闲',casual:'休闲',relaxcation:'休闲',relax:'放松',relaxed:'休闲',decompression:'减压',
  smart:'智能',sbp:'舒压',huxi:'护膝',chenjing:'沉浸视听',propup:'助起',carefor:'呵护',rouse:'唤醒',
  sleep1:'哄睡1',sleep2:'哄睡2',sleep3:'哄睡3',sleeppeacefu:'哄睡',assisting:'助起',assit:'助起',
  support:'撑腰模式',spinalprotection:'护脊模式',maintain:'养护模式',rest:'养憩模式',yao:'摇篮',yao2:'摇篮2',
  watchamovie:'观影',suspension:'悬浮哄睡',reducesnoring:'减鼾',relaxing:'睡前放松',boating:'泛舟哄睡',
  stretch1:'拉伸1',stretch2:'拉伸2',stretch3:'拉伸3',
  relievestress:'舒压',pregnancy:'孕期',pregnant:'孕期',pregnantwoman:'孕期',pregnancycare:'孕期呵护',
  pregnancyrelax:'孕期放松',lactation:'哺乳',breastfeeding:'哺乳',suckling:'哺乳',nursing:'护理',
  postoperation:'术后',postoperativenursing:'术后护理',operative:'术后',prenatal:'产前',
  assist:'辅助',assistance:'辅助',assistant:'辅助',getup:'起床',gettingup:'起床',helpup:'助起',lift:'助起',
  afterdrinking:'酒后呵护',game:'游戏',esports:'电竞',entertainment:'娱乐',movie:'观影',moviewatching:'观影',
  cradle:'摇篮',lullaby:'哄睡',lulltosleep:'哄睡',zhumian:'助眠',zhuqi:'助起',youxiyule:'游戏娱乐',
  changshiyuedu:'长时阅读',xuexibangong:'学习办公',shenshuimoshi:'深睡',jiuhouhehu:'酒后呵护',minxiangfangsong:'冥想放松',
};
const modeFields=new Set(['bed.mode','mattress.mode','bed-control.mode','customize.mode','syn.mode','func.mode',
  'left-bed.left-mode','right-bed.right-mode','mode-control.left-mode','mode-control.right-mode']);
const supportModes:Record<string,string>={'mode.waist-mode':'护腰模式','mode.adaptive-mode':'自适应模式'};
const supportLabels:Record<string,string>={off:'关闭',on:'开启',left:'左侧',right:'右侧',all:'双侧'};
const zoneLabels:Record<string,string>={manual:'手动',auto:'自动',yoga:'瑜伽',traction:'牵引'};
const directionFields=new Set([
  'backrest-control.mode','leg-rest-control.mode','waist-rest-control.mode','backrest-control.backrest-angle',
  'leg-rest-control.leg-rest-angle','backrest-control.back-ctr','leg-rest-control.leg-ctr',
  'custom.back-control','custom.backrest-control','custom.leg-control','custom.legs-control','custom.waist-control',
  'custom.leg-motor','custom.waist-motor','custom.back-motor','custom.left-leg','custom.right-leg',
  'bed-control.back-control','bed-control.leg-control','motor-control.backrest-control','motor-control.legrest-control',
  'func.back-ctr','func.leg-ctr','syn.leg-control','syn.leg-rise','waist-control.waist-adjustment',
  'control.back-control','control.lumbar-control','control.leg-control','vendor.backcontrol','vendor.legcontrol',
  'custom.left-waist','custom.right-waist','lumbar-control.control','default.back-control','default.leg-control',
  'back-control.back-control','leg-control.leg-control',
  'abdominal-control.mode','abdomen-control.mode',
]);

// A missing response, cached fallback or projected unlock is never an interlock reading.
function safeGuards(panel:DevicePanel):boolean {
  return panel.services.every(s=>s.properties.every(p=>{
    const fault=['bed','mattress'].includes(s.name)&&p.name==='fault';
    const remote=p.name==='remote-controllable';
    if(!fault&&!remote&&!['physical-controls-locked','current-physical-control-lock','physical-lock','child-lock','lock'].includes(p.name))return true;
    if(p.pending||p.code!==0||!p.access.includes('read')||!uniqueProperty(s,p)||
      panel.services.filter(other=>other.siid===s.siid).length!==1)return false;
    if(p.format==='bool')return p.value===remote;
    if(fault&&validRange(p))return p.valueRange![0]===0&&p.value===0;
    if(remote||!validChoices(p))return false;
    const label=key(p.valueList!.find(c=>c.value===p.value)?.description??'');
    return (fault?['nofaults','nofault','normal','false']:['unlock','unlocked','lockoff','childlockoff','off']).includes(label);
  }));
}
function uniqueProperty(s:Service,p:Property,allowNamedAlias=false){
  return s.siid>0&&Number.isSafeInteger(s.siid)&&detailPropertyAt(s,p.piid,p.name)===p&&
    (allowNamedAlias||s.properties.filter(other=>other.name===p.name).length===1);
}
function uniqueAction(s:Service,a:Action){
  return a.siid===s.siid&&Number.isSafeInteger(a.aiid)&&a.aiid>0&&!a.unsupportedReason&&
    s.actions.filter(other=>other.aiid===a.aiid||other.name===a.name).length===1;
}
export function bedCommandReady(c:BedCommand){
  if('action' in c)return true;
  const p=c.property;
  return !p.access.includes('read')||p.code===0&&p.valueList?.some(v=>v.value===p.value)===true;
}
export function bedCommandKey(c:BedCommand){
  return JSON.stringify('action' in c?['action',c.action.siid,c.action.aiid,c.action.name,c.inputs]:
    ['property',c.property.siid,c.property.piid,c.property.name,c.value,!!c.momentary]);
}
export function bedCommandAvailable(controls:BedControls,c:BedCommand):boolean{
  const id=bedCommandKey(c);
  const matches=(command:BedCommand)=>bedCommandKey(command)===id&&bedCommandReady(command);
  return controls.ready&&(controls.groups.some(g=>g.choices.some(o=>matches(o.command)))||
    controls.memories.some(m=>matches(m.recall)));
}

function slotNumber(text:string){
  const names:Record<string,number>={one:1,two:2,three:3,a:1,b:2};
  return Object.hasOwn(names,text)?names[text]:/^[1-9]$/.test(text)?Number(text):undefined;
}
function namedSlot(text:string){
  if(text==='memory'||text==='memorybit')return 1;
  const match=/^(?:m|memory(?:position|location|mode)?|position|custom|memony|jy)([1-9]|one|two|three|a|b)$/.exec(text);
  return match?slotNumber(match[1]):undefined;
}
const memoryServices=new Set(['custom','cusom','customize','memory','memory-a','memory-b','bed-ctrl','bed-custom','real','function','other','bags']);

// These published variants reuse a service or property name for different, addressable controls.
function variant(panel:DevicePanel){
  const [vendor,category,model]=panel.model.split('.');
  if(category!=='bed'||panel.specType?.split(':').slice(4,7).join(':')!=='0000A06A:'+vendor+'-'+model+':1')return '';
  return panel.model;
}

export function bedControls(panel?:DevicePanel):BedControls {
  const result:BedControls={ready:false,axes:[],groups:[],memories:[]};
  if(!panel||panel.unsupportedReason||!['bed','mattress'].includes(capabilityCategory(panel.specType)??''))return result;
  result.ready=safeGuards(panel);
  const slots=new Map<string,{slot:number;side:Side;recall:BedCommand[]}>();
  function addRecall(side:Side,slot:number|undefined,command:BedCommand){
    if(!slot)return;
    const id=side+slot;
    if(!slots.has(id))slots.set(id,{slot,side,recall:[]});
    slots.get(id)!.recall.push(command);
  }
  const directions:{part:Part;side:Side;choices:Choice[]}[]=[];
  const services=detailServices(panel);
  const model=variant(panel);
  const separateModes=model==='mpe.bed.mpe'||model==='mpe.bed.ms002';
  const splitMemory=model==='juyou.bed.h7'||model==='dxxq.bed.yu7'||model==='juyou.bed.h7b1';
  for(const s of services){
    const section:Side=model==='xhjtkj.bed.e10rs'&&[2,3,4].includes(s.siid)?'左侧':
      model==='xhjtkj.bed.e10rs'&&[8,9,10].includes(s.siid)?'右侧':'';
    const multiMode=s.name==='bed'&&(separateModes&&s.siid===2||splitMemory&&s.siid===(model==='juyou.bed.h7b1'?6:2)||
      model==='xsleep.bed.xtop'&&s.siid===2);
    if(!section&&!multiMode&&services.filter(other=>other.name===s.name).length!==1)continue;
    for(const p of s.properties){
      const alias=multiMode&&p.name==='mode'&&(separateModes?[3,4,7,10]:splitMemory?[4,5]:[4]).includes(p.piid);
      if(!uniqueProperty(s,p,alias)||!p.access.includes('write'))continue;
      const field=s.name+'.'+p.name,side=section||sideOf(p.name);
      if(numericAxes.has(field)&&p.access.includes('read')&&validRange(p)){
        const part=field==='bed.lumbar-angle'&&panel.model==='one101.bed.oto'?'背部':partOf(p.name);
        result.axes.push({part,side,property:p,unit:axisUnit(panel,p)});
        continue;
      }
      if(!validChoices(p))continue;
      const choices=p.valueList!;
      const send=(value:Json,momentary=true):BedCommand=>({property:p,value,momentary:momentary||!p.access.includes('read')});
      if(Object.hasOwn(supportModes,field)){
        const options=choices.map(c=>({label:supportLabels[key(c.description)],command:send(c.value,false)}));
        if(options.length>=2&&options.every(o=>typeof o.label==='string')&&options.some(o=>o.label==='关闭')){
          if(options.length===2&&options.some(o=>o.label==='双侧'))options.find(o=>o.label==='双侧')!.label='开启';
          result.groups.push({label:supportModes[field],choices:options});
        }
      }else if(field==='customize.on'&&panel.model==='bw1994.mattress.cnx25'){
        for(const c of choices){
          const match=/^memory([12])on$/.exec(key(c.description));
          if(match)addRecall('',Number(match[1]),send(c.value,false));
        }
      }else if(field==='backrest-control.backrest-angle'&&panel.model==='hemcu.bed.lnurse'){
        const labels:Record<string,string>={close:'放下',thirty:'30°',forty:'40°',fifty:'50°',sixty:'60°',sixtyfive:'65°'};
        const options=choices.map(c=>({label:labels[key(c.description)],command:send(c.value,false)}));
        if(options.length>1&&options.every(o=>typeof o.label==='string'))result.groups.push({label:'背部升降',choices:options});
      }else if(modeFields.has(field)||field==='custom.memory-location'){
        const modes:Choice[]=[];
        for(const choice of choices){
          const name=key(choice.description),slot=namedSlot(name);
          if(alias&&splitMemory&&p.piid===5){
            if(model==='juyou.bed.h7b1'){
              const match=/^run(?:memory|menory)([12])$/.exec(name);
              if(match)addRecall(side,Number(match[1]),send(choice.value));
            }
            continue;
          }
          if(slot)addRecall(side,slot,send(choice.value,false));
          else if(field!=='custom.memory-location'){
            const normalized=name.replace(/mode$/,'');
            const labels=s.name==='mode-control'?zoneLabels:postureLabels;
            if(Object.hasOwn(labels,normalized))modes.push({label:labels[normalized],command:send(choice.value,separateModes)});
          }
        }
        const existing=separateModes&&result.groups.find(g=>g.label===side+'模式');
        if(existing)existing.choices.push(...modes);
        else if(modes.length&&!(modes.length===1&&modes[0].label==='智能'))result.groups.push({label:side+'模式',choices:modes});
      }else if(memoryServices.has(s.name)){
        const id=key(p.name==='mode'?s.name:p.name.replace(/-(left|right)$/,''));
        const slot=namedSlot(id);
        if(slot)for(const choice of choices){
          const name=key(choice.description);
          if(['execute','run','zhixing','运行到当前位置'].includes(name))addRecall(side,slot,send(choice.value));
        }
      }
      const parts:Part[]=directionFields.has(field)?[partOf(field)]:
        ['custom.control','bed-control.lifting-position'].includes(field)?['背部','腿部','腰部']:[];
      for(const part of parts){
        const prefix={背部:'back',腿部:'leg',腰部:'waist',腹部:'abdomen'}[part];
        const options:Choice[]=[];
        for(const [label,verbs] of [['上升',['up','rise','raise']],['停止',['stop','pause']],['下降',['down','decline','lower','dowm','dn']]] as const){
          const matches=choices.filter(c=>verbs.some(v=>key(c.description)===prefix+v||
            (parts.length===1||v==='stop')&&key(c.description)===v));
          if(matches.length===1)options.push({label,command:send(matches[0].value)});
        }
        if(options.length===3)directions.push({part,side,choices:options});
      }
    }
    if(!memoryServices.has(s.name))continue;
    if(s.name==='custom'){
      for(const prefix of ['back','leg','left-waist','right-waist']){
        const commands=[prefix+'-up','stop',prefix+'-down'].map(name=>s.actions.find(a=>a.name===name&&uniqueAction(s,a)&&!a.in.length));
        if(commands.every(a=>!!a))directions.push({part:partOf(prefix),side:sideOf(prefix),
          choices:commands.map((action,i)=>({label:['上升','停止','下降'][i],command:{action,inputs:[]}}))});
      }
    }
    if(s.name==='memory'){
      const position=s.properties.find(p=>p.name==='current-position'&&uniqueProperty(s,p)&&validRange(p));
      const recall=s.actions.find(a=>a.name==='memory-set'&&uniqueAction(s,a)&&a.in.length===1&&a.in[0]===position?.piid);
      if(position&&recall){
        const [min,max,step]=position.valueRange!;
        if(min>=0&&step===1&&max<=9)for(let index=Math.max(1,min);index<=max;index++){
          addRecall('',index,{action:recall,inputs:[index]});
        }
      }
    }
    for(const a of s.actions){
      if(!uniqueAction(s,a)||a.in.length)continue;
      const name=key(a.name);
      if(s.name==='bags'&&name.startsWith('takememorymode'))
        addRecall('',namedSlot(name.slice(4)),{action:a,inputs:[]});
    }
  }
  for(const {slot,side,recall} of slots.values()){
    // Prefer the dedicated recall over a secondary alias in the posture enum.
    const explicit=recall.filter(c=>'action' in c||!c.property.name.endsWith('mode'));
    const candidates=explicit.length?explicit:recall;
    if(candidates.length===1)result.memories.push({side,slot,recall:candidates[0]});
  }
  result.memories.sort((a,b)=>a.slot-b.slot);
  result.axes=result.axes.filter(a=>!result.axes.some(other=>other.side===a.side&&other.part===a.part&&other!==a&&
    (a.property.name==='lumbar-angle'&&other.property.name==='lumbar-hgt'||
      a.property.name==='leg-rest-angle'&&other.property.name===a.property.name&&a.property.siid===2)));
  result.axes.sort((a,b)=>'背部腿部腹部腰部'.indexOf(a.part)-'背部腿部腹部腰部'.indexOf(b.part));
  for(const {part,side,choices} of directions.reverse()){
    const label=side+part+'升降';
    if(!result.axes.some(a=>a.part===part&&a.side===side)&&!result.groups.some(g=>g.label===label))
      result.groups.unshift({label,choices,directional:true});
  }
  return result;
}
