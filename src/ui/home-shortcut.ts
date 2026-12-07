import type {Device,HomeCardEntry,HomeCardIntent} from '../types';
import {cardIntent} from '../home-cards';
import {createShortcut,updateShortcut,type ShortcutState} from '../ui-kit/cards/shortcut';
import {icon,type IconName} from '../icons';
import {batteryOnlyCleaner} from '../cleaner-battery';

type Activate=(intent:HomeCardIntent)=>void;
const labels:Record<HomeCardIntent,string>={on:'打开',off:'关闭',open:'打开',close:'关闭',pause:'暂停'};
function shortcutGlyph(card:HomeCardEntry):IconName {
  if(card.kind!=='curtain')return 'power';
  return card.action==='pause'?'pause':card.action==='close'?'curtain-close':'curtain-open';
}

function presentation(device:Device,card:HomeCardEntry|undefined,activate:Activate):ShortcutState {
  if(batteryOnlyCleaner(device))return {online:false,placeholder:'blank'};
  if(!card?.visible)return {online:device.online,placeholder:'status'};
  const intent=cardIntent(card);
  const camera=card.kind==='power'&&(device.specType?.split(':')[3]==='camera'||device.model.includes('.camera.'));
  const label=card.group?`${intent==='off'?'全关':'全开'}${device.name}的普通按键`:
    `${camera?(intent==='on'?'唤醒':'休眠'):labels[intent]}${device.name}`;
  const glyph=shortcutGlyph(card);
  return {
    online:device.online,kind:card.kind,selected:card.selected,on:card.kind==='power'&&card.selected===true&&device.online,
    enabled:card.enabled,label,description:card.reason??undefined,graphic:()=>icon(glyph),graphicKey:glyph,press:()=>activate(intent),
  };
}

export function updateHomeShortcut(current:Element,device:Device,card:HomeCardEntry|undefined,_pending:boolean,activate:Activate):void {
  updateShortcut(current,presentation(device,card,activate));
}

export function homeShortcut(device:Device,card:HomeCardEntry|undefined,_pending:boolean,activate:Activate):HTMLElement {
  return createShortcut(presentation(device,card,activate));
}
