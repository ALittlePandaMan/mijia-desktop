import {describe,expect,it} from 'vitest';
import {noticeLimitText,noticeDestination,noticeMatches,validNoticeRule,type NoticeSignal} from './notifications';
const temp:NoticeSignal={id:'2.1.limit',label:'温度',unit:'°C',range:[-20,60],low:null,high:null,source:'miot-property'};
const rule={home:'a',device:'d',event:temp.id,low:null,high:null};
describe('device notifications',()=>{
 it('renders zero and finite limits but never persists a non-finite draft',()=>{
  for(const value of [null,NaN,Infinity,-Infinity])expect(noticeLimitText(value)).toBe('');
  for(const value of [0,0.03,-1])expect(noticeLimitText(value)).toBe(String(value));
  for(const low of [NaN,Infinity,-Infinity])expect(validNoticeRule(temp,{...rule,low,high:33})).toBe(false);
  expect(validNoticeRule({...temp,range:[0,100],low:15},{...rule,low:101})).toBe(false);
 });
 it('keeps lower and upper bounds independent, including a zero limit',()=>{
  for(const [low,high] of [[null,0],[0,null],[-1,32]] as const)
   expect(validNoticeRule(temp,{...rule,low,high})).toBe(true);
  for(const [low,high] of [[null,null],[0,0],[22,21],[-21,20],[0,61],[NaN,null]] as const)
   expect(validNoticeRule(temp,{...rule,low,high})).toBe(false);
  for(const low of [10,15]){
   expect(validNoticeRule({...temp,low},{...rule,low})).toBe(true);
   expect(validNoticeRule({...temp,low},{...rule,low,high:55})).toBe(false);
  }
 });
 it('filters by household, room, label or device without dropping saved devices',()=>{
  const house={id:'a',name:'公寓',devices:[{id:'d',name:'温湿度计 A',room:'客厅',signals:[temp]}]};
  for(const search of ['公寓',' 客厅','温度','a'])expect(noticeMatches(house,search)).toHaveLength(1);
  expect(noticeMatches(house,'门铃')).toHaveLength(0);
  expect(house.devices).toHaveLength(1);
  const empty={id:'light',name:'台灯',room:'客厅',signals:[]};
  const mixed={...house,devices:[empty,...house.devices]};
  expect(noticeMatches(mixed,'')).toEqual(house.devices);
  expect(noticeMatches(mixed,'台灯')).toEqual([]);
  expect(noticeMatches({...house,devices:[empty]},'公寓')).toEqual([]);
 });
 it('routes only a validated activation, including cross-home cameras with no autoplay',()=>{
  const action={homeId:'b',did:'camera',shared:false};
  expect(noticeDestination(action,['a','b'],'a')).toEqual({homeId:'b',did:'camera',paused:true});
  expect(noticeDestination({...action,shared:true},['a'],'a')?.homeId).toBe('a');
  expect(noticeDestination(action,['a'],'a')).toBeUndefined();
  expect(noticeDestination({home:true},['a'])).toBeUndefined();
  expect(noticeDestination(null,['a'])).toBeUndefined();
 });
});
