import {ContactPress, directInput, guardContact, TapPair, tip, watchContact, type Contact} from './touch-input';

// The owner of a video surface may change during fullscreen or a lens switch.
// Keep tap candidates local to that surface and cancel them on every handoff.
export function touchTaps(node:HTMLElement,actions:{
  accepts:(e:PointerEvent)=>boolean;
  single:()=>void;
  double?:(e:Contact)=>void;
  hold?:(e:PointerEvent)=>void;
}){
  const lifetime=new AbortController(),{signal}=lifetime;
  const pair=new TapPair(()=>{if(node.isConnected)actions.single();},e=>actions.double?.(e));
  let press:ContactPress|undefined;
  let stop:(()=>void)|undefined;
  const clear=()=>{stop?.();pair.clear();};
  node.addEventListener('pointerdown',down=>{
    if(!tip(down)||!actions.accepts(down)){clear();return;}
    pair.down(down);
    press=new ContactPress(down);
    const active=new AbortController(),scope={signal:active.signal};
    const suppress=guardContact(node,down);
    const unwatch=watchContact(node,down,clear);
    stop=()=>{
      active.abort();unwatch();suppress(true);
      press=undefined;stop=undefined;
    };
    node.addEventListener('pointermove',e=>{
      if(e.pointerId===down.pointerId&&press?.move(e)!=='pending')clear();
    },scope);
    node.addEventListener('pointerup',e=>{
      if(e.pointerId!==down.pointerId||!press)return;
      const action=press.release(e);
      stop?.();
      if(action==='tap'){
        if(actions.double)pair.up(e);
        else actions.single();
      }else{
        pair.clear();
        if(action==='hold')actions.hold?.(e);
      }
    },scope);
    for(const event of ['pointercancel','lostpointercapture'] as const)
      node.addEventListener(event,e=>{if(e.pointerId===down.pointerId)clear();},scope);
  },{signal});
  return {clear,dispose(){clear();lifetime.abort();}};
}

export function videoControl(target:EventTarget|null){
  return target instanceof Element&&!!target.closest(
    'button,input,select,textarea,[role=menu],[role=dialog],.camera-quality-modal,.camera-live-actions,.camera-playback-timeline,.monitor-tile-tools,.camera-lens-swap,.camera-card-tools');
}

export function playbackTools(deck:HTMLElement,enabled:()=>boolean){
  let timer:ReturnType<typeof setTimeout>|undefined;
  const hide=()=>{clearTimeout(timer);deck.removeAttribute('data-touch-tools');};
  const show=()=>{
    hide();
    deck.dataset.touchTools='';
    timer=setTimeout(hide,3000);
  };
  const taps=touchTaps(deck,{
    accepts:e=>enabled()&&!videoControl(e.target)&&!deck.querySelector('[data-touch-zoom]'),
    single:()=>deck.hasAttribute('data-touch-tools')?hide():show()
  });
  deck.addEventListener('pointerdown',event=>{
    if(directInput(event)&&enabled()&&videoControl(event.target))show();
  });
  return {show,clear(){hide();taps.clear();}};
}
