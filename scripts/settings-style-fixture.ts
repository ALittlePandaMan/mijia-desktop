// Offline UI fixture: every IPC is mocked; device and assistant execution are denied.
import '../src/style.css';import '../src/theme.css';import '../src/ui/app-font.css';
import thermometer from '../website/public/devices/thermo.png?inline';
import {PluginsController} from '../src/plugins';
import toolManifest from '../plugins/example-tool/manifest.json';
import demoManifest from '../plugins/example/manifest.json';
import wledManifest from '../plugins/wled-example/manifest.json';
import gpuManifest from '../plugins/gpu-example/manifest.json';
import mchoseManifest from '../plugins/mchose-hub/manifest.json';
import pluginRegistry from '../plugins/compat/registry-v1.json';
import {mchoseSample} from '../src/fixtures/mchose-detail';
import type {Device,DevicePanel,Home,Json} from '../src/types';
import {ApplicationSettingsController} from '../src/ui/application-settings';
import {settingsPage,createSettingsViewState,captureSettingsView,restoreSettingsView,type SettingsCategory} from '../src/ui/settings-page';
import type {DesktopGridSettings} from '../src/desktop-widgets';
import {projectPreferences,type LocalPreferences} from '../src/local-preferences';
const params=new URLSearchParams(location.search),root=document.querySelector<HTMLElement>('#app')!;
const pluginApp=params.has('pluginApp'),wled=params.has('wled'),gpu=params.has('gpu');
const reportProfiles:Record<string,unknown>=mchoseManifest.reportProfiles;
const legacyDetail={bridgeVersion:1,entry:'detail/index.html',files:['detail/index.html'],read:['connection']};
const manifest=gpu?gpuManifest:wled?wledManifest:params.has('toolPlugin')?{...toolManifest,devices:[]}:pluginApp?{
 ...mchoseManifest,devices:mchoseManifest.devices.map(model=>({
  ...model,reports:'reports' in model?model.reports:reportProfiles[model.reportProfile],
 })),
 extensions:{...mchoseManifest.extensions,views:{
  ...mchoseManifest.extensions.views,
  'a5-pro-max-24g':{...mchoseManifest.extensions.views['a5-pro-max-24g'],detailPage:legacyDetail},
  'g87-24g':{...mchoseManifest.extensions.views['g87-24g'],detailPage:legacyDetail},
 }},
}:demoManifest;
const mockModels=(params.has('expandedModels')?['m7','g87-v2-24g']:['a5-pro-max-24g','g87-24g'])
 .map(id=>mchoseManifest.devices.find(model=>model.id===id)!);
const mockMouse=mchoseManifest.devices.find(model=>model.id==='a5-pro-max-24g')!;
const view=createSettingsViewState((params.get('category')??'mcp')as SettingsCategory),calls:{command:string;args:any}[]=[];
let auth=params.get('auth')??'authorized',failSave=false,qrCount=0,clipboard='',delay=30;
const homes:Home[]=[{id:'mock-one',name:'我的家',ownerId:'mock-account',shared:false,rooms:[{id:'r1',name:'客厅'},{id:'r2',name:'卧室'}]},
 {id:'mock-two',name:'父母家',ownerId:'mock-owner',shared:true,rooms:[{id:'r3',name:'客厅'}]},
 {id:'mock-three',name:'办公室',ownerId:'mock-account',shared:false,rooms:[]},
 {id:'@shared',name:'共享设备',ownerId:'',shared:true,rooms:[],virtualShared:true}];
if(params.has('manyRooms'))homes[0].rooms.push(...Array.from({length:16},(_,n)=>({id:`room-${n}`,name:`房间 ${n+1}`})));
const ordinaryDevice:Device={did:'mock-light',name:'客厅灯',online:true,model:'fixture.light.mock',roomId:'r1',roomName:'客厅',
 icon:'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7',
 specType:'urn:miot-spec-v2:device:light:0000A001:fixture-mock:1'};
const ordinaryPanel:DevicePanel={did:ordinaryDevice.did,model:ordinaryDevice.model,specType:ordinaryDevice.specType,
 services:[{siid:2,name:'light',description:'灯',actions:[],properties:[
  {siid:2,piid:1,name:'on',description:'开关',format:'bool',access:['read','write'],value:true},
 ]}]};
