import {readingRow,readingSummary} from '../../ui-kit/layout/readings';
import widgetIcons from '../../../plugins/contract/data/widget-icons.json';
import { missingReadingText } from '../../logic';
import {pluginEndpointModel} from '../../peripheral-model';
import type {ViewItem,StageBindings} from '../../plugin-extensions';
import {declaredRanges,internalAutomationControl,pluginTasks} from '../../plugin-control-bindings';
import type {InstalledPlugin, PeripheralControls, PluginControl, PluginEndpoint, PluginModel, PluginsController, PluginTick} from '../../plugins';
import type {Json} from '../../types';
import {icon,productIcon,type IconName} from '../../icons';
import {button, element} from '../dom';
import {deviceDetailHeader,deviceOpeningStage,deviceUnavailableStage} from '../device-loading';
import {controlHeading,controlHeadingDivider} from '../control-heading';
import {mountModeCard,type ModeOption} from '../mode-card';
import {brightnessSurface,setRangeReadout,temperatureSurface} from '../adjustment-surfaces';
import {deviceInlineSwitch,deviceSurfaces} from '../device-surfaces';
import {mountRange,rangeCardShell,rangeInput,type RangeState} from '../../ui-kit/controls/range-card';
import {registerComponent} from '../../ui-kit/component-tree';
import {cardStack,controlRegion,detailPage,groupedHeaderMetric,settingRow as settingRowView} from '../../ui-kit/layout/detail';
import {inlineSwitch} from '../../ui-kit/controls/inline-switch';
import {batteryPercentage,peripheralArtwork,peripheralCard,updatePeripheralCard,type PeripheralCardStatus} from '../peripheral-card';
import {automationControl,colorControl,curveControl} from '../plugin-controls';
import '../peripheral-room.css';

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
 const values=model.controls.filter(control=>['switch','enum','range'].includes(control.kind)).flatMap(control=>{
  const value=session.display(control.id);
  return value===undefined||value===null?[]:[format(control,value)];
 });
 return values.join(' · ')||((!session.offline && session.observed.size)?'在线':missingReadingText);
}

type DetailSession=Pick<PeripheralControls,'display'|'observed'|'write'|'load'|'initialReadComplete'|'numericDraft'|'setNumericDraft'>
 & Partial<Pick<PeripheralControls,'controlObservation'|'dpiStageListUpdating'|'canChangeDpiStageList'|'removeDpiStage'|'trigger'|'actionPending'|'automationActive'|'automationBusy'|'setAutomation'|'taskActive'|'taskBusy'|'needsHardwareAuthorization'>>;
const keyboardSleepTimes=new WeakMap<DetailSession,number>();

function connection(session?:DetailSession,model?:PluginModel){
 const binding=model?.view?.connection;
 if(binding && session?.observed.has(binding) && session.display(binding)!==model?.view?.online)return {label:'设备未连接',online:false,offline:true};
 if(session?.observed.size||model?.controls.length===0)return {label:'已连接',online:true,offline:false};
 const offline=!!session?.initialReadComplete;
 return {label:offline?'设备未连接':'正在读取',online:false,offline};
}

