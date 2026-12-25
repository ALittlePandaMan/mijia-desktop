import {validReading,correctedReading,type Correction} from '../../reading-units';
import {brightnessPercent} from '../../ui-kit/controls/brightness-value';
import {readingCard} from '../../ui-kit/layout/readings';
import {mountRange,rangeCardShell,rangeInput,type RangeState} from '../../ui-kit/controls/range-card';
import type {ControlHeadingAction} from '../../ui-kit/controls/control-heading';
import {inlineSwitch} from '../../ui-kit/controls/inline-switch';
import {registerComponent} from '../../ui-kit/component-tree';
import { bathModeIcon, icon, type IconName } from '../../icons';
import { coercePropertyInput, decimalPlacesFor, formatDisplayNumber, missingReadingText, reportedTime } from '../../logic';
import { booleanValue, climateStepValue, controlReason, isReadableValue, numericValue, propertyReading } from '../../panel-layout';
import type { CurtainOpening, Device, Json, Property } from '../../types';
import { element } from '../dom';
import { modeCard,mountModeCard } from '../mode-card';
import { modeChoiceIcon } from '../mode-icons';
import { powerCard,mountRoundPowerButton,type PowerState } from '../power-button';
import {deviceChoiceLabel,deviceModeLabel,devicePropertyLabel,deviceUnit,modePlaceholder,modeProperty} from '../../device-labels';
import {capabilityCategory,validChoices,validRange} from '../../device-capabilities';
import {sensorStatusLabel} from '../../sensor-status';
import {brightnessSurface,curtainSliderSurface,setRangeReadout,temperatureSurface,type BrightnessTone} from '../adjustment-surfaces';

export interface ControlEnvironment {
  device: Device;
  busy: boolean;
  write: (property: Property, value: Json) => void;
  error: (error: unknown) => void;
  interactionEnded?: () => void;
}

interface BoundControl { property?: Property; label: string; disabledReason?: string; locked?:boolean }
interface PowerProps extends BoundControl {
  compact?: boolean;
  wholeCard?: boolean;
  className?: string;
  glyph?: IconName;
  // An explicit value supports the light group's separate all-on/all-off cards.
  value?: boolean;
  values?: readonly [Json,Json];
  openLabel?: string;
  closeLabel?: string;
  // Absolute light command when the power read failed. Keeps the single-button layout.
  unreadTarget?: boolean;
}
interface SliderProps extends BoundControl {
  absoluteInput?:boolean;
  style?: 'temperature'|'stepper';
  unit?: string;
  theme?: string;
  curtainOpening?: CurtainOpening;
  brightnessTone?: BrightnessTone;
  endpoints?: readonly [IconName,IconName];
  valueProperty?: Property;
  previewLabel?: string;
  liveReadout?: number;
  discrete?: boolean;
  roundTrack?: boolean;
  choiceLabel?: (description: string, choice?: NonNullable<Property['valueList']>[number]) => string;
  choiceOrder?: (choice: NonNullable<Property['valueList']>[number]) => number;
  automatic?: Json;
  headingAction?: ControlHeadingAction;
  previewValue?: (value: number | undefined) => void;
  attachTrack?: (root: HTMLElement, input: HTMLInputElement) => void;
}
interface SelectorProps extends BoundControl {
  presentation?: 'options';
  choiceLabel?: (description: string, choice?: NonNullable<Property['valueList']>[number]) => string | undefined;
  choiceVisible?: (description: string) => boolean;
  choiceOrder?: (choice: NonNullable<Property['valueList']>[number]) => number;
  choiceIcon?: (description: string, selected: boolean, choice?: NonNullable<Property['valueList']>[number]) => IconName | undefined;
  choiceSymbol?: (description: string, choice?: NonNullable<Property['valueList']>[number]) => string | undefined;
  choiceGraphic?: (description: string) => Node | undefined;
}
export interface StatusProps {
  correction?: Correction;
  property?: Property;
  label: string;
  unit?: string;
  precision?: number;
  style?: 'metric' | 'inline';
  serviceName?: string;
  displayValue?: string;
  showReportedSource?: boolean;
}

