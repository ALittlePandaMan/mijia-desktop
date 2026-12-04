import {icon} from '../icons';
import {assetRef,pluginImage,type HomeTarget,type PluginAction,type Setting} from '../plugin-extensions';
import type {InstalledPlugin,PluginDirectoryEntry,PluginsController} from '../plugins';
import type {Room} from '../types';
import {button,element} from './dom';
import {dismissOnBackdrop} from './dialog-dismiss';
import {dropdownSelect} from './dropdown';
import {settingsContentIcon,settingsCopy,settingsGroup,settingsSwitch} from './settings-content';
import {settingsNavigationIcon} from './settings-navigation-icons';
import './plugins-settings.css';

function command(label:string,key:string,run:()=>void,disabled=false,primary=false){
 const control=button(label,'settings-action'+(primary?' settings-update-primary':''),run);
 control.dataset.focusKey=key;
 control.disabled=disabled;
 return control;
}

function iconAction(label:string,key:string,glyph:SVGSVGElement,run:()=>void,disabled=false){
 const control=button('','settings-action plugin-icon-action',run);
 control.setAttribute('aria-label',label);
 control.dataset.focusKey=key;
 control.disabled=disabled;
 control.append(glyph);
 return control;
}

function row(label:string,detail:string,...controls:HTMLElement[]){
 const copy=settingsCopy(label);
 if(detail)copy.append(element('span','settings-row-description plugin-detail',detail));
 return element('div','settings-row plugin-row',copy,
  controls.length?element('div','plugin-actions',...controls):null);
}

function pluginBadge(plugin?:InstalledPlugin,iconPng?:string){
 if(iconPng){const image=element('img','settings-panel-symbol plugin-brand-icon');image.alt='';image.draggable=false;image.src='data:image/png;base64,'+iconPng;return image;}
 const symbol=element('span','settings-panel-symbol settings-panel-symbol-accent',settingsNavigationIcon('plugins'));
 const ref=plugin && assetRef(plugin,plugin.manifest.extensions?.icon);
 if(ref)void pluginImage(ref).then(src=>{
  const logo=element('img','settings-panel-symbol plugin-brand-icon');logo.alt='';logo.draggable=false;
  logo.src=src;symbol.replaceWith(logo);
 }).catch(()=>{});
 return symbol;
}

function pluginTitle(name:string,version:string,detail=false){
 return element('div','plugin-title',
  element(detail?'h1':'strong','plugin-name',name),
  version?element('span','plugin-version','v'+version):null);
}

function pluginStatus(enabled:boolean){
 return element('span','plugin-status'+(enabled?' is-enabled':''),enabled?'已启用':'已停用');
}

function pluginSwitch(controller:PluginsController,{manifest,enabled}:InstalledPlugin){
 const {id,name}=manifest;
 const toggle=settingsSwitch('启用 '+name,enabled,next=>{
  void controller.setInstalled({type:'enable',id,enabled:next},id);
 });
 toggle.dataset.focusKey=id+'-enable';
 toggle.disabled=controller.busy;
 return toggle;
}

function confirmUninstall(controller:PluginsController,id:string,name:string,key:string){
 controller.confirm('确定卸载 '+name+'？此操作会移除本地插件包和安装记录。','卸载',
  ()=>void controller.setInstalled({type:'uninstall',id},id),key,true);
}

function projectAction(controller:PluginsController,id:string,name:string,repo?:string,tag?:string,release=false){
 return iconAction((release?'查看 GitHub Release ':'查看 GitHub 源码 ')+name,id+(release?'-release':'-source'),
  icon(release?'logout':'github'),()=>{if(repo)void controller.openProject(repo,tag);},controller.busy||!repo||(release&&!tag));
}

