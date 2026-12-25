import {hasMediaFrame,mediaView,softwareSurface} from '../media-surface';
import './camera-fullscreen-zoom.css';
import {directInput} from './touch-input';
import {anchored,touchTransform} from './touch-transform';

interface Point {x:number;y:number}
interface VideoGeometry {width:number;height:number;bounds:DOMRect;pictureWidth:number;pictureHeight:number}

const limit=(value:number,min:number,max:number)=>Math.max(min,Math.min(value,max));
const isControl=(target:EventTarget|null)=>target instanceof Element&&!!target.closest('button,input,select,textarea,[role=menu],.camera-quality-modal,.camera-live-actions,.camera-playback-timeline,.monitor-tile-tools,.monitor-quality-menu,.camera-lens-swap,.camera-card-tools');

/** Transform the picture only, in the fullscreen owner's local coordinates. */
export class CameraFullscreenZoom {
 private viewport?:HTMLElement;
 private scale=1;
 private offset:Point={x:0,y:0};
 private drag?:{id:number;start:Point;offset:Point};
 private observer?:ResizeObserver;
 private events?:AbortController;
 private releaseTouches?:()=>void;

 constructor(private host:HTMLElement,private fullscreenVideo:()=>HTMLVideoElement|undefined,private tap?:(view:HTMLElement)=>void){}

 sync():void{
  const viewport=this.fullscreenVideo()?.parentElement??undefined;
  if(viewport===this.viewport)return;
  this.close();
  if(!viewport)return;
  this.viewport=viewport;
  this.events=new AbortController();
  const {signal}=this.events,host=this.host;
  viewport.dataset.touchZoom='';
  this.releaseTouches=touchTransform(host,{
   ignore:target=>isControl(target)||!(target instanceof Node)||!host.contains(target),
   transform:({from,to,factor})=>{
    const geometry=this.geometry();
    if(!geometry)return;
    const scale=limit(this.scale*factor,1,6);
    if(scale===1&&this.scale===1)return;
    const motion={from:this.point(from.x,from.y,geometry),to:this.point(to.x,to.y,geometry),factor};
    this.paint(scale,anchored(this.offset,scale/this.scale,motion),geometry);
   },
   single:()=>this.tap?.(viewport),
   double:e=>{
    const geometry=this.geometry();
    if(!geometry)return;
    if(this.scale>1)this.reset();
    else this.zoom(2,this.point(e.clientX,e.clientY,geometry),geometry);
   },
  });
  host.addEventListener('wheel',this.wheel,{passive:false,signal});
  host.addEventListener('pointerdown',this.pointerDown,{signal});
  host.addEventListener('pointermove',this.pointerMove,{signal});
  for(const event of ['pointerup','pointercancel','lostpointercapture'] as const)host.addEventListener(event,this.pointerEnd,{signal});
  host.addEventListener('keydown',this.key,{signal});
 }

 close():void{
  this.releaseTouches?.();this.releaseTouches=undefined;
  this.viewport?.removeAttribute('data-touch-zoom');
  this.reset();
  this.events?.abort();this.events=undefined;this.viewport=undefined;
 }

 private reset():void{
  this.finishDrag();
  this.observer?.disconnect();
  const view=this.viewport;
  if(view){
   view.removeAttribute('data-camera-zoomed');
   for(const variable of ['--camera-zoom','--camera-pan-x','--camera-pan-y'])view.style.removeProperty(variable);
  }
  this.host.removeAttribute('data-camera-zoom-active');
  this.scale=1;this.offset={x:0,y:0};
 }

 private geometry():VideoGeometry|undefined{
  this.sync();
  const view=this.viewport,video=this.fullscreenVideo();
  if(!view||!video||!hasMediaFrame(video))return;
  const {clientWidth:width,clientHeight:height}=view;
  const bounds=view.getBoundingClientRect();
  if(!width||!height||!bounds.width||!bounds.height)return;
  const media=mediaView(video),visual=softwareSurface(video)?.canvas??video;
  const fit=getComputedStyle(visual).objectFit==='cover'?Math.max:Math.min;
  const ratio=fit(width/media.videoWidth,height/media.videoHeight);
  return {width,height,bounds,pictureWidth:media.videoWidth*ratio,pictureHeight:media.videoHeight*ratio};
 }