export type ControlNode =
  | { name: 'Power'; props: PowerProps }
  | { name: 'Slider'; props: SliderProps }
  | { name: 'Selector'; props: SelectorProps }
  | { name: 'Status'; props: StatusProps }
  | { name: 'Container'; props: { className?: string }; items: ControlNode[] };

function bound<T extends HTMLElement>(node: T, name: string, property?: Property): T {
  node.dataset.control = name;
  if (property) { node.dataset.siid = String(property.siid); node.dataset.piid = String(property.piid); node.dataset.propertyName=property.name; }
  delete node.dataset.pending;node.removeAttribute('aria-busy');node.removeAttribute('aria-description');
  if(property?.pending){node.dataset.pending=property.pending;node.setAttribute('aria-busy','true');node.setAttribute('aria-description',property.pending==='uncertain'?'待确认，正在查询实际状态':'正在确认设备状态');}
  return node;
}

function reasonFor(props: BoundControl, env: ControlEnvironment): string | undefined {
  return (env.device.sharedReadOnly?'此共享设备只有查看权限。':undefined) ?? controlReason(props.property, env.device.online, env.busy) ?? props.disabledReason;
}

function renderPower(props: PowerProps, env: ControlEnvironment): HTMLElement {
  const reading=isReadableValue(props.property)?props.property.value:undefined;
  const state=props.values?reading===props.values[1]?true:reading===props.values[0]?false:undefined:booleanValue(props.property);
  const unread = state === undefined && props.value === undefined && !props.values &&
    props.property?.code === -704220043 && props.unreadTarget !== undefined;
  const reason = reasonFor(unread ? {...props,property:{...props.property!,code:undefined}} : props, env);
  const target = state === undefined ? (unread ? props.unreadTarget : undefined) : props.value ?? !state;
  const label = props.value !== undefined || target === undefined ? props.label : (target ? props.openLabel : props.closeLabel) ?? props.label;
  const wholeCard = !props.compact && (props.wholeCard || props.value !== undefined);
  const visual:PowerState={
    label,
    ariaLabel: props.value !== undefined || state === undefined ? undefined : `${label}：${state ? '已开启' : '已关闭'}`,
    graphic: icon(props.glyph ?? 'power'),
    on: props.value ?? state,
    pressed: props.value === undefined ? state ?? 'mixed' : undefined,
    className: props.className,
    wholeCard,
    press: !reason && !props.locked && props.property && target !== undefined
      ? () => env.write(props.property!, props.values ? props.values[target ? 1 : 0] : target)
      : undefined,
  };
  const handle=mountRoundPowerButton(visual);
  const root=props.compact||wholeCard?handle.root:powerCard(label,handle.root);
  const update=({visual,property,description}:typeof next)=>{
    handle.update(visual);
    bound(handle.root,'Power',property);
    if(description)handle.root.setAttribute('aria-description',description);
    if(root!==handle.root&&root.lastChild)root.lastChild.textContent=visual.label;
  };
  const next={visual,property:props.property,description:state!==undefined?reason:undefined};
  update(next);
  return registerComponent({root,update},JSON.stringify(['power',props.property?.siid,props.property?.piid,props.value,props.label,props.compact,wholeCard]),next);
}

