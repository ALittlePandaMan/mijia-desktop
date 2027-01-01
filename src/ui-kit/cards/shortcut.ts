import {button,element} from '../dom';

export type ShortcutState = {
  online:boolean;
  placeholder?:'blank'|'status';
  kind?:string;
  selected?:boolean|null;
  on?:boolean;
  enabled?:boolean;
  label?:string;
  description?:string;
  graphic?:()=>Node;
  graphicKey?:string;
  press?:()=>void;
};

const mounted=new WeakMap<HTMLButtonElement,{update:(state:ShortcutState)=>void;kind?:string}>();

function syncAttribute(node:HTMLElement,name:string,value:string|null):void {
  if(node.getAttribute(name)===value)return;
  if(value===null)node.removeAttribute(name);
  else node.setAttribute(name,value);
}

function paintStatus(status:HTMLElement,state:ShortcutState):void {
  status.classList.toggle('is-online',state.placeholder==='status'&&state.online);
  syncAttribute(status,'aria-hidden',state.placeholder==='status'?'true':null);
}

export function createShortcut(state:ShortcutState):HTMLElement {
  if(state.placeholder){
    const status=element('span','device-status no-shortcut');
    paintStatus(status,state);
    return status;
  }
  const control=button('','device-status device-shortcut',()=>{
    if(control.isConnected&&!control.disabled)state.press?.();
  });
  let graphicKey:string|undefined;
  const update=(next:ShortcutState)=>{
    state=next;
    if(next.graphic&&(!control.firstChild||graphicKey!==next.graphicKey)){
      graphicKey=next.graphicKey;
      control.replaceChildren(next.graphic());
    }
    control.classList.toggle('is-online',next.online);
    control.classList.toggle('is-on',!!next.on);
    const disabled=!next.enabled;
    if(control.disabled!==disabled)control.disabled=disabled;
    const kind=next.kind??'',selected=next.selected==null?'unknown':next.selected?'on':'off';
    if(control.dataset.shortcutKind!==kind)control.dataset.shortcutKind=kind;
    if(control.dataset.shortcutState!==selected)control.dataset.shortcutState=selected;
    syncAttribute(control,'aria-label',next.label??'');
    syncAttribute(control,'aria-busy','false');
    syncAttribute(control,'aria-pressed',kind==='power'?(next.selected==null?'mixed':String(next.selected)):null);
    syncAttribute(control,'aria-description',next.description||null);
  };
  mounted.set(control,{update,kind:state.kind});
  update(state);
  for(const name of ['pointerdown','pointerup','click','dblclick','contextmenu','keydown'] as const){
    control.addEventListener(name,event=>event.stopPropagation());
  }
  return control;
}

export function updateShortcut(node:Element,state:ShortcutState):void {
  const control=node instanceof HTMLButtonElement?mounted.get(node):undefined;
  if(state.placeholder&&node instanceof HTMLElement&&node.classList.contains('no-shortcut'))paintStatus(node,state);
  else if(!state.placeholder&&control&&control.kind===state.kind)control.update(state);
  else node.replaceWith(createShortcut(state));
}
