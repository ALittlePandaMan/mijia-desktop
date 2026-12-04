import { missingReadingText } from '../logic';
import {pluginEndpointModel} from '../peripheral-model';
import type {ViewItem,StageBindings} from '../plugin-extensions';
import type {InstalledPlugin, PeripheralControls, PluginControl, PluginEndpoint, PluginModel, PluginsController} from '../plugins';
import type {Json} from '../types';
import {icon,type IconName} from '../icons';
import {button, element} from './dom';
import {deviceDetailHeader,deviceOpeningStage,deviceUnavailableStage} from './device-loading';
import {controlHeading} from './control-heading';
import {modeCard} from './mode-card';
import {bindRangeInteraction,brightnessSurface,setRangeReadout,temperatureSurface} from './adjustment-surfaces';
import {deviceInlineSwitch,deviceSurfaces} from './device-surfaces';
import {batteryPercentage,peripheralArtwork,peripheralCard,updatePeripheralCard,type PeripheralCardStatus} from './peripheral-card';
import './peripheral-room.css';

const isKeyboard=(model:PluginModel)=>model.deviceType==='keyboard';

export function peripheralModel(plugin: InstalledPlugin, endpoint: PluginEndpoint): PluginModel | undefined {
 return endpoint.pluginId===plugin.manifest.id ? pluginEndpointModel(plugin.manifest.devices,endpoint) : undefined;
}

function format(control: PluginControl, value: Json|undefined): string {
 if(value===null||value===undefined)return missingReadingText;
 if(control.kind==='enum')return control.options?.find(option=>option.value===value)?.label??missingReadingText;
 if(typeof value==='boolean')return value?'开':'关';
 return String(value)+(control.unit?' '+control.unit:'');
}

function caption(model:PluginModel, session?:PeripheralControls){
 const state=connection(session,model);
 if(!session||!state.online)return state.label;
 const values=model.controls.filter(control=>control.kind!=='reading').flatMap(control=>{
  const value=session.display(control.id);
  return value===undefined||value===null?[]:[format(control,value)];
 });
 return values.join(' · ')||((!session.offline && session.observed.size)?'在线':missingReadingText);
}

type DetailSession=Pick<PeripheralControls,'display'|'observed'|'write'|'load'|'initialReadComplete'|'numericDraft'|'setNumericDraft'>
 & Partial<Pick<PeripheralControls,'dpiStageListUpdating'|'canChangeDpiStageList'|'removeDpiStage'>>;
const keyboardSleepTimes=new WeakMap<DetailSession,number>();

function connection(session?:DetailSession,model?:PluginModel){
 const binding=model?.view?.connection;
 if(binding && session?.observed.has(binding) && session.display(binding)!==model?.view?.online)return {label:'设备未连接',online:false,offline:true};
 if(session?.display('connection')==='离线')return {label:'设备未连接',online:false,offline:true};
 if(session?.observed.size)return {label:'已连接',online:true,offline:false};
 const offline=!!session?.initialReadComplete;
 return {label:offline?'设备未连接':'正在读取',online:false,offline};
}

function peripheralBattery(reading:Json|undefined):HTMLElement {
 const value=batteryPercentage(reading);
 const glyph=element('i','peripheral-battery-icon');
 glyph.setAttribute('aria-hidden','true');
 if(value!==undefined)glyph.style.setProperty('--battery-fill',value);
 const label=value??missingReadingText;
 const battery=element('span','peripheral-battery',glyph,element('span','',label));
 battery.setAttribute('role','img');battery.setAttribute('aria-label','电量 '+label);
 return battery;
}

const peripheralCardModels=new WeakMap<HTMLElement,PluginModel>();

