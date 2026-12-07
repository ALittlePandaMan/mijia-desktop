import {element} from '../dom';
import {cardSize,type CardSize} from './card-size';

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
