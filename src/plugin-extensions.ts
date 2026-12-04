import {api} from './api';
import type {InstalledPlugin} from './plugins';
import type {Json} from './types';

export type Setting={id:string;label:string}&(
 {kind:'toggle';default:boolean}|{kind:'number';min:number;max:number;step:number;default:number}|
 {kind:'choice';options:string[];default:string}|{kind:'text';default:string}|{kind:'secret'});
export interface PluginAction {id:string;label:string;kind:'local'|'http'|'homeRead'|'homeWrite';url?:string;method?:string;value?:Json}
export interface ControlRule {source:string;allowed:Json[];scoped?:boolean}
export interface StageBindings {active:string;count?:string;remove?:string;slots:string[];value:string}
export interface ViewItem {
 kind:'control'|'brightness'|'range'|'stepper'|'rate'|'choices'|'discrete'|'stages'|'hidden'|'switches'|'sleep';
 controls:string[];icons?:Record<string,string>;omit?:number[];quickStep?:number;minimum?:number;offLabel?:string;scale?:number;suffix?:string;
}
export interface DeviceView {
 image?:string;connection?:string;online?:Json;battery?:string;summary:string[];readiness?:string;
 sections:{title?:string;items:ViewItem[]}[];rules:Record<string,ControlRule>;stages?:StageBindings;
}
export interface Extensions { permissions:string[];settings?:Setting[];actions?:PluginAction[];views:Record<string,DeviceView>;icon?:string }
export interface AssetRef {id:string;digest:string;path:string}
export interface HomeTarget {homeId:string;generation:number;did:string;templateId:string;controlId:string;fieldId:string}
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
 const request=api.pluginAction<string>(crypto.randomUUID(),{type:'asset',...ref});
 imageCache.set(key,request);
 void request.catch(()=>{if(imageCache.get(key)===request)imageCache.delete(key);});
 return request;
}