function installedRow(controller:PluginsController,plugin:InstalledPlugin){
 const {manifest,origin,enabled}=plugin,{id,name,version,description}=manifest;
 const update=controller.availableUpdate(plugin);
 const meta=element('div','plugin-installed-meta',pluginStatus(enabled));
 if(description)meta.append(element('span','plugin-meta-separator','·'),element('span','plugin-summary',description));
 const updateButton=update?command('更新',id+'-row-update',
  ()=>controller.showUpdate(plugin,id+'-row-update'),controller.busy,true):null;
 updateButton?.classList.add('plugin-update-action');
 const controls=element('div','plugin-row-actions',updateButton,element('div','plugin-icon-actions',
  iconAction('设置 '+name,id+'-settings',icon('settings'),()=>controller.showPluginSettings(id),controller.busy),
  projectAction(controller,id,name,origin.kind==='gitHub'?origin.source.repo:undefined),
  iconAction('卸载 '+name,id+'-uninstall',icon('trash'),()=>confirmUninstall(controller,id,name,id+'-uninstall'),controller.busy)),
  pluginSwitch(controller,plugin));
 return element('div','settings-row plugin-list-row plugin-installed-row',
  pluginBadge(plugin),element('div','plugin-row-copy',
   pluginTitle(name,update?version+' → v'+update.version:version),meta),controls);
}

export interface PluginDeviceRooms {
 targets?:{devices:{id:string;name:string}[];controls:(did:string)=>Promise<{label:string;target:HomeTarget;writable:boolean}[]>};
 choices:readonly Room[];
 homeName?:string;
 selected:(pluginId:string)=>string;
 move:(pluginId:string,roomId:string)=>void;
 open:(pluginId:string)=>void;
}

function configurationRow(controller:PluginsController,plugin:InstalledPlugin,field:Setting){
 const value=plugin.settings?.[field.id]??('default' in field?field.default:'');
 const save=(next:string|number|boolean)=>void controller.configure(plugin,field.id,next);
 let input:HTMLButtonElement|HTMLInputElement;
 if(field.kind==='toggle')input=settingsSwitch(field.label,value===true,save);
 else if(field.kind==='choice')input=dropdownSelect({label:field.label,className:'settings-select',
  options:field.options.map(v=>({label:v,value:v})),value:String(value),change:save});
 else {
  input=element('input','settings-select');
  input.type=field.kind==='secret'?'password':field.kind==='number'?'number':'text';
  input.setAttribute('aria-label',field.label);
  input.value=field.kind==='secret'?'':String(value);
  if(field.kind==='number'){input.min=String(field.min);input.max=String(field.max);input.step=String(field.step);}
  else {input.maxLength=field.kind==='secret'?1024:512;input.autocomplete='off';}
  const editor=input;
  input.addEventListener('change',()=>{if(editor.reportValidity())save(field.kind==='number'?editor.valueAsNumber:editor.value);});
 }
 input.disabled=controller.busy;input.dataset.focusKey=plugin.manifest.id+'-setting-'+field.id;
 return row(field.label,field.kind==='secret'&&value===true?'已设置':'',input);
}
function operationRow(controller:PluginsController,plugin:InstalledPlugin,action:PluginAction,rooms?:PluginDeviceRooms){
 const home=action.kind==='homeRead'||action.kind==='homeWrite';
 const choices=rooms?.targets;
 let target:HomeTarget|undefined;
 const run=command(action.kind==='homeWrite'?'执行设备操作':'运行',plugin.manifest.id+'-run-'+action.id,
  ()=>{if(!home||target)void controller.invoke(plugin,action.id,target);},controller.busy||!plugin.enabled||home);
 const controls:HTMLElement[]=[];
 if(home && choices){
  const picker=element('span');
  let generation=0;
  const device=dropdownSelect({label:'家庭设备',className:'settings-select',value:'',options:[{label:'选择设备',value:''},...choices.devices.map(d=>({value:d.id,label:d.name}))],
   change:async id=>{
    const current=++generation;
    run.disabled=true;target=undefined;picker.replaceChildren();
    if(!id)return;
    try{
     const bindings=(await choices.controls(id)).filter(b=>action.kind==='homeRead'||b.writable);
     if(current!==generation||!picker.isConnected)return;
     picker.append(dropdownSelect({label:'设备控件',className:'settings-select',value:'',
      options:[{label:'选择控件',value:''},...bindings.map((b,i)=>({value:String(i),label:b.label}))],
      change:key=>{target=key===''?undefined:bindings[Number(key)]?.target;run.disabled=!plugin.enabled||!target;}}));
    }catch{if(current===generation)picker.textContent='无法读取设备控件';}
   }});
  device.disabled=controller.busy||!plugin.enabled;controls.push(device,picker);
 }
 const result=controller.actionResults.get(action.id);
 const detail=action.kind==='http'?action.method+' '+action.url:action.kind==='homeWrite'?'目标值 '+String(action.value):'';
 return row(action.label,detail,...controls,run,...(result!=null?[element('output','plugin-detail',String(result))]:[]));
}

