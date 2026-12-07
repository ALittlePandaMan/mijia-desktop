import {button,element} from '../dom';
import {controlHeading} from '../controls/control-heading';
import {deferDuringGesture,type Component} from '../component';
import {missingReadingText} from '../layout/readings';

export interface SwatchSpec {
 id:string;
 label:string;
 palette?:{minColors:number;maxColors:number};
 product:boolean;
 icon:(glyph:'plus'|'minus')=>Node;
}

export interface SwatchState {
 colors:string[];
 blocked:boolean;
 commit:(colors:string[])=>void;
}

export function colorSwatchCard(control:SwatchSpec,state:SwatchState):Component<SwatchState> {
 const heading=controlHeading(control.label,{tag:'h3'});
 const card=element('section','native-card plugin-composite',heading.root);
 let colors=[...state.colors];
 if(colors.length===0){
  heading.setValue(missingReadingText);
  return {root:card,update(){}};
 }
 const events=new AbortController();
 const listeners={signal:events.signal};
 const {palette,product}=control;
 const output=()=>state.commit([...colors]);
 const pickers:HTMLInputElement[]=[];
 const swatches:HTMLElement[]=[];
 const steppers:{button:HTMLButtonElement;enabled:()=>boolean}[]=[];
 let select:HTMLSelectElement|undefined;
 const row=element('div','plugin-colors');
 if(product)card.classList.add('plugin-palette-card');
 if(product && palette && palette.minColors<palette.maxColors){
  const countSelect=element('select','plugin-color-count');
  select=countSelect;
  countSelect.setAttribute('aria-label','颜色数量');countSelect.disabled=state.blocked;
  for(let count=palette.minColors;count<=palette.maxColors;count++){
   const option=element('option','',count+' 色');option.value=String(count);countSelect.append(option);
  }
  countSelect.value=String(colors.length);
  countSelect.addEventListener('change',()=>{
   const count=Number(countSelect.value);
   while(colors.length<count)colors.push(colors.at(-1)!);
   colors.length=count;output();
  },listeners);
  heading.root.append(select);
 }
 colors.forEach((color,index)=>{
  const label='颜色 '+(index+1);
  const swatch=element('span','plugin-color-swatch');
  swatch.style.backgroundColor=color;
  const picker=element('input','');
  picker.type='color';picker.value=color;picker.disabled=state.blocked;
  pickers.push(picker);swatches.push(swatch);
  picker.setAttribute('aria-label',label);
  picker.dataset.focusKey='plugin-color-'+control.id+'-'+index;
  picker.addEventListener('click',()=>{card.dataset.interacting='true';updates.begin();},listeners);
  const finish=()=>{delete card.dataset.interacting;swatch.style.backgroundColor=colors[index];updates.end();};
  picker.addEventListener('blur',finish,listeners);picker.addEventListener('cancel',finish,listeners);
  picker.addEventListener('input',()=>{swatch.style.backgroundColor=picker.value;},listeners);
  picker.addEventListener('change',()=>{colors[index]=picker.value;const edited=[...colors];finish();state.commit(edited);},listeners);
  row.append(product?element('label','plugin-color-option',swatch,element('span','',label),picker):picker);
 });
 if(!product&&palette&&palette.minColors<palette.maxColors){
  const step=(label:string,glyph:'plus'|'minus',enabled:()=>boolean,change:()=>void)=>{
   const stepper=button('','plugin-palette-step',()=>{change();output();},control.icon(glyph));
   stepper.setAttribute('aria-label',label);
   stepper.disabled=state.blocked||!enabled();
   steppers.push({button:stepper,enabled});
   return stepper;
  };
  row.append(
   step('减少颜色','minus',()=>colors.length>palette.minColors,()=>{colors.pop();}),
   step('添加颜色','plus',()=>colors.length<palette.maxColors,()=>{colors.push(colors.at(-1)!);}),
  );
 }
 const updates=deferDuringGesture((next:SwatchState)=>{
  state=next;
  colors=[...next.colors];
  if(select){select.disabled=next.blocked;select.value=String(colors.length);}
  for(const [index,picker] of pickers.entries()){
   picker.disabled=next.blocked;
   picker.value=colors[index];
   swatches[index].style.backgroundColor=colors[index];
  }
  for(const step of steppers)step.button.disabled=next.blocked||!step.enabled();
 });
 card.append(row);
 return {root:card,update:updates.update,destroy:()=>events.abort()};
}
