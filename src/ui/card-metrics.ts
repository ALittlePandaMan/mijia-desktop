import {applyCardMetrics as applyMetrics} from '../ui-kit/cards/card-metrics';
import type {CardSize} from '../card-size';
import {fitCardControls} from './card-controls';
export {cardMetrics,cancelCardMetrics} from '../ui-kit/cards/card-metrics';

export function applyCardMetrics(card:HTMLElement,width:number,height:number,size:CardSize,animate=false,actual?:{width:number;height:number}) {
  applyMetrics(card,width,height,size,animate,actual,fitCardControls);
}
