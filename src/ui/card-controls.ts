import type {CardControl,HomeCardPresentation,HomeCardStatus,Json} from '../types';
import type {PluginCardSnapshot} from '../plugin-card-snapshot';
import {icon} from '../icons';
import {reportCardLayout} from './card-metrics';
import {updateCardControls as paint,type CardReading} from '../ui-kit/cards/card-controls';
export {fitCardControls,cancelCardControls,expectCardTemplate,settleCardTemplate} from '../ui-kit/cards/card-controls';

/** Converts a Plugin API v3 snapshot's `largePresentation` + `largeState` into the shared `HomeCardPresentation`. */
export function pluginLargeCardPresentation(snap:PluginCardSnapshot,previewCaption?:(value?:number)=>void):HomeCardPresentation|undefined{
 const lp=snap.largePresentation;
 if(!lp)return undefined;
 const ls=snap.largeState;
 const online=snap.connection==='connected';
 if(lp.kind==='readings'){
  const items=ls?.readings;
  if(!items||items.length<2)return undefined;
  const controls:CardControl[]=items.map(r=>({
   id:r.id,
   kind:'reading',
   label:r.label,
   value:r.text,
   state:r.text,
   enabled:true,
   options:[],
   range:null,
   reason:null,
  }));
  return {
   did:snap.cardId,
   revision:snap.revision,
   templateId:`plugin-v3:${snap.pluginId}:readings`,
   headerControl:null,
   rows:[controls.map(c=>c.id)],
   controls,
  };
 }
 const controlId=lp.action??lp.prop??'large-control';
 const min=ls?.min??lp.min;
 const max=ls?.max??lp.max;
 const step=ls?.step??lp.step??1;
 const unit=ls?.unit??lp.unit??'';
 if(typeof min!=='number'||typeof max!=='number'||!Number.isFinite(min)||!Number.isFinite(max)||max<=min){
  return undefined;
 }
 const value=typeof ls?.value==='number'&&Number.isFinite(ls.value)?ls.value:null;
 const kind:CardControl['kind']=lp.kind==='stepper'?'stepper':'slider';
 const appearance:CardControl['appearance']=
  lp.kind==='brightness'?'white-brightness'
  :lp.kind==='curtain'?'curtain-position'
  :undefined;
 return {
  did:snap.cardId,
  revision:snap.revision,
  templateId:`plugin-v3:${snap.pluginId}:${lp.kind}`,
  headerControl:null,
  rows:[[controlId]],
  controls:[{
   id:controlId,
   kind,
   appearance,
   absoluteInput:true,
   ...(previewCaption?{previewCaption}:{}),
   label:lp.label??snap.name,
   value,
   enabled:online,
   options:[],
   range:{min,max,step,unit},
   reason:null,
  }],
 };
}

function cardReading(control:CardControl,status?:HomeCardStatus|null):CardReading|undefined{
 if(control.kind!=='reading')return;
 const unit=control.readingUnit;
 if(control.appearance!=='sensor-reading'||unit===undefined)return control.state?{text:control.state}:undefined;
 const {value,hourlyReading}=control;
 const valid=(n:unknown):n is number=>typeof n==='number' && Number.isFinite(n) && (unit!=='%' || n>=0 && n<=100);
 if(valid(value))return {text:`${value.toFixed(1)}${unit}`};
 if(hourlyReading && valid(hourlyReading.low) && valid(hourlyReading.high) && hourlyReading.low<=hourlyReading.high){
  const low=hourlyReading.low.toFixed(1),high=hourlyReading.high.toFixed(1);
  return {text:low===high?`${high}${unit}`:`${low}–${high}${unit}`};
 }
 const field=status?.fields?.find(field=>field.id===control.fieldId&&field.visible&&!field.writable);
 if(field?.text && field.format?.unit?.trim()===unit.trim() && field.format.divisor==null &&
    valid(field.value)){
  return {text:`${field.value.toFixed(1)}${unit}`,source:field.live||field.liveAt!=null?'上次读取':undefined};
 }
}

export function updateCardControls(card:HTMLElement,presentation:HomeCardPresentation|undefined,activate:(id:string,value:Json)=>void,interactive=true,reported?:HomeCardStatus|null):void{
 const status=reported?.did===presentation?.did?reported:undefined;
 const readings=new Map(presentation?.controls.filter(control=>control.kind==='reading').map(control=>[control.id,cardReading(control,status)]));
 paint(card,presentation,activate,icon,interactive,id=>readings.get(id));
 reportCardLayout(card);
}
