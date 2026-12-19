import {element,button} from './dom';
import type {QrView} from '../types';
import {qrImage} from './qr-image';

export interface LoginPageProps {
  qrState:string;qr?:QrView;
  startQr:()=>void;cancelQr:()=>void;
  temporary?:boolean;localUnavailable?:boolean;temporaryQr?:()=>void;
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
  if(p.temporary||p.temporaryQr){
    root.classList.add('account-login-mac');
    const notice=element('p','account-scan-status login-session-notice',p.localUnavailable
      ?'无法加密保存，仅本次登录有效。'
      :p.temporary?'临时登录，退出应用后需重新扫码。':'登录状态加密保存在这台 Mac 上，更新应用后需重新扫码。');
    notice.setAttribute('role','status');qr.append(notice);
  }
  if(p.qrState==='ready'){
    if(!p.temporary&&!p.temporaryQr)qr.append(element('p','account-scan-status','等待扫码确认'));
    qr.append(button('刷新二维码','account-primary login-action',p.startQr));
  }else{
    const title=p.temporary?'临时扫码登录':p.qrState==='expired'||p.qrState==='error'?'重新获取二维码':'获取登录二维码';
    const start=button(title,'account-primary login-action',p.startQr);
    start.disabled=p.qrState==='loading';qr.append(start);
  }
  const actions=element('div','login-actions');
  if(p.temporaryQr&&p.qrState!=='loading')actions.append(button('临时扫码登录','account-cancel login-temporary',p.temporaryQr));
  if(p.qrState==='ready'||p.qrState==='loading')actions.append(button('取消登录','account-cancel login-cancel',p.cancelQr));
  if(actions.childElementCount)qr.append(actions);
  card.append(qr);
  content.append(card);root.append(art,content);return root;
}
