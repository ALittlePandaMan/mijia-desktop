import {deviceUnit} from './reading-units';
import type { HistoryChannel, HistoryPoint, SensorHistory } from './types';
export interface HistorySlot { time: number; low: number | null; high: number | null; origin?: 'measured'|'carried'|'missing'; sourceTime?: number; source?: string }
export function localHour(time:number):number {const date=new Date(time*1000);return time-date.getMinutes()*60-date.getSeconds()-date.getMilliseconds()/1000;}

/** New responses carry the source's verified bucket timestamp. Legacy fixture
 * responses retain their explicit gateway semantics without a second shift. */
export function pointBucket(point: NonNullable<HistoryChannel['points']>[number]): number {
  if (point.bucketTime !== undefined && Number.isFinite(point.bucketTime)) return point.bucketTime;
  return point.gateway ? localHour(point.time) + 3600 : point.time;
}

export function validHistoryPoint(channel:HistoryChannel, point:HistoryPoint, end:number):boolean {
  const humidity=channel.name==='humidity';
  return deviceUnit(channel.unit)===(humidity?'%':'℃') &&
    [point.time,point.low,point.high,pointBucket(point)].every(Number.isFinite) &&
    point.time<=end && pointBucket(point)<=end && point.low<=point.high &&
    (!humidity || (point.low>=0 && point.high<=100));
}

function addPoint(slot:HistorySlot, point:HistoryChannel['points'][number]):void {
  slot.low = slot.low === null ? point.low : Math.min(slot.low, point.low);
  slot.high = slot.high === null ? point.high : Math.max(slot.high, point.high);
  slot.origin = 'measured';
  if(slot.sourceTime===undefined||point.time>=slot.sourceTime){slot.sourceTime=point.time;slot.source=point.source;}
}

/** Display-time grouping only. Rust verifies ownership, decodes and bounds values. */
export function historySlots(channel: HistoryChannel | undefined, end: number): HistorySlot[] {
  const last = localHour(end);
  const slots: HistorySlot[] = Array.from({ length: 25 }, (_, index) => ({ time: last - (24 - index) * 3600, low: null, high: null }));
  const byTime = new Map(slots.map(slot => [slot.time, slot]));
  for (const point of channel?.points ?? []) {
    if (!channel || !validHistoryPoint(channel,point,end)) continue;
    const key = localHour(pointBucket(point));
    const slot = byTime.get(key); if (!slot) continue;
    addPoint(slot, point);
  }
  return slots;
}

export function historyExtremes(slots: HistorySlot[]): { min: number; max: number; count: number } | undefined {
  const measured=slots.filter(s=>s.origin!=='carried' && s.low!==null && s.high!==null);
  if(!measured.length)return;
  return {min:Math.min(...measured.map(s=>s.low!)),max:Math.max(...measured.map(s=>s.high!)),count:measured.length};
}

export function dateKey(date: Date): string {
  return `${date.getFullYear()}-${String(date.getMonth()+1).padStart(2,'0')}-${String(date.getDate()).padStart(2,'0')}`;
}
export function parseDateKey(value: string): Date {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) throw Error('日期格式无效。');
  const [year,month,day] = value.split('-').map(Number);
  const date = new Date(year,month-1,day);
  if (dateKey(date)!==value) throw Error('日期无效。');
  return date;
}
/** Hourly display carries each channel's own last observation forward.
 * Source metadata stays measured/carried; no future reading fills earlier hours. */
export function sensorHistorySlots(data:SensorHistory|undefined, referenceTime=Date.now()/1000):Record<'temperature'|'humidity',HistorySlot[]> {
  const unique=(name:HistoryChannel['name'])=>{
    const matches=data?.channels.filter(c=>c.name===name);
    return matches?.length===1?matches[0]:undefined;
  };
  const channels={temperature:unique('temperature'),humidity:unique('humidity')};
  const build=(name:'temperature'|'humidity')=>historySlots(channels[name],data?.end??referenceTime);
  const slots={temperature:build('temperature'),humidity:build('humidity')};
  for(const name of ['temperature','humidity']as const){
    // The fetched window starts before the visible day. Seed only from its
    // latest real bucket; the current device reading is never historical data.
    const first=slots[name][0]?.time;
    let prior:HistorySlot|undefined;
    const channel=channels[name];
    if(!channel || !data)continue;
    for(const point of channel.points){
      if(first===undefined||!validHistoryPoint(channel,point,data.end))continue;
      const bucket=localHour(pointBucket(point));
      if(bucket>=first||bucket<data.start||prior&&bucket<prior.time)continue;
      if(prior&&bucket===prior.time)addPoint(prior,point);
      else {prior={time:bucket,low:null,high:null};addPoint(prior,point);}
    }
    for(let i=0;i<slots[name].length;i++){
      const slot=slots[name][i];
      if(slot.high!==null){prior=slot;continue;}
      if(prior){
        slot.low=prior.low;slot.high=prior.high;slot.origin='carried';slot.sourceTime=prior.sourceTime;slot.source=prior.source;
      }
    }
  }
  return slots;
}

export function historySlotDescription(slot:HistorySlot,unit:string,precision:number):string {
  if(slot.high===null)return '暂无记录';
  const value=slot.high.toFixed(precision)+unit;
  return slot.origin==='carried'?value+'（延续）':value;
}

/** Separate the two edges touching every gap from the measured line.
 * Alternate dashed layers so adjacent gaps can't hide a short solid run. */
export function historyLines(values:(number|null)[], carried:boolean[]) {
  const measured=values.map((v,i)=>carried[i]?null:v);
  const dashed:(number|null)[][]=[];
  let layer=-1;
  for(let i=0;i<values.length;i++){
    if(!carried[i] || values[i]===null)continue;
    if(!carried[i-1])layer=(layer+1)%2;
    const line=dashed[layer]??=Array<number|null>(values.length).fill(null);
    if(i>0)line[i-1]=values[i-1];
    line[i]=values[i];
    if(i+1<values.length)line[i+1]=values[i+1];
  }
  return {measured,dashed};
}
