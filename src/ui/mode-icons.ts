import {badgeGlyphIcon,icon,officialIcon,type IconName} from '../icons';
import {officialIconAssets} from '../mijia-icon-assets';

const normalize=(value:string)=>value.trim().toLowerCase().replace(/[\s_/-]+/g,'');
const fridgePresets:Readonly<Record<string,string>>={
  smart:'fridge:smart',auto:'fridge:smart',智能:'fridge:smart',自动:'fridge:smart',
  quickcooling:'fridge:cool',速冷:'fridge:cool',quickfrozen:'fridge:freeze',quickfreezing:'fridge:freeze',速冻:'fridge:freeze',
  cool:'std:Cool',冷藏:'std:Cool',deepcold:'std:DeepCold',
  premium:'fridge:premium',臻品:'fridge:premium',maternalinfantproducts:'fridge:maternal',母婴:'fridge:maternal',
  zerodegree:'fridge:freeze',零度:'fridge:freeze',quiet:'std:FridgeQuietMode',silent:'std:FridgeQuietMode',静音:'std:FridgeQuietMode',
};

// These artwork files include colored discs. Mask the preset symbols so the
// shared mode card still supplies the contrast and the selection color.
const kitchenBadges={
  boiling_water:{background:84,viewBox:[29,23,62,68]},
  make_tea:{background:83,viewBox:[26,27,68,68]},
  mix_milk:{background:98,viewBox:[26,24,68,72]},
};
const kitchenModes=[
  ['boiling_water',/^(?:烧水|开水|煮沸|火锅|boiled|boiling|boil|boilwater|boilingwater|heatwater|hotpot)$/],
  ['make_tea',/^(?:[\u3400-\u9fff]*茶|陈皮|(?:herbal|fruit|black|red|green|dark|scented|strong|light|flower|make)?tea|driedtangerinepeel)$/],
  ['mix_milk',/^(?:温奶|温牛奶|冲奶|冲泡奶粉|mixmilk|warmmilk|boiledmilk|powderedmilk)$/],
] as const;

export function presetModeIcon(category:string|undefined,description:string,label:string):SVGSVGElement|undefined {
  const keys=[normalize(description),normalize(label)];
  if(category==='fridge'||category==='refrigerator'){
    const key=keys.find(value=>Object.hasOwn(fridgePresets,value));
    if(key)return officialIcon(fridgePresets[key]);
  }
  if(keys.some(key=>key==='ai'||key==='ai智能'))return officialIcon('std:ModeAI');
  if(!category||!['health-pot','teabar','kettle','water-dispenser','induction-cooker'].includes(category))return;
  const preset=kitchenModes.find(([,pattern])=>keys.some(key=>pattern.test(key)))?.[0];
  if(!preset)return;
  const name='dispenser:icon:'+preset,art=kitchenBadges[preset];
  return badgeGlyphIcon({...officialIconAssets[name],viewBox:art.viewBox},name,'red',art.background,'');
}

export function modeChoiceIcon(category:string|undefined,description:string,label:string):SVGSVGElement {
  const preset=presetModeIcon(category,description,label);
  if(preset)return preset;
  const text=description+' '+label;
  let glyph:IconName='menu';
  if(/手动|自定义|manual|custom/i.test(text))glyph='edit';
  else if(/清洁|消毒|除菌|clean|disinfect|steriliz/i.test(text))glyph='refresh';
  else if(/定时|倒计时|预约|timer|timing|schedule|countdown/i.test(text))glyph='clock';
  else if(/防冻|制冷|冷风|解冻|freeze|cool|frost/i.test(text))glyph='snowflake';
  else if(/烘干|快干|快烘|柔烘|蒸|炒菜|dry|baking|steam|stir.*fry/i.test(text))glyph='wind';
  else if(/加热|恒温|取暖|暖风|采暖|保温|煎炸|heat|warm|maintain|fry/i.test(text))glyph='sun';
  else if(/节能|省电|自然风|eco|energy|natural/i.test(text))glyph='leaf';
  else if(/睡眠|静音|sleep|silent|quiet/i.test(text))glyph='moon';
  else if(/除湿|加湿|湿润|汤|粥|酸奶|humid|soup|porridge|simmer|yogurt/i.test(text))glyph='droplet';
  else if(/送风|循环风|风速|fan|wind/i.test(text))glyph='fan';
  else if(/关闭|停止|\boff\b|\bstop\b/i.test(text))glyph='power';
  else if(/智能|自动|smart|auto/i.test(text))glyph='refresh';
  return icon(glyph);
}
