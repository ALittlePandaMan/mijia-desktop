export interface NoticeRule{home:string;device:string;event:string;low:number|null;high:number|null}
export interface NoticeSignal{id:string;label:string;unit:string;range:[number,number]|null;low:number|null;high:number|null;source:string}
export interface NoticeDevice{id:string;name:string;room:string;signals:NoticeSignal[]}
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
export function noticeMatches(home:NoticeHouse,q:string){
 const query=q.trim().toLocaleLowerCase();
 return home.devices.filter(d=>d.signals.length>0&&[home.name,d.name,d.room,...d.signals.map(s=>s.label)].some(name=>name.toLocaleLowerCase().includes(query)));
}
export function noticeDestination(action:NoticeAction,homes:string[],active?:string){
 if(!action||!('homeId' in action)||!action.did)return;
 const homeId=action.shared&&active?active:action.homeId;
 if(!homes.includes(homeId))return;
 return {homeId,did:action.did,paused:true};
}
