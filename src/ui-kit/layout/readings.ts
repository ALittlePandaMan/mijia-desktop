import {element,type Child} from '../dom';
import type {Component} from '../component';

export const missingReadingText = '—';

export type ReadingState = { label:string; value:string | number | null | undefined; source?:string };

export function readingText(value:ReadingState['value']):string {
  return value == null || typeof value === 'number' && !Number.isFinite(value) ? missingReadingText : String(value);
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

export type ReadingCardState = ReadingState & { unit?:string; description?:string };

export function readingCard(state:ReadingCardState,className='native-card reading-card'):Component<ReadingCardState> {
  const output=element('div');
  const heading=element('h3');
  const unit=element('span','reading-unit');
  const value=document.createTextNode('');
  output.append(value);
  const root=element('section',className,output,heading);
  const update=(next:ReadingCardState)=>{
    const text=readingText(next.value);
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
  };
  update(state);
  return {root,update};
}
