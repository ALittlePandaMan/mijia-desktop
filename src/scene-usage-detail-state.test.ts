import {expect,it,vi} from 'vitest';
import {UsageDetailState} from './scene-usage-detail-state';
import type {SceneUsageDetailReport,UsageDetailPeriod} from './scene-usage';

const scope={homeId:'a',generation:1};
function report(period:UsageDetailPeriod='week'):SceneUsageDetailReport {
  return {...scope,period,kind:'energy',startDate:'2026-01-01',endDate:'2026-01-07',
    anchorDate:'2026-01-07',hasPrevious:true,hasNext:false,source:'devices',dates:[],
    values:[],total:0,average:0,previousAverage:null,deltaAverage:null,devices:[],incomplete:false};
}
it('paints one loading state per period change, ignores late replies and reuses complete reports',async()=>{
  let finish!:(value:SceneUsageDetailReport)=>void;
  const first=new Promise<SceneUsageDetailReport>(resolve=>{finish=resolve;});
  const read=vi.fn().mockReturnValueOnce(first).mockResolvedValue(report('month'));
  const changed=vi.fn();
  const detail=new UsageDetailState(()=>scope,read,changed,vi.fn());
  detail.open('energy');
  detail.select('month');
  expect(changed).toHaveBeenCalledTimes(2);
  await Promise.resolve();
  finish(report());
  await first;
  expect(detail.current?.report?.period).toBe('month');
  expect(changed).toHaveBeenCalledTimes(3);
  detail.step(1);
  detail.close(false);
  detail.open('energy');
  detail.select('month');
  expect(read).toHaveBeenCalledTimes(3);
  expect(detail.current?.report?.total).toBe(0);
  detail.close(true);
  detail.open('energy');
  detail.select('month');
  expect(read).toHaveBeenCalledTimes(5);
});
it('drops stale failures on close or household change and never caches partial reports',async()=>{
  const read=vi.fn().mockResolvedValueOnce({...report(),incomplete:true}).mockRejectedValue({kind:'authExpired'});
  const failure=vi.fn();
  let current=scope;
  const detail=new UsageDetailState(()=>current,read,vi.fn(),failure);
  detail.open('energy');
  await Promise.resolve();
  detail.close(false);
  detail.open('energy');
  current={homeId:'b',generation:2};
  await Promise.resolve();
  detail.open('energy');
  detail.close(true);
  await Promise.resolve();
  expect(read).toHaveBeenCalledTimes(3);
  expect(failure).not.toHaveBeenCalled();
  expect(detail.current).toBeUndefined();
});
