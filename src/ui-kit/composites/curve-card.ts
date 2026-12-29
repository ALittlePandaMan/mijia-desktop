import {element} from '../dom';
import {controlHeading} from '../controls/control-heading';
import {deferDuringGesture,type Component} from '../component';
import {missingReadingText} from '../layout/readings';

const selectedCurvePoints=new WeakMap<object,Map<string,number>>();

export interface CurveSpec {
 id:string;
 label:string;
 unit?:string;
 axis:{x:number[];xUnit?:string;y:{min:number;max:number;step:number};monotonic?:'increasing'|'decreasing'};
}

export interface CurveState {
 points:number[];
 blocked:boolean;
 commit:(points:number[])=>void;
 maximum?:number;
 ended?:()=>void;
}

export function curveCard(control:CurveSpec, state:CurveState,session?:object):Component<CurveState> {
 const {x,xUnit,y,monotonic}=control.axis;
 const heading=controlHeading(control.label,{tag:'h3'});
 const card=element('section','native-card plugin-composite',heading.root);
 let points=[...state.points];
 if(points.length!==x.length){
  heading.setValue(missingReadingText);
  return {root:card,update(){}};
 }
 const events=new AbortController();
 const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');
 svg.setAttribute('viewBox','0 0 100 100');
 svg.setAttribute('preserveAspectRatio','none');
 svg.setAttribute('aria-hidden','true');
 const area=document.createElementNS(svg.namespaceURI,'polygon');
 const line=document.createElementNS(svg.namespaceURI,'polyline');
 const guide=document.createElementNS(svg.namespaceURI,'line');
 svg.append(area,line,guide);
 const chart=element('div','plugin-curve',svg);
 const xPercent=(index:number)=>100*(x[index]-x[0])/(x.at(-1)!-x[0]);
 const yPercent=(point:number)=>100*(y.max-point)/(y.max-y.min);
 const format=(point:number)=>point.toLocaleString('zh-CN')+(control.unit?' '+control.unit:'');
 const clamp=(index:number,requested:number)=>{
  const previous=points[index-1],next=points[index+1];
  const neighborMin=monotonic==='increasing'?previous:monotonic==='decreasing'?next:undefined;
  const neighborMax=monotonic==='increasing'?next:monotonic==='decreasing'?previous:undefined;
  const lower=Math.max(y.min,neighborMin??y.min);
  const upper=Math.min(y.max,neighborMax??y.max,y.min+Math.floor(((state.maximum??y.max)-y.min)/y.step)*y.step);
  if(lower>upper)return points[index];
  return Math.min(upper,Math.max(lower,y.min+Math.round((requested-y.min)/y.step)*y.step));
 };
 let dots:HTMLButtonElement[]=[];
 let selection=session&&selectedCurvePoints.get(session);
 if(session&&!selection){selection=new Map();selectedCurvePoints.set(session,selection);}
 let active=Math.min(selection?.get(control.id)??Math.floor((x.length-1)/2),x.length-1);
 const draw=(index=active)=>{
  active=index; selection?.set(control.id,index);
  const coordinates=points.map((v,i)=>xPercent(i)+','+yPercent(v)).join(' ');
  line.setAttribute('points',coordinates);
  area.setAttribute('points','0,100 '+coordinates+' 100,100');
  for(const attr of ['x1','x2'])guide.setAttribute(attr,String(xPercent(active)));
  guide.setAttribute('y1',String(yPercent(points[active])));
  guide.setAttribute('y2','100');
  dots.forEach((dot,i)=>{
   dot.classList.toggle('selected',i===active);
   ticks.children[i]?.classList.toggle('selected',i===active);
   dot.style.left=xPercent(i)+'%';dot.style.top=yPercent(points[i])+'%';
   dot.setAttribute('aria-valuenow',String(points[i]));
   dot.setAttribute('aria-valuetext',format(points[i]));
  });
  heading.setValue(x[active]+(xUnit?' '+xUnit:'')+' · '+format(points[active]));
 };
 let cancelDrag:(()=>void)|undefined;
 dots=x.map((coordinate,index)=>{
  const dot=element('button','plugin-curve-point');
  dot.type='button';
  dot.disabled=state.blocked;
  dot.dataset.focusKey='plugin-curve-'+control.id+'-'+index;
  dot.setAttribute('role','slider');
  dot.setAttribute('aria-label',control.label+' '+coordinate+(xUnit?' '+xUnit:''));
  dot.setAttribute('aria-valuemin',String(y.min));dot.setAttribute('aria-valuemax',String(y.max));
  dot.setAttribute('aria-orientation','vertical');
  let pointer:number|undefined, original:number;
  const finish=(accept:boolean)=>{
   if(pointer===undefined)return;
   const id=pointer;pointer=undefined;delete card.dataset.interacting;
   window.removeEventListener('blur',cancelDrag!);cancelDrag=undefined;
   if(dot.hasPointerCapture(id))dot.releasePointerCapture(id);
   if(accept&&original!==points[index])state.commit([...points]);
   else {points[index]=original;draw(index);}
   updates.end();
   if(state.ended)requestAnimationFrame(state.ended);
  };
  dot.addEventListener('focus',()=>draw(index),{signal:events.signal});
  dot.addEventListener('pointerenter',()=>{if(!card.dataset.interacting)draw(index);},{signal:events.signal});
  dot.addEventListener('blur',()=>{finish(false);draw();},{signal:events.signal});
  dot.addEventListener('pointerdown',event=>{
   if(card.dataset.interacting||event.button!==0||dot.disabled||
     (event.pointerType==='touch'||event.pointerType==='pen')&&!event.isPrimary)return;
   original=points[index];pointer=event.pointerId;
   try{dot.setPointerCapture(pointer);}catch{/* A detached pointer cannot be captured. */}
   cancelDrag=()=>finish(false);
   window.addEventListener('blur',cancelDrag,{signal:events.signal});
   card.dataset.interacting='true';updates.begin();
  },{signal:events.signal});
  dot.addEventListener('pointermove',event=>{
   if(pointer!==event.pointerId)return;
   const bounds=chart.getBoundingClientRect();
   points[index]=clamp(index,y.max-(event.clientY-bounds.top)*(y.max-y.min)/bounds.height);
   draw(index);
  },{signal:events.signal});
  dot.addEventListener('pointerup',event=>{if(event.pointerId===pointer)finish(true);},{signal:events.signal});
  dot.addEventListener('lostpointercapture',e=>{if(e.pointerId===pointer)finish(false);},{signal:events.signal});
  dot.addEventListener('pointercancel',e=>{if(e.pointerId===pointer)finish(false);},{signal:events.signal});
  dot.addEventListener('keydown',event=>{
   const current=points[index];
   const requested=event.key==='Home'?y.min:event.key==='End'?y.max:
    ['ArrowUp','ArrowRight'].includes(event.key)?current+y.step:
    ['ArrowDown','ArrowLeft'].includes(event.key)?current-y.step:undefined;
   if(requested===undefined){
    if(event.key==='Escape'&&pointer!==undefined){event.stopPropagation();finish(false);}
    return;
   }
   if(pointer!==undefined)return;
   event.preventDefault();
   points[index]=clamp(index,requested);
   draw(index);
   if(points[index]!==current)state.commit([...points]);
  },{signal:events.signal});
  return dot;
 });
 chart.append(...dots);
 chart.addEventListener('pointermove',event=>{
  if(!state.blocked||card.dataset.interacting||x.length===0)return;
  const bounds=chart.getBoundingClientRect();
  if(bounds.width<=0)return;
  const ratio=Math.max(0,Math.min(1,(event.clientX-bounds.left)/bounds.width));
  const targetX=x[0]+ratio*(x.at(-1)!-x[0]);
  let nearest=0,best=Infinity;
  for(let i=0;i<x.length;i++){
   const dist=Math.abs(x[i]-targetX);
   if(dist<best){best=dist;nearest=i;}
  }
  if(nearest!==active)draw(nearest);
 },{signal:events.signal});
 const ticks=element('div','plugin-curve-axis',...x.map((coordinate,index)=>{
  const tick=element('span','',coordinate+(xUnit?' '+xUnit:''));
  tick.style.left=xPercent(index)+'%';
  return tick;
 }));
 const interval=10**Math.floor(Math.log10(y.max-y.min));
 const levels=[y.min];
 for(let mark=(Math.floor(y.min/interval)+1)*interval;mark<y.max;mark+=interval)levels.push(mark);
 levels.push(y.max);
 for(const level of levels){
  const grid=element('span','plugin-curve-grid',element('span','',level.toLocaleString('zh-CN')));
  grid.setAttribute('aria-hidden','true');grid.style.top=yPercent(level)+'%';chart.prepend(grid);
 }
 const updates=deferDuringGesture((next:CurveState)=>{
  state=next;
  points=[...next.points];
  for(const dot of dots)dot.disabled=next.blocked;
  draw();
 });
 card.append(chart,ticks);draw();
 return {root:card,update(next){
  if(next.blocked)cancelDrag?.();
  updates.update(next);
 },destroy(){cancelDrag?.();events.abort();}};
}
