import {invoke} from '@tauri-apps/api/core';
import type {AssetRef} from './plugin-extensions';

export function readPluginImage(ref:AssetRef):Promise<string>{
 return invoke<string>('plugin_image',{asset:ref});
}
