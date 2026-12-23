import { describe, expect, it } from 'vitest';
import { airConditionerChoices, airConditionerFanControl, targetTemperatureControl } from './air-conditioner-controls';
import { climateBindings, climateStepValue } from '../panel-layout';
import type { DevicePanel, Property } from '../types';

function property(siid: number, piid: number, name: string, options: Partial<Property> = {}): Property {
  return { siid, piid, name, description: name, access: ['read', 'write'], format: 'bool', ...options };
}

describe('shared air-conditioner controls', () => {
  it('binds the four existing modes by choice and never promotes other vendor modes',()=>{
    const valueList=[
      {value:9,description:'Mode',localizedDescription:'制冷'},
      {value:8,description:'Mode',localizedDescription:'制热'},
      {value:4,description:'Fan-tempature'},
      {value:33,description:'Dry'},
      {value:0,description:'Auto-tempature'},
      {value:14,description:'Turbo'},
      {value:80,description:'Quiet'},
    ];
    const mode=property(5,73,'mode',{format:'uint8',valueList});
    const props=airConditionerChoices(mode,'mode')!.props;
    expect(valueList.map(o=>props.choiceOrder!(o))).toEqual([0,1,2,3,-1,-1,-1]);
    expect(valueList.slice(0,4).map(o=>props.choiceLabel!(o.description,o))).toEqual(['制冷','制热','送风','除湿']);
    expect(props.choiceLabel!('Mode')).toBeUndefined();
    const repeated={...mode,valueList:[...valueList,{value:29,description:'Cool'}]};
    expect(airConditionerChoices(repeated,'mode')!.props.choiceOrder!(valueList[0])).toBe(-1);
  });

  it('uses a unique alternate speed property on the selected unit and never the outlet power',()=>{
    const panel:DevicePanel={did:'fixture',model:'fixture',specType:'urn:miot-spec-v2:device:air-condition-outlet:0000:fixture:1',
      services:[{name:'outlet',description:'',siid:2,actions:[],properties:[property(2,1,'on')]},
        {name:'air-conditioner',description:'',siid:9,actions:[],properties:[property(9,6,'on'),
          property(9,22,'wind-speed',{format:'uint8',valueRange:[1,8,1]}),property(9,42,'vertical-swing')]}]};
    expect(climateBindings(panel)).toMatchObject({on:{siid:9,piid:6},fan:{siid:9,piid:22},vertical:{siid:9,piid:42}});
    expect(climateBindings(panel,undefined,2)).toBeUndefined();
    const fields=panel.services[1].properties;
    fields.push({...fields[1],piid:23,name:'fan-level'});
    expect(climateBindings(panel)?.fan?.piid).toBe(23);
    fields.push({...fields[3],piid:24});
    expect(climateBindings(panel)?.fan).toBeUndefined();
  });

  it('shows every numbered speed and preserves its published enum value', () => {
    const valueList = [{ value: 90, description: 'Auto' }, ...Array.from({length: 8}, (_, index) =>
      ({ value: 20 - index, description: 'Level' + (index + 1) }))];
    const speed = property(3, 2, 'fan-level', { format: 'uint8', valueList, code: 0, value: 90 });
    const node = airConditionerFanControl(speed, true);
    if (node?.name !== 'Slider') throw Error('Numbered fan speeds need a discrete slider');
    expect(node.props.property).toBe(speed);
    expect(node.props.locked).toBe(true);
    expect(node.props.roundTrack).toBe(true);
    expect(node.props.automatic).toBe(90);
    const ordered = valueList.filter(choice=>node.props.choiceOrder!(choice)>=0)
      .sort((a,b) => node.props.choiceOrder!(a) - node.props.choiceOrder!(b));
    expect(ordered.map(choice => node.props.choiceLabel!(choice.description))).toEqual(
      ['1档', '2档', '3档', '4档', '5档', '6档', '7档', '8档']);
    expect(ordered.at(-1)?.value).toBe(13);
  });

  it('keeps the named speeds and supports half-degree temperature steps', () => {
    const legacy = property(3, 2, 'fan-level', {format: 'uint8', valueList: [
      {value: 1, description: 'Low'}, {value: 2, description: 'Medium'},
      {value: 3, description: 'High'}, {value: 0, description: 'Auto'},
    ]});
    const node = airConditionerFanControl(legacy);
    if (node?.name !== 'Selector') throw Error('Named fan speeds need the mode card');
    expect(legacy.valueList!.map(choice => node.props.choiceIcon!(choice.description, false)))
      .toEqual(['fan-low','fan-medium','fan-high','refresh']);
    const temperature = property(2, 4, 'target-temperature', {
      format: 'float', unit: 'celsius', valueRange: [16, 31, 0.5], code: 0, value: 24,
    });
    expect(targetTemperatureControl(temperature).props).toMatchObject({ label: '目标温度', style: 'temperature' });
    expect(climateStepValue(temperature, 1)).toBe(24.5);
    expect(() => climateStepValue({...temperature,value: 31}, 1)).toThrow();
  });

  it('binds the documented whole-unit swing pair without selecting a zone', () => {
    const sw = (piid: number, axis: string) => property(3, piid, axis + '-swing');
    const panel: DevicePanel = {
      did: 'fixture', model: 'xiaomi.airc.rr1r00',
      specType: 'urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-rr1r00:3',
      services: [
        {siid: 2, name: 'air-conditioner', description: '', properties: [property(2, 1, 'on')], actions: []},
        {siid: 3, name: 'fan-control', description: '', properties: [
          sw(3, 'horizontal'), sw(22, 'horizontal'), sw(4, 'vertical'), sw(14, 'vertical'),
        ], actions: []},
      ],
    };
    expect(climateBindings(panel)).toMatchObject({horizontal: {siid: 3, piid: 3}, vertical: {siid: 3, piid: 4}});
    expect(climateBindings({...panel, model: 'other.airc.fixture'})?.horizontal).toBeUndefined();
    expect(climateBindings(panel, undefined, 2)?.horizontal).toBeUndefined();
    panel.services[1].properties = panel.services[1].properties.filter(p => p.piid !== 3);
    expect(climateBindings(panel)?.horizontal).toBeUndefined();
  });
});

it('only binds the audited auxiliary heater on h09r00 v1-v4',()=>{
 const properties=[property(2,1,'on'),property(2,2,'mode',{format:'uint8',valueList:[{value:2,description:'Cool'},{value:5,description:'Heat'}]}),property(2,9,'heater')];
 for(const v of [1,2,3,4,5]){
  const panel:DevicePanel={did:'test',model:'xiaomi.airc.h09r00',specType:'urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-h09r00:'+v,services:[{siid:2,name:'air-conditioner',description:'',properties,actions:[]}]};
  expect(climateBindings(panel)?.heater).toBe(v===5?undefined:properties[2]);
 }
});
