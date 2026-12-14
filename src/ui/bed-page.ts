import {bedCommandKey,bedCommandReady,bedControls,type BedCommand} from '../bed';
import {icon,numberedModeIcon,type IconName} from '../icons';
import type {Device,DevicePanel} from '../types';
import {waterHeatingFrame} from './bathroom-page';
import type {ControlNode} from './controls';
import {modeCard} from './mode-card';

const glyphs:Record<string,IconName>={
  阅读:'records',零重力:'wind',防打鼾:'moon',电视:'tv-digital',平躺:'minus',撑腰模式:'swing-vertical',
  护脊模式:'climate',养护模式:'leaf',观影:'video',电竞:'ptz',上升:'plus',下降:'minus',停止:'pause',
  助眠:'moon',深睡:'moon',睡眠:'moon',起床:'sun',放松:'leaf',拉伸:'swing-horizontal',
};

function selected(c:BedCommand){
  return 'property' in c&&!c.momentary&&c.property.code===0?c.property.value===c.value:undefined;
}
export function bedPage(p:{device:Device;panel?:DevicePanel;category:'bed'|'mattress';
  back:()=>void;control:(node:ControlNode)=>HTMLElement;disabled:boolean;artwork:()=>HTMLElement;send:(command:BedCommand)=>void}){
  const {axes,groups,memories,ready}=bedControls(p.panel);
  const locked=!ready||p.disabled||!p.device.online||!!p.device.sharedReadOnly;
  const press=(command:BedCommand)=>!locked&&bedCommandReady(command)?()=>p.send(command):undefined;
  const cards=axes.map(({property,part,side,unit})=>{
    const title=side+part,previewLabel=title+'目标';
    return p.control({name:'Slider',props:{property,style:'stepper',unit,locked:locked||property.code!==0,
      label:title+(part==='腰部'&&['mm','cm'].includes(unit)?'高度':'升降'),previewLabel}});
  });
  for(const group of groups){
    cards.push(modeCard(group.label,group.choices.map(({label,command})=>({
      label,graphic:icon(glyphs[label]??'device'),focusKey:bedCommandKey(command),press:press(command),
      selected:selected(command),
    })),group.directional?null:undefined));
  }
  for(const side of new Set(memories.map(m=>m.side))){
    const options=memories.filter(m=>m.side===side).map(({slot,recall})=>({
      label:'记忆位'+slot,ariaLabel:side+'记忆位'+slot,graphic:numberedModeIcon(slot,'memory'),
      focusKey:bedCommandKey(recall),selected:selected(recall),press:press(recall),
    }));
    cards.push(modeCard(side+'记忆位置',options,null));
  }
  return waterHeatingFrame({...p,artworkOnly:true},p.category,cards);
}
