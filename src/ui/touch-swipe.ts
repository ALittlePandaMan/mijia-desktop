import {CARD_HOLD_MS,CARD_MOVE_TOLERANCE} from './card-hold';
import {guardContact,tip,watchContact,type Contact} from './touch-input';

type Direction=-1|1;

// A gesture belongs to its first axis. A later reversal cannot turn a scroll,
// a held reorder, or a cancelled swipe into another gesture.
export class HorizontalSwipe {
  private direction?:Direction|0;
  constructor(private start:Contact,private width:number){}
  move(p:Contact){
    const x=p.clientX-this.start.clientX,y=Math.abs(p.clientY-this.start.clientY);
    if(this.direction===undefined&&Math.hypot(x,y)>CARD_MOVE_TOLERANCE){
      this.direction=p.timeStamp-this.start.timeStamp>=CARD_HOLD_MS||Math.abs(x)<1.5*y?0:x<0?1:-1;
    }
    if(this.direction&&x*this.direction>0)this.direction=0;
    return this.direction;
  }
  release(p:Contact):Direction|undefined{
    const dir=this.move(p),dx=Math.abs(p.clientX-this.start.clientX);
    const threshold=Math.min(96,Math.max(48,this.width*.12));
    if(dir&&dx>=threshold&&dx>=1.5*Math.abs(p.clientY-this.start.clientY))return dir;
  }
}

export function swipeSurface(target:Element){
  return !target.closest('button:not(.device-card-open,.home-monitor-card),a,input,select,textarea,[contenteditable=true],[role=slider],[role=dialog],[role=menu],.card-control,.device-shortcut,.camera-card-tools,.monitor-name,.monitor-tile-tools,.monitor-quality-menu,.camera-lens-swap,.monitor-pagination,.scene-task,.scene-shortcuts');
}

// Observe the same pointer as the existing card/menu handlers. Never steal
// capture from a slider, a long press, a scrolling container or a video pane.
export function bindHorizontalSwipe(host:HTMLElement,prepare:(target:Element)=>((delta:Direction)=>void)|undefined){
  let cancel:(()=>void)|undefined;
  host.addEventListener('pointerdown',down=>{
    if(cancel||!tip(down)||!(down.target instanceof Element)||!swipeSurface(down.target))return;
    const commit=prepare(down.target);
    if(!commit)return;
    const swipe=new HorizontalSwipe(down,host.clientWidth);
    const events=new AbortController(),scope={signal:events.signal,capture:true};
    let suppress:ReturnType<typeof guardContact>|undefined;
    const stop=watchContact(host,down,()=>finish());
    const finish=(up?:PointerEvent)=>{
      events.abort();stop();cancel=undefined;
      const delta=up&&swipe.release(up);
      if(delta&&!suppress)suppress=guardContact(host,down);
      suppress?.(true);
      if(!delta)return;
      // Finish card/monitor pointerup and their deferred work before navigating.
      const frame=requestAnimationFrame(()=>{
        cancel=undefined;
        if(host.isConnected&&!document.hidden)commit(delta);
      });
      cancel=()=>{cancelAnimationFrame(frame);cancel=undefined;};
    };
    cancel=()=>finish();
    document.addEventListener('pointermove',e=>{
      if(e.pointerId!==down.pointerId)return;
      const direction=swipe.move(e);
      if(direction===0)finish();
      else if(direction)suppress??=guardContact(host,down);
    },scope);
    document.addEventListener('pointerup',e=>{if(e.pointerId===down.pointerId)finish(e);},scope);
    for(const type of ['pointercancel','lostpointercapture'] as const){
      document.addEventListener(type,e=>{if(e.pointerId===down.pointerId)finish();},scope);
    }
  },{capture:true});
  return ()=>cancel?.();
}