function sliderBinding(props:SliderProps,env:ControlEnvironment) {
  const property=props.property,discrete=props.discrete===true;
  const order=props.choiceOrder;
  const choices=(property?.valueList??[]).map((choice,index)=>({choice,index}))
    .filter(({choice})=>!discrete||(order?order(choice)>=0:!modePlaceholder(choice.description)||!!deviceModeLabel(choice.localizedDescription)));
  if(order)choices.sort((a,b)=>order(a.choice)-order(b.choice));
  const index=isReadableValue(property)?choices.findIndex(({choice})=>JSON.stringify(choice.value)===JSON.stringify(property.value)):-1;
  const value=discrete?(index>=0?index:undefined):numericValue(props.valueProperty??property);
  const text=(position:number):string=>{
    if(!discrete && props.theme==='brightness' && props.unit==='%' && property?.valueRange){
      const [min,max]=property.valueRange;
      return brightnessPercent(position,min,max)+'%';
    }
    if(!discrete){
      const decimals=decimalPlacesFor(props.unit??(property?.unit?deviceUnit(property.unit):undefined),property?.valueRange?.[2]);
      const formatted=formatDisplayNumber(position,decimals);
      if(formatted===missingReadingText)return missingReadingText;
      return formatted+(['%','℃','°','档'].includes(props.unit??'')?'':props.unit?' ':'')+(props.unit??'');
    }
    const item=choices[position]?.choice;
    return item?deviceChoiceLabel(props.choiceLabel?.(item.description,item)??item.localizedDescription??item.description,'档位'+(position+1)):'';
  };
  const inputValue=(position:number)=>discrete?String(choices[position]?.index??''):String(position);
  const range=property&&(discrete?choices.length>=2&&validChoices(property)?[0,choices.length-1,1] as const:undefined:
    validRange(property)?property.valueRange:undefined);
  let usable=false;
  if(property&&range&&value!==undefined&&value>=range[0]&&value<=range[1]){
    try{coercePropertyInput(property,inputValue(value));usable=true;}catch{/* Retain the device reading without rounding it. */}
  }
  return {property,range,value,text,inputValue,usable,choices,reason:reasonFor(props.absoluteInput&&property?{...props,property:{...property,code:undefined}}:props,env)};
}

