import outlets from '../src-tauri/src/fixtures/outlet-power-models.json';
import {meterBindings,meterValue,hasMeter,statisticsProperty,energySupported} from './energy';
import fan1x from './fixtures/fan-1x-specs.json';
import {fanDetailBindings} from './environment-controls';
import { describe, expect, it } from 'vitest';
import fridge from '../src-tauri/src/fixtures/compatibility/fridge--viomi.fridge.b1.json';
import controlPanel from '../src-tauri/src/fixtures/compatibility/control-panel--xiaomi.controller.oh10p.json';
import thermometer from '../src-tauri/src/fixtures/compatibility/temperature-humidity-sensor--xiaomi.sensor_ht.minigl.json';
import airer from '../src-tauri/src/fixtures/compatibility/airer--dooya.airer.2m.json';
import airerTarget from '../src-tauri/src/fixtures/compatibility/airer--hyd.airer.1s1.json';
import washer from '../src-tauri/src/fixtures/compatibility/washer--viomi.washer.s1.json';
import purifier from '../src-tauri/src/fixtures/compatibility/water-purifier--bj352.waterpuri.k10.json';
import dispenser from '../src-tauri/src/fixtures/compatibility/water-dispenser--yunmi.plmachine.mg2.json';
import router from '../src-tauri/src/fixtures/compatibility/router--isa.router.mr01hl.json';
import roller from '../src-tauri/src/fixtures/compatibility/roller-shutter--shuse.roller.sr01.json';
import doorbell from '../src-tauri/src/fixtures/compatibility/video-doorbell--chuangmi.cateye.ipc018.json';
import freshAir from '../src-tauri/src/fixtures/compatibility/air-fresh--zhimi.airfresh.va2.json';
import observed from './fixtures/daily-remaining-panels.json';
import silen from '../src-tauri/src/fixtures/catalog/air-fryer--silen.fryer.sck505.json';
import whp from '../src-tauri/src/fixtures/catalog/washer--whp.washer.wgf80870bi.json';
import {cookingPanel,cookingCommandAllowed} from './cooking';
import {propertyShapeReason,resolveComponentProperty} from './ui-schema';
import mainAndFreshFan from '../src-tauri/src/fixtures/expansion/xiaomi.airc.1r04r1.json';
import {climateBindings} from './panel-layout';
import {kitchenFanBindings} from './kitchen-controls';
import publishedAc from '../src-tauri/src/fixtures/compatibility/air-conditioner--viomi.airc.m1.json';
import { capabilityBinding, capabilityCategory, capabilityProperties, capabilityProperty, hasCapabilityCategory, resolveDeviceCapabilities } from './device-capabilities';
import type { DevicePanel, Json } from './types';

interface RawInstance {
  type: string;
  services: { iid: number; type: string; description: string;
    properties?: { iid: number; type: string; description: string; format: string; access?: string[]; unit?: string; 'value-list'?: {value: Json; description: string}[]; 'value-range'?: number[] }[];
    actions?: { iid: number; type: string; description: string; in?: number[]; out?: number[] }[] }[];
}
/** Test-only projection of the untouched published descriptor, with no invented
 * current values. The backend separately parses the same real raw fixtures. */
function published(raw: unknown, model: string): DevicePanel {
  const data = raw as RawInstance;
  return { did: 'public-model-fixture', model, specType: data.type, services: data.services.map(service => ({
    siid: service.iid, name: service.type.split(':')[3], description: service.description,
    properties: (service.properties ?? []).map(property => ({ siid: service.iid, piid: property.iid,
      name: property.type.split(':')[3], description: property.description, format: property.format,
      access: property.access ?? [], unit: property.unit, valueList: property['value-list'], valueRange: property['value-range'] })),
    actions: (service.actions ?? []).map(action => ({ siid: service.iid, aiid: action.iid,
      name: action.type.split(':')[3], description: action.description, in: action.in ?? [], out: action.out ?? [] })),
  })) };
}

