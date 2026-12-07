import type {CardControl,HomeCardPresentation,HomeCardStatus,Json} from '../types';
import {icon} from '../icons';
import {updateCardControls as paint,type CardReading} from '../ui-kit/cards/card-controls';
export {fitCardControls,cancelCardControls} from '../ui-kit/cards/card-controls';

function cardReading(control:CardControl,status?:HomeCardStatus|null):CardReading|undefined{
 if(control.kind!=='reading')return;
 const unit=control.readingUnit;
 if(control.appearance!=='sensor-reading'||unit===undefined)return control.state?{text:control.state}:undefined;
 const {value,hourlyReading}=control;
 if(typeof value==='number'&&Number.isFinite(value))return {text:`${value.toFixed(1)}${unit}`};
 if(hourlyReading){
  const low=hourlyReading.low.toFixed(1),high=hourlyReading.high.toFixed(1);
  return {text:low===high?`${high}${unit}`:`${low}–${high}${unit}`};
 }
 const field=status?.fields?.find(field=>field.id===control.fieldId&&field.visible&&!field.writable);
 if(field?.text&&typeof field.value==='number'&&Number.isFinite(field.value)){
  return {text:`${field.value.toFixed(1)}${unit}`,source:field.live||field.liveAt!=null?'上次读取':'云端记录'};
 }
}

export function updateCardControls(card:HTMLElement,presentation:HomeCardPresentation|undefined,activate:(id:string,value:Json)=>void,interactive=true,reported?:HomeCardStatus|null):void{
 const status=reported?.did===presentation?.did?reported:undefined;
 const readings=new Map(presentation?.controls.filter(control=>control.kind==='reading').map(control=>[control.id,cardReading(control,status)]));
 paint(card,presentation,activate,icon,interactive,id=>readings.get(id));
}