function renderSlider(props: SliderProps, env: ControlEnvironment): HTMLElement {
  const temperature=props.style==='temperature'||props.style==='stepper',illumination=props.theme==='illumination';
  const roundTrack=illumination||props.roundTrack===true;
  const theme=props.theme??(props.property&&['target-humidity','relative-humidity','humidity'].includes(props.property.name)?'humidity':'');
  const className=temperature?'air-temperature-card':'native-slider-card device-slider-card slider-'+(theme??'');
  const {root,heading}=rangeCardShell(className,props.label,{
    className:temperature?'air-temperature-heading':'native-slider-heading',
    valueClass:temperature?'air-temperature-value':'native-slider-value',
  });
  const initial=sliderBinding(props,env);
  const switchState={label:'自动风',focusKey:`automatic-${initial.property?.siid}-${initial.property?.piid}`};
  const automatic=initial.property&&initial.range&&props.automatic!==undefined
    ?inlineSwitch({...switchState,checked:undefined,change:()=>{}}):undefined;
  automatic?.root.classList.add('slider-automatic');
  const automaticAction=automatic&&{button:automatic.root,text:switchState.label};
  const sync=(next:SliderProps, caption?:string)=>{
    root.classList.toggle('control-off',!!next.disabledReason);
    delete root.dataset.pending;
    root.removeAttribute('aria-busy');
    root.removeAttribute('aria-description');
    bound(root,'Slider',next.property);
    heading.setTitle(next.label);
    heading.setValue(caption);
    heading.setAction(automaticAction??next.headingAction);
  };
  if(!initial.property||!initial.range){sync(props,props.liveReadout===undefined?undefined:initial.text(props.liveReadout)); return root;}
  let lastManual:Json|undefined;
  const slider=rangeInput(temperature||props.theme==='curtain'?'':'native-slider'+
    (props.discrete?' native-discrete-slider':'')+(roundTrack||props.theme==='temperature'?' round-thumb-slider':''));
  const output=temperature?element('span','air-temperature-current'):null;
  let binding=initial;
  let currentProps=props,currentEnv=env;
  const stepper=temperature?temperatureSurface(slider,output,direction=>{
    if(!binding.property)return;
    try{currentEnv.write(binding.property,climateStepValue(binding.property,direction));}catch(error){currentEnv.error(error);}
  },props.style==='stepper'?['降低'+props.label,'升高'+props.label]:undefined):undefined;
  const outputTrack=output?.parentElement;
  if(stepper)root.append(stepper.root);
  const track=roundTrack?element('div',illumination?'round-slider-track illumination-track':'round-slider-track',slider):slider;
  let initialProgress='';
  function rangeState(next:SliderProps,nextEnv:ControlEnvironment):RangeState {
    const resolved=sliderBinding(next,nextEnv);
    const {property,range,value,text,inputValue,usable,choices,reason}=resolved;
    const bounds=range??initial.range!;
    const [min,max,step]=bounds;
    const blocked=(!usable&&!next.absoluteInput)||!!reason||!!next.locked;
    const autoSelected=next.automatic!==undefined&&isReadableValue(property)&&property.value===next.automatic;
    const reading=(position:number)=>(illumination?'亮度':'')+text(position);
    const caption=next.liveReadout!==undefined?reading(next.liveReadout):usable&&value!==undefined?
      next.style==='temperature'?String(min)+'-'+max+(next.unit??''):reading(value):undefined;
    return {bounds:[min,max,step], position:usable?value:undefined,blocked,
      paint(input,preview){
        if(!preview){
          binding=resolved;currentProps=next;currentEnv=nextEnv;
          const manualIndex=autoSelected?Math.max(0,choices.findIndex(({choice})=>choice.value===lastManual)):undefined;
          sync(next,manualIndex===undefined?caption:reading(manualIndex));
          if(automatic&&property){
            // Keep the manual setting in the view so automatic mode can display and restore it.
            if(usable&&nextEnv.device.online&&!nextEnv.busy)lastManual=property.value;
            const to=manualIndex===undefined?next.automatic:choices[manualIndex]?.choice.value;
            automatic.update({
              ...switchState,
              checked:usable||autoSelected?autoSelected:undefined,
              blocked:(!usable&&!autoSelected)||to===undefined||!!reason||!!next.locked,
              change:()=>{if(to!==undefined)nextEnv.write(property,to);},
            });
          }
          input.setAttribute('aria-label',illumination?'照明亮度':next.label);
          if(property)input.id='slider-'+property.siid+'-'+property.piid;
          if(reason&&usable)input.setAttribute('aria-description',reason);else input.removeAttribute('aria-description');
          if(output&&outputTrack){
            if(usable&&!blocked){if(!output.parentElement)outputTrack.append(output);}else output.remove();
          }
          for(const [index,direction] of ([-1,1] as const).entries()){
            let atLimit=false;
            if(usable&&!blocked&&property)try{climateStepValue(property,direction);}catch{atLimit=true;}
            if(stepper)stepper.buttons[index].disabled=blocked||atLimit;
          }
        }
        if(!usable&&!(preview&&next.absoluteInput)){
          setRangeReadout(slider);
          if(autoSelected)slider.setAttribute('aria-valuetext',switchState.label);
          slider.style.removeProperty('--fill');
          if(roundTrack)track.style.removeProperty('--round-slider-progress');
          stepper?.setFill(0);
          return;
        }
        const position=Number(input.value),displayed=preview?position:next.liveReadout??position;
        if(output)output.textContent=text(position);
        if(next.previewLabel)heading.setTitle(preview||next.style==='stepper'&&property?.pending?next.previewLabel:next.label);
        if(next.style!=='temperature')heading.setValue(reading(displayed));
        setRangeReadout(input,text(displayed));
        const progress=Math.max(0,Math.min(1,(displayed-min)/(max-min)));
        const percent=progress*100;
        if(roundTrack)track.style.setProperty('--round-slider-progress',String(progress));
        else if(stepper)stepper.setFill(percent);
        else input.style.setProperty('--fill',percent+'%');
        if(next.theme==='curtain')root.style.setProperty('--curtain-progress',percent+'%');
        if(preview)next.previewValue?.(position);
      },
      start(){initialProgress=root.style.getPropertyValue('--curtain-progress');},
      restore(){
        if(next.theme==='curtain'&&initialProgress)root.style.setProperty('--curtain-progress',initialProgress);
        next.previewValue?.(undefined);
      },
      commit(position){
        if(!property)return;
        try{nextEnv.write(property,coercePropertyInput(property,inputValue(position)));}catch(error){nextEnv.error(error);}
      },
      ended:()=>currentEnv.interactionEnded?.(),
    };
  }
  const handle=mountRange(root,slider,rangeState(props,env));
  if(props.theme==='curtain')root.append(curtainSliderSurface(slider,handle.gesture.allowed,props.curtainOpening));
  else if(props.theme==='brightness')root.append(brightnessSurface(slider,props.brightnessTone,props.endpoints));
  else if(!temperature)root.append(track);
  props.attachTrack?.(root,slider);
  type Settings={props:SliderProps;env:ControlEnvironment};
  return registerComponent({
    root,
    update(next:Settings){
      if(next.props!==currentProps||next.env!==currentEnv)handle.update(rangeState(next.props,next.env));
      next.props.attachTrack?.(root,slider);
    },
    destroy:handle.destroy,
  },JSON.stringify(['slider',initial.property.siid,initial.property.piid,className,props.label,props.discrete,props.curtainOpening,props.brightnessTone,props.endpoints,roundTrack,!!automatic]),{props,env});
}

