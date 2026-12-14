import {airerIntents} from '../airer-spec';
import type {AirerIntent} from '../airer';
import {officialIcon} from '../icons';
import {modeOptionButton} from './mode-card';
import type {PositionMotion} from '../position-motion';
import type {Property} from '../types';
import {element} from './dom';
import {renderControl,type ControlEnvironment} from './controls';
import {controlHeading} from './control-heading';
import {deviceInlineSwitch} from './device-surfaces';

export function airerHero(o:{position?:number;motion:PositionMotion;frame?:(position:number)=>void;finished?:()=>void}):HTMLElement {
  const hero=element('div','airer-hero');
  const diagram=element('div','airer-diagram');
  diagram.innerHTML='<svg viewBox="0 0 360 160" role="img" aria-label="晾衣机示意图"><rect x="110" y="26" width="140" height="10" rx="2" fill="#f7f7f7"/><path class="airer-cables" stroke="#a7b4c8" stroke-width="1.4"/><g class="airer-rack"><rect x="16" y="0" width="328" height="4" rx="1" fill="#f7f7f7"/><rect x="84" y="-3" width="192" height="7" rx="2" fill="#f7f7f7"/><rect x="91" y="4" width="178" height="6" rx="2" fill="#f6f6f6"/>'
    +Array.from({length:23},(_,i)=>`<circle cx="${98+i*7.4}" cy="7" r="1.3" fill="#d0d2d5"/>`).join('')
    +'<g stroke="#b8bdc6" stroke-width="1.3">'+Array.from({length:13},(_,i)=>`<path d="M${38+i*23} 4v4"/>`).join('')+'</g></g></svg>';
  const rack=diagram.querySelector<SVGGElement>('.airer-rack')!, cables=diagram.querySelector('.airer-cables')!;
  const paint=(value:number)=>{
    const offset=46+value*.7;
    rack.style.transform=`translateY(${offset}px)`;
    cables.setAttribute('d',`M128 36V${offset}M232 36V${offset}`);
    hero.dataset.position=value.toFixed(2);
  };
  hero.append(diagram);paint(o.position??55);
  queueMicrotask(()=>{if(hero.isConnected)o.motion.attachPosition(hero,value=>{paint(value);o.frame?.(value);},o.finished);});
  return hero;
}

const motorPaths: Record<AirerIntent,string> = {
  up: 'M12 5.5 19 17H5Z',
  pause: 'M6.5 5v14m11-14v14',
  down: 'M12 18.5 5 7h14Z',
};

function activeMotorIcon(intent:AirerIntent):SVGSVGElement {
  const ns='http://www.w3.org/2000/svg';
  const graphic=document.createElementNS(ns,'svg'), path=document.createElementNS(ns,'path');
  graphic.classList.add('icon');
  graphic.setAttribute('viewBox','0 0 24 24');
  graphic.setAttribute('aria-hidden','true');
  path.setAttribute('d',motorPaths[intent]);
  path.setAttribute('fill','none');
  path.setAttribute('stroke','currentColor');
  path.setAttribute('stroke-linejoin','round');
  path.setAttribute('stroke-linecap','round');
  path.setAttribute('stroke-width','1.75');
  graphic.append(path);
  return graphic;
}

export function airerMotorCard(active:AirerIntent|undefined, permitted:(intent:AirerIntent)=>boolean, lift:(intent:AirerIntent)=>void):HTMLElement {
  const card=element('section','native-card airer-motor');
  card.setAttribute('aria-label','晾杆控制');
  const names={up:'上升',pause:'停止',down:'下降'};
  for(const intent of airerIntents){
    const selected=active===intent, enabled=permitted(intent);
    card.append(modeOptionButton({
      label:names[intent], selected, focusKey:`airer-${intent}`,
      graphic:selected?activeMotorIcon(intent):officialIcon(`airer:${intent}:${enabled?'nosel':'dis'}`),
      press:enabled?()=>lift(intent):undefined,
      decorate:control=>{control.classList.add('airer-motor-button');control.dataset.airerIntent=intent;},
    }));
  }
  return card;
}

export function airerPositionCard(property:Property,env:ControlEnvironment,previewValue?:(value:number|undefined)=>void):HTMLElement {
  const card=renderControl({name:'Slider',props:{property,label:'晾杆位置',unit:'%',theme:'airer-position',previewValue}},env);
  card.dataset.capabilityRole='airer.target-position';
  return card;
}

export function airerLightCard(power:Property|undefined,brightness:Property|undefined,env:ControlEnvironment):HTMLElement|undefined {
  if(!power&&!brightness)return;
  const on=power?.code===0&&(typeof power.value==='boolean'||power.value===0||power.value===1)?!!power.value:undefined;
  let toggle:HTMLButtonElement|undefined;
  if(power){
    const enabled=!env.busy&&on!==undefined&&env.device.online&&!env.device.sharedReadOnly&&power.access.includes('write');
    toggle=deviceInlineSwitch('照明开关',on,checked=>env.write(power,power.format==='bool'?checked:Number(checked)),!enabled);
    toggle.classList.add('airer-light-switch');
    toggle.dataset.focusKey='airer-light';
  }
  const headingAction=toggle&&{button:toggle};
  if(!brightness){
    const heading=controlHeading('照明',{className:'native-slider-heading',inputCard:true});
    heading.setAction(headingAction);
    return element('section','native-card airer-light airer-light-simple',heading.root);
  }
  const card=renderControl({name:'Slider',props:{property:brightness,label:'照明',unit:brightness.valueList?'':'%',theme:'illumination',
    discrete:!!brightness.valueList,choiceLabel:description=>brightness.valueList?.find(c=>c.description===description)?.localizedDescription??description,
    disabledReason:power&&on!==true?'照明已关闭':undefined,headingAction}},env);
  card.classList.add('airer-light');
  return card;
}
