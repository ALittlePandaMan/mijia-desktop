import '../src/style.css';
import '../src/theme.css';
import '../src/ui/settings-page.css';
import { element } from '../src/ui/dom';
import { deviceSurfaces } from '../src/ui/device-surfaces';
import { fryerWarmRow,fryerValuePicker } from '../src/ui/fryer-page';
import { washerParameterRow,washerParameterChoices } from '../src/ui/washer-page';
import { settingsSwitch } from '../src/ui/settings-content';

const idle=()=>{};
const mark=(node:HTMLElement,key:string)=>{node.dataset.measure=key;return node;};
const warm=fryerWarmRow(true,idle,false);
mark(warm.querySelector<HTMLElement>('.fryer-switch')!,'phase2-fryer-track');
const washer=washerParameterRow({id:'silent',label:'夜间洗涤',value:true,disabled:false,press:idle});
mark(washer.querySelector<HTMLElement>('.washer-parameter-toggle')!,'phase2-washer-track');
const auto=mark(settingsSwitch('自动检查更新',true,idle),'phase2-about-track');
const settings=element('div','settings-page',element('div','settings-scroll',
 element('div','settings-row',element('span','','监控模式'),
  mark(settingsSwitch('监控模式',true,idle),'phase2-settings-track')),
 element('div','settings-about-auto-check',auto)));
const overlayCase=new URLSearchParams(location.search).get('case');
const content=element('div','device-page-scroll',warm,washer);
const page=element('section','device-page page-fryer',content);
if(overlayCase==='temperature'||overlayCase==='parameter'){
 const dialog=overlayCase==='temperature'
  ?fryerValuePicker({kind:'temperature',value:180,range:[100,200,5],format:value=>value+'°',apply:idle,close:idle})
  :washerParameterChoices('漂洗次数',[{value:1,label:'1 次'},{value:2,label:'2 次'}],1,idle,idle);
 mark(dialog.querySelector<HTMLElement>('[role=dialog]')!,'phase2-dialog');
 page.append(dialog);
}
document.getElementById('app')!.append(deviceSurfaces(element('div','device-stage',page)),settings);
document.body.dataset.surfaceReady=overlayCase??'switches';
