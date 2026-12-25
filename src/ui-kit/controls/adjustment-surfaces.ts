import './adjustment-surfaces.css';
import {button,element} from '../dom';

export type CurtainOpening = 'single-left' | 'single-right' | 'double';

export type BrightnessTone = 'white' | 'rgb';

export function setRangeReadout(slider: HTMLInputElement, text?: string): void {
  if (text === undefined) slider.dataset.unread = 'true';
  else delete slider.dataset.unread;
  slider.setAttribute('aria-valuetext', text ?? '无可用数值');
}

/** Share gesture cleanup while the hosting control owns its readback and writes. */
export function bindRangeInteraction(slider: HTMLInputElement, owner: HTMLElement, callbacks: {
  preview: (fromInput: boolean) => void;
  commit: () => void;
  start?: () => void;
  restore?: () => void;
  ended?: () => void;
  settled?: (cancelled: boolean) => void;
}) {
  const listeners = new AbortController();
  let pointer: number | undefined;
  let original = '';
  let cancelled = false;
  let direct=false, submitted=false, pendingChange=false;
  let observer: MutationObserver | undefined;
  const alive = () => owner.isConnected && owner.contains(slider);
  const allowed = () => alive() && !slider.disabled && !cancelled;
  const submit = () => {
    if (!allowed() || direct && submitted) return;
    if (direct && pointer !== undefined) { pendingChange=true; return; }
    submitted=true;
    callbacks.commit();
  };
  const end = (cancel: boolean) => {
    if (cancel) cancelled = true;
    if (pointer === undefined) return;
    const ended=pointer;
    pointer = undefined;
    if(direct&&slider.hasPointerCapture(ended))slider.releasePointerCapture(ended);
    delete owner.dataset.interacting;
    window.removeEventListener('pointerup', release, true);
    window.removeEventListener('blur', cancelGesture);
    observer?.disconnect();
    observer = undefined;
    if (cancel && alive()) {
      slider.value = original;
      callbacks.preview(false);
      callbacks.restore?.();
    }
    if(!cancel && pendingChange)submit();
    callbacks.settled?.(cancel);
    if (callbacks.ended) requestAnimationFrame(() => { if (alive()) callbacks.ended?.(); });
  };
  const release = (event: PointerEvent) => { if (event.pointerId === pointer) end(false); };
  const cancelGesture = () => end(true);
  slider.addEventListener('pointerdown', event => {
    if (pointer !== undefined || event.button !== 0 || slider.disabled || !alive()) return;
    direct=event.pointerType==='touch'||event.pointerType==='pen';
    if(direct&&!event.isPrimary)return;
    if(direct) {
      try { slider.setPointerCapture(event.pointerId); } catch { /* Already cancelled. */ }
    }
    pendingChange=submitted=false;
    pointer = event.pointerId;
    original = slider.value;
    cancelled = false;
    callbacks.start?.();
    owner.dataset.interacting = 'true';
    window.addEventListener('pointerup', release, true);
    window.addEventListener('blur', cancelGesture);
    observer = new MutationObserver(() => { if (!alive()) cancelGesture(); });
    observer.observe(owner.ownerDocument.documentElement, {childList:true,subtree:true});
  }, {signal:listeners.signal,capture:true});
  for (const event of ['pointercancel','lostpointercapture'] as const) {
    slider.addEventListener(event, e => { if (e.pointerId === pointer) cancelGesture(); }, {signal:listeners.signal});
  }
  slider.addEventListener('blur', cancelGesture, {signal:listeners.signal});
  slider.addEventListener('keydown', () => { if (alive() && !slider.disabled) {cancelled=false;direct=false;} }, {signal:listeners.signal});
  slider.addEventListener('input', () => { if (allowed()) callbacks.preview(true); }, {signal:listeners.signal});
  slider.addEventListener('change', submit, {signal:listeners.signal});
  return {get active() { return pointer !== undefined; }, allowed, cancel: cancelGesture, destroy() {
    cancelGesture();
    listeners.abort();
  }};
}

