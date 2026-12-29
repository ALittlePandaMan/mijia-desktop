import {checkbox,statusBadge} from '../ui-kit/controls/form';
import {mountModal} from '../ui-kit/overlays/modal';
import {dropdownSelect} from './dropdown';
import {isTauri} from '@tauri-apps/api/core';
import {api} from '../api';
import type {ApplicationSettingsView,AppUpdateStatus,DesktopOptions} from '../application-settings';
import {mcpHomeSelected,mcpPluginAllowed,selectMcpHome,setMcpPluginAllowed} from '../application-settings';
import {
 pluginV3,
 type PluginV3IssuedMcpConfirmToken,
 type PluginV3McpHighRiskDeviceTargets,
 type PluginV3Summary,
} from '../plugin-v3';
import {SHARED_DEVICES_HOME_ID,type Home} from '../types';
import type {SettingsPanelState} from './settings-page';
import {button,element} from './dom';
import {icon} from '../icons';
import {settingsContentIcon,settingsCopy,settingsGroup,settingsSwitch} from './settings-content';
import appIconUrl from '../assets/brand/app-icon-blue.svg?url';
import './settings-mcp.css';
import './plugins-settings.css';
import {showToast} from './toast';
import {updateCheckMessage} from '../update-feedback';
import {AssistantAuthorizationController} from '../assistant-authorization';
import {assistantAuthorization} from './assistant-authorization';

const UPDATE_CHECK_INTERVAL = 6 * 60 * 60 * 1000;
const STAR_DISMISSAL_KEY = 'mijia.about.star-dismissed.';

export interface McpConfirmTokenModalOptions {
 listTargets?: (pluginId: string) => Promise<PluginV3McpHighRiskDeviceTargets[]>;
 issueToken?: (cardId: string, target: string) => Promise<PluginV3IssuedMcpConfirmToken>;
 copyText?: (text: string) => Promise<void>;
}

/**
 * Explicit high-risk secondary confirmation dialog for issuing a 5-minute single-use
 * MCP `confirmToken` bound to a specific L2/L3 plugin device cardId and writable target.
 */
