import {element,button} from './dom';
import {dropdownSelect} from './dropdown';
import type {QrView} from '../types';
import {qrImage} from './qr-image';

export interface LoginPageProps {
  qrState:string;qr?:QrView;
  region:string;
  regions:readonly (readonly [string,string])[];
  changeRegion:(region:string)=>void;
  startQr:()=>void;cancelQr:()=>void;
}
function qrIcon():SVGSVGElement {
  const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');svg.setAttribute('viewBox','0 0 32 32');svg.setAttribute('aria-hidden','true');
  svg.innerHTML='<g fill="none" stroke="currentColor" stroke-width="3"><path d="M3 3h9v9H3zM20 3h9v9h-9zM3 20h9v9H3zM20 18v6h9v5h-9M28 17v2"/></g>';
  return svg;
}
export function loginPage(p:LoginPageProps):HTMLElement {
  const root=element('main','login-screen account-login');
  const art=element('aside','account-art');art.setAttribute('aria-hidden','true');
  const content=element('section','account-layout');
  const card=element('section','account-login-content');card.setAttribute('aria-label','扫码登录');
  const region=element('div','account-region');
  const select=dropdownSelect({
    label:'服务器地区',
    options:p.regions.map(([value,label])=>({value,label})),
    value:p.region,
    className:'account-region-select',
    change:value=>p.changeRegion(value),
  });
  select.disabled=p.qrState==='loading';
  region.append(select);
  const qr=element('div','account-qr',element('h2','','扫码登录'));
  const imageBox=element('div','account-qr-image-box');imageBox.setAttribute('aria-live','polite');
  if(p.qrState==='ready'&&p.qr){
    imageBox.append(qrImage(p.qr.qrDataUrl));
  }else imageBox.append(qrIcon(),element('span','',p.qrState==='loading'?'正在获取二维码…':'获取登录二维码'));
  qr.append(imageBox);
  if(p.qrState==='ready')qr.append(element('p','account-scan-status','等待扫码确认'),button('刷新二维码','account-primary login-action',p.startQr));
  else{
    const start=button(p.qrState==='expired'||p.qrState==='error'?'重新获取二维码':'获取登录二维码','account-primary login-action',p.startQr);
    start.disabled=p.qrState==='loading';qr.append(start);
  }
  if(p.qrState==='ready'||p.qrState==='loading')qr.append(button('取消登录','account-cancel',p.cancelQr));
  card.append(qr);
  content.append(region,card);root.append(art,content);return root;
}
