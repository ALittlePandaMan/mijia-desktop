import {cameraMediaProfile} from './camera-profiles';
import type {Device} from './types';

export const monitorLensKey=(did:string,lens:number):string=>'@lens:'+lens+':'+did;
export const monitorLenses=(device:Device)=>cameraMediaProfile(device.model,device.cameraProfileEligible)?.lenses??[];

export function monitorPanes(device:Device,split:boolean){
 const lenses=split?monitorLenses(device):[];
 return lenses.length>1
  ?lenses.map(lens=>({id:lens.id===0?device.did:monitorLensKey(device.did,lens.id),selection:monitorLensKey(device.did,lens.id),label:lens.label}))
  :[{id:device.did,selection:device.did,label:undefined}];
}

export function monitorPaneExcluded(device:Device,selection:string,excluded:readonly string[]):boolean{
 return excluded.includes(device.did)||excluded.includes(selection);
}

export function monitorCameraSelected(device:Device,excluded:readonly string[],split:boolean):boolean{
 return monitorPanes(device,split).some(pane=>!monitorPaneExcluded(device,pane.selection,excluded));
}

export function projectMonitorSelection(excluded:readonly string[],selection:string,hide:boolean,devices:readonly Device[]):string[]{
 const next=new Set(excluded);
 if(hide){next.add(selection);return [...next];}
 next.delete(selection);
 for(const device of devices){
  if(!next.has(device.did))continue;
  const panes=monitorPanes(device,true);
  if(!panes.some(pane=>pane.selection===selection&&pane.label))continue;
  next.delete(device.did);
  for(const pane of panes)if(pane.selection!==selection)next.add(pane.selection);
  break;
 }
 return [...next];
}

/** Device-only preferences predate split mode. Put each newly enabled second lens after its main lens. */
export function orderMonitorPanes(available:readonly string[],saved:readonly string[]):string[]{
 const remaining=new Set(available);
 const ranked=saved.filter(id=>remaining.delete(id));
 const beforeSplit=!ranked.some(id=>id.startsWith('@lens:'));
 if(beforeSplit){
  const secondary=new Map<string,string[]>();
  for(const id of remaining){
   if(!id.startsWith('@lens:'))continue;
   const did=id.slice(id.indexOf(':',6)+1);
   const entries=secondary.get(did)??[];
   entries.push(id);secondary.set(did,entries);
  }
  const expanded=ranked.flatMap(id=>[id,...(secondary.get(id)??[])]);
  for(const id of expanded)remaining.delete(id);
  return [...expanded,...remaining];
 }
 return [...ranked,...remaining];
}
