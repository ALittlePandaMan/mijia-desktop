import {inlineSwitch} from '../ui-kit/controls/inline-switch';
import {deviceSurfaces} from './device-surfaces';
import {deviceChannelPicker} from './device-channel-picker';
import type { Device, DevicePanel, Json } from '../types';
import { button, element } from './dom';
import { icon,officialIcon } from '../icons';
import { isDryerPanel, washerFields, washerFieldText, washerMinutes, type WasherConfigReport, type WasherDraft, type WasherProgram } from '../washer';
import type {WasherCommands} from '../washer-commands';
import {deviceLoading} from './device-loading';
import {mountModal} from '../ui-kit/overlays/modal';
import {choiceList} from '../ui-kit/overlays/choice-list';
import {washerHomeStatus,washerProgramsLocked,washerRuntimeFinish,washerRuntimeMode,type WasherRuntimeSnapshot} from '../washer-runtime';
import {reservationPicker} from './reservation-picker';
import {actionFooter,footerButton} from './action-footer';

export type WasherView='home'|'more'|'program'|'runtime';
interface Props {
 device:Device;panel:DevicePanel;report?:WasherConfigReport;programs:WasherProgram[];draft?:WasherDraft;view:WasherView;loading:boolean;
 back:()=>void;home:()=>void;more:()=>void;select:(program:WasherProgram)=>void;change:(draft:WasherDraft)=>void;refresh:()=>void;
 commands:WasherCommands;reservationOpen?:boolean;order?:()=>void;reserve?:(at:number)=>void;cancelOrder?:()=>void;start:()=>void;confirm:()=>void;
 artwork?:()=>HTMLElement;runtime?:WasherRuntimeSnapshot;runtimeReadAt?:number;openRuntime?:()=>void;powerControl?:HTMLElement;
 modeOnly?:boolean;modeSetting?:{selected:boolean;disabled:boolean;apply:()=>void};
 drums?:{siid:number;label:string;status?:string;selected:boolean;select:()=>void}[];
}
/** Original standard-plugin static SVG assets, selected by verified program semantics. */
export function washerGlyph(name:string):HTMLElement {
 const span=element('span','washer-glyph');
 const names:Record<string,string>={smart:'WashLingYunSmartWash',quickWash:'WashQuick',dry:'WashDry',dryAirWash:'WashAir',followHeartWashDry:'PleasedWashDry',more:'WashMore',mix:'WashMix',spin:'WashSpin',delicateWash:'WashDelicate',heavyWash:'WashHeavy',rinseSpin:'WashRinseSpin',underwear:'WashUnderwear',wool:'WashWool',babyCare:'WashBaby',cotton:'WashCotton',degermingDry:'WashFungicidalMites',newClothesWash:'WashNewClothes',boiling:'WashHighTemperature',jacket:'WashJacket',jeans:'WashJeans',synthetic:'WashSynthetic',silk:'WashSilk',aromatherapyWash:'WashAromatherapy',drumClean:'WashDrumClean',intensive:'WashIntensive'};
 span.append(officialIcon('std:'+(names[name]??'WashMore')));
 return span;
}
export function washerStatusCard(title:string,description:string,state:string,open?:()=>void):HTMLElement{
 const card=open?button('','washer-home-status ui-card',open):element('div','washer-home-status ui-card');
 if(open)card.dataset.focusKey='washer-runtime-entry';
 const glyph=state==='paused'?'WashStatusCardPause':state==='completed'?'WashCompleted':state==='delay'?'WashDelayTimeBlue':'WashStatusCardDoing';
 card.append(element('span','washer-home-status-icon',officialIcon('std:'+glyph)),
  element('span','washer-home-status-copy',element('strong','',title),description?element('span','',description):null));
 if(open)card.append(icon('chevron'));
 return card;
}
interface WasherProgramTile {name:string;title:string;glyph:string;select:()=>void;disabled:boolean}
function washerProgramTile(tile:WasherProgramTile,list=false):HTMLButtonElement{
 const item=button('',list?'washer-more-row':'washer-program',tile.select);item.disabled=tile.disabled;item.dataset.program=tile.name;
 item.append(washerGlyph(tile.glyph),element('span','',tile.title));if(list)item.append(icon('chevron'));
 return item;
}
export function washerProgramGrid(tiles:WasherProgramTile[],more:()=>void,locked:boolean):HTMLElement{
 const grid=element('section','native-card washer-program-grid ui-card'),hasMore=tiles.length>6;
 for(const tile of hasMore?tiles.slice(0,5):tiles)grid.append(washerProgramTile(tile));
 if(hasMore){
  const item=washerProgramTile({name:'more',title:'更多',glyph:'more',select:more,disabled:locked});
  delete item.dataset.program;item.dataset.focusKey='washer-more-entry';grid.append(item);
 }
 return grid;
}
export function washerProgramList(tiles:WasherProgramTile[]):HTMLElement{
 return element('div','washer-more-list',...tiles.map(tile=>washerProgramTile(tile,true)));
}
export function washerHomeHero():HTMLElement{
 return element('div','washer-home-hero',element('i','washer-bubble bubble-one'),element('i','washer-bubble bubble-two'),element('i','washer-bubble bubble-three'));
}