export function openMcpConfirmTokenModal(
 pluginId: string,
 pluginName: string,
 options: McpConfirmTokenModalOptions = {}
): void {
 const listTargets = options.listTargets ?? ((id: string) => pluginV3.mcpHighRiskTargets(id));
 const issueToken =
  options.issueToken ?? ((cardId: string, target: string) => pluginV3.issueMcpConfirmToken(cardId, target));
 const copyText = options.copyText ?? ((text: string) => navigator.clipboard.writeText(text));

 let close = () => {};
 const dismiss = button('', 'settings-action plugin-icon-action', () => close());
 dismiss.setAttribute('aria-label', '关闭');
 dismiss.dataset.focusKey = 'mcp-confirm-close';
 dismiss.append(icon('close'));

 const cancel = button('取消', 'settings-action', () => close());
 cancel.dataset.focusKey = 'mcp-confirm-cancel';

 const issueBtn = button('确认并签发令牌', 'settings-action settings-update-primary ui-panel-primary plugin-danger-action', () => {
  void doIssue();
 });
 issueBtn.dataset.focusKey = 'mcp-confirm-issue';
 issueBtn.disabled = true;

 const title = element('h2', 'plugin-dialog-title', `签发 MCP 高危硬件确认令牌 · ${pluginName}`);
 title.id = `mcp-confirm-title-${pluginId}`;

 const warning = element(
  'div',
  'plugin-install-warning',
  element(
   'span',
   '',
   '该令牌仅授权单次 L2/L3 底层硬件写入并绑定所选设备与目标参数，有效期 5 分钟，使用后立即失效。'
  )
 );

 const body = element('div', 'plugin-dialog-body', warning);
 const selectionHost = element('div', 'mcp-confirm-targets', element('p', 'plugin-dialog-secondary', '正在读取该插件已注册的 L2/L3 硬件目标…'));
 const resultBox = element('div', 'plugin-dialog-secondary plugin-sha-box');
 resultBox.hidden = true;
 const errorText = element('p', 'settings-caption');
 errorText.hidden = true;
 body.append(selectionHost, resultBox, errorText);

 const dialog = element(
  'dialog',
  'plugin-dialog mcp-confirm-dialog',
  element('header', 'plugin-dialog-header', title, dismiss),
  body,
  element('footer', 'plugin-dialog-footer', cancel, issueBtn)
 );
 dialog.setAttribute('aria-labelledby', title.id);
 dialog.dataset.mcpConfirmDialog = pluginId;
 document.body.append(dialog);
 close = () => {
  dialog.remove();
 };
 mountModal({ dialog, close, dismissible: () => true, initial: () => cancel });

 interface FlatTarget {
  key: string;
  cardId: string;
  target: string;
  label: string;
 }
 let flatTargets: FlatTarget[] = [];
 let selectedKey = '';
 let issuing = false;

 const syncIssueButton = () => {
  issueBtn.disabled = issuing || !selectedKey;
 };

 async function doIssue(): Promise<void> {
  const chosen = flatTargets.find((t) => t.key === selectedKey);
  if (!chosen || issuing) return;
  issuing = true;
  errorText.hidden = true;
  syncIssueButton();
  try {
   const issued = await issueToken(chosen.cardId, chosen.target);
   const mins = Math.max(1, Math.round(issued.expiresInMs / 60000));
   const codeEl = element('code', 'plugin-sha-code', issued.token);
   codeEl.dataset.mcpIssuedToken = issued.token;
   const copyBtn = button('复制令牌', 'settings-action', () => {
    void copyText(issued.token)
     .then(() => showToast(document.body, '已复制一次性确认令牌', true))
     .catch(() => showToast(document.body, '复制令牌失败，请手动复制', false));
   });
   copyBtn.dataset.focusKey = 'mcp-confirm-copy';
   resultBox.hidden = false;
   resultBox.replaceChildren(
    element('strong', '', `一次性 confirmToken（有效期 ${mins} 分钟，绑定 ${chosen.label}）：`),
    codeEl,
    element('div', 'mcp-confirm-result-actions', copyBtn)
   );
  } catch (err) {
   errorText.textContent =
    err && typeof err === 'object' && 'message' in err ? String((err as { message: unknown }).message) : '签发确认令牌失败，请重试。';
   errorText.hidden = false;
  } finally {
   issuing = false;
   syncIssueButton();
  }
 }

 void listTargets(pluginId)
  .then((devices) => {
   flatTargets = [];
   for (const dev of devices) {
    for (const item of dev.targets) {
     const opLabel = item.operation === 'setProperty' ? '属性' : '动作';
     flatTargets.push({
      key: `${dev.cardId}|${item.target}`,
      cardId: dev.cardId,
      target: item.target,
      label: `${dev.name} · ${item.label}（${opLabel}: ${item.target} · ${item.riskTier}）`,
     });
    }
   }
   if (!flatTargets.length) {
    selectionHost.replaceChildren(
     element('p', 'plugin-dialog-secondary', '该插件当前未注册任何运行中的 L2/L3 可写硬件目标，请先启用并连接设备。')
    );
    selectedKey = '';
    syncIssueButton();
    return;
   }
   selectedKey = flatTargets[0].key;
   const select = dropdownSelect({
    label: '选择授权的硬件设备与目标',
    className: 'settings-select plugin-release-select',
    options: flatTargets.map((t) => ({ value: t.key, label: t.label })),
    value: selectedKey,
    change: (next) => {
     selectedKey = next;
     resultBox.hidden = true;
     syncIssueButton();
    },
   });
   select.dataset.focusKey = 'mcp-confirm-target-select';
   selectionHost.replaceChildren(
    element('label', 'plugin-install-label', element('span', '', '目标 L2/L3 设备与可写属性 / 动作：'), select)
   );
   syncIssueButton();
  })
  .catch(() => {
   selectionHost.replaceChildren(element('p', 'settings-caption', '读取插件硬件目标列表失败。'));
   selectedKey = '';
   syncIssueButton();
  });
}

