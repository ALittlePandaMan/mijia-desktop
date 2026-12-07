import {element,type Child} from '../dom';
import {dismissOnBackdrop} from './dialog-dismiss';
import {bindDialogFocus} from './dialog-focus';
import './modal.css';

interface ModalOptions {
 dialog:HTMLElement;
 label?:string;
 labelledBy?:string;
 close:()=>void;
 backdrop?:HTMLElement;
 backdropClass?:string;
 dismissBackdrop?:boolean;
 dismissible?:()=>boolean;
 initial?:()=>HTMLElement|null;
}

export function mountModal(options:ModalOptions) {
 const {dialog}=options;
 const native=dialog instanceof HTMLDialogElement;
 const overlay=native?dialog:options.backdrop??element('div',options.backdropClass??'ui-modal-backdrop');
 if(!native&&!overlay.contains(dialog))overlay.append(dialog);
 dialog.classList.add('ui-modal');
 dialog.setAttribute('role','dialog');
 dialog.setAttribute('aria-modal','true');
 if(options.label)dialog.setAttribute('aria-label',options.label);
 if(options.labelledBy)dialog.setAttribute('aria-labelledby',options.labelledBy);
 const lifecycle=new AbortController();
 const signal=lifecycle.signal;
 if(native)queueMicrotask(()=>{
  if(!dialog.isConnected||signal.aborted)return;
  if(!dialog.open)dialog.showModal();
 });
 let restore=()=>{};
 const dismiss=bindDialogFocus(dialog,options.close,{initial:options.initial,dismissible:options.dismissible,signal,onDetach:callback=>{restore=callback;}});
 if(options.dismissBackdrop!==false)dismissOnBackdrop(overlay,dismiss,signal);
 if(native)dialog.addEventListener('cancel',event=>{event.preventDefault();dismiss();},{signal});
 const observer=new MutationObserver(()=>{if(!overlay.isConnected){lifecycle.abort();observer.disconnect();restore();}});
 queueMicrotask(()=>{if(overlay.isConnected)observer.observe(overlay.ownerDocument,{childList:true,subtree:true});});
 return {root:overlay,dialog,dismiss,destroy(){lifecycle.abort();observer.disconnect();}};
}

export function dialogActions(buttons:readonly Child[],className='',tag:'footer'|'div'='footer'):HTMLElement {
 return element(tag,['ui-dialog-actions',className].filter(Boolean).join(' '),...buttons);
}

interface DialogPanel {
 backdropClass:string;
 className:string;
 label:string;
 hideTitle?:boolean;
 content?:readonly Child[];
 actions:readonly Child[];
 close:()=>void;
}
export function dialogPanel(options:DialogPanel):HTMLElement {
 const dialog=element('section',options.className,options.hideTitle?null:element('h3','',options.label),
  ...(options.content??[]),dialogActions(options.actions));
 return mountModal({dialog,label:options.label,close:options.close,backdropClass:options.backdropClass}).root;
}
