import {element,type Child} from '../dom';
import type {Component} from '../component';

export const missingReadingText = '—';

export type ReadingState = { label:string; value:string | number | null | undefined; source?:string };

function decimalPlacesForUnit(unit?:string):number {
  const normalized=unit?.trim();
  return normalized&&['kWh','A','mg/m³','mg/m3','MPa','pH'].includes(normalized)?2:1;
}

export function readingText(value:ReadingState['value'],maxDecimals=1):string {
  if(value == null)return missingReadingText;
  if(typeof value === 'number'){
    if(!Number.isFinite(value))return missingReadingText;
    if(Number.isInteger(value))return String(Object.is(value,-0)?0:value);
    const decimals=Math.max(0,Math.min(4,Math.trunc(maxDecimals)));
    const factor=10**decimals;
    const sign=value<0?-1:1;
    const rounded=(sign*Math.floor(Math.abs(value)*factor+0.5+1e-12))/factor;
    const clean=Object.is(rounded,-0)||rounded===0?0:rounded;
    if(Number.isInteger(clean))return String(clean);
    return clean.toFixed(decimals).replace(/\.?0+$/,'');
  }
  return String(value);
}

export function readingRow(state:ReadingState, graphic?:Child, className=''):Component<ReadingState> {
  const label=element('strong');
  const value=element('span');
  const root=element('div', `device-list-row ${className}`.trim(), graphic, element('div','device-row-copy',label,value));
  const update=(next:ReadingState)=>{
    label.textContent=next.label;
    const text=readingText(next.value);
    value.textContent=next.source ? `${text} · ${next.source}` : text;
  };
  update(state);
  return {root,update};
}

export function readingSummary(heading:HTMLElement, readings:readonly (ReadingState & {unit?:string})[]):HTMLElement {
  const grid=element('div','reading-summary-grid',...readings.map(reading=>{
    const value=readingText(reading.value,decimalPlacesForUnit(reading.unit));
    const available=value!==missingReadingText;
    return element('div','energy-metric',
      element('strong',available?'reading-summary-value':'reading-summary-value reading-unavailable',value,
        available&&reading.unit?element('span','reading-summary-unit',reading.unit):null),
      element('span','reading-summary-label',reading.label));
  }));
  grid.style.setProperty('--reading-columns',String(readings.length));
  return element('section','native-card reading-summary-card plugin-reading-summary',heading,grid);
}

export type ReadingCardState = ReadingState & { unit?:string; description?:string; sourceCaption?:string };

export function readingCard(state:ReadingCardState,className='native-card reading-card'):Component<ReadingCardState> {
  const output=element('div');
  const heading=element('h3');
  const unit=element('span','reading-unit');
  const source=element('p','reading-source');
  const value=document.createTextNode('');
  output.append(value);
  const root=element('section',className,output,heading);
  const update=(next:ReadingCardState)=>{
    const text=readingText(next.value,decimalPlacesForUnit(next.unit));
    const available=text!==missingReadingText;
    output.className=available?'reading-value':'reading-value reading-unavailable';
    value.data=next.source?`${text} · ${next.source}`:text;
    heading.textContent=next.label;
    if(available&&next.unit){
      unit.textContent=next.unit;
      if(unit.parentNode!==output)output.append(unit);
    }else unit.remove();
    if(next.description)root.setAttribute('aria-description',next.description);
    else root.removeAttribute('aria-description');
    if(available&&next.sourceCaption){
      source.textContent=next.sourceCaption;
      if(source.parentElement!==root)root.append(source);
    }else source.remove();
  };
  update(state);
  return {root,update};
}