export class ApplicationSettingsController{
 data?:ApplicationSettingsView;private plugins:PluginV3Summary[]=[];private queue=Promise.resolve();private version=0;private pending=0;private error='';
  constructor(private changed:()=>void,private feedback?:()=>void){}
 private readonly assistant=new AssistantAuthorizationController(api,()=>this.changed(),message=>showToast(document.body,message,false));
 private updateBusy=false;private updateError='';private aboutNotesOpen=false;
 private disposed=false;
 private automaticCheck?:ReturnType<typeof setInterval>;
 private notifiedVersion?:string;
 private installFailureRevision=-1;
 private reportInstallFailure(status:AppUpdateStatus){
  if(this.disposed||!status.installFailure||status.state!=='error'||status.revision<=this.installFailureRevision)return;
  this.installFailureRevision=status.revision;
  showToast(document.body,status.message,false);
 }
 private dismissedStarVersions=new Set<string>();
 get saving():boolean{return this.pending>0;}

 dispose():void{
  this.disposed=true;
  ++this.version;
  clearInterval(this.automaticCheck);
  this.automaticCheck=undefined;
 }
 private syncAutomaticCheck():void{
  if(this.disposed||!this.data?.desktopOptions.autoCheckUpdates||!this.data.update.supported){
   clearInterval(this.automaticCheck);
   this.automaticCheck=undefined;
   return;
  }
  if(this.automaticCheck!==undefined)return;
  this.automaticCheck=setInterval(()=>{void this.checkUpdate(true);},UPDATE_CHECK_INTERVAL);
  void this.checkUpdate(true);
 }
 private async checkUpdate(automatic=false):Promise<void>{
  const timer=this.automaticCheck;
  if(this.disposed||this.updateBusy||automatic&&timer===undefined)return;
  if(['checking','downloading','ready','installing'].includes(this.data?.update.state??''))return;
  this.updateBusy=true;
  this.updateError='';
  this.changed();
  try{
   const status=await api.checkAppUpdate();
   if(this.disposed||status.revision<(this.data?.update.revision??0))return;
   this.acceptUpdate(status,false);
   if(automatic&&(timer!==this.automaticCheck||status.state!=='available'||status.latestVersion===this.notifiedVersion))return;
   const message=updateCheckMessage(status);
   if(message){
    if(status.state==='available'&&status.latestVersion)this.notifiedVersion=status.latestVersion;
    showToast(document.body,message,status.state!=='error');
   }
  }catch{
   if(!automatic&&!this.disposed)showToast(document.body,'检查更新失败，请重试。',false);
  }finally{
   this.updateBusy=false;
   if(!this.disposed)this.changed();
  }
 }

