import {inlineSwitch} from '../ui-kit/controls/inline-switch';

import {mountModal,dialogActions} from '../ui-kit/overlays/modal';
import {airerHero,airerLightCard,airerMotorCard,airerPositionCard} from './airer-controls';
import {airerPositionTarget,airerRailAllows,standardAirerLight,standardAirerRails} from '../airer-spec';
import type {SpecAirerCommands} from '../airer-spec-commands';
import type {PositionMotion} from '../position-motion';
import {numericValue} from '../panel-layout';
import {deviceSurfaces} from './device-surfaces';
import {deviceChannelPicker} from './device-channel-picker';
import type {Device,DevicePanel,Property,Json} from '../types';
import {airerNumber,airerProperty,airerStatus,airerNightReason,airerLiftReason,type AirerCommands,type AirerIntent,type AirerView} from '../airer';
import {element,button} from './dom';import {icon} from '../icons';import {renderControl} from './controls';import {deviceLoading} from './device-loading';import {purifierWheel} from './purifier-wheel';
type Commands=Pick<AirerCommands,'display'|'blocked'|'activeIntent'|'message'|'uncertain'|'adopt'|'motion'|'verifyMotion'>&{opening:Pick<AirerCommands['opening'],'showing'>};
function airerCaption(online:boolean,current:number|undefined,active?:AirerIntent,limit?:string,target?:number):string|undefined {
 if(!online)return '设备离线';
 const moving=active==='up'||active==='down';
 const movement=active==='up'?'上升中':active==='down'?'下降中':limit;
 const position=current===undefined?undefined:`当前位置${Math.round(current)}%`;
 if(!moving&&target!==undefined&&target!==current)return `目标位置${target}%`;
 return position??movement;
}

// Only the subtitle is interpolated. The slider always represents the device
// target and takes precedence in the subtitle for the duration of a gesture.
function positionCaption(status:string|undefined,motion?:PositionMotion){
 const node=element('p');
 let preview:number|undefined,animated:number|undefined;
 const paint=()=>{
  const value=preview!==undefined?'目标位置'+preview+'%':
    animated!==undefined?'模拟位置'+animated+'%':status??'';
  if(node.textContent!==value)node.textContent=value;
  node.hidden=!value;
 };
 const frame=(value:number)=>{
  const percent=motion?.local?Math.round(value):undefined;
  if(animated!==percent){animated=percent;paint();}
 };
 paint();
 if(motion?.local)frame(motion.position());
 return {node,frame,preview:(value:number|undefined)=>{preview=value;paint();}};
}

