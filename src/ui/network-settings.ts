import {invoke} from '@tauri-apps/api/core';
import {button,element} from './dom';
import {dropdownSelect} from './dropdown';
import {settingsCopy} from './settings-content';
import type {SettingsViewState} from './settings-view-state';

type Route={mode:'system'|'direct'}|{mode:'custom';address:string};
type Draft={mode:Route['mode'];address:string;busy:boolean;message:string;paint?:()=>void};
const drafts=new WeakMap<SettingsViewState,Draft>();

export function networkSettings(view:SettingsViewState):HTMLElement {
 const card=element('div','settings-card settings-network');
 const existing=drafts.get(view);
 const state:Draft=existing??{mode:'system',address:'',busy:true,message:''};
 drafts.set(view,state);
 const mode=dropdownSelect({label:'连接方式',className:'settings-select',value:state.mode,options:[
  {label:'跟随系统',value:'system'},{label:'直接连接',value:'direct'},{label:'自定义代理',value:'custom'},
 ],change:value=>{state.mode=value as Route['mode'];state.message='';paint();}});
 mode.dataset.focusKey='network-mode';
 const address=element('input','settings-number');address.type='url';address.maxLength=512;
 address.dataset.focusKey='network-address';address.placeholder='http://127.0.0.1:7890';
 address.setAttribute('aria-label','代理地址');address.autocomplete='off';address.spellcheck=false;
 address.oninput=()=>{state.address=address.value;state.message='';paint();};
 const row=element('div','settings-row',settingsCopy('代理地址'),address);
 const message=element('span','settings-row-label');message.setAttribute('role','status');
 const save=button('保存','button button-small button-primary',async()=>{
  if(state.busy)return;
  const settings:Route=state.mode==='custom'?{mode:'custom',address:state.address.trim()}:{mode:state.mode};
  if(settings.mode==='custom'&&!/^https?:\/\/[^\s@/?#]+:\d+\/?$/i.test(settings.address)){
   state.message='请输入 HTTP 或 HTTPS 代理地址和端口';paint();address.focus();return;
  }
  state.busy=true;state.message='';paint();
  try{await invoke('save_network_settings',{settings});state.message='已保存';}
  catch{state.message='保存失败，请检查代理地址和端口';}
  finally{state.busy=false;state.paint?.();}
 });
 save.dataset.focusKey='network-save';
 const paint=()=>{
  mode.value=state.mode;mode.disabled=address.disabled=save.disabled=state.busy;
  row.hidden=state.mode!=='custom';
  if(address.value!==state.address)address.value=state.address;
  message.textContent=state.message;
 };
 state.paint=paint;
 card.append(element('div','settings-row',settingsCopy('连接方式'),mode),row,element('div','settings-row',message,save));
 paint();
 if(!existing)void invoke<Route>('network_settings').then(route=>{
  state.mode=route.mode;state.address=route.mode==='custom'?route.address:'';
 }).catch(()=>{state.message='无法读取网络设置，请重新保存';}).finally(()=>{state.busy=false;state.paint?.();});
 return card;
}
