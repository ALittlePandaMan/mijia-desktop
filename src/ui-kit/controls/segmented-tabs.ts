import {button,element,type Child} from '../dom';
import type {Component} from '../component';
import './segmented-tabs.css';

export interface TabState<T> {
 value:T;
 disabled:boolean;
 select:(value:T,focus:boolean)=>void;
}

interface Segment<T> {
 value:T;
 label:string;
 focusKey?:string;
 description?:string;
 suffix?:Child;
 data?:Readonly<Record<string,string>>;
}

interface Segments {
 label:string;
 className:string;
 buttonClass:string;
 role?:'tabs'|'group';
}

export function segmentedButtons<T>(options:readonly Segment<T>[],presentation:Segments,state:TabState<T>):Component<TabState<T>> {
 const {label,className,buttonClass}=presentation;
 const tabs=presentation.role!=='group';
 const root=element('div',className);
 root.setAttribute('role',tabs?'tablist':'group');
 root.setAttribute('aria-label',label);
 const buttons=options.map((option,index)=>{
  const tab=button(option.label,buttonClass,()=>{
   if(!tab.disabled)state.select(option.value,document.activeElement===tab);
  });
  if(option.suffix!==undefined&&option.suffix!==null&&option.suffix!==false)tab.append(option.suffix);
  if(option.focusKey)tab.dataset.focusKey=option.focusKey;
  if(option.description)tab.setAttribute('aria-description',option.description);
  Object.assign(tab.dataset,option.data);
  if(tabs){
   tab.setAttribute('role','tab');
   tab.addEventListener('keydown',event=>{
    if(tab.disabled)return;
    const last=options.length-1;
    const next=event.key==='Home'?0:event.key==='End'?last:event.key==='ArrowLeft'?(index+last)%options.length:
     event.key==='ArrowRight'?(index+1)%options.length:undefined;
    if(next===undefined)return;
    event.preventDefault();
    state.select(options[next].value,true);
   });
  }
  return tab;
 });
 root.append(...buttons);
 const update=(next:TabState<T>)=>{
  state=next;
  for(const [index,tab] of buttons.entries()){
   const selected=next.value===options[index].value;
   if(tabs){tab.classList.toggle('selected',selected);tab.tabIndex=selected?0:-1;}
   tab.setAttribute(tabs?'aria-selected':'aria-pressed',String(selected));
   tab.disabled=next.disabled;
  }
 };
 update(state);
 return {root,update};
}

export function segmentedTabs<T>(options:readonly (readonly [T,string])[],label:string,className:string,tabClass:string,state:TabState<T>):Component<TabState<T>> {
 return segmentedButtons(options.map(([value,caption])=>({value,label:caption})),{label,className,buttonClass:tabClass},state);
}
