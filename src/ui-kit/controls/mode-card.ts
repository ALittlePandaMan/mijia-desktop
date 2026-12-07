import type {Component} from '../component';
import { button, element } from '../dom';
import { controlHeading } from './control-heading';

export interface ModeOption {
  label: string;
  graphic?: Node;
  press?: () => void;
  selected?: boolean;
  ariaLabel?: string;
  focusKey?: string;
  description?: string;
  decorate?: (button: HTMLButtonElement) => void;
}

function mountModeOption(option:ModeOption):Component<ModeOption,HTMLButtonElement> {
  const choice=button('','air-choice',()=>{if(!choice.disabled)option.press?.();});
  const label=element('span','air-choice-label');
  const graphic=element('span','air-choice-symbol');
  choice.append(label);
  const update=(next:ModeOption)=>{
    option=next;
    label.textContent=next.label;
    choice.classList.toggle('selected',!!next.selected);
    choice.disabled=!next.press;
    choice.setAttribute('aria-label',next.ariaLabel??next.label);
    if(next.selected===undefined)choice.removeAttribute('aria-pressed');
    else choice.setAttribute('aria-pressed',String(next.selected));
    if(next.description)choice.setAttribute('aria-description',next.description);
    else choice.removeAttribute('aria-description');
    if(next.focusKey)choice.dataset.focusKey=next.focusKey;
    else delete choice.dataset.focusKey;
    if(next.graphic){
      if(!graphic.firstChild?.isEqualNode(next.graphic))graphic.replaceChildren(next.graphic);
      if(!choice.contains(graphic))choice.prepend(graphic);
    }else graphic.remove();
  };
  update(option);
  option.decorate?.(choice);
  return {root:choice,update};
}

export function modeOptionButton(option:ModeOption):HTMLButtonElement {
  return mountModeOption(option).root;
}

export interface ModeState {
  options:readonly ModeOption[];
  current?:string|null;
}

export function mountModeCard(title:string,state:ModeState):Component<ModeState> {
  const heading=controlHeading(title,{tag:'h3',titleClass:'air-choices-title'});
  const card=element('section','native-card air-choices-card',heading.root);
  const grid=element('div','air-choices');
  let controls:ReturnType<typeof mountModeOption>[]=[];
  const update=({options,current}:ModeState)=>{
    // Independent actions pass null. Selections use the same source for the caption and highlight.
    if(current===undefined){
      const selected=options.filter(option=>option.selected);
      if(selected.length===1&&selected[0].label!==title)current=selected[0].label;
    }
    heading.setValue(current??undefined);
    if(controls.length!==options.length){
      controls=options.map(mountModeOption);
      grid.replaceChildren(...controls.map(control=>control.root));
    }else controls.forEach((control,index)=>control.update(options[index]));
    grid.style.setProperty('--choices',String(Math.min(4,options.length)));
    if(options.length&&!card.contains(grid))card.append(grid);
    if(!options.length)grid.remove();
  };
  update(state);
  return {root:card,update};
}

export function modeCard(title:string,options:readonly ModeOption[],current?:string|null):HTMLElement {
  return mountModeCard(title,{options,current}).root;
}