export function standardAirerPage(p:{device:Device;panel:DevicePanel;commands:Pick<SpecAirerCommands,'rail'|'activeIntent'|'error'|'select'|'lift'>&{readonly motion?:PositionMotion};cached:boolean;busy:boolean;artwork:()=>HTMLElement;
 back:()=>void;write:(property:Property,value:Json)=>void;changed:()=>void}):HTMLElement {
 const {commands,device}=p,selected=commands.rail;
 const rails=selected?standardAirerRails(p.panel):[],rail=rails.find(choice=>choice.motor.siid===selected?.motor.siid),phase=rail?.phase;
 const target=rail&&airerPositionTarget(p.panel,rail.motor.siid),targetValue=numericValue(target);
 const active=device.online?commands.activeIntent:undefined;
 const blocked=p.cached||p.busy||!device.online||!!device.sharedReadOnly||!!commands.error;
 const page=element('section','device-page page-airer');page.dataset.presentationTemplate='airer';
 const back=button('','page-icon-button',p.back,'back');back.setAttribute('aria-label','返回家庭');
 const position=p.cached?undefined:selected?.position??rail?.position;
 const limit=phase==='top'?'已到上限位':phase==='bottom'?'已到下限位':undefined;
 const status=airerCaption(device.online,position,active,limit,p.cached?undefined:targetValue);
 const motion=!p.cached&&active&&phase!=='blocked'&&rail?.fault!=='active'?commands.motion:undefined;
 const caption=positionCaption(status,motion);
 if(motion)queueMicrotask(()=>{if(caption.node.isConnected)motion.attachPosition(caption.node,caption.frame);});
 const title=element('div','device-page-title',element('h2','',device.name),caption.node);
 const body=element('div','device-page-scroll airer-content',element('div','airer-hero',element('div','airer-product-picture',p.artwork())));
 if(rails.length>1)body.append(deviceChannelPicker('airer',rails.map((choice,index)=>({
  id:choice.motor.siid,label:choice.label==='晾杆'?`晾杆 ${index+1}`:choice.label,
  selected:choice.motor.siid===rail?.motor.siid,select:()=>commands.select(choice.motor.siid),
 }))));
 if(rail?.fault==='active'||phase==='blocked')body.append(element('div','native-card airer-fault',element('strong','','晾杆当前不可运行')));
 body.append(airerMotorCard(active,intent=>!blocked&&!!rail&&airerRailAllows(rail,intent),intent=>commands.lift(intent)));
 if(target)body.append(airerPositionCard(target,{device,busy:blocked||rail?.fault!=='normal'||phase==='blocked',
  write:p.write,error:()=>{},interactionEnded:p.changed},caption.preview));
 const {power,brightness}=standardAirerLight(p.panel);
 const light=airerLightCard(power,brightness,{device,busy:blocked,write:p.write,error:()=>{},interactionEnded:p.changed});
 if(light)body.append(light);
 page.append(element('header','device-page-header',back,title),body);
 return deviceSurfaces(element('div','device-stage',page));
}
interface Props {device:Device;panel:DevicePanel;view:AirerView;commands:Commands;cached:boolean;busy:boolean;artwork:()=>HTMLElement;back:()=>void;home:()=>void;changed:()=>void;lift:(intent:AirerIntent)=>void;write:(p:Property,v:Json)=>void;night:()=>void;save:()=>void;compatibility:()=>void;refresh:()=>void;error?:string}
export function airerPage(p:Props):HTMLElement{
 const sourcePanel=p.panel;
 p={...p,panel:p.commands.display?.(p.panel)??p.panel};
 const stage=element('div','device-stage'),page=element('section',`device-page page-airer${p.view.page==='night'?' page-airer-night':''}`),header=element('header','device-page-header'),close=button('','page-icon-button',p.view.page==='night'?p.home:p.back,p.view.page==='night'?'close':'back');close.setAttribute('aria-label',p.view.page==='night'?'取消夜灯编辑':'返回家庭');
 const status=airerStatus(p.panel),blocked=p.busy||p.commands.blocked||p.cached||!p.device.online||!!p.device.sharedReadOnly;
 const title=element('div','device-page-title',element('h2','',p.view.page==='night'?'定时夜灯':p.device.name));header.append(close,title);page.append(header);stage.append(page);
 const body=element('div','device-page-scroll airer-content');page.append(body);
 if(p.view.page==='home'){
  const reported=airerNumber(sourcePanel,4,11,'current-position'),pos=!p.cached&&reported!==undefined&&reported>=0&&reported<=100?reported:undefined;
  const target=airerPositionTarget(sourcePanel,2),targetValue=numericValue(target);
  const active=p.device.online?p.commands.activeIntent:undefined;
  const caption=positionCaption(airerCaption(p.device.online,pos,active,undefined,p.cached?undefined:targetValue),
   active&&!p.cached?p.commands.motion:undefined);
  title.append(caption.node);
  body.append(airerHero({position:pos,motion:p.commands.motion,frame:caption.frame,finished:()=>void p.commands.verifyMotion()}));
  const fault=airerNumber(p.panel,2,1,'fault');
  if(fault!==undefined&&fault!==0)body.append(element('div','native-card airer-fault',element('strong','',fault===1?'晾杆遇阻':fault===2?'晾杆超重':'电机故障')));
  body.append(airerMotorCard(active,intent=>!blocked&&(!fault||intent==='pause')&&!airerLiftReason(p.panel,intent),p.lift));
  if(target)body.append(airerPositionCard(target,{device:p.device,busy:blocked||fault!==0||status===undefined,
   write:p.write,error:()=>{},interactionEnded:p.changed},caption.preview));
  const lightCard=airerLightCard(airerProperty(p.panel,3,1,'on','bool'),airerProperty(p.panel,3,3,'brightness','uint8'),
   {device:p.device,busy:blocked,write:p.write,error:()=>{},interactionEnded:p.changed});
  if(lightCard)body.append(lightCard);
 }else if(p.view.draft){
  const draft=p.view.draft.target,why=airerNightReason(draft),save=button('','page-icon-button',p.save,'check');save.setAttribute('aria-label','保存夜灯设置');save.disabled=blocked||!!why;header.append(save);
  const toggle=inlineSwitch({label:'定时夜灯',checked:draft.enabled,blocked,change:enabled=>{draft.enabled=enabled;p.changed();}},
   {className:'airer-night-row',trackClass:'device-toggle airer-toggle',content:element('span','','定时夜灯')});
  body.append(toggle.root);
  if(draft.enabled){for(const kind of ['start','end']as const){const hour=kind==='start'?draft.startHour:draft.endHour,minute=kind==='start'?draft.startMinute:draft.endMinute,b=button('','airer-night-row',()=>{p.view.picker={kind,hour,minute};p.changed();});b.disabled=blocked;b.dataset.focusKey=`airer-night-${kind}`;b.append(element('span','',kind==='start'?'开始时间':'结束时间'),element('span','airer-night-time',`${kind==='end'&&hour<=8?'次日 ':''}${String(hour).padStart(2,'0')}:${String(minute).padStart(2,'0')}`),icon('chevron'));body.append(b);}
   const source=airerProperty(p.panel,4,6,'brightness','uint8'),local=source?{...source,value:draft.brightness,code:0}:undefined,card=renderControl({name:'Slider',props:{property:local,label:'亮度',unit:'%',theme:'brightness'}},{device:p.device,busy:blocked,write:(_p,v)=>{if(typeof v==='number'){draft.brightness=v;p.changed();}},error:()=>{}});card.classList.add('airer-night-brightness');body.append(card);
  }body.append(element('p','airer-night-help','“定时夜灯”开启后，在该时间段内，开灯自动进入夜灯模式'));if(why)body.append(element('p','purifier-error',why));
 }
 if(p.commands.opening.showing)page.append(element('div','airer-pending',deviceLoading(p.device.name)));
 if(p.view.picker&&p.view.draft){const picker=p.view.picker,draft=p.view.draft.target,dialog=element('section','airer-time-picker');dialog.append(element('h3','',picker.kind==='start'?'开始时间':'结束时间'));const minutes=()=>picker.kind==='end'&&picker.hour===8?[0]:Array.from({length:60},(_,i)=>i),minute=purifierWheel('分',minutes(),picker.minute,v=>{picker.minute=v;},v=>String(v).padStart(2,'0')),hours=picker.kind==='start'?[17,18,19,20,21,22,23]:[17,18,19,20,21,22,23,0,1,2,3,4,5,6,7,8],hour=purifierWheel('时',hours,picker.hour,v=>{picker.hour=v;if(v===8)picker.minute=0;minute.setValues(minutes(),picker.minute);},v=>String(v).padStart(2,'0'));dialog.append(element('div','purifier-dnd-wheels',element('div','purifier-wheel-column',hour.node,element('span','purifier-wheel-unit','时')),element('div','purifier-wheel-column',minute.node,element('span','purifier-wheel-unit','分'))));const close=()=>{p.view.picker=undefined;p.changed();};dialog.append(dialogActions([button('取消','',close),button('确定','',()=>{if(picker.kind==='start'){draft.startHour=picker.hour;draft.startMinute=picker.minute;}else{draft.endHour=picker.hour;draft.endMinute=picker.minute;}close();})]));page.append(mountModal({dialog,label:picker.kind==='start'?'开始时间':'结束时间',backdropClass:'ui-modal-backdrop',close}).root);}
 
 return deviceSurfaces(stage);
}
