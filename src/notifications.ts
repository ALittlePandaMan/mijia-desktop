export interface NoticeRule{home:string;device:string;event:string;low:number|null;high:number|null}
export interface NoticeSignal{id:string;label:string;unit:string;range:[number,number]|null;low:number|null;high:number|null;source:string}
export interface NoticeDevice{id:string;name:string;roomId:string;room:string;signals:NoticeSignal[]}
export interface NoticeHouse{id:string;name:string;devices:NoticeDevice[]}
export interface NoticeDirectory{homes:NoticeHouse[];incomplete:boolean}
export interface NoticeSettings{enabled:boolean;background:boolean;private:boolean;rules:NoticeRule[]}
export interface NoticeView{scope:string;revision:number;settings:NoticeSettings}
export type NoticeAction={homeId:string;did:string;shared:boolean}|{settings:true}|{home:true}|null;
export function noticeLimitText(value:number|null){
 return Number.isFinite(value)?String(value):'';
}
export function validNoticeRule(signal:NoticeSignal,rule:NoticeRule){
 const {low,high}=rule;
 if(!signal.range)return low===null&&high===null;
 const [min,max]=signal.range;
 return (low!==null||high!==null)&&(signal.low===null||high===null&&low!==null)&&
 (low===null||Number.isFinite(low)&&low>=min&&low<max)&&(high===null||Number.isFinite(high)&&high>min&&high<=max)&&
 (low===null||high===null||low<high);
}
export function noticeRooms(data:NoticeDirectory){
 const rooms=new Map<string,string>();
 for(const home of data.homes)for(const d of home.devices){
  if(d.signals.length)rooms.set('room-'+d.roomId,d.room);
 }
 const seen=new Map<string,number>();
 const options=Array.from(rooms,([value,label])=>{
  const n=(seen.get(label)??0)+1;
  seen.set(label,n);
  return {value,label:n===1?label:label+' ('+n+')'};
 });
 return [{value:'',label:'全屋'},...options];
}
export function noticeMatches(home:NoticeHouse,q:string,room=''){
 const query=q.trim().toLocaleLowerCase();
 return home.devices.filter(d=>d.signals.length>0&&(!room||room==='room-'+d.roomId)&&
  [home.name,d.name,d.room,...d.signals.map(s=>s.label)].some(name=>name.toLocaleLowerCase().includes(query)));
}
export function noticeDestination(action:NoticeAction,homes:string[],active?:string){
 if(!action||!('homeId' in action)||!action.did)return;
 const homeId=action.shared&&active?active:action.homeId;
 if(!homes.includes(homeId))return;
 return {homeId,did:action.did,paused:true};
}
