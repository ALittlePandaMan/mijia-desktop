import {invoke} from '@tauri-apps/api/core';
import {officialIcon} from '../icons';
import {button,element} from './dom';
import {dropdownSelect} from './dropdown';
import {settingsCopy} from './settings-content';
import type {SettingsViewState} from './settings-view-state';

type Automatic={mode:'system'|'direct'};
type Route=Automatic|{mode:'custom';address:string;username:string;hasPassword:boolean};
type Change=Automatic|{mode:'custom';address:string;username:string;password:string;keepPassword:boolean};

// Reuse the form across synchronous settings rerenders. Credentials never enter
// the generic settings draft store, localStorage or HTML attributes.
const panels=new WeakMap<SettingsViewState,HTMLElement>();

function field(key:string,label:string,placeholder:string,type:string,maxLength:number){
 const input=element('input','network-field');
 input.type=type;input.maxLength=maxLength;input.placeholder=placeholder;input.dataset.focusKey='network-'+key;
 input.setAttribute('aria-label',label);input.spellcheck=false;input.autocomplete='off';input.autocapitalize='off';
 return input;
}

function validAddress(value:string){
 if(!/^https?:\/\/[^\s@/?#\\]+:\d+\/?$/i.test(value))return false;
 try{const url=new URL(value);return !!url.hostname&&url.port!=='0'&&url.pathname==='/';}catch{return false;}
}

export function networkSettings(view:SettingsViewState):HTMLElement {
 const existing=panels.get(view);
 if(existing)return existing;
 const card=element('div','settings-card settings-network');
 panels.set(view,card);
 let saved:Route|undefined;
 let busy=true,keepPassword=false;
 const mode=dropdownSelect({label:'连接方式',className:'settings-select',options:[
  {label:'跟随系统',value:'system'},{label:'直接连接',value:'direct'},{label:'自定义代理',value:'custom'},
 ],change:value=>{
  if(busy)return;
  clearMessage();
  if(value==='custom'){showCustom(true);address.focus();return;}
  if(value!=='direct'&&value!=='system')return;
  resetPassword();
  showCustom(false);
  if(value!==saved?.mode)void apply({mode:value});
 }});
 mode.dataset.focusKey='network-mode';
 const address=field('address','代理地址','http://127.0.0.1:7890','url',512);
 const username=field('username','代理用户名','用户名（可选）','text',256);
 const password=field('password','代理密码','密码（可选）','password',1024);
 password.autocomplete='new-password';
 const eye=button('','network-eye',()=>setVisible(password.type==='password'));
 eye.dataset.focusKey='network-visibility';
 const save=button('保存','settings-action ui-panel-primary',submit);
 save.dataset.focusKey='network-save';
 const fields=element('div','settings-row network-editor',
  element('div','network-address',address,save),
  element('div','network-credentials',username,element('div','network-password',password,eye)));
 const message=element('div','network-message');
 message.setAttribute('role','status');message.hidden=true;
 card.append(element('div','settings-row',settingsCopy('连接方式'),mode),message);
 function showCustom(show:boolean){
  if(show)message.before(fields);
  else fields.remove();
 }
 function setVisible(visible:boolean){
  password.type=visible?'text':'password';
  eye.replaceChildren(officialIcon(visible?'eye-off':'eye'));
  eye.setAttribute('aria-label',visible?'隐藏密码':'显示密码');
  eye.setAttribute('aria-pressed',String(visible));
 }
 function resetPassword(){
  password.value='';keepPassword=false;password.placeholder='密码（可选）';setVisible(false);
 }
 function restore(){
  mode.value=saved?.mode??'';
  resetPassword();
  if(saved?.mode==='custom'){
   address.value=saved.address;username.value=saved.username;
   keepPassword=saved.hasPassword;
   if(keepPassword)password.placeholder='已保存密码';
  }else{
   address.value='';username.value='';
  }
  showCustom(saved?.mode==='custom');
 }
 function loading(value:boolean){
  busy=value;
  for(const control of [mode,address,username,password,eye,save])control.disabled=value;
 }
 function notice(text:string,error=false){
  message.textContent=text;message.hidden=!text;message.classList.toggle('network-error',error);
 }
 function clearMessage(){notice('');}
 async function apply(settings:Change){
  loading(true);clearMessage();
  try{
   saved=await invoke<Route>('save_network_settings',{settings});
   restore();
   if(settings.mode==='custom')notice('已保存');
  }catch(issue){
   if(settings.mode!=='custom')restore();
   else setVisible(false);
   const credentials=(issue as {kind?:string})?.kind==='proxyCredentials';
   notice(credentials?'无法保存代理凭据，请检查系统凭据管理器':'网络设置保存失败，请重试',true);
  }finally{loading(false);}
 }
 function submit(){
  if(busy||mode.value!=='custom')return;
  const endpoint=address.value.trim(),user=username.value.trim();
  if(!validAddress(endpoint)){notice('请输入有效的 HTTP 或 HTTPS 代理地址和端口',true);address.focus();return;}
  if((password.value&&!user)||user.includes(':')||new TextEncoder().encode(user).length>256){
   notice('请输入有效的代理用户名',true);username.focus();return;
  }
  if(new TextEncoder().encode(password.value).length>1024){notice('代理密码过长',true);password.focus();return;}
  void apply({mode:'custom',address:endpoint,username:user,password:password.value,keepPassword});
 }
 address.oninput=username.oninput=()=>{
  clearMessage();
  if(keepPassword||password.value)resetPassword();
 };
 password.oninput=()=>{clearMessage();keepPassword=false;password.placeholder='密码（可选）';};
 fields.addEventListener('keydown',event=>{
  if(event.key==='Enter'&&!event.isComposing&&event.target instanceof HTMLInputElement){event.preventDefault();submit();}
 });
 // Leaving this panel discards unsaved secrets, without clearing an edit during App.render().
 const detach=new MutationObserver(()=>{
  if(card.isConnected)return;
  detach.disconnect();panels.delete(view);resetPassword();
 });
 detach.observe(document.body,{childList:true,subtree:true});
 loading(true);setVisible(false);
 void invoke<Route>('network_settings').then(route=>{saved=route;restore();})
  .catch(()=>notice('无法读取网络设置，请重新选择连接方式',true)).finally(()=>loading(false));
 return card;
}
