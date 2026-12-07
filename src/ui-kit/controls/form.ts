import {element} from '../dom';
import './form.css';

export function checkbox(label:string,checked:boolean,focusKey:string,change:(value:boolean)=>void,disabled=false):HTMLInputElement {
 const control=element('input','ui-checkbox');
 control.type='checkbox';
 control.checked=checked;
 control.disabled=disabled;
 control.dataset.focusKey=focusKey;
 control.setAttribute('aria-label',label);
 control.addEventListener('change',()=>{if(!control.disabled)change(control.checked);});
 return control;
}

export function statusBadge(label:string,className:string,state?:string,announce=false):HTMLElement {
 const badge=element('span',`ui-status-dot ${className}`,label);
 if(state!==undefined)badge.dataset.state=state;
 if(announce){badge.setAttribute('role','status');badge.setAttribute('aria-live','polite');}
 return badge;
}
