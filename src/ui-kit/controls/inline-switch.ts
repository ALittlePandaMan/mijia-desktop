import {button,element,type Child} from '../dom';
import type {Component} from '../component';
import './inline-switch.css';

export interface SwitchState {
 label:string;
 checked:boolean|undefined;
 blocked?:boolean;
 focusKey?:string;
 change:(checked:boolean)=>void;
}

interface SwitchPresentation {
 className?:string;
 trackClass?:string;
 content?:Child;
}

export function inlineSwitch(state:SwitchState,presentation:SwitchPresentation={}):Component<SwitchState,HTMLButtonElement> {
 const row=presentation.content!==undefined;
 const toggle=button('',[`ui-switch ${row?'ui-switch-row':'ui-switch-track'}`,
  !row&&!presentation.className?'device-toggle device-inline-switch':presentation.className].filter(Boolean).join(' '),()=>{
  if(!toggle.disabled)state.change(state.checked!==true);
 });
 const track=row?element('span',`ui-switch-track ${presentation.trackClass??''}`.trim()):toggle;
 if(row){
  track.setAttribute('aria-hidden','true');
  if(presentation.content)toggle.append(presentation.content);
  toggle.append(track);
 }
 toggle.setAttribute('role','switch');
 const update=(next:SwitchState)=>{
  state=next;
  toggle.disabled=next.checked===undefined||!!next.blocked;
  toggle.setAttribute('aria-label',next.label);
  toggle.setAttribute('aria-checked',String(next.checked===true));
  if(next.focusKey)toggle.dataset.focusKey=next.focusKey;
 };
 update(state);
 return {root:toggle,update};
}