const displays:DesktopGridSettings={supported:true,displays:[{id:'one',name:'显示器 1 · 主屏幕',primary:true,width:2560,height:1440,scale:1.25,enabled:true,padding:{top:16,right:24,bottom:80,left:24},preset:'6x4',available:['6x4','8x6']},{id:'two',name:'显示器 2 · 竖屏',primary:false,width:1080,height:1920,scale:1,enabled:false,padding:{top:0,right:0,bottom:0,left:0},preset:'6x4',available:['6x4']}]};
const status=()=>({state:auth,expiresAt:auth==='authorized'?1893456000:null,authorizationGeneration:1,regionSupported:auth!=='assistantRegionUnsupported',scopeGuarantee:'householdDelegationUnverified',simpleAvailable:auth==='authorized',complexAvailable:auth==='authorized',unavailableReason:'',clientIdentity:'mock',skillVersion:'mock-v1',ssoAvailable:!['authorizationRequired','disabled'].includes(auth),reverifyRequired:auth==='authorizationRequired',autoReconnect:auth!=='disabled'});
const qr='data:image/svg+xml,'+encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><rect width="200" height="200" fill="white"/><text x="20" y="100">MOCK QR ONLY</text></svg>');
const pluginOrigin={kind:'gitHub',source:{repo:'example/demo',tag:'v0.1.0',digest:'0'.repeat(64),curated:true}};
const toolSettings:Record<string,unknown>={name:'访客',punctuation:'！'};
const legacyIssue={kind:'pluginLegacyApi',message:'此插件使用旧版接口。请先卸载，再从插件商店或本地 ZIP 安装新版。'};
const incompatibleIssue={kind:'pluginLegacyApi',message:'此插件使用旧版接口（API v1）。请选择 API v2 插件包。'};
let legacyInstalled=params.has('legacyInstalled');
let pluginInstalled=params.has('preinstalled'),pluginEnabled=pluginInstalled&&!params.has('disabled'),pluginValue=false;
const releaseFixture=params.has('pluginUpdates');
const latestRelease={tag:'v0.2.0',version:'0.2.0'};
const olderRelease={tag:'v0.1.0',version:'0.1.0'};
let installedRelease={tag:'v0.1.1',version:'0.1.1'},preparedRelease:typeof installedRelease|undefined;
let releaseFromZip=params.has('officialZip');
let failPluginUpdate=false;
const thirdPartyInstall=params.has('thirdPartyInstall');
let expectedInstallText:string|undefined,acknowledgedInstall=false;
const secondPlugin=params.has('secondPlugin'),demoId='mock-peripheral';
const widgetPins:{id:string;homeId:string;did:string}[]=[];
const pluginReaders=new Set<string>(),gpuAuthorized=new Set<string>(),mockValues:Record<string,Json>={};
let activePluginPage='';
let releaseHomeList:(()=>void)|undefined;
const homeListGate=params.has('holdHomes')?new Promise<void>(resolve=>{releaseHomeList=resolve;}):undefined;
let pluggedIn=!params.has('unplugged'),keyboardId='mock-keyboard',callbackId=0,hidRevision=0,resourceRevision=1;
let keyboardSleeping=params.has('keyboardSleeping');
let completedOfflineProbes=0;
let detailReadGate:Promise<void>|undefined,releaseDetailRead:(()=>void)|undefined;
let ordinaryReadGate:Promise<void>|undefined,releaseOrdinaryRead:(()=>void)|undefined;
let keyboardRetryGate:{skip:number;ready:Promise<void>;release:()=>void}|undefined;
let watchReply:((revision:number|null)=>void)|undefined;
const callbacks=new Map<number,(event:unknown)=>void>(),listeners=new Map<string,number>();
const signal=(event:string,payload:unknown)=>{const id=listeners.get(event);if(id!==undefined)callbacks.get(id)?.({event,id,payload});};
const hotplug=()=>{hidRevision++;watchReply?.(hidRevision);watchReply=undefined;};
const mockKey=(id:string,control:string)=>wled||gpu?id+':'+control:control==='battery'?id+':battery':control==='polling-rate'?id===keyboardId?'mock-keyboard':id:control;
let route:{mode:string;address?:string;username?:string;hasPassword?:boolean}={mode:'system'};
let routeFailure:string|undefined;
const notice={scope:'mock',revision:0,settings:{enabled:false,background:false,private:false,rules:[]}};
let noticeHome=0;
const noticeHomes=Array.from({length:5},(_,h)=>({id:'h'+h,name:['11楼','9楼','办公室','公寓','工作室'][h],
 devices:Array.from({length:11},(_,i)=>({id:'d'+h+'-'+i,name:i===0?'客厅温湿度计':i===1?'玄关门铃':'门窗传感器 '+i,
 artwork:i===0?{model:'fixture.sensor',productIcon:thermometer}:i===1?{model:'fixture.camera.ring'}:{model:'fixture.magnet'},
 roomId:i===0?'r1':i===10?'':i%2?'r2':'r4',room:i===0?'客厅':i===10?'未分配':i%2?'玄关':'书房',
 signals:i===0?[{id:'temp',label:'温度',unit:'°C',range:[-30,60],low:null,high:null},{id:'battery',label:'低电量',unit:'%',range:[0,100],low:10,high:null}]:
 [{id:'ring',label:i===1?'有人按响门铃':'门窗已打开',unit:'',range:null,low:null,high:null}]}))}));
