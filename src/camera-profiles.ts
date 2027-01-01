import profiles from './camera-profiles.json';

/** Index only the bundled catalogue. A model may have multiple firmware variants. */
function byModel<T extends {models:string[]}>(profiles:readonly T[]){
 let index:Map<string,T[]>|undefined;
 return (model:string)=>{
  if(!index){
   index=new Map();
   for(const profile of profiles)for(const name of profile.models){
    const entries=index.get(name);
    if(entries)entries.push(profile);
    else index.set(name,[profile]);
   }
  }
  return index.get(model);
 };
}
const doorbells=byModel(profiles.cloudDoorbells);
const storage=byModel(profiles.sd);
const media=byModel(profiles.media);

/** Shared with Rust; only models whose original storage adapters were inspected. */
export function cloudDoorbellProfile(model:string){return doorbells(model)?.[0];}
export function cameraCardProfile(model:string){return storage(model)?.[0];}
export function cameraMediaProfile(model:string,firmwareEligible?:boolean){
 return media(model)?.find(p=>p.family==='miss'&&(!p.minimumFirmware||firmwareEligible===true));
}
