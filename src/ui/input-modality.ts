import {directInput} from './touch-input';
import './input-modality.css';

// A tablet may have a connected mouse. Switch on physical pointer input,
// not compatibility mouse events synthesized after lifting a finger.
function modality(event:PointerEvent){
  const root=document.documentElement;
  if(event.pointerType==='mouse')root.removeAttribute('data-direct-input');
  else if(directInput(event))root.toggleAttribute('data-direct-input',true);
}
if(typeof document!=='undefined')for(const event of ['pointerdown','pointermove'] as const)
  document.addEventListener(event,modality,{passive:true,capture:true});