function renderSelector(props: SelectorProps, env: ControlEnvironment): HTMLElement {
  const property = props.property;
  if(property&&props.presentation!=='options'&&!props.choiceVisible&&!props.choiceOrder&&validChoices(property)&&property.valueList!.length>1
    &&property.valueList!.every(choice=>typeof choice.value==='number')
    &&(/^(fan-level|fan-speed|wind-speed|speed-level|drying-level|ventilation-level|ventilate-level|ventilate-gear|blow-level)$/.test(property.name)
      ||/^(风速(?:档位|挡位)?|风量(?:档位|挡位)?|(?:换气|吹风|烘干)(?:档位|挡位))$/.test(props.label))){
    return renderSlider({property,label:props.label==='风速'?'风速档位':props.label,theme:'fan',discrete:true,
      disabledReason:props.disabledReason,locked:props.locked,
      choiceLabel:(description,choice)=>{
        return props.choiceLabel?.(description,choice)??choice?.localizedDescription??description;
      }},env);
  }
  const current = isReadableValue(property) ? property.valueList?.find(choice => JSON.stringify(choice.value) === JSON.stringify(property.value)) : undefined;
  const mode=modeProperty(property?.name??'',props.label);
  const label = (option:NonNullable<Property['valueList']>[number],index:number): string|undefined => {
    const translated=props.choiceLabel?.(option.description,option);
    if(mode)return deviceModeLabel(translated,option.localizedDescription,option.description);
    const fallback=`选项${index+1}`;
    return translated&&translated!=='未识别状态'?translated:deviceChoiceLabel(option.localizedDescription??option.description,fallback);
  };
  const visible=(option:NonNullable<Property['valueList']>[number])=>
    (!props.choiceOrder||props.choiceOrder(option)>=0)&&(props.choiceVisible?.(option.description)??true);
  const limitation = (env.device.sharedReadOnly ? '此共享设备只有查看权限。' : undefined)
    ?? controlReason(property, env.device.online, env.busy);
  const reason = limitation ?? props.disabledReason;
  const wrap = (card: HTMLElement) => {
    if (props.disabledReason) card.classList.add('control-off');
    return bound(card, 'Selector', property);
  };
  if (!property?.valueList?.length) {
    const card = wrap(modeCard(props.label, []));
    card.setAttribute('aria-description', reason ?? '设备描述未提供可用的选项。');
    return card;
  }
  const valid=validChoices(property);
  const order=props.choiceOrder;
  const category=mode?capabilityCategory(env.device.specType):undefined;
  const choices=property.valueList.flatMap((option,index)=>{
    const caption=label(option,index);
    return caption&&visible(option)?[{option,caption}]:[];
  });
  if(order)choices.sort((a,b)=>order(a.option)-order(b.option));
  const options=choices.map(({option, caption}) => {
    const selected = option === current;
    const glyph = props.choiceIcon?.(option.description, selected, option);
    const symbol = props.choiceSymbol?.(option.description, option);
    return {
      label: caption,
      ariaLabel: `${props.label}：${caption}`,
      focusKey: `choice-${property.siid}-${property.piid}-${JSON.stringify(option.value)}`,
      graphic: props.choiceGraphic?.(option.description) ?? (glyph?.startsWith('bath:') ? bathModeIcon(glyph.split(':')[1], selected)
        : glyph ? icon(glyph) : symbol ? element('span', 'air-speed-symbol', symbol) : modeChoiceIcon(category, option.description, caption)),
      selected,
      press: !valid || !current || reason || props.locked ? undefined : () => env.write(property, option.value),
      description:current?reason:undefined,
    };
  });
  const next={options,property,off:!!props.disabledReason};
  const handle=mountModeCard(props.label,next);
  const update=(state:typeof next)=>{
    handle.update(state);
    handle.root.classList.toggle('control-off',state.off);
    bound(handle.root,'Selector',state.property);
  };
  update(next);
  return registerComponent({root:handle.root,update},JSON.stringify(['mode',props.label,property.siid,property.piid,options.map(option=>option.focusKey)]),next);
}

