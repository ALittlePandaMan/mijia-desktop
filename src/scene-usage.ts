import {normalizeError} from './logic';
import type {AppError} from './types';
import type {ConsumablesReport,ConsumablesRead} from './scene-consumables';
import {dateKey} from './history';
import {SHARED_DEVICES_HOME_ID,SHARED_DEVICES_ROOM_ID,type HomeSnapshot} from './types';

export type UsageKind = 'energy' | 'water';
export interface UsageSeries {
  source:'household'|'devices';
  values:(number|null)[];
  average:number|null;
  changeRate:number|null;
}
export interface SceneUsageReport {
  homeId:string;
  generation:number;
  dates:string[];
  energy:UsageSeries|null;
  water:UsageSeries|null;
  incomplete:boolean;
  retryable?:boolean;
}
export type UsageRead = (homeId:string,generation:number)=>Promise<SceneUsageReport>;

function datesEnding(now:Date) {
  return Array.from({length:8},(_,i)=>dateKey(new Date(now.getFullYear(),now.getMonth(),now.getDate()-7+i)));
}
function missing(previous?:UsageSeries|null):UsageSeries|null {
  return previous ? {source:previous.source,values:Array(8).fill(null),average:null,changeRate:null} : null;
}
function unchanged(a:UsageSeries|null,b:UsageSeries|null) {
  return a===b || (a && b && a.source===b.source && a.average===b.average &&
    a.changeRate===b.changeRate && a.values.every((v,i)=>v===b.values[i]));
}

// Cache only the active household. Mounting a dashboard is the only trigger;
// ordinary status changes, sorting cards or switching rooms don't expire data.
export class SceneUsageState {
  report?:SceneUsageReport;
  consumables?:ConsumablesReport;
  private context?:{homeId:string;generation:number;members:string};
  private mounted?:()=>boolean;
  private paused=false;
  private expires=0;
  private pending=false;
  private retry=false;
  private suppliesPending=false;
  private timer?:ReturnType<typeof setTimeout>;

  constructor(private read:UsageRead, private changed:()=>void, private readConsumables?:ConsumablesRead,
    private sessionError?:(error:AppError)=>void) {}

  reset() {
    this.hide();
    this.context=undefined;
    this.report=undefined;
    this.consumables=undefined;
    this.suppliesPending=false;
    this.expires=0;
    this.retry=false;
    this.pending=false;
  }

  connect({homeId,generation,devices}:HomeSnapshot) {
    const members=devices.filter(d=>d.roomId!==SHARED_DEVICES_ROOM_ID && d.controlServiceId==null && !d.groupMembers && !d.unsupportedReason)
      .map(d=>JSON.stringify([d.did,d.model,d.specType,!!d.sharedReadOnly])).sort().join('\n');
    const last=this.context;
    if(last && last.homeId===homeId && last.generation===generation && last.members===members)return;
    const mounted=this.mounted;
    this.reset();
    if(members && homeId!==SHARED_DEVICES_HOME_ID)this.context={homeId,generation,members};
    if(mounted)this.show(mounted);
  }

  pause(paused:boolean) {
    this.paused=paused;
    clearTimeout(this.timer);
    if(!paused){
      if(this.mounted?.())this.changed();
      this.refresh();
    }
  }
  hide() {
    clearTimeout(this.timer);
    this.mounted=undefined;
  }
  show(mounted:()=>boolean) {
    this.mounted=mounted;
    this.refresh();
  }
  private refresh=()=>{
    clearTimeout(this.timer);
    const context=this.context;
    if(!context || this.paused || this.pending || !this.mounted?.())return;
    const now=new Date();
    const today=dateKey(now);
    if(this.expires>now.getTime() && this.report?.dates[7]===today) {
      this.timer=setTimeout(this.refresh,this.expires-now.getTime());
      return;
    }
    const retry=this.retry && this.report?.dates[7]===today;
    let transient=false;
    this.pending=true;
    const {homeId,generation}=context;
    const dates=datesEnding(now);
    const empty=():SceneUsageReport=>({homeId,generation,dates,energy:missing(this.report?.energy),water:missing(this.report?.water),incomplete:true});
    if(this.report && this.report.dates[7]!==today) {
      this.report=empty();
      this.changed();
    }
    // Publish each result independently. The usage chart can take several
    // seconds to aggregate, and must not hold up the consumables list.
    if(!retry && this.readConsumables && !this.suppliesPending) {
      this.suppliesPending=true;
      const prior=this.consumables;
      const blank=():ConsumablesReport=>({homeId,generation,incomplete:true,
        items:prior?.items.map(item=>({...item,reading:null}))??[]});
      void (async()=>{
        try {
          const next=await this.readConsumables!(homeId,generation);
          if(this.context!==context)return;
          this.consumables=next?.homeId===homeId && next.generation===generation &&
            Array.isArray(next.items) && (!next.incomplete || next.items.length>0) ? next : blank();
        }catch(error){
          if(this.context!==context)return;
          this.consumables=blank();
          const e=normalizeError(error);
          if(e.kind==='authExpired')this.sessionError?.(e);
        }finally{
          if(this.context===context)this.suppliesPending=false;
        }
        if(this.context===context && this.mounted?.()&&!this.paused)this.changed();
      })();
    }
    const previous=this.report;
    void (async()=>{
      try {
        const next=await this.read(homeId,generation);
        if(this.context!==context)return;
        if(next?.homeId!==homeId || next.generation!==generation || !dates.every((d,i)=>next.dates[i]===d)) {
          this.report=empty();
        } else {
          transient=next.retryable===true;
          this.report=next.incomplete ? {...next,energy:next.energy??missing(this.report?.energy),water:next.water??missing(this.report?.water)} : next;
        }
      } catch(error) {
        if(this.context===context){
          this.report=empty();
          const e=normalizeError(error);
          if(e.kind==='authExpired')this.sessionError?.(e);
          transient=e.kind==='network'||e.kind==='timeout';
        }
      } finally {
        if(this.context===context) {
          this.pending=false;
          const midnight=new Date(now.getFullYear(),now.getMonth(),now.getDate()+1);
          this.retry=!retry && transient;
          this.expires=Math.min(Date.now()+(this.retry?1:15)*60_000,midnight.getTime());
          const report=this.report;
          if(dateKey(new Date())!==today) {
            // A request spanning midnight must not publish yesterday as today.
            this.expires=0;
            this.report=previous;
          } else if(previous && report && previous.incomplete===report.incomplete &&
            unchanged(previous.energy,report.energy) && unchanged(previous.water,report.water)) {
            this.report=previous;
          } else if(this.mounted?.()&&!this.paused)this.changed();
          this.refresh();
        }
      }
    })();
  };
}