describe('public daily capability resolution, independent of brand', () => {
  it('uses the same unit, address and raw-value checks across the published outlet matrix',()=>{
    expect(outlets).toHaveLength(183);
    let metered=0;
    for(const row of outlets){
      const panel=published(row.instance,row.model);
      const device={did:panel.did,model:panel.model,online:true,name:'outlet',roomId:'r',roomName:'r'};
      const meters=meterBindings(panel);
      if(hasMeter(device,panel))metered++;
      expect(hasMeter({...device,controlServiceId:2},panel)).toBe(false);
      expect(hasMeter({...device,did:'other'},panel)).toBe(false);
      expect(hasMeter({...device,specType:'urn:miot-spec-v2:device:outlet:other'},panel)).toBe(false);
      for(const binding of meters){
        expect(binding.property.access).not.toContain('write');
        expect(meterValue(binding,-1)).toBeNull();
        expect(meterValue(binding,'123')).toBeNull();
        expect(meterValue(binding,Infinity)).toBeNull();
      }
      if (energySupported(device,panel)) expect(statisticsProperty(panel)?.access).toContain('read');
      if (row.model==='xiaomi.plug.04') {
        expect(meters.map(b=>[b.property.siid,b.property.piid])).toEqual([[11,2]]);
        expect(energySupported(device,panel)).toBe(true);
      }
      if(row.model==='cuco.plug.cp5prd')expect(meters.some(b=>b.kind==='power')).toBe(false);
      if(row.model==='chuangmi.plug.212a01'){
        const watts=meters.find(b=>b.kind==='power')!;
        expect(meterValue(watts,1600)).toBe(16);
        expect(meterValue(watts,0)).toBe(0);
        expect(meterValue(watts,6553501)).toBeNull();
        // Conflicting published scales on the raw counter. The independent daily statistic remains valid.
        expect(meters.some(b=>b.kind==='energy')).toBe(false);
        expect(energySupported(device,panel)).toBe(true);
        expect(meterValue(meters.find(b=>b.kind==='current')!,70)).toBe(.07);
        for(const version of [1,2,3]){
          const specType=panel.specType!.replace(/:3$/,':'+version);
          expect(meterBindings({...panel,specType}).find(b=>b.kind==='power')?.divisor).toBe(100);
        }
        watts.property.piid=99;
        expect(meterBindings(panel).some(b=>b.kind==='power')).toBe(false);
      }
      const power=meters.find(b=>b.kind==='power');
      const rules:Record<string,number>={'cuco.plug.cp1m':10,'cuco.plug.cp2':10,'cuco.plug.cp1md':1,'zimi.plug.zncz01':100};
      if(rules[row.model])expect(power?.divisor).toBe(rules[row.model]);
    }
    expect(metered).toBeGreaterThan(30);
  });

  it.each(fan1x)('binds fan 1X power, swing, mode and gear by address on $type',raw=>{
    const p5c=raw.type.includes('-p5c:');
    const panel=published(raw,p5c?'dmaker.fan.p5c':'dmaker.fan.p5');
    const device={did:panel.did,model:panel.model,online:true,name:'1X',roomId:'r',roomName:'r'};
    const {on,gear,horizontal,mode}=fanDetailBindings(device,panel);
    expect([on,gear,horizontal,mode].map(p=>[p?.siid,p?.piid])).toEqual([[2,1],[2,p5c?2:4],[2,p5c?4:2],[2,3]]);
    expect(mode?.valueList?.find(item=>item.description==='Natural Wind')?.value).toBe(p5c?1:0);
    expect(gear?.valueList?.map(item=>item.value)).toEqual([1,2,3,4]);
  });
  it('uses the published fryer input order with live settings, never guesses values or bypasses faults',()=>{
    const panel=published(silen,'silen.fryer.sck505'),service=panel.services.find(s=>s.name==='air-fryer')!;
    const values:Record<number,Json>={1:0,2:0,3:15,4:180,5:true,6:0};
    for(const p of service.properties)Object.assign(p,{code:0,value:values[p.piid]});
    const start=()=>{const state=cookingPanel(panel)!;return state.start(state.modes[0].value);};
    const action=service.actions.find(a=>a.name==='start-cook')!;
    expect(resolveDeviceCapabilities(panel).actions.map(a=>a.name)).toContain('start-cook');
    const command=start()!;
    expect(command?.inputs).toEqual([15,180]);
    expect(cookingCommandAllowed(panel,command)).toBe(true);
    action.in=[4,3];
    expect(start()?.inputs).toEqual([180,15]);
    expect(cookingCommandAllowed(panel,command)).toBe(false);
    const fault=service.properties.find(p=>p.piid===2)!;
    fault.value=1;expect(start()).toBeUndefined();fault.value=0;
    const time=service.properties.find(p=>p.piid===3)!;
    time.code=-1;expect(start()).toBeUndefined();time.code=0;
    for(const invalid of [[3,3],[3,99],[3,5]]){
      action.in=invalid;
      expect(start()).toBeUndefined();
      expect(resolveDeviceCapabilities(panel).actions.map(a=>a.name)).not.toContain('start-cook');
    }
  });
  it('keeps a washer resume binding for the published Pause spelling only with the state and fault checks',()=>{
    const panel=published(whp,'whp.washer.wgf80870bi');
    const actions=()=>resolveDeviceCapabilities(panel).actions.map(a=>a.name);
    expect(actions()).toContain('start-wash');
    const service=panel.services.find(s=>s.name==='washer')!;
    const status=service.properties.find(p=>p.name==='status')!;
    status.valueList=status.valueList!.filter(v=>v.description!=='Pause');
    expect(actions()).not.toContain('start-wash');
    expect(actions()).toContain('pause');
    service.properties=service.properties.filter(p=>p.name!=='fault');
    expect(actions()).not.toContain('pause');
  });
  it('never accepts an ambiguous owner or a choice/range outside the declared wire format',()=>{
    const panel=published(publishedAc,'viomi.airc.m1');
    const s=panel.services.find(s=>s.name==='air-conditioner')!,mode=s.properties.find(p=>p.name==='mode')!;
    mode.format='uint8';
    for(const value of [-1,1.25,256,Number.MAX_VALUE]){
      mode.valueList=[{value:0,description:'Cool'},{value,description:'Heat'}];
      expect(propertyShapeReason(mode)).toBeTruthy();
      expect(resolveDeviceCapabilities(panel).properties.find(b=>b.role==='air-conditioner.mode')?.kind).toBe('reading');
      expect(propertyShapeReason({...mode,valueList:null,valueRange:[0,value,1]})).toBeTruthy();
    }
    panel.services.push({...s,properties:[]});
    expect(resolveComponentProperty(panel,mode)).toBeUndefined();
  });
  it('maps a hood speed alias once, without using an unrelated fan or stove channel',()=>{
    const device={did:'fixture',model:'fixture.hood',online:true,roomId:'',roomName:'',name:'样例'},
      speed={name:'fan-speed',siid:7,piid:15,format:'uint8',valueRange:[1,5,1],description:'Speed',access:['read','write']};
    const panel:DevicePanel={...device,specType:'urn:miot-spec-v2:device:hood:0000:fixture:1',services:[
      {siid:3,name:'hood',description:'',properties:[],actions:[]},
      {siid:7,name:'fan-control',description:'',properties:[speed],actions:[]},
      {siid:8,name:'other',description:'',properties:[{...speed,siid:8}],actions:[]},
    ]};
    expect(kitchenFanBindings(device,panel,'hood').speed).toBe(speed);
    expect(resolveDeviceCapabilities(panel).properties.map(b=>b.role)).toEqual(['fan-control.fan-speed']);
    expect(kitchenFanBindings({...device,controlServiceId:3},panel,'hood').speed).toBeUndefined();
    expect(kitchenFanBindings(device,panel,'integrated-stove').speed).toBeUndefined();
    panel.services[1].properties.push({...speed,piid:17,name:'wind-speed'});
    expect(resolveDeviceCapabilities(panel).properties).toHaveLength(0);
    expect(kitchenFanBindings(device,panel,'hood').speed).toBeUndefined();
  });
  it('uses the main air conditioner fan, never the independent fresh-air fan',()=>{
    const panel=published(mainAndFreshFan,'xiaomi.airc.1r04r1');
    expect(climateBindings(panel)).toMatchObject({horizontal:{siid:3,piid:3},vertical:{siid:3,piid:4}});
    panel.services=panel.services.filter(service=>service.siid!==3);
    expect(climateBindings(panel)?.horizontal).toBeUndefined();
    expect(climateBindings(panel)?.vertical).toBeUndefined();
  });
  it('keeps actual high-numbered switch service identifiers and hides smart configurations', () => {
    const panel = published(controlPanel, 'xiaomi.controller.oh10p'), caps = resolveDeviceCapabilities(panel);
    expect(caps.category).toBe('switch');
    expect(caps.properties.map(binding => [binding.siid, binding.piid, binding.name])).toEqual([[10, 1, 'on'], [11, 1, 'on'], [12, 1, 'on']]);
    expect(caps.actions).toEqual([]);
    expect(capabilityProperty(panel, 'switch.on')).toBeUndefined();
    expect(capabilityProperties(panel, 'switch.on')).toHaveLength(3);
  });
  it('binds the real minigl thermometer 1001/1002 properties without assuming 1/2', () => {
    const panel = published(thermometer, 'xiaomi.sensor_ht.minigl');
    expect(capabilityProperty(panel, 'temperature-humidity-sensor.temperature')?.piid).toBe(1001);
    expect(capabilityProperty(panel, 'temperature-humidity-sensor.relative-humidity')?.piid).toBe(1002);
    expect(resolveDeviceCapabilities(panel).properties.every(binding => binding.kind === 'reading')).toBe(true);
  });
  it('keeps both fridge chambers and never guesses a first temperature channel', () => {
    const panel = published(fridge, 'viomi.fridge.b1');
    expect(capabilityProperties(panel, 'fridge-chamber.target-temperature').map(property => [property.siid, property.piid])).toEqual([[3, 2], [4, 2]]);
    expect(capabilityProperty(panel, 'fridge-chamber.target-temperature')).toBeUndefined();
    expect(resolveDeviceCapabilities(panel).properties.some(binding => binding.service === 'fridge-factory')).toBe(false);
  });
  it('retains actual airer lights, explains write-only movement, and omits missing target-position', () => {
    const panel = published(airer, 'dooya.airer.2m'), caps = resolveDeviceCapabilities(panel);
    expect(caps.properties.find(binding => binding.role === 'light.on')).toMatchObject({siid:3,piid:1,kind:'power'});
    expect(caps.properties.find(binding=>binding.name==='motor-control')?.kind).toBe('command');
    expect(caps.properties.some(binding=>binding.name==='target-position')).toBe(false);
    const missing=structuredClone(panel);missing.services.forEach(s=>s.properties=s.properties.filter(p=>p.name!=='status'&&p.name!=='current-position'));
    expect(resolveDeviceCapabilities(missing).properties.some(b=>b.name==='motor-control')).toBe(false);
    const target = resolveDeviceCapabilities(published(airerTarget, 'hyd.airer.1s1'));
    expect(target.properties.find(binding => binding.role === 'airer.target-position')).toMatchObject({siid:2,piid:6,kind:'range'});
    expect(target.properties.some(binding => binding.service === 'set-night-light' && binding.name === 'set-position')).toBe(false);
  });
  it('keeps washer power, lock and current state without inventing programs or start commands', () => {
    const caps = resolveDeviceCapabilities(published(washer, 'viomi.washer.s1'));
    expect(caps.properties.some(binding => binding.role === 'washer.on')).toBe(true);
    expect(caps.properties.some(binding => binding.role === 'physical-controls-locked.physical-controls-locked')).toBe(true);
    expect(caps.properties.some(binding => binding.name === 'mode' || binding.name === 'target-water-level')).toBe(false);
    expect(caps.actions.every(a=>['start-wash','pause','stop-washing'].includes(a.name))).toBe(true);
    expect(caps.privateFeatures.map(feature => feature.feature)).toContain('washer-program');
  });
  it('keeps independent filter readings and only genuinely supplied water settings', () => {
    const caps = resolveDeviceCapabilities(published(purifier, 'bj352.waterpuri.k10'));
    expect(caps.properties.filter(binding => binding.name === 'filter-life-level').map(binding => binding.siid)).toEqual([3,5]);
    expect(caps.properties.some(binding => binding.name === 'on')).toBe(false);
    const water = resolveDeviceCapabilities(published(dispenser, 'yunmi.plmachine.mg2'));
    expect(water.properties.find(binding => binding.name === 'target-temperature')).toMatchObject({siid:2,piid:6,kind:'range',unit:'celsius'});
    expect(water.privateFeatures.some(feature => feature.feature === 'cup-volume')).toBe(true);
  });
  it('does not infer private router network operations or expose Wi-Fi passwords as generic properties', () => {
    const caps = resolveDeviceCapabilities(published(router, 'isa.router.mr01hl'));
    expect(caps.properties.every(binding => binding.kind === 'reading')).toBe(true);
    expect(caps.actions).toEqual([]);
    expect(caps.privateFeatures.some(feature => feature.feature === 'router-network')).toBe(true);
  });
  it('requires a genuine primary service rather than trusting a category name', () => {
    const caps = resolveDeviceCapabilities(published(roller, 'shuse.roller.sr01'));
    expect(caps.category).toBe('curtain'); expect(caps.profile).toBe('none');
    expect(caps.properties).toEqual([]); expect(caps.actions).toEqual([]);
  });
  it('keeps doorbell battery reading without inventing video controls', () => {
    const caps = resolveDeviceCapabilities(published(doorbell, 'chuangmi.cateye.ipc018'));
    expect(caps.properties.every(binding => binding.kind === 'reading')).toBe(true);
    expect(caps.properties.some(binding => binding.name === 'battery-level')).toBe(true);
    expect(caps.actions).toEqual([]);
  });
  it('normalizes the published fresh-air category without opening indicator or screen settings', () => {
    const caps = resolveDeviceCapabilities(published(freshAir, 'zhimi.airfresh.va2'));
    expect(caps.category).toBe('fresh-air');
    expect(caps.properties.some(binding => binding.service === 'air-fresh' && binding.name === 'on')).toBe(true);
    expect(caps.properties.some(binding => ['screen','indicator-light'].includes(binding.service))).toBe(false);
  });
  it('rejects missing units, invalid formats, ambiguous IDs, and unsupported bindings', () => {
    const panel = published(thermometer, 'xiaomi.sensor_ht.minigl'), property = capabilityProperty(panel, 'temperature-humidity-sensor.temperature')!;
    delete property.unit; expect(capabilityProperty(panel, 'temperature-humidity-sensor.temperature')).toBeUndefined();
    property.unit = 'celsius'; property.format = 'string'; expect(capabilityProperty(panel, 'temperature-humidity-sensor.temperature')).toBeUndefined();
    property.format = 'float'; property.unsupportedReason = 'unverified'; expect(capabilityProperty(panel, 'temperature-humidity-sensor.temperature')).toBeUndefined();
    delete property.unsupportedReason;
    panel.services[0].properties.push({...property});
    expect(capabilityProperty(panel, 'temperature-humidity-sensor.temperature')).toBeUndefined();
  });
  it('does not bind an arbitrary renamed property from a mismatched service', () => {
    const panel = published(fridge, 'viomi.fridge.b1'), caps = resolveDeviceCapabilities(panel), binding = caps.properties.find(binding => binding.name === 'target-temperature')!;
    expect(capabilityBinding(panel, binding)?.siid).toBe(3);
    expect(capabilityBinding(panel, {...binding, service:'freezer'})).toBeUndefined();
    expect(capabilityBinding(panel, {...binding, piid:999})).toBeUndefined();
    expect(resolveDeviceCapabilities({...panel, unsupportedReason:'权限不足'}).profile).toBe('none');
  });
  it('returns no guessed category for invalid or non-device URNs', () => {
    for (const type of ['fan', 'urn:miot-spec-v2:property:fan:0000', 'urn:other:device:fan:0000']) expect(capabilityCategory(type)).toBeUndefined();
  });
  it('keeps observed ceiling fan swing and published AC fan-control bindings', () => {
    const panel = structuredClone(observed.models.find(panel => panel.model === 'yeelink.ven_fan.vf3')) as DevicePanel;
    const caps = resolveDeviceCapabilities(panel);
    expect(caps.properties.some(binding => binding.service === 'ceiling-fan' && binding.name === 'vertical-swing')).toBe(true);
    expect(caps.properties.some(binding => binding.service === 'light' && binding.name === 'brightness')).toBe(true);
    const ac = published(publishedAc, 'viomi.airc.m1'), actual = ac.services.find(service => service.name === 'fan-control')?.properties.find(property => property.name === 'fan-level');
    expect(actual).toBeDefined();
    expect(resolveDeviceCapabilities(ac).properties.some(binding => binding.siid === actual!.siid && binding.piid === actual!.piid)).toBe(true);
  });
  it('recognizes only supported category policy keys and their explicit aliases', () => {
    for (const category of ['relay','control-panel','air-fresh','ceiling-fan','ir-remote-control']) expect(hasCapabilityCategory(category)).toBe(true);
    for (const category of ['unknown', 'toString', 'constructor', '__proto__', undefined, null]) expect(hasCapabilityCategory(category)).toBe(false);
    const panel = published(fridge, 'viomi.fridge.b1');
    panel.services.push({...panel.services[0],siid:999,name:'constructor',properties:panel.services[0].properties.map(property=>({...property,siid:999}))});
    expect(()=>resolveDeviceCapabilities(panel)).not.toThrow();
    expect(resolveDeviceCapabilities({...panel,specType:'urn:miot-spec-v2:device:constructor:0000:x:1'}).profile).toBe('none');
  });
});
