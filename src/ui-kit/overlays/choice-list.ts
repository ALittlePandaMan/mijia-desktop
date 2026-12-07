import {button,element,type Child} from '../dom';
import type {Component} from '../component';

interface Choice<T> { value:T;label:string;graphic?:Child }
interface ChoiceState<T> { checked:(value:T)=>boolean;choose:(value:T)=>void }

export function choiceList<T>(label:string,className:string,itemClass:string,items:readonly Choice<T>[],
 state:ChoiceState<T>,multiple=false):Component<ChoiceState<T>> {
 const root=element('div',className);
 root.setAttribute('role',multiple?'group':'radiogroup');
 root.setAttribute('aria-label',label);
 const controls=items.map(item=>{
  const option=button(item.label,itemClass,()=>state.choose(item.value));
  option.setAttribute('role',multiple?'checkbox':'radio');
  if(item.graphic!==undefined&&item.graphic!==null&&item.graphic!==false)option.append(item.graphic);
  return option;
 });
 root.append(...controls);
 const update=(next:ChoiceState<T>)=>{
  state=next;
  for(const [index,option] of controls.entries()){
   const checked=next.checked(items[index].value);
   option.classList.toggle('selected',checked);
   option.setAttribute('aria-checked',String(checked));
  }
 };
 update(state);
 return {root,update};
}
