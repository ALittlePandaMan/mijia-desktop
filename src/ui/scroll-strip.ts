import {CARD_HOLD_MS,CARD_MOVE_TOLERANCE} from './card-hold';
import {motionDuration} from './motion';

import {ContactPress,captureContact,directInput,guardContact,watchContact} from './touch-input';

interface TabOrder {
  menu?:(id:string,x:number,y:number)=>void;
  save(ids:string[]):void;
  ended():void;
}

/** A long press sorts the tabs. Moving before the hold pans the strip. */
export function bindScrollStrip(strip: HTMLElement, order?:TabOrder): void {
  let pointer: {id:number;x:number;y:number;start:number;mode:'press'|'pan'|'sort';tab?:HTMLElement;original?:HTMLElement[];contact?:{press:ContactPress;stop:()=>void;suppress:(used:boolean)=>void}} | undefined;
  let hold:ReturnType<typeof setTimeout>|undefined,scrollFrame=0;
  let suppressClick = false;
  const selector='[data-reorderable="true"]';
  const tabs=()=>Array.from(strip.querySelectorAll<HTMLElement>(`:scope > ${selector}`));
  const animations=new WeakMap<HTMLElement,Animation>();
  const motion=matchMedia('(prefers-reduced-motion: reduce)');
  const save=()=>order?.save(tabs().map(tab=>tab.dataset.roomId!));
  const capture=(id:number)=>{if(!strip.hasPointerCapture(id))strip.setPointerCapture(id);};
  if(order)strip.dataset.sortable='true';

  const moveTabs=(nodes:HTMLElement[],move:()=>void)=>{
    if(motion.matches){move();return;}
    const origin=strip.getBoundingClientRect().left+strip.clientLeft-strip.scrollLeft;
    const before=nodes.map(node=>({node,slot:node.offsetLeft,visual:node.getBoundingClientRect().left-origin}));
    move();
    const shifted=before.map(entry=>({...entry,next:entry.node.offsetLeft})).filter(entry=>entry.slot!==entry.next);
    if(!shifted.length)return;
    const duration=motionDuration('medium',190);
    for(const {node,visual,next} of shifted){
      animations.get(node)?.cancel();
      const distance=visual-next;
      if(Math.abs(distance)<1)continue;
      const animation=node.animate([{translate:`${distance}px`},{translate:'0px'}],{duration,easing:'cubic-bezier(.2,.8,.2,1)'});
      animations.set(node,animation);
      const reduce=()=>{if(motion.matches)animation.cancel();};
      const cleanup=()=>{
        motion.removeEventListener('change',reduce);
        if(animations.get(node)===animation)animations.delete(node);
      };
      motion.addEventListener('change',reduce);
      void animation.finished.then(cleanup,cleanup);
    }
  };

  const reorder=()=>{
    const tab=pointer?.tab;if(!tab||!pointer)return;
    const x=pointer.x-strip.getBoundingClientRect().left-strip.clientLeft+strip.scrollLeft;
    const list=tabs(),peers=list.filter(peer=>peer!==tab);
    // Use layout coordinates so moving text can't move the insertion boundary.
    const before=peers.find(peer=>x<peer.offsetLeft+peer.offsetWidth/2);
    const anchor=before??peers.at(-1)?.nextElementSibling??null;
    if(anchor!==tab&&tab.nextElementSibling!==anchor){
      const focused=document.activeElement===tab;
      moveTabs(list,()=>strip.insertBefore(tab,anchor));
      if(focused)tab.focus({preventScroll:true});
    }
  };
  const scrollEdge=()=>{
    if(pointer?.mode!=='sort'||!strip.isConnected)return;
    const {left,right,top,bottom}=strip.getBoundingClientRect(),{x,y}=pointer;
    if(y>=top&&y<=bottom){
      const step=x<left+32?-Math.min(12,(left+32-x)/3):x>right-32?Math.min(12,(x-right+32)/3):0;
      const before=strip.scrollLeft;
      if(step)strip.scrollLeft+=step;
      if(before!==strip.scrollLeft)reorder();
    }
    scrollFrame=requestAnimationFrame(scrollEdge);
  };
  const end=(commit:boolean,up?:PointerEvent)=>{
    if(!pointer)return;
    const {id,mode,tab,original,start,contact}=pointer;pointer=undefined;
    contact?.stop();
    const action=up&&commit?contact?.press.release(up):'cancel';
    contact?.suppress(action!=='tap');
    clearTimeout(hold);cancelAnimationFrame(scrollFrame);
    const gestured=strip.hasAttribute('data-tab-gesture');
    delete strip.dataset.tabGesture;
    strip.classList.remove('is-panning','is-reordering');
    tab?.classList.remove('is-reordering-tab');
    if(strip.hasPointerCapture(id))strip.releasePointerCapture(id);
    if(!contact&&mode!=='press'){
      suppressClick=true;setTimeout(()=>{suppressClick=false;},0);
    }
    if(original){
      if(commit){if(tabs().some((node,index)=>node!==original[index]))save();}
      else {
        moveTabs(original,()=>strip.append(...original));
        strip.scrollLeft=start;
      }
      if(tab?.isConnected)tab.focus({preventScroll:true});
    }
    if(action==='hold'&&up&&tab?.dataset.roomId)order?.menu?.(tab.dataset.roomId,up.clientX,up.clientY);
    if(gestured)setTimeout(()=>order?.ended(),0);
  };

  strip.addEventListener('pointerdown', event => {
    if(pointer||event.button!==0||!event.isPrimary||directInput(event)&&!order)return;
    const target=event.target instanceof Element?event.target.closest<HTMLElement>(selector):null;
    const direct=directInput(event);
    const tab=order&&target&&(tabs().length>1||direct)?target:undefined;
    if(!tab&&strip.scrollWidth<=strip.clientWidth)return;
    pointer={id:event.pointerId,x:event.clientX,y:event.clientY,start:strip.scrollLeft,mode:'press',tab};
    if(direct){
      if(tab)strip.dataset.tabGesture='true';
      const stop=watchContact(strip,event,()=>end(false),()=>pointer?.mode==='sort');
      pointer.contact={press:new ContactPress(event),stop,suppress:guardContact(strip,event)};
      return;
    }
    if(!tab)return;
    strip.dataset.tabGesture='true';
    hold=setTimeout(()=>{
      if(pointer?.mode!=='press'||!strip.isConnected)return;
      pointer.mode='sort';pointer.original=tabs();
      strip.classList.add('is-reordering');tab.classList.add('is-reordering-tab');
      capture(pointer.id);scrollFrame=requestAnimationFrame(scrollEdge);
    },CARD_HOLD_MS);
  });
  strip.addEventListener('pointermove', event => {
    if(!pointer||pointer.id!==event.pointerId)return;
    if(!pointer.contact&&!(event.buttons&1)){end(false);return;}
    if(pointer.contact&&pointer.mode==='press'){
      const phase=pointer.contact.press.move(event);
      if(phase==='pending')return;
      if(phase==='drag'&&pointer.tab&&tabs().length>1){
        pointer.mode='sort';pointer.original=tabs();
        strip.classList.add('is-reordering');pointer.tab.classList.add('is-reordering-tab');
        captureContact(strip,pointer.id);scrollFrame=requestAnimationFrame(scrollEdge);
      }else{
        // Do not abandon a horizontal pan because its first sample was diagonal.
        if(Math.abs(event.clientX-pointer.x)<=CARD_MOVE_TOLERANCE)return;
        pointer.mode='pan';strip.classList.add('is-panning');captureContact(strip,pointer.id);
      }
    }
    if(pointer.mode==='sort'){
      pointer.x=event.clientX;pointer.y=event.clientY;
      reorder();event.preventDefault();return;
    }
    const delta=event.clientX-pointer.x,threshold=pointer.tab?CARD_MOVE_TOLERANCE:6;
    if(pointer.mode==='press'){
      if(Math.hypot(delta,event.clientY-pointer.y)<=threshold)return;
      clearTimeout(hold);
      if(Math.abs(delta)<=threshold||strip.scrollWidth<=strip.clientWidth){end(false);return;}
      pointer.mode='pan';strip.classList.add('is-panning');capture(pointer.id);
    }
    event.preventDefault();strip.scrollLeft=pointer.start-delta;
  });
  strip.addEventListener('pointerup',event=>{
    if(pointer?.id!==event.pointerId)return;
    const {top,bottom}=strip.getBoundingClientRect();
    if(pointer.mode!=='press')event.preventDefault();
    end(event.clientY>=top&&event.clientY<=bottom,event);
  });
  for(const type of ['pointercancel','lostpointercapture','pointerleave'] as const)strip.addEventListener(type,event=>{
    if(pointer?.id!==event.pointerId)return;
    if(type==='lostpointercapture'&&event.target!==strip||type==='pointerleave'&&pointer.contact)return;
    if(type!=='pointerleave'||!strip.hasPointerCapture(event.pointerId))end(false);
  });
  strip.addEventListener('contextmenu',event=>{if(pointer?.mode==='sort')event.preventDefault();});
  strip.addEventListener('keydown',event=>{
    if(event.key==='Escape'&&pointer?.mode==='sort'){
      event.preventDefault();event.stopPropagation();end(false);return;
    }
    if(!order||pointer||!event.altKey||!['ArrowLeft','ArrowRight'].includes(event.key))return;
    const tab=event.target;
    if(!(tab instanceof HTMLElement)||!tab.matches(selector))return;
    event.preventDefault();event.stopPropagation();
    const list=tabs(),direction=event.key==='ArrowLeft'?-1:1,neighbor=list[list.indexOf(tab)+direction];
    if(!neighbor)return;
    strip.insertBefore(tab,direction<0?neighbor:neighbor.nextElementSibling);
    save();tab.focus({preventScroll:true});tab.scrollIntoView({block:'nearest',inline:'nearest'});
  });
  strip.addEventListener('click', event => { if (suppressClick) { event.preventDefault(); event.stopImmediatePropagation(); } }, true);
  strip.addEventListener('wheel', event => {
    if (Math.abs(event.deltaY) <= Math.abs(event.deltaX) || strip.scrollWidth <= strip.clientWidth) return;
    const previous = strip.scrollLeft, delta = event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? strip.clientWidth : 1);
    strip.scrollLeft += delta; if (strip.scrollLeft !== previous) event.preventDefault();
  }, { passive: false });
}