function pluginDetail(controller:PluginsController,plugin:InstalledPlugin,deviceRooms?:PluginDeviceRooms){
 const {manifest,origin,enabled,rollback}=plugin,{id,name,version,description}=manifest;
 const back=command('返回插件列表','plugins-detail-back',()=>controller.showPluginSettings(),controller.busy);
 back.classList.add('plugin-detail-back');
 back.prepend(icon('back'));
 const header=element('div','settings-row plugin-list-row plugin-detail-header',
  pluginBadge(plugin),element('div','plugin-row-copy',pluginTitle(name,version,true)),
  element('div','plugin-row-actions',pluginStatus(enabled),pluginSwitch(controller,plugin)));
 const summary=element('div','settings-card',header,description?
  element('p','settings-row-description plugin-detail-summary',description):null);
 const content:HTMLElement[]=[back,summary];
 if(deviceRooms && manifest.devices.length){
  const roomSelect=dropdownSelect({label:'设备显示房间',className:'settings-select plugin-room-select',
   options:deviceRooms.choices.map(room=>({value:room.id,label:room.name})),value:deviceRooms.selected(id),
   change:room=>deviceRooms.move(id,room)});
  roomSelect.dataset.focusKey=id+'-display-room';
  roomSelect.disabled=deviceRooms.choices.length<2||controller.busy;
  content.push(settingsGroup('设备管理',element('div','settings-card',
   row('设备显示房间',deviceRooms.homeName??'',roomSelect),
   row('设备','查看连接状态和可调节的设备功能',
    command('查看设备',id+'-room',()=>deviceRooms.open(id),!enabled||controller.busy,true)))));
 }
 const fields=manifest.extensions?.settings??[];
 if(fields.length)content.push(settingsGroup('插件配置',element('div','settings-card',...fields.map(field=>configurationRow(controller,plugin,field)))));
 const actions=manifest.extensions?.actions??[];
 if(actions.length)content.push(settingsGroup('插件操作',element('div','settings-card',...actions.map(action=>operationRow(controller,plugin,action,deviceRooms)))));
 const management:HTMLElement[]=[];
 const update=controller.availableUpdate(plugin);
 if(origin.kind==='gitHub'||update){
  const choose=()=>controller.showUpdate(plugin,id+'-versions');
  management.push(row('插件更新','',
   command('检查更新',id+'-update',()=>void controller.checkUpdate(id),controller.busy),
   command(update?'更新':'历史版本',id+'-versions',choose,controller.busy,!!update)));
 }
 if(rollback)management.push(row('版本回退','',command('回退',id+'-rollback',()=>{
  controller.confirm('回退 '+name+' 到上一个验证通过的版本？','回退',
   ()=>void controller.setInstalled({type:'rollback',id},id),id+'-rollback');
 },controller.busy)));
 const uninstall=command('卸载',id+'-detail-uninstall',
  ()=>confirmUninstall(controller,id,name,id+'-detail-uninstall'),controller.busy);
 uninstall.classList.add('plugin-destructive');
 management.push(row('卸载插件','',uninstall));
 content.push(settingsGroup('插件管理',element('div','settings-card',...management)));
 return content;
}

