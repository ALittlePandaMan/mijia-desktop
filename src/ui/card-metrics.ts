import {applyCardMetrics as applyMetrics} from '../ui-kit/cards/card-metrics';
import type {CardSize} from '../card-size';
import {fitCardControls} from '../ui-kit/cards/card-controls';
export {cardMetrics,cancelCardMetrics} from '../ui-kit/cards/card-metrics';

const layouts=new WeakMap<HTMLElement,string>();
export function reportCardLayout(card:HTMLElement){
  if(card.dataset.cardSize!=='large'){layouts.delete(card);return;}
  queueMicrotask(()=>{
    if(!card.isConnected||card.dataset.cardSize!=='large'||card.classList.contains('card-template-waiting'))return;
    const layout=card.querySelector('.camera-card-preview')?'camera':
      !card.classList.contains('has-card-template')?'fallback':
      card.classList.contains('card-template-compact')?'compact':'normal';
    if(layout===layouts.get(card))return;
    layouts.set(card,layout);
    card.dispatchEvent(new CustomEvent('rendered-large-card',{bubbles:true,detail:layout}));
  });
}
export function applyCardMetrics(card:HTMLElement,width:number,height:number,size:CardSize,animate=false,actual?:{width:number;height:number}) {
  applyMetrics(card,width,height,size,animate,actual,fitCardControls);
  reportCardLayout(card);
}
