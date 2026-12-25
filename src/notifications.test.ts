import {describe,expect,it} from 'vitest';
import {noticeLimitText,noticeDestination,noticeMatches,noticeList,validNoticeRule,type NoticeSignal} from './notifications';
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
  const house={id:'a',name:'公寓',devices:[{id:'d',name:'温湿度计 A',roomId:'1',room:'客厅',signals:[temp]}]};
  const list=noticeList({homes:[house],incomplete:false});
  for(const search of ['公寓',' 客厅','温度','a'])expect(noticeMatches(list,search)).toHaveLength(1);
  expect(noticeMatches(list,'门铃')).toHaveLength(0);
  expect(house.devices).toHaveLength(1);
  const empty={id:'light',name:'台灯',roomId:'1',room:'客厅',signals:[]};
  const mixed=noticeList({homes:[{...house,devices:[empty,...house.devices]}],incomplete:false});
  expect(noticeMatches(mixed,'').map(row=>row.device)).toEqual(house.devices);
  expect(noticeMatches(mixed,'台灯')).toEqual([]);
  expect(noticeMatches(noticeList({homes:[{...house,devices:[empty]}],incomplete:false}),'公寓')).toEqual([]);
 });
 it('groups rows and picker by pinyin and natural numbers, preserving device order and subscription scope',()=>{
  const names=['阳台','卧室10','厨房','未分配','卧室2','厨房'];
  const devices=names.map((room,i)=>({id:'d'+i,name:'传感器 '+i,roomId:room==='未分配'?'':room,room,signals:[temp]}));
  const shared={...devices[0],id:'shared',roomId:'@shared-devices',room:'共享设备'};
  const list=noticeList({homes:[{id:'h',name:'11楼',devices},{id:'s',name:'共享设备',devices:[shared]}],incomplete:false});
  expect(list.options.map(o=>o.label)).toEqual(['全屋','厨房','共享设备','卧室2','卧室10','阳台','未分配']);
  const rows=noticeMatches(list,'传感器');
  expect(rows.map(row=>row.device.id)).toEqual(['d2','d5','shared','d4','d1','d0','d3']);
  expect(rows[2].home.id).toBe('s');
  expect(devices.map(d=>d.room)).toEqual(names);
 });
 it('combines room IDs and search, including unassigned devices and rooms with identical names',()=>{
  const house={id:'a',name:'11楼',devices:['1','2','1','','3'].map((roomId,i)=>({
   id:'d'+i,name:'传感器 '+i,roomId,room:roomId?'卧室':'未分配',signals:i===4?[]:[temp]
  }))};
  const list=noticeList({homes:[house],incomplete:false}),rooms=list.options;
  expect(rooms.map(r=>r.label)).toEqual(['全屋','卧室','卧室 (2)','未分配']);
  expect(noticeMatches(list,'',rooms[0].value).map(row=>row.device.id)).toEqual(['d0','d2','d1','d3']);
  expect(noticeMatches(list,'温度',rooms[1].value)).toHaveLength(2);
  expect(noticeMatches(list,'传感器 1',rooms[1].value)).toHaveLength(0);
  expect(noticeMatches(list,'',rooms[2].value)[0].device.id).toBe('d1');
  expect(noticeMatches(list,'',rooms[3].value)[0].device.id).toBe('d3');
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
