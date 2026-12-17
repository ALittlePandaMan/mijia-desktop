import {captureContact,ContactPress,directInput,guardContact,releaseContact,TapPair,type Contact} from './touch-input';

export type Point={x:number;y:number};
export interface Motion {from:Point;to:Point;factor:number}
const midpoint=(a:Point,b:Point)=>({x:(a.x+b.x)/2,y:(a.y+b.y)/2});
const length=(a:Point,b:Point)=>Math.hypot(a.x-b.x,a.y-b.y);

/** Keep the image point under the previous midpoint at the new midpoint. */
export function anchored(offset:Point,ratio:number,{from,to}:Motion):Point{
  return {x:to.x+(offset.x-from.x)*ratio,y:to.y+(offset.y-from.y)*ratio};
}

export class TransformContacts {
  private points=new Map<number,Point>();
  get size(){return this.points.size;}
  ids(){return [...this.points.keys()];}
  add(id:number,p:Point){
    if(this.size>=2||this.points.has(id))return false;
    this.points.set(id,p);
    return true;
  }
  remove(id:number){return this.points.delete(id);}
  move(id:number,to:Point):Motion|undefined{
    const from=this.points.get(id);
    if(!from)return;
    this.points.set(id,to);
    const other=[...this.points].find(([key])=>key!==id)?.[1];
    if(!other)return {from,to,factor:1};
    const before=length(from,other),after=length(to,other);
    return {from:midpoint(from,other),to:midpoint(to,other),
      factor:before<1||after<1?1:after/before};
  }
}

type TransformOptions={
  ignore:(target:EventTarget|null)=>boolean;
  transform:(motion:Motion)=>void;
  single?:()=>void;
  double:(point:Contact)=>void;
  active?:(value:boolean)=>void;
};

export function touchTransform(node:HTMLElement,options:TransformOptions){
  const events=new AbortController(),{signal}=events;
  const contacts=new TransformContacts();
  const pair=new TapPair(()=>{if(node.isConnected)options.single?.();},options.double);
  let press:ContactPress|undefined,firstType='',suppress:((used:boolean)=>void)|undefined;
  let tracking:AbortController|undefined;
  const stop=()=>{
    tracking?.abort();tracking=undefined;
    suppress?.(true);suppress=undefined;press=undefined;
    options.active?.(false);
  };
  const cancel=()=>{
    pair.clear();
    if(!contacts.size)return;
    for(const id of contacts.ids()){contacts.remove(id);releaseContact(node,id);}
    stop();
  };
  node.addEventListener('pointerdown',e=>{
    if(!directInput(e)||e.button!==0||options.ignore(e.target)){pair.clear();return;}
    if(contacts.size&&(firstType!=='touch'||e.pointerType!=='touch'))return;
    if(!contacts.size&&!e.isPrimary)return;
    if(!contacts.add(e.pointerId,{x:e.clientX,y:e.clientY}))return;
    e.preventDefault();
    if(contacts.size===1){
      firstType=e.pointerType;
      press=new ContactPress(e);
      pair.down(e);
      tracking=new AbortController();
      window.addEventListener('blur',cancel,{signal:tracking.signal});
      window.addEventListener('pagehide',cancel,{signal:tracking.signal});
      const observer=new MutationObserver(()=>{if(!node.isConnected)cancel();});
      observer.observe(document.documentElement,{childList:true,subtree:true});
      tracking.signal.addEventListener('abort',()=>observer.disconnect(),{once:true});
      options.active?.(true);
    }else{press=undefined;pair.clear();}
    suppress=guardContact(node,e);
    captureContact(node,e.pointerId);
  },{signal});
  node.addEventListener('pointermove',e=>{
    const motion=contacts.move(e.pointerId,{x:e.clientX,y:e.clientY});
    if(!motion)return;
    if(press&&press.move(e)!=='pending'){press=undefined;pair.clear();}
    options.transform(motion);
  },{signal});
  node.addEventListener('pointerup',e=>{
    if(!contacts.remove(e.pointerId))return;
    releaseContact(node,e.pointerId);
    if(contacts.size)return;
    if(press?.release(e)==='tap')pair.up(e);
    else pair.clear();
    stop();
  },{signal});
  for(const name of ['pointercancel','lostpointercapture'] as const){
    node.addEventListener(name,e=>{
      if((name!=='lostpointercapture'||e.target===node)&&contacts.ids().includes(e.pointerId))cancel();
    },{signal});
  }
  return ()=>{events.abort();cancel();};
}
