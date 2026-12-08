import {moveDeviceIds} from '../local-preferences';
import {CARD_HOLD_MS,CARD_MOVE_TOLERANCE} from './card-hold';
import './monitor-reorder.css';

type Point={x:number;y:number};
type Item={id:string;nodes:HTMLElement[];boxes:DOMRect[]};
interface ReorderOptions {
 ids:()=>readonly string[];
 nodes:(id:string)=>HTMLElement[];
 canStart:()=>boolean;
 commit:(before:readonly string[],after:readonly string[],from:string,to:string)=>void;
 ended:(dragged:boolean)=>void;
 ignore:string;
 scroll?:HTMLElement;
 keyboardTarget?:(id:string,key:string,node:HTMLElement)=>string|undefined;
}
interface Press {
 id:string;pointer:number;start:Point;point:Point;capture:Element;
 events:AbortController;timer:ReturnType<typeof setTimeout>;items?:Item[];
 scrollTop:number;frame?:number;slots?:HTMLElement[];target?:HTMLElement;
}

/** Reorders mounted rows or video tiles using transforms while a pointer is held. */
export class MonitorReorder {
 private press?:Press;
 get engaged():boolean{return this.press!==undefined;}
 constructor(private host:HTMLElement,private options:ReorderOptions){
  host.addEventListener('pointerdown',this.down);
  host.addEventListener('dragstart',event=>{
   if(this.id(event.target))event.preventDefault();
  });
  host.addEventListener('keydown',this.key);
 }
 private id(target:EventTarget|null):string|undefined{
  const item=target instanceof Element?target.closest<HTMLElement>('[data-monitor-order-id]'):null;
  return item&&this.host.contains(item)?item.dataset.monitorOrderId:undefined;
 }
 private down=(event:PointerEvent):void=>{
  if(!event.isPrimary||event.button!==0||this.press||!this.options.canStart()||
     (event.target instanceof Element&&event.target.closest(this.options.ignore)))return;
  const id=this.id(event.target);
  if(!id||!this.options.ids().includes(id)||this.options.ids().length<2)return;
  const start={x:event.clientX,y:event.clientY},events=new AbortController(),capture=event.target as Element;
  const press:Press={id,pointer:event.pointerId,start,point:start,capture,events,
   scrollTop:this.options.scroll?.scrollTop??0,timer:setTimeout(()=>this.hold(press),CARD_HOLD_MS)};
  this.press=press;
  this.host.dataset.monitorPressing='true';
  const scope={signal:events.signal,capture:true};
  document.addEventListener('pointermove',e=>this.move(press,e),scope);
  document.addEventListener('pointerup',e=>{if(e.pointerId===press.pointer)this.finish(true,{x:e.clientX,y:e.clientY});},scope);
  document.addEventListener('pointercancel',e=>{if(e.pointerId===press.pointer)this.finish(false);},scope);
  capture.addEventListener('lostpointercapture',e=>{if((e as PointerEvent).pointerId===press.pointer)this.finish(false);},{signal:events.signal});
  if(event.pointerType==='mouse')this.capturePointer(press);
  if(event.pointerType==='touch')document.addEventListener('touchmove',move=>{
   if(this.press?.items)move.preventDefault();
  },{...scope,passive:false});
  window.addEventListener('blur',()=>this.finish(false),{signal:events.signal});
 };
 private hold(press:Press):void{
  if(this.press!==press||!this.host.isConnected||!this.options.canStart()){this.finish(false);return;}
  const items=this.options.ids().map(id=>{
   const nodes=this.options.nodes(id);
   return {id,nodes,boxes:nodes.map(node=>node.getBoundingClientRect())};
  }).filter(item=>item.nodes.length);
  if(items.length<2||!items.some(item=>item.id===press.id)){this.finish(false);return;}
  press.items=items;
  press.slots=items.find(item=>item.id===press.id)?.boxes.map(box=>{
   const slot=this.slot();this.positionSlot(slot,box,0);return slot;
  });
  press.target=this.slot();press.target.classList.add('monitor-order-target');press.target.hidden=true;
  this.host.dataset.monitorDragging='true';
  if(!press.capture.hasPointerCapture(press.pointer))this.capturePointer(press);
  this.paint(press);
 }
 private capturePointer(press:Press):void{
  try{press.capture.setPointerCapture(press.pointer);}catch{/* Document listeners still own the gesture. */}
 }
 private slot():HTMLElement{
  const slot=document.createElement('span');
  slot.className='monitor-order-slot';slot.setAttribute('aria-hidden','true');
  this.host.append(slot);
  return slot;
 }
 private positionSlot(slot:HTMLElement,box:DOMRect,scrollOffset:number):void{
  slot.style.left=box.left+'px';slot.style.top=box.top-scrollOffset+'px';
  slot.style.width=box.width+'px';slot.style.height=box.height+'px';
 }
 private move(press:Press,event:PointerEvent):void{
  if(event.pointerId!==press.pointer)return;
  press.point={x:event.clientX,y:event.clientY};
  if(!press.items){
   if(Math.hypot(press.point.x-press.start.x,press.point.y-press.start.y)>CARD_MOVE_TOLERANCE)this.finish(false);
   return;
  }
  event.preventDefault();
  this.paint(press);
 }
 private hit(press:Press,point:Point):string|undefined{
  const scroll=this.options.scroll,dy=(scroll?.scrollTop??0)-press.scrollTop;
  if(scroll){
   const box=scroll.getBoundingClientRect();
   if(point.y<box.top||point.y>=box.bottom||point.x<box.left||point.x>=box.right)return;
  }
  // Hit test against camera slots only. Blank cells and gaps have no item.
  return press.items?.find(({boxes})=>boxes.some(box=>
   point.x>=box.left&&point.x<box.right&&point.y+dy>=box.top&&point.y+dy<box.bottom))?.id;
 }
 private paint(press:Press):void{
  const items=press.items;
  if(!items)return;
  const scroll=this.options.scroll,dy=(scroll?.scrollTop??0)-press.scrollTop;
  for(const slot of press.slots??[])slot.style.translate='0 '+(-dy)+'px';
  const hit=this.hit(press,press.point),base=items.map(item=>item.id);
  const order=hit?moveDeviceIds(base,press.id,hit)??base:base;
  if(press.target){
   const target=hit!==press.id?items.find(item=>item.id===hit):undefined;
   press.target.hidden=!target;
   if(target)this.positionSlot(press.target,target.boxes[0],dy);
  }
  for(const [index,item] of items.entries()){
   const grabbed=item.id===press.id,slot=items[order.indexOf(item.id)].boxes[0],origin=items[index].boxes[0];
   const x=grabbed?(scroll?0:press.point.x-press.start.x):slot.left-origin.left;
   const y=grabbed?press.point.y-press.start.y+dy:slot.top-origin.top;
   for(const node of item.nodes){
    node.dataset.monitorDragItem=grabbed?'source':'shift';
    node.style.setProperty('--monitor-drag-x',x+'px');node.style.setProperty('--monitor-drag-y',y+'px');
   }
  }
  if(scroll&&press.frame===undefined){
   const bounds=scroll.getBoundingClientRect(),distance=32;
   const speed=press.point.y<bounds.top+distance?-10:press.point.y>bounds.bottom-distance?10:0;
   if(speed)press.frame=requestAnimationFrame(()=>{
    press.frame=undefined;
    if(this.press!==press)return;
    const before=scroll.scrollTop;scroll.scrollTop+=speed;
    if(before!==scroll.scrollTop)this.paint(press);
   });
  }
 }
 private key=(event:KeyboardEvent):void=>{
  if(event.key==='Escape'&&this.cancel()){event.preventDefault();event.stopImmediatePropagation();return;}
  if(!event.altKey||event.ctrlKey||event.metaKey||event.shiftKey||
     !this.options.canStart()||this.press)return;
  const id=this.id(event.target);
  if(!id||(!this.options.scroll&&!this.options.nodes(id).some(node=>node===event.target)))return;
  const ids=this.options.ids(),index=ids.indexOf(id);
  if(index<0)return;
  if(!['ArrowUp','ArrowDown','ArrowLeft','ArrowRight'].includes(event.key))return;
  const offset=event.key==='ArrowUp'?-1:event.key==='ArrowDown'?1:0;
  const target=this.options.keyboardTarget
   ?this.options.keyboardTarget(id,event.key,event.target as HTMLElement)
   :offset?ids[index+offset]:undefined;
  if(!target)return;
  event.preventDefault();
  const next=moveDeviceIds(ids,id,target);
  if(next)this.options.commit(ids,next,id,target);
 };
 cancel():boolean{
  const engaged=this.engaged;
  this.finish(false);
  return engaged;
 }
 private finish(drop:boolean,point?:Point):void{
  const press=this.press;
  if(!press)return;
  this.press=undefined;
  press.events.abort();clearTimeout(press.timer);
  if(press.frame!==undefined)cancelAnimationFrame(press.frame);
  delete this.host.dataset.monitorPressing;
  if(press.capture.hasPointerCapture(press.pointer))press.capture.releasePointerCapture(press.pointer);
  if(!press.items){this.options.ended(false);return;}
  const before=press.items.map(item=>item.id),hit=point&&this.hit(press,point);
  for(const {nodes} of press.items)for(const node of nodes){
   delete node.dataset.monitorDragItem;
   node.style.removeProperty('--monitor-drag-x');node.style.removeProperty('--monitor-drag-y');
  }
  for(const slot of press.slots??[])slot.remove();
  press.target?.remove();
  delete this.host.dataset.monitorDragging;
  this.suppressRelease();
  const after=drop&&hit?moveDeviceIds(before,press.id,hit):undefined;
  if(after&&hit&&this.options.canStart())this.options.commit(before,after,press.id,hit);
  this.options.ended(true);
 }
 private suppressRelease():void{
  // In particular, cancel the label click before it activates the checkbox.
  const abort=new AbortController(),options={capture:true,signal:abort.signal};
  const suppress=(event:MouseEvent)=>{
   if(event.detail>0){event.preventDefault();event.stopImmediatePropagation();}
  };
  document.addEventListener('click',suppress,options);
  document.addEventListener('dblclick',suppress,options);
  document.addEventListener('pointerdown',()=>abort.abort(),options);
  setTimeout(()=>abort.abort(),400);
 }
}
