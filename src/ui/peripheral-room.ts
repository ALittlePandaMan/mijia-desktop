import { missingReadingText } from '../logic';
import {pluginEndpointModel,usesModernLighting} from '../peripheral-model';
import {keyboardLightingAvailable} from '../mchose-lighting';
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

const isMchoseKeyboard=(model:PluginModel)=>model.deviceType==='keyboard'||model.controls.some(control=>control.id==='os-mode');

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
 const state=connection(session);
 if(!session||!state.online)return state.label;
 const values=model.controls.filter(control=>control.kind!=='reading').flatMap(control=>{
  const value=session.display(control.id);
  return value===undefined||value===null?[]:[format(control,value)];
 });
 return values.join(' · ')||(session.display('connection')==='在线'?'在线':missingReadingText);
}

type DetailSession=Pick<PeripheralControls,'display'|'observed'|'write'|'load'|'initialReadComplete'|'numericDraft'|'setNumericDraft'>
 & Partial<Pick<PeripheralControls,'dpiStageListUpdating'|'canChangeDpiStageList'|'removeDpiStage'>>;
const keyboardSleepTimes=new WeakMap<DetailSession,number>();

function connection(session?:DetailSession){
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
  const mchose=plugin.manifest.id==='mchose.hub';
  const state=connection(session);
  const status:PeripheralCardStatus={
   connection:state.online?'connected':state.offline?'disconnected':'reading',
   hasBattery:model.controls.some(control=>control.id==='battery'),battery:session?.display('battery'),
   caption:mchose?undefined:caption(model,session)};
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

function deviceControl(control:PluginControl, session?:DetailSession):HTMLElement {
 const projected=session?.display(control.id);
 const key='peripheral-control-'+control.id;
 if(control.kind==='enum'){
  const observedOptions=session?.observed.get(control.id)?.options;
  const choices=(control.options??[]).filter(option=>!observedOptions||observedOptions.includes(option.value));
  const card=modeCard(control.label,choices.map(({label,value})=>({
   label,
   selected:projected===value,focusKey:key+'-'+value,
   press:projected===undefined?undefined:()=>session?.write(control,value),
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
   value=>session?.write(control,value),session?.display('connection')==='离线');
  toggle.dataset.focusKey=key;
  card.append(toggle);
  return card;
 }
 const input=document.createElement('input');
 input.type='number';input.className='peripheral-number';input.dataset.focusKey=key;
 input.setAttribute('aria-label',control.label);
 input.placeholder=missingReadingText;
 input.disabled=projected===undefined;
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

function pollingRateCard(control:PluginControl,session?:DetailSession):HTMLElement {
 const current=session?.display(control.id);
 const canWrite=typeof current==='number'&&session?.display('connection')!=='离线';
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

function dpiCard(control:PluginControl,session?:DetailSession,interactionEnded?:()=>void,stage?:number,blocked=false,quickStep?:number):HTMLElement {
 const heading=controlHeading('DPI',{tag:'h3',className:'air-temperature-heading'});
 const card=element('section','native-card air-temperature-card peripheral-dpi',heading.root);
 const ranges=control.ranges??[];
 if(!ranges.length)return card;

 // Map one slider slot to each legal DPI setting, including across a gap or a new step size.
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

 const current=session?.display(control.id);
 const initial=typeof current==='number'?nearest(current):0;
 const available=typeof current==='number'&&valueAt(initial)===current;
 const slider=element('input');
 slider.type='range';slider.min='0';slider.max=String(last);slider.step='1';slider.value=String(initial);
 slider.disabled=blocked||!available||last===0||session?.display('connection')==='离线';
 slider.setAttribute('aria-label','DPI');
 slider.dataset.focusKey='peripheral-control-dpi';
 const output=available?element('span'):null;
 const commit=()=>session?.write(control,valueAt(slider.valueAsNumber));
 const move=(direction:1|-1)=>{
  const index=slider.valueAsNumber;
  if(slider.disabled||(direction===1?index===last:index===0))return;
  const next=quickStep===undefined?index+direction:nearest(valueAt(index)+direction*quickStep,direction);
  slider.value=String(direction===1?Math.max(index+1,next):Math.min(index-1,next));
  paint();commit();
 };
 const surface=temperatureSurface(slider,output,move,quickStep===undefined
  ?['降低 DPI','提高 DPI']:['降低 '+quickStep+' DPI','提高 '+quickStep+' DPI']);
 surface.buttons[0].dataset.focusKey=slider.dataset.focusKey+'-minus';
 surface.buttons[1].dataset.focusKey=slider.dataset.focusKey+'-plus';

 function paint(){
  const index=slider.valueAsNumber;
  const fraction=last?index/last:0;
  const text=available?valueAt(index).toLocaleString('zh-CN')+' '+(control.unit??'DPI'):undefined;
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

const rateId='polling-rate';
const effects:Record<number,IconName>={
 0:'power',1:'sun',2:'wind',3:'swing-horizontal',4:'light',5:'droplet',6:'fan',7:'refresh',8:'snowflake',
 10:'grid',11:'swing-vertical',12:'room',13:'volume',14:'volume',15:'fan',16:'droplet',17:'sun',
};

function settingRow(label:string,key:string,value:boolean|undefined,change:(value:boolean)=>void,blocked=false){
 const toggle=deviceInlineSwitch(label,value,change,blocked);
 toggle.dataset.focusKey='peripheral-control-'+key;
 return element('div','device-setting-row peripheral-setting-row',element('span','',label),toggle);
}

function mchoseRangeCard(control:PluginControl,session:DetailSession|undefined,ended: (()=>void)|undefined,style:{
 brightness?:boolean;discrete?:boolean;blocked?:boolean;editableWithoutReading?:boolean;minimum?:number;format?:(value:number)=>string;
}={}):HTMLElement {
 const title=controlHeading(control.label,{tag:'h3',className:'native-slider-heading'});
 const card=element('section','native-card native-slider-card device-slider-card peripheral-range',title.root);
 const values=control.kind==='enum'?control.options?.map(option=>option.value):undefined;
 const range=control.ranges?.[0];
 if(!values?.length&&!range){title.setValue(missingReadingText);return card;}
 const min=values?0:range!.min+Math.max(0,Math.ceil(((style.minimum??range!.min)-range!.min)/range!.step))*range!.step;
 const max=values?values.length-1:range!.max;
 const current=session?.display(control.id);
 const index=typeof current==='number'?(values?values.indexOf(current):current):undefined;
 const available=index!==undefined&&index>=min&&index<=max;
 const slider=element('input',style.brightness?'':'native-slider');
 if(!style.brightness&&(values||style.discrete))slider.classList.add('native-discrete-slider');
 slider.type='range';slider.min=String(min);slider.max=String(max);slider.step=String(values?1:range!.step);
 slider.value=String(available?index:min);
 slider.dataset.focusKey='peripheral-control-'+control.id;
 slider.setAttribute('aria-label',control.label);
 slider.disabled=(!available&&!style.editableWithoutReading)||!!style.blocked||min===max;
 const valueAt=()=>values?.[slider.valueAsNumber]??slider.valueAsNumber;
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

function mchoseChoices(control:PluginControl,session?:DetailSession,blocked=false,modern=false):HTMLElement{
 const current=session?.display(control.id);
 const reported=session?.observed.get(control.id)?.options;
 const choices=(control.options??[]).filter(({value})=>(control.id!=='lighting-mode'||modern||value!==19&&value!==21)&&(!reported||reported.includes(value)));
 return modeCard(control.label,choices.map(({label,value})=>{
  const graphic=control.id==='os-mode'?systemMark(value===2)
   :icon(control.id==='lighting-mode'?effects[value]??'light'
    :control.id==='dpi-light-mode'?(['power','sun','wind'] as const)[value]??'light'
    :control.id==='sensor-mode'?value===0?'leaf':'power':control.id==='lod'?'arrow':'device');
  return {label,graphic,selected:value===current,focusKey:'peripheral-control-'+control.id+'-'+value,
   press:typeof current==='number'&&!blocked?()=>session?.write(control,value):undefined};
 }),format(control,current));
}

function dpiStagesCard(control:PluginControl,countControl?:PluginControl,session?:DetailSession,canRemove=false):HTMLElement{
 const count=countControl&&session?.display(countControl.id);
 const liveCount=countControl&&session?.observed.get(countControl.id)?.value;
 const changingCount=session?.dpiStageListUpdating??(typeof count==='number'&&count!==liveCount);
 const selected=session?.display(control.id);
 const active=typeof selected==='number'&&typeof count==='number'?Math.min(selected,count):selected;
 const online=session?.display('connection')!=='离线';
 const reportedChoices=session?.observed.get(control.id)?.options;
 const choices=typeof count==='number'
  ?(control.options??[]).filter(option=>option.value<=count).map(option=>option.value)
  :reportedChoices??[];
 const stageOptions=choices.map(stage=>{
  const value=changingCount&&stage===count&&typeof liveCount==='number'&&count>liveCount
   ?session?.display('dpi-stage-'+selected):session?.display('dpi-stage-'+stage);
  const label=typeof value==='number'?value.toLocaleString('zh-CN')+' DPI':missingReadingText;
  return {label,graphic:element('span','peripheral-stage-number',String(stage)),selected:stage===active,
   focusKey:'peripheral-control-'+control.id+'-'+stage,ariaLabel:'第 '+stage+' 挡，'+label,
   press:typeof selected==='number'&&!changingCount&&online&&reportedChoices?.includes(stage)?()=>session?.write(control,stage):undefined};
 });
 if(countControl?.kind==='range'){
  const canChange=typeof count==='number'&&typeof active==='number'&&!changingCount&&online&&reportedChoices?.length===count&&session?.canChangeDpiStageList!==false;
  stageOptions.push(
   {label:'添加当前挡位',graphic:element('span','peripheral-stage-number',icon('plus')),selected:false,
    focusKey:'peripheral-dpi-add',ariaLabel:'添加当前挡位',
    press:canChange&&count<6?()=>session?.write(countControl,count+1):undefined},
   {label:'删除当前挡位',graphic:element('span','peripheral-stage-number',icon('minus')),selected:false,
    focusKey:'peripheral-dpi-delete',ariaLabel:'删除当前挡位',
    press:canChange&&count>1&&canRemove&&session?.removeDpiStage?()=>session.removeDpiStage?.():undefined},
  );
 }
 return modeCard(control.label,stageOptions,format(control,active));
}

function mchoseControls(model:PluginModel,stack:HTMLElement,session?:DetailSession,ended?:()=>void){
 const controls=new Map(model.controls.map(control=>[control.id,control]));
 const used=new Set(['connection','battery']);
 const online=session?.display('connection')!=='离线';
 const take=(id:string,render:(control:PluginControl)=>HTMLElement)=>{
  const control=controls.get(id);
  if(!control||used.has(id))return undefined;
  used.add(id);
  return render(control);
 };
 const add=(...cards:(HTMLElement|undefined)[])=>stack.append(...cards.filter(card=>card!==undefined));
 const section=(title:string,...cards:(HTMLElement|undefined)[])=>{
  if(cards.some(Boolean))add(element('h3','device-section-title',title),...cards);
 };
 const range=(id:string,style:Parameters<typeof mchoseRangeCard>[3]={})=>
  take(id,control=>mchoseRangeCard(control,session,ended,{...style,blocked:!online||style.blocked}));
 const options=(id:string,blocked=false)=>take(id,control=>mchoseChoices(control,session,!online||blocked,usesModernLighting(model)));
 const rate=()=>take(rateId,control=>pollingRateCard(control,session))
  ??take('polling-rate-reading',control=>deviceControl(control,session));
 function toggle(id:string,blocked=false,forced?:boolean){
  const control=controls.get(id);
  if(!control||control.kind!=='switch'||used.has(id))return undefined;
  const reading=session?.display(id);
  used.add(id);
  return settingRow(control.label,id,forced??(typeof reading==='boolean'?reading:undefined),
   value=>session?.write(control,value),blocked||!online);
 }
 const switchCard=(...rows:(HTMLElement|undefined)[])=>{
  const available=rows.filter(row=>row!==undefined);
  return available.length?element('section','native-card peripheral-switch-card',...available):undefined;
 };
 if(isMchoseKeyboard(model)){
  used.add('lighting-multicolor');
  const light=session?.display('lighting-mode');
  const available=(id:string)=>keyboardLightingAvailable(id,light,usesModernLighting(model));
  add(range('backlight-brightness',{brightness:true,blocked:!available('backlight-brightness'),editableWithoutReading:true,
   format:value=>(model.id==='g75-pro-24g'?Math.round(value/9*100):value)+'%'}),
  range('lighting-speed',{discrete:true,blocked:!available('lighting-speed'),editableWithoutReading:true,format:value=>value+' 挡'}),
  options('lighting-mode'),rate());
  const sleep=controls.get('sleep-time');
  if(sleep){
   const value=session?.display(sleep.id);
   const positiveStep=sleep.ranges?.[0];
   const minimum=positiveStep&&(positiveStep.min||positiveStep.step);
   if(session&&typeof value==='number'&&value>0)keyboardSleepTimes.set(session,value);
   const timeout=range(sleep.id,{minimum:1,blocked:value===0,format:time=>time===0?'永不休眠':time/2+' 分钟'});
   if(timeout){
    timeout.classList.add('peripheral-sleep-card');
    timeout.append(settingRow('永不休眠','sleep-never',typeof value==='number'?value===0:undefined,
     checked=>session?.write(sleep,checked?0:keyboardSleepTimes.get(session)??minimum??2),!online));
    add(timeout);
   }
  }
  const mac=session?.display('os-mode')===2;
  section('键盘设置',options('os-mode'),switchCard(toggle('win-lock',mac,mac?false:undefined)));
  section('高级',switchCard(toggle('top-speed')));
 }else{
  const stage=session?.display('dpi-stage');
  const count=session?.display('dpi-stage-count');
  const active=typeof count==='number'&&typeof stage==='number'?Math.min(count,stage):stage;
  const changingCount=session?.dpiStageListUpdating??(count!==session?.observed.get('dpi-stage-count')?.value);
  const selected=typeof active==='number'?controls.get('dpi-stage-'+active):undefined;
  const selectedRange=selected?.kind==='range'?selected:undefined;
  const quickDpiStep=model.probe==='a5-receiver'?100:undefined;
  for(const id of controls.keys())if(id.startsWith('dpi-stage-'))used.add(id);
  add(take('dpi',control=>dpiCard(selectedRange??control,session,ended,typeof active==='number'?active:undefined,changingCount,quickDpiStep)),
   take('dpi-stage',control=>dpiStagesCard(control,controls.get('dpi-stage-count'),session,controls.has('dpi-stage-remove'))),rate(),range('debounce'));
  const polling=session?.display(rateId);
  section('传感器',options('lod'),options('sensor-mode',typeof polling==='number'&&polling>1000),
   switchCard(toggle('motion-sync'),toggle('angle-snapping'),toggle('ripple-control')));
  const sleep=range('sensor-sleep-time',{blocked:session?.display('sensor-sleep-enabled')===false});
  const enabled=toggle('sensor-sleep-enabled');
  if(sleep&&enabled){sleep.classList.add('peripheral-sleep-card');sleep.append(enabled);}
  section('电源与连接',sleep??switchCard(enabled),switchCard(toggle('long-range')));
  const lamp=session?.display('dpi-light-mode');
  section('DPI 指示灯',options('dpi-light-mode'),
   range('dpi-light-brightness',{brightness:true,blocked:lamp!==1,format:value=>value*10+'%'}),
   range('dpi-light-speed',{discrete:true,blocked:lamp!==2,format:value=>value+' 挡'}));
 }
 for(const control of controls.values())if(!used.has(control.id))add(deviceControl(control,session));
}

export function mchoseDetail(
 model:PluginModel, session:DetailSession|undefined, back:()=>void, interactionEnded?:()=>void,
):HTMLElement {
 const header=deviceDetailHeader(model.name,back,'返回设备','peripheral-back');
 header.classList.add('peripheral-detail-header');
 const state=connection(session);
 const status=element('span','peripheral-link-status',state.label);
 status.dataset.online=String(state.online);
 const summary=element('div','peripheral-summary',status,peripheralBattery(session?.display('battery')));
 const hero=element('div','peripheral-product-hero',peripheralArtwork('mchose.hub',model.id),summary);
 const stack=element('div','device-card-stack peripheral-controls');
 mchoseControls(model,stack,session,interactionEnded);
 const body=element('div','device-page-scroll',hero,element('div','device-controls-region',stack));
 const page=element('section','device-page peripheral-page mchose-detail-layout mchose-detail',header,body);
 page.dataset.model=model.id;
 if(isMchoseKeyboard(model))page.dataset.peripheralType='keyboard';
 page.setAttribute('aria-label',model.name);
 return deviceSurfaces(page);
}

export function peripheralStage(plugin:InstalledPlugin, endpoint:PluginEndpoint, model:PluginModel,
 controller:PluginsController, close:()=>void, interactionEnded?:()=>void):HTMLElement {
 const session=controller.sessions.get(endpoint.id);
 const mchose=plugin.manifest.id==='mchose.hub';
 let stage:HTMLElement;
 if(session?.detailState==='ready'){
  const page=mchose?mchoseDetail(model,session,close,interactionEnded):genericPeripheralDetail(plugin,model,session,close);
  stage=element('div','device-stage',page);
 }else{
  stage=session?.detailState==='unavailable'
   ?deviceUnavailableStage(model.name,session.display('connection')==='在线'?'暂时无法读取设备设置。':'设备未连接',close,'返回设备','peripheral-back')
   :deviceOpeningStage(model.name,close,'返回设备','peripheral-back');
  if(mchose)stage.firstElementChild?.classList.add('mchose-detail-layout');
 }
 stage.classList.add('peripheral-stage');
 stage.dataset.peripheralEndpoint=endpoint.id;
 return stage;
}

function genericPeripheralDetail(plugin:InstalledPlugin,model:PluginModel,session:DetailSession,close:()=>void):HTMLElement {
 const header=deviceDetailHeader(model.name,close,'返回设备','peripheral-back');
 const body=element('div','device-page-scroll device-controls-region');
 const stack=element('div','device-card-stack peripheral-controls');
 const state=connection(session);
 const read=button('重新读取','button button-secondary',()=>void session.load());
 read.dataset.focusKey='peripheral-read';read.disabled=!session.initialReadComplete;
 const hero=element('section','native-card peripheral-hero',peripheralArtwork(plugin.manifest.id,model.id),
  element('span','peripheral-connection',state.label),read);
 stack.append(hero);
 stack.append(...model.controls.map(control=>deviceControl(control,session)));
 body.append(stack);
 const page=element('section','device-page device-surfaces peripheral-page',header,body);
 page.setAttribute('aria-label',model.name);
 return page;
}
