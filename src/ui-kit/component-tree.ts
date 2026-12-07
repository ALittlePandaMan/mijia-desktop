import type {Component} from './component';

interface Registration {
  key:string;
  accept:(next:Registration)=>void;
  state:unknown;
  destroy?:()=>void;
}

const mounted=new WeakMap<HTMLElement,Registration>();
const componentSelector='[data-ui-component]';

// A composed card can contain a separately mounted control. Keep the inner
// handle and let the adapter rebuild the container so both bindings stay current.
function reusable(node:HTMLElement):boolean {
  return !node.hasAttribute('data-ui-rebuild')&&!node.querySelector(componentSelector);
}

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
  for(const node of previous.querySelectorAll<HTMLElement>(componentSelector)){
    const entry=mounted.get(node);
    if(!entry||!reusable(node))continue;
    const list=candidates.get(entry.key)??[];
    list.push(node);
    candidates.set(entry.key,list);
  }
  for(const replacement of next.querySelectorAll<HTMLElement>(componentSelector)){
    if(!reusable(replacement))continue;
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
  destroyComponents(previous);
}

export function destroyComponents(root:HTMLElement):void {
  for(const node of root.querySelectorAll<HTMLElement>(componentSelector))mounted.get(node)?.destroy?.();
}
