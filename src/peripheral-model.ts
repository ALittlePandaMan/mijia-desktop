import type {PluginEndpoint,PluginModel} from './plugins';

export function pluginEndpointModel(models:readonly PluginModel[]|undefined,endpoint:PluginEndpoint):PluginModel|undefined{
 const model=models?.find(item=>item.id===endpoint.modelId);
 const access=endpoint.systemAccess;
 if(model&&access){
  const read=new Set(access.read),write=new Set(access.write);
  return {...model,name:endpoint.systemProductName??model.name,authorizationControls:access.authorize??[],controls:model.controls.flatMap(control=>{
   if(control.kind==='action')return write.has(control.id)?[control]:[];
   return read.has(control.id)?[{...control,readOnly:!write.has(control.id)}]:[];
  })};
 }
 return model&&endpoint.bluetooth?{...model,view:{image:model.view?.image,connection:'connection',online:'在线',battery:'battery',summary:['connection','battery'],sections:[],rules:{}},controls:[
  {id:'connection',label:'连接状态',kind:'reading'},
  {id:'battery',label:'电量',kind:'reading',unit:'%'},
 ]}:model;
}
