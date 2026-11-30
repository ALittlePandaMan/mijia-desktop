import {button,element} from './dom';
import {notice} from './notice';

function detailStatusStage(name:string,back:()=>void,backLabel:string,content:HTMLElement,loading:boolean):HTMLElement {
  const cancel=button('','page-icon-button',back,'back');
  cancel.setAttribute('aria-label',backLabel);
  cancel.dataset.focusKey='device-opening-back';
  const page=element('section',loading?'device-page device-page-loading device-page-opening':'device-page',
    element('header','device-page-header',cancel,element('div','device-page-title',element('h2','',name))),
    element('div','device-page-scroll',content));
  page.setAttribute('aria-label',name);
  return element('div','device-stage',page);
}

export function deviceOpeningStage(name:string,back:()=>void,backLabel='返回家庭'):HTMLElement {
  return detailStatusStage(name,back,backLabel,deviceLoading(undefined,name),true);
}

export function deviceReadErrorStage(name:string,message:string,back:()=>void,retry:()=>void):HTMLElement {
  const content=element('div','device-reading-error',notice({tone:'error',title:message}),button('重试','button button-secondary',retry));
  return detailStatusStage(name,back,'返回家庭',content,false);
}

export function deviceWait(_artwork?:()=>HTMLElement,name='设备',compact=true):HTMLElement{return deviceLoading(undefined,name,compact);}

/** A quiet three-dot indicator; loading never displays a substitute device icon. */
export function deviceLoading(_artwork:HTMLElement|undefined,name:string,compact=false):HTMLElement {
  const view=element('div','device-loading');
  view.setAttribute('role','status');
  view.setAttribute('aria-label',`正在加载${name}`);
  view.setAttribute('aria-busy','true');
  view.dataset.deviceLoading='true';
  view.classList.toggle('device-loading-compact',compact);
  const dots=element('span','device-loading-dots',element('i'),element('i'),element('i'));
  dots.setAttribute('aria-hidden','true');
  view.append(dots);
  return view;
}
