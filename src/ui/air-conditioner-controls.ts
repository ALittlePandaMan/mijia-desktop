import { validChoices } from '../device-capabilities';
import { deviceUnit } from '../device-labels';
import type { IconName } from '../icons';
import type { Property } from '../types';
import type { ControlNode } from './controls';

type Choice = NonNullable<Property['valueList']>[number];
type ChoiceStyle = { label: string; order: number; icon?: IconName; symbol?: string };
type FixedChoice = readonly [RegExp, string, IconName];

const modes: readonly FixedChoice[] = [
  [/^(cool|cooling|制冷)(模式)?$/i, '制冷', 'snowflake'],
  [/^(heat|heating|制热)(模式)?$/i, '制热', 'sun'],
  [/^(fan|fan[ -]?(?:only|tempature|temperature)|ventilation|送风|通风)(模式)?$/i, '送风', 'fan'],
  [/^(dry|dehumidify|dehumidification|除湿)(模式)?$/i, '除湿', 'droplet'],
];
const speeds: readonly FixedChoice[] = [
  [/^(low(?:[ -]?(?:speed|level))?|低速|低[档挡])$/i, '低速', 'fan-low'],
  [/^(mid|medium|middle|midium)(?:[ -]?(?:speed|level))?$|^(中速|中[档挡])$/i, '中速', 'fan-medium'],
  [/^(high(?:[ -]?(?:speed|level))?|高速|高[档挡])$/i, '高速', 'fan-high'],
  [/^(auto|automatic|自动)(?:[ -]?(?:speed|档|挡))?$/i, '自动', 'refresh'],
];

function choiceStyle(choice: Choice, kind: 'mode' | 'fan'): ChoiceStyle | undefined {
  const descriptions = [choice.localizedDescription?.trim() ?? '', choice.description.trim()];
  const fixed = kind === 'mode' ? modes : speeds;
  const index = fixed.findIndex(([pattern]) => descriptions.some(description => pattern.test(description)));
  if (index >= 0) {
    const [, label, icon] = fixed[index];
    return { label, icon, order: index };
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

export function airConditionerFanControl(property: Property, locked = false): Extract<ControlNode, { name: 'Slider' | 'Selector' }> | undefined {
  if (property.valueRange) {
    return { name: 'Slider', props: { property, label: '风速', unit: deviceUnit(property.unit), theme: 'fan', locked } };
  }
  if (!validChoices(property)) return;
  const {choices,styleFor} = availableChoices(property, 'fan');
  const numbered = [...choices.values()].filter(choice => choice.symbol !== undefined);
  if (numbered.length < 2) return airConditionerChoices(property, 'fan', locked);
  const automatic = property.valueList?.find(choice => choices.get(choice)?.icon === 'refresh')?.value;
  return { name: 'Slider', props: {
    property, label: '风速档位', theme: 'fan', discrete: true, roundTrack: true, automatic, locked,
    choiceOrder: choice => {
      const style = choices.get(choice);
      return style && style.icon !== 'refresh' ? style.order : -1;
    },
    choiceLabel: (description,choice) => styleFor(description,choice)?.label ?? description,
  } };
}

export function targetTemperatureControl(property: Property, locked = false, label = '目标温度',
  previewValue?: (value: number | undefined) => void): Extract<ControlNode, { name: 'Slider' }> {
  return { name: 'Slider', props: { property, label, unit: '℃', style: 'temperature', locked, previewValue } };
}

export function airConditionerPower(property: Property): Extract<ControlNode, { name: 'Power' }> {
  return {
    name: 'Power',
    props: { property, label: '电源', openLabel: '开启', closeLabel: '关闭', className: 'air-conditioner-power' },
  };
}
