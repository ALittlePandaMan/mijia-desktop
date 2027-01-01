import {dateKey} from './history';
import {normalizeError} from './logic';
import {
  nextClockHourExpiry, shiftUsageAnchor, type SceneUsageDetailReport,
  type UsageDetailPeriod, type UsageDetailRead, type UsageKind,
} from './scene-usage';
import type {AppError,HomeSnapshot} from './types';

export interface UsageDetail {
  kind:UsageKind;
  period:UsageDetailPeriod;
  anchorDate?:string;
  loading:boolean;
  report?:SceneUsageDetailReport;
  error?:AppError;
}

type Scope = Pick<HomeSnapshot,'homeId'|'generation'>;
type CacheEntry = {expiresAt:number;report:SceneUsageDetailReport};

export class UsageDetailState {
  current?:UsageDetail;
  private readonly cache=new Map<string,CacheEntry>();

  constructor(
    private readonly scope:()=>Scope|undefined,
    private readonly read:UsageDetailRead,
    private readonly changed:()=>void,
    private readonly sessionError:(error:AppError)=>void,
  ) {}

  open(kind:UsageKind):void {
    this.current={kind,period:'week',loading:true};
    void this.load();
  }

  close(clearCache:boolean):void {
    this.current=undefined;
    if(clearCache)this.invalidate();
  }

  invalidate():void { this.cache.clear(); }

  select(period:UsageDetailPeriod):void {
    if(!this.current||this.current.period===period)return;
    this.current={kind:this.current.kind,period,loading:true};
    void this.load();
  }

  step(delta:-1|1):void {
    const detail=this.current;
    if(!detail||detail.loading)return;
    const {report,period}=detail;
    if(report&&!(delta<0?report.hasPrevious:report.hasNext))return;
    const anchor=report?.anchorDate??detail.anchorDate??dateKey(new Date());
    const next=shiftUsageAnchor(period,anchor,delta);
    if(next!==anchor)this.pick(next);
  }

  pick(anchorDate:string):void {
    const detail=this.current;
    if(!detail||detail.loading||anchorDate===(detail.report?.anchorDate??detail.anchorDate))return;
    this.current={...detail,anchorDate};
    void this.load();
  }

  retry():void {
    if(!this.current||this.current.loading)return;
    void this.load(true);
  }

  private async load(force=false):Promise<void> {
    const scope=this.scope(),detail=this.current;
    if(!scope||!detail)return;
    const {homeId,generation}=scope;
    const {kind,period,anchorDate}=detail;
    const key=JSON.stringify([homeId,generation,kind,period,anchorDate??'current']);
    const cached=this.cache.get(key);
    if(!force&&cached&&Date.now()<cached.expiresAt){
      this.current={...detail,loading:false,report:cached.report,error:undefined};
      this.changed();
      return;
    }
    // A different request, even for the same period, owns a different object.
    const pending={...detail,loading:true,error:undefined};
    this.current=pending;
    const active=()=>{
      const now=this.scope();
      return this.current===pending&&now?.homeId===homeId&&now.generation===generation;
    };
    this.changed();
    try{
      const report=await this.read(homeId,generation,kind,period,anchorDate);
      if(!active()||report.homeId!==homeId||report.generation!==generation)return;
      if(!report.incomplete){
        // Only retain recent periods, even during a long browsing session.
        this.cache.delete(key);
        if(this.cache.size>=32)this.cache.delete(this.cache.keys().next().value!);
        this.cache.set(key,{expiresAt:nextClockHourExpiry(),report});
      }
      this.current={...pending,loading:false,report,anchorDate:report.anchorDate};
    }catch(error){
      if(!active())return;
      const failure=normalizeError(error);
      this.sessionError(failure);
      if(!active())return;
      this.current={...pending,loading:false,error:failure};
    }
    this.changed();
  }
}