 private point(clientX:number,clientY:number,{width,height,bounds}:VideoGeometry):Point{
  return {x:(clientX-bounds.left)*width/bounds.width-width/2,y:(clientY-bounds.top)*height/bounds.height-height/2};
 }

 private paint(scale:number,offset:Point,{width,height,pictureWidth,pictureHeight}:VideoGeometry):void{
  if(scale===1){this.reset();return;}
  const view=this.viewport!;
  const x=Math.max(0,(pictureWidth*scale-width)/2),y=Math.max(0,(pictureHeight*scale-height)/2);
  this.offset={x:limit(offset.x,-x,x),y:limit(offset.y,-y,y)};
  if(this.scale===1){
   this.observer??=new ResizeObserver(()=>{
    const geometry=this.geometry();
    if(geometry&&this.scale>1)this.paint(this.scale,this.offset,geometry);
   });
   this.observer.observe(view);
  }
  this.scale=scale;
  view.style.setProperty('--camera-zoom',String(scale));
  view.style.setProperty('--camera-pan-x',`${this.offset.x}px`);
  view.style.setProperty('--camera-pan-y',`${this.offset.y}px`);
  view.setAttribute('data-camera-zoomed','');this.host.setAttribute('data-camera-zoom-active','');
 }

 private zoom(factor:number,point:Point,geometry:VideoGeometry):void{
  const scale=limit(this.scale*factor,1,6),ratio=scale/this.scale;
  this.paint(scale,{x:point.x+(this.offset.x-point.x)*ratio,y:point.y+(this.offset.y-point.y)*ratio},geometry);
 }

 private wheel=(event:WheelEvent):void=>{
  if(event.ctrlKey||isControl(event.target))return;
  const geometry=this.geometry();
  if(!geometry)return;
  event.preventDefault();
  const delta=event.deltaY*(event.deltaMode===1?16:event.deltaMode===2?geometry.height:1);
  if(delta)this.zoom(Math.exp(limit(-delta,-400,400)*.0025),this.point(event.clientX,event.clientY,geometry),geometry);
 };

 private pointerDown=(event:PointerEvent):void=>{
  if(directInput(event)||event.button!==0||!event.isPrimary||this.scale===1||isControl(event.target))return;
  const geometry=this.geometry();
  if(!geometry||this.scale===1)return;
  try{this.host.setPointerCapture(event.pointerId);}catch{return;}
  this.drag={id:event.pointerId,start:this.point(event.clientX,event.clientY,geometry),offset:this.offset};
  this.host.setAttribute('data-camera-zoom-drag','');
  event.preventDefault();event.stopPropagation();
 };

 private pointerMove=(event:PointerEvent):void=>{
  const geometry=this.drag?.id===event.pointerId?this.geometry():undefined;
  const drag=this.drag;
  if(!geometry||!drag)return;
  const point=this.point(event.clientX,event.clientY,geometry);
  this.paint(this.scale,{x:drag.offset.x+point.x-drag.start.x,y:drag.offset.y+point.y-drag.start.y},geometry);
 };

 private pointerEnd=(event:PointerEvent):void=>{if(this.drag?.id===event.pointerId)this.finishDrag();};
 private finishDrag():void{
  const drag=this.drag;
  if(!drag)return;
  this.drag=undefined;this.host.removeAttribute('data-camera-zoom-drag');
  if(this.host.hasPointerCapture(drag.id))this.host.releasePointerCapture(drag.id);
 }

 private key=(event:KeyboardEvent):void=>{
  if(event.altKey||event.ctrlKey||event.metaKey||isControl(event.target))return;
  if(!['+','=','-','0'].includes(event.key))return;
  const geometry=this.geometry();
  if(!geometry)return;
  event.preventDefault();event.stopPropagation();
  if(event.key==='0')this.reset();
  else this.zoom(event.key==='-'?1/1.25:1.25,{x:0,y:0},geometry);
 };
}
