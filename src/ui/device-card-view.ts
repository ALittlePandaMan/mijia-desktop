import {applyCardMetrics} from './card-metrics';
import type {Device,HomeCardEntry,HomeCardIntent,HomeCardPresentation,HomeCardStatus,Json} from '../types';
import {updateCardControls} from './card-controls';
import {cardActive} from '../home-cards';
import {batteryOnlyCleaner} from '../cleaner-battery';
import {element} from './dom';
import {homeShortcut} from './home-shortcut';
import {officialIcon} from '../icons';
import {cardSize,type CardSize} from '../card-size';

export function deviceCardFrame(o:{
 id:string;name:string;caption:string;artwork:HTMLElement;entranceLabel:string;open:()=>void;
 size?:CardSize;shortcut?:HTMLElement;entranceFocusKey?:string;
}):HTMLElement {
 const card=element('article','device-card');
 card.dataset.deviceId=o.id;
 card.dataset.cardSize=cardSize(o.size);
 const entrance=element('button','device-card-open');
 entrance.type='button';
 entrance.setAttribute('aria-label',o.entranceLabel);
 if(o.entranceFocusKey)entrance.dataset.focusKey=o.entranceFocusKey;
 card.append(entrance,element('div','device-card-content',
  element('div','device-card-top',o.artwork,o.shortcut),
  element('div','device-card-label',element('h3','',o.name),element('p','device-room',o.caption))));
 card.addEventListener('click',o.open);
 return card;
}

/** Desktop card markup, independent of arrangement, drag, account, and IPC. */
export function deviceCardView(o:{size?:CardSize;device:Device;shortcut:HomeCardEntry|undefined;pending:boolean;artwork:HTMLElement;caption:string;selected:boolean;open:()=>void;activate:(intent:HomeCardIntent)=>void;presentation?:HomeCardPresentation;status?:HomeCardStatus;activateControl?:(id:string,value:Json)=>void}):HTMLElement {
 const {device,shortcut}=o;
 const label=`${device.name}，${device.online?'在线':'离线'}，查看设备功能`;
 const card=deviceCardFrame({id:device.did,name:device.name,caption:o.caption,artwork:o.artwork,
  entranceLabel:label,open:o.open,size:o.size,shortcut:homeShortcut(device,shortcut,o.pending,o.activate)});
 card.classList.toggle('offline',!device.online);
 card.classList.toggle('is-active',cardActive(shortcut,device));
 card.dataset.focusKey=`device-${device.did}`;card.tabIndex=-1;
 if(batteryOnlyCleaner(device))card.dataset.batteryOnly='true';
 card.setAttribute('aria-label',label);
 card.setAttribute('aria-pressed',String(o.selected));card.setAttribute('aria-description',device.unsupportedReason?`${device.name}：${device.unsupportedReason}`:device.name);
 const selected=element('span','device-select-indicator',officialIcon('home:selected'));selected.setAttribute('aria-hidden','true');card.append(selected);
 updateCardControls(card,o.presentation,o.activateControl??(()=>{}),true,o.status);applyCardMetrics(card,240,192,cardSize(o.size));return card;
}
