import { isReadableValue, numericValue } from '../panel-layout';
import { validChoices } from '../device-capabilities';
import { deviceChoiceLabel, deviceUnit } from '../device-labels';
import type { IconName } from '../icons';
import type { Json, Property } from '../types';
import type { ControlNode } from './controls';

type Choice = NonNullable<Property['valueList']>[number];
export type AirConditionerModeKind = 'cool' | 'dry' | 'fan' | 'heat' | 'auto';
type ChoiceStyle = { label: string; order: number; icon?: IconName; symbol?: string; kind?: AirConditionerModeKind };
type FixedChoice = readonly [RegExp, string, IconName, AirConditionerModeKind?];

const modes: readonly FixedChoice[] = [
  [/^(cool|cooling|制冷)(模式)?$/i, '制冷', 'snowflake', 'cool'],
  [/^(dry|dehumidify|dehumidification|除湿)(模式)?$/i, '除湿', 'droplet', 'dry'],
  [/^(fan|fan[ -]?(?:only|tempature|temperature)|ventilation|风扇|送风|通风)(模式)?$/i, '风扇', 'fan', 'fan'],
  [/^(heat|heating|制热)(模式)?$/i, '制热', 'sun', 'heat'],
  [/^(auto|automatic|自动)(模式)?$/i, '自动', 'refresh', 'auto'],
];
const speeds: readonly FixedChoice[] = [
  [/^(auto|automatic|自动)(?:[ -]?(?:speed|档|挡|风))?$/i, '自动', 'refresh'],
  [/^(quiet|silent|静音(?:风)?)$/i, '静音', 'fan-low'],
  [/^(low(?:[ -]?(?:speed|level|gear))?|低速|低[档挡]|低|弱(?:风)?)$/i, '低速', 'fan-low'],
  [/^(mid|medium|middle|midium)(?:[ -]?(?:speed|level|gear))?$|^(中速|中[档挡]|中)$/i, '中速', 'fan-medium'],
  [/^(high(?:[ -]?(?:speed|level|gear))?|高速|高[档挡]|高|强(?:风)?)$/i, '高速', 'fan-high'],
  [/^(turbo|强劲(?:风)?|强力)$/i, '强劲', 'fan-high'],
];

function choiceStyle(choice: Choice, kind: 'mode' | 'fan'): ChoiceStyle | undefined {
  const descriptions = [choice.localizedDescription?.trim() ?? '', choice.description.trim()];
  const fixed = kind === 'mode' ? modes : speeds;
  const index = fixed.findIndex(([pattern]) => descriptions.some(description => pattern.test(description)));
  if (index >= 0) {
    const [, label, icon, modeKind] = fixed[index];
    return { label, icon, order: index, kind: modeKind };
  }
  if (kind === 'fan') {
    for (const description of descriptions) {
      const number = /^(?:level|gear|speed)[ -]*([1-9]\d?)(?:\s+max)?$/i.exec(description)?.[1]
        ?? /^([1-9]\d?)\s*[档挡]$/.exec(description)?.[1];
      if (number) return { label: number + '档', order: speeds.length + Number(number), symbol: number };
    }
  }
}

function availableChoices(property: Property, kind: 'mode' | 'fan') {
  const choices = new Map<Choice, ChoiceStyle>();
  const usedOrders = new Set<number>();
  const ambiguous = new Set<number>();
  for (const choice of property.valueList ?? []) {
    const style = choiceStyle(choice, kind);
    if (!style) continue;
    if (usedOrders.has(style.order)) ambiguous.add(style.order);
    usedOrders.add(style.order);
    choices.set(choice, style);
  }
  for (const [choice, style] of choices) {
    if (ambiguous.has(style.order)) choices.delete(choice);
  }
  // Localized labels can disambiguate two identical vendor descriptions.
  const styleFor=(description:string,option?:Choice)=>{
    if(option)return choices.get(option);
    const matches=property.valueList?.filter(item=>item.description===description);
    if(matches?.length===1)return choices.get(matches[0]);
  };
  return {choices,styleFor};
}

