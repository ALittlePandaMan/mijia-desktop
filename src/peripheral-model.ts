import type {PluginEndpoint,PluginModel} from './plugins';

export function pluginEndpointModel(models:readonly PluginModel[]|undefined,endpoint:PluginEndpoint):PluginModel|undefined{
 const model=models?.find(item=>item.id===endpoint.modelId);
 return model&&endpoint.bluetooth?{...model,controls:[
  {id:'connection',label:'连接状态',kind:'reading'},
  {id:'battery',label:'电量',kind:'reading',unit:'%'},
 ]}:model;
}

export const usesModernLighting=(model:PluginModel)=>model.controls.find(control=>control.id==='lighting-mode')
 ?.options?.some(option=>option.value===22)??false;
