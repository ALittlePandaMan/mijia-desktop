import {describe,it,expect} from 'vitest';
import {purifierReadings} from './purifier';
import type {Device,DevicePanel,Property} from './types';
describe('净水器详情读数',()=>{
 const device:Device={did:'purifier',name:'净水器',model:'xiaomi.waterpuri.lx40',online:true,roomId:'room',roomName:'厨房'};
 const tds:Property={siid:4,piid:2,name:'tds-out',description:'出水水质',format:'uint16',access:['read'],value:null,code:-704042011,lastReported:{value:19,updatedAt:1700000000,retrievedAt:1700000005}};
 const makePanel=(property:Property,service='tds-sensor'):DevicePanel=>({did:device.did,model:device.model,services:[
  {siid:property.siid,name:service,description:'',properties:[property],actions:[]},
 ]});
 it('shows the last report when the live request fails, and replaces it with a genuine live zero',()=>{
  expect(purifierReadings(device,makePanel(tds)).tdsReading).toEqual({value:19,source:'reported'});
  expect(purifierReadings(device,makePanel({...tds,code:0,value:0})).tdsReading).toEqual({value:0,source:'live'});
  expect(purifierReadings(device,makePanel(tds)).tds?.code).toBe(-704042011);
 });
 it('shows filter names and genuine zero, rejects invalid readings and preserves cloud provenance',()=>{
  const cartridge={...tds,name:'filter-life-level',unit:'percentage',value:0,code:0};
  const p=makePanel(cartridge,'filter');
  p.services[0].description='Composite Filter Service';
  p.services.push({...p.services[0],siid:5,description:'RO Filter Service',properties:[
   {...cartridge,siid:5,value:null,code:-1,lastReported:{value:56,updatedAt:1700000000,retrievedAt:1700000005},recentObservation:{value:82,expiresAt:Date.now()+30000}},
  ]});
  expect(purifierReadings(device,p).filters).toEqual([
   {siid:4,name:'复合滤芯',percent:0,source:'live'},{siid:5,name:'RO滤芯',percent:56,source:'reported'},
  ]);
  p.services[0].properties[0].value=101;
  expect(purifierReadings(device,p).filters[0].percent).toBeUndefined();
  expect(purifierReadings({...device,online:false},p).filters.every(f=>f.percent===undefined)).toBe(true);
 });
 it('accepts the verified purifier service variant and rejects missing, ambiguous and foreign readings',()=>{
  expect(purifierReadings(device,makePanel(tds,'water-purifier')).tdsReading.value).toBe(19);
  const p=makePanel(tds);
  p.services.push({...p.services[0],siid:5,properties:[{...tds,siid:5}]});
  expect(purifierReadings(device,p).tds).toBeUndefined();
  expect(purifierReadings(device,{...makePanel(tds),did:'different'}).tdsReading.source).toBe('missing');
  expect(purifierReadings(device,makePanel({...tds,code:0,value:10000})).tdsReading.source).toBe('missing');
 });
});
