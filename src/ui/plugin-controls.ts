import './plugin-controls.css';
import type {Json} from '../types';
import {missingReadingText} from '../logic';
import {button,element} from './dom';
import {controlHeading} from './control-heading';
import {deviceInlineSwitch} from './device-surfaces';

export interface CompositeControl {
 id:string;
 label:string;
 kind:string;
 unit?:string;
 curve?:{x:number[];xUnit?:string;y:{min:number;max:number;step:number};monotonic?:'increasing'|'decreasing';maximumControl?:string};
 palette?:{minColors:number;maxColors:number};
}

const selectedCurvePoints=new WeakMap<object,Map<string,number>>();

export function curveControl(control:CompositeControl,value:Json|undefined,blocked:boolean,
 commit:(value:number[])=>void, maximum?:number, ended?:()=>void, session?:object):HTMLElement {
 const {x,xUnit,y,monotonic}=control.curve!;
 const heading=controlHeading(control.label,{tag:'h3'});
 const card=element('section','native-card plugin-composite',heading.root);
 const points=Array.isArray(value)?value.filter((point):point is number=>typeof point==='number'):[];
 if(points.length!==x.length){heading.setValue(missingReadingText);return card;}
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
 const max=maximum??y.max;
 const clamp=(index:number,requested:number)=>{
  const previous=points[index-1],next=points[index+1];
  const neighborMin=monotonic==='increasing'?previous:monotonic==='decreasing'?next:undefined;
  const neighborMax=monotonic==='increasing'?next:monotonic==='decreasing'?previous:undefined;
  const lower=Math.max(y.min,neighborMin??y.min);
  const upper=Math.min(y.max,neighborMax??y.max,y.min+Math.floor((max-y.min)/y.step)*y.step);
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
 dots=x.map((coordinate,index)=>{
  const dot=element('button','plugin-curve-point');
  dot.type='button';
  dot.disabled=blocked;
  dot.dataset.focusKey='plugin-curve-'+control.id+'-'+index;
  dot.setAttribute('role','slider');
  dot.setAttribute('aria-label',control.label+' '+coordinate+(xUnit?' '+xUnit:''));
  dot.setAttribute('aria-valuemin',String(y.min));dot.setAttribute('aria-valuemax',String(y.max));
  dot.setAttribute('aria-orientation','vertical');
  let pointer:number|undefined, original:number;
  const finish=(accept:boolean)=>{
   if(pointer===undefined)return;
   pointer=undefined;delete card.dataset.interacting;
   if(accept&&original!==points[index])commit([...points]);
   else {points[index]=original;draw(index);}
   if(ended)requestAnimationFrame(ended);
  };
  dot.addEventListener('focus',()=>draw(index));
  dot.addEventListener('pointerenter',()=>{if(!card.dataset.interacting)draw(index);});
  dot.addEventListener('blur',()=>{finish(false);draw();});
  dot.addEventListener('pointerdown',event=>{
   if(pointer!==undefined||event.button!==0||dot.disabled)return;
   original=points[index];pointer=event.pointerId;
   dot.setPointerCapture(pointer);card.dataset.interacting='true';
  });
  dot.addEventListener('pointermove',event=>{
   if(pointer!==event.pointerId)return;
   const bounds=chart.getBoundingClientRect();
   points[index]=clamp(index,y.max-(event.clientY-bounds.top)*(y.max-y.min)/bounds.height);
   draw(index);
  });
  dot.addEventListener('pointerup',event=>{if(event.pointerId===pointer)finish(true);});
  dot.addEventListener('lostpointercapture',()=>finish(false));
  dot.addEventListener('pointercancel',()=>finish(false));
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
   if(points[index]!==current)commit([...points]);
  });
  return dot;
 });
 chart.append(...dots);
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
 card.append(chart,ticks);draw();
 return card;
}

export function colorControl(control:CompositeControl,value:Json|undefined,blocked:boolean,
 commit:(value:Json)=>void,product=false):HTMLElement {
 const heading=controlHeading(control.label,{tag:'h3'});
 const card=element('section','native-card plugin-composite',heading.root);
 const colors=(Array.isArray(value)?value:[value]).filter((color):color is string=>typeof color==='string');
 if(colors.length===0){heading.setValue(missingReadingText);return card;}
 const single=control.kind==='color', palette=control.palette;
 const output=()=>commit(single?colors[0]:[...colors]);
 const row=element('div','plugin-colors');
 if(product)card.classList.add('plugin-palette-card');
 if(product && palette && palette.minColors<palette.maxColors){
  const select=element('select','plugin-color-count');
  select.setAttribute('aria-label','颜色数量');select.disabled=blocked;
  for(let count=palette.minColors;count<=palette.maxColors;count++){
   const option=element('option','',count+' 色');option.value=String(count);select.append(option);
  }
  select.value=String(colors.length);
  select.addEventListener('change',()=>{
   const count=Number(select.value);
   while(colors.length<count)colors.push(colors.at(-1)!);
   colors.length=count;output();
  });
  heading.root.append(select);
 }
 colors.forEach((color,index)=>{
  const label='颜色 '+(index+1);
  const swatch=element('span','plugin-color-swatch');
  swatch.style.backgroundColor=color;
  const picker=element('input','');
  picker.type='color';picker.value=color;picker.disabled=blocked;
  picker.setAttribute('aria-label',label);
  picker.dataset.focusKey='plugin-color-'+control.id+'-'+index;
  picker.addEventListener('click',()=>{card.dataset.interacting='true';});
  const finish=()=>{delete card.dataset.interacting;swatch.style.backgroundColor=colors[index];};
  picker.addEventListener('blur',finish);picker.addEventListener('cancel',finish);
  picker.addEventListener('input',()=>{swatch.style.backgroundColor=picker.value;});
  picker.addEventListener('change',()=>{colors[index]=picker.value;finish();output();});
  row.append(product?element('label','plugin-color-option',swatch,element('span','',label),picker):picker);
 });
 if(!product&&palette&&palette.minColors<palette.maxColors){
  const step=(label:string,glyph:'plus'|'minus',enabled:boolean,change:()=>void)=>{
   const control=button('','plugin-palette-step',()=>{change();output();},glyph);
   control.setAttribute('aria-label',label);
   control.disabled=blocked||!enabled;
   return control;
  };
  row.append(
   step('减少颜色','minus',colors.length>palette.minColors,()=>{colors.pop();}),
   step('添加颜色','plus',colors.length<palette.maxColors,()=>{colors.push(colors.at(-1)!);}),
  );
 }
 card.append(row);return card;
}

export function automationControl(label:string,active:boolean,blocked:boolean,change:(value:boolean)=>void):HTMLElement {
 const toggle=deviceInlineSwitch(label,active,change,blocked);
 toggle.dataset.focusKey='peripheral-control-automation';
 const row=element('div','device-setting-row peripheral-setting-row',element('span','',label),toggle);
 return element('section','native-card peripheral-switch-card',row);
}