// Category templates declare a tree of named controls. All brands share the
// same implementations, validation and property binding; visual profiles are props.
export function renderControl(node: ControlNode, env: ControlEnvironment): HTMLElement {
  switch (node.name) {
    case 'Power': return renderPower(node.props, env);
    case 'Slider': return renderSlider(node.props, env);
    case 'Selector': return renderSelector(node.props, env);
    case 'Status': {
      const { property, label, correction, precision, style } = node.props;
      const unit = correction?.symbol ?? node.props.unit;
      const raw = propertyReading(property);
      const shown = property && correction ? correctedReading(property,raw.value,correction) : raw.value;
      const invalid = property && raw.value != null && (correction ? shown===undefined :
        !property.valueList?.length && /^(u?int(8|16|32|64)|float|double)$/.test(property.format) &&
        !validReading(property,raw.value));
      const reading = invalid ? {value:undefined,source:'missing' as const} : {value:shown,source:raw.source};
      let value = missingReadingText;
      const decimals = decimalPlacesFor(unit ?? (property?.unit ? deviceUnit(property.unit) : undefined), property?.valueRange?.[2]);
      if (typeof reading.value === 'number' && Number.isFinite(reading.value)) value = precision == null ? formatDisplayNumber(reading.value, decimals) : reading.value.toFixed(precision);
      else if (typeof reading.value === 'boolean') value = reading.value ? '开启' : '关闭';
      else if (typeof reading.value === 'string') value = reading.value.trim() || missingReadingText;
      if(property&&reading.source!=='missing'){
        const choice=property.valueList?.find(choice=>JSON.stringify(choice.value)===JSON.stringify(reading.value));
        if(modeProperty(property.name,label)&&(property.valueList||typeof reading.value==='string'))
          value=deviceModeLabel(choice?.localizedDescription,choice?.description,
            !property.valueList&&typeof reading.value==='string'?reading.value:undefined)??missingReadingText;
        else if(choice)value=deviceChoiceLabel(choice.localizedDescription??choice.description,`状态${property.valueList!.indexOf(choice)+1}`,['status','fault'].includes(property.name)?'state':undefined);
        else value=sensorStatusLabel(node.props.serviceName,property,reading.value)??(typeof reading.value==='string'&&['status','fault','mode','occupancy-status','contact-state','charging-state','playing-state'].includes(property.name)?deviceChoiceLabel(reading.value,undefined,['status','fault'].includes(property.name)?'state':undefined):value);
      }
      const displayed = invalid ? missingReadingText : node.props.displayValue ?? value;
      const missing = displayed === missingReadingText;
      const description=reading.source==='reported'&&property?`云端记录 · ${reportedTime(property)}`:reading.source==='recent'?'最近一次读取':undefined;
      const state={
        property, readingSource:reading.source,
        label:property?devicePropertyLabel(property,label):label,value:displayed,
        unit:typeof reading.value==='number'?unit:undefined,description,
        sourceCaption:node.props.showReportedSource&&reading.source==='reported'?description:undefined,
        valueKind:typeof reading.value==='number'||missing&&!!unit?'number':'text',
      };
      const handle=readingCard(state,style?`reading-${style}`:undefined);
      const update=(next:typeof state)=>{
        handle.update(next);
        bound(handle.root,'Status',next.property);
        if(next.description)handle.root.setAttribute('aria-description',next.description);
        handle.root.dataset.valueKind=next.valueKind;
        handle.root.dataset.readingSource=next.readingSource;
      };
      update(state);
      return registerComponent({root:handle.root,update},JSON.stringify(['status',property?.siid,property?.piid,label,style]),state);
    }
    case 'Container': return element('div', node.props.className ?? '', ...node.items.map(item => renderControl(item, env)));
  }
}