function catalogRow(controller:PluginsController,entry:PluginDirectoryEntry,installed?:InstalledPlugin){
 const {id,name,version,repo,tag,category}=entry;
 const description=entry.description??installed?.manifest.description;
 const meta=element('div','plugin-catalog-meta',
  element('span','plugin-catalog-origin',element('span','plugin-catalog-repo',repo),
   element('span','plugin-catalog-release','GitHub Release')),
  category?element('span','plugin-category',category):null);
 const install=installed?element('span','plugin-catalog-pill plugin-installed-pill','已安装'):
  command('安装','plugins-catalog-'+id,()=>controller.showInstall(entry,'plugins-catalog-'+id),controller.busy);
 install.classList.add('plugin-catalog-pill');
 if(install instanceof HTMLButtonElement)install.setAttribute('aria-label','安装 '+name);
 return element('div','settings-row plugin-list-row plugin-catalog-row',
  pluginBadge(installed,entry.iconPng),
  element('div','plugin-row-copy',pluginTitle(name,version),
   description?element('div','settings-row-description plugin-catalog-description',description):null,meta),
  element('div','plugin-row-actions',
   projectAction(controller,'catalog-'+id,name,repo),projectAction(controller,'catalog-'+id,name,repo,tag,true),install));
}

function installedList(controller:PluginsController){
 const {installed,broken}=controller.installed;
 const rows=installed.map(plugin=>installedRow(controller,plugin));
 for(const {id} of broken){
  rows.push(element('div','settings-row plugin-list-row plugin-installed-row',
   pluginBadge(),element('div','plugin-row-copy',pluginTitle(id,''),
    element('span','settings-row-description','插件包暂不可用')),
   element('div','plugin-row-actions',
    iconAction('卸载 '+id,id+'-remove',icon('trash'),()=>confirmUninstall(controller,id,id,id+'-remove'),controller.busy))));
 }
 const empty=rows.length?element('p','settings-empty plugin-message','没有匹配的插件'):
  row('还没有安装插件','',command('打开商店','plugins-find',()=>controller.choose('discover'),controller.busy));
 return {content:element('div','settings-card plugin-list',...rows,empty),rows,empty};
}

function storeList(controller:PluginsController){
 const byId=new Map(controller.installed.installed.map(plugin=>[plugin.manifest.id,plugin]));
 const rows=controller.directory.map(entry=>catalogRow(controller,entry,byId.get(entry.id)));
 const empty=element('p','settings-empty plugin-message',controller.directoryLoading?'正在读取目录':
  rows.length?'没有匹配的插件':'暂无已收录插件');
 if(!controller.directoryLoading&&!rows.length)empty.classList.add('plugin-store-empty');
 const list=element('div','settings-card plugin-list',...rows);
 const local=command('本地上传','plugins-file',()=>void controller.requestPreview({type:'previewFile'},'plugins-file'),controller.busy);
 local.prepend(settingsContentIcon('folder-open'));
 const header=element('header','plugin-store-heading',element('h2','settings-group-title','收录目录'),local);
 const direct=command('查看插件','plugins-repository-preview',
  ()=>void controller.requestPreview({type:'previewLink',link:controller.search.discover.trim()},'plugins-repository-preview'),controller.busy);
 const source=element('div','settings-card plugin-direct-source',row('GitHub 插件','',direct));
 source.hidden=true;
 const retry=controller.discoveryError?element('div','settings-error plugin-message',
  element('span','',controller.discoveryError),command('重试','plugins-directory-retry',()=>void controller.discover(),controller.busy)):null;
 return {content:element('section','settings-group plugin-store',header,source,retry,list,empty),rows,empty,source,list};
}

const githubInstallLink=/^https:\/\/github\.com\/[a-z0-9-]+\/[a-z0-9._+-]+(?:\/releases(?:\/latest|\/tag\/[a-z0-9._+-]+)?)?\/?$/i;

