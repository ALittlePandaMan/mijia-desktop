import {element,button} from './dom';
import type {QrView} from '../types';
import {qrImage} from './qr-image';

export interface LoginPageProps {
  qrState:string;qr?:QrView;
  startQr:()=>void;cancelQr:()=>void;
  temporary?:boolean;keychainUnavailable?:boolean;temporaryQr?:()=>void;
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
  const qr=element('div','account-qr',element('h2','','扫码登录'));
  const imageBox=element('div','account-qr-image-box');imageBox.setAttribute('aria-live','polite');
  if(p.qrState==='ready'&&p.qr){
    imageBox.append(qrImage(p.qr.qrDataUrl));
  }else imageBox.append(qrIcon(),element('span','',p.qrState==='loading'?'正在获取二维码…':'获取登录二维码'));
  qr.append(imageBox);
  if(p.temporary){
    const notice=element('p','account-scan-status login-session-notice',
      p.keychainUnavailable?'钥匙串不可用。退出应用后需重新扫码。':'临时登录仅在本次运行期间有效。');
    notice.setAttribute('role','status');qr.append(notice);
  }
  if(p.qrState==='ready')qr.append(element('p','account-scan-status','等待扫码确认'),button('刷新二维码','account-primary login-action',p.startQr));
  else{
    const title=p.temporary?'临时扫码登录':p.qrState==='expired'||p.qrState==='error'?'重新获取二维码':'获取登录二维码';
    const start=button(title,'account-primary login-action',p.startQr);
    start.disabled=p.qrState==='loading';qr.append(start);
  }
  if(p.qrState==='ready'||p.qrState==='loading')qr.append(button('取消登录','account-cancel',p.cancelQr));
  else if(p.temporaryQr)qr.append(button('临时扫码登录','account-cancel login-temporary',p.temporaryQr));
  card.append(qr);
  content.append(card);root.append(art,content);return root;
}
