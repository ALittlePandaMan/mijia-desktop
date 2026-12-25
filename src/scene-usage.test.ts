import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {dateKey} from './history';
import {
  formatUsageAmount,
  formatUsagePeriodRange,
  rankUsageDevices,
  SceneUsageState,
  shiftUsageAnchor,
  usageDeltaSummary,
  type SceneUsageReport,
  type UsageRead,
} from './scene-usage';
import type {Device,HomeSnapshot,Room} from './types';

const device={did:'one',model:'test.plug.a',roomId:'r',roomName:'room',name:'name',online:true};
const home:HomeSnapshot={homeId:'h',generation:1,devices:[device]};
const active=()=>true;
function fixture(homeId='h',generation=1):SceneUsageReport {
  const now=new Date();
  const dates=Array.from({length:8},(_,i)=>dateKey(new Date(now.getFullYear(),now.getMonth(),now.getDate()-7+i)));
  return {homeId,generation,dates,incomplete:false,water:null,
    energy:{source:'devices',values:[1,2,3,4,5,6,7,0],average:4,changeRate:null}};
}

describe('scene usage',()=>{
  beforeEach(()=>{vi.useFakeTimers();vi.setSystemTime(new Date(2026,11,19,11));});
  afterEach(()=>vi.useRealTimers());

  it('gives a transient usage failure one early retry without reloading consumables',async()=>{
    const read=vi.fn(async()=>({...fixture(),incomplete:true,retryable:true}));
    const supplies=vi.fn();
    const state=new SceneUsageState(read,vi.fn(),supplies);
    state.connect(home);state.show(active);
    await vi.advanceTimersByTimeAsync(59_999);expect(read).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(120_001);expect(read).toHaveBeenCalledTimes(2);
    expect(supplies).toHaveBeenCalledTimes(1);state.reset();
  });
  it('keeps confirmed card gaps separate from zero on an incomplete refresh',async()=>{
    const full=fixture(), partial=fixture();
    partial.incomplete=true;
    partial.energy={source:'devices',values:[null,2,3,null,5,6,7,0],average:null,changeRate:null};
    const read=vi.fn<UsageRead>().mockResolvedValueOnce(full).mockResolvedValueOnce(partial);
    const state=new SceneUsageState(read,vi.fn());
    state.connect(home);state.show(active);
    await vi.advanceTimersByTimeAsync(900_000);
    expect(state.report?.energy).toEqual(partial.energy);
    state.reset();
  });

  it('is lazy, shares pending reads, and only refreshes on the active scene',async()=>{
    const read=vi.fn(async()=>fixture());
    const state=new SceneUsageState(read,vi.fn());
    state.connect(home);
    expect(read).not.toHaveBeenCalled();
    state.show(active);state.show(active);
    await vi.advanceTimersByTimeAsync(0);
    expect(state.report?.energy?.values[7]).toBe(0);
    state.hide();
    state.connect({...home,devices:[{...device,online:false}]});
    state.show(active);
    expect(read).toHaveBeenCalledTimes(1);
    state.pause(true);
    await vi.advanceTimersByTimeAsync(900_001);
    expect(read).toHaveBeenCalledTimes(1);
    state.pause(false);
    await vi.advanceTimersByTimeAsync(0);
    expect(read).toHaveBeenCalledTimes(2);
    state.hide();
    await vi.advanceTimersByTimeAsync(900_001);
    expect(read).toHaveBeenCalledTimes(2);
  });
  it('ignores obsolete replies on membership, session or generation changes',async()=>{
    let resolve!:(r:SceneUsageReport)=>void;
    const read=vi.fn<UsageRead>().mockImplementationOnce(()=>new Promise(r=>resolve=r))
      .mockImplementation(async(h,g)=>fixture(h,g));
    const state=new SceneUsageState(read,vi.fn());
    state.connect(home);state.show(active);
    state.connect({...home,homeId:'b',generation:2});
    resolve(fixture());
    await vi.advanceTimersByTimeAsync(0);
    expect(state.report?.homeId).toBe('b');
    state.connect({...home,homeId:'b',generation:2,devices:[]});
    expect(state.report).toBeUndefined();
    state.connect({...home,homeId:'b',generation:2,devices:[{...device,did:'new'}]});
    expect(read).toHaveBeenCalledTimes(3);
    state.reset();
    await vi.advanceTimersByTimeAsync(0);
    expect(state.report).toBeUndefined();
    expect(vi.getTimerCount()).toBe(0);
  });
  it('does not use individually shared devices, channel aliases or virtual homes',()=>{
    const read=vi.fn();
    const state=new SceneUsageState(read,vi.fn());
    state.show(active);
    state.connect({...home,devices:[{...device,roomId:'@shared-devices'},{...device,controlServiceId:3},{...device,groupMembers:['a']}]});
    state.connect({...home,homeId:'@shared'});
    expect(read).not.toHaveBeenCalled();
  });
  it('never paints a late previous-day reply and reuses unchanged charts',async()=>{
    vi.setSystemTime(new Date(2026,11,31,23,59,58));
    const yesterday=fixture();
    const read=vi.fn<UsageRead>().mockImplementationOnce(()=>new Promise(r=>setTimeout(()=>r(yesterday),3_000)))
      .mockImplementation(async()=>fixture());
    const changed=vi.fn();
    const state=new SceneUsageState(read,changed);
    state.connect(home);state.show(active);
    await vi.advanceTimersByTimeAsync(3_001);
    expect(read).toHaveBeenCalledTimes(2);
    expect(state.report?.dates[7]).toBe('2027-01-01');
    const report=state.report;
    await vi.advanceTimersByTimeAsync(900_000);
    expect(read).toHaveBeenCalledTimes(3);
    expect(state.report).toBe(report);
    expect(changed).toHaveBeenCalledTimes(1);
    state.reset();
  });
  it('retains confirmed supply slots without obsolete values and hands off expired usage sessions',async()=>{
    const failure={kind:'authExpired',message:'expired',retryable:false};
    const error=vi.fn(), usage=vi.fn<UsageRead>().mockResolvedValueOnce(fixture()).mockRejectedValueOnce(failure);
    const supplies=vi.fn().mockResolvedValueOnce({homeId:'h',generation:1,incomplete:false,
      items:[{did:'one',label:'滤芯',kind:'filter',reading:{value:0,unit:'percent',source:'reported'}}]})
      .mockRejectedValueOnce(Error('offline'));
    const state=new SceneUsageState(usage,vi.fn(),supplies,error);
    state.connect(home);state.show(active);
    await vi.advanceTimersByTimeAsync(0);
    expect(state.consumables?.items[0].reading?.value).toBe(0);
    await vi.advanceTimersByTimeAsync(900_000);
    expect(state.consumables?.items[0]).toMatchObject({label:'滤芯',reading:null});
    expect(error).toHaveBeenCalledWith(expect.objectContaining({kind:'authExpired'}));
    state.reset();
  });
  it('expires at local midnight and keeps confirmed cards blank after failed reads',async()=>{
    vi.setSystemTime(new Date(2026,11,31,23,59,58));
    const read=vi.fn<UsageRead>().mockResolvedValueOnce(fixture()).mockRejectedValueOnce(Error('offline'))
      .mockImplementationOnce(async()=>({...fixture(),incomplete:true,energy:null}))
      .mockImplementationOnce(async()=>({...fixture(),energy:null}));
    const state=new SceneUsageState(read,vi.fn());
    state.connect(home);state.show(active);
    await vi.advanceTimersByTimeAsync(2_001);
    expect(read).toHaveBeenCalledTimes(2);
    expect(state.report?.dates[7]).toBe('2027-01-01');
    expect(state.report?.energy?.values).toEqual(Array(8).fill(null));
    expect(state.report?.water).toBeNull();
    await vi.advanceTimersByTimeAsync(900_000);
    expect(state.report?.energy?.average).toBeNull();
    await vi.advanceTimersByTimeAsync(900_000);
    expect(state.report?.energy).toBeNull();
    state.reset();
  });

  it('formats week and month detail ranges, anchor stepping, comparisons, and top-10 device rankings',()=>{
    expect(formatUsagePeriodRange('week','2026-12-18','2026-12-24','2026-12-25')).toBe('12月18日 - 12月24日');
    expect(formatUsagePeriodRange('week','2025-12-28','2026-01-03','2026-12-25')).toBe('2025年12月28日 - 2026年1月3日');
    expect(formatUsagePeriodRange('month','2026-12-01','2026-12-31','2026-12-25')).toBe('2026年12月');
    expect(shiftUsageAnchor('week','2026-12-25',-1,'2026-12-25')).toBe('2026-12-18');
    expect(shiftUsageAnchor('week','2026-12-25',1,'2026-12-25')).toBe('2026-12-25');
    expect(shiftUsageAnchor('month','2026-12-01',-1,'2026-12-25')).toBe('2026-11-01');
    expect(shiftUsageAnchor('month','2026-12-01',1,'2026-12-25')).toBe('2026-12-01');

    expect(formatUsageAmount(null)).toBe('—');
    expect(formatUsageAmount(-0)).toBe('0');
    expect(formatUsageAmount(0.004)).toBe('<0.01');
    expect(formatUsageAmount(13.534)).toBe('13.53');

    expect(usageDeltaSummary('energy','week',2.52)).toEqual({direction:'more',text:'较上周平均增加 2.52 kWh'});
    expect(usageDeltaSummary('water','month',-1.4)).toEqual({direction:'less',text:'较上月平均减少 1.4 L'});
    expect(usageDeltaSummary('energy','week',0.001)).toEqual({direction:'flat',text:'与上周平均持平'});
    expect(usageDeltaSummary('energy','week',null)).toBeNull();

    const rooms:Room[]=[{id:'r1',name:'主卧'},{id:'r2',name:'客厅'}];
    const devices:Device[]=Array.from({length:12},(_,i)=>({
      did:`d${i}`,
      model:'xiaomi.plug.04',
      name:`设备${i}`,
      roomId:i%2===0?'r1':'r2',
      roomName:'',
      online:true,
    }));
    const entries=devices.map((d,i)=>({did:d.did,total:i+1,days:7}));
    const ranked=rankUsageDevices(entries,devices,rooms,10);
    expect(ranked).toHaveLength(10);
    expect(ranked[0]).toMatchObject({did:'d11',total:12,ratio:1,roomName:'客厅'});
    expect(ranked[1]).toMatchObject({did:'d10',total:11,roomName:'主卧'});
    expect(ranked[9]).toMatchObject({did:'d2',total:3});
  });
});