const invoke=async(command:string,args:any={})=>{
 const recorded=structuredClone(args);
 if(command==='save_network_settings'&&recorded.settings?.mode==='custom'){
  recorded.settings.hasInput=!!recorded.settings.password;
  delete recorded.settings.password;
 }
 calls.push({command,args:recorded});await new Promise(resolve=>setTimeout(resolve,delay));
 switch(command){
  case'plugin:device-notifications|settings':return structuredClone(notice);
  case'plugin:device-notifications|status':return 'connected';
  case'plugin:device-notifications|catalog':{
   if(args.account!==notice.scope)throw Error('stale');
   const home=structuredClone(noticeHomes.find((_,i)=>args.homeId==='home-'+i));
   if(!home)throw Error('unknown home');
   if(home.id==='h2')home.devices=[{
    id:'y2',name:'小白智能摄像机 云台版Y2',roomId:'r1',room:'宿舍',artwork:{model:'chuangmi.camera.046b02'},
    signals:[
     ['7.1.event','画面移动'],['7.2.event','检测到人形'],['8.1.alert','有人进入围栏'],
     ['8.2.alert','有人离开围栏'],['8.3.alert','有人穿越围栏'],['8.4.alert','检测到越界']
    ].map(([id,label])=>({id,label,unit:'',range:null,low:null,high:null}))
   }];
   if(home.id==='h4')home.devices=[];
   home.devices.push({id:'lamp',name:'测试台灯',roomId:'r3',room:'书房',signals:[]});
   return {homes:[home],incomplete:false};
  }
  case'plugin:device-notifications|save':
   if(args.revision!==notice.revision||args.account!==notice.scope)throw Error('stale');
   notice.revision++;notice.settings=structuredClone(args.preferences);return structuredClone(notice);
  case'plugin:event|listen':listeners.set(args.event,args.handler);return args.handler;
  case'plugin:event|unlisten':return null;
  case'session':return {loggedIn:!params.has('loggedOut'),region:'cn',userId:'mock-account'};
  case'list_homes':await homeListGate;return homes;
  case'open_app_project':if(args.page==='github')return;throw Error('Unknown project link');
  case'select_home':case'refresh_devices':return {homeId:args.homeId,generation:1,
   devices:params.has('ordinaryDevice')&&args.homeId==='mock-one'?[ordinaryDevice]:[]};
  case'device_panel':case'read_properties':
   if(params.has('ordinaryDevice')&&args.homeId==='mock-one'&&args.did===ordinaryDevice.did){
    if(command==='device_panel')await ordinaryReadGate;
    return structuredClone(ordinaryPanel);
   }
   throw Error('Unknown mock device');
  case'device_ui_resources':
   if(params.has('ordinaryDevice')&&args.homeId==='mock-one'&&args.did===ordinaryDevice.did)
    return {did:ordinaryDevice.did,model:ordinaryDevice.model,specType:ordinaryDevice.specType,
     instance:null,i18n:null,customConfig:null,route:{kind:'standard'},fetchedAt:0,cacheState:'missing',diagnostics:[]};
   throw Error('Unknown mock device');
  case'home_preferences':case'change_home_preferences':{
   const key='mijia.fixture.home-preferences.'+args.homeId;
   const stored=JSON.parse(sessionStorage.getItem(key)??'null') as LocalPreferences|null;
   if(command==='home_preferences')return stored??preferences;
   const next=projectPreferences(stored??preferences,args.change);
   sessionStorage.setItem(key,JSON.stringify(next));return next;
  }
  case'home_scenes':return {homeId:args.homeId,generation:1,scenes:[]};
  case'home_cards':return {homeId:args.homeId,generation:1,cards:[],statuses:[]};
  case'account_profile':return {displayName:'模拟',avatarUrl:null,fetchedAt:0};
  case'desktop_resource_snapshot':return {version:1,revision:1,visible:true};
  case'desktop_widget_support':return {supported:params.has('pluginPins'),enabledDisplays:params.has('pluginPins')?1:0,pins:widgetPins};
  case'desktop_widget_pin':widgetPins.push({id:'peripheral-pin',homeId:args.homeId,did:args.did});return {supported:true,enabledDisplays:1,pins:widgetPins};
  case'desktop_widget_unpin':{const index=widgetPins.findIndex(pin=>pin.id===args.id);if(index>=0)widgetPins.splice(index,1);return null;}
  case'app_update_result':case'desktop_frontend_idle':case'detached_monitor_status':return null;
  case'plugin_image':{
   const assets=import.meta.glob<string>('../plugins/mchose-hub/assets/*',{eager:true,query:'?url',import:'default'});
   return assets['../plugins/mchose-hub/'+args.asset.path];
  }
  case'plugins_action':{
   const action=args.action;
   const releaseDigest=()=>installedRelease.version.padStart(64,'0');
   const origin=()=>!releaseFixture?pluginOrigin:releaseFromZip?{kind:'file',digest:releaseDigest()}:
    {...pluginOrigin,source:{...pluginOrigin.source,tag:installedRelease.tag,digest:releaseDigest()}};
   const list=()=>({installed:[...(pluginInstalled?[{manifest:releaseFixture?{...manifest,version:installedRelease.version}:manifest,
    origin:origin(),settings:toolSettings,enabled:pluginEnabled,rollback:false}]:[]),
    ...(secondPlugin?[{manifest:demoManifest,origin:pluginOrigin,enabled:true,rollback:false}]:[])],broken:legacyInstalled?[{id:manifest.id,issue:legacyIssue}]:[]});
   switch(action.type){
    case'configure':toolSettings[action.key]=action.value;if(wled)hotplug();return null;
    case'invoke':if(!pluginEnabled)throw Error('Disabled');return '你好，'+toolSettings.name+toolSettings.punctuation;
    case'list':case'inventory':return list();
    case'open':activePluginPage=args.session;return list();
    case'close':if(activePluginPage===args.session){pluginReaders.clear();activePluginPage='';watchReply?.(null);watchReply=undefined;}return null;
    case'catalog':return params.has('emptyDirectory')?[]:params.has('realCatalog')?pluginRegistry.plugins:[{id:manifest.id,name:manifest.name,version:manifest.version,repo:pluginOrigin.source.repo,
     tag:pluginOrigin.source.tag,description:manifest.description,category:'键鼠',iconPng:pluginRegistry.plugins[0].iconPng}];
    case'openProject':return null;
    case'checkUpdates':return releaseFixture&&pluginInstalled&&installedRelease.tag!==latestRelease.tag?
     [{id:manifest.id,installedDigest:releaseDigest(),latest:latestRelease}]:[];
    case'releaseHistory':return installedRelease.tag===olderRelease.tag?[{tag:'v0.1.1',version:'0.1.1'}]:[olderRelease];
    case'previewVersion':{
     if(params.has('incompatibleHistory')&&action.history)throw incompatibleIssue;
     if(failPluginUpdate){failPluginUpdate=false;throw Error('模拟下载失败');}
     preparedRelease=action.history?olderRelease:latestRelease;
     if(action.tag!==preparedRelease.tag)throw Error('Unexpected version');
     return {id:'mock-version',manifest:{...manifest,version:preparedRelease.version},origin:pluginOrigin};
    }
    case'catalogHistory':return [olderRelease,{tag:'v0.0.9',version:'0.0.9'}];
    case'previewCatalog':case'previewLink':case'previewFile':{
     if(params.has('incompatibleHistory')&&action.tag===olderRelease.tag)throw incompatibleIssue;
     const fromFile=action.type==='previewFile';
     const restrictedHid=fromFile&&params.has('restrictedZip');
     const repo=action.type==='previewLink'
      ?new URL(action.link).pathname.split('/').slice(1,3).join('/')
      :params.has('realCatalog')?pluginRegistry.plugins[0].repo:pluginOrigin.source.repo;
     expectedInstallText=fromFile
      ? restrictedHid?manifest.id:undefined
      : action.tag||action.type==='previewLink'&&thirdPartyInstall?repo:undefined;
     acknowledgedInstall=false;
     return {id:'mock-preview',manifest:action.tag?{...manifest,version:action.tag.slice(1)}:manifest,
      origin:fromFile?{kind:'file',digest:'0'.repeat(64)}
       :{...pluginOrigin,source:{...pluginOrigin.source,repo}},
      confirmation:expectedInstallText??null,restrictedHid};
    }
    case'acknowledgeRisk':acknowledgedInstall=true;return null;
    case'discardPreview':acknowledgedInstall=false;expectedInstallText=undefined;return null;
    case'install':
     if(action.previewId==='mock-preview'&&expectedInstallText&&
        (!acknowledgedInstall||action.confirmation!==expectedInstallText))throw Error('Missing third-party confirmation');
     if(action.previewId==='mock-version'&&preparedRelease){installedRelease=preparedRelease;preparedRelease=undefined;pluginEnabled=releaseFromZip=false;}
     pluginInstalled=true;return list();
    case'enable':pluginEnabled=action.enabled;if(!pluginEnabled){pluginReaders.clear();gpuAuthorized.clear();}return list();
    case'authorizeSystem':if(gpu&&pluginReaders.has(action.deviceId)){gpuAuthorized.add(action.deviceId);return null;}break;
    case'watchDevices':
     if(activePluginPage!==args.session)throw Error('Invalid HID watch scope');
     if(params.has('noWatcher'))return null;
     if(action.after!==hidRevision)return hidRevision;
     return new Promise<number|null>(resolve=>{watchReply=resolve;});
    case'scan':{
     if(activePluginPage!==args.session)throw Error('Invalid HID scan scope');
     pluginReaders.clear();
     const devices=(pluginEnabled?(pluginApp&&!wled&&!gpu?mockModels:manifest.devices):[]).flatMap((model,index)=>{
      if(index===1&&!pluggedIn)return [];
      if(wled&&!toolSettings['address-'+(index+1)])return [];
      const id=gpu?'gpu-'+model.id:wled?'lan-'+model.id:pluginApp?(index===0?'mock-mouse':keyboardId):'mock-peripheral';
      pluginReaders.add(id);
      return [{id,cardId:'@peripheral:'+(index===0?'a':'b').repeat(64),pluginId:manifest.id,modelId:model.id,bluetooth:index===1&&params.has('bluetoothKeyboard'),
       ...(gpu?{systemBroker:true,systemAccess:{read:model.controls.map(control=>control.id),write:['fan-mode','target'],authorize:['fan-mode','target']}}:{})}];
     });
     if(secondPlugin){pluginReaders.add(demoId);devices.push({id:demoId,cardId:'@peripheral:'+'c'.repeat(64),pluginId:demoManifest.id,modelId:'demo',bluetooth:false});}
     return devices;
    }
    case'read':
     if(activePluginPage!==args.session||!pluginReaders.has(action.deviceId))break;
     if(gpu){
      const initial:Record<string,Json>={temperature:59,'fan-speed':46,minimum:30,maximum:90,'fan-mode':0,target:46};
      return {value:mockValues[mockKey(action.deviceId,action.controlId)]??initial[action.controlId],options:null};
     }
     if(wled){
      const initial:Record<string,Json>={power:false,brightness:100,color:'#112233',palette:['#000000','#223344','#eeffaa']};
      return {value:mockValues[mockKey(action.deviceId,action.controlId)]??initial[action.controlId],options:null};
     }
     if(pluginApp&&action.deviceId!==demoId){
      if(action.deviceId===keyboardId&&params.has('bluetoothKeyboard')&&action.controlId==='battery'){
       if(params.has('missingBattery'))throw {kind:'offline'};
       if(params.has('emptyBattery'))return {value:0,options:null};
      }
      if(action.deviceId===keyboardId&&keyboardSleeping){
       if(action.controlId==='connection'){
        if(keyboardRetryGate&&keyboardRetryGate.skip--===0)await keyboardRetryGate.ready;
        completedOfflineProbes++;
       }
       throw {kind:'timeout'};
      }
      if(action.controlId==='debounce'&&detailReadGate)await detailReadGate;
      const model=mockModels[action.deviceId===keyboardId?1:0];
      const control=model.controls.find(control=>control.id===action.controlId);
      if(!control)throw Error('Unknown mock control');
      const sample=mchoseSample(control as Parameters<typeof mchoseSample>[0]);
      const key=mockKey(action.deviceId,action.controlId);
      const count=Number(mockValues['dpi-stage-count']??6);
      const stage=Number(action.controlId.match(/^dpi-stage-([1-6])$/)?.[1]);
      if(stage>count)throw Error('Inactive DPI stage');
      const options=action.controlId==='dpi-stage'?sample.options?.filter(value=>value<=count)??null:sample.options;
      const fallback=action.controlId==='battery'&&action.deviceId==='mock-mouse'?35:sample.value;
      return {value:mockValues[key]??fallback,options};
     }
     return {value:pluginValue,options:null};
    case'write':
     if(activePluginPage!==args.session||!pluginEnabled||!pluginReaders.has(action.deviceId))break;
     if(gpu){
      if(!gpuAuthorized.has(action.deviceId))throw {kind:'pluginHardwareAuthorization'};
      mockValues[mockKey(action.deviceId,action.controlId)]=action.value;
      return null;
     }
     if(wled){
      mockValues[mockKey(action.deviceId,action.controlId)]=action.value;return null;
     }
     if(pluginApp){
      if(action.controlId==='dpi-stage-remove'){
       const count=Number(mockValues['dpi-stage-count']??6),active=Number(mockValues['dpi-stage']??3);
       if(action.value!==active||count<=1)throw {kind:'unsupported'};
       for(let stage=active;stage<count;stage++){
        const id='dpi-stage-'+(stage+1);
        const control=mockMouse.controls.find(item=>item.id===id)!;
        mockValues['dpi-stage-'+stage]=mockValues[id]??mchoseSample(control as Parameters<typeof mchoseSample>[0]).value;
       }
       mockValues['dpi-stage']=Math.min(active,count-1);
       mockValues['dpi-stage-count']=count-1;
       return null;
      }
      if(action.controlId==='dpi-stage-count'){
       const previous=Number(mockValues['dpi-stage-count']??6);
       const active=Number(mockValues['dpi-stage']??3);
       if(action.value>previous){
        const id='dpi-stage-'+active;
        const control=mockMouse.controls.find(item=>item.id===id)!;
        mockValues['dpi-stage-'+action.value]=mockValues[id]??mchoseSample(control as Parameters<typeof mchoseSample>[0]).value;
       }else if(active>action.value)mockValues['dpi-stage']=action.value;
      }
      mockValues[mockKey(action.deviceId,action.controlId)]=action.value;
      if(action.controlId==='os-mode'&&action.value===2)mockValues['win-lock']=false;
      return null;
     }
     pluginValue=action.value;return null;
    case'uninstall':legacyInstalled=false;pluginInstalled=pluginEnabled=false;pluginReaders.clear();gpuAuthorized.clear();return list();
   }
   throw Error('Mock denied plugin action: '+action.type);
  }
  case'network_settings':
  case'save_network_settings':{
   if(routeFailure&&routeFailure!=='notificationRoute'){const kind=routeFailure;routeFailure=undefined;throw {kind};}
   if(command==='network_settings')return structuredClone(route);
   const {mode,address,username,password,keepPassword}=args.settings;
   route=mode==='custom'?{mode,address,username,hasPassword:!!password||!!keepPassword}:{mode};
   if(routeFailure==='notificationRoute'){routeFailure=undefined;throw {kind:'notificationRoute'};}
   return structuredClone(route);
  }
  case'application_settings':return structuredClone(storedData);
  case'start_app_update':return{...controller.data!.update,revision:controller.data!.update.revision+1,state:'downloading',downloadedBytes:1048576,totalBytes:2097152,message:'正在下载更新…'};
  case'change_application_settings':if(failSave){failSave=false;throw{message:'模拟保存失败'};}storedData.settings=structuredClone(args.value);if(typeof args.autostart==='boolean')storedData.autostart=args.autostart;return structuredClone(storedData);
  case'change_desktop_option':if(args.option==='silentAutostart'){storedData.desktopOptions.silentAutostart=args.enabled;return structuredClone(storedData);}throw Error('Mock denied desktop option');
  case'assistant_status':if(args.refresh)auth='authorized';return status();
  case'start_assistant_authorization':qrCount++;return{attemptId:'mock-only',qrDataUrl:qr,expiresAt:Math.floor(Date.now()/1000)+180};
  case'poll_assistant_authorization':return{status:'pending',authorization:status()};
  case'cancel_assistant_authorization':return;
  case'revoke_assistant_authorization':auth='disabled';return;
  case'mcp_connection_config':return JSON.stringify({mcpServers:{mijia:{url:`http://127.0.0.1:${storedData.settings.mcp.localPort}/mcp`,headers:{Authorization:'Bearer mock-only'}}}});
  case'mcp_rotate_key':return structuredClone(storedData);
  case'desktop_widget_grids':{
   const activated=args.enabled===true&&displays.displays.some(d=>d.id===args.monitor&&!d.enabled);
   if(args.monitor){if(failSave){failSave=false;throw{message:'留白过大，已保留原设置'};}const screen=displays.displays.find(s=>s.id===args.monitor);if(screen)for(const key of ['enabled','padding','preset']as const)if(args[key]!==undefined)(screen as any)[key]=structuredClone(args[key]);}
   return {...structuredClone(displays),emptyEnabledMonitorId:activated?args.monitor:undefined};
  }
  default:throw Error('Mock denied unsupported command: '+command);
 }
};
(window as any).isTauri=true;(window as any).__TAURI_INTERNALS__={invoke,
 metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
 transformCallback(fn:(event:unknown)=>void){callbacks.set(++callbackId,fn);return callbackId;},
 unregisterCallback(id:number){callbacks.delete(id);}};
Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async(text:string)=>{clipboard=text;}}});
const controller=new ApplicationSettingsController(()=>render());
controller.data={settings:{version:1,startupMonitor:false,startupHome:null,closeToTray:true,keepAwake:false,mcp:{enabled:true,localPort:8765,excludedHomes:[{scope:'mock-account',homeId:'mock-three'}]}},desktopOptions:{autoCheckUpdates:false,monitorSeparateWindow:false},autostart:false,scope:params.has('loggedOut')?null:'mock-account',mcpStatus:{state:'running'},update:{revision:1,state:'idle',currentVersion:'1.0.0',latestVersion:null,notes:null,checkedAt:null,downloadedBytes:0,totalBytes:null,message:'',packageKind:'portable',supported:false,canInstall:false,canDownload:false}};
const storedData=structuredClone(controller.data);
const preferences:LocalPreferences={hideOffline:true,dragLocked:false,splitSwitches:false,hiddenDeviceIds:[],homeHiddenDeviceIds:[],roomOrders:{r1:['mock-device']}};
const plugins=new PluginsController(()=>render());
function render(){if(pluginApp)return;captureSettingsView(root,view);plugins.setView(view.category==='plugins'?'settings':undefined);root.replaceChildren(settingsPage({plugins,homeAvailable:!!controller.data?.scope,
 notificationHomeId:'home-'+noticeHome,homeName:noticeHomes[noticeHome].name,
 devices:[],preferences,loading:false,pending:false,view,changed:render,back(){},retry(){},change(){},artwork(){return document.createElement('span');},application:{card:(category,panel)=>controller.card(category,panel,homes,'mock-one')}}));restoreSettingsView(root,view);}
