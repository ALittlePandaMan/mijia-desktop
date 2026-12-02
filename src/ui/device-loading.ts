import {button,element} from './dom';

export function deviceDetailHeader(name:string,back:()=>void,backLabel:string,backFocusKey='device-opening-back'):HTMLElement {
  const cancel=button('','page-icon-button',back,'back');
  cancel.setAttribute('aria-label',backLabel);
  cancel.dataset.focusKey=backFocusKey;
  return element('header','device-page-header',cancel,element('div','device-page-title',element('h2','',name)));
}

function detailStatusStage(name:string,back:()=>void,backLabel:string,content:HTMLElement,loading:boolean,backFocusKey?:string):HTMLElement {
  const page=element('section',loading?'device-page device-page-loading device-page-opening':'device-page',
    deviceDetailHeader(name,back,backLabel,backFocusKey),element('div','device-page-scroll',content));
  page.setAttribute('aria-label',name);
  return element('div','device-stage',page);
}

export function deviceOpeningStage(name:string,back:()=>void,backLabel='返回家庭',backFocusKey?:string):HTMLElement {
  return detailStatusStage(name,back,backLabel,deviceLoading(name),true,backFocusKey);
}

export function deviceUnavailableStage(name:string,message:string,back:()=>void,backLabel:string,backFocusKey?:string):HTMLElement {
  const status=element('p','device-reading-status',message);
  status.setAttribute('role','status');
  return detailStatusStage(name,back,backLabel,status,false,backFocusKey);
}

/** A quiet three-dot indicator; loading never displays a substitute device icon. */
export function deviceLoading(name:string,compact=false):HTMLElement {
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