export function washerParameterRow({id,label,value,disabled,chevron=true,press}:{
 id:string;label:string;value?:string|boolean;disabled:boolean;chevron?:boolean;press:()=>void;
}):HTMLButtonElement {
 if(typeof value==='boolean'){
  const toggle=inlineSwitch({label,checked:value,blocked:disabled,change:press},
   {className:'washer-parameter',trackClass:'device-toggle washer-parameter-toggle',content:element('span','',label)}).root;
  toggle.dataset.parameter=id;
  return toggle;
 }
 const row=button('','washer-parameter',()=>{if(!row.disabled)press();});
 row.disabled=disabled;
 row.dataset.parameter=id;
 row.append(element('span','',label));
 if(value!==undefined)row.append(element('span','washer-parameter-value',value));
 if(chevron)row.append(icon('chevron'));
 return row;
}
export function washerParameterChoices<T extends Json>(label:string,options:readonly {value:T;label:string}[],current:T,
 choose:(value:T)=>void,cancel:()=>void):HTMLElement {
 const dialog=element('section','washer-choice-dialog',element('h3','',label));
 const list=choiceList(label,'washer-choice-list','washer-choice',options,{checked:value=>value===current,choose});
 for(const [index,choice] of Array.from(list.root.children).entries()){
  if(choice instanceof HTMLButtonElement)choice.dataset.value=String(options[index].value);
 }
 dialog.append(list.root,button('取消','washer-choice-cancel',cancel));
 return mountModal({dialog,label,backdropClass:'washer-choice-backdrop',close:cancel}).root;
}
export function washerPage(props:Props):HTMLElement {
 const dryer=isDryerPanel(props.panel);
 const selected=props.programs.find(p=>p.name===props.draft?.program);
 const stage=element('div','device-stage'),page=element('section',`device-page page-washer${props.view==='home'?'':' washer-subpage'}${props.view==='program'?' washer-program-page':''}`);
 page.dataset.washerCommandState=props.commands.pending?'sending':props.commands.loading?'loading':props.commands.requestId?'uncertain':props.commands.preview?.canStart?'ready':'unavailable';
 if(dryer)page.dataset.presentationTemplate='dryer';
 const back=button('','page-icon-button',props.view==='home'?props.back:props.home,'back');back.setAttribute('aria-label',props.view==='home'?'返回家庭':dryer?'返回干衣机':'返回洗衣机');
 const title=props.view==='program'?selected?.title??(dryer?'烘干程序':'洗涤程序'):props.view==='more'?'更多':props.device.name;
 const zone=props.view!=='home'?props.drums?.find(d=>d.selected)?.label:undefined;
 page.append(element('header','device-page-header',back,element('div','device-page-title',element('h2','',title),zone?element('p','',zone):null)));
 const scroll=element('div',props.view==='program'?'device-page-scroll washer-program-scroll':'device-page-scroll');
 const runtime=props.runtime?.active?props.runtime:undefined;
 const locked=washerProgramsLocked(props.runtime)||!props.device.online||!!props.device.sharedReadOnly;
 const programTiles=props.programs.map(program=>({name:program.name,title:program.title,glyph:program.published?.glyph??program.name,
  select:()=>props.select(program),disabled:locked}));
 if(props.view==='home'){
  const hero=washerHomeHero(),content=element('div','washer-home-content',hero);
  const controls=props.programs.length||props.powerControl?element('div','washer-home-controls'):content;
  if(props.powerControl)controls.append(props.powerControl);
  if(props.drums){
   hero.classList.add('washer-drums-hero');
   if(props.artwork)hero.append(element('div','washer-drums-art',props.artwork()));
   controls.append(deviceChannelPicker('washer',props.drums.map(drum=>({...drum,id:drum.siid}))));
  }
  if(runtime){
   page.dataset.washerRunning='true';
   const mode=washerRuntimeMode(runtime,props.programs);
   const finish=washerRuntimeFinish(runtime,props.runtimeReadAt);
   const time=finish?'预计'+finish+(runtime.state==='delay'&&runtime.reservationStart?'开始':'完成'):['busy','paused'].includes(runtime.state)&&!runtime.weighing&&runtime.remainingMinutes!==null?`剩余${runtime.remainingMinutes}分钟`:undefined;
   const description=[mode,time].filter(Boolean).join(' | ');
   controls.append(washerStatusCard(washerHomeStatus(runtime),description,runtime.state,props.openRuntime));
  }
  if(programTiles.length)controls.append(washerProgramGrid(programTiles,props.more,locked));
  else if(props.loading&&!runtime&&!props.powerControl)content.append(deviceLoading(props.device.name,true));
  if(controls!==content)content.append(controls);
  scroll.append(content);
 }else if(props.view==='more'){
  scroll.append(washerProgramList(programTiles));
 }else if(selected&&props.draft){
  const draft=props.draft,fields=props.modeOnly?[]:washerFields(props.report,selected,props.panel,draft);
  const duration=washerMinutes(selected,fields);
  const hero=element('div','washer-program-hero',washerGlyph(selected.published?.glyph??selected.name));
  if(selected.autoTime||duration>0)hero.append(element('div','washer-program-time',selected.autoTime?'自动称重':`${duration} 分钟`));
  if(selected.autoTime)hero.append(element('p','','洗涤时间需根据衣物重量自动计算'));
  const rows=element('section','native-card washer-parameters');
  for(const field of fields.filter(f=>!f.hidden)){
   const toggle=typeof field.value==='boolean';
   rows.append(washerParameterRow({
    id:field.name,label:field.label,value:typeof field.value==='boolean'?field.value:washerFieldText(field),
    disabled:locked||field.disabled||props.commands.locked,chevron:!field.disabled,
    press:()=>props.change(toggle?{...draft,selector:undefined,values:{...draft.values,[field.name]:!field.value}}:{...draft,selector:field.name}),
   }));
  }
  scroll.append(hero);
  if(rows.childElementCount)scroll.append(rows);
  const footer=actionFooter('washer-program-footer');
  const needsRead=!!props.commands.requestId;
  const canStart=!locked&&props.commands.canStart;
  const schedule=selected.reservation,startTime=schedule?.kind==='start';
  const estimate=props.commands.preview?.estimatedMinutes??duration,lead=startTime?6:estimate+6;
  const earliest=schedule?schedule.min+Math.max(0,Math.ceil((lead-schedule.min)/schedule.step))*schedule.step:lead;
  const order=footerButton('预约',()=>props.order?.());
  order.classList.add('washer-program-order');
  order.dataset.focusKey='washer-program-order';
  order.disabled=!props.order||!selected.isOrder||!canStart||earliest>(schedule?.max??1440)||dryer&&estimate<=0;
  const start=footerButton(needsRead?'刷新状态':'开始',needsRead?props.confirm:props.start,'primary');
  start.classList.add('washer-program-start');
  start.disabled=needsRead?props.commands.pending:!canStart;
  if(!props.modeOnly){
   start.setAttribute('aria-busy',String(props.commands.pending));footer.append(order,start);page.append(footer);
  }else if(props.modeSetting){
   const mode=props.modeSetting;
   const apply=footerButton(mode.selected?'当前模式':'应用模式',mode.apply,'primary');
   apply.dataset.focusKey='washer-program-mode';
   apply.disabled=locked||mode.disabled||mode.selected;
   footer.append(apply);page.append(footer);
  }
  if(props.reservationOpen&&props.reserve&&props.cancelOrder){
   const now=Date.now()/1000;
   page.append(reservationPicker({
    startTime,durationMinutes:!startTime&&estimate>0?estimate:undefined,
    earliestAt:(schedule?Math.floor(now/60)*60:now)+earliest*60,blocked:order.disabled,close:props.cancelOrder,
    problem:at=>{
     const seconds=at-Date.now()/1000,minutes=Math.ceil(seconds/60);
     if(schedule){
      if(minutes<earliest||minutes>schedule.max||(minutes-schedule.min)%schedule.step!==0)return '请选择设备支持的预约时间。';
     }else if(seconds>86400)return '预约时间不能超过24小时。';
     else if(seconds<lead*60)return dryer?'完成时间须预留完整烘干时长。':'完成时间须预留完整洗涤时长。';
    },
    submit:at=>props.reserve?.(at*1000),
   }));
  }
  const field=fields.find(f=>f.name===draft.selector);
  if(field&&!locked&&!props.commands.locked){
   page.append(washerParameterChoices(field.label,field.choices.map(value=>({value,label:washerFieldText(field,value)})),field.value,
    value=>props.change({...draft,selector:undefined,values:{...draft.values,[field.name]:value}}),
    ()=>props.change({...draft,selector:undefined})));
  }
 }
 page.insertBefore(scroll,page.querySelector('footer'));stage.append(page);return deviceSurfaces(stage);
}
