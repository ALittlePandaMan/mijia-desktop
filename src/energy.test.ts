import {expect,it} from 'vitest';
import {climateMeter,energySupported,outletPowerDivisor} from './energy';
import {powerReading} from './ui/energy-page';
import type {Device,DevicePanel} from './types';
it('verified adapters and standard unit aliases expose the same statistics capability',()=>{
 const device:Device={did:'a',model:'cuco.plug.cp2',name:'outlet',online:true,roomId:'r',roomName:'room'};
 const prop={siid:11,piid:1,name:'power-consumption',description:'energy',format:'float',access:['read'],unit:'kilowatt-hour'};
 const panel:DevicePanel={did:'a',model:device.model,specType:'urn:miot-spec-v2:device:outlet:0000A002:vendor:1',services:[{siid:11,name:'power-consumption',description:'energy',actions:[],properties:[prop,{...prop,piid:2,name:'electric-power',unit:'watt'}]}]};
 for(const model of ['cuco.plug.cp1m','cuco.plug.cp1md','cuco.plug.cp2','cuco.plug.cp2d','cuco.plug.v3','zimi.plug.zncz01','chuangmi.plug.212a01','qmi.plug.psv3']){
  const next=structuredClone(panel);next.model=model;next.services[0].properties[0].unit=null;
  expect(energySupported({...device,model},next)).toBe(true);
 }
 for(const unit of ['kWh','kilowatt-hour','Wh','watt-hour',null,'unknown']){
  const next=structuredClone(panel);next.model='xiaomi.plug.04';next.services[0].properties[0].unit=unit;
  expect(energySupported({...device,model:next.model},next)).toBe(unit!==null&&unit!=='unknown');
 }
 expect(energySupported({...device,did:'other'},panel)).toBe(false);
 expect(energySupported({...device,controlServiceId:2},panel)).toBe(false);
 expect(energySupported(device,{...panel,unsupportedReason:'no permission'})).toBe(false);
});
it('scales vendor power separately, preserves zero, and never treats invalid readings as power',()=>{
 const prop={siid:3,piid:2,name:'electric-power',description:'power',format:'float',access:['read'],unit:'watt',code:0,value:123};
 const panel:DevicePanel={did:'a',model:'cuco.plug.cp2',services:[{siid:3,name:'power-consumption',description:'',actions:[],properties:[prop]}]};
 expect(powerReading(panel).value).toBe(12.3);
 expect(outletPowerDivisor('cuco.plug.cp2d')).toBe(1);
 expect(powerReading({...panel,model:'zimi.plug.zncz01'}).value).toBe(1.23);
 prop.value=0;expect(powerReading(panel).value).toBe(0);
 prop.value=-1;expect(powerReading(panel).value).toBeNull();
 prop.value=NaN;expect(powerReading(panel).value).toBeNull();
 prop.value=123;prop.unit='unknown';expect(powerReading(panel).value).toBeNull();
});
it('acpartner legacy statistics require the real climate type and watt capability, without inventing a counter',()=>{
 const d:Device={did:'a',model:'lumi.acpartner.mcn02',name:'空调插座',online:true,roomId:'r',roomName:'房间'};
 const p:DevicePanel={did:d.did,model:d.model,specType:'urn:miot-spec-v2:device:air-conditioner:0000A004:lumi-mcn02:1',services:[{siid:5,name:'power-consumption',description:'',actions:[],properties:[{siid:5,piid:1,name:'electric-power',description:'',format:'float',unit:'watt',access:['read'],value:564,code:0}]}]};
 expect(energySupported(d,p)).toBe(true);expect(powerReading(p).value).toBe(564);
 expect(energySupported({...d,model:'other.acpartner'},p)).toBe(false);expect(energySupported(d,{...p,specType:'urn:miot-spec-v2:device:camera:fixture'})).toBe(false);
 expect(climateMeter(d,p)).toBe(true);
 const plain = {...d,model:'other.airc'};
 expect(climateMeter(plain,{...p,model:plain.model})).toBe(true);
 const consumption={...p.services[0].properties[0],name:'power-consumption',unit:'kWh',value:14};
 const meter={...p,model:plain.model,services:[{...p.services[0],properties:[consumption]}]};
 expect(climateMeter(plain,meter)).toBe(true);
 expect(energySupported(plain,meter)).toBe(false);
 expect(climateMeter(plain,{...meter,services:[{...meter.services[0],properties:[{...consumption,unit:undefined}]}]})).toBe(false);
 const partner = {...p,model:plain.model,specType:'urn:miot-spec-v2:device:air-condition-outlet:fixture'};
 expect(climateMeter(plain,partner)).toBe(true);
 expect(energySupported(plain,partner)).toBe(false);
 expect(climateMeter(plain,{...partner,services:[...partner.services,...partner.services]})).toBe(false);
});
