import {desktopWidgets} from '../desktop-widgets';
import {windowsClient} from '../platform';
import {cancelCardPress} from './card-press';
/** Windows owns hold, movement and release natively; macOS and Linux drive the
 * same backend drag/grid engine from captured WebView pointer events. */
export class WidgetDrag{
 constructor(private readonly widgetId:string){}
 private card?:HTMLElement;private suppressedUntil=0;private disposed=false;private rebound?:Animation;
 private holdTimer?:ReturnType<typeof setTimeout>;private pointerId:number|null=null;private startedDrag=false;private startX=0;private startY=0;
 get suppressOpen(){return performance.now()<this.suppressedUntil;}
 get active(){return this.suppressedUntil===Infinity;}
 native(phase:string,_kind:'move'='move'){
  if(this.disposed)return;
  if(phase==='started'){this.stopRebound();this.suppressedUntil=Infinity;if(this.card){cancelCardPress(this.card);this.card.classList.add('widget-moving');}}
  else{this.card?.classList.remove('widget-moving');if(phase==='ended'){
   this.suppressedUntil=performance.now()+500;
   this.stopRebound();
   if(this.card&&!matchMedia('(prefers-reduced-motion: reduce)').matches){const animation=this.card.animate([{transform:'scale(.985)'},{transform:'scale(1)'}],{duration:300,easing:'cubic-bezier(.2,.8,.2,1)'});this.rebound=animation;void animation.finished.then(()=>{if(this.rebound===animation)this.rebound=undefined;}).catch(()=>{});}
  }else if(this.suppressedUntil===Infinity)this.suppressedUntil=performance.now()+100;}
 }
 bind(card:HTMLElement,report:(error:unknown)=>void):void{
  this.card=card;this.disposed=false;
  const clearPointer=()=>{
   clearTimeout(this.holdTimer);this.holdTimer=undefined;
   if(this.pointerId!==null){try{card.releasePointerCapture(this.pointerId);}catch{}}
   this.pointerId=null;this.startedDrag=false;
  };
  const beginDrag=()=>{
   if(this.disposed||this.startedDrag||this.pointerId===null)return;
   clearTimeout(this.holdTimer);this.holdTimer=undefined;
   this.startedDrag=true;
   this.suppressedUntil=Infinity;
   void desktopWidgets.gesture(this.widgetId,'begin','move').catch(error=>{
    if(this.suppressedUntil===Infinity)this.suppressedUntil=0;
    report(error);
   });
  };
  card.addEventListener('pointerdown',event=>{
   if(event.button!==0||(event.target as Element).closest('.device-shortcut,.card-control,.widget-menu'))return;
   this.stopRebound();
   if(windowsClient)return;
   clearPointer();
   this.pointerId=event.pointerId;this.startX=event.clientX;this.startY=event.clientY;
   try{card.setPointerCapture(event.pointerId);}catch{}
   this.holdTimer=setTimeout(beginDrag,180);
  });
  if(windowsClient)return;
  card.addEventListener('pointermove',event=>{
   if(event.pointerId!==this.pointerId||this.startedDrag)return;
   if(Math.hypot(event.clientX-this.startX,event.clientY-this.startY)>=6)beginDrag();
  });
  const endPointer=(commit:boolean)=>(event:PointerEvent)=>{
   if(event.pointerId!==this.pointerId)return;
   const dragging=this.startedDrag;
   clearPointer();
   if(dragging){
    this.suppressedUntil=performance.now()+200;
    void desktopWidgets.gesture(this.widgetId,commit?'end':'cancel','move').catch(()=>{});
   }
  };
  card.addEventListener('pointerup',endPointer(true));
  card.addEventListener('pointercancel',endPointer(false));
  card.addEventListener('lostpointercapture',endPointer(false));
 }
 reduceMotion(){this.stopRebound();}
 private stopRebound(){this.rebound?.cancel();this.rebound=undefined;}
 dispose(){clearTimeout(this.holdTimer);this.holdTimer=undefined;this.pointerId=null;this.startedDrag=false;this.disposed=true;this.stopRebound();this.card?.classList.remove('widget-moving');this.card=undefined;}
}
