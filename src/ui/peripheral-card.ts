import {icon} from '../icons';
import {element} from './dom';
import {deviceCardFrame} from './device-card-view';
import type {CardSize} from '../card-size';
import {missingReadingText} from '../logic';
import a5ProMaxImage from '../assets/peripherals/a5-pro-max.webp';
import g87Image from '../assets/peripherals/g87.webp';
import './peripheral-card.css';

const mchoseProductImages=new Map([
 ['a5-24g',a5ProMaxImage],
 ['a5-pro-24g',a5ProMaxImage],
 ['a5-pro-max-24g',a5ProMaxImage],
 ['g87-24g',g87Image],
]);
for(const [path,source] of Object.entries(import.meta.glob<string>('../assets/peripherals/mchose/*.webp',{
 eager:true,query:'?url',import:'default',
}))){
 const id=path.split('/').at(-1)?.replace(/\.webp$/,'');
 if(id)mchoseProductImages.set(id,source);
}
export function peripheralArtwork(pluginId:string, modelId:string):HTMLElement {
 const wiredAlias=modelId.endsWith('-usb')?modelId.replace(/-usb$/,'-24g'):'';
 const source=pluginId==='mchose.hub'?mchoseProductImages.get(modelId)??mchoseProductImages.get(wiredAlias):undefined;
 const art=element('span','device-artwork peripheral-artwork');
 art.setAttribute('aria-hidden','true');
 if(!source){art.append(icon('device'));return art;}
 const image=element('img','device-product-image peripheral-product-image');
 image.alt='';image.decoding='async';
 image.addEventListener('error',()=>{
  art.classList.remove('has-product');
  art.replaceChildren(icon('device'));
 },{once:true});
 art.classList.add('has-product');
 art.append(image);image.src=source;
 return art;
}

export interface PeripheralCardStatus {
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
 const {connection,hasBattery,battery,caption}=status;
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
 const card=deviceCardFrame({id:o.id,name:o.name,caption:'',artwork:peripheralArtwork(o.pluginId,o.modelId),
  entranceLabel:o.name+'，查看设备',entranceFocusKey:o.focusKey,open:o.open,size:o.size,shortcut});
 card.classList.add('peripheral-card');
 updatePeripheralCard(card,o.name,o);
 return card;
}
