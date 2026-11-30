import {curtainExplicitlyPaused,curtainJourney,curtainMotorMeaning,curtainStatus} from '../curtain-detail';
import {CurtainMotion} from '../curtain-motion';
import type {PropertyOperations} from '../property-operations';
import type {Device,DevicePanel,Json,Property} from '../types';
import {openingLimit,openingPositionInput,openingPositionReading,windowOpenerCommand,windowOpenerRails,type WindowOpenerRail} from '../window-opener';
import type {ControlNode} from './controls';
import {curtainTransport} from './curtain-view';
import {deviceSurfaces} from './device-surfaces';
import {deviceUnavailablePage} from './device-unavailable';
import {button,element} from './dom';

type MovementOperation=Pick<NonNullable<ReturnType<PropertyOperations['get']>>,'pending'|'target'|'revision'|'outcome'>;
interface Props {
  device:Device;panel:DevicePanel;confirmed?:DevicePanel;locked:boolean;back:()=>void;
  motions:Map<number,CurtainMotion>;operation:(property:Property|undefined)=>MovementOperation|undefined;
  control:(node:ControlNode)=>HTMLElement;write:(property:Property,value:Json)=>void;
}

function windowControls(o:Props,rail:WindowOpenerRail,confirmed:WindowOpenerRail|undefined):HTMLElement {
  const label=rail.channel?`窗户 ${rail.channel.toUpperCase()}`:'开窗控制';
  const cards=element('div','device-card-stack',rail.channel?element('h3','window-opener-channel',label):null);
  const motor=o.operation(rail.motor),target=o.operation(rail.target);
  const fromMotor=!!motor&&motor.revision>(target?.revision??-1);
  const operation=fromMotor?motor:target;
  const raw=confirmed??rail;
  const current=openingPositionReading(raw.position);
  const recordedTarget=openingPositionReading(raw.target);
  const status=curtainStatus(raw.status);
  const motorMeaning=fromMotor&&rail.motor&&motor?curtainMotorMeaning(rail.motor,motor.target):undefined;
  const desired=fromMotor?openingLimit(rail,motorMeaning):typeof target?.target==='number'?target.target:undefined;
  const baseline=current??recordedTarget;
  const intent=motorMeaning??(desired!==undefined&&baseline!==undefined&&desired!==baseline?(desired>baseline?'open':'close'):undefined);
  const pending=!!operation?.pending;
  const motion=o.motions.get(rail.siid)??new CurtainMotion();
  o.motions.set(rail.siid,motion);
  const active=motion.selectCommand(o.device.online&&rail.online?{
    intent,position:current,status,revision:operation?.revision,pending,outcome:operation?.outcome,
    explicitlyPaused:curtainExplicitlyPaused(raw.status),
  }:undefined);
  const controls=curtainTransport({device:o.device,locked:o.locked||!rail.online,label,active,scope:rail.siid,
    command:meaning=>windowOpenerCommand(rail,meaning),write:o.write});
  if(controls.childElementCount)cards.append(controls);
  const property=rail.target??rail.position;
  if(!property)return cards;
  const goal=pending?desired:openingLimit(rail,status===1?'open':status===2?'close':undefined);
  motion.detach();
  motion.update(String(rail.siid),{
    position:baseline,target:baseline===undefined?undefined:goal??recordedTarget,
    status,journey:curtainJourney(raw.journey),pending,paused:motorMeaning==='pause',
    revision:operation?.revision,outcome:operation?.outcome,
  });
  if(motion.local&&!motion.moving&&!pending&&current!==undefined&&status!==1&&status!==2){
    motion.reconcile(current);
  }
  const projected=baseline!==undefined&&(pending||motion.moving&&(motion.local||status===1||status===2))
    &&motorMeaning!=='pause'?motion.target:undefined;
  const targetLabel=projected!==undefined&&projected!==current||current===undefined&&!!rail.target;
  const slider=o.control({name:'Slider',props:{
    property,theme:'curtain',curtainOpening:'single-left',unit:'%',
    label:targetLabel?'目标开度':'开窗位置',locked:!rail.online||o.locked,
    valueProperty:openingPositionInput(rail.target,rail.position),previewLabel:'目标开度',liveReadout:projected??current,
  }});
  cards.append(slider);
  const input=slider.querySelector<HTMLInputElement>('input');
  if(baseline!==undefined&&input&&!input.hasAttribute('data-unread')){
    const [min,max]=property.valueRange!;
    motion.attachPosition(slider,value=>{
      if(slider.dataset.interacting)return;
      const position=Math.min(max,Math.max(min,value));
      slider.dataset.displayPosition=position.toFixed(2);
      slider.style.setProperty('--curtain-progress',`${100*(position-min)/(max-min)}%`);
    });
  }
  return cards;
}

export function windowOpenerPage(o:Props):HTMLElement {
  const rails=windowOpenerRails(o.panel,o.device.controlServiceId);
  const confirmed=windowOpenerRails(o.confirmed,o.device.controlServiceId);
  for(const [siid,motion] of o.motions)if(!rails.some(rail=>rail.siid===siid)){motion.detach();o.motions.delete(siid);}
  if(!rails.length)return deviceUnavailablePage(o.device,o.back);
  const back=button('','page-icon-button',o.back,'back');
  back.setAttribute('aria-label','返回家庭');
  const controls=element('div','device-card-stack window-opener-controls',
    ...rails.map(rail=>windowControls(o,rail,confirmed.find(item=>item.siid===rail.siid))));
  const content=element('div','device-page-scroll device-controls-region window-opener-content',controls);
  const page=element('section','device-page page-curtain page-window-opener',
    element('header','device-page-header',back,element('div','device-page-title',element('h2','',o.device.name))),content);
  page.dataset.presentationTemplate='window-opener';
  return deviceSurfaces(element('div','device-stage',page));
}
