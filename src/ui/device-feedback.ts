import {api} from '../api';
import {icon,officialIcon} from '../icons';
import type {Device,Home,HomeSnapshot} from '../types';
import {actionFooter,footerButton} from '../ui-kit/layout/action-footer';
import {mountModal} from '../ui-kit/overlays/modal';
import {deviceArtwork} from './device-artwork';
import {button,element as el} from './dom';
import {dropdownSelect} from './dropdown';
import {encodePicture,picture,readPicture,redactCanvas} from './feedback-images';
import {showToast} from './toast';
import './device-feedback.css';

const categories={connection:'连接异常',function:'功能异常',missing:'功能缺失',other:'其他'};
type Category=keyof typeof categories;
type Draft={category?:Category;text:string;images:string[];attempt?:{requestId:string;previewId:string}};
// Match the service. Only the long-number check may ignore known MIoT errors.
const miotError=/(?<![a-zA-Z0-9_-])-704(?:002000|010000|030003|030013|042011|083036|220043)(?![a-zA-Z0-9_-])/g;
function privateText(text:string){
 const normalized=text.normalize('NFKC');
 return /\p{Nd}{9,}/u.test(normalized.replace(miotError,' '))||
  /https?:\/\/|www\.|[\w.+-]+@[\w.-]+\.[a-z]+|(?:\d{1,3}\.){3}\d{1,3}|(?:[a-f\d]{2}[:_-]){5}[a-f\d]{2}|(?:[a-f\d]{4}\.){2}[a-f\d]{4}|[a-f\d]{12}|(?:token|password|ssid|cookie|signature|secret|(?:u|d)id|密码|密钥|手机号)\s*[:=：]|[a-z0-9_-]{32}|[\x00-\x08\x0b\x0c\x0e-\x1f]/i.test(normalized);
}
const room=(d:Device)=>d.roomName||'未分配房间';
export function openDeviceFeedback(home:Home|undefined,snapshot:HomeSnapshot|undefined,current:()=>boolean,done:()=>void){
 const dialog=el('section','feedback-dialog');
 const drafts=new Map<string,Draft>();
 const devices=snapshot&&home?.id===snapshot.homeId?snapshot.devices:[];
 const app=document.getElementById('app');
 const wasInert=app?.inert??false;
 let selected='',query='',scroll=0,revision=0,closed=false,editorBack:(()=>void)|undefined;
 const cancelPreview=(draft:Draft)=>{
  if(draft.attempt)void api.cancelFeedback(draft.attempt.previewId).catch(()=>{});
  draft.attempt=undefined;
 };
 function close(){
  if(closed)return;
  closed=true;revision++;drafts.forEach(cancelPreview);drafts.clear();dialog.replaceChildren();root.remove();if(app)app.inert=wasInert;done();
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
  const submit=footerButton('点击反馈',confirmFeedback,'primary');
  let busy=false,opening:HTMLButtonElement|undefined;
  function sync(){
   plus.disabled=busy||!!opening||draft.images.length>=3;
   counter.textContent=text.value.length+' / 500';
   for(const b of types.querySelectorAll('button'))b.setAttribute('aria-pressed',String(b.value===draft.category));
   submit.disabled=busy||!!opening||!draft.category||!draft.text.trim()||privateText(draft.text);
  }
  function changed(material=true){
   if(material)cancelPreview(draft);
   error.textContent=privateText(draft.text)?'请移除账号、凭据、地址或联系方式。':'';
   sync();
  }
  for(const key of Object.keys(categories) as Category[]){
   const control=button('','',()=>{if(draft.category!==key){draft.category=key;changed();}});
   control.value=key;
   control.append(el('span','fb-disc',officialIcon('feedback:'+key)),el('span','',categories[key]));
   types.append(control);
  }
  function renderImages(){
   thumbnails.replaceChildren();
   draft.images.forEach((data,i)=>{
    const open=button('','',()=>{void redact(i,open);});open.append(picture(data));
    open.setAttribute('aria-label','查看与遮挡截图 '+(i+1));
    const remove=button('','',()=>{
     if(!valid(version)||!thumbnails.contains(open))return;
     opening=undefined;
     draft.images.splice(i,1);changed();renderImages();
    },'close');
    remove.setAttribute('aria-label','删除截图 '+(i+1));
    thumbnails.append(el('div','',open,remove));
   });
  }
  async function redact(i:number,open:HTMLButtonElement){
   if(busy||opening||!valid(version)||!thumbnails.contains(open))return;
   // A deletion rebuilds the thumbnails, even if the next image has identical pixels.
   opening=open;sync();
   try{
    const {canvas,edited}=await redactCanvas(draft.images[i]);
    if(!valid(version)||opening!==open)return;
    const back=()=>edit(d);
    const page=stage('拖动遮挡隐私区域',back);editorBack=back;
    page.content.classList.add('fb-editor');page.content.append(canvas);
    dialog.append(actionFooter('fb-footer',footerButton('取消',back),footerButton('保存',()=>{
     if(!valid(page.version))return;
     try{
      if(edited()){draft.images[i]=encodePicture(canvas);cancelPreview(draft);}
      back();
     }
     catch{page.content.append(el('p','fb-error','图片过大，请裁剪后重试。'));}
    },'primary')));
   }catch{if(valid(version)&&opening===open)error.textContent='图片读取失败。';}
   finally{if(valid(version)&&opening===open){opening=undefined;sync();}}
  }
  async function add(files:File[]){
   if(busy||opening||!files.length||!valid(version)||dialog.querySelector('.fb-confirm'))return;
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
  text.oninput=()=>{
   const material=draft.text.trim()!==text.value.trim();
   draft.text=text.value;changed(material);
  };
  content.append(identity(d),el('section','fb-card',el('h3','','问题类型'),types),
   el('section','fb-card fb-description',el('h3','','问题描述',el('span','',' *')),thumbnails,text,
    el('div','fb-row',file,plus,counter),error));
  dialog.append(actionFooter('fb-footer',footerButton('取消',close),submit));
  renderImages();changed(false);
  function confirmFeedback(){
   if(submit.disabled||!snapshot||!valid(version)||dialog.querySelector('.fb-confirm'))return;
   const scope={homeId:snapshot.homeId,generation:snapshot.generation,did:d.did};
   const title='向官网提交反馈和脱敏设备信息？';
   const message=el('p','fb-error');message.setAttribute('role','alert');
   const cancel=footerButton('取消',dismiss);
   const confirm=footerButton('确认反馈',()=>{void send();},'primary');
   const prompt=el('dialog','fb-confirm',el('h3','',title),message,actionFooter('',cancel,confirm));
   mountModal({dialog:prompt,label:title,close:dismiss,dismissible:()=>!confirm.disabled,initial:()=>cancel});
   dialog.append(prompt);
   function dismiss(){
    prompt.close();
    prompt.remove();
    submit.focus({preventScroll:true});
   }
   async function send(){
    if(confirm.disabled||!prompt.open||!valid(version))return;
    confirm.disabled=cancel.disabled=true;
    confirm.textContent='提交中…';message.textContent='';
    prompt.focus({preventScroll:true});
    // After a lost response, a retry must reuse both the request and the original snapshot.
    let preparing=!draft.attempt;
    try{
     const attempt=draft.attempt??={previewId:crypto.randomUUID(),requestId:crypto.randomUUID()};
     const {previewId,requestId}=attempt;
     if(preparing){
      await api.previewFeedback(scope,previewId);
      if(!valid(version)||draft.attempt!==attempt){void api.cancelFeedback(previewId).catch(()=>{});return;}
      preparing=false;
     }
     await api.sendFeedback({homeId:scope.homeId,generation:scope.generation,previewId,requestId,
      description:draft.text.trim(),category:draft.category!,images:[...draft.images]});
     if(!valid(version))return;
     prompt.close();
     close();
     showToast(document.body,'反馈已提交');
    }catch(issue){
     if(!valid(version))return;
     const kind=(issue as {kind?:string})?.kind;
     if(preparing||kind==='staleContext'){
      cancelPreview(draft);
      message.textContent=preparing?'无法获取设备参数，请重新选择设备。':'设备信息已变化，请重新选择设备。';
     }else if(kind==='feedbackConflict'){
      message.textContent='反馈内容与原请求不一致，请核对后再提交。';
     }else{
      message.textContent=kind==='rateLimit'?'提交过于频繁，请稍后再试。':kind==='invalidInput'?'请检查描述、截图和隐私信息。':'提交失败，请稍后重试。';
     }
     confirm.disabled=cancel.disabled=false;confirm.textContent='确认反馈';
     confirm.focus({preventScroll:true});
    }
   }
  }
 }
 document.body.append(root);choose();if(app)app.inert=true;
 return {close,current};
}
