import {readPluginImage} from './plugin-image-reader';
import type {InstalledPlugin} from './plugins';
import type {Json} from './types';

export type Setting={id:string;label:string}&(
 {kind:'toggle';default:boolean}|{kind:'number';min:number;max:number;step:number;default:number}|
 {kind:'choice';options:string[];default:string}|{kind:'text';default:string}|{kind:'secret'});
export type PluginAction={id:string;label:string}&({kind:'local'}|{kind:'http';url:string;method:'GET'|'POST';bearer?:string});
export interface ControlRule {source:string;allowed:Json[];scoped?:boolean}
export interface StageBindings {active:string;count?:string;remove?:string;slots:string[];value:string}
export interface ViewItem {
 kind:'control'|'brightness'|'range'|'stepper'|'rate'|'choices'|'discrete'|'stages'|'hidden'|'readings'|'readingSummary'|'switches'|'sleep';
 title?:string;headerReading?:string;
 when?:ControlRule[];segments?:boolean;availableOptionsOnly?:boolean;requiresReading?:boolean;taskOption?:{id:string;value:number};applyAction?:string;
 headerSwitch?:string|string[];controls:string[];icons?:Record<string,string>;omit?:number[];quickStep?:number;minimum?:number;offLabel?:string;scale?:number;suffix?:string;
}
export interface DeviceView {
 headerLayout?:HeaderReadings;
 productHeader?:HeaderReadings;
 image?:string;artworkSize?:ArtworkSize;systemProductName?:boolean;connection?:string;online?:Json;battery?:string;summary:string[];readiness?:string;
 sections:{title?:string;items:ViewItem[]}[];rules:Record<string,ControlRule>;stages?:StageBindings;
}
interface HeaderReadings {metrics:string[];status:string[];icons:Record<string,string>;battery?:{level:string;charging:string;hideWhenUnavailable?:boolean}}
export interface Extensions { permissions:string[];settings?:Setting[];actions?:PluginAction[];views:Record<string,DeviceView>;icon?:string }
type ArtworkSize='wide';
export interface AssetRef {id:string;digest:string;path:string;artworkSize?:ArtworkSize}
export const pluginDigest=(plugin:InstalledPlugin)=>plugin.origin.kind==='file'?plugin.origin.digest:plugin.origin.source.digest;
export function assetRef(plugin:InstalledPlugin,path?:string):AssetRef|undefined {
 return path?{id:plugin.manifest.id,digest:pluginDigest(plugin),path}:undefined;
}
const imageCache=new Map<string,Promise<string>>();
export function pluginImage(ref:AssetRef):Promise<string>{
 const key=JSON.stringify([ref.digest,ref.path]);
 const cached=imageCache.get(key);
 if(cached)return cached;
 if(imageCache.size>=32)imageCache.delete(imageCache.keys().next().value!);
 const request=readPluginImage(ref);
 imageCache.set(key,request);
 void request.catch(()=>{if(imageCache.get(key)===request)imageCache.delete(key);});
 return request;
}
