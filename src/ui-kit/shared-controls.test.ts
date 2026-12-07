import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {inlineSwitch} from './controls/inline-switch';
import {segmentedTabs} from './controls/segmented-tabs';
import {dropdownSelect,hasOpenDropdown} from './controls/dropdown';
import {bindDialogFocus} from './overlays/dialog-focus';

class FixtureNode extends EventTarget {
 readonly attributes=new Map<string,string>();
 readonly dataset:Record<string,string>={};
 readonly children:FixtureNode[]=[];
 readonly classList={toggle:vi.fn()};
 className='';
 textContent='';
 tabIndex=0;
 disabled=false;
 isConnected=true;
 ownerDocument=fixtureDoc;
 append(...items:FixtureNode[]){this.children.push(...items);}
 setAttribute(name:string,value:string){this.attributes.set(name,value);}
 getAttribute(name:string){return this.attributes.get(name);}
 focus(){fixtureDoc.activeElement=this;}
 querySelectorAll(){return this.children;}
 matches(selector:string){return selector===':disabled'&&this.disabled;}
 closest(){return null;}
 getClientRects(){return [1];}
}
const fixtureDoc={
 activeElement:null as FixtureNode|null,
 body:null as FixtureNode|null,
 createElement:()=>new FixtureNode(),
};
class FixtureInput extends FixtureNode {}
class FixtureDialog extends FixtureNode {}
function key(node:FixtureNode,value:string,shiftKey=false){
 const event=Object.assign(new Event('keydown',{cancelable:true}),{key:value,shiftKey});
 node.dispatchEvent(event);
 return event;
}

beforeEach(()=>{
 fixtureDoc.activeElement=null;
 vi.stubGlobal('document',fixtureDoc);
 vi.stubGlobal('HTMLElement',FixtureNode);
 vi.stubGlobal('HTMLInputElement',FixtureInput);
 vi.stubGlobal('HTMLDialogElement',FixtureDialog);
});
afterEach(()=>vi.unstubAllGlobals());

describe('shared control contracts',()=>{
 it('uses the latest switch state and one row control',()=>{
  const before=vi.fn(),after=vi.fn();
  const mounted=inlineSwitch({label:'自动保温',checked:false,change:before},{content:'自动保温'});
  const root=mounted.root as unknown as FixtureNode;
  expect(root.children).toHaveLength(2);
  expect(root.children[1].getAttribute('aria-hidden')).toBe('true');
  mounted.update({label:'自动保温',checked:true,focusKey:'warm',change:after});
  root.dispatchEvent(new Event('click'));
  expect(before).not.toHaveBeenCalled();
  expect(after).toHaveBeenCalledWith(false);
  expect(root.dataset.focusKey).toBe('warm');
  mounted.update({label:'自动保温',checked:undefined,change:after});
  root.dispatchEvent(new Event('click'));
  expect(after).toHaveBeenCalledTimes(1);
 });
 it('traps Tab in either direction and dismisses with Escape',async()=>{
  const dialog=new FixtureNode(),first=new FixtureNode(),last=new FixtureNode(),skipped=new FixtureNode(),dismiss=vi.fn();
  skipped.disabled=true;
  dialog.append(first,skipped,last);
  bindDialogFocus(dialog as unknown as HTMLElement,dismiss);
  await Promise.resolve();
  expect(fixtureDoc.activeElement).toBe(dialog);
  expect(key(dialog,'Tab',true).defaultPrevented).toBe(true);
  expect(fixtureDoc.activeElement).toBe(last);
  key(dialog,'Tab');
  expect(fixtureDoc.activeElement).toBe(first);
  expect(key(dialog,'Escape').defaultPrevented).toBe(true);
  expect(dismiss).toHaveBeenCalledTimes(1);
 });
 it('moves keyboard focus after in-place tab selection without moving unrelated focus',()=>{
  const select=vi.fn();
  const mounted=segmentedTabs([[0,'第一项'],[1,'第二项']],'选项','group','tab',{value:0,disabled:false,select});
  const root=mounted.root as unknown as FixtureNode;
  const [first,last]=root.children;
  first.focus();
  key(first,'ArrowLeft');
  expect(select).toHaveBeenCalledWith(1,true);
  mounted.update({value:1,disabled:false,select});
  expect(root.children.map(tab=>tab.tabIndex)).toEqual([-1,0]);
  expect(last.getAttribute('aria-selected')).toBe('true');
  expect(fixtureDoc.activeElement).toBe(last);

  key(last,'Home');
  expect(select).toHaveBeenLastCalledWith(0,true);
  const outside=new FixtureNode();
  outside.focus();
  mounted.update({value:0,disabled:false,select});
  expect(fixtureDoc.activeElement).toBe(outside);

  first.focus();
  key(first,'End');
  expect(select).toHaveBeenLastCalledWith(1,true);
  mounted.update({value:1,disabled:true,select});
  expect(fixtureDoc.activeElement).toBe(first);
 });
 it('keeps the dropdown value contract and bubbles Escape when closed',()=>{
  const trigger=dropdownSelect({label:'房间',options:[{value:'one',label:'书房'}],value:'one'},new FixtureNode() as unknown as Node);
  expect(trigger.value).toBe('one');
  trigger.value='missing';
  expect(trigger.value).toBe('');
  expect(hasOpenDropdown()).toBe(false);
  expect(key(trigger as unknown as FixtureNode,'Escape').defaultPrevented).toBe(false);
 });
});
