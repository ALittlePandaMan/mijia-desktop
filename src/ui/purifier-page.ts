import type {Device,DevicePanel} from '../types';
import {numericValue} from '../panel-layout';
import {purifierReadings} from '../purifier';
import {waterHardness} from '../kitchen-controls';
import {deviceUnit} from '../device-labels';
import {element,button} from './dom';
import {deviceUnavailablePage} from './device-unavailable';
import {formatDisplayNumber,missingReadingText} from '../logic';
import {deviceSurfaces} from './device-surfaces';

/** Desktop purifier is a status-only page. */
export function purifierPage(p:{device:Device;panel?:DevicePanel;back:()=>void;softener?:boolean;cached?:boolean}):HTMLElement{
 const {tds,temperature,report,filters,tdsReading,temperatureReading}=purifierReadings(p.device,p.panel);
 const hardness=p.softener?waterHardness(p.device,p.panel):undefined;
 const displayedSource=(source:string)=>source==='reported'?' · 最近上报':source==='recent'||p.cached?' · 上次读取':'';
 if(!p.softener&&!tds&&!temperature&&!report&&!filters.length)return deviceUnavailablePage(p.device,p.back);
 const stage=element('div','device-stage'),page=element('section','device-page page-purifier purifier-status-only');
 stage.append(page);page.dataset.purifierView='home';page.dataset.presentationTemplate=p.softener?'water-softener':'purifier';
 const back=button('','page-icon-button',p.back,'back');back.setAttribute('aria-label','返回家庭');page.append(element('header','device-page-header',back,element('div','device-page-title',element('h2','',p.device.name))));
 const body=element('div','device-page-scroll');page.append(body);
  const hero=element('section','purifier-hero');
  if(p.softener||tds||report?.tds!=null){
   const property=p.softener?hardness:tds;
   const reading=p.softener?{value:numericValue(hardness),source:'live'}:tdsReading;
   const value=p.device.online?reading.value:undefined;
   const digits=element('p','purifier-tds');
   if(property){digits.dataset.control='Status';digits.dataset.siid=String(property.siid);digits.dataset.piid=String(property.piid);digits.dataset.propertyName=property.name;}
   if(typeof value==='number'&&Number.isFinite(value)&&value>=0){
    const text=formatDisplayNumber(value);
    const padding=Math.max(0,3-String(Math.trunc(Number(text))).length);
    digits.append(element('span','purifier-tds-zero','0'.repeat(padding)),text);
   }else{digits.classList.add('reading-unavailable');digits.append(missingReadingText);}
   const unit=deviceUnit(hardness?.unit);
   const label=p.softener?`当前水硬度${unit?` (${unit})`:''}`:'直饮水 TDS';
   hero.append(element('p','purifier-tds-label',label+(value===undefined?'':displayedSource(reading.source))),digits);
  }
  if(!p.softener&&(temperature||report?.temperature!=null)){
   const {value,source}=temperatureReading;
   const valid=value!==undefined;
   hero.append(element('p',valid?'purifier-temperature':'purifier-temperature reading-unavailable',valid?formatDisplayNumber(value):missingReadingText),
     element('p','purifier-temperature-label','自来水水温(℃)'+(valid?displayedSource(source):'')));
  }
  const wave=element('div','purifier-wave');wave.setAttribute('aria-hidden','true');
  for(const [index,color]of ['#cbd9e5','#b4cbdf','#a4bfd5'].entries()){
   const layer=element('div',`purifier-wave-layer wave-${index}`);layer.style.setProperty('--water-color',`var(--water-layer-${index},${color})`);layer.innerHTML='<svg viewBox="0 0 1500 120" preserveAspectRatio="none"><path d="M0 50Q187.5 10 375 50T750 50Q937.5 10 1125 50T1500 50V120H0Z" fill="var(--water-color)"/></svg>';wave.append(layer);
  }
  hero.append(wave);body.append(hero);
 if(!p.softener&&filters.length){
  const list=element('ul','purifier-filter-card native-card ui-card');
  list.setAttribute('aria-label','滤芯余量');
  filters.forEach((filter,index)=>{
   const badge=element('span','purifier-number device-function-disc',String(index+1));
   badge.setAttribute('aria-hidden','true');
   const value=filter.percent===undefined?missingReadingText:'剩余'+formatDisplayNumber(filter.percent)+'%';
   const source=displayedSource(filter.source);
   const reading=element('span',filter.percent===undefined?'reading-unavailable':'',value);
   if(filter.percent!==undefined&&source)reading.setAttribute('aria-label',value+source);
   const row=element('li','device-list-row',badge,element('div','device-row-copy',element('strong','',filter.name),reading));
   row.dataset.surfaceRow='two-line';
   list.append(row);
  });
  body.append(element('div','purifier-filter-footer',list));
 }
 return deviceSurfaces(stage);
}
