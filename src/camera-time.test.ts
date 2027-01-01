import {describe,it,expect} from 'vitest';
import {cameraDate,cameraDayStart,cameraHour,cameraShiftDate,cameraOldestDate} from './camera-time';
const localSeconds=(y:number,m:number,d:number,h=0,min=0,s=0)=>new Date(y,m-1,d,h,min,s,0).getTime()/1000;
describe('camera local calendar matches native event ranges',()=>{
 it('changes date at local midnight rather than hardcoded UTC+8',()=>{
  expect(cameraDate(localSeconds(2026,11,5,23,59,59))).toBe('2026-11-05');
  expect(cameraDate(localSeconds(2026,11,6,0,0,0))).toBe('2026-11-06');
 });
 it('uses exact local day start across years',()=>{
  expect(cameraDayStart('2027-01-01')).toBe(localSeconds(2027,1,1,0,0,0));
  expect(cameraDate(cameraDayStart('2027-01-01')-1)).toBe('2026-12-31');
 });
 it('keeps leap-day navigation consistent across local calendar days',()=>{
  expect(cameraDate(cameraDayStart('2024-02-28')+12*3600+86400)).toBe('2024-02-29');
  expect(cameraDate(cameraDayStart('2024-02-29')+12*3600+86400)).toBe('2024-03-01');
 });
 it('groups album hours in the same local timezone as their date',()=>{
  expect(cameraHour(localSeconds(2026,11,6,0,30,0))).toBe(0);
  expect(cameraHour(localSeconds(2026,11,5,23,59,59))).toBe(23);
 });
});

it('limits both calendars to 31 local dates and respects shorter retention',()=>{
 const now=localSeconds(2026,11,1,23,30)*1000;
 expect(cameraOldestDate(null,now)).toBe('2026-10-02');
 expect(cameraOldestDate(localSeconds(2026,10,29),now)).toBe('2026-10-29');
 expect(cameraShiftDate('2026-11-01',-1)).toBe('2026-10-31');
 expect(cameraShiftDate('2026-03-08',1)).toBe('2026-03-09');
 expect(cameraDate(cameraDayStart(cameraShiftDate('2026-11-01',1))-1)).toBe('2026-11-01');
});
