import {invoke} from '@tauri-apps/api/core';
import {CARD_MOVE_TOLERANCE} from './card-hold';
import {captureContact,guardContact,releaseContact,tip,watchContact} from './touch-input';

type Point = Pick<PointerEvent,'screenX'|'screenY'|'clientX'|'clientY'>;
export interface WindowMove {
  phase:'start'|'move'|'end'|'cancel';
  id:number;seq:number;
  x:number;y:number;clientX:number;clientY:number;scale:number;
}
type Send = (point:WindowMove)=>Promise<void>;
const nativeMove:Send=point=>invoke('touch_window_move',{point});

// The requester serializes terminal events too, even if a new contact starts
// before the previous native position has been acknowledged.
export class WindowMoveQueue {
  private tail=Promise.resolve();
  private pending?:WindowMove;
  private frame?:number;
  private moving=false;
  private id=0;
  private seq=0;
  constructor(private send:Send,private error:(e:unknown)=>void){}
  private enqueue(point:WindowMove){
    this.tail=this.tail.then(()=>this.send(point)).catch(error=>{
      if(point.id===this.id)this.error(error);
    });
    return this.tail;
  }
  private point(phase:WindowMove['phase'],p:Point):WindowMove{
    return {phase,id:this.id,seq:this.seq++,x:p.screenX,y:p.screenY,
      clientX:p.clientX,clientY:p.clientY,scale:window.devicePixelRatio};
  }
  start(down:Point){
    this.id++;this.seq=0;
    this.enqueue(this.point('start',down));
  }
  move(p:Point){
    this.pending=this.point('move',p);
    this.schedule();
  }
  private schedule(){
    if(!this.pending||this.moving||this.frame!==undefined)return;
    this.frame=requestAnimationFrame(()=>{
      this.frame=undefined;
      const point=this.pending!;
      this.pending=undefined;
      this.moving=true;
      void this.enqueue(point).then(()=>{this.moving=false;this.schedule();});
    });
  }
  finish(point:Point,cancel:boolean){
    if(this.frame!==undefined)cancelAnimationFrame(this.frame);
    this.pending=undefined;this.frame=undefined;
    this.enqueue(this.point(cancel?'cancel':'end',point));
  }
}

export function bindTouchWindow(node:HTMLElement,options:{
  accepts:(event:PointerEvent)=>boolean;
  down?:(event:PointerEvent)=>void;
  finish?:(tap?:PointerEvent)=>void;
  started?:()=>void;
  send?:Send;
  error:(error:unknown)=>void;
}){
  const queue=new WindowMoveQueue(options.send??nativeMove,options.error);
  let cancel:(()=>void)|undefined;
  const begin=(down:PointerEvent)=>{
    if(cancel||!tip(down)||!options.accepts(down))return;
    down.preventDefault();
    const target=down.target as Element;
    const events=new AbortController(),scope={signal:events.signal,capture:true};
    const suppress=guardContact(node,down);
    const stop=watchContact(node,down,()=>finish());
    let moving=false;
    function finish(up?:PointerEvent){
      if(events.signal.aborted)return;
      events.abort();stop();suppress(true);cancel=undefined;
      releaseContact(target,down.pointerId);
      if(moving)queue.finish(up??down,!up);
      options.finish?.(!moving&&up&&distance(up)<=CARD_MOVE_TOLERANCE?up:undefined);
    }
    const distance=(e:PointerEvent)=>Math.hypot(e.screenX-down.screenX,e.screenY-down.screenY);
    cancel=()=>finish();
    options.down?.(down);
    // Keep capture on the original child so existing tap handling sees its up.
    captureContact(target,down.pointerId);
    document.addEventListener('pointermove',e=>{
      if(e.pointerId!==down.pointerId)return;
      if(!moving){
        if(distance(e)<=CARD_MOVE_TOLERANCE)return;
        moving=true;
        options.started?.();
        queue.start(down);
      }
      queue.move(e);
    },scope);
    document.addEventListener('pointerup',e=>{if(e.pointerId===down.pointerId)finish(e);},scope);
    for(const type of ['pointercancel','lostpointercapture'] as const){
      document.addEventListener(type,e=>{
        if(e.pointerId===down.pointerId)finish();
      },scope);
    }
    window.addEventListener('desktop-fullscreen-state',event=>{
      if((event as CustomEvent<boolean>).detail)finish();
    },scope);
    document.addEventListener('fullscreenchange',()=>finish(),scope);
  };
  node.addEventListener('pointerdown',begin);
  return {cancel:()=>cancel?.(),dispose(){cancel?.();node.removeEventListener('pointerdown',begin);}};
}
