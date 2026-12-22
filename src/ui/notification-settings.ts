import {notificationApi as api} from '../api';
import {noticeLimitText,noticeMatches,validNoticeRule,type NoticeDirectory,type NoticeRule,type NoticeSignal,type NoticeView} from '../notifications';
import {settingsSwitch,settingsCopy} from './settings-content';
import {element,button} from './dom';
import {showToast} from './toast';
import type {SettingsViewState} from './settings-view-state';
import './notification-settings.css';

const panels=new WeakMap<SettingsViewState,HTMLElement>();
const labels:Record<string,string>={disabled:'未启用',connected:'已连接',connecting:'连接中',offline:'未接通',partial:'部分接通',deliveryFailed:'通知发送失败'};
export function notificationSettings(owner:SettingsViewState){
 const previous=panels.get(owner);
 if(previous)return previous;
 const root=element('div','settings-groups notice-settings');
 panels.set(owner,root);
 const card=element('div','settings-card'),groups=element('div','notice-groups');
 const status=element('span','notice-status');status.setAttribute('role','status');
 const search=element('input','notice-search');search.type='search';search.placeholder='搜索设备';search.setAttribute('aria-label','搜索设备');search.dataset.focusKey='notice-search';
 const list=element('div','notice-list');
 groups.append(element('div','notice-heading',element('h2','settings-group-title','通知设备'),search),list);
 root.append(card,groups);groups.hidden=true;
 let view:NoticeView, data:NoticeDirectory|undefined,busy=false,started=false;
 const expanded=new Set<string>(),closed=new Set<string>();
 const drafts=new Map<string,NoticeRule>();
 function state(value:string){status.textContent=labels[value]??'未接通';status.dataset.state=value;}
 async function refresh(){
  if(!view.settings.enabled||!view.settings.rules.length){state('disabled');return}
  const revision=view.revision;
  const value=await api.status().catch(()=>'offline');
  if(!busy&&revision===view.revision)state(value);
 }
 async function load(){
  const current=await api.settings();
  if(busy)return;
  if(view&&current.scope!==view.scope){data=undefined;expanded.clear();closed.clear();drafts.clear();search.value=""}
  if(view&&current.scope===view.scope&&view.revision>current.revision)return;
  view=current;render();void refresh();
  if(view.settings.enabled&&!data){
   const scope=view.scope;
   try{
    const catalog=await api.catalog();
    if(scope!==view.scope||!view.settings.enabled)return;
    data=catalog;
   }catch{
    if(scope!==view.scope||!view.settings.enabled)return;
    list.replaceChildren(button('重试','button button-small button-secondary',()=>void load().catch(()=>showToast(root,'暂时无法读取通知设置',false))));
    showToast(root,'暂时无法读取设备目录',false);return;
   }
   if(data.incomplete)showToast(root,'部分设备目录暂时无法读取',false);
   renderList();
  }
 }
 // The controls always reflect the newest draft. Write one snapshot at a
 // time and coalesce intervening edits using the last acknowledged revision.
 async function change(edit:(p:NoticeView['settings'])=>void){
  const settings=structuredClone(view.settings);
  edit(settings);
  view={...view,settings};
  groups.hidden=!settings.enabled;
  for(const node of card.querySelectorAll<HTMLButtonElement>('.settings-toggle')){
   if(node.dataset.focusKey!=='notice-enabled')node.disabled=!settings.enabled;
  }
  if(busy)return;
  busy=true;
  root.setAttribute('aria-busy','true');
  try{
   for(;;){
    const pending=view;
    const saved=await api.save(pending);
    if(saved.scope!==pending.scope)throw Error('账号已切换');
    if(view===pending){view=saved;break}
    view={...view,revision:saved.revision};
   }
   if(!view.settings.enabled){data=undefined;drafts.clear();list.replaceChildren()}
  }catch(error){
   showToast(root,(error as {message?:string}).message??'通知设置保存失败',false);
   data=undefined;drafts.clear();
   try{view=await api.settings();render()}catch{state('offline');return}
  }finally{busy=false;root.removeAttribute('aria-busy')}
  void refresh();
  if(view.settings.enabled&&!data)void load().catch(()=>showToast(root,'暂时无法读取通知设置',false));
 }
 function toggle(label:string,checked:boolean,key:string,fn:(v:boolean)=>boolean|void){
  const node=settingsSwitch(label,checked,()=>{
   const next=node.getAttribute('aria-checked')!=='true';
   if(fn(next)!==false)node.setAttribute('aria-checked',String(next));
  });
  node.dataset.focusKey='notice-'+key;return node;
 }
 function render(){
  const p=view.settings;card.replaceChildren();
  for(const [k,label] of [['enabled','设备通知'],['background','退出后仍接收通知'],['private','隐藏通知详情']] as const){
   const control=toggle(label,p[k],k,v=>void change(p=>{p[k]=v}));
   control.disabled=k!=='enabled'&&!p.enabled;
   const row=element('div','settings-row',settingsCopy(label));
   if(k==='enabled')row.append(status);
   row.append(control);card.append(row);
  }
  groups.hidden=!p.enabled;
  renderList();
 }
 function event(home:string,device:string,s:NoticeSignal){
  const id=device+'-'+s.id;
  const match=(x:NoticeRule)=>x.home===home&&x.device===device&&x.event===s.id;
  const saved=view.settings.rules.find(match);
  const draft=drafts.get(id)??{home,device,event:s.id,low:saved?saved.low:s.low,high:saved?saved.high:s.high};
  const row=element('div','settings-row notice-event',settingsCopy(s.label));
  const fields=element('div','notice-fields');
  function commit(on:boolean){
   if(on&&!validNoticeRule(s,draft)){showToast(root,'请输入有效的通知阈值',false);fields.querySelector('input')?.focus();return false}
   drafts.delete(id);
   void change(p=>{p.rules=p.rules.filter(r=>!match(r));if(on)p.rules.push({...draft})});
  }
  if(s.range){
   for(const side of (s.low===null?['low','high']:['low']) as ('low'|'high')[]){
    const label=side==='low'?'下限':'上限',input=element('input','notice-limit');
    input.type='number';input.step='any';input.inputMode='decimal';input.placeholder=label;
    input.min=String(s.range[0]);input.max=String(s.range[1]);input.value=noticeLimitText(draft[side]);
    input.dataset.focusKey='notice-'+id+side;input.setAttribute('aria-label',s.label+label);
    input.oninput=()=>{draft[side]=input.value===''&&!input.validity.badInput?null:input.valueAsNumber;drafts.set(id,draft)};
    input.onchange=()=>{if(view.settings.rules.some(match))commit(true)};
    input.onkeydown=e=>{if(e.key==='Enter')input.blur()};
    fields.append(element('label','notice-field',label,input,s.unit));
   }
   row.append(fields);
  }
  row.append(toggle(s.label,!!saved,id,commit));return row;
 }
 function section(title:string,id:string,open:boolean,sub:string,content:()=>HTMLElement[],type:string){
  const box=element('div',type),body=element('div','notice-body');
  const head=button('','settings-row notice-disclosure',()=>{
   if(body.hidden){expanded.add(id);closed.delete(id)}else{expanded.delete(id);closed.add(id)}
   show(body.hidden);
  });
  head.append(settingsCopy(title),element('span','notice-sub',sub),element('span','notice-chevron'));
  head.dataset.focusKey='notice-'+id;
  function show(value:boolean){
   head.setAttribute('aria-expanded',String(value));body.hidden=!value;
   if(value&&!body.childElementCount)body.append(...content());
  }
  box.append(head,body);show(open);return box;
 }
 function renderList(){
  list.replaceChildren();if(groups.hidden)return;
  if(!data){list.append(element('div','settings-empty','正在读取设备…'));return}
  for(const h of data.homes){
   const devices=noticeMatches(h,search.value);if(!devices.length)continue;
   const enabled=new Set(view.settings.rules.filter(r=>r.home===h.id).map(r=>r.device));
   const open=!!search.value||expanded.has(h.id)||(!closed.has(h.id)&&(enabled.size>0||data.homes.length===1));
   list.append(section(h.name,h.id,open,devices.length+' 台',()=>devices.map(d=>
    section(d.name,d.id,expanded.has(d.id),d.room,()=>d.signals.map(s=>event(h.id,d.id,s)),'notice-device')
   ),'settings-card notice-house'));
  }
  if(!list.childElementCount)list.append(element('div','settings-empty',search.value?'暂无匹配设备':'暂无可用设备'));
 }
 search.oninput=renderList;
 async function mount(){
  if(started||!root.isConnected)return;
  started=true;
  try{await load()}catch(error){showToast(root,(error as {message?:string}).message??'暂时无法读取通知设置',false)}
  while(root.isConnected){
   await new Promise(resolve=>setTimeout(resolve,3000));
   if(root.isConnected&&view?.settings.enabled&&!document.hidden)await refresh();
  }
  started=false;panels.delete(owner);
 }
 queueMicrotask(()=>void mount());
 return root;
}
