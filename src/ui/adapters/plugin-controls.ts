import '../plugin-controls.css';
import type {Json} from '../../types';
import {icon} from '../../icons';
import {element} from '../dom';
import {registerComponent} from '../../ui-kit/component-tree';
import {curveCard} from '../../ui-kit/composites/curve-card';
import {colorSwatchCard} from '../../ui-kit/composites/color-swatch-card';
import {inlineSwitch} from '../../ui-kit/controls/inline-switch';
import {settingRow} from '../../ui-kit/layout/detail';

export interface CompositeControl {
 id:string;
 label:string;
 kind:string;
 unit?:string;
 curve?:{x:number[];xUnit?:string;y:{min:number;max:number;step:number};monotonic?:'increasing'|'decreasing';maximumControl?:string};
 palette?:{minColors:number;maxColors:number};
}

export function curveControl(control:CompositeControl,value:Json|undefined,blocked:boolean,
 commit:(value:number[])=>void, maximum?:number, ended?:()=>void, session?:object):HTMLElement {
 const axis=control.curve!;
 const points=Array.isArray(value)?value.filter((point):point is number=>typeof point==='number'):[];
 const state={points,blocked,commit,maximum,ended};
 const component=curveCard({id:control.id,label:control.label,unit:control.unit,axis},state,session);
 return registerComponent(component,JSON.stringify(['curve',control.id,control.label,control.unit,axis,points.length]),state);
}

export function colorControl(control:CompositeControl,value:Json|undefined,blocked:boolean,
 commit:(value:Json)=>void,product=false):HTMLElement {
 const colors=(Array.isArray(value)?value:[value]).filter((color):color is string=>typeof color==='string');
 const state={colors,blocked,commit:(next:string[])=>commit(control.kind==='color'?next[0]:next)};
 const component=colorSwatchCard({id:control.id,label:control.label,palette:control.palette,product,icon},state);
 return registerComponent(component,JSON.stringify(['swatch',control.id,control.kind,control.label,control.palette,product,colors.length]),state);
}

export function automationControl(label:string,active:boolean,blocked:boolean,change:(value:boolean)=>void):HTMLElement {
 const state={label,checked:active,blocked,change};
 const toggle=inlineSwitch(state);
 toggle.root.dataset.focusKey='peripheral-control-automation';
 const control=registerComponent(toggle,JSON.stringify(['automation',label]),state);
 return element('section','native-card peripheral-switch-card',settingRow(label,control,'peripheral-setting-row'));
}