(window as any).settingsFixture={calls,controller,view,displays,homes,render,get qrCount(){return qrCount;},get clipboard(){return clipboard;},failNextSave(){failSave=true;},failNextRoute(kind='storage'){routeFailure=kind;},setDelay(value:number){delay=value;},select(category:SettingsCategory){captureSettingsView(root,view);view.category=category;view.focusKey=`settings-nav-${category}`;render();},async setAuth(value:string){auth=value;await(controller as any).assistant.load();},loggedOut(value=true){storedData.scope=controller.data!.scope=value?null:'mock-account';render();}};
(window as any).settingsFixture.switchHome=(index:number)=>{noticeHome=index;render();};
if(params.get('theme')==='dark')document.documentElement.dataset.theme='dark';
if(pluginApp){
 const {App}=await import('../src/main');
 const {mountDesktopFrame}=await import('../src/ui/desktop-frame');
 const app=new App();
 const noop=async()=>{};
 mountDesktopFrame({minimize:noop,toggleMaximize:noop,close:noop,startDragging:noop,
  isMaximized:async()=>false,onResized:async()=>()=>{}});
 Object.assign((window as any).settingsFixture,{
  openNativeSettings(){signal('desktop-action','settings');},
  homePreferencesChanged(){(app as unknown as {preferenceChanged():void}).preferenceChanged();},
  settingsChanged(){signal('application-settings-changed',null);},
  reloadPluginInventory(){return (app as unknown as {plugins:PluginsController}).plugins.loadInstalled();},
  releaseHomeList(){releaseHomeList?.();releaseHomeList=undefined;},
  pluginDiscoveryState(){
   const {plugins,workPaused,peripheralChangesPending,homeContentLoading,deviceRoomOpen}=app as unknown as {
    plugins:PluginsController;workPaused:boolean;peripheralChangesPending:boolean;homeContentLoading:boolean;deviceRoomOpen:boolean
   };
   return {ready:plugins.ready,scanned:plugins.scanned,error:plugins.error,scanError:plugins.scanError,
    visibility:document.visibilityState,workPaused,peripheralChangesPending,homeContentLoading,deviceRoomOpen,
    activeRoom:document.querySelector<HTMLElement>('.room-tab.active')?.dataset.roomId,
    plugins:plugins.enabledPlugins.map(plugin=>plugin.manifest.id),endpoints:plugins.endpoints.map(device=>device.id),
    requests:calls.filter(call=>call.command==='plugins_action').map(call=>call.args.action.type)};
  },

  openPluginPin(){const pin=widgetPins[0];if(pin)signal('desktop-widget-open',{...pin,pluginId:manifest.id});},
  failPluginUpdate(){failPluginUpdate=true;},
  unplugKeyboard(){pluggedIn=false;pluginReaders.delete(keyboardId);hotplug();},
  plugKeyboard(){keyboardId='mock-keyboard-replugged';pluggedIn=true;hotplug();},
  wakeKeyboard(){keyboardSleeping=false;},
  completedOfflineProbes(){return completedOfflineProbes;},
  holdKeyboardRetry(){
   let release!:()=>void;
   const ready=new Promise<void>(resolve=>{release=resolve;});
   keyboardRetryGate={skip:1,ready,release};
  },
  releaseKeyboardRetry(){keyboardRetryGate?.release();keyboardRetryGate=undefined;},
  holdDetailRead(){detailReadGate=new Promise<void>(resolve=>{releaseDetailRead=resolve;});},
  releaseDetailRead(){releaseDetailRead?.();detailReadGate=undefined;releaseDetailRead=undefined;},
  holdOrdinaryRead(){ordinaryReadGate=new Promise<void>(resolve=>{releaseOrdinaryRead=resolve;});},
  releaseOrdinaryRead(){releaseOrdinaryRead?.();ordinaryReadGate=undefined;releaseOrdinaryRead=undefined;},
  windowVisible(visible:boolean){signal('desktop-resource-state',{version:1,revision:++resourceRevision,visible});},
  mockValues,
 });
 void app.start();
}else render();