function listView(controller:PluginsController){
 const {tab}=controller,store=tab==='discover'?storeList(controller):undefined;
 const {content,rows,empty}=store??installedList(controller);
 const tabs=element('div','plugin-tabs');
 tabs.setAttribute('role','group');
 tabs.setAttribute('aria-label','插件列表');
 for(const [key,label,count] of [
  ['installed','已安装',controller.installed.installed.length+controller.installed.broken.length],
  ['discover','商店',controller.directory.length||(controller.directoryLoading||controller.discoveryError?'—':0)],
 ] as const){
  const control=button(label,'plugin-tab',()=>controller.choose(key));
  control.dataset.focusKey='plugins-tab-'+key;
  control.setAttribute('aria-pressed',String(tab===key));
  control.disabled=controller.busy;
  control.append(element('span','plugin-tab-count',String(count)));
  tabs.append(control);
 }
 const search=element('input');
 search.type='search';
 search.className='plugin-search-input';
 search.dataset.focusKey='plugins-search';
 search.placeholder='搜索插件';
 search.setAttribute('aria-label',store?'搜索插件或粘贴 GitHub 链接':'搜索插件');
 search.maxLength=512;
 search.value=controller.search[tab];
 const searchBox=element('label','plugin-search',icon('search'),search);
 const searchable=rows.map(row=>row.textContent?.toLocaleLowerCase()??'');
 function filter(){
  const query=search.value.trim().toLocaleLowerCase(),link=!!store&&githubInstallLink.test(query);
  for(const [index,item] of rows.entries())item.hidden=!searchable[index].includes(query);
  const matched=rows.some(item=>!item.hidden);
  if(store){
   store.source.hidden=!link;
   store.list.hidden=!matched;
  }
  empty.hidden=link||matched;
 }
 search.addEventListener('input',()=>{controller.search[tab]=search.value;filter();});
 filter();
 return [element('div','plugin-toolbar',tabs,searchBox),content];
}

function focusAfterRender(page:HTMLElement,controller:PluginsController,key:string,group?:HTMLElement){
 queueMicrotask(()=>{
  if(!page.isConnected||group?.contains(document.activeElement))return;
  const target=[...page.querySelectorAll<HTMLElement>('[data-focus-key]')].find(node=>
   node.dataset.focusKey===key&&!node.matches(':disabled')&&!node.closest('[hidden]'));
  if(target){target.focus();if(controller.settingsFocusKey===key)controller.settingsFocusKey=undefined;}
 });
}

function pluginDialog(title:string,close:()=>void,busy:boolean,body:HTMLElement,confirm:HTMLButtonElement,cancelKey='plugins-cancel'){
 const dismiss=iconAction('关闭','plugins-dialog-close',icon('close'),close,busy);
 const cancel=command('取消',cancelKey,close,busy);
 cancel.autofocus=!busy;
 const heading=element('h2','plugin-dialog-title',title);
 heading.id='plugin-dialog-title';
 const dialog=element('dialog','plugin-dialog',
  element('header','plugin-dialog-header',heading,dismiss),body,
  element('footer','plugin-dialog-footer',cancel,confirm));
 dialog.setAttribute('aria-labelledby',heading.id);
 const summary=body.querySelector('.plugin-dialog-summary');
 if(summary){summary.id='plugin-dialog-summary';dialog.setAttribute('aria-describedby',summary.id);}
 dialog.addEventListener('keydown',event=>{if(event.key==='Escape')event.stopPropagation();});
 dialog.addEventListener('cancel',event=>{event.preventDefault();if(!busy)close();});
 if(!busy)dismissOnBackdrop(dialog,close);
 queueMicrotask(()=>{
  if(!dialog.isConnected||dialog.open)return;
  dialog.showModal();
  dialog.querySelector<HTMLInputElement>('.plugin-install-input:not(:disabled)')?.focus();
 });
 return dialog;
}

type VersionPickerState=Pick<NonNullable<PluginsController['updateDialog']>,
 'latest'|'history'|'releases'|'loading'|'selected'|'error'>;