function peripheralBattery(reading:Json|undefined,charging=false):HTMLElement {
 const value=batteryPercentage(reading);
 const glyph=element('i','peripheral-battery-icon',charging?icon('bolt','peripheral-battery-bolt'):null);
 glyph.setAttribute('aria-hidden','true');
 if(charging)glyph.dataset.charging='true';
 if(value!==undefined)glyph.style.setProperty('--battery-fill',value);
 const label=value??missingReadingText;
 const battery=element('span','peripheral-battery',glyph,element('span','',label));
 battery.setAttribute('role','img');battery.setAttribute('aria-label','电量 '+label+(charging?'，正在充电':''));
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
   hasBattery:!!model.view?.battery,battery:model.view?.battery?session?.display(model.view.battery):undefined,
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

function presetChoices(kind:string,id:string,label:string,options:readonly ModeOption[],current?:string|null){
 const state={options,current};
 const component=mountModeCard(label,state);
 return registerComponent(component,JSON.stringify([kind,id,label,options.map(option=>option.focusKey)]),state);
}

function deviceControl(control:PluginControl, session?:DetailSession, blocked=false, ended?:()=>void,product=false):HTMLElement {
 const projected=session?.display(control.id);
 const key='peripheral-control-'+control.id;
 if(control.kind==='action'){
  const action=button(control.label,'device-action',()=>session?.trigger?.(control));
  action.disabled=blocked||!session?.observed.size||!session.trigger||!!session.actionPending?.(control.id);
  action.dataset.focusKey=key;
  return element('section','native-card peripheral-control',action);
 }
 if(control.kind==='curve'){
  const source=control.curve?.maximumControl;
  const maximum=source?session?.display(source):undefined;
  return curveControl(control,projected,blocked||!!source&&typeof maximum!=='number',
   points=>session?.write(control,points),typeof maximum==='number'?maximum:undefined,ended,session);
 }
 if(control.kind==='color'||control.kind==='palette')
  return colorControl(control,projected,blocked,value=>session?.write(control,value),product);
 if(control.kind==='enum'){
  const observedOptions=session?.observed.get(control.id)?.options;
  const choices=(control.options??[]).filter(option=>!observedOptions||observedOptions.includes(option.value));
  const card=presetChoices('enum',control.id,control.label,choices.map(({label,value})=>({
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
  const state={label:control.label,checked:typeof projected==='boolean'?projected:undefined,
   change:(value:boolean)=>session?.write(control,value),blocked};
  const toggle=inlineSwitch(state);
  toggle.root.dataset.focusKey=key;
  card.append(registerComponent(toggle,JSON.stringify(['peripheral-switch',control.id]),state));
  return card;
 }
 const input=document.createElement('input');
 input.type='number';input.className='peripheral-number';input.dataset.focusKey=key;
 input.setAttribute('aria-label',control.label);
 input.placeholder=missingReadingText;
 const ranges=declaredRanges(control,id=>session?.display(id));
 input.disabled=blocked||projected===undefined||!ranges.length;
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
 const canWrite=!blocked&&typeof current==='number';
 const reading=session?.observed.get(control.id);
 const declared=control.options??[];
 const options=reading?declared.filter(option=>!reading.options||reading.options.includes(option.value)):[];
 const ranked=declared.map(option=>option.value).sort((a,b)=>a-b);
 return presetChoices('polling-rate',control.id,control.label,options.map(({label,value})=>{
  const bars=element('span','peripheral-rate-bars');
  bars.setAttribute('aria-hidden','true');
  const strength=ranked.length===1?4:1+Math.round(3*ranked.indexOf(value)/(ranked.length-1));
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

interface DpiState {
 control:PluginControl;
 session?:DetailSession;
 ended?:()=>void;
 stage?:number;
 blocked:boolean;
 quickStep?:number;
 label:string;
}
function dpiBinding({control,session}:DpiState) {
 const clipped=declaredRanges(control,id=>session?.display(id));
 const ranges=clipped.length?clipped:control.ranges??[];
 const current=session?.display(control.id);
 return {slots:ranges.length?rangeSlots(ranges):undefined,current,
  available:typeof current==='number',blocked:!clipped.length};
}

function dpiCard(control:PluginControl,session?:DetailSession,interactionEnded?:()=>void,stage?:number,blocked=false,quickStep?:number,label=control.label,focusId=control.id):HTMLElement {
 const {root,heading}=rangeCardShell('air-temperature-card peripheral-dpi',label,{tag:'h3',className:'air-temperature-heading'});
 const initial={control,session,ended:interactionEnded,stage,blocked,quickStep,label};
 let state:DpiState=initial, binding=dpiBinding(initial);
 if(!binding.slots)return root;
 const slider=rangeInput('',label,'peripheral-control-'+focusId);
 const output=element('span');
 const move=(direction:1|-1)=>{
  const slots=binding.slots,index=slider.valueAsNumber;
  if(!slots||slider.disabled||(direction===1?index===slots.last:index===0))return;
  const next=state.quickStep===undefined?index+direction:slots.nearest(slots.valueAt(index)+direction*state.quickStep,direction);
  slider.value=String(direction===1?Math.max(index+1,next):Math.min(index-1,next));
  paint(slider,true);
  state.session?.write(state.control,slots.valueAt(slider.valueAsNumber));
 };
 const adjustment=quickStep===undefined?label:[quickStep,control.unit??label].join(' ');
 const surface=temperatureSurface(slider,output,move,['降低 '+adjustment,'提高 '+adjustment]);
 const outputTrack=output.parentElement!;
 surface.buttons[0].dataset.focusKey=slider.dataset.focusKey+'-minus';
 surface.buttons[1].dataset.focusKey=slider.dataset.focusKey+'-plus';
 root.append(surface.root);
 function paint(input:HTMLInputElement,preview:boolean){
  const slots=binding.slots,index=input.valueAsNumber;
  const reading=preview&&slots?slots.valueAt(index):binding.current;
  const value=binding.available&&typeof reading==='number'?
    reading.toLocaleString('zh-CN')+(state.control.unit?' '+state.control.unit:''):undefined;
  heading.setValue(state.stage===undefined?value??missingReadingText:'第 '+state.stage+' 挡');
  if(binding.available){if(!output.parentElement)outputTrack.append(output);}else output.remove();
  output.textContent=value??'';
  setRangeReadout(input,value);
  surface.setFill(slots?.last?index/slots.last*100:0);
  surface.buttons[0].disabled=input.disabled||index===0;
  surface.buttons[1].disabled=input.disabled||index===slots?.last;
 }
 function rangeState(next:DpiState):RangeState{
  const resolved=dpiBinding(next),last=resolved.slots?.last??0;
  return {bounds:[0,last,1],position:typeof resolved.current==='number'?resolved.slots?.nearest(resolved.current)??0:0,
   blocked:next.blocked||!resolved.available||!last||resolved.blocked,
   paint(input,preview){if(!preview){state=next;binding=resolved;}paint(input,preview);},
   commit(position){if(resolved.slots)next.session?.write(next.control,resolved.slots.valueAt(position));},ended:next.ended};
 }
 const handle=mountRange(root,slider,rangeState(initial));
 slider.addEventListener('keydown',event=>{
  if(event.key==='Escape'&&handle.gesture.active){event.stopPropagation();handle.gesture.cancel();return;}
  if(!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown'].includes(event.key))return;
  event.preventDefault();
  move(event.key==='ArrowRight'||event.key==='ArrowUp'?1:-1);
 });
 return registerComponent({root,update:(next:DpiState)=>handle.update(rangeState(next)),destroy:handle.destroy},
  JSON.stringify(['dpi',focusId,label,quickStep,control.unit]),initial);
}

function settingRow(label:string,key:string,value:boolean|undefined,change:(value:boolean)=>void,blocked=false){
 const state={label,checked:value,change,blocked};
 const handle=inlineSwitch(state);
 handle.root.dataset.focusKey='peripheral-control-'+key;
 registerComponent(handle,JSON.stringify(['peripheral-switch',key]),state);
 return settingRowView(label,handle.root,'peripheral-setting-row');
}

interface RangeOptions {
 brightness?:boolean;discrete?:boolean;blocked?:boolean;editableWithoutReading?:boolean;minimum?:number;format?:(value:number)=>string;
}
interface PeripheralRange {control:PluginControl;session:DetailSession|undefined;ended:(()=>void)|undefined;style:RangeOptions}

function rangeBinding({control,session,ended,style}:PeripheralRange) {
 const reported=session?.observed.get(control.id)?.options;
 const liveRange=(session?.controlObservation?.(control.id)??session?.observed.get(control.id))?.range;
 const values=control.kind==='enum'?control.options?.map(option=>option.value).filter(n=>
  (!reported||reported.includes(n))&&(style.minimum===undefined||n>=style.minimum)):undefined;
 const clipped=control.liveRange?(liveRange?[liveRange]:[]):declaredRanges(control,id=>session?.display(id),style.minimum);
 const bound=!!(control.minimumControl||control.maximumControl);
 const ranges=clipped.length||!bound?clipped:control.ranges??[];
 const range=ranges[0],slots=ranges.length>1?rangeSlots(ranges):undefined;
 if(!values?.length&&!range)return;
 const min=values||slots?0:range!.min;
 const max=values?values.length-1:slots?.last??range!.max;
 const current=session?.display(control.id);
 const index=typeof current==='number'?(values?values.indexOf(current):slots?slots.nearest(current):current):undefined;
 const available=index!==undefined&&index>=min&&index<=max&&(!slots||slots.valueAt(index)===current)&&(!range||!!values||!!slots||(index-min)%range.step===0);
 const disabled=(!available&&!style.editableWithoutReading&&!(bound&&typeof current==='number'))||!!style.blocked||min===max||bound&&!clipped.length;
 const valueAt=(position:number)=>values?.[position]??slots?.valueAt(position)??position;
 return {bounds:[min,max,values||slots?1:range!.step] as const,position:available?index:min,blocked:disabled,discrete:!!values||!!style.discrete,
  reading:(position:number,preview:boolean)=>{
   const visible=preview?valueAt(position):current;
   return typeof visible==='number'?style.format?.(visible)??format(control,visible):undefined;
  },commit:(position:number)=>session?.write(control,valueAt(position)),ended};
}

function rangeCard(control:PluginControl,session:DetailSession|undefined,ended:(()=>void)|undefined,style:RangeOptions={}):HTMLElement {
 const {root,heading}=rangeCardShell('native-slider-card device-slider-card peripheral-range',control.label,{tag:'h3',className:'native-slider-heading'});
 const initial={control,session,ended,style},base=rangeBinding(initial);
 if(!base){heading.setValue(missingReadingText);return root;}
 const slider=rangeInput(style.brightness?'':'native-slider'+(base.discrete?' native-discrete-slider':''),control.label,'peripheral-control-'+control.id);
 const rangeState=(next:PeripheralRange):RangeState=>{
  const data=rangeBinding(next);
  return { ...(data??{...base,blocked:true,commit:()=>{}}),
   paint(input,preview){
    const position=input.valueAsNumber, text=data?.reading(position,preview);
    const [min,max]=data?.bounds??base.bounds;
    heading.setValue(text??missingReadingText);
    setRangeReadout(input,text);
    input.style.setProperty('--fill',max===min?'0%':(position-min)/(max-min)*100+'%');
   }};
 };
 const handle=mountRange(root,slider,rangeState(initial));
 slider.addEventListener('keydown',event=>{
  if(event.key==='Escape'&&handle.gesture.active){event.stopPropagation();handle.gesture.cancel();}
 });
 root.append(style.brightness?brightnessSurface(slider):slider);
 return registerComponent({root,update:(next:PeripheralRange)=>handle.update(rangeState(next)),destroy:handle.destroy},
  JSON.stringify(['peripheral-range',control.id,control.label,style.brightness,base.discrete]),initial);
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

const optionIcons=new Set(widgetIcons);
function widgetIcon(name:string|undefined,product=false){
 if(name==='windows'||name==='macos')return systemMark(name==='macos');
 const glyph=name&&optionIcons.has(name)?name as IconName:'device';
 return product?productIcon(glyph):icon(glyph);
}
function choiceCard(control:PluginControl,item:ViewItem,session?:DetailSession,blocked=false,product=false):HTMLElement{
 const current=session?.display(control.id);
 const reading=session?.controlObservation?session.controlObservation(control.id):session?.observed.get(control.id);
 const reported=reading?.options;
 const reportedOnly=item.availableOptionsOnly||(product&&item.segments);
 const choices=(control.options??[]).filter(({value})=>!item.omit?.includes(value)&&(reportedOnly?!!reported?.includes(value):product||!reported||reported.includes(value)));
 const card=presetChoices(item.segments?'segments':'choices',control.id,control.label,choices.map(({label,value})=>{
  const name=item.icons?.[String(value)]??item.icons?.['*'];
  const graphic=widgetIcon(name,product);
  return {label,graphic:item.segments?undefined:graphic,selected:value===current,focusKey:'peripheral-control-'+control.id+'-'+value,
   press:typeof current==='number'&&!blocked&&(!reported||reported.includes(value))?()=>{
    const task=item.taskOption;
    if(task && value===current && session?.taskActive?.(task.id)!==(value===task.value)){
     void session?.setAutomation?.(value===task.value,task.id);
    }else session?.write(control,value);
   }:undefined};
 }),format(control,current));
 if(item.segments)card.classList.add('peripheral-options','product-segments');
 if(choices.length===6)card.classList.add('product-six-choices');
 return card;
}

function dpiStagesCard(control:PluginControl,bindings:StageBindings,unit:string|undefined,blocked:boolean,countControl?:PluginControl,session?:DetailSession):HTMLElement{
 const count=countControl&&session?.display(countControl.id);
 const liveCount=countControl&&session?.observed.get(countControl.id)?.value;
 const changingCount=session?.dpiStageListUpdating??(typeof count==='number'&&count!==liveCount);
 const selected=session?.display(control.id);
 const active=typeof selected==='number'&&typeof count==='number'?Math.min(selected,count):selected;
 const online=!blocked;
 const reportedChoices=session?.observed.get(control.id)?.options;
 const choices=typeof count==='number'
  ?(control.options??[]).filter(option=>option.value<=count).map(option=>option.value)
  :reportedChoices??(control.options??[]).map(option=>option.value);
 const stageOptions=choices.map(stage=>{
  const value=changingCount&&stage===count&&typeof liveCount==='number'&&count>liveCount
   ?session?.display(bindings.slots[Number(selected)-1]):session?.display(bindings.slots[stage-1]);
  const label=typeof value==='number'?value.toLocaleString('zh-CN')+(unit?' '+unit:''):missingReadingText;
  return {label,graphic:element('span','peripheral-stage-number',String(stage)),selected:stage===active,
   focusKey:'peripheral-control-'+control.id+'-'+stage,ariaLabel:'第 '+stage+' 挡，'+label,
   press:typeof selected==='number'&&!changingCount&&online&&(!reportedChoices||reportedChoices.includes(stage))?()=>session?.write(control,stage):undefined};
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
 return presetChoices('dpi-stages',control.id,control.label,stageOptions,format(control,active));
}

function taskInChoices(model:PluginModel,id:string){
 return model.view?.sections?.some(section=>section.items.some(item=>item.taskOption?.id===id));
}

function declaredAutomation(id:string,task:PluginTick,online:boolean,session?:DetailSession){
 if(!session?.setAutomation)return null;
 const guard=task.guard;
 const active=session.taskActive?.(id)??(id==='default'&&!!session.automationActive);
 const busy=session.taskBusy?.(id)??(id==='default'&&!!session.automationBusy);
 return automationControl(task.label,active,busy||!online||!active&&task.writes.some(control=>session.needsHardwareAuthorization?.(control))||!!guard&&session.display(guard.control)!==guard.value,
  enabled=>void session.setAutomation?.(enabled,id));
}

function declaredControls(model:PluginModel,stack:HTMLElement,session?:DetailSession,ended?:()=>void){
 const view=model.view;
 const visible=model.controls.filter(control=>!internalAutomationControl(model,control.id));
 const controls=new Map(visible.map(c=>[c.id,c]));
 const headerBattery=(view?.headerLayout??view?.productHeader)?.battery;
 const used=new Set([view?.connection,view?.battery,headerBattery?.level,headerBattery?.charging]);
 const offline=view?.connection && session?.display(view.connection)!==view.online;
 const allowed=(key:string):boolean=>{
  const rule=view?.rules[key];
  return !rule || rule.allowed.some(v=>v===session?.display(rule.source)) && allowed(rule.source);
 };
 const blocked=(key:string)=>!!offline || !!controls.get(key)?.readOnly || !!session?.needsHardwareAuthorization?.(key) || !allowed(key);
 const toggle=(c:PluginControl)=>{
  const reading=session?.display(c.id),disabled=blocked(c.id);
  return settingRow(c.label,c.id,typeof reading==='boolean'?reading:undefined,value=>session?.write(c,value),disabled);
 };
 function render(item:ViewItem):HTMLElement|undefined{
  const items=item.controls.map(id=>controls.get(id)).filter(c=>c!==undefined);
  const [c,second]=items;if(!c)return;
  for(const control of items)used.add(control.id);
  const header=item.headerSwitch;
  if(Array.isArray(header))for(const id of header)used.add(id);
  else if(header)used.add(header);
  if(item.headerReading)used.add(item.headerReading);
  if(item.when?.some(rule=>!rule.allowed.some(value=>value===session?.display(rule.source))))return;
  if(item.requiresReading&&items.some(control=>session?.display(control.id)==null))return;
  const stages=view?.stages;
  const active=stages && session?.display(stages.active);
  const index=c.id===stages?.value && typeof active==='number'?active:undefined;
  switch(item.kind){
   case 'hidden':return;
   case 'control':return deviceControl(c,session,blocked(c.id),ended,!!view?.productHeader);
   case 'readings':return element('section','native-card plugin-reading-list',...items.map(reading=>{
    const name=item.icons?.[reading.id]??item.icons?.['*'];
    const glyph=element('span','device-function-disc',widgetIcon(name));
    glyph.setAttribute('aria-hidden','true');
    const state={label:reading.label,value:format(reading,session?.display(reading.id))};
    return registerComponent(readingRow(state,glyph,'plugin-reading-row'),JSON.stringify(['reading',reading.id,name]),state);
   }));
   case 'readingSummary':{
    const heading=controlHeading(item.title??c.label,{tag:'h3'});
    const name=item.headerReading?session?.display(item.headerReading):undefined;
    if(typeof name==='string')heading.setValue(name);
    return readingSummary(heading.root,items.map(reading=>{
     const current=session?.display(reading.id);
     const value=typeof current==='number'?current.toLocaleString('zh-CN'):typeof current==='string'?current:undefined;
     return {label:reading.label,value,unit:reading.unit};
    }));
   }
   case 'choices':return choiceCard(c,item,session,blocked(c.id),!!view?.productHeader);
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
       checked=>session?.write(c,checked?0:keyboardSleepTimes.get(session)??(range?.min||range?.step||1)),blocked(c.id)));
     }
    }
    return card;
   }
  }
 }
 for(const section of view?.sections??[]){
  const cards=section.items.flatMap(item=>{
   const card=render(item);
   if(!card)return [];
   const header=item.headerSwitch;
   const observed=Array.isArray(header);
   const switchId=observed?header.find(id=>allowed(id)&&typeof session?.display(id)==='boolean'):header;
   const control=switchId&&controls.get(switchId);
   if(control){
    card.dataset.uiRebuild='';
    used.add(control.id);
    const value=session?.display(control.id);
    const toggle=deviceInlineSwitch(control.label,typeof value==='boolean'?value:undefined,
     value=>session?.write(control,value),blocked(control.id));
    toggle.dataset.focusKey='peripheral-control-'+control.id;
    const heading=card.querySelector('.control-heading');
    if(heading){
     heading.classList.add('plugin-header-switch');
     heading.append(observed?element('span','plugin-header-switch-caption',control.label,toggle):toggle);
    }
    else card.prepend(settingRow(control.label,control.id,typeof value==='boolean'?value:undefined,
     checked=>session?.write(control,checked),blocked(control.id)));
   }
   const anchored=pluginTasks(model).flatMap(([id,task])=>{
    if(taskInChoices(model,id)||!task.afterControl||!item.controls?.includes(task.afterControl))return [];
    const taskCard=declaredAutomation(id,task,!offline,session);
    return taskCard?[taskCard]:[];
   });
   return [card,...anchored];
  });
  if(cards.length){if(section.title)stack.append(element('h3','device-section-title',section.title));stack.append(...cards);}
 }
 for(const c of visible)if(!used.has(c.id)){
  stack.append(deviceControl(c,session,blocked(c.id),ended));
  for(const [id,task] of pluginTasks(model)){
   if(taskInChoices(model,id)||task.afterControl!==c.id)continue;
   const card=declaredAutomation(id,task,!offline,session);
   if(card)stack.append(card);
  }
 }
}

export function declaredPeripheralDetail(
 model:PluginModel, session:DetailSession|undefined, back:()=>void, interactionEnded?:()=>void,
):HTMLElement {
 const header=deviceDetailHeader(model.name,back,'返回设备','peripheral-back');
 header.classList.add('peripheral-detail-header');
 const state=connection(session,model);
 const status=element('span','peripheral-link-status',state.label);
 status.dataset.online=String(state.online);
 const battery=model.view?.battery?peripheralBattery(session?.display(model.view.battery)):null;
 const product=model.view?.productHeader;
 const layout=model.view?.headerLayout??product;
 const hero=element('div','peripheral-product-hero',peripheralArtwork(model.artwork));
 if(layout){
  const reading=(id:string,withLabel:boolean,separator=false)=>{
   const control=model.controls.find(c=>c.id===id);
   if(!control)return null;
   const value=session?.display(id);
   const formatted=typeof value==='number'?value.toLocaleString('zh-CN')+(control.unit?' '+control.unit:''):format(control,value);
   const glyph=layout.icons[id];
   const caption=withLabel||(!glyph&&!product)?control.label:glyph?widgetIcon(glyph,!!product):null;
   return groupedHeaderMetric(control.label,formatted,caption,separator?controlHeadingDivider():undefined);
  };
  const transport=model.connection==='bluetooth'?'蓝牙':model.connection==='usb'?'USB':undefined;
  const transportLabel=state.online&&transport?element('span','product-stat',product?null:controlHeadingDivider(),transport):null;
  const headerBattery=layout.battery;
  const headerBatteryLevel=headerBattery?session?.display(headerBattery.level):undefined;
  const batteryIndicator=headerBattery&&(!headerBattery.hideWhenUnavailable||batteryPercentage(headerBatteryLevel)!==undefined)
   ?peripheralBattery(headerBatteryLevel,session?.display(headerBattery.charging)===true):null;
  if(product)hero.prepend(header);
  else hero.classList.add('peripheral-split-header');
  if(layout.metrics.length)hero.append(element('div','product-temperatures',...layout.metrics.map((id,index)=>reading(id,true,!product&&index>0))));
  hero.append(element('div','product-status-bar',
   element('div','product-stats',status,transportLabel,product||headerBattery?null:battery),
   element('div','product-stats',...layout.status.map((id,index)=>reading(id,false,!product&&index>0)),batteryIndicator)));
 }else{
  const metrics=(model.view?.summary??[]).flatMap(id=>{
   if(id===model.view?.connection||id===model.view?.battery)return [];
   const control=model.controls.find(c=>c.id===id);
   if(!control)return [];
   return [element('span','plugin-summary-reading',element('span','',control.label),
    element('strong','',format(control,session?.display(id))))];
  });
  hero.append(element('div','peripheral-summary',status,battery));
  if(metrics.length)hero.append(element('div','plugin-summary-metrics',...metrics));
 }
 const stack=cardStack('peripheral-controls');
 for(const [id,task] of pluginTasks(model)){
  if(taskInChoices(model,id)||task.afterControl)continue;
  const card=declaredAutomation(id,task,state.online,session);
  if(card)stack.append(card);
 }
 declaredControls(model,stack,session,interactionEnded);
 const page=detailPage('peripheral-page declared-peripheral-detail-layout declared-peripheral-detail',product?null:header,hero,controlRegion(stack));
 if(product)page.classList.add('product-panel');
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
 const needsAuthorization=endpoint.systemBroker&&session&&!session.hardwareAuthorized;
 const authorization=needsAuthorization?hardwareAuthorization(session):undefined;
 if(session?.detailState==='ready'){
  const page=rich?declaredPeripheralDetail(model,session,close,interactionEnded):genericPeripheralDetail(model,session,close);
  if(authorization)page.querySelector('.peripheral-controls')?.prepend(authorization);
  stage=element('div','device-stage',page);
 }else{
  stage=session?.detailState==='unavailable'
   ?deviceUnavailableStage(model.name,(!session.offline && session.observed.size)?'暂时无法读取设备设置。':'设备未连接',close,'返回设备','peripheral-back')
   :deviceOpeningStage(model.name,close,'返回设备','peripheral-back');
  if(authorization&&session?.detailState==='unavailable'){
   const page=element('section','device-page',deviceDetailHeader(model.name,close,'返回设备','peripheral-back'),
    element('div','device-page-scroll',element('div','device-reading-status',authorization)));
   page.setAttribute('aria-label',model.name);stage=element('div','device-stage',page);
  }
  if(rich)stage.firstElementChild?.classList.add('declared-peripheral-detail-layout');
 }
 stage.classList.add('peripheral-stage');
 stage.dataset.peripheralEndpoint=endpoint.id;
 return stage;
}

function hardwareAuthorization(session:PeripheralControls){
 const authorize=button('授权硬件控制','button button-primary',()=>void session.authorizeHardware());
 authorize.disabled=session.hardwareBusy;
 authorize.dataset.focusKey='peripheral-authorize-hardware';
 return element('div','native-card',authorize,session.hardwareError?element('p','',session.hardwareError):null);
}

function genericPeripheralDetail(model:PluginModel,session:DetailSession,close:()=>void):HTMLElement {
 const header=deviceDetailHeader(model.name,close,'返回设备','peripheral-back');
 const body=element('div','device-page-scroll device-controls-region');
 const stack=cardStack('peripheral-controls');
 const state=connection(session,model);
 const read=button('重新读取','button button-secondary',()=>void session.load());
 read.dataset.focusKey='peripheral-read';read.disabled=!session.initialReadComplete;
 const hero=element('section','native-card peripheral-hero',peripheralArtwork(model.artwork),
  element('span','peripheral-connection',state.label),read);
 stack.append(hero);
 stack.append(...model.controls.map(control=>deviceControl(control,session,session.needsHardwareAuthorization?.(control.id))));
 body.append(stack);
 const page=element('section','device-page device-surfaces peripheral-page',header,body);
 page.setAttribute('aria-label',model.name);
 return page;
}
