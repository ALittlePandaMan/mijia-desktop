import {notificationApi as api} from '../api';
import {windowsClient} from '../platform';
import {noticeLimitText,noticeList,noticeMatches,validNoticeRule,type NoticeDevice,type NoticeRule,type NoticeSignal,type NoticeView} from '../notifications';
import {deviceArtwork} from './device-artwork';
import {dropdownSelect} from './dropdown';
import {settingsSwitch,settingsCopy} from './settings-content';
import {element,button} from './dom';
import {showToast} from './toast';
import type {SettingsViewState} from './settings-view-state';
import './notification-settings.css';

const panels=new WeakMap<SettingsViewState,{root:HTMLElement;homeId?:string;loading:boolean}>();
// A new settings view can mount while the previous home's edits are still
// being saved. Read the account snapshot only after the last write settles.
let pendingSave:Promise<void>|undefined;
const labels:Record<string,string>={disabled:'未启用',connected:'已连接',connecting:'连接中',offline:'未接通',partial:'部分接通',deliveryFailed:'通知发送失败'};
export function notificationSettings(owner:SettingsViewState,homeId:string|undefined,loading:boolean){
 const previous=panels.get(owner);
 if(previous&&previous.homeId===homeId&&(homeId||previous.loading===loading))return previous.root;
 const root=element('div','settings-groups notice-settings');
 panels.set(owner,{root,homeId,loading});
 const currentPanel=()=>panels.get(owner)?.root===root;
 const card=element('div','settings-card'),groups=element('div','notice-groups');
 const status=element('span','notice-status');status.setAttribute('role','status');
 const search=element('input','notice-search');search.type='search';search.placeholder='搜索设备';search.setAttribute('aria-label','搜索设备');search.dataset.focusKey='notice-search';
 const list=element('div','notice-list');
 const filters=element('div','notice-filters',search);
 const heading=element('h2','settings-group-title','通知设备');
 groups.append(element('div','notice-heading',heading,filters),list);
 root.append(card,groups);groups.hidden=true;
 let view:NoticeView, data:ReturnType<typeof noticeList>|undefined,busy=false,started=false;
 const expanded=new Set<string>();
 let room:HTMLButtonElement|undefined;
 const drafts=new Map<string,NoticeRule>();
 function state(value:string){status.textContent=labels[value]??'未接通';status.dataset.state=value;}
 async function refresh(){
  if(!view.settings.enabled||!view.settings.rules.length){state('disabled');return}
  const revision=view.revision;
  const value=await api.status().catch(()=>'offline');
  if(!busy&&revision===view.revision)state(value);
 }
 async function load(){
  if(pendingSave)await pendingSave;
  if(!currentPanel())return;
  const current=await api.settings();
  if(busy||!currentPanel())return;
  if(view&&current.scope!==view.scope){data=undefined;expanded.clear();drafts.clear();search.value=""}
  if(view&&current.scope===view.scope&&view.revision>current.revision)return;
  view=current;render();void refresh();
  if(view.settings.enabled&&homeId&&!data){
   const scope=view.scope;
   try{
    const catalog=await api.catalog(homeId,scope);
    if(!currentPanel()||scope!==view.scope||!view.settings.enabled)return;
    data=noticeList(catalog);
   }catch{
    if(!currentPanel()||scope!==view.scope||!view.settings.enabled)return;
    list.replaceChildren(button('重试','button button-small button-secondary',()=>void load().catch(()=>showToast(root,'暂时无法读取通知设置',false))));
    if(root.isConnected)showToast(root,'暂时无法读取设备目录',false);return;
   }
   if(data.incomplete&&root.isConnected)showToast(root,'部分设备目录暂时无法读取',false);
   room=dropdownSelect({label:'选择房间',value:'',options:data.options,className:'settings-select notice-room',maxPopupHeight:204,change:renderList});
   room.dataset.focusKey='notice-room';
   filters.replaceChildren(search,room);
   renderList();
  }
 }
 // The controls always reflect the newest draft. Write one snapshot at a
 // time and coalesce intervening edits using the last acknowledged revision.
 function change(edit:(p:NoticeView['settings'])=>void){
  const settings=structuredClone(view.settings);
  edit(settings);
  view={...view,settings};
  groups.hidden=!settings.enabled;
  for(const node of card.querySelectorAll<HTMLButtonElement>('.settings-toggle')){
   if(node.dataset.focusKey!=='notice-enabled')node.disabled=!settings.enabled;
  }
  if(busy)return;
  busy=true;
  pendingSave=save();
 }
 async function save(){
  root.setAttribute('aria-busy','true');
  try{
   for(;;){
    const pending=view;
    const saved=await api.save(pending);
    if(saved.scope!==pending.scope)throw Error('账号已切换');
    if(view===pending){view=saved;break}
    view={...view,revision:saved.revision};
   }
   if(!view.settings.enabled){data=undefined;drafts.clear();renderList()}
  }catch(error){
   showToast(root,(error as {message?:string}).message??'通知设置保存失败',false);
   data=undefined;drafts.clear();
   try{view=await api.settings();render()}catch{state('offline');return}
  }finally{busy=false;pendingSave=undefined;root.removeAttribute('aria-busy')}
  if(!currentPanel())return;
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
  const toggles = windowsClient
   ? ([['enabled','设备通知'],['background','退出后仍接收通知'],['private','隐藏通知详情']] as const)
   : ([['enabled','设备通知'],['private','隐藏通知详情']] as const);
  for(const [k,label] of toggles){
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
  const limits=()=>{
   const current=view.settings.rules.find(match);
   return {home,device,event:s.id,low:current?current.low:s.low,high:current?current.high:s.high};
  };
  let draft=drafts.get(id)??limits();
  const row=element('div','settings-row notice-event',settingsCopy(s.label));
  const fields=element('div','notice-fields');
  function commit(on:boolean){
   drafts.delete(id);
   if(on&&!validNoticeRule(s,draft)){
    draft=limits();
    for(const [side,input] of inputs)input.value=noticeLimitText(draft[side]);
    showToast(root,'请输入有效的通知阈值',false);
    return false;
   }
   void change(p=>{p.rules=p.rules.filter(r=>!match(r));if(on)p.rules.push({...draft})});
  }
  const inputs=new Map<'low'|'high',HTMLInputElement>();
  if(s.range){
   for(const side of (s.low===null?['low','high']:['low']) as ('low'|'high')[]){
    const label=side==='low'?'下限':'上限',input=element('input','notice-limit');
    inputs.set(side,input);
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
 function deviceRow({id,name,room,artwork={model:''}}:NoticeDevice,content:()=>HTMLElement[]){
  const box=element('div','notice-device'),body=element('div','notice-body');
  const head=button('','settings-row notice-disclosure',()=>{
   if(body.hidden)expanded.add(id);else expanded.delete(id);
   show(body.hidden);
  });
  const art=deviceArtwork({...artwork,did:id},'settings-device-artwork');
  art.setAttribute('aria-hidden','true');
  head.append(element('span','notice-identity',art,settingsCopy(name)),element('span','notice-sub',room),element('span','notice-chevron'));
  head.dataset.focusKey='notice-'+id;
  function show(value:boolean){
   head.setAttribute('aria-expanded',String(value));body.hidden=!value;
   if(value&&!body.childElementCount)body.append(...content());
  }
  box.append(head,body);show(expanded.has(id));return box;
 }
 function renderList(){
  list.replaceChildren();
  if(!data){room?.remove();room=undefined}
  filters.hidden=!data;
  if(groups.hidden)return;
  if(!homeId){list.append(element('div','settings-empty',loading?'正在读取家庭…':'暂无可用设备'));return}
  if(!data){list.append(element('div','settings-empty','正在读取设备…'));return}
  const rows=noticeMatches(data,search.value,room?.value).map(({home:h,device:d})=>
   deviceRow(d,()=>d.signals.map(s=>event(h.id,d.id,s)))
  );
  list.append(rows.length?element('div','settings-card',...rows):
   element('div','settings-empty',search.value||room?.value?'暂无匹配设备':'暂无可用设备'));
 }
 search.oninput=renderList;
 async function mount(){
  if(started||!currentPanel())return;
  started=true;
  try{await load()}catch(error){showToast(root,(error as {message?:string}).message??'暂时无法读取通知设置',false)}
  while(root.isConnected){
   await new Promise(resolve=>setTimeout(resolve,3000));
   if(root.isConnected&&view?.settings.enabled&&!document.hidden)await refresh();
  }
  started=false;if(panels.get(owner)?.root===root)panels.delete(owner);
 }
 queueMicrotask(()=>void mount());
 return root;
}