export function airConditionerChoices(property: Property, kind: 'mode' | 'fan', locked = false) {
  if (!validChoices(property)) return;
  const {choices,styleFor} = availableChoices(property, kind);
  if (!choices.size) return;
  const node: Extract<ControlNode, { name: 'Selector' }> = {
    name: 'Selector',
    props: {
      property, label: kind === 'mode' ? '模式' : '风速', locked,
      choiceOrder: choice => choices.get(choice)?.order ?? -1,
      choiceLabel: (description,choice) => styleFor(description,choice)?.label,
      choiceIcon: (description,_selected,choice) => styleFor(description,choice)?.icon,
      choiceSymbol: (description,choice) => styleFor(description,choice)?.symbol,
    },
  };
  return node;
}

/** Only a live or locally projected published choice may change the layout. */
export function airConditionerModeKind(property: Property | undefined): AirConditionerModeKind | undefined {
  if (!property || !isReadableValue(property) || !validChoices(property)) return;
  const current = property.valueList?.find(choice => JSON.stringify(choice.value) === JSON.stringify(property.value));
  return current ? availableChoices(property, 'mode').choices.get(current)?.kind : undefined;
}

export interface AirConditionerModeLayout {
  target: boolean;
  fan: boolean;
  heater: boolean;
  eco: boolean;
  sleep: boolean;
  softWind: boolean;
}

const fullModeLayout: AirConditionerModeLayout = { target: true, fan: true, heater: true, eco: true, sleep: true, softWind: true };
const optionModeLayout: AirConditionerModeLayout = { target: true, fan: true, heater: false, eco: true, sleep: true, softWind: false };

export function airConditionerModeLayout(kind: AirConditionerModeKind | undefined): AirConditionerModeLayout {
  if (!kind) return fullModeLayout;
  switch (kind) {
    case 'heat': return { ...fullModeLayout, softWind: false };
    case 'cool': return optionModeLayout;
    case 'dry': return { ...optionModeLayout, fan: false };
    case 'fan': return { ...optionModeLayout, target: false };
    case 'auto': return fullModeLayout;
  }
}

export function airConditionerModeSummary(property: Property | undefined): { label: string; icon: IconName } | undefined {
  if (!property || !validChoices(property) || !isReadableValue(property)) return;
  const current = property.valueList?.find(choice => JSON.stringify(choice.value) === JSON.stringify(property.value));
  const style = current && availableChoices(property, 'mode').choices.get(current);
  return style?.icon ? { label: style.label, icon: style.icon } : undefined;
}

export function airConditionerFanControl(property: Property, locked = false, automaticProperty?: Property): Extract<ControlNode, { name: 'Slider' | 'Selector' }> | undefined {
  if (property.valueRange) {
    const automatic = automaticProperty && validChoices(automaticProperty)
      ? automaticProperty.valueList?.find(choice => choiceStyle(choice, 'fan')?.icon === 'refresh')?.value
      : undefined;
    return { name: 'Slider', props: {
      property, label: '风速', unit: automaticProperty ? '%' : deviceUnit(property.unit), theme: 'fan', locked,
      automatic, automaticProperty, rangeMaximum: automaticProperty ? 100 : undefined, roundTrack: !!automaticProperty,
    } };
  }
  if (!validChoices(property)) return;
  const {choices,styleFor} = availableChoices(property, 'fan');
  const valueList = property.valueList!;
  const automaticChoice = valueList.find(choice => choices.get(choice)?.icon === 'refresh');
  const automatic = automaticChoice?.value;
  const labelFor = (choice: Choice | undefined, description: string): string => {
    const style = styleFor(description, choice);
    if (style) return style.label;
    const published = choice?.localizedDescription?.trim() || description;
    return deviceChoiceLabel(published, published);
  };
  const manual = valueList.filter(choice => choice !== automaticChoice);
  if (manual.length < 2) {
    // Every published speed is a real protocol value; unknown descriptions must
    // not hide the whole control. The A affordance still requires a real Auto.
    return { name: 'Selector', props: {
      property, label: '风速', locked,
      choiceOrder: choice => valueList.indexOf(choice),
      choiceLabel: (description,choice) => labelFor(choice,description),
      choiceIcon: (_description,_selected,choice) => (choice ? choices.get(choice)?.icon : undefined),
      choiceSymbol: (_description,choice) => (choice ? choices.get(choice)?.symbol : undefined),
    } };
  }
  return { name: 'Slider', props: {
    property, label: '风速', theme: 'fan', discrete: true, roundTrack: true, automatic, locked,
    choiceOrder: choice => {
      const index = manual.indexOf(choice);
      return index < 0 ? -1 : index;
    },
    choiceLabel: (description,choice) => labelFor(choice,description),
  } };
}

