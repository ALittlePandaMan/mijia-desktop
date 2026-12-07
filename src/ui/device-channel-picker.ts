import {segmentedButtons} from '../ui-kit/controls/segmented-tabs';

interface ChannelChoice {
 id:number;
 label:string;
 selected:boolean;
 status?:string;
 select:()=>void;
}

export function deviceChannelPicker(kind:'airer'|'washer',choices:readonly ChannelChoice[]):HTMLElement {
 const washer=kind==='washer';
 const kindName=washer?'washer-drum':'airer-rail';
 return segmentedButtons<number|undefined>(choices.map(choice=>({
  value:choice.id,label:choice.label,focusKey:`${kindName}-${choice.id}`,description:choice.status,
  data:washer?{drum:String(choice.id)}:undefined,
 })),{
  label:washer?'选择洗衣筒':'晾杆选择',role:'group',
  className:`device-channel-picker ${washer?'washer-drums':'airer-rail-picker'}`,
  buttonClass:`device-channel-choice ${washer?'washer-drum':'airer-rail-choice'}`,
 },{
  value:choices.find(choice=>choice.selected)?.id,disabled:false,
  select:id=>choices.find(choice=>choice.id===id)?.select(),
 }).root;
}
