import {CARD_HOLD_MS, CARD_MOVE_TOLERANCE} from './card-hold';

export const directInput = (e: {pointerType?:string}) => e.pointerType==='touch'||e.pointerType==='pen';
export const tip = (e: PointerEvent) => directInput(e) && e.button===0 && e.isPrimary;
export type Contact = Pick<PointerEvent,'clientX'|'clientY'|'timeStamp'|'pointerType'>;
const distance = (a:Contact,b:Contact) => Math.hypot(a.clientX-b.clientX,a.clientY-b.clientY);

/** Once scrolling wins, returning to the down position cannot arm a menu. */
export class ContactPress {
  phase:'pending'|'drag'|'scroll'='pending';
  constructor(readonly start:Contact,private locked=false,private arranging=false){}
  move(point:Contact){
    if(this.phase==='pending' && distance(this.start,point)>CARD_MOVE_TOLERANCE){
      this.phase=!this.locked&&(this.arranging||point.timeStamp-this.start.timeStamp>=CARD_HOLD_MS)?'drag':'scroll';
    }
    return this.phase;
  }
  release(point:Contact){
    if(this.phase!=='pending'||distance(this.start,point)>CARD_MOVE_TOLERANCE)return 'cancel';
    return point.timeStamp-this.start.timeStamp>=CARD_HOLD_MS?'hold':'tap';
  }
}

export const DOUBLE_TAP_MS=300;
export const sameTap=(a:Contact,b:Contact)=>a.pointerType===b.pointerType &&
  b.timeStamp>=a.timeStamp && b.timeStamp-a.timeStamp<=DOUBLE_TAP_MS && distance(a,b)<=24;

/** Single tap waits for the second down. Double tap runs inside the second up. */
export class TapPair {
  private pending?:Contact;
  private second=false;
  private timer?:ReturnType<typeof setTimeout>;
  constructor(private single:()=>void,private double:(point:Contact)=>void){}
  down(point:Contact){
    if(!this.pending)return;
    if(sameTap(this.pending,point)){
      this.clear();
      this.second=true;
    }else{
      this.clear();
      this.single();
    }
  }
  up(point:Contact){
    if(this.second){
      this.clear();
      this.double(point);
    }else{
      this.pending=point;
      this.timer=setTimeout(()=>{this.clear();this.single();},DOUBLE_TAP_MS);
    }
  }
  clear(){clearTimeout(this.timer);this.pending=undefined;this.second=false;}
}

// Only filter events promoted from this contact on this surface. Any new
// physical pointerdown (including a real mouse press) retires the filter.
export function guardContact(node:HTMLElement,down:PointerEvent){
  const life=new AbortController();
  const options={capture:true,signal:life.signal};
  let consumed=false;
  const block=(event:MouseEvent)=>{
    const type=(event as PointerEvent).pointerType;
    if(type==='mouse'||event.type!=='contextmenu'&&(!consumed||event.detail===0))return;
    if(event.type==='contextmenu' && event.button!==2&&!directInput(event as PointerEvent))return;
    event.preventDefault();event.stopImmediatePropagation();
  };
  for(const name of ['click','dblclick','contextmenu'] as const)node.addEventListener(name,block,options);
  document.addEventListener('pointerdown',()=>life.abort(),options);
  document.addEventListener('keydown',()=>life.abort(),options);
  return (suppress:boolean)=>{
    consumed=suppress;
    if(suppress||directInput(down))setTimeout(()=>life.abort(),450);
    else life.abort();
  };
}

export function captureContact(node:Element,id:number){
  try{node.setPointerCapture(id);}catch{/* Pointer may have been cancelled by the compositor. */}
}
export function releaseContact(node:Element,id:number){
  if(node.hasPointerCapture(id))node.releasePointerCapture(id);
}

/** Temporary listeners exist only during an active press. */
export function watchContact(node:HTMLElement,down:PointerEvent,cancel:()=>void,dragging?:()=>boolean){
  const life=new AbortController();
  const {signal}=life;
  window.addEventListener('blur',cancel,{signal});
  window.addEventListener('pagehide',cancel,{signal});
  document.addEventListener('pointerdown',e=>{if(e.pointerId!==down.pointerId)cancel();},{signal,capture:true});
  document.addEventListener('visibilitychange',()=>{if(document.hidden)cancel();},{signal});
  const observer=new MutationObserver(()=>{if(!node.isConnected)cancel();});
  observer.observe(document.documentElement,{subtree:true,childList:true});
  if(dragging&&down.pointerType==='touch'){
    node.addEventListener('touchmove',e=>{
      if(e.cancelable && dragging())e.preventDefault();
    },{signal,capture:true,passive:false});
  }
  return ()=>{observer.disconnect();life.abort();};
}
