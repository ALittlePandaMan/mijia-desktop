import {deviceCardFrame} from '../ui-kit/cards/card-frame';
import {applyCardMetrics} from './card-metrics';
import type {Device,HomeCardEntry,HomeCardIntent,HomeCardPresentation,HomeCardStatus,Json} from '../types';
import {updateCardControls} from './card-controls';
import {cardActive} from '../home-cards';
import {batteryOnlyCleaner} from '../cleaner-battery';
import {element} from './dom';
import {homeShortcut} from './home-shortcut';
import {officialIcon} from '../icons';
import {cardSize,type CardSize} from '../card-size';

export { deviceCardFrame };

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
