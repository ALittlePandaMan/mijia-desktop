import { describe, expect, it } from 'vitest';
import { airConditionerChoices, airConditionerDelayControl, airConditionerFanControl, airConditionerFunctionControl, airConditionerModeKind, airConditionerModeLayout, airConditionerModeSummary, targetTemperatureControl } from './air-conditioner-controls';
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
      {value:93,description:'Auto'},
      {value:0,description:'Auto-tempature'},
      {value:14,description:'Turbo'},
      {value:80,description:'Quiet'},
    ];
    const mode=property(5,73,'mode',{format:'uint8',valueList});
    const props=airConditionerChoices(mode,'mode')!.props;
    expect(valueList.map(o=>props.choiceOrder!(o))).toEqual([0,3,2,1,4,-1,-1,-1]);
    expect(valueList.slice(0,4).map(o=>props.choiceLabel!(o.description,o))).toEqual(['制冷','制热','风扇','除湿']);
    expect(props.choiceLabel!('Mode')).toBeUndefined();
    const repeated={...mode,valueList:valueList.filter(o=>o.value!==93).concat({value:29,description:'Cool'})};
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

  it('shows the published mode above the target temperature and uses the official order', () => {
    const mode = property(2, 2, 'mode', { format: 'uint8', valueList: [
      { value: 2, description: 'Cool' }, { value: 3, description: 'Dry' },
      { value: 4, description: 'Fan' }, { value: 5, description: 'Heat' },
    ], code: 0, value: 5 });
    expect(airConditionerModeSummary(mode)).toEqual({ label: '制热', icon: 'sun' });
    expect(airConditionerChoices({ ...mode, value: undefined }, 'mode')?.props.choiceOrder!(mode.valueList![1])).toBe(1);
  });

  it('uses gated shared switches for boolean and explicitly off/on wind options', () => {
    const heater = airConditionerFunctionControl(property(2, 9, 'heater'), '辅助加热', 'sun', true, 'row');
    expect(heater).toMatchObject({ name: 'Switch', props: { locked: true, appearance: 'row', glyph: 'sun' } });
    const softWind = airConditionerFunctionControl(property(2, 18, 'list-soft-wind', {
      format: 'uint8', valueList: [{ value: 0, description: 'Off' }, { value: 1, description: 'All Soft' }],
    }), '柔风', 'wind', true);
    expect(softWind).toMatchObject({ name: 'Switch', props: { locked: true, values: [0, 1], appearance: 'tile' } });
  });

  it('keeps non-binary function enums as selectors unless both states are explicit', () => {
    const makeControl = (valueList: NonNullable<Property['valueList']>) =>
      airConditionerFunctionControl(property(2, 18, 'list-soft-wind', {
        format: 'uint8', valueList,
      }), '柔风', 'wind');
    expect(makeControl([
      { value: 0, description: 'Off' }, { value: 7, description: 'Turbo' },
    ])?.name).toBe('Selector');
    expect(makeControl([
      { value: 0, description: 'Off', localizedDescription: '开启' },
      { value: 1, description: 'On' },
    ])?.name).toBe('Selector');
    expect(makeControl([
      { value: 0, description: 'False' }, { value: 1, description: 'True' },
    ])).toMatchObject({ name: 'Switch', props: { values: [0, 1] } });
  });

  it('prefers the air-conditioner list-soft-wind binding to the auxiliary fan alias', () => {
    const panel: DevicePanel = {
      did: 'fixture', model: 'xiaomi.airc.1r04r1',
      specType: 'urn:miot-spec-v2:device:air-conditioner:0000A004:xiaomi-1r04r1:2',
      services: [
        { siid: 2, name: 'air-conditioner', description: '', actions: [], properties: [
          property(2, 1, 'on'),
          property(2, 18, 'list-soft-wind', { format: 'uint8', valueList: [
            { value: 0, description: 'Off' }, { value: 1, description: 'All Soft' },
          ] }),
        ] },
        { siid: 42, name: 'fan-control', description: '', actions: [], properties: [
          property(42, 5, 'soft-wind', { format: 'uint8', valueList: [
            { value: 0, description: 'Off' }, { value: 1, description: 'On' },
          ] }),
        ] },
      ],
    };
    expect(climateBindings(panel)?.softWind).toMatchObject({ siid: 2, piid: 18, name: 'list-soft-wind' });
  });

  it('shows every numbered speed and preserves its published enum value', () => {
    const valueList = [{ value: 90, description: 'Auto' }, ...Array.from({length: 8}, (_, index) =>
      ({ value: 20 - index, description: 'Level' + (index + 1) }))];
    const speed = property(3, 2, 'fan-level', { format: 'uint8', valueList, code: 0, value: 90 });
    const node = airConditionerFanControl(speed, true);
    if (node?.name !== 'Slider') throw Error('Numbered fan speeds need a discrete slider');
    expect(node.props.property).toBe(speed);
    expect(node.props.label).toBe('风速');
    expect(node.props.locked).toBe(true);
    expect(node.props.roundTrack).toBe(true);
    expect(node.props.automatic).toBe(90);
    const ordered = valueList.filter(choice=>node.props.choiceOrder!(choice)>=0)
      .sort((a,b) => node.props.choiceOrder!(a) - node.props.choiceOrder!(b));
    expect(ordered.map(choice => node.props.choiceLabel!(choice.description))).toEqual(
      ['1档', '2档', '3档', '4档', '5档', '6档', '7档', '8档']);
    expect(ordered.at(-1)?.value).toBe(13);
  });

  it('keeps named speeds on the shared slider with the published automatic value', () => {
    const valueList = [
      {value: 1, description: 'Low'}, {value: 2, description: 'Medium'},
      {value: 3, description: 'High'}, {value: 0, description: 'Auto'},
    ];
    const legacy = property(3, 2, 'fan-level', {format: 'uint8', valueList, code: 0, value: 1});
    const node = airConditionerFanControl(legacy);
    if (node?.name !== 'Slider') throw Error('Named fan speeds need the shared slider');
    expect(node.props.label).toBe('风速');
    expect(node.props.roundTrack).toBe(true);
    expect(node.props.automatic).toBe(0);
    const ordered = valueList.filter(choice => node.props.choiceOrder!(choice) >= 0)
      .sort((a, b) => node.props.choiceOrder!(a) - node.props.choiceOrder!(b));
    expect(ordered.map(choice => node.props.choiceLabel!(choice.description))).toEqual(['低速', '中速', '高速']);
  });

  it('recognizes short Chinese speed descriptions and keeps their published values', () => {
    const valueList = [
      { value: 0, description: '自动' }, { value: 1, description: '静音' },
      { value: 2, description: '低' }, { value: 3, description: '中' },
      { value: 4, description: '高' }, { value: 5, description: '强劲' },
    ];
    const speed = property(3, 2, 'fan-level', { format: 'uint8', valueList, code: 0, value: 2 });
    const node = airConditionerFanControl(speed);
    if (node?.name !== 'Slider') throw Error('Short Chinese fan speeds need a discrete slider');
    expect(node.props.automatic).toBe(0);
    const ordered = valueList.filter(choice => node.props.choiceOrder!(choice) >= 0)
      .sort((a, b) => node.props.choiceOrder!(a) - node.props.choiceOrder!(b));
    expect(ordered.map(choice => node.props.choiceLabel!(choice.description))).toEqual(
      ['静音', '低速', '中速', '高速', '强劲']);
    expect(ordered.map(choice => choice.value)).toEqual([1, 2, 3, 4, 5]);
  });

  it('keeps unrecognized published speed values visible without inventing levels', () => {
    const valueList = [
      { value: 1, description: 'Breeze' }, { value: 2, description: 'VendorMid' },
      { value: 3, description: 'Storm' },
    ];
    const speed = property(3, 2, 'fan-level', { format: 'uint8', valueList, code: 0, value: 2 });
    const node = airConditionerFanControl(speed);
    if (node?.name !== 'Slider') throw Error('Unrecognized fan levels still need a visible slider');
    expect(node.props.choiceOrder!(valueList[1])).toBe(1);
    expect(valueList.map(choice => node.props.choiceLabel!(choice.description, choice)))
      .toEqual(['Breeze', 'VendorMid', 'Storm']);
  });

  it('does not invent an automatic value for a range-only speed property', () => {
    const range = property(3, 2, 'fan-level', {
      format: 'uint8', valueRange: [0, 100, 5], unit: 'percentage', code: 0, value: 35,
    });
    const node = airConditionerFanControl(range);
    if (node?.name !== 'Slider') throw Error('Range fan speeds need the shared slider');
    expect(node.props.automatic).toBeUndefined();
    expect(node.props.discrete).toBeUndefined();
  });

  it('supports half-degree temperature steps', () => {
    const temperature = property(2, 4, 'target-temperature', {
      format: 'float', unit: 'celsius', valueRange: [16, 31, 0.5], code: 0, value: 24,
    });
    expect(targetTemperatureControl(temperature).props).toMatchObject({ label: '目标温度', style: 'temperature', rangeLabels: true });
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

  it('classifies only readable, published mode choices', () => {
    const valueList = [
      { value: 41, description: 'Cool', localizedDescription: '制冷' },
      { value: 67, description: 'Heat' },
      { value: 31, description: 'Fan-tempature' },
      { value: 5, description: 'Dry' },
      { value: 93, description: 'Auto' },
      { value: 77, description: 'Turbo' },
    ];
    const mode = (value: Property['value']) => property(7, 8, 'mode', {
      format: 'uint8', valueList, code: 0, value,
    });
    expect(airConditionerModeKind(mode(41))).toBe('cool');
    expect(airConditionerModeKind(mode(31))).toBe('fan');
    expect(airConditionerModeKind(mode(5))).toBe('dry');
    expect(airConditionerModeKind(mode(93))).toBe('auto');
    expect(airConditionerModeKind(mode(77))).toBeUndefined();
    expect(airConditionerModeKind(mode(undefined))).toBeUndefined();
    expect(airConditionerModeKind({ ...mode(67), code: -4001 })).toBeUndefined();
    expect(airConditionerModeKind(undefined)).toBeUndefined();
  });

  it('applies the screenshot mode layout and keeps unknown modes complete', () => {
    expect(airConditionerModeLayout(undefined)).toEqual({ target: true, fan: true, heater: true,
      eco: true, sleep: true, softWind: true });
    expect(airConditionerModeLayout('heat')).toEqual({ target: true, fan: true, heater: true,
      eco: true, sleep: true, softWind: false });
    expect(airConditionerModeLayout('cool')).toEqual({ target: true, fan: true, heater: false,
      eco: true, sleep: true, softWind: false });
    expect(airConditionerModeLayout('dry')).toEqual({ target: true, fan: false, heater: false,
      eco: true, sleep: true, softWind: false });
    expect(airConditionerModeLayout('fan')).toEqual({ target: false, fan: true, heater: false,
      eco: true, sleep: true, softWind: false });
    expect(airConditionerModeLayout('auto')).toEqual(airConditionerModeLayout(undefined));
  });

  it('maps the existing off-delay range to an on/off switch', () => {
    const delay = property(7, 29, 'off-delay-time', {
      format: 'uint16', valueRange: [0, 720, 1], code: 0, value: 0,
    });
    const node = airConditionerDelayControl(delay, '延时关闭', true);
    if (node?.name !== 'Switch') throw Error('The documented delay range needs a shared switch');
    expect(node.props).toMatchObject({ property: delay, label: '延时关闭', glyph: 'clock',
      appearance: 'row', locked: true });
    expect(node.props.state?.(delay)).toBe(false);
    expect(node.props.state?.({ ...delay, value: 30 })).toBe(true);
    expect(node.props.state?.({ ...delay, value: null, code: -4001 })).toBeUndefined();
    expect(node.props.writeValue?.(true)).toBe(30);
    expect(node.props.writeValue?.(false)).toBe(0);
    expect(airConditionerDelayControl(property(7, 30, 'other-delay', { valueRange: [0, 0, 1] }), '延时关闭')).toBeUndefined();
  });
});
