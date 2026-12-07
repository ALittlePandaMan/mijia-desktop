import {button,element} from '../dom';
import type {Component} from '../component';

export interface TabState<T> {
  value:T;
  disabled:boolean;
  select:(value:T,focus:boolean)=>void;
}

export function segmentedTabs<T>(options:readonly (readonly [T,string])[],label:string,className:string,tabClass:string,state:TabState<T>):Component<TabState<T>> {
  const root=element('div',className);
  root.setAttribute('role','tablist');
  root.setAttribute('aria-label',label);
  const tabs=options.map(([value,caption],index)=>{
    const tab=button(caption,tabClass,()=>{
      if(!tab.disabled)state.select(value,document.activeElement===tab);
    });
    tab.setAttribute('role','tab');
    tab.addEventListener('keydown',event=>{
      if(tab.disabled)return;
      const last=options.length-1;
      const next=event.key==='Home'?0:event.key==='End'?last:event.key==='ArrowLeft'?index===0?last:index-1:
        event.key==='ArrowRight'?index===last?0:index+1:undefined;
      if(next===undefined)return;
      event.preventDefault();
      state.select(options[next][0],true);
    });
    return tab;
  });
  root.append(...tabs);
  const update=(next:TabState<T>)=>{
    state=next;
    for(const [index,tab] of tabs.entries()){
      const selected=next.value===options[index][0];
      tab.classList.toggle('selected',selected);
      tab.setAttribute('aria-selected',String(selected));
      tab.tabIndex=selected?0:-1;
      tab.disabled=next.disabled;
    }
  };
  update(state);
  return {root,update};
}
