import {element} from '../dom';
import {bindRangeInteraction} from './adjustment-surfaces';
import {controlHeading} from './control-heading';
import {deferDuringGesture} from '../component';

export function rangeCardShell(classes:string,title:string,headingOptions:Parameters<typeof controlHeading>[1]) {
  const heading=controlHeading(title,{...headingOptions,inputCard:true});
  return {heading,root:element('section',`native-card ${classes}`,heading.root)};
}

export interface RangeState {
  bounds:readonly [number,number,number];
  position:number | undefined;
  blocked:boolean;
  paint:(input:HTMLInputElement, preview:boolean)=>void;
  commit:(position:number)=>void;
  restore?:()=>void;
  start?:()=>void;
  ended?:()=>void;
}

export function rangeInput(className='', label?:string, focusKey?:string):HTMLInputElement {
  const input=element('input', className);
  input.type='range';
  if(label)input.setAttribute('aria-label',label);
  if(focusKey)input.dataset.focusKey=focusKey;
  return input;
}

export function mountRange(root:HTMLElement,input:HTMLInputElement,initial:RangeState) {
  let state=initial;
  let settleFrame=0;
  const pending=deferDuringGesture((next:RangeState)=>{
    state=next;
    const [min,max,step]=state.bounds;
    input.min=String(min);input.max=String(max);input.step=String(step);
    if (state.position!==undefined) input.value=String(state.position);
    input.disabled=state.blocked;
    state.paint(input,false);
  });
  const gesture=bindRangeInteraction(input,root,{
    start:()=>{
      cancelAnimationFrame(settleFrame);
      pending.begin();
      state.start?.();
    },
    preview:fromInput=>state.paint(input,fromInput),
    restore:()=>state.restore?.(), commit:()=>state.commit(input.valueAsNumber),
    ended:()=>state.ended?.(),
    settled(cancelled){
      // A range can emit change after pointerup. Keep its local target until
      // that event has used the same binding and bounds as the preview.
      if(cancelled)pending.end();
      else settleFrame=requestAnimationFrame(()=>pending.end());
    },
  });
  function update(next:RangeState) {
    if(next.blocked&&gesture.active)gesture.cancel();
    pending.update(next);
  }
  update(initial);
  return {root,input,update,gesture,destroy(){
    cancelAnimationFrame(settleFrame);
    gesture.destroy();
  }};
}
