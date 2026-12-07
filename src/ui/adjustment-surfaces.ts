import './adjustment-surfaces.css';
import {icon,type IconName} from '../icons';
import {brightnessSurface as brightness,temperatureSurface as temperature} from '../ui-kit/controls/adjustment-surfaces';
import type {BrightnessTone} from '../ui-kit/controls/adjustment-surfaces';
export {bindRangeInteraction,curtainSliderSurface,setRangeReadout,type BrightnessTone} from '../ui-kit/controls/adjustment-surfaces';

export function temperatureSurface(slider:HTMLInputElement,output:HTMLElement|null,step:(direction:-1|1)=>void,
  labels:readonly [string,string]=['降低目标温度','升高目标温度']){
  return temperature(slider,output,step,labels,direction=>icon(direction<0?'minus':'plus'));
}

export function brightnessSurface(slider:HTMLInputElement,tone:BrightnessTone='white',endpoints:readonly [IconName,IconName]=['light','sun']):HTMLElement{
  return brightness(slider,tone,[icon(endpoints[0]),icon(endpoints[1])]);
}