 acceptUpdate(status:AppUpdateStatus,notify=true):void{if(this.data&&status.revision>=this.data.update.revision){this.data.update=status;this.reportInstallFailure(status);if(status.state!=='error')this.updateError='';if(notify)this.changed();}}
 private async updateAction(operation:()=>Promise<AppUpdateStatus|void>):Promise<void>{
  if(this.updateBusy)return;this.updateBusy=true;this.updateError='';this.changed();
  try{const status=await operation();if(status)this.acceptUpdate(status,false);}
  catch(error){this.updateError=typeof error==='object'&&error&&'message' in error?String(error.message):'更新操作未完成，请重试。';}
  finally{this.updateBusy=false;this.changed();}
 }
 private aboutCard():HTMLElement{
  const status=this.data!.update,card=element('section','settings-card settings-about-card');
  const busy=this.updateBusy||['checking','downloading','ready','installing'].includes(status.state);
  const logo=element('img','settings-about-logo');logo.src=appIconUrl;logo.alt='';logo.draggable=false;
  const identity=element('div','settings-about-identity',element('h2','settings-about-name','米家Desktop'),element('p','settings-about-version',`版本 ${status.currentVersion}`));
  const check=button(status.state==='checking'?'检查中…':'检查更新','settings-action settings-about-button',()=>{void this.checkUpdate();});
  check.dataset.focusKey='app-update-check';check.disabled=busy||!status.supported;
  card.append(element('header','settings-about-header',element('div','settings-about-brand',logo,identity),check));
  const result=element('div','settings-update-result');result.dataset.state=this.updateError?'error':status.state;result.setAttribute('role','status');result.setAttribute('aria-live','polite');
  if(this.updateError||['downloading','ready','installing'].includes(status.state))result.append(element('span','settings-update-message',this.updateError||status.message));
  result.hidden=!result.childElementCount&&status.state!=='downloading';
  if(status.state==='downloading'){
   const progress=element('progress','settings-update-progress');progress.setAttribute('aria-label','更新下载进度');
   if(status.totalBytes){progress.max=status.totalBytes;progress.value=Math.min(status.downloadedBytes,status.totalBytes);}
   result.append(progress,element('small','settings-update-checked',`${(status.downloadedBytes/1048576).toFixed(1)} MB${status.totalBytes?` / ${(status.totalBytes/1048576).toFixed(1)} MB`:''}`));
  }
  const updateRow=element('div','settings-about-update-row');
  let notes:HTMLParagraphElement|undefined;
  if(status.notes&&status.latestVersion&&status.latestVersion!==status.currentVersion){
   const content=element('p','settings-update-notes',status.notes.slice(0,16000));
   content.id='settings-update-notes';
   content.hidden=!this.aboutNotesOpen;
   const disclosure=button(`版本 ${status.latestVersion} 更新内容`,'settings-update-disclosure',()=>{
    this.aboutNotesOpen=!this.aboutNotesOpen;
    content.hidden=!this.aboutNotesOpen;
    disclosure.setAttribute('aria-expanded',String(this.aboutNotesOpen));
   });
   disclosure.prepend(icon('chevron','settings-disclosure-arrow'));
   disclosure.dataset.focusKey='app-update-notes';
   disclosure.setAttribute('aria-controls',content.id);
   disclosure.setAttribute('aria-expanded',String(this.aboutNotesOpen));
   updateRow.append(disclosure);
   notes=content;
  }
  if(status.canInstall||status.canDownload){
   let label='立即更新';
   if(status.canInstall||status.state==='downloading')label='更新中…';
   if(status.canInstall&&status.state==='error')label='重试更新';
   const action=button(label,'settings-action settings-about-button settings-update-primary ui-panel-primary',()=>{void this.updateAction(()=>api.startAppUpdate());});
   action.dataset.focusKey=status.canInstall?'app-update-install':'app-update-download';
   action.disabled=busy;
   updateRow.append(action);
  }
  if(updateRow.childElementCount||!result.hidden){
   card.append(element('div','settings-about-update',updateRow.childElementCount>0&&updateRow,!result.hidden&&result,notes));
  }
  const links=element('div','settings-about-links');
  const github=button('GitHub','settings-action settings-about-link',()=>{void this.updateAction(()=>api.openAppProject('github'));},'github');
  const feedback=button('问题反馈','settings-action settings-about-link',()=>this.feedback?.(),'info');
  feedback.dataset.focusKey='device-feedback';
  links.append(github,feedback);
  const history=button('更新日志','settings-action settings-about-link',()=>{void this.updateAction(()=>api.openAppReleaseNotes());});history.prepend(icon('records'));history.dataset.focusKey='app-update-history';links.append(history);
  const autoCheck=settingsSwitch('自动检查更新',this.data!.desktopOptions.autoCheckUpdates,value=>this.changeDesktopOption('autoCheckUpdates',value));
  autoCheck.dataset.focusKey='app-update-auto';
  autoCheck.disabled=!status.supported;
  card.append(element('footer','settings-about-description',links,
   element('div','settings-about-auto-check',settingsCopy('自动检查更新'),autoCheck)));
  const promotion=this.aboutStar(status.currentVersion,links.querySelector('button'));
  if(promotion)card.append(promotion);
  return card;
 }
 private aboutStar(version:string,focusAfterClose:HTMLButtonElement|null):HTMLElement|undefined{
  if(!version)return;
  const key=STAR_DISMISSAL_KEY+version;
  if(this.dismissedStarVersions.has(version))return;
  try{if(localStorage.getItem(key)==='1')return;}catch{/* Remember the dismissal in this window if storage is unavailable. */}
  const star=element('span','settings-about-star','★');
  star.setAttribute('aria-hidden','true');
  const message=element('p','settings-about-star-text',star,element('span','','如果米家 Desktop 帮到了你，欢迎在 GitHub 点个 Star。'));
  const open=button('去点 Star','settings-action settings-about-star-link',()=>{void this.updateAction(()=>api.openAppProject('github'));},'github');
  open.dataset.focusKey='app-project-star';
  const dismiss=button('','settings-about-star-close',()=>{
   this.dismissedStarVersions.add(version);
   try{localStorage.setItem(key,'1');}catch{/* The current window still keeps the choice. */}
   promotion.remove();focusAfterClose?.focus({preventScroll:true});
  },'close');
  dismiss.setAttribute('aria-label','关闭 GitHub Star 提示');
  dismiss.dataset.focusKey='app-project-star-dismiss';
  const promotion=element('div','settings-about-promotion',message,element('div','settings-about-star-actions',open,dismiss));
  return promotion;
 }
 private read?:{version:number;promise:Promise<void>};
 load(force=false):Promise<void>{
  if(!isTauri()||this.disposed)return Promise.resolve();
  const version=this.version;
  if(!force&&this.read?.version===version)return this.read.promise;
  const request={version,promise:Promise.resolve()};this.read=request;
  request.promise=this.loadCurrent(request,force).finally(()=>{if(this.read===request)this.read=undefined;});
  return request.promise;
 }
 private async loadCurrent(request:{version:number},force:boolean):Promise<void>{
  const current=()=>this.read===request&&request.version===this.version&&!this.disposed;
  const before=JSON.stringify([this.data,this.plugins,this.error]);
  try{
   const [data,plugins]=await Promise.all([api.applicationSettings(),pluginV3.list().catch(()=>this.plugins)]);
   if(!current())return;
   this.plugins=plugins;
   if(this.data&&this.data.update.revision>data.update.revision)data.update=this.data.update;
   if(data.scope!==this.data?.scope){this.assistant.setAccount(data.scope);++this.version;}
   else if(this.data&&this.pending&&!force){data.settings=this.data.settings;data.desktopOptions=this.data.desktopOptions;data.autostart=this.data.autostart;}
   this.data=data;this.error='';this.reportInstallFailure(data.update);
   if(!this.pending||force)this.syncAutomaticCheck();
  }catch{if(!current())return;this.error='设置不可用';}
  if(!this.disposed&&before!==JSON.stringify([this.data,this.plugins,this.error]))this.changed();
 }
 private save(change:(data:ApplicationSettingsView)=>void,autostart?:boolean):void{
  this.queueSave(change,next=>api.changeApplicationSettings(next.settings,autostart));
 }
 changeDesktopOption(option:keyof DesktopOptions,enabled:boolean):void{
  this.queueSave(data=>{data.desktopOptions[option]=enabled;},()=>api.changeDesktopOption(option,enabled));
 }
 private queueSave(change:(data:ApplicationSettingsView)=>void,save:(next:ApplicationSettingsView)=>Promise<ApplicationSettingsView>):void{
  if(!this.data)return;const next=structuredClone(this.data);change(next);this.data=next;const version=++this.version;++this.pending;this.changed();
  if(!next.desktopOptions.autoCheckUpdates)this.syncAutomaticCheck();
  this.queue=this.queue.catch(()=>{}).then(async()=>{try{const result=await save(next);if(this.version===version){if(this.data&&this.data.update.revision>result.update.revision)result.update=this.data.update;this.data=result;this.error='';this.syncAutomaticCheck();}}catch{if(this.version===version){await this.load(true);this.error='设置未保存';}}finally{--this.pending;}if(!this.disposed)this.changed();});
 }
 private row(label:string,control:HTMLElement,description=''):HTMLElement{return element('div','settings-row',settingsCopy(label,description),control);}
 private toggle(key:string,label:string,value:boolean,change:(value:boolean)=>void,description=''):HTMLElement{
  const control=settingsSwitch(label,value,change);control.dataset.focusKey=key;return this.row(label,control,description);
 }
 private choice(key:string,label:string,value:string,options:{value:string;label:string}[],change:(value:string)=>void,description=''):HTMLElement{
     const select=dropdownSelect({label,options,value,className:'settings-select',change});select.dataset.focusKey=key;return this.row(label,select,description);
 }
 private number(key:string,label:string,value:number,change:(value:number)=>void):HTMLElement{
  const input=element('input','settings-number');input.type='text';input.inputMode='numeric';input.pattern='[0-9]*';input.maxLength=5;input.defaultValue=String(value);input.value=String(value);input.dataset.focusKey=key;input.setAttribute('aria-label',label);input.addEventListener('change',()=>{const n=Number(input.value);if(/^\d{4,5}$/.test(input.value)&&Number.isInteger(n)&&n>=1024&&n<=65535)change(n);else input.value=String(value);});return this.row(label,input);
 }
 private async action(operation:()=>Promise<unknown>):Promise<void>{try{await operation();this.error='';}catch{this.error='操作未完成';}this.changed();}
 private async copy():Promise<void>{const config=await api.mcpConnectionConfig();await navigator.clipboard.writeText(config);}
 card(category:'application'|'mcp'|'about',_view:SettingsPanelState,homes:readonly Home[],currentHome:string):HTMLElement{
  const card=element('div','settings-card');const data=this.data;
  if(!data){card.append(this.row(category==='application'?'应用设置':category==='about'?'版本信息':'MCP',element('span','settings-list-count',this.error||'--')));return card;}
  if(category==='about')return this.aboutCard();
  const settings=data.settings;
  if(category==='application'){
  const application=element('div','settings-groups'),startup=element('div','settings-card'),background=element('div','settings-card');
  const silent=this.toggle('app-silent-autostart','静默启动',data.desktopOptions.silentAutostart===true,value=>this.changeDesktopOption('silentAutostart',value));
  silent.querySelector<HTMLButtonElement>('button')!.disabled=!data.autostart;
  startup.append(this.toggle('app-autostart','开机自启',data.autostart,value=>this.save(d=>{d.autostart=value;},value),'登录系统后自动启动米家 Desktop'),
   silent,this.toggle('app-start-monitor','启动后打开监控',settings.startupMonitor,value=>this.save(d=>{d.settings.startupMonitor=value;if(value&&!d.settings.startupHome&&d.scope){const home=homes.find(h=>h.id===currentHome)??homes[0];if(home)d.settings.startupHome={scope:d.scope,homeId:home.id};}}),'启动应用时，直接打开指定家庭的监控画面'));
  const home=this.choice('app-start-home','启动监控的家庭',settings.startupHome?.scope===data.scope?(settings.startupHome&&'allHomes' in settings.startupHome?'@all':settings.startupHome?.homeId??''):'',
   [{value:'',label:'选择家庭'},{value:'@all',label:'全屋'},...homes.map(h=>({value:h.id,label:h.name}))],value=>this.save(d=>{d.settings.startupHome=value&&d.scope?(value==='@all'?{scope:d.scope,allHomes:true}:{scope:d.scope,homeId:value}):null;}),'仅在启动后打开监控时生效');
  home.querySelector<HTMLButtonElement>('.settings-select')!.disabled=!settings.startupMonitor;
  startup.append(home);
  background.append(this.toggle('app-close-tray','关闭后在后台运行',settings.closeToTray,value=>this.save(d=>{d.settings.closeToTray=value;}),'关闭窗口后保留托盘图标与后台服务'),
   this.toggle('app-awake','全屏监控时保持唤醒',settings.keepAwake,value=>this.save(d=>{d.settings.keepAwake=value;}),'防止电脑在监控过程中自动休眠'));
  application.append(settingsGroup('启动',startup),settingsGroup('后台与电源',background));
   if(this.error)application.append(element('p','settings-caption',this.error));return application;
  }
  const mcp=element('div','settings-mcp-layout'),connection=element('section','settings-card settings-mcp-connection');
  connection.setAttribute('aria-label','MCP 连接设置');
  const realHomes=homes.filter(home=>!home.virtualShared&&home.id!==SHARED_DEVICES_HOME_ID);
  const selectedCount=realHomes.filter(h=>mcpHomeSelected(settings.mcp,data.scope,h.id)).length;
  const state=!settings.mcp.enabled?'stopped':!selectedCount?'waiting':data.mcpStatus.state;
  const status=statusBadge(state==='running'?'运行中':state==='waiting'?'请勾选家庭':state==='error'?'未启动':'已关闭','settings-mcp-status',state,true);
  const service=this.toggle('mcp-enabled','MCP 服务',settings.mcp.enabled,value=>this.save(d=>{d.settings.mcp.enabled=value;}),'允许此电脑上的 MCP 客户端连接。');service.classList.add('settings-mcp-service');service.insertBefore(status,service.lastElementChild);connection.append(service);
  const portField=this.number('mcp-local-port','本机端口',settings.mcp.localPort,value=>this.save(d=>{d.settings.mcp.localPort=value;}));
  portField.classList.add('settings-mcp-field');
  const address=element('div','settings-mcp-endpoint'),url=element('code','settings-mcp-url',`http://127.0.0.1:${settings.mcp.localPort}/mcp`),actions=element('div','settings-mcp-connection-actions');
  const action=(key:string,label:string,run:()=>Promise<unknown>,primary=false)=>{const node=button(label,`settings-action settings-mcp-button${primary?' settings-mcp-button-primary ui-panel-primary':''}`,()=>{void this.action(run);});node.prepend(settingsContentIcon(primary?'copy':'reset'));node.dataset.focusKey=key;actions.append(node);};
  action('mcp-copy-local','复制本机配置',()=>this.copy(),true);
  action('mcp-key-reset','重置访问密钥',async()=>{this.data=await api.mcpRotateKey();});
  address.append(element('span','settings-mcp-address-label','连接地址'),element('div','settings-mcp-address-value',url));connection.append(element('div','settings-mcp-fields',address,portField),actions);
  connection.append(this.toggle('mcp-expose-plugins','向 MCP 暴露插件设备',settings.mcp.exposePlugins===true,value=>this.save(d=>{d.settings.mcp.exposePlugins=value;}),'默认关闭；开启后允许通过固定工具读取插件设备，L2/L3 底层硬件写入默认拦截并需二次确认。'));
  if(data.mcpStatus.state==='error'&&data.mcpStatus.error)connection.append(element('p','settings-caption',data.mcpStatus.error.message));
  this.assistant.setAccount(data.scope);
  const pluginAccess=element('div','settings-card');
  if(!this.plugins.length){
   pluginAccess.append(element('p','settings-empty','暂无已安装插件。'));
  }else{
   for(const plugin of this.plugins){
    const name=(plugin.manifest&&typeof plugin.manifest.name==='string'?plugin.manifest.name:null)??plugin.id;
    const perm=(plugin.manifest?.permissions??{}) as {hardware?:{gpu?:boolean;fans?:boolean;wmi?:boolean}};
    const opt=(plugin.manifest?.optionalPermissions??{}) as {hardware?:{gpu?:boolean;fans?:boolean;wmi?:boolean}};
    const hasHighRisk=Boolean(plugin.sidecar||perm.hardware?.gpu||perm.hardware?.fans||perm.hardware?.wmi||opt.hardware?.gpu||opt.hardware?.fans||opt.hardware?.wmi);
    const l1Row=this.toggle(`mcp-plugin-l1-${plugin.id}`,`${name} · L1 控制`,mcpPluginAllowed(settings.mcp.pluginL1Allowed,plugin.id),
     value=>this.save(d=>{d.settings.mcp.pluginL1Allowed=setMcpPluginAllowed(d.settings.mcp.pluginL1Allowed,plugin.id,value);}),
     '允许 MCP 调用该插件的普通 L1 控制指令');
    l1Row.querySelector<HTMLButtonElement>('button')!.disabled=settings.mcp.exposePlugins!==true;
    pluginAccess.append(l1Row);
    if(hasHighRisk){
     const hwEnabled=mcpPluginAllowed(settings.mcp.pluginHwAllowed,plugin.id);
     const hwControl=settingsSwitch(`${name} · L2/L3 硬件写入`,hwEnabled,
      value=>this.save(d=>{d.settings.mcp.pluginHwAllowed=setMcpPluginAllowed(d.settings.mcp.pluginHwAllowed,plugin.id,value);}));
     hwControl.dataset.focusKey=`mcp-plugin-hw-${plugin.id}`;
     hwControl.disabled=settings.mcp.exposePlugins!==true;
     const hwActions=element('div','mcp-plugin-hw-actions');
     if(settings.mcp.exposePlugins===true&&hwEnabled){
      const issueTokenBtn=button('签发确认令牌','settings-action',()=>{openMcpConfirmTokenModal(plugin.id,name);});
      issueTokenBtn.dataset.focusKey=`mcp-plugin-hw-token-${plugin.id}`;
      hwActions.append(issueTokenBtn);
     }
     hwActions.append(hwControl);
     const hwRow=this.row(`${name} · L2/L3 硬件写入`,hwActions,'高危选项：开启后仍须配合 5 分钟有效二次确认令牌（confirmToken）才允许硬件写入');
     pluginAccess.append(hwRow);
    }
   }
  }
  mcp.append(settingsGroup('本机服务',connection),settingsGroup('插件控制权限',pluginAccess),settingsGroup('智能家居助手',assistantAuthorization(this.assistant,!!data.scope)));
  const families=element('section','settings-mcp-families');families.setAttribute('aria-label','控制的家庭');
  families.append(element('header','settings-mcp-family-heading',element('h2','settings-group-title','控制的家庭'),element('span','settings-list-count',`已选择 ${selectedCount} / ${realHomes.length}`)));
  const list=element('div','settings-card settings-mcp-family-list');
  for(const home of realHomes){
   const check=checkbox(`控制 ${home.name}`,mcpHomeSelected(settings.mcp,data.scope,home.id),`mcp-family-${home.id}`,
    checked=>this.save(d=>{if(d.scope)selectMcpHome(d.settings.mcp,d.scope,home.id,checked);}),!data.scope);
   const copy=element('span','settings-mcp-family-copy',element('strong','',home.name),element('small','',`${home.rooms.length} 个房间 · ID: ${home.id}`));
   list.append(element('label','settings-mcp-family',copy,check));
  }
  if(!realHomes.length)list.append(element('p','settings-assistant-caption',data.scope?'暂未读取到家庭，请刷新家庭列表。':'登录后可选择控制的家庭。'));
  families.append(list);mcp.append(families);
  if(this.error)mcp.append(element('p','settings-caption',this.error));return mcp;
 }
}