export function peripheralRoomCards(controller: PluginsController, pluginIds:ReadonlySet<string>, open:(device:PluginEndpoint)=>void,
 configure:(card:HTMLElement,endpoint:PluginEndpoint)=>void,existing?:ReadonlyMap<string,HTMLElement>):HTMLElement[] {
 if(!pluginIds.size)return [];
 const endpoints=controller.endpoints.filter(endpoint=>pluginIds.has(endpoint.pluginId));
 const plugins=new Map(controller.enabledPlugins.map(plugin=>[plugin.manifest.id,plugin]));
 return endpoints.flatMap(endpoint=>{
  const plugin=plugins.get(endpoint.pluginId);
  if(!plugin)return [];
  const model=peripheralModel(plugin,endpoint);
  if(!model)return [];
  const session=controller.sessions.get(endpoint.id),name=model.name;
  const rich=!!model.view;
  const state=connection(session,model);
  const status:PeripheralCardStatus={artwork:model.artwork,
   connection:state.online?'connected':state.offline?'disconnected':'reading',
   hasBattery:model.controls.some(control=>control.id===(model.view?.battery??'battery')),battery:session?.display(model.view?.battery??'battery'),
   caption:rich?undefined:caption(model,session)};
  const previous=existing?.get(endpoint.cardId??endpoint.id);
  // The binding includes the live endpoint, so a replacement transport cannot inherit its old click handler.
  if(previous?.dataset.deviceId===endpoint.id&&peripheralCardModels.get(previous)===model){
   updatePeripheralCard(previous,name,status);
   return [previous];
  }
  const card=peripheralCard({...status,id:endpoint.id,pluginId:plugin.manifest.id,modelId:model.id,name,
   focusKey:'peripheral-card-'+endpoint.id,open:()=>open(endpoint)});
  peripheralCardModels.set(card,model);
  configure(card,endpoint);
  return [card];
 });
}

function deviceControl(control:PluginControl, session?:DetailSession, blocked=false):HTMLElement {
 const projected=session?.display(control.id);
 const key='peripheral-control-'+control.id;
 if(control.kind==='enum'){
  const observedOptions=session?.observed.get(control.id)?.options;
  const choices=(control.options??[]).filter(option=>!observedOptions||observedOptions.includes(option.value));
  const card=modeCard(control.label,choices.map(({label,value})=>({
   label,
   selected:projected===value,focusKey:key+'-'+value,
   press:blocked||projected===undefined?undefined:()=>session?.write(control,value),
  })),format(control,projected));
  card.classList.add('peripheral-options');
  return card;
 }
 const heading=controlHeading(control.label,{tag:'h3',separator:false});
 if(control.kind!=='range')heading.setValue(format(control,projected));
 const card=element('section','native-card peripheral-control',heading.root);
 if(control.kind==='reading')return card;
 if(control.kind==='switch'){
  const toggle=deviceInlineSwitch(control.label,typeof projected==='boolean'?projected:undefined,
   value=>session?.write(control,value),blocked||session?.display('connection')==='离线');
  toggle.dataset.focusKey=key;
  card.append(toggle);
  return card;
 }
 const input=document.createElement('input');
 input.type='number';input.className='peripheral-number';input.dataset.focusKey=key;
 input.setAttribute('aria-label',control.label);
 input.placeholder=missingReadingText;
 input.disabled=blocked||projected===undefined;
 const ranges=control.ranges??[];
 const valid=(value:number)=>ranges.some(range=>value>=range.min&&value<=range.max&&(value-range.min)%range.step===0);
 if(ranges.length){input.min=String(ranges[0].min);input.max=String(ranges.at(-1)!.max);}
 input.step=ranges.length===1?String(ranges[0].step):'any';
 input.defaultValue=session?.numericDraft(control.id)??(typeof projected==='number'?String(projected):'');
 card.append(input);
 if(!session)return card;
 input.addEventListener('input',()=>{
  session.setNumericDraft(control.id,input.value);
  input.setCustomValidity('');
 });
 input.addEventListener('keydown',event=>{
  if(event.key==='Escape'&&session.numericDraft(control.id)!==undefined){
   event.stopPropagation();session.setNumericDraft(control.id,undefined);
   input.value=typeof projected==='number'?String(projected):'';
   input.setCustomValidity('');
  }
  if(event.key==='Enter')input.blur();
 });
 input.addEventListener('change',()=>{
  const value=input.valueAsNumber;
  if(!valid(value)){
   input.setCustomValidity('请选择设备支持的档位。');
   input.reportValidity();
   return;
  }
  session.setNumericDraft(control.id,undefined);
  session.write(control,value);
 });
 return card;
}

