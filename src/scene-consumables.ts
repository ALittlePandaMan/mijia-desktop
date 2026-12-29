import {SHARED_DEVICES_ROOM_ID,type Device,type Room} from './types';

type Kind='battery'|'filter'|'physicalFilter'|'biochemicalFilter'|'ro'|'composite'|'hepa'|'mainBrush'|'sideBrush'|'brush'|'roller'|'mop'|'dustBag'|'detergent'
  |'cottonFilter'|'hchoFilter'|'mosquitoFilter'|'freshAirFilter'|'ifdFilter'|'sterilizer'|'silverIon'|'brushHead'|'scraper'|'laundryDetergent'|'softener'|'rinse'|'dishLiquid'
  |'preFilter'|'staticFilter'|'ozoneFilter'|'pacFilter'|'ctoFilter'|'sponge'|'dustFilter'|'dishSalt'|'specialDetergent'|'foam'|'garbageBag'|'catLitter'|'deodorant'
  |'fragrance'|'repellent'|'repellentLiquid'|'desiccant'|'cartridge';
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
type SupplyFilter={tab:SupplyTab;page:number};
export const initialSupplyFilter=():SupplyFilter=>({tab:'all',page:1});
export const units={percent:'%',days:'天',hours:'小时',minutes:'分钟',liters:'L',state:''};

function alertLabel(kind:Kind,r:SupplyReading|null) {
  const battery=kind==='battery';
  if(!r||r.status==='enough')return '';
  const percent=r.unit==='percent'?r.value:null;
  if(['detergent','laundryDetergent','softener','rinse','dishLiquid','dishSalt','specialDetergent','foam','garbageBag','catLitter','deodorant','fragrance','repellentLiquid','cartridge'].includes(kind)){
    if(r.status==='empty'||percent===0)return '已用尽';
    return r.status==='low'||(percent!=null&&percent<=15)?'余量低':'';
  }
  if(r.status==='empty')return battery?'已耗尽':'需更换';
  if(r.status==='low')return battery?'电量低':'建议更换';
  if(percent===0)return battery?'已耗尽':'需更换';
  if(percent!=null&&percent<=10)return battery?'电量低':'建议更换';
  return !battery&&percent!=null&&percent<=15?'即将到期':'';
}

export function supplyRows(items:Supply[],devices:Device[],rooms:Room[]){
  const byId=new Map(devices.filter(d=>d.roomId!==SHARED_DEVICES_ROOM_ID&&!d.groupMembers&&d.controlServiceId==null&&!d.unsupportedReason).map(d=>[d.did,d]));
  const ordered=rooms.filter(r=>r.id && r.id!==SHARED_DEVICES_ROOM_ID);
  const names=new Map(ordered.map(r=>[r.id,r.name]));
  const roomRanks=new Map(ordered.map((r,i)=>[r.id,i]));
  return items.flatMap(item=>{
    const d=byId.get(item.did);
    if(!d)return [];
    const roomName=names.get(d.roomId)??'未分配';
    const roomOrder=roomRanks.get(d.roomId)??ordered.length;
    const battery=item.kind==='battery';
    const category:Exclude<SupplyTab,'all'|'attention'>=battery?'battery':['filter','physicalFilter','biochemicalFilter','ro','composite','hepa','cottonFilter','hchoFilter','mosquitoFilter','freshAirFilter','ifdFilter',
      'preFilter','staticFilter','ozoneFilter','pacFilter','ctoFilter','sponge','dustFilter'].includes(item.kind)?'filter':'cleaning';
    const alert=alertLabel(item.kind,item.reading);
    return [{...item,roomName,roomOrder,device:d.name,category,alert}];
  });
}
export type SupplyRow=ReturnType<typeof supplyRows>[number];

export function supplyPage(rows:SupplyRow[],filter:SupplyFilter,pageSize:3|6=6){
  const matches=(r:SupplyRow,tab:SupplyTab)=>tab==='all'||tab===r.category||tab==='attention'&&!!r.alert;
  const counts={all:0,attention:0,battery:0,filter:0,cleaning:0};
  for(const tab of Object.keys(counts) as SupplyTab[])counts[tab]=rows.filter(r=>matches(r,tab)).length;
  const selected=rows.filter(r=>matches(r,filter.tab));
  const rank=(r:SupplyReading|null)=>r?.value==null? (r?.status?5:6):['percent','days','hours','minutes','liters'].indexOf(r.unit);
  const byReading=(a:SupplyRow,b:SupplyRow)=>rank(a.reading)-rank(b.reading)||(a.reading?.value??0)-(b.reading?.value??0);
  const byName=(a:SupplyRow,b:SupplyRow)=>a.device.localeCompare(b.device,'zh-CN')||a.label.localeCompare(b.label,'zh-CN');
  selected.sort((a,b)=>filter.tab==='attention'
    ? byReading(a,b)||a.roomOrder-b.roomOrder||byName(a,b)
    : a.roomOrder-b.roomOrder||byReading(a,b)||byName(a,b));
  const pages=Math.max(1,Math.ceil(selected.length/pageSize)),page=Math.min(pages,Math.max(1,filter.page));
  return {counts,pages,page,items:selected.slice(pageSize*(page-1),pageSize*page)};
}
