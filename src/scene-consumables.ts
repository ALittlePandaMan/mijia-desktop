import {SHARED_DEVICES_ROOM_ID,type Device,type Room} from './types';

type Kind='battery'|'filter'|'ro'|'composite'|'hepa'|'mainBrush'|'sideBrush'|'brush'|'roller'|'mop'|'dustBag'|'detergent';
type Unit='percent'|'days'|'hours'|'minutes'|'liters'|'state';
export interface SupplyReading {
  value:number|null;
  unit:Unit;
  status:'enough'|'low'|'empty'|null;
  source:'reported'|'previous';
  updatedAt:number|null;
}
export interface Supply {did:string;kind:Kind;label:string;reading:SupplyReading|null}
export interface ConsumablesReport {homeId:string;generation:number;items:Supply[];incomplete:boolean}
export type ConsumablesRead=(homeId:string,generation:number)=>Promise<ConsumablesReport>;
export const supplyTabs={all:'全部',attention:'需关注',battery:'电池',filter:'滤芯',cleaning:'清洁耗材'};
export type SupplyTab=keyof typeof supplyTabs;
export type SupplyFilter={query:string;room:string;tab:SupplyTab;descending:boolean;page:number};
export const initialSupplyFilter=():SupplyFilter=>({query:'',room:'*',tab:'all',descending:false,page:1});
export const units={percent:'%',days:'天',hours:'小时',minutes:'分钟',liters:'L',state:''};

function alertLabel(battery:boolean,r:SupplyReading|null) {
  if(!r||r.status==='enough')return '';
  const percent=r.unit==='percent'?r.value:null;
  if(r.status==='empty')return battery?'已耗尽':'需更换';
  if(r.status==='low')return battery?'电量低':'建议更换';
  if(percent===0)return battery?'已耗尽':'需更换';
  if(percent!=null&&percent<=10)return battery?'电量低':'建议更换';
  return !battery&&percent!=null&&percent<=15?'即将到期':'';
}

export function supplyRows(items:Supply[],devices:Device[],rooms:Room[]){
  const byId=new Map(devices.filter(d=>d.roomId!==SHARED_DEVICES_ROOM_ID&&!d.groupMembers&&d.controlServiceId==null&&!d.unsupportedReason).map(d=>[d.did,d]));
  const names=new Map(rooms.filter(r=>r.id && r.id!==SHARED_DEVICES_ROOM_ID).map(r=>[r.id,r.name]));
  return items.flatMap(item=>{
    const d=byId.get(item.did);
    if(!d)return [];
    const roomId=names.has(d.roomId)?d.roomId:'@unassigned';
    const roomName=names.get(roomId)??'未分配';
    const battery=item.kind==='battery';
    const category:Exclude<SupplyTab,'all'|'attention'>=battery?'battery':['filter','ro','composite','hepa'].includes(item.kind)?'filter':'cleaning';
    const alert=alertLabel(battery,item.reading);
    return [{...item,roomId,roomName,device:d.name,category,alert,
      search:[d.name,d.model,item.label,supplyTabs[category]].join(' ').toLowerCase()}];
  });
}
export type SupplyRow=ReturnType<typeof supplyRows>[number];

export function supplyPage(rows:SupplyRow[],filter:SupplyFilter){
  const q=filter.query.trim().toLowerCase();
  const base=rows.filter(r=>(filter.room==='*'||filter.room===r.roomId)&&r.search.includes(q));
  const matches=(r:SupplyRow,tab:SupplyTab)=>tab==='all'||tab===r.category||tab==='attention'&&!!r.alert;
  const counts={all:0,attention:0,battery:0,filter:0,cleaning:0};
  for(const tab of Object.keys(counts) as SupplyTab[])counts[tab]=base.filter(r=>matches(r,tab)).length;
  const selected=base.filter(r=>matches(r,filter.tab));
  const rank=(r:SupplyReading|null)=>r?.value==null? (r?.status?5:6):['percent','days','hours','minutes','liters'].indexOf(r.unit);
  selected.sort((a,b)=>rank(a.reading)-rank(b.reading)||
    ((a.reading?.value??0)-(b.reading?.value??0))*(filter.descending?-1:1));
  const pages=Math.max(1,Math.ceil(selected.length/6)),page=Math.min(pages,Math.max(1,filter.page));
  return {counts,pages,page,items:selected.slice(6*(page-1),6*page)};
}