function pollingRateCard(control:PluginControl,session?:DetailSession,blocked=false):HTMLElement {
 const current=session?.display(control.id);
 const canWrite=!blocked&&typeof current==='number'&&session?.display('connection')!=='离线';
 const reading=session?.observed.get(control.id);
 const options=reading?(control.options??[]).filter(option=>!reading.options||reading.options.includes(option.value)):[];
 return modeCard(control.label,options.map(({label,value})=>{
  const bars=element('span','peripheral-rate-bars');
  bars.setAttribute('aria-hidden','true');
  const strength=Math.min(4,1+Math.round(Math.log2(value/125)));
  for(let index=0;index<4;index++){
   const bar=element('i',index<strength?'active':'');
   bars.append(bar);
  }
  return {label,graphic:bars,selected:current===value,focusKey:'peripheral-control-'+control.id+'-'+value,
   press:canWrite?()=>session?.write(control,value):undefined};
 }),format(control,current));
}

function rangeSlots(ranges:NonNullable<PluginControl['ranges']>){
 let count=0;
 const segments=ranges.map(range=>{
  const start=count;
  count+=(range.max-range.min)/range.step+1;
  return {...range,start,end:count-1};
 });
 const last=count-1;
 const valueAt=(index:number)=>{
  const segment=segments.find(range=>index<=range.end)!;
  return segment.min+(index-segment.start)*segment.step;
 };
 const nearest=(target:number,direction:1|-1=1)=>{
  let index=0,distance=Infinity;
  for(const {min,max,step,start} of segments){
   const bounded=Math.min(max,Math.max(min,target));
   const offset=(bounded-min)/step;
   const slot=direction===1?Math.round(offset):-Math.round(-offset);
   const delta=Math.abs(min+slot*step-target);
   if(delta<distance||(delta===distance&&direction===1)){
    index=start+slot;distance=delta;
   }
  }
  return index;
 };

 return {last,valueAt,nearest};
}