function appendVersions(body:HTMLElement,controller:PluginsController,state:VersionPickerState,onVersionChange?:()=>void){
 const {latest,history,releases,loading,selected,error}=state,{busy}=controller;
 const versionChoice=(label:string,version:string|undefined,isHistory:boolean)=>{
  const radio=element('input');
  radio.type='radio';radio.name='plugin-release-kind';radio.checked=history===isHistory;
  radio.disabled=busy||(!isHistory&&!latest);
  radio.dataset.focusKey=isHistory?'plugins-release-history':'plugins-release-latest';
  radio.addEventListener('change',()=>{
   controller.settingsFocusKey=radio.dataset.focusKey;
   controller.chooseReleaseHistory(isHistory);
  });
  return element('label','plugin-version-choice',radio,element('span','',label),
   version?element('span','plugin-dialog-secondary','v'+version):null);
 };
 const choices=element('fieldset','plugin-version-choices',element('legend','','版本'),
  element('div','plugin-version-options',versionChoice('最新稳定版',latest?.version,false),
   versionChoice('选择历史版本',undefined,true)));
 body.append(choices);
 if(history){
  if(loading)body.append(element('p','plugin-dialog-secondary','正在读取历史版本…'));
  else if(releases?.length){
   const select=dropdownSelect({
    label:'历史版本',
    className:'settings-select plugin-release-select',
    options:releases.map(release=>({value:release.tag,label:'v'+release.version})),
    value:selected,
    change:value=>{state.selected=value;onVersionChange?.();},
   });
   select.dataset.focusKey='plugins-release-select';
   select.disabled=busy;
   body.append(select);
  }else if(!error)body.append(element('p','plugin-dialog-secondary','暂无可选历史版本'));
 }
}

function appendDialogError(body:HTMLElement,error?:string){
 if(!error)return;
 const message=element('p','settings-error',error);
 message.setAttribute('role','alert');body.append(message);
}

function updateDialog(controller:PluginsController,state:NonNullable<PluginsController['updateDialog']>){
 const {plugin,latest,history,loading,selected,error}=state,{busy}=controller;
 const body=element('div','plugin-dialog-body',element('p','plugin-dialog-summary',
  plugin.manifest.name+' · 已安装 v'+plugin.manifest.version));
 appendVersions(body,controller,state);
 appendDialogError(body,error);
 const confirm=command(busy?'正在更新…':'更新','plugins-confirm-update',
  ()=>void controller.updatePlugin(),busy||(history?loading||!selected:!latest),true);
 return pluginDialog('更新插件',()=>controller.closeUpdate(),busy,body,confirm);
}

function installDialog(controller:PluginsController,state:NonNullable<PluginsController['installDialog']>){
 const {entry,preview,step,history,loading,selected,error}=state,{busy}=controller;
 const {name,version}=preview?.manifest??entry!;
 const origin=preview?.origin,repo=origin?.kind==='gitHub'?origin.source.repo:entry?.repo;
 const source=repo??'本地 ZIP';
 const body=element('div','plugin-dialog-body');
 const close=()=>controller.closeInstall();
 let confirm:HTMLButtonElement;
 if(step==='select'){
  const summary=element('p','plugin-dialog-summary');
  const refreshSummary=()=>{
   const chosenVersion=history?state.releases?.find(release=>release.tag===state.selected)?.version:entry?.version??version;
   const target=(entry?.name??name)+(chosenVersion?' v'+chosenVersion:'');
   const action=entry?`从${history?' GitHub ':'插件注册表'}下载 ${target} 并安装`:`安装 ${target}`;
   summary.textContent=`将${action}到本地插件目录，是否继续？`;
  };
  refreshSummary();
  body.append(summary);
  if(entry)appendVersions(body,controller,state,refreshSummary);
  if(repo){
   const release=button('查看 GitHub Release','plugin-release-link',
    ()=>void controller.openProject(repo,history?state.selected:entry?.tag??(origin?.kind==='gitHub'?origin.source.tag:undefined)));
   release.dataset.focusKey='plugins-install-release';
   release.disabled=busy;
   body.append(release);
  }else body.append(element('p','plugin-dialog-secondary',source));
  confirm=command(busy?'正在准备…':'安装','plugins-confirm-install',
   ()=>void controller.install(),busy||(history&&(loading||!selected)),true);
 }else{
  const required=preview?.confirmation??'';
  body.append(element('div','plugin-install-source',pluginBadge(),element('strong','',name),
   element('span','plugin-dialog-secondary',source)));
  if(step==='risk'){
   const warning=element('p','plugin-install-warning',icon('warning'),
    element('strong','','此插件来自第三方发布者'));
   const requested=preview?.manifest.extensions?.permissions??[];
   const names:Record<string,string>={hid:'USB 设备读写',bluetoothStatus:'蓝牙状态',https:'HTTPS 请求',homeRead:'读取所选家庭设备',homeWrite:'控制所选家庭设备'};
   const details=[requested.length?'请求权限：'+requested.map(p=>names[p]??p).join('、'):'请核对插件声明的操作及访问范围。','请在信任发布者及安装包来源时继续。'];
   body.append(warning,element('ul','plugin-install-risks',...details.map(text=>element('li','',text))));
   confirm=command('我已阅读并理解风险','plugins-acknowledge-risk',
    ()=>void controller.acknowledgeInstallRisk(),busy,true);
  }else{
   const input=element('input','plugin-install-input');
   input.type='text';input.autocomplete='off';input.spellcheck=false;input.value=state.typed;input.disabled=busy;
   input.dataset.focusKey='plugins-install-input';
   const label=element('label','plugin-install-label',
    element('span','','输入确认文本后安装'),element('code','',required),input);
   body.append(label);
   confirm=command(busy?'正在安装…':'安装此插件','plugins-confirm-install',
    ()=>void controller.install(),busy||state.typed!==required,true);
   input.addEventListener('input',()=>{state.typed=input.value;confirm.disabled=busy||state.typed!==required;});
   input.addEventListener('keydown',event=>{if(event.key==='Enter'&&!confirm.disabled){event.preventDefault();confirm.click();}});
  }
 }
 appendDialogError(body,error);
 return pluginDialog('安装插件',close,busy,body,confirm,'plugins-cancel-install');
}

