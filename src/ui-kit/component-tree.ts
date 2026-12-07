import type {Component} from './component';

interface Registration {
  key:string;
  accept:(next:Registration)=>void;
  state:unknown;
  destroy?:()=>void;
}

const mounted=new WeakMap<HTMLElement,Registration>();

export function registerComponent<S>(component:Component<S>,key:string,state:S):HTMLElement {
  component.root.dataset.uiComponent='';
  mounted.set(component.root,{
    key,state,destroy:component.destroy,
    accept(next){component.update(next.state as S);},
  });
  return component.root;
}

/** Match controls inside one detail view. The host decides the scope and owns the rest of the page. */
export function retainComponents(previous:HTMLElement,next:HTMLElement):void {
  if(previous===next)return;
  const candidates=new Map<string,HTMLElement[]>();
  for(const node of previous.querySelectorAll<HTMLElement>('[data-ui-component]')){
    const entry=mounted.get(node);
    if(!entry)continue;
    const list=candidates.get(entry.key)??[];
    list.push(node);
    candidates.set(entry.key,list);
  }
  for(const replacement of next.querySelectorAll<HTMLElement>('[data-ui-component]')){
    if(!next.contains(replacement)||replacement.hasAttribute('data-ui-rebuild'))continue;
    const entry=mounted.get(replacement);
    if(!entry)continue;
    const current=candidates.get(entry.key)?.shift();
    const existing=current&&mounted.get(current);
    if(!existing||!current)continue;
    existing.accept(entry);
    existing.state=entry.state;
    entry.destroy?.();
    replacement.replaceWith(current);
  }
  for(const remaining of candidates.values())for(const node of remaining)mounted.get(node)?.destroy?.();
}

export function destroyComponents(root:HTMLElement):void {
  for(const node of root.querySelectorAll<HTMLElement>('[data-ui-component]'))mounted.get(node)?.destroy?.();
}
