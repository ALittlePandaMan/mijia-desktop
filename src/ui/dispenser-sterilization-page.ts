import {dialogPanel} from '../ui-kit/overlays/modal';
import {describeOperation} from './operation-feedback';
import {deviceSurfaces} from './device-surfaces';
import {missingReadingText} from '../logic';
import type {Device,DevicePanel} from '../types';import {DispenserSterilization,sterilizationState,sterilizationReason} from '../dispenser-sterilization';import {element,button} from './dom';import {deviceLoading} from './device-loading';
interface Props{device:Device;panel:DevicePanel;commands:DispenserSterilization;cached:boolean;busy:boolean;artwork:()=>HTMLElement;back:()=>void;changed:()=>void;start:()=>void;stop:()=>void;refresh:()=>void;error?:string}
export function dispenserSterilizationPage(p:Props):HTMLElement{
 const c=p.commands,s=sterilizationState(p.panel),working=s.status===4,finished=s.status===6,stopped=s.status===5,reason=sterilizationReason(p.device,p.panel,p.cached,working?'stop':'start'),blocked=p.busy||c.pending||c.blocked||!!reason;
 const stage=element('div','device-stage'),page=element('section','device-page page-dispenser-sterilization'),header=element('header','device-page-header'),back=button('','page-icon-button',p.back,'back');back.setAttribute('aria-label','返回管线机设置');header.append(back,element('div','device-page-title',element('h2','','管路高温杀菌')));stage.append(page);page.append(header);
 const body=element('div','device-page-scroll dispenser-sterilization-body');page.append(body);
 if(working||finished||stopped){const progress=finished?100:s.progress;const n=element('div','sterilization-progress',element('strong',progress===null?'reading-unavailable':'',String(progress??missingReadingText)),progress===null?null:element('span','','%'));n.setAttribute('role','status');n.setAttribute('aria-label',finished?'高温杀菌已完成':progress===null?'冲洗进度':`冲洗进度${progress}%`);body.append(n,element('p','sterilization-title',finished?'高温杀菌已完成\n请点击出水键,等待废水排空':stopped?'高温杀菌已终止\n请点击出水键,等待废水排空':'冲洗中…'));}
 else{const art=element('div','sterilization-artwork');art.innerHTML=illustration();body.append(art,element('p','sterilization-title','冲洗设备管路，有效保障出水水质'),element('p','sterilization-tip','出水口下方放置大于2L的接水容器后，点击开始'));}
 if(reason&&!finished&&!stopped){const note=element('p','sterilization-reason',reason);note.setAttribute('role','status');body.append(note);}describeOperation(page,c.message||p.error);
 const footer=element('footer','sterilization-footer'),action=button(finished||stopped?'好的':working?'终止':'开始',`sterilization-action${working?' stop':''}`,()=>{if(finished||stopped){p.back();return;}if(blocked)return;if(working){c.confirming=true;p.changed();}else p.start();});action.disabled=!(finished||stopped)&&blocked;footer.append(action);page.append(footer);
 if(c.confirming){
  const close=()=>{c.confirming=false;p.changed();};
  const confirm=button('确定','',()=>{c.confirming=false;p.stop();});
  confirm.disabled=blocked||!working;
  page.append(dialogPanel({backdropClass:'sterilization-confirm-backdrop',className:'sterilization-confirm',
   label:'终止冲洗？',actions:[button('取消','',close),confirm],close}));
 }
 if(c.opening.showing)page.append(element('div','dispenser-pending',deviceLoading(p.device.name)));return deviceSurfaces(stage);
}
// Independently drawn preparation graphic; no vendor image is distributed.
function illustration():string{return '<svg viewBox="0 0 200 200" aria-hidden="true"><defs><linearGradient id="steri-clean" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#16bff0"/><stop offset="1" stop-color="#94e2f0"/></linearGradient></defs><rect x="96" y="63" width="74" height="74" rx="12" transform="rotate(45 133 100)" fill="url(#steri-clean)" opacity=".5"/><rect x="35" y="48" width="104" height="104" rx="17" transform="rotate(45 87 100)" fill="url(#steri-clean)" opacity=".85"/></svg>'; }
