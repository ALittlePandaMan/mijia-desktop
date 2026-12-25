import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {chargingStationPower,climateMeter,energySupported,meterRows,hasMeter,meterBindings,meterValue,detailEnergySelection} from './energy';
import {dateKey} from './history';
import {energyEntrance,powerReading} from './ui/energy-page';
import type {Device,DevicePanel,EnergyReport} from './types';
it('verified adapters and standard unit aliases expose the same statistics capability',()=>{
 const device:Device={did:'a',model:'cuco.plug.cp2',name:'outlet',online:true,roomId:'r',roomName:'room'};
 const prop={siid:11,piid:1,name:'power-consumption',description:'energy',format:'float',access:['read'],unit:'kilowatt-hour'};
 const panel:DevicePanel={did:'a',model:device.model,specType:'urn:miot-spec-v2:device:outlet:0000A002:vendor:1',services:[{siid:11,name:'power-consumption',description:'energy',actions:[],properties:[prop,{...prop,piid:2,name:'electric-power',unit:'watt'}]}]};
 for(const model of ['cuco.plug.cp1m','cuco.plug.cp1md','cuco.plug.cp2','cuco.plug.cp2d','cuco.plug.v3','zimi.plug.zncz01','chuangmi.plug.212a01','qmi.plug.psv3']){
  const next=structuredClone(panel);next.model=model;next.services[0].properties[0].unit=null;
  expect(energySupported({...device,model},next)).toBe(false);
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
 expect(powerReading(panel).value).toBeNull();
 expect(powerReading({...panel,model:'zimi.plug.zncz01'}).value).toBeNull();
 panel.specType = 'urn:miot-spec-v2:device:outlet:0000A002:cuco-cp2:2';
 panel.services[0].name = 'indicator-light';
 prop.name = 'power';
 prop.format = 'uint16';
 expect(powerReading(panel).value).toBe(12.3);
 expect(meterRows(panel).get('power')?.divisor).toBe(10);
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
 expect(climateMeter(plain,{...meter,services:[{...meter.services[0],properties:[{...consumption,unit:undefined}]}]})).toBe(true);
 const partner = {...p,model:plain.model,specType:'urn:miot-spec-v2:device:air-condition-outlet:fixture'};
 expect(climateMeter(plain,partner)).toBe(true);
 expect(energySupported(plain,partner)).toBe(false);
 expect(meterBindings({...partner,services:[...partner.services,...partner.services]})).toEqual([]);
});

it('supports metering alone, validates units and does not invent an outlet history on other categories',()=>{
 const p={siid:7,name:'power-consumption',piid:2,description:'',access:['read'],format:'float',unit:'Wh'};
 for(const category of ['air-conditioner','switch','outlet','air-condition-outlet','relay','power-strip']){
  const model='fixture.device',did='a',device={model,did,online:true,name:'fixture',roomId:'r',roomName:'room'};
  const panel:DevicePanel={did,model,specType:'urn:miot-spec-v2:device:'+category+':fixture',services:[
   {name:'power-consumption',description:'',actions:[],siid:7,properties:[p]}
  ]};
  expect(hasMeter(device,panel)).toBe(true);
  expect(!!detailEnergySelection(device,panel)).toBe(category==='outlet');
  expect(meterValue(meterBindings(panel)[0],500)).toBe(.5);
  panel.services[0].properties.push({...p,piid:4,name:'electric-power',unit:'kW'},
    {...p,piid:5,name:'voltage',unit:'mV'},{...p,piid:6,name:'electric-current',unit:'mA'});
  expect(meterBindings(panel).map(b=>meterValue(b,1))).toEqual([.001,1000,.001,.001]);
  panel.services[0].properties.push({...p,piid:8,name:'electric-power',unit:'watt'});
  expect(meterBindings(panel).some(b=>b.kind==='power')).toBe(false);
  panel.services[0].properties=[{...p,access:['read','write']}];
  expect(hasMeter(device,panel)).toBe(false);
 }
});

it('exposes only AP01 total power, never a guessed reading on a changed binding',()=>{
 const model='njcuk.enstor.ap01',did='test';
 const property={siid:4,piid:16,name:'total-power',description:'',access:['read','notify'],format:'uint8',unit:'watt',value:85,code:0};
 const panel:DevicePanel={did,model,specType:'urn:miot-spec-v2:device:electric-power:0000A0BA:njcuk-ap01:3',
  services:[{siid:4,name:'charger',description:'',properties:[property],actions:[]}]};
 const device={model,did,online:true,name:'AP01',roomId:'r',roomName:'r'};
 expect(hasMeter(device,panel)).toBe(true);
 expect(energySupported(device,panel)).toBe(false);
 expect(powerReading(panel).value).toBe(85);
 expect(chargingStationPower(device,panel)).toBe(85);
 expect(chargingStationPower(device)).toBeNull();
 expect(chargingStationPower({...device,online:false},panel)).toBeNull();
 expect(chargingStationPower({...device,did:'another'},panel)).toBeNull();
 expect(chargingStationPower(device,{...panel,specType:panel.specType!.slice(0,-1)+'1'})).toBeNull();
 property.value=0;
 expect(chargingStationPower(device,panel)).toBe(0);
 property.code=-1;
 expect(chargingStationPower(device,panel)).toBeNull();
 property.code=0;
 property.unit='kilowatt';
 expect(chargingStationPower(device,panel)).toBeNull();
 property.unit='watt';
 property.value=256;
 expect(chargingStationPower(device,panel)).toBeNull();
 expect(powerReading(panel).value).toBeNull();
 property.piid=9;
 expect(hasMeter(device,panel)).toBe(false);
});

it('binds the two QMI unlabelled milli-units only at verified addresses in the correct spec',()=>{
 const p={siid:3,piid:3,name:'voltage',description:'',access:['read','notify'],format:'uint32'};
 const panel:DevicePanel={model:'qmi.plug.psv3',did:'local',specType:'urn:miot-spec-v2:device:outlet:0000A002:qmi-psv3:1:0000C816',
  services:[{siid:3,name:'power-consumption',description:'',actions:[],properties:[p,{...p,piid:4,name:'electric-current'}]}]};
 const [v,a]=meterBindings(panel);
 expect([meterValue(v,220750),meterValue(a,125),meterValue(a,0)]).toEqual([220.75,.125,0]);
 p.piid=5;
 expect(meterRows(panel).get('voltage')).toBeUndefined();
 expect(meterBindings(panel).map(b=>b.kind)).toEqual(['current']);
 expect(meterBindings({...panel,specType:panel.specType+'-other'})).toEqual([]);
});
it('retains a conflicting counter slot without an unverified number or history',()=>{
 const p={siid:4,piid:1,name:'power-consumption',description:'',access:['read'],format:'float',unit:'kWh'};
 const model='giot.plug.v8icm',did='local';
 const panel:DevicePanel={model,did,specType:'urn:miot-spec-v2:device:outlet:0000A002:giot-v8icm:1',
  services:[{siid:4,name:'power-consumption',description:'',actions:[],properties:[p,{...p,piid:2,name:'electric-power',unit:'watt'}]}]};
 expect(meterRows(panel).has('energy')).toBe(true);
 expect(meterBindings(panel).map(b=>b.kind)).toEqual(['power']);
 expect(energySupported({model,did,name:'',roomId:'',roomName:'',online:true},panel)).toBe(false);
});

it.each([
 ['lxzn.switch.cbcsmj','switch:0000A003:lxzn-cbcsmj:1:0000D00D','kWh',.125],
 ['ykcn.valve.cbcs','electronic-valve:0000A0A7:ykcn-cbcs:1:0000C833','kWh',.125],
 ['sanmei.valve.s1','electronic-valve:0000A0A7:sanmei-s1:1','',1.25],
 ['lxzn.valve.02','electronic-valve:0000A0A7:lxzn-02:1:0000C833','',.125],
] as const)('converts energy, current and voltage separately for %s',(model,spec,unit,amps)=>{
 const props=['power-consumption','electric-current','voltage'].map((name,i)=>({
   siid:3,piid:i+1,name,format:'uint32',access:['read'],description:'',unit:i===0?unit:''}));
 const panel={did:'local',model,specType:'urn:miot-spec-v2:device:'+spec,
   services:[{siid:3,name:'power-consumption',description:'',actions:[],properties:props}]};
 const [energy,current,voltage]=meterBindings(panel);
 expect([meterValue(energy,125),meterValue(current,125),meterValue(voltage,2210)]).toEqual([1.25,amps,221]);
 expect(meterBindings({...panel,specType:panel.specType+'-unknown'})).toHaveLength(0);
});

describe('energyEntrance card presentation', () => {
 class FakeElement {
  readonly tag: string;
  readonly attributes = new Map<string, string>();
  readonly dataset: Record<string, string> = {};
  readonly styleProps = new Map<string, string>();
  readonly children: (FakeElement | string)[] = [];
  private classes: string[] = [];
  constructor(tag: string) { this.tag = tag; }
  get className() { return this.classes.join(' '); }
  set className(value: string) { this.classes = value.split(/\s+/).filter(Boolean); }
  readonly classList = {
   [Symbol.iterator]: () => this.classes[Symbol.iterator](),
   contains: (name: string) => this.classes.includes(name),
  };
  readonly style = {
   setProperty: (name: string, value: string) => { this.styleProps.set(name, value); },
  };
  append(...items: (FakeElement | string)[]) { this.children.push(...items); }
  setAttribute(name: string, value: string) { this.attributes.set(name, value); }
  get text(): string {
   return this.children.map(child => typeof child === 'string' ? child : child.text).join('');
  }
 }

 const fakeDoc = { createElement: (tag: string) => new FakeElement(tag) };

 beforeEach(() => { vi.stubGlobal('document', fakeDoc); });
 afterEach(() => { vi.unstubAllGlobals(); });

 const metricsOf = (card: HTMLElement | null) => {
  if (!card) return null;
  const root = card as unknown as FakeElement;
  const grid = root.children[1] as FakeElement;
  return {
   columns: grid.styleProps.get('--reading-columns'),
   items: (grid.children as FakeElement[]).map(item => ({
    value: (item.children[0] as FakeElement).text,
    label: (item.children[1] as FakeElement).text,
   })),
  };
 };

 const makePanel = (props: DevicePanel['services'][number]['properties']): DevicePanel => ({
  did: 'plug-1',
  model: 'xiaomi.plug.04',
  specType: 'urn:miot-spec-v2:device:outlet:0000A002:xiaomi-04:1',
  services: [{ siid: 4, name: 'power-consumption', description: '用电信息', actions: [], properties: props }],
 });

 const makeReport = (today: number | null, month: number | null, complete = true): EnergyReport => ({
  did: 'plug-1',
  model: 'xiaomi.plug.04',
  fetchedAt: 0,
  selection: { period: 'week', date: dateKey(new Date()) },
  start: 0,
  end: 0,
  points: [],
  complete,
  error: null,
  warnings: [],
  summary: { today, yesterday: null, month, switches: null, switchesMore: false, complete },
 });

 it('renders today, month and current power to two decimals in one row and preserves zero values', () => {
  const panel = makePanel([
   { siid: 4, piid: 1, name: 'electric-power', description: '功率', format: 'float', access: ['read'], unit: 'watt', code: 0, value: 2 },
   { siid: 4, piid: 2, name: 'power-consumption', description: '用电量', format: 'float', access: ['read'], unit: 'kWh', code: 0, value: 12.34 },
   { siid: 4, piid: 3, name: 'voltage', description: '电压', format: 'float', access: ['read'], unit: 'V', code: 0, value: 220 },
   { siid: 4, piid: 4, name: 'electric-current', description: '电流', format: 'float', access: ['read'], unit: 'A', code: 0, value: 0.5 },
  ]);
  expect(metricsOf(energyEntrance(makeReport(0.001, 1.057, true), panel, true, false))).toEqual({
   columns: '3',
   items: [
    { value: '0.00', label: '今日用电(度)' },
    { value: '1.06', label: '近一月用电(度)' },
    { value: '2.00', label: '当前功率(W)' },
   ],
  });
  panel.services[0].properties[0].value = -0;
  expect(metricsOf(energyEntrance(makeReport(-0, 0, true), panel, true, false))).toEqual({
   columns: '3',
   items: [
    { value: '0.00', label: '今日用电(度)' },
    { value: '0.00', label: '近一月用电(度)' },
    { value: '0.00', label: '当前功率(W)' },
   ],
  });
 });

 it('shows dashes for supported metrics without current values while omitting unsupported and extra counters', () => {
  const panel = makePanel([
   { siid: 4, piid: 1, name: 'electric-power', description: '功率', format: 'float', access: ['read'], unit: 'watt', code: 0, value: 0 },
   { siid: 4, piid: 2, name: 'power-consumption', description: '用电量', format: 'float', access: ['read'], unit: 'kWh', code: 0, value: 0 },
  ]);
  expect(metricsOf(energyEntrance(undefined, panel, true, false))).toEqual({
   columns: '3',
   items: [
    { value: '—', label: '今日用电(度)' },
    { value: '—', label: '近一月用电(度)' },
    { value: '0.00', label: '当前功率(W)' },
   ],
  });
  expect(metricsOf(energyEntrance(makeReport(0.5, 9.956, false), panel, true, false))).toEqual({
   columns: '3',
   items: [
    { value: '0.50', label: '今日用电(度)' },
    { value: '9.96', label: '近一月用电(度)' },
    { value: '0.00', label: '当前功率(W)' },
   ],
  });
  expect(metricsOf(energyEntrance(makeReport(null, 9.956, false), panel, true, false))).toEqual({
   columns: '3',
   items: [
    { value: '—', label: '今日用电(度)' },
    { value: '9.96', label: '近一月用电(度)' },
    { value: '0.00', label: '当前功率(W)' },
   ],
  });
  expect(metricsOf(energyEntrance(makeReport(0.5, null, false), panel, true, false))).toEqual({
   columns: '3',
   items: [
    { value: '0.50', label: '今日用电(度)' },
    { value: '—', label: '近一月用电(度)' },
    { value: '0.00', label: '当前功率(W)' },
   ],
  });
  expect(metricsOf(energyEntrance(undefined, panel, false, false))).toEqual({
   columns: '1',
   items: [{ value: '0.00', label: '当前功率(W)' }],
  });
  const unreadPower = makePanel([
   { siid: 4, piid: 1, name: 'electric-power', description: '功率', format: 'float', access: ['read'], unit: 'watt', code: -1 },
  ]);
  expect(metricsOf(energyEntrance(undefined, unreadPower, false, false))).toEqual({
   columns: '1',
   items: [{ value: '—', label: '当前功率(W)' }],
  });
 });

 it('returns null only when none of the three metrics is supported by the device', () => {
  const onlyExtra = makePanel([
   { siid: 4, piid: 2, name: 'power-consumption', description: '用电量', format: 'float', access: ['read'], unit: 'kWh', code: 0, value: 10 },
   { siid: 4, piid: 3, name: 'voltage', description: '电压', format: 'float', access: ['read'], unit: 'V', code: 0, value: 221 },
   { siid: 4, piid: 4, name: 'electric-current', description: '电流', format: 'float', access: ['read'], unit: 'A', code: 0, value: 0.2 },
  ]);
  expect(energyEntrance(undefined, onlyExtra, false, false)).toBeNull();
  const climate: Device = {
   did: 'ac-1', model: 'xiaomi.airc.h39h00', name: '空调', online: true, roomId: 'r', roomName: '客厅',
   specType: 'urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h39h00:2',
  };
  const climatePanel: DevicePanel = {
   did: climate.did, model: climate.model, specType: climate.specType,
   services: [{ siid: 20, name: 'power-consumption', description: '耗电量', actions: [],
    properties: [{ siid: 20, piid: 1, name: 'power-consumption', description: '耗电量', format: 'float', access: ['read'], unit: 'kWh', code: 0, value: 57.28 }] }],
  };
  expect(detailEnergySelection(climate, climatePanel)).toBeUndefined();
  expect(energyEntrance(undefined, climatePanel, false, false)).toBeNull();
 });
});
