import {icon} from '../icons';
import {element} from './dom';
import {deviceCardFrame} from './device-card-view';
import type {CardSize} from '../card-size';
import {missingReadingText} from '../logic';
import {pluginImage,type AssetRef} from '../plugin-extensions';
import './peripheral-card.css';

function artworkKey(ref?:AssetRef|null):string {
 return ref ? JSON.stringify([ref.id,ref.digest,ref.path,ref.artworkSize]) : '';
}
export function peripheralArtwork(ref?:AssetRef|null):HTMLElement {
 const art=element('span','device-artwork peripheral-artwork');
 art.setAttribute('aria-hidden','true');
 art.dataset.artworkKey=artworkKey(ref);
 if(ref?.artworkSize)art.dataset.size=ref.artworkSize;
 art.append(icon('device'));
 if(!ref)return art;
 const image=element('img','device-product-image peripheral-product-image');
 image.alt='';image.decoding='async';
 image.addEventListener('error',()=>{
  art.classList.remove('has-product');
  art.replaceChildren(icon('device'));
 },{once:true});
 void pluginImage(ref).then(source=>{art.classList.add('has-product');art.replaceChildren(image);image.src=source;}).catch(()=>{});
 return art;
}

export interface PeripheralCardStatus {
 artwork?:AssetRef|null;
 connection:'reading'|'connected'|'disconnected';
 hasBattery?:boolean;
 battery?:unknown;
 caption?:string;
}

export function batteryPercentage(reading:unknown):string|undefined {
 return typeof reading==='number'&&reading>=0&&reading<=100?reading+'%':undefined;
}

const connectionLabels={reading:'正在读取',connected:'已连接',disconnected:'设备未连接'} as const;

export function updatePeripheralCard(card:HTMLElement,name:string,status:PeripheralCardStatus):void {
 const {connection,hasBattery,battery,caption,artwork}=status;
 const art=card.querySelector<HTMLElement>('.peripheral-artwork');
 if(art&&art.dataset.artworkKey!==artworkKey(artwork))art.replaceWith(peripheralArtwork(artwork));
 const reading=connection==='connected'&&hasBattery?(batteryPercentage(battery)??missingReadingText):undefined;
 const text=caption??[connectionLabels[connection],reading].filter(Boolean).join(' | ');
 const title=card.querySelector('h3'),subtitle=card.querySelector('.device-room');
 if(title&&title.textContent!==name)title.textContent=name;
 if(subtitle&&subtitle.textContent!==text)subtitle.textContent=text;
 const entrance=card.querySelector('.device-card-open'),label=name+'，查看设备';
 if(entrance&&entrance.getAttribute('aria-label')!==label)entrance.setAttribute('aria-label',label);
 card.classList.toggle('offline',connection==='disconnected');
}

export function peripheralCard(o:PeripheralCardStatus&{
 id:string;pluginId:string;modelId:string;name:string;
 open:()=>void;size?:CardSize;focusKey?:string;
}):HTMLElement{
 const shortcut=element('span','device-status no-shortcut');shortcut.setAttribute('aria-hidden','true');
 const card=deviceCardFrame({id:o.id,name:o.name,caption:'',artwork:peripheralArtwork(o.artwork),
  entranceLabel:o.name+'，查看设备',entranceFocusKey:o.focusKey,open:o.open,size:o.size,shortcut});
 card.classList.add('peripheral-card');
 updatePeripheralCard(card,o.name,o);
 return card;
}
