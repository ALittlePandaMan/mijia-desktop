import {api} from './api';
import type {AssetRef} from './plugin-extensions';

export function readPluginImage(ref:AssetRef):Promise<string>{
 return api.pluginAction<string>(crypto.randomUUID(),{type:'asset',...ref});
}
