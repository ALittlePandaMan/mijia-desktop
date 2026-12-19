import {isTauri} from '@tauri-apps/api/core';
import {isMacDesktop} from '../desktop-platform';
import {getCurrentWindow} from '@tauri-apps/api/window';
import appIconUrl from '../assets/brand/app-icon-blue.svg?url';
import {element} from './dom';
import './desktop-frame.css';
import {nativeFullscreen,setNativeFullscreen} from '../desktop-fullscreen';
import {showThemedWindow} from '../appearance';

import {TapPair} from './touch-input';
import {CARD_HOLD_MS} from './card-hold';
import {bindTouchWindow,type WindowMove} from './touch-window';

export interface DesktopWindow {
  minimize():Promise<void>;
  toggleMaximize():Promise<void>;
  close():Promise<void>;
  startDragging():Promise<void>;
  moveContact?(point:WindowMove):Promise<void>;
  isMaximized():Promise<boolean>;
  isMinimized?():Promise<boolean>;
  setFullscreen?(value:boolean):Promise<void>;
  onResized(handler:()=>void):Promise<()=>void>;
}

type CaptionIcon='minimize'|'maximize'|'restore'|'close';
function captionIcon(kind:CaptionIcon):SVGSVGElement {
  const ns='http://www.w3.org/2000/svg',svg=document.createElementNS(ns,'svg');
  svg.setAttribute('viewBox','0 0 16 16');svg.setAttribute('class','icon');svg.setAttribute('aria-hidden','true');
  svg.dataset.iconName='desktop:'+kind;svg.dataset.iconSource='desktop-window';
  svg.setAttribute('fill','none');svg.setAttribute('stroke','currentColor');svg.setAttribute('stroke-width','1.5');
  svg.setAttribute('stroke-linecap','round');svg.setAttribute('stroke-linejoin','round');
  if(kind==='maximize'||kind==='restore'){
    if(kind==='restore'){
      const back=document.createElementNS(ns,'path');back.setAttribute('d','M5.5 5.5v-3h8v8h-3');svg.append(back);
    }
    const box=document.createElementNS(ns,'rect');
    for(const [name,value]of Object.entries(kind==='maximize'?{x:'3.5',y:'3.5',width:'9',height:'9',rx:'1'}:{x:'2.5',y:'5.5',width:'8',height:'8',rx:'1'}))box.setAttribute(name,value);
    svg.append(box);
  }else{
    const path=document.createElementNS(ns,'path');path.setAttribute('d',kind==='minimize'?'M3 8h10':'M3 3l10 10M13 3L3 13');svg.append(path);
  }
  return svg;
}

/** Separate from App renders so device updates never recreate the window frame. */
export function mountDesktopFrame(native:DesktopWindow,title='米家'):HTMLElement {
  const lifetime=new AbortController();let disposed=false,unlisten:(()=>void)|undefined;
  window.addEventListener('pagehide',()=>{disposed=true;lifetime.abort();unlisten?.();},{once:true});
  document.body.classList.add('desktop-framed');
  const bar=element('header','desktop-titlebar');
  const monitorActions=element('div','desktop-monitor-actions');
  const exit=element('button','desktop-monitor-action','退出监控');exit.type='button';exit.addEventListener('click',()=>window.dispatchEvent(new Event('monitor-exit')));
  const fullscreen=element('button','desktop-monitor-action','全屏');fullscreen.type='button';fullscreen.addEventListener('click',()=>{void setNativeFullscreen(!nativeFullscreen()).catch(()=>{});});
  window.addEventListener('desktop-fullscreen-state',()=>{fullscreen.textContent=nativeFullscreen()?'退出全屏':'全屏';},{signal:lifetime.signal});
  if(isTauri()){
    let ownsNative=false;
    let transition=Promise.resolve();
    document.addEventListener('fullscreenchange',()=>{
      transition=transition.then(async()=>{
        if(disposed)return;
        if(document.fullscreenElement){
          if(!ownsNative&&!nativeFullscreen()){await setNativeFullscreen(true);ownsNative=true;}
        }else if(ownsNative){
          await setNativeFullscreen(false);ownsNative=false;
        }
      }).catch(error=>console.warn('Window fullscreen failed',error));
    },{signal:lifetime.signal});
  }
  monitorActions.append(exit,fullscreen);
  const run=(operation:()=>Promise<void>)=>{void operation().catch(error=>console.warn('Window action failed',error));};
  const mac=isMacDesktop();
  document.body.classList.toggle('macos-native',mac);
  bar.append(monitorActions);
  const updateCaption=mac?undefined:addCustomCaption(bar,native,title,lifetime,run);
  const update=async()=>{
    if(native.isMinimized)window.dispatchEvent(new CustomEvent('desktop-window-state',{detail:{minimized:await native.isMinimized()}}));
    if(!disposed)await updateCaption?.();
  };
  run(update);run(async()=>{const release=await native.onResized(()=>run(update));if(disposed)release();else unlisten=release;});
  document.body.prepend(bar);return bar;
}

function addCustomCaption(bar:HTMLElement,native:DesktopWindow,title:string,lifetime:AbortController,run:(operation:()=>Promise<void>)=>void):()=>Promise<void> {
  const appIcon=element('img','icon');appIcon.src=appIconUrl;appIcon.alt='';appIcon.draggable=false;appIcon.dataset.iconName='desktop:app';appIcon.dataset.iconSource='project-brand';
  const drag=element('div','desktop-title-drag',appIcon,element('span','',title));
  const actions=element('div','desktop-window-actions');
  const control=(label:string,asset:CaptionIcon,operation:()=>Promise<void>)=>{
    const button=element('button','desktop-window-button',captionIcon(asset));
    button.type='button';button.setAttribute('aria-label',label);button.setAttribute('aria-description',label);
    button.addEventListener('click',()=>run(operation));actions.append(button);return button;
  };
  control('最小化','minimize',()=>native.minimize());
  const maximize=control('最大化','maximize',()=>native.toggleMaximize());
  control('关闭窗口','close',()=>native.close()).classList.add('desktop-window-close');
  const update=async()=>{
    const maximized=await native.isMaximized();
    if(lifetime.signal.aborted)return;
    maximize.replaceChildren(captionIcon(maximized?'restore':'maximize'));
    maximize.setAttribute('aria-label',maximized?'还原':'最大化');maximize.setAttribute('aria-description',maximized?'还原':'最大化');
    maximize.setAttribute('aria-pressed',String(maximized));
  };
  const taps=new TapPair(()=>{},()=>run(()=>native.toggleMaximize()));
  let downAt=0;
  const touch=bindTouchWindow(drag,{
    accepts:()=>!nativeFullscreen(),
    down:event=>{downAt=event.timeStamp;taps.down(event);},
    started:()=>taps.clear(),
    finish:up=>{if(up&&up.timeStamp-downAt<CARD_HOLD_MS)taps.up(up);else taps.clear();},
    send:native.moveContact,
    error:()=>touch.cancel()
  });
  lifetime.signal.addEventListener('abort',()=>{touch.dispose();taps.clear();},{once:true});
  drag.addEventListener('mousedown',event=>{
    if(event.button!==0)return;
    taps.clear();
    run(()=>event.detail===2?native.toggleMaximize():native.startDragging());
  });
  bar.prepend(drag);bar.append(actions);return update;
}

export function setupDesktopFrame(title?:string,silentStartup=Promise.resolve(false)):void {
  if(!isTauri())return;
  mountDesktopFrame(getCurrentWindow(),title);
  void silentStartup.then(silent=>silent?undefined:showThemedWindow()).catch(error=>console.warn('Window show failed',error));
}