export function curtainSliderSurface(slider:HTMLInputElement,canEdit:()=>boolean,opening:CurtainOpening='double'):HTMLElement{
  slider.classList.add('curtain-slider-input');
  const leftHandle=element('i','curtain-slider-handle');
  const left=element('span','curtain-slider-panel curtain-slider-left',leftHandle);
  const right=element('span','curtain-slider-panel curtain-slider-right',element('i','curtain-slider-handle'));
  const surface=element('div','curtain-slider-surface',left,right);
  surface.setAttribute('aria-hidden','true');
  const track=element('div','curtain-slider-track',surface,slider);
  track.dataset.curtainOpening=opening;
  // A handle travels toward its fabric stack as the opening percentage rises.
  let drag:{id:number;origin:number;direction:number;travel:number;inset:number;initial:string}|undefined;
  const move=(x:number)=>{
    if(!drag)return;
    const min=Number(slider.min),max=Number(slider.max);
    const delta=x-drag.origin;
    const distance=drag.direction===0?Math.abs(delta):delta*drag.direction;
    const fraction=Math.min(1,Math.max(0,(distance-drag.inset)/drag.travel));
    slider.value=String(min+fraction*(max-min));
    // The native range clamps and snaps to its current min/max/step.
    slider.dispatchEvent(new Event('input',{bubbles:true}));
  };
  slider.addEventListener('pointerdown',event=>{
    if(drag||slider.disabled||!canEdit()||event.button!==0||
      (event.pointerType==='pen'||event.pointerType==='touch')&&!event.isPrimary)return;
    const rect=track.getBoundingClientRect();if(rect.width<=0)return;
    const variant=track.dataset.curtainOpening;
    const singleLeft=variant==='single-left',singleRight=variant==='single-right';
    const panel=singleRight?right:left;
    const bounds=panel.getBoundingClientRect(),handle=panel.firstElementChild!.getBoundingClientRect();
    const edge=singleRight?handle.left+handle.width/2-bounds.left:bounds.right-handle.left-handle.width/2;
    const inset=Math.max(0,Math.min(edge,rect.width*.08));
    const origin=singleLeft?rect.right:singleRight?rect.left:rect.x+rect.width/2;
    const direction=singleLeft?-1:singleRight?1:0;
    drag={id:event.pointerId,origin,direction,travel:rect.width*(direction===0?.42:.92),inset,initial:slider.value};
    event.preventDefault();slider.focus({preventScroll:true});
    try{slider.setPointerCapture(event.pointerId);}catch{/* May already be cancelled. */}
    move(event.clientX);
  });
  slider.addEventListener('pointermove',event=>{
    if(event.pointerId!==drag?.id||slider.disabled||!canEdit())return;
    event.preventDefault();move(event.clientX);
  });
  slider.addEventListener('pointerup',event=>{
    if(event.pointerId!==drag?.id)return;
    if(!slider.disabled&&canEdit()&&event.button===0){
      move(event.clientX);
      if(drag&&slider.value!==drag.initial)slider.dispatchEvent(new Event('change',{bubbles:true}));
    }
    drag=undefined;
  });
  for(const name of ['pointercancel','lostpointercapture'] as const)slider.addEventListener(name,event=>{
    if(event.pointerId===drag?.id)drag=undefined;
  });
  return track;
}

export function temperatureSurface(slider:HTMLInputElement,output:HTMLElement|null,step:(direction:-1|1)=>void,
  labels:readonly [string,string], glyph:(direction:-1|1)=>Node){
  slider.classList.add('air-temperature-slider');
  output?.classList.add('air-temperature-current');
  const track=element('div','air-temperature-track',slider,output);
  const buttons=([-1,1] as const).map(direction=>{
    const control=button('','air-temperature-step',()=>{if(control.isConnected&&!control.disabled)step(direction);},glyph(direction));
    control.setAttribute('aria-label',labels[direction<0?0:1]);
    return control;
  });
  const setFill=(percent:number)=>track.style.setProperty('--fill',slider.disabled?'0%':`${percent}%`);
  return {root:element('div','air-temperature-controls',buttons[0],track,buttons[1]),buttons,setFill};
}

export function brightnessSurface(slider:HTMLInputElement,tone:BrightnessTone,endpoints:readonly [Node,Node]):HTMLElement{
  slider.classList.add('native-slider','brightness-slider');
  return element('div',`brightness-track brightness-${tone}`,slider,
    element('span','brightness-endpoint brightness-min',endpoints[0]),
    element('span','brightness-endpoint brightness-max',endpoints[1]));
}
