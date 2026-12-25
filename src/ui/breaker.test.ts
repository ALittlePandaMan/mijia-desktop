import {it,expect} from 'vitest';
import {breakerReadings} from './breaker';
import type {Device,DevicePanel} from '../types';

it('only shows live breaker readings with known units and verified alerts',()=>{
 const device={model:'fiser.valve.bhq2p',did:'test',online:true,specType:'urn:miot-spec-v2:device:electronic-valve:0000A0A7:fiser-bhq2p:1'} as Device;
 const panel={...device,services:[{siid:3,properties:[
  {siid:3,piid:3,name:'electric-power',unit:'watt',value:0,valueRange:[0,99999,1],access:['read'],code:0},
  {siid:3,piid:2,name:'electric-current',unit:'mA',value:10,valueRange:[0,99999,1],access:['read'],code:0},
 ]},{siid:5,properties:[{siid:5,piid:47,name:'alert',value:2,code:0,access:['read'],valueList:[{value:2,description:'Overcurrent Alarm'}]}]}]} as unknown as DevicePanel;
 expect(breakerReadings(device,panel).map(r=>r.value)).toEqual([null,0,null,null,null,null,'过流报警']);
 expect(breakerReadings({...device,online:false},panel).every(r=>r.value===null)).toBe(true);
});
