import {api} from '../api';
import {feedbackCamera} from '../feedback-camera';
import {icon} from '../icons';
import type {Device,Home,HomeSnapshot} from '../types';
import {actionFooter,footerButton} from '../ui-kit/layout/action-footer';
import {mountModal} from '../ui-kit/overlays/modal';
import {deviceArtwork} from './device-artwork';
import {button,element as el} from './dom';
import {dropdownSelect} from './dropdown';
import {encodePicture,picture,readPicture,redactCanvas} from './feedback-images';
import './device-feedback.css';

const categories={connection:'连接异常',function:'功能异常',missing:'功能缺失',other:'其他'};
type Category=keyof typeof categories;
type Draft={category?:Category;text:string;images:string[];requestId?:string};
const paths:Record<Category,string>={
 connection:'M3 3l18 18M2 9q2-2 5-3m4-1q6-1 11 4M5 13q3-3 6-3m5 1 3 2M9 17q3-3 6 0M12 20h.01',
 function:'M3 6h4m4 0h10M3 12h11m4 0h3M3 18h4m4 0h10M7 6a2 2 0 1 0 4 0 2 2 0 1 0-4 0M14 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0M7 18a2 2 0 1 0 4 0 2 2 0 1 0-4 0',
 missing:'M6 4h12q2 0 2 2v12q0 2-2 2H6q-2 0-2-2V6q0-2 2-2M8 12h8',
 other:'M5 12h.5m6.25 0h.5m6.25 0h.5'
};
function categoryIcon(key:Category){
 const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');
 svg.setAttribute('viewBox','0 0 24 24');
 const path=document.createElementNS(svg.namespaceURI,'path');
 path.setAttribute('d',paths[key]);svg.append(path);
 return el('span','fb-disc',svg);
}
function privateText(text:string){
 return /https?:\/\/|www\.|[\w.+-]+@[\w.-]+\.[a-z]+|(?:\d{1,3}\.){3}\d{1,3}|(?:[a-f\d]{2}[:-]){5}[a-f\d]{2}|\d{9,}|(?:token|password|ssid|cookie|signature|secret|(?:u|d)id|密码|密钥|手机号)\s*[:=：]|[a-z0-9_-]{32}/i.test(text);
}
const room=(d:Device)=>d.roomName||'未分配房间';
export function openDeviceFeedback(home:Home|undefined,snapshot:HomeSnapshot|undefined,current:()=>boolean,done:()=>void){
 const dialog=el('section','feedback-dialog');
 const drafts=new Map<string,Draft>();
 const devices=snapshot&&home?.id===snapshot.homeId?snapshot.devices:[];
 const app=document.getElementById('app');
 const wasInert=app?.inert??false;
 let selected='',query='',scroll=0,revision=0,closed=false,previewId='',editorBack:(()=>void)|undefined;
 const cancelPreview=()=>{
  if(previewId)void api.cancelFeedback(previewId).catch(()=>{});
  previewId='';
 };
 function close(){
  if(closed)return;
  closed=true;revision++;cancelPreview();drafts.clear();dialog.replaceChildren();root.remove();if(app)app.inert=wasInert;done();
 }
 const {root}=mountModal({dialog,labelledBy:'feedback-heading',close:()=>editorBack?editorBack():close(),
  backdropClass:'ui-modal-backdrop feedback-backdrop',dismissBackdrop:false,
  initial:()=>dialog.querySelector('input[type=search]')});
 function valid(version:number){return !closed&&version===revision&&current();}
 function stage(title:string,back?:()=>void){
  editorBack=undefined;
  const heading=el('h2','',title);heading.id='feedback-heading';
  const previous=back?button('','fb-icon',back,'back'):null;
  previous?.setAttribute('aria-label','返回');
  const content=el('div','fb-content');
  dialog.replaceChildren(el('header','fb-header',previous,heading,button('','fb-icon',close,'close')),content);
  dialog.focus({preventScroll:true});
  return {content,version:++revision};
 }
 function choose(focus?:Device){
  cancelPreview();
  const {content}=stage('问题反馈');
  const rooms=new Map(home?.rooms?.map(r=>[r.id,r.name]));
  for(const device of devices)if(!rooms.has(device.roomId))rooms.set(device.roomId,room(device));
  const count=el('small');
  const grid=el('div','fb-grid');
  const search=el('input');search.type='search';search.value=query;
  search.placeholder='搜索设备名称或房间';search.setAttribute('aria-label',search.placeholder);
  const options=[{label:'全屋',value:''},...Array.from(rooms,([id,label])=>({value:'room-'+id,label}))];
  const select=dropdownSelect({label:'选择房间',value:selected,options,change:id=>{selected=id;refresh();}});
  content.classList.add('fb-picker');
  content.append(el('div','fb-row',el('h3','','我的设备'),count,select),el('label','fb-search',icon('search'),search),grid);
  function refresh(){
   const needle=query.trim().toLowerCase();
   const matches=devices.filter(d=>(!selected||'room-'+d.roomId===selected)&&
    [d.name,d.model,room(d)].some(s=>s.toLowerCase().includes(needle)));
   count.textContent=matches.length+' 台设备';
   grid.replaceChildren();
   for(const d of matches){
    const card=button('','fb-device',()=>{scroll=content.scrollTop;edit(d);});
    card.append(deviceArtwork(d),el('strong','',d.name),el('small','',room(d)));
    grid.append(card);
    if(d===focus)card.focus({preventScroll:true});
   }
   if(!matches.length)grid.append(el('p','fb-empty',devices.length?'暂无匹配设备':'暂无设备'));
  }
  search.oninput=()=>{query=search.value;refresh();};
  refresh();content.scrollTop=focus?scroll:0;
 }
 function identity(d:Device){
  return el('section','fb-card fb-identity',deviceArtwork(d),el('div','',el('h3','',d.name),el('small','',[home?.name,room(d)].filter(Boolean).join(' · '))));
 }
 function edit(d:Device){
  cancelPreview();
  const {content,version}=stage('设备反馈',()=>choose(d));
  const draft:Draft=drafts.get(d.did)??{text:'',images:[]};
  drafts.set(d.did,draft);
  const types=el('div','fb-types');
  const thumbnails=el('div','fb-images');
  const text=el('textarea');text.placeholder='请描述问题发生时的操作和实际现象';text.maxLength=500;
  text.setAttribute('aria-label','问题描述');text.required=true;text.value=draft.text;
  const counter=el('small');
  const error=el('p','fb-error');error.setAttribute('role','alert');
  const file=el('input');file.type='file';file.multiple=true;file.accept='image/png,image/jpeg,image/webp';file.hidden=true;
  const plus=button('','fb-icon',()=>file.click(),'plus');plus.setAttribute('aria-label','添加截图');
  const submit=footerButton('点击反馈',()=>{void preview();},'primary');
  let busy=false;
  function sync(){
   plus.disabled=busy||draft.images.length>=3;
   counter.textContent=text.value.length+' / 500';
   for(const b of types.querySelectorAll('button'))b.setAttribute('aria-pressed',String(b.value===draft.category));
   submit.disabled=busy||!draft.category||!draft.text.trim()||privateText(draft.text);
  }
  function changed(){
   draft.requestId=undefined;
   error.textContent=privateText(draft.text)?'请移除账号、凭据、地址或联系方式。':'';
   sync();
  }
  for(const key of Object.keys(categories) as Category[]){
   const control=button('','',()=>{draft.category=key;changed();});
   control.value=key;
   control.append(categoryIcon(key),el('span','',categories[key]));
   types.append(control);
  }
  function renderImages(){
   thumbnails.replaceChildren();
   draft.images.forEach((data,i)=>{
    const open=button('','',()=>{void redact(i);});open.append(picture(data));
    open.setAttribute('aria-label','查看与遮挡截图 '+(i+1));
    const remove=button('','',()=>{draft.images.splice(i,1);changed();renderImages();},'close');
    remove.setAttribute('aria-label','删除截图 '+(i+1));
    thumbnails.append(el('div','',open,remove));
   });
  }
  async function redact(i:number){
   if(busy)return;
   try{
    const canvas=await redactCanvas(draft.images[i]);if(!valid(version))return;
    const back=()=>edit(d);
    const page=stage('拖动遮挡隐私区域',back);editorBack=back;
    page.content.classList.add('fb-editor');page.content.append(canvas);
    dialog.append(actionFooter('fb-footer',footerButton('取消',back),footerButton('保存',()=>{
     try{draft.images[i]=encodePicture(canvas);draft.requestId=undefined;back();}
     catch{page.content.append(el('p','fb-error','图片过大，请裁剪后重试。'));}
    },'primary')));
   }catch{error.textContent='图片读取失败。';}
  }
  async function add(files:File[]){
   if(busy||!files.length)return;
   if(files.length+draft.images.length>3){error.textContent='最多添加 3 张截图。';return;}
   busy=true;sync();
   try{
    for(const f of files){
     const data=await readPicture(f);if(!valid(version))return;
     draft.images.push(data);changed();renderImages();
    }
   }catch{error.textContent='请选择 10 MB 以内的 PNG、JPEG 或 WebP 图片。';}
   finally{busy=false;sync();}
  }
  file.onchange=()=>{void add(Array.from(file.files??[]));file.value='';};
  content.onpaste=e=>{const files=Array.from(e.clipboardData?.files??[]);if(files.length){e.preventDefault();void add(files);}};
  text.oninput=()=>{draft.text=text.value;changed();};
  content.append(identity(d),el('section','fb-card',el('h3','','问题类型'),types),
   el('section','fb-card fb-description',el('h3','','问题描述',el('span','',' *')),thumbnails,text,
    el('div','fb-row',file,plus,counter),error));
  dialog.append(actionFooter('fb-footer',footerButton('取消',close),submit));
  renderImages();sync();
  async function preview(){
   if(submit.disabled||!snapshot||!valid(version))return;
   busy=true;sync();content.inert=true;error.textContent='';
   const scope={homeId:snapshot.homeId,generation:snapshot.generation,did:d.did};
   const id=crypto.randomUUID();previewId=id;
   try{
    const data=await api.previewFeedback(scope,id,feedbackCamera(scope));
    if(!valid(version)){void api.cancelFeedback(id).catch(()=>{});return;}
    review(d,draft,data);
   }catch{error.textContent='无法获取设备参数，请重新选择设备。';}
   finally{busy=false;content.inert=false;sync();}
  }
 }
 function review(d:Device,draft:Draft,data:unknown){
  const {content,version}=stage('确认反馈',()=>edit(d));
  const summary=el('section','fb-card fb-summary',el('h3','',categories[draft.category!]),el('p','',draft.text),
    el('div','fb-images',...draft.images.map(picture)));
  const error=el('p','fb-error');error.setAttribute('role','alert');
  const fields=el('details','fb-card',el('summary','','随附的设备参数'),el('pre','',JSON.stringify(data,null,2)));
  content.append(el('p','fb-note','将向米家 Desktop 官网提交以下内容。请检查文字和截图，确保已遮挡隐私。原始反馈仅供审核，最多保存 90 天，官网仅展示审核后整理的摘要。'),summary,fields,error);
  const submit=footerButton('确认提交',()=>{void send();},'primary');
  const back=footerButton('返回修改',()=>edit(d));
  dialog.append(actionFooter('fb-footer',back,submit));
  async function send(){
   if(!snapshot||!valid(version)||submit.disabled)return;
   const arrow=dialog.querySelector<HTMLButtonElement>('header button')!;
   submit.disabled=back.disabled=arrow.disabled=true;
   submit.textContent='提交中…';error.textContent='';
   draft.requestId??=crypto.randomUUID();
   try{
    const number=await api.sendFeedback({homeId:snapshot.homeId,generation:snapshot.generation,previewId,requestId:draft.requestId,
     description:draft.text.trim(),category:draft.category!,images:[...draft.images]});
    if(!valid(version))return;
    drafts.clear();cancelPreview();
    const result=stage('问题反馈');
    result.content.append(el('div','fb-empty',icon('check'),el('h3','','反馈已提交'),el('p','','反馈编号 '+number)));
    dialog.append(actionFooter('fb-footer',footerButton('完成',close,'primary')));
   }catch(issue){
    if(!valid(version))return;
    const kind=(issue as {kind?:string})?.kind;
    error.textContent=kind==='rateLimit'?'提交过于频繁，请稍后再试。':kind==='invalidInput'?'请检查描述、截图和隐私信息。':'提交失败，请稍后重试。';
    error.scrollIntoView({block:'nearest'});
    submit.disabled=back.disabled=arrow.disabled=false;submit.textContent='重新提交';
   }
  }
 }
 document.body.append(root);choose();if(app)app.inert=true;
 return {close,current};
}