export function pluginsSettings(controller:PluginsController,deviceRooms?:PluginDeviceRooms){
 const selected=controller.settingsPlugin;
 const page=element('div','settings-groups plugins-panel');
 if(controller.error)page.append(element('p','settings-error',controller.error));
 if(!controller.ready){
  if(controller.error)page.append(command('重试','plugins-retry',()=>void controller.open()));
  return page;
 }
 if(controller.confirmation?.modal){
  const {message,label}=controller.confirmation;
  const confirm=command(label,'plugins-confirm',()=>controller.decide(true),controller.busy,true);
  confirm.classList.add('plugin-danger-action');
  page.append(pluginDialog('卸载插件',()=>controller.decide(false),controller.busy,
   element('div','plugin-dialog-body',element('p','plugin-dialog-summary',message)),confirm));
 }else if(controller.confirmation){
  const {message,label}=controller.confirmation;
  const card=settingsGroup('确认操作',element('div','settings-card',row(message,'',
   command('取消','plugins-cancel',()=>controller.decide(false)),
   command(label,'plugins-confirm',()=>controller.decide(true),controller.busy,true))));
  card.setAttribute('role','group');
  page.append(card);
  focusAfterRender(page,controller,'plugins-cancel',card);
 }
 if(controller.updateDialog){
  const dialog=updateDialog(controller,controller.updateDialog);
  page.append(dialog);
  const key=controller.settingsFocusKey;
  if(key?.startsWith('plugins-release-'))focusAfterRender(page,controller,key);
 }
 if(controller.installDialog){
  page.append(installDialog(controller,controller.installDialog));
  const key=controller.settingsFocusKey;
  if(key?.startsWith('plugins-release-'))focusAfterRender(page,controller,key);
 }
 page.append(...(selected?pluginDetail(controller,selected,deviceRooms):listView(controller)));
 page.addEventListener('keydown',event=>{
  if(event.key!=='Escape'||controller.busy)return;
  if(controller.confirmation)controller.decide(false);
  else if(controller.installDialog)controller.closeInstall();
  else if(selected)controller.showPluginSettings();
  else return;
  event.stopPropagation();
 });
 if(!controller.confirmation&&!controller.installDialog&&!controller.updateDialog&&controller.settingsFocusKey)
  focusAfterRender(page,controller,controller.settingsFocusKey);
 return page;
}
