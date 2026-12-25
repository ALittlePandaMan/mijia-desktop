import {desktopActionShortcut} from '../daily-scope';
import {capabilityCategory, motionFeedback, speedNames, type CapabilityKind} from '../device-capabilities';
import {readingCorrection} from '../reading-units';
import {deviceUnit} from '../device-labels';
import {deviceReadingDisplay} from '../device-readings';
import {isSensorCategory} from '../sensor-presentation';
import {icon,type IconName} from '../icons';
import {switchPolicy} from '../switch-mode';
import type {Action,DevicePanel,Property,Service} from '../types';
import {renderControl,type ControlEnvironment, type ControlNode} from './controls';
import {element} from './dom';
import {modeOptionButton} from './mode-card';
import {airConditionerChoices,airConditionerFanControl} from './air-conditioner-controls';
import {propertyShapeReason} from '../ui-schema';
import {isReadableValue} from '../panel-layout';
import {curtainTransport} from './curtain-view';
import {curtainMotorValue,curtainMotorMeaning} from '../curtain-detail';
import {airerMotorCard} from './airer-controls';
import {airerRailAllows,airerIntents,standardAirerRails} from '../airer-spec';

function glyph(name: string): IconName {
  if (name === 'mute') return 'volume-off';
  if (name === 'volume') return 'volume';
  if (name === 'horizontal-swing') return 'swing-horizontal';
  if (name === 'vertical-swing') return 'swing-vertical';
  if (name.includes('temperature') || name.includes('heating')) return 'sun';
  if (name.includes('humidity') || name.includes('water')) return 'droplet';
  if (name.includes('light') || name === 'brightness') return 'light';
  if (name.includes('lock')) return 'shield';
  if (name.includes('delay') || name.includes('time')) return 'clock';
  if (name.includes('swing') || name.includes('fan') || name.includes('blow')) return 'wind';
  return 'power';
}
type StandardField = {
  panel:DevicePanel; service:string; property:Property;
  kind:CapabilityKind; label:string; primaryPower?:boolean;
};

function motionControl({panel,service,property,label}:StandardField,env:ControlEnvironment){
  const feedback=motionFeedback(panel,property.siid);
  if(!feedback||propertyShapeReason(property)||!property.access.includes('write'))return;
  const locked=env.busy||!env.device.online||!!env.device.sharedReadOnly||!isReadableValue(feedback);
  let card:HTMLElement|undefined;
  if(service==='curtain'){
    card=curtainTransport({device:env.device,label,locked,scope:property.siid,
      active:property.pending?curtainMotorMeaning(property,property.value??null):undefined,
      command:meaning=>{
        const value=curtainMotorValue(property,meaning);
        return value===undefined?undefined:{property,value};
      },write:env.write});
  }else if(service==='airer'){
    const rail=standardAirerRails(panel).find(r=>r.motor===property);
    if(!rail)return;
    const active=airerIntents.find(intent=>property.pending?
      rail.values[intent]!==undefined&&rail.values[intent]===property.value:rail.phase===intent);
    card=airerMotorCard(active,intent=>!locked&&airerRailAllows(rail,intent),
      intent=>env.write(property,rail.values[intent]!));
  }
  if(!card?.childElementCount)return;
  card.classList.add('device-control-unit');
  Object.assign(card.dataset,{siid:String(property.siid),piid:String(property.piid),control:'Motion',boundDeviceId:env.device.did});
  return card;
}

// All fallbacks use the same component and guards. Layout metadata can
// translate a caption, but can never turn a reading into an editable field.
export function standardControl(field:StandardField,env:ControlEnvironment):HTMLElement|undefined {
  const {panel,service,property,label}=field;
  if(field.kind==='command')return motionControl(field,env);
  const category=capabilityCategory(panel.specType);
  const policy=switchPolicy(panel,property);
  const disabledReason=policy.reason;
  const unit=deviceUnit(property.unit);
  const base={property,label,disabledReason};
  const climate=category==='air-conditioner'||category==='air-condition-outlet';
  let node:ControlNode|undefined;
  if(!property.access.includes('read'))return;
  if(field.kind==='reading'||!property.access.includes('write')||propertyShapeReason(property)){
    node={name:'Status',props:{property,label,unit,serviceName:service,correction:readingCorrection(panel,property),
      displayValue:deviceReadingDisplay(panel,property),showReportedSource:!isSensorCategory(category)}};
  }else if(field.kind==='power'||field.kind==='toggle'){
    const power=field.kind==='power'&&service!=='indicator-light';
    const prefix=field.primaryPower?'':label+' · ';
    node={name:'Power',props:{...base,glyph:glyph(service==='light'?'light':property.name),
      openLabel:power?prefix+'开启':label,closeLabel:power?prefix+'关闭':label}};
  }else if(climate&&service==='air-conditioner'&&property.name==='mode'){
    node=airConditionerChoices(property,'mode',!!disabledReason);
  }else if(climate&&['air-conditioner','fan-control'].includes(service)&&speedNames.includes(property.name)){
    node=airConditionerFanControl(property,!!disabledReason);
  }else if(field.kind==='range'){
    const theme=property.name==='brightness'?'brightness':property.name==='color-temperature'?'temperature':
      speedNames.includes(property.name)||property.name==='stepless-fan-level'?'fan':undefined;
    node={name:'Slider',props:{...base,unit,theme,
      style:property.name==='target-temperature'&&property.unit==='celsius'?'temperature':undefined}};
  }else{
    node={name:'Selector',props:base};
  }
  if(!node)return;
  const view=renderControl(node,env);
  view.classList.add('device-control-unit');
  view.dataset.boundDeviceId=env.device.did;
  if(field.kind==='power'&&policy.label)view.append(element('span','switch-mode-label',policy.label));
  return view;
}

export function standardShortcut(service:Service,action:Action,label:string,env:ControlEnvironment,
  submit:(action:Action)=>void,allowGeneric=false):HTMLButtonElement|undefined {
  if((!allowGeneric&&!desktopActionShortcut(service,action))||action.in.length||action.unsupportedReason||action.siid!==service.siid||
    ![action.siid,action.aiid].every(id=>Number.isSafeInteger(id)&&id>0&&id<=0xffffffff)||
    service.actions.filter(a=>a.aiid===action.aiid).length!==1)return;
  const name=action.name;
  const glyph:IconName=name==='turn-off'||name==='turn-on'||name==='toggle'?'power':name==='play'?'speaker:play':
    name==='pause'?'speaker:pause':name==='previous'?'speaker:previous':name==='next'?'speaker:next':
    name.includes('stop')||name.includes('cancel')?'circle-off':'check';
  const control=modeOptionButton({label,graphic:icon(glyph),
    focusKey:'action-'+action.siid+'-'+action.aiid,
    press:env.device.online&&!env.device.sharedReadOnly&&!env.busy?()=>submit(action):undefined});
  Object.assign(control.dataset,{control:'Action',siid:String(action.siid),aiid:String(action.aiid),
    capabilityRole:service.name+'.'+action.name,boundDeviceId:env.device.did});
  return control;
}

export function shortcutCard(buttons:HTMLElement[]):HTMLElement {
  const grid=element('div','air-choices',...buttons);
  grid.style.setProperty('--choices',String(Math.min(4,buttons.length)));
  return element('section','native-card daily-actions device-control-unit',grid);
}
