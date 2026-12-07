import {button} from '../dom';
import type {Component} from '../component';

export interface SwitchState {
  label:string;
  checked:boolean | undefined;
  blocked?:boolean;
  change:(checked:boolean)=>void;
}

export function inlineSwitch(state:SwitchState):Component<SwitchState,HTMLButtonElement> {
  const toggle=button('', 'device-toggle device-inline-switch', ()=>{
    if(!toggle.disabled)state.change(state.checked!==true);
  });
  toggle.setAttribute('role','switch');
  const update=(next:SwitchState)=>{
    state=next;
    toggle.disabled=next.checked===undefined||!!next.blocked;
    toggle.setAttribute('aria-label',next.label);
    toggle.setAttribute('aria-checked',String(next.checked===true));
  };
  update(state);
  return {root:toggle,update};
}
