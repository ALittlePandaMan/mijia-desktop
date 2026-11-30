import {simpleLivingBindings,sofaMode,sofaModeLabel,type LivingCategory} from '../living-details';
import {numberedModeIcon,icon,type IconName} from '../icons';
import {booleanValue} from '../panel-layout';
import type {Device,DevicePanel} from '../types';
import {waterHeatingFrame} from './bathroom-page';
import type {ControlNode} from './controls';

const sofaGlyphs:Record<string,IconName>={
  off:'power',tv:'tv-digital',movie:'video',reading:'records',leisure:'leaf',daily:'sun',
  sleep:'moon',lieflat:'minus',lying:'minus',sitting:'device',reset:'refresh',music:'music',net:'link',memory:'check',
  game:'ptz',relax:'wind',yoga:'climate',stretch:'swing-horizontal',physiotherapy:'swing-vertical',
  manual:'edit',custom:'edit',customize:'edit',auto:'refresh',idle:'pause',
  slowwave:'fan-low',uniform:'fan-medium',ripple:'fan-high',
};
function sofaModeGraphic(description:string):Node|undefined {
 const key=description.toLowerCase().replace(/[\s_-]+/g,'');
 const minutes=/^(\d+)minutemassage$/.exec(key);
 if(minutes)return numberedModeIcon(Number(minutes[1]),'timer');
 const memory=/^(?:m|memory|custom)(\d+)$/.exec(key);
 if(memory)return numberedModeIcon(Number(memory[1]),'memory');
 const glyph=Object.hasOwn(sofaGlyphs,key)?sofaGlyphs[key]:undefined;
 if(glyph)return icon(glyph);
}

export function livingDetailPage(p:{device:Device;panel?:DevicePanel;category:LivingCategory;artwork:()=>HTMLElement;
  back:()=>void;control:(node:ControlNode)=>HTMLElement}):HTMLElement {
  if(p.category==='sofa'){
    const mode=sofaMode(p.panel);
    const cards=mode?[p.control({name:'Selector',props:{...mode,
      choiceLabel:(description,choice)=>sofaModeLabel(description,choice?.localizedDescription),
      choiceGraphic:sofaModeGraphic}})]:[];
    return waterHeatingFrame(p,p.category,cards);
  }
  const {powers,temperatures,remoteLocked}=simpleLivingBindings(p.panel,p.category);
  const cards:HTMLElement[]=[];
  for(const power of powers){
    const light=p.category==='mirror';
    const zone=powers.length>1?power.label.slice(0,2):'';
    cards.push(p.control({name:'Power',props:{...power,openLabel:light?'开灯':`开启${zone}`,closeLabel:light?'关灯':`关闭${zone}`,
      locked:remoteLocked&&booleanValue(power.property)!==true}}));
  }
  for(const {property,label} of temperatures){
    if(property.valueList)cards.push(p.control({name:'Selector',props:{property,label,locked:remoteLocked,
      choiceLabel:description=>`${property.valueList!.find(option=>option.description===description)?.value}℃`}}));
    else cards.push(p.control({name:'Slider',props:{property,label,unit:'℃',style:'temperature',locked:remoteLocked}}));
  }
  return waterHeatingFrame(p,p.category,cards);
}
