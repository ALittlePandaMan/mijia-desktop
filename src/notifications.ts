import type {DeviceArtwork} from './device-artwork';

export interface NoticeRule{home:string;device:string;event:string;low:number|null;high:number|null}
export interface NoticeSignal{id:string;label:string;unit:string;range:[number,number]|null;low:number|null;high:number|null;source:string}
export interface NoticeDevice{id:string;name:string;roomId:string;room:string;artwork?:DeviceArtwork;signals:NoticeSignal[]}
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
export function noticeList(data:NoticeDirectory){
 const rooms=new Map<string,{label:string;rows:{home:NoticeHouse;device:NoticeDevice}[]}>();
 for(const home of data.homes)for(const device of home.devices){
  if(!device.signals.length)continue;
  const {roomId,room}=device;
  let group=rooms.get(roomId);
  if(!group){
   group={label:room,rows:[]};
   rooms.set(roomId,group);
  }
  group.rows.push({home,device});
 }
 const names=new Intl.Collator('zh-CN-u-co-pinyin',{numeric:true});
 // An empty room ID means unassigned. Keep it last, even after 阳台.
 const sorted=[...rooms].sort(([a,left],[b,right])=>
  Number(a==='')-Number(b==='')||names.compare(left.label,right.label));
 const seen=new Map<string,number>();
 const options=sorted.map(([id,{label}])=>{
  const n=(seen.get(label)??0)+1;
  seen.set(label,n);
  return {value:'room-'+id,label:n===1?label:label+' ('+n+')'};
 });
 return {options:[{value:'',label:'全屋'},...options],rows:sorted.flatMap(([,group])=>group.rows),incomplete:data.incomplete};
}
export function noticeMatches(list:ReturnType<typeof noticeList>,q:string,room=''){
 const query=q.trim().toLocaleLowerCase();
 return list.rows.filter(({home,device:d})=>(!room||room==='room-'+d.roomId)&&
  (!query||[home.name,d.name,d.room,...d.signals.map(s=>s.label)].some(name=>name.toLocaleLowerCase().includes(query))));
}
export function noticeDestination(action:NoticeAction,homes:string[],active?:string){
 if(!action||!('homeId' in action)||!action.did)return;
 const homeId=action.shared&&active?active:action.homeId;
 if(!homes.includes(homeId))return;
 return {homeId,did:action.did,paused:true};
}
