import type {DeviceContext} from './types';
import type {CameraFeatures} from './camera-types';

type Qualities=CameraFeatures['qualities'];
const manualQualityNames=Object.entries({sd:'流畅',hd:'高清',uhd:'超清'});
export interface CameraDecodedSize{width:number;height:number}
export type CameraQualitySizes=Readonly<Record<string,CameraDecodedSize|undefined>>;
function sameDimensions(a:Qualities[number],b:Qualities[number],sizes:CameraQualitySizes):boolean{
  const left=pixels(sizes[a.id]),right=pixels(sizes[b.id]);
  if(left&&right)return left===right;
  const low=a.id==='sd'?a:b.id==='sd'?b:undefined;
  if(!low||sizes[low.id])return false;
  const height=Number(/^(360|480|540)p$/i.exec(low.label)?.[1]);
  const reading=sizes[low===a?b.id:a.id];
  return !!reading&&Math.min(reading.width,reading.height)===height&&Math.max(reading.width,reading.height)<=height*2;
}
/** A low stream after a confirmed switch can trigger one restart without removing HD from the menu. */
export function lowStreamObserved(qualities:Qualities,id:string,sizes:CameraQualitySizes):boolean{
  const low=qualities.find(q=>q.id==='sd'),selected=qualities.find(q=>q.id===id);
  if(!low||!selected||low===selected)return false;
  if(low.wireValue!==undefined&&low.wireValue===selected.wireValue)return false;
  return sameDimensions(low,selected,sizes);
}
function tiers(qualities:Qualities,sizes:CameraQualitySizes={}){
  const manual:{mode:string;label:string;profile:Qualities[number];aliases:string[]}[]=[];
  for(const [mode,label] of manualQualityNames){
    const profile=qualities.find(q=>q.id===mode);if(!profile)continue;
    // Distinct SD and HD commands can temporarily deliver the same dimensions.
    // Keep both selectable. A redundant extra UHD tier can still fold as before.
    const existing=manual.find(tier=>{
      if(profile.wireValue!==undefined&&profile.wireValue===tier.profile.wireValue)return true;
      return mode==='uhd'&&sameDimensions(tier.profile,profile,sizes);
    });
    if(existing)existing.aliases.push(mode);else manual.push({mode,label,profile,aliases:[]});
  }
  manual.reverse();
  const auto=qualities.find(q=>q.id==='auto');
  return auto?[...manual,{mode:'auto',label:'自动',profile:auto,aliases:[]}]:manual;
}
function pixels(frame?:CameraDecodedSize):string|undefined{return frame&&Number.isInteger(frame.width)&&Number.isInteger(frame.height)&&frame.width>0&&frame.height>0?`${frame.width}×${frame.height}`:undefined;}
/** Use model tiers; stable dimensions are only used internally to identify aliases. */
export function cameraQualityOptions(qualities:Qualities=[],sizes:CameraQualitySizes={}){
  return tiers(qualities,sizes).map(q=>({mode:q.mode,label:q.label,id:q.profile.id,aliases:q.aliases,available:true}));
}
export function cameraQualityButtonLabel(qualities:Qualities=[],id:string,sizes:CameraQualitySizes={}):string{
  return id==='auto'?'自动':tiers(qualities,sizes).find(q=>q.profile.id===id||q.aliases.includes(id))?.label??'画质';
}

const profiles = new Set(['auto', 'sd', 'hd', 'uhd']);
// Read the detail player's legacy default until a scoped preference is saved.
function key(context:DeviceContext, model:string):string {
  return 'mijia.camera-quality.v1:' + JSON.stringify([context.homeId, context.did, model]);
}
export function rememberedCameraQuality(context:DeviceContext, model:string):string {
  try {
    const value = localStorage.getItem(key(context, model));
    return value && profiles.has(value) ? value : 'auto';
  } catch { return 'auto'; }
}
