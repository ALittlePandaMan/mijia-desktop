import type {PluginControl,PluginModel,PluginTick} from './plugins';
import type {Json} from './types';

export function boundControlIds(control:PluginControl):string[]{
 return [...new Set([control.minimumControl,control.maximumControl??control.curve?.maximumControl]
  .filter((id):id is string=>id!==undefined))];
}

export function declaredRanges(control:PluginControl, display:(id:string)=>Json|undefined, minimum=-Infinity){
 const lower=control.minimumControl?display(control.minimumControl):-Infinity;
 const upper=control.maximumControl?display(control.maximumControl):Infinity;
 if(typeof lower!=='number'||typeof upper!=='number'||lower>upper)return [];
 return (control.ranges??[]).flatMap(range=>{
  const min=range.min+Math.ceil((Math.max(range.min,minimum,lower)-range.min)/range.step)*range.step;
  const max=range.min+Math.floor((Math.min(range.max,upper)-range.min)/range.step)*range.step;
  return min<=max?[{...range,min,max}]:[];
 });
}

export function pluginTasks(model:PluginModel):[string,PluginTick][] {
 return [...(model.tick?[['default',model.tick] as [string,PluginTick]]:[]),...Object.entries(model.ticks??{})];
}
export function internalAutomationControl(model:PluginModel,id:string):boolean {
 return pluginTasks(model).some(([,tick])=>tick.replyOnly&&tick.writes.includes(id));
}
