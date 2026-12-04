import type {PluginEndpoint,PluginModel} from './plugins';

export function pluginEndpointModel(models:readonly PluginModel[]|undefined,endpoint:PluginEndpoint):PluginModel|undefined{
 const model=models?.find(item=>item.id===endpoint.modelId);
 return model&&endpoint.bluetooth?{...model,view:{image:model.view?.image,connection:'connection',online:'在线',battery:'battery',summary:['connection','battery'],sections:[],rules:{}},controls:[
  {id:'connection',label:'连接状态',kind:'reading'},
  {id:'battery',label:'电量',kind:'reading',unit:'%'},
 ]}:model;
}