export function targetTemperatureControl(property: Property, locked = false, label = '目标温度',
  previewValue?: (value: number | undefined) => void): Extract<ControlNode, { name: 'Slider' }> {
  return { name: 'Slider', props: { property, label, unit: '℃', style: 'temperature', rangeLabels: true, locked, previewValue } };
}

export function airConditionerFunctionControl(property: Property, label: string, glyph: IconName, locked = false,
  appearance: 'row' | 'tile' = 'tile'): Extract<ControlNode, { name: 'Switch' | 'Selector' }> {
  const options = validChoices(property) ? property.valueList : undefined;
  if (property.format === 'bool' && !property.valueList && !property.valueRange) {
    return { name: 'Switch', props: { property, label, glyph, locked, appearance } };
  }
  const binaryState = (choice: Choice): boolean | undefined => {
    const descriptions = [choice.description.trim(), choice.localizedDescription?.trim() ?? ''];
    const off = descriptions.some(description => /^(off|false|关|关闭)$/i.test(description));
    const on = descriptions.some(description => /^(on|true|开|开启|打开|all[ -]soft|全柔风)$/i.test(description));
    return off === on ? undefined : on;
  };
  if (options?.length === 2) {
    const off = options.find(choice => binaryState(choice) === false);
    const on = options.find(choice => binaryState(choice) === true);
    if (off && on) return { name: 'Switch', props: { property, label, glyph, locked, appearance, values: [off.value, on.value] } };
  }
  return { name: 'Selector', props: {
    property, label, locked, presentation: 'options',
    choiceLabel: (description, choice) => choice?.localizedDescription
      ?? (/^off$/i.test(description) ? '关闭' : /^(on|all soft)$/i.test(description) ? '开启' : description),
  } };
}

export function airConditionerDelayControl(property: Property, label: string, locked = false): ControlNode | undefined {
  const range = property.valueRange;
  if (!range || range.length < 2 || typeof range[0] !== 'number' || typeof range[1] !== 'number') return;
  const off: Json = range[0];
  const step = typeof range[2] === 'number' && range[2] > 0 ? range[2] : 1;
  const preferred = 30;
  const stepped = preferred >= range[0] && preferred <= range[1]
    ? Math.round(preferred / step) * step
    : Math.min(range[1], range[0] + step);
  const on: Json = Math.max(range[0], Math.min(range[1], stepped));
  if (JSON.stringify(on) === JSON.stringify(off)) return;
  return { name: 'Switch', props: {
    property, label, glyph: 'clock', locked, appearance: 'row',
    state: candidate => {
      const value = numericValue(candidate);
      return value === undefined ? undefined : value !== off;
    },
    writeValue: checked => checked ? on : off,
  } };
}

export function airConditionerPower(property: Property): Extract<ControlNode, { name: 'Power' }> {
  return {
    name: 'Power',
    props: { property, label: '电源', openLabel: '开启', closeLabel: '关闭', className: 'air-conditioner-power' },
  };
}
