import type {Room,SessionView} from './types';

export const sceneTabId='@scenes';
export const deviceTabId='@devices';
export const deviceTabName='设备';
export const canHideRoomTab=(id:string)=>id!==sceneTabId&&id!=='*';

export function roomTabOrderKey(session?:SessionView,homeId?:string):string|undefined {
 if(session?.loggedIn&&session.userId&&homeId)
  return 'mijia.room-tab-order.v1:'+JSON.stringify([session.region,session.userId,homeId]);
}

export class RoomTabOrder {
 private key?:string;
 private saved:string[]=[];
 private hidden=new Set<string>();

 private load(key:string){
  if(this.key===key)return;
  this.key=key;
  this.saved=[...new Set(readIds(key).filter(id=>id!==sceneTabId))];
  this.hidden=new Set(readIds(key+':hidden').filter(canHideRoomTab));
 }

 isHidden(key:string|undefined,id:string):boolean {
  if(!key)return false;
  this.load(key);
  return this.hidden.has(id);
 }

 setHidden(key:string,id:string,hidden:boolean){
  if(!canHideRoomTab(id))return;
  this.load(key);
  if(hidden)this.hidden.add(id);else this.hidden.delete(id);
  try{localStorage.setItem(key+':hidden',JSON.stringify([...this.hidden]));}catch{/* Keep the visibility for this session. */}
 }

 project(tabs:Room[],key?:string):Room[]{
  if(!key)return tabs;
  this.load(key);
  const ranks=new Map(this.saved.map((id,index)=>[id,index]));
  const rank=(id:string)=>id===sceneTabId?-2:ranks.get(id)??(id===deviceTabId?-1:ranks.size);
  return [...tabs].sort((a,b)=>rank(a.id)-rank(b.id));
 }

 save(key:string,visible:string[]){
  this.load(key);
  const set=new Set(visible);
  let index=0;
  // Keep slots for temporarily hidden entries, such as a disabled device room.
  this.saved=this.saved.map(id=>set.has(id)?visible[index++]:id).concat(visible.slice(index));
  try{localStorage.setItem(key,JSON.stringify(this.saved));}catch{/* Keep the order for this session. */}
 }
}

function readIds(key:string):string[]{
 try{
  const value:unknown=JSON.parse(localStorage.getItem(key)??'null');
  if(Array.isArray(value))return value.filter((id):id is string=>typeof id==='string');
 }catch{/* Use defaults if local storage is unavailable. */}
 return [];
}
