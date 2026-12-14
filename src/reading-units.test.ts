import {correctedReading,readingCorrection} from './reading-units';
import rules from './reading-units.json';
import {fridgeOverviewValue} from './fridge-spec';
import {expect,it} from 'vitest';
import fixtures from '../src-tauri/src/fixtures/regression/reading-cases.json';
import {validReading,deviceUnit,durationMinutes} from './reading-units';
import {brightnessPercent} from './ui-kit/controls/brightness-value';
import {latestEnvironment,environmentHours} from './home-scenes';
import {historyLines,historyExtremes} from './history';
import type {Property,DevicePanel,SensorHistory} from './types';

const prop:Property={siid:2,piid:1,description:'',name:'temperature',format:'float',unit:'celsius',access:['read'],code:0,value:-4};

it.each(fixtures as [string,string,string,number,string,boolean,number?][])(
  'matches the native reading contract for %s in %s (%s, %s)', (name,unit,format,value,symbol,valid,minutes)=>{
    const p={...prop,name,unit,format,value};
    expect(deviceUnit(unit)).toBe(symbol);
    expect(validReading(p,value)).toBe(valid);
    if(minutes!==undefined)expect(Math.ceil(durationMinutes(p,value)!)).toBe(minutes);
  });

it('does not reinterpret a bad reading, ambiguous address, wrong unit or projected value as a sample',()=>{
  const panel:DevicePanel={did:'local',model:'fixture',services:[{siid:2,name:'temperature-humidity-sensor',description:'',actions:[],properties:[prop]}]};
  expect(latestEnvironment(panel,'temperature')).toBe(-4);
  const fields=panel.services[0].properties;
  for(const item of [{unit:'fahrenheit'},{pending:'sending' as const},{unit:''},{siid:3},{value:NaN},{value:'1'},{valueRange:[0,10,1] as [number,number,number]},{unsupportedReason:'invalid'}]){
    fields[0]={...prop,...item};
    expect(latestEnvironment(panel,'temperature')).toBeNull();
  }
  fields.splice(0,1,prop,{...prop,piid:2});
  expect(latestEnvironment(panel,'temperature')).toBeNull();
});

it('uses the verified bucket once and separates missing hours from the measured curve',()=>{
  const history={start:0,end:4*3600,channels:[{name:'temperature',unit:'℃',points:[
    {time:1,gateway:true,bucketTime:3600,low:-1,high:1},
    {time:10801,gateway:false,bucketTime:10800,low:3,high:5},
  ]}]} as SensorHistory;
  const hours=environmentHours(history,'temperature');
  expect(hours.map(h=>[h.time/3600000,h.value,h.carried])).toEqual([[1,0,false],[2,0,true],[3,4,false],[4,4,true]]);
  const lines=historyLines([0,0,4,5,5,6],[false,true,false,false,true,false]);
  expect(lines.measured).toEqual([0,null,4,5,null,6]);
  expect(lines.dashed).toEqual([[0,0,4,null,null,null],[null,null,null,5,5,6]]);
  expect(historyExtremes([{time:1,origin:'carried',low:-90,high:88},{time:2,origin:'measured',low:0,high:1}]))
    .toEqual({min:0,max:1,count:1});
});

it('does not stretch ordinary percent ranges or erase a real zero',()=>{
  expect(brightnessPercent(0,0,100)).toBe(0);
  expect(brightnessPercent(50,50,100)).toBe(50);
  expect(brightnessPercent(0,0,255)).toBe(0);
  expect(brightnessPercent(254,1,254)).toBe(100);
  expect(brightnessPercent(128,1,254)).toBe(51);
});

it('does not fill a missing refrigerator setpoint with the measured temperature',()=>{
  const target={...prop,name:'target-temperature',value:0};
  expect(fridgeOverviewValue({target,temperature:prop})).toBe(0);
  expect(fridgeOverviewValue({target:{...target,code:-1},temperature:prop})).toBeUndefined();
  expect(fridgeOverviewValue({temperature:prop})).toBe(-4);
  expect(fridgeOverviewValue({temperature:{...prop,unit:'ppm'}})).toBeUndefined();
});

it('applies published corrections to exact, unique read-only readings without changing the baseline',()=>{
  for(const r of rules.overrides)for(const specType of r.specs){
    const p={...prop,siid:r.siid,piid:r.piid,name:r.name,unit:r.unit,format:r.format,value:100};
    const service={siid:r.siid,name:r.service,description:'',properties:[p],actions:[]};
    const panel={did:'offline',model:r.model,specType,services:[service]};
    expect(readingCorrection(panel,p)).toEqual(r);
    expect(correctedReading(p,0,r)).toBe(r.symbol?0:undefined);
    expect(correctedReading(p,100,r)).toBe(r.symbol==='%'?83:r.symbol==='μg/m³'?600:r.symbol?100:undefined);
    expect(p.value).toBe(100);
    if(r.symbol==='%') expect(correctedReading(p,128,r)).toBeUndefined();
    expect(readingCorrection({...panel,specType:specType+'-changed'},p)).toBeUndefined();
    expect(readingCorrection({...panel,services:[service,service]},p)).toBeUndefined();
    expect(readingCorrection(panel,{...p,access:['read','write']})).toBeUndefined();
  }
});
