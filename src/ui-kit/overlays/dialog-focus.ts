const focusable='button,input,select,textarea,a[href],summary,[tabindex],[contenteditable="true"]';
const modalSelector='[aria-modal="true"]:not(.device-page)';
let previousTrigger:WeakRef<HTMLElement>|undefined;

/** The host records focus before replacing a device or settings page. */
export function rememberDialogTrigger(node:Element|null|undefined):void {
 if(node instanceof HTMLElement&&!node.closest(modalSelector))previousTrigger=new WeakRef(node);
}

interface DialogFocusOptions {
 initial?:()=>HTMLElement|null;
 dismissible?:()=>boolean;
 signal?:AbortSignal;
 onDetach?:(restore:()=>void)=>void;
}

function canFocus(node:HTMLElement|null|undefined):node is HTMLElement {
 return !!node?.isConnected&&!node.matches(':disabled')&&!node.closest('[hidden],[inert]')&&node.getClientRects().length>0;
}

export function focusDialogNeighbor(dialog:HTMLElement,backward:boolean):void {
 const visible=[...dialog.querySelectorAll<HTMLElement>(focusable)].filter(node=>canFocus(node)&&node.tabIndex>=0);
 const items=visible.filter(node=>!(node instanceof HTMLInputElement&&node.type==='radio'&&node.name&&!node.checked)||
  !visible.some(other=>other instanceof HTMLInputElement&&other.type==='radio'&&other.form===node.form&&other.name===node.name&&other.checked));
 const active=dialog.ownerDocument.activeElement;
 const index=items.findIndex(node=>node===active);
 const target=index===-1?(backward?items.at(-1):items[0]):items[(index+(backward?items.length-1:1))%items.length];
 (target??dialog).focus({preventScroll:true});
}

function returnFocus(dialog:HTMLElement,trigger:HTMLElement|undefined):void {
 if(!trigger)return;
 const key=trigger.dataset.focusKey;
 const page=trigger.closest('.device-page')?.className;
 const scope=trigger.closest('[data-peripheral-endpoint]')?.getAttribute('data-peripheral-endpoint');
 requestAnimationFrame(()=>{
  if(dialog.isConnected)return;
  const root=dialog.ownerDocument;
  const active=root.activeElement;
  if(active?.closest(modalSelector)||active instanceof HTMLElement&&active!==root.body&&active.tabIndex>=0&&!active.classList.contains('device-page'))return;
  const replacement=key?[...root.querySelectorAll<HTMLElement>('[data-focus-key]')].find(node=>
   node.dataset.focusKey===key&&(!page||node.closest('.device-page')?.className===page)&&
   (!scope||node.closest('[data-peripheral-endpoint]')?.getAttribute('data-peripheral-endpoint')===scope)):undefined;
  const target=canFocus(trigger)?trigger:canFocus(replacement)?replacement:undefined;
  target?.focus({preventScroll:true});
 });
}

/** Keeps focus within the active overlay and leaves draft ownership to its caller. */
export function bindDialogFocus(dialog:HTMLElement,close:()=>void,options:DialogFocusOptions={}):()=>void {
 const active=dialog.ownerDocument.activeElement;
 const trigger=active instanceof HTMLElement&&active!==dialog.ownerDocument.body&&!active.closest(modalSelector)?active:previousTrigger?.deref();
 const restore=()=>returnFocus(dialog,trigger);
 options.onDetach?.(restore);
 const dismiss=()=>{if(options.dismissible?.()===false)return;close();restore();};
 dialog.tabIndex=-1;
 dialog.addEventListener('keydown',event=>{
  if(event.defaultPrevented)return;
  if(event.key==='Escape'){event.preventDefault();event.stopPropagation();dismiss();}
  else if(event.key==='Tab'){event.preventDefault();event.stopPropagation();focusDialogNeighbor(dialog,event.shiftKey);}
 },{signal:options.signal});
 queueMicrotask(()=>{
  if(dialog.isConnected&&!options.signal?.aborted&&(!(dialog instanceof HTMLDialogElement)||dialog.open)) (options.initial?.()??dialog).focus({preventScroll:true});
 });
 return dismiss;
}