function dpiCard(control:PluginControl,session?:DetailSession,interactionEnded?:()=>void,stage?:number,blocked=false,quickStep?:number,label=control.label,focusId=control.id):HTMLElement {
 const heading=controlHeading(label,{tag:'h3',className:'air-temperature-heading'});
 const card=element('section','native-card air-temperature-card peripheral-dpi',heading.root);
 const ranges=control.ranges??[];
 if(!ranges.length)return card;

 // A slider slot represents one supported setting, including across gaps or step changes.
 const {last,valueAt,nearest}=rangeSlots(ranges);
 const current=session?.display(control.id);
 const initial=typeof current==='number'?nearest(current):0;
 const available=typeof current==='number'&&valueAt(initial)===current;
 const slider=element('input');
 slider.type='range';slider.min='0';slider.max=String(last);slider.step='1';slider.value=String(initial);
 slider.disabled=blocked||!available||last===0||session?.display('connection')==='离线';
 slider.setAttribute('aria-label',label);
 slider.dataset.focusKey='peripheral-control-'+focusId;
 const output=available?element('span'):null;
 const commit=()=>session?.write(control,valueAt(slider.valueAsNumber));
 const move=(direction:1|-1)=>{
  const index=slider.valueAsNumber;
  if(slider.disabled||(direction===1?index===last:index===0))return;
  const next=quickStep===undefined?index+direction:nearest(valueAt(index)+direction*quickStep,direction);
  slider.value=String(direction===1?Math.max(index+1,next):Math.min(index-1,next));
  paint();commit();
 };
 const adjustment=quickStep===undefined?label:[quickStep,control.unit??label].join(' ');
 const surface=temperatureSurface(slider,output,move,['降低 '+adjustment,'提高 '+adjustment]);
 surface.buttons[0].dataset.focusKey=slider.dataset.focusKey+'-minus';
 surface.buttons[1].dataset.focusKey=slider.dataset.focusKey+'-plus';

 function paint(){
  const index=slider.valueAsNumber;
  const fraction=last?index/last:0;
  const text=available?valueAt(index).toLocaleString('zh-CN')+(control.unit?' '+control.unit:''):undefined;
  heading.setValue(stage===undefined?text??missingReadingText:'第 '+stage+' 挡');
  if(output)output.textContent=text??'';
  setRangeReadout(slider,text);
  surface.setFill(fraction*100);
  surface.buttons[0].disabled=slider.disabled||index===0;
  surface.buttons[1].disabled=slider.disabled||index===last;
 }
 const gesture=bindRangeInteraction(slider,card,{preview:paint,commit,ended:interactionEnded});
 slider.addEventListener('keydown',event=>{
  if(event.key==='Escape'&&gesture.active){
   event.stopPropagation();gesture.cancel();return;
  }
  if(!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown'].includes(event.key))return;
  event.preventDefault();
  move(event.key==='ArrowRight'||event.key==='ArrowUp'?1:-1);
 });
 paint();
 card.append(surface.root);
 return card;
}

function settingRow(label:string,key:string,value:boolean|undefined,change:(value:boolean)=>void,blocked=false){
 const toggle=deviceInlineSwitch(label,value,change,blocked);
 toggle.dataset.focusKey='peripheral-control-'+key;
 return element('div','device-setting-row peripheral-setting-row',element('span','',label),toggle);
}

function rangeCard(control:PluginControl,session:DetailSession|undefined,ended: (()=>void)|undefined,style:{
 brightness?:boolean;discrete?:boolean;blocked?:boolean;editableWithoutReading?:boolean;minimum?:number;format?:(value:number)=>string;
}={}):HTMLElement {
 const title=controlHeading(control.label,{tag:'h3',className:'native-slider-heading'});
 const card=element('section','native-card native-slider-card device-slider-card peripheral-range',title.root);
 const reported=session?.observed.get(control.id)?.options;
 const values=control.kind==='enum'?control.options?.map(option=>option.value).filter(n=>
  (!reported||reported.includes(n))&&(style.minimum===undefined||n>=style.minimum)):undefined;
 const ranges=(control.ranges??[]).map(r=>({...r,min:r.min+Math.max(0,Math.ceil(((style.minimum??r.min)-r.min)/r.step))*r.step})).filter(r=>r.min<=r.max);
 const range=ranges[0];
 const slots=ranges.length>1?rangeSlots(ranges):undefined;
 if(!values?.length&&!range){title.setValue(missingReadingText);return card;}
 const min=values||slots?0:range!.min;
 const max=values?values.length-1:slots?.last??range!.max;
 const current=session?.display(control.id);
 const index=typeof current==='number'?(values?values.indexOf(current):slots?slots.nearest(current):current):undefined;
 const available=index!==undefined&&index>=min&&index<=max&&(!slots||slots.valueAt(index)===current);
 const slider=element('input',style.brightness?'':'native-slider');
 if(!style.brightness&&(values||style.discrete))slider.classList.add('native-discrete-slider');
 slider.type='range';slider.min=String(min);slider.max=String(max);slider.step=String(values||slots?1:range!.step);
 slider.value=String(available?index:min);
 slider.dataset.focusKey='peripheral-control-'+control.id;
 slider.setAttribute('aria-label',control.label);
 slider.disabled=(!available&&!style.editableWithoutReading)||!!style.blocked||min===max;
 const valueAt=()=>values?.[slider.valueAsNumber]??slots?.valueAt(slider.valueAsNumber)??slider.valueAsNumber;
 const formatValue=(value:number)=>style.format?.(value)??format(control,value);
 function paint(fromInput=false){
  const visible=available||fromInput?valueAt():current;
  const text=typeof visible==='number'?formatValue(visible):undefined;
  title.setValue(text??missingReadingText);
  setRangeReadout(slider,text);
  slider.style.setProperty('--fill',max===min?'0%':(slider.valueAsNumber-min)/(max-min)*100+'%');
 }
 const gesture=bindRangeInteraction(slider,card,{preview:paint,commit:()=>session?.write(control,valueAt()),ended});
 slider.addEventListener('keydown',event=>{
  if(event.key==='Escape'&&gesture.active){event.stopPropagation();gesture.cancel();}
 });
 paint();
 card.append(style.brightness?brightnessSurface(slider):slider);
 return card;
}

function systemMark(mac:boolean) {
 const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');
 const path=document.createElementNS(svg.namespaceURI,'path');
 svg.setAttribute('viewBox',mac?'0 0 16 16':'0 0 24 24');
 svg.setAttribute('class','icon peripheral-system-mark');
 svg.setAttribute('aria-hidden','true');
 path.setAttribute('fill','currentColor');
 path.setAttribute('d',mac
  ?'M11.182.008C11.148-.03 9.923.023 8.857 1.18c-1.066 1.156-.902 2.482-.878 2.516s1.52.087 2.475-1.258.762-2.391.728-2.43m3.314 11.733c-.048-.096-2.325-1.234-2.113-3.422s1.675-2.789 1.698-2.854-.597-.79-1.254-1.157a3.7 3.7 0 0 0-1.563-.434c-.108-.003-.483-.095-1.254.116-.508.139-1.653.589-1.968.607-.316.018-1.256-.522-2.267-.665-.647-.125-1.333.131-1.824.328-.49.196-1.422.754-2.074 2.237-.652 1.482-.311 3.83-.067 4.56s.625 1.924 1.273 2.796c.576.984 1.34 1.667 1.659 1.899s1.219.386 1.843.067c.502-.308 1.408-.485 1.766-.472.357.013 1.061.154 1.782.539.571.197 1.111.115 1.652-.105.541-.221 1.324-1.059 2.238-2.758q.52-1.185.473-1.282'
  :'M1 1h10v10H1zm12 0h10v10H13zM1 13h10v10H1zm12 0h10v10H13z');
 svg.append(path);
 return svg;
}

const optionIcons=new Set<IconName>(['power','sun','wind','swing-horizontal','light','droplet','fan','refresh','snowflake','grid','swing-vertical','room','volume','leaf','arrow','device']);
function choiceCard(control:PluginControl,item:ViewItem,session?:DetailSession,blocked=false):HTMLElement{
 const current=session?.display(control.id);
 const reported=session?.observed.get(control.id)?.options;
 const choices=(control.options??[]).filter(({value})=>!item.omit?.includes(value)&&(!reported||reported.includes(value)));
 return modeCard(control.label,choices.map(({label,value})=>{
  const name=item.icons?.[String(value)]??item.icons?.['*'];
  const graphic=name==='windows'||name==='macos'?systemMark(name==='macos'):icon(optionIcons.has(name as IconName)?name as IconName:'device');
  return {label,graphic,selected:value===current,focusKey:'peripheral-control-'+control.id+'-'+value,
   press:typeof current==='number'&&!blocked?()=>session?.write(control,value):undefined};
 }),format(control,current));
}

function dpiStagesCard(control:PluginControl,bindings:StageBindings,unit:string|undefined,blocked:boolean,countControl?:PluginControl,session?:DetailSession):HTMLElement{
 const count=countControl&&session?.display(countControl.id);
 const liveCount=countControl&&session?.observed.get(countControl.id)?.value;
 const changingCount=session?.dpiStageListUpdating??(typeof count==='number'&&count!==liveCount);
 const selected=session?.display(control.id);
 const active=typeof selected==='number'&&typeof count==='number'?Math.min(selected,count):selected;
 const online=!blocked&&session?.display('connection')!=='离线';
 const reportedChoices=session?.observed.get(control.id)?.options;
 const choices=typeof count==='number'
  ?(control.options??[]).filter(option=>option.value<=count).map(option=>option.value)
  :reportedChoices??[];
 const stageOptions=choices.map(stage=>{
  const value=changingCount&&stage===count&&typeof liveCount==='number'&&count>liveCount
   ?session?.display(bindings.slots[Number(selected)-1]):session?.display(bindings.slots[stage-1]);
  const label=typeof value==='number'?value.toLocaleString('zh-CN')+(unit?' '+unit:''):missingReadingText;
  return {label,graphic:element('span','peripheral-stage-number',String(stage)),selected:stage===active,
   focusKey:'peripheral-control-'+control.id+'-'+stage,ariaLabel:'第 '+stage+' 挡，'+label,
   press:typeof selected==='number'&&!changingCount&&online&&reportedChoices?.includes(stage)?()=>session?.write(control,stage):undefined};
 });
 if(countControl?.kind==='range'){
  const canChange=typeof count==='number'&&typeof active==='number'&&!changingCount&&online&&reportedChoices?.length===count&&session?.canChangeDpiStageList!==false;
  stageOptions.push(
   {label:'添加当前挡位',graphic:element('span','peripheral-stage-number',icon('plus')),selected:false,
    focusKey:'peripheral-dpi-add',ariaLabel:'添加当前挡位',
    press:canChange&&count<bindings.slots.length?()=>session?.write(countControl,count+1):undefined},
   {label:'删除当前挡位',graphic:element('span','peripheral-stage-number',icon('minus')),selected:false,
    focusKey:'peripheral-dpi-delete',ariaLabel:'删除当前挡位',
    press:canChange&&count>1&&bindings.remove&&session?.removeDpiStage?()=>session.removeDpiStage?.():undefined},
  );
 }
 return modeCard(control.label,stageOptions,format(control,active));
}

function declaredControls(model:PluginModel,stack:HTMLElement,session?:DetailSession,ended?:()=>void){
 const view=model.view;
 const controls=new Map(model.controls.map(c=>[c.id,c]));
 const used=new Set([view?.connection,view?.battery]);
 const offline=view?.connection && session?.display(view.connection)!==view.online;
 const blocked=(key:string)=>{
  const rule=view?.rules[key];
  return !!offline || !!rule&&!rule.allowed.some(v=>v===session?.display(rule.source));
 };
 const toggle=(c:PluginControl)=>{
  const reading=session?.display(c.id),disabled=blocked(c.id);
  return settingRow(c.label,c.id,typeof reading==='boolean'?reading:undefined,value=>session?.write(c,value),disabled);
 };
 function render(item:ViewItem):HTMLElement|undefined{
  const items=item.controls.map(id=>controls.get(id)).filter(c=>c!==undefined);
  const [c,second]=items;if(!c)return;
  for(const control of items)used.add(control.id);
  const stages=view?.stages;
  const active=stages && session?.display(stages.active);
  const index=c.id===stages?.value && typeof active==='number'?active:undefined;
  switch(item.kind){
   case 'hidden':return;
   case 'control':return deviceControl(c,session,blocked(c.id));
   case 'choices':return choiceCard(c,item,session,blocked(c.id));
   case 'rate':return pollingRateCard(c,session,blocked(c.id));
   case 'stages':return stages?dpiStagesCard(c,stages,controls.get(stages.value)?.unit,blocked(c.id),stages.count?controls.get(stages.count):undefined,session):deviceControl(c,session);
   case 'stepper':{
    const slot=index && stages?controls.get(stages.slots[index-1]):undefined;
    return dpiCard(slot?.kind==='range'?slot:c,session,ended,index,(index!==undefined&&!!session?.dpiStageListUpdating)||blocked(c.id),item.quickStep??undefined,c.label,c.id);
   }
   case 'switches':return element('section','native-card peripheral-switch-card',...items.map(toggle));
   default:{
    const time=session?.display(c.id);
    const formatted=(n:number)=>item.offLabel&&n===0?item.offLabel:
     item.suffix!=null||item.scale!=null?String(Number((n*(item.scale??1)).toFixed(item.scale && item.scale>1?0:2)))+(item.suffix??''):format(c,n);
    const card=rangeCard(c,session,ended,{brightness:item.kind==='brightness',discrete:item.kind==='discrete',minimum:item.minimum??undefined,
     blocked:blocked(c.id)||!!item.offLabel&&time===0,editableWithoutReading:!!view?.rules[c.id]?.scoped,format:formatted});
    if(item.kind==='sleep'){
     card.classList.add('peripheral-sleep-card');
     if(second)card.append(toggle(second));
     else if(item.offLabel){
      const range=c.ranges?.[0];
      if(session && typeof time==='number' && time>0)keyboardSleepTimes.set(session,time);
      card.append(settingRow(item.offLabel,c.id+'-off',typeof time==='number'?time===0:undefined,
       checked=>session?.write(c,checked?0:keyboardSleepTimes.get(session)??(range?.min||range?.step||1)),!!offline));
     }
    }
    return card;
   }
  }
 }
 for(const section of view?.sections??[]){
  const cards=section.items.map(render).filter(card=>card!==undefined);
  if(cards.length){if(section.title)stack.append(element('h3','device-section-title',section.title));stack.append(...cards);}
 }
 for(const c of model.controls)if(!used.has(c.id))stack.append(deviceControl(c,session,blocked(c.id)));
}

export function declaredPeripheralDetail(
 model:PluginModel, session:DetailSession|undefined, back:()=>void, interactionEnded?:()=>void,
):HTMLElement {
 const header=deviceDetailHeader(model.name,back,'返回设备','peripheral-back');
 header.classList.add('peripheral-detail-header');
 const state=connection(session,model);
 const status=element('span','peripheral-link-status',state.label);
 status.dataset.online=String(state.online);
 const summary=element('div','peripheral-summary',status,model.view?.battery?peripheralBattery(session?.display(model.view.battery)):null);
 const hero=element('div','peripheral-product-hero',peripheralArtwork(model.artwork),summary);
 const stack=element('div','device-card-stack peripheral-controls');
 declaredControls(model,stack,session,interactionEnded);
 const body=element('div','device-page-scroll',hero,element('div','device-controls-region',stack));
 const page=element('section','device-page peripheral-page declared-peripheral-detail-layout declared-peripheral-detail',header,body);
 page.dataset.model=model.id;
 if(isKeyboard(model))page.dataset.peripheralType='keyboard';
 page.setAttribute('aria-label',model.name);
 return deviceSurfaces(page);
}

export function peripheralStage(_plugin:InstalledPlugin, endpoint:PluginEndpoint, model:PluginModel,
 controller:PluginsController, close:()=>void, interactionEnded?:()=>void):HTMLElement {
 const session=controller.sessions.get(endpoint.id);
 const rich=!!model.view;
 let stage:HTMLElement;
 if(session?.detailState==='ready'){
  const page=rich?declaredPeripheralDetail(model,session,close,interactionEnded):genericPeripheralDetail(model,session,close);
  stage=element('div','device-stage',page);
 }else{
  stage=session?.detailState==='unavailable'
   ?deviceUnavailableStage(model.name,(!session.offline && session.observed.size)?'暂时无法读取设备设置。':'设备未连接',close,'返回设备','peripheral-back')
   :deviceOpeningStage(model.name,close,'返回设备','peripheral-back');
  if(rich)stage.firstElementChild?.classList.add('declared-peripheral-detail-layout');
 }
 stage.classList.add('peripheral-stage');
 stage.dataset.peripheralEndpoint=endpoint.id;
 return stage;
}

function genericPeripheralDetail(model:PluginModel,session:DetailSession,close:()=>void):HTMLElement {
 const header=deviceDetailHeader(model.name,close,'返回设备','peripheral-back');
 const body=element('div','device-page-scroll device-controls-region');
 const stack=element('div','device-card-stack peripheral-controls');
 const state=connection(session,model);
 const read=button('重新读取','button button-secondary',()=>void session.load());
 read.dataset.focusKey='peripheral-read';read.disabled=!session.initialReadComplete;
 const hero=element('section','native-card peripheral-hero',peripheralArtwork(model.artwork),
  element('span','peripheral-connection',state.label),read);
 stack.append(hero);
 stack.append(...model.controls.map(control=>deviceControl(control,session)));
 body.append(stack);
 const page=element('section','device-page device-surfaces peripheral-page',header,body);
 page.setAttribute('aria-label',model.name);
 return page;
}
