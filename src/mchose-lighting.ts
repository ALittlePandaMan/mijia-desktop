import type {Json} from './types';

export const lightingValues=['backlight-brightness','lighting-speed','lighting-multicolor'] as const;
export const isLightingValue=(id:string)=>lightingValues.some(key=>key===id);

export function keyboardLightingAvailable(id:string,mode:Json|undefined,modern=false):boolean{
 if(modern){
  if(typeof mode!=='number'||mode<1||mode>22)return false;
  return id==='backlight-brightness'||id==='lighting-speed'&&mode!==1&&mode!==5;
 }
 if(typeof mode!=='number'||![1,2,3,4,5,6,7,8,10,11,12,13,14,16].includes(mode))return false;
 if(id==='lighting-speed')return mode!==1;
 if(id==='lighting-multicolor')return [1,2,4,5,7,8,10,11,12,13].includes(mode);
 return id==='backlight-brightness';
}
