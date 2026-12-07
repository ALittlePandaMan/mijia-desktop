import type {Component} from '../component';
import { button, element } from '../dom';

export interface PowerState {
  label: string;
  ariaLabel?: string;
  graphic: Node;
  on?: boolean;
  pressed?: boolean | 'mixed';
  press?: () => void;
  className?: string;
  wholeCard?: boolean;
}

export function mountRoundPowerButton(options:PowerState):Component<PowerState,HTMLButtonElement> {
  const wholeCard=!!options.wholeCard;
  const control=button('',wholeCard?'native-card detail-power-card':'',()=>{if(!control.disabled)options.press?.();});
  const disc=wholeCard?element('span'):control;
  const caption=element('span','detail-power-label');
  if(wholeCard){
    disc.setAttribute('aria-hidden','true');
    control.append(disc,caption);
  }
  const update=(next:PowerState)=>{
    options=next;
    disc.className=['native-power',next.on&&'is-on',next.className].filter(Boolean).join(' ');
    if(!disc.firstChild?.isEqualNode(next.graphic))disc.replaceChildren(next.graphic);
    caption.textContent=next.label;
    control.disabled=!next.press;
    control.setAttribute('aria-label',next.ariaLabel??next.label);
    if(next.pressed===undefined)control.removeAttribute('aria-pressed');
    else control.setAttribute('aria-pressed',String(next.pressed));
  };
  update(options);
  return {root:control,update};
}

export function roundPowerButton(options:PowerState):HTMLButtonElement {
  return mountRoundPowerButton(options).root;
}

export function powerCard(label: string, control: HTMLButtonElement): HTMLElement {
  const caption = element('span', 'detail-power-label', label);
  return element('div', 'native-card detail-power-card', control, caption);
}

export function powerCardRow(className: string, ...cards: HTMLElement[]): HTMLElement {
  return element('div', `detail-power-row ${className}`, ...cards);
}
