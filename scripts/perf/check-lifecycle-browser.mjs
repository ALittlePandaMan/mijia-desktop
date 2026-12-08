import fs from'node:fs/promises';import path from'node:path';import{connect,pages,until}from'./cdp.mjs';
const port=Number(process.argv[2]??9444),base=process.argv[3]??'http://127.0.0.1:1421',output=process.argv[4]??'.cache/perf/media-lifecycle.json';const target=(await pages(port))[0];if(!target)throw Error('Start a disposable browser with its own data directory and diagnostic port');
const c=await connect(target);
try{
 await c.call('Page.enable');await c.call('Page.navigate',{url:`${base}/scripts/resource-lifecycle-fixture.html`});
 await until(c,'typeof window.runResourceChecks==="function"');
 const report=await c.evaluate('window.runResourceChecks()');
 if(report.complete)try{await homeSelection(report.checks);}catch(error){report.complete=false;report.error=String(error);}
 await fs.mkdir(path.dirname(path.resolve(output)),{recursive:true});await fs.writeFile(output,JSON.stringify(report,null,2));console.log(JSON.stringify(report));if(!report.complete)process.exitCode=1;
}finally{c.close();}

async function homeSelection(checks){
 const washerPanel=JSON.parse(await fs.readFile('src-tauri/src/fixtures/washer-panel.json','utf8')),washerConfig=JSON.parse(await fs.readFile('src-tauri/src/fixtures/washer-config.json','utf8'));
 washerPanel.did='mock-washer';
 const mode=washerPanel.services.find(s=>s.name==='washer').properties.find(p=>p.name==='mode').valueList.find(v=>v.description.toLowerCase()==='smart').value;
 washerPanel.washerRuntime={state:'busy',active:true,mode,stage:'washing',remainingMinutes:23,reservationMinutes:null,weighing:false,hasDrying:false,cleaning:false,locked:false,
  steps:['称重','洗涤','漂洗','脱水'].map((label,id)=>({id,label,progress:id===0?'done':id===1?'current':'pending'})),controls:[]};
 await c.call('Page.addScriptToEvaluateOnNewDocument',{source:`(()=>{
  const params=new URLSearchParams(location.search),userId=params.get('account')||'simulated-a',region='cn';
  const washerPanel=${JSON.stringify(washerPanel)},washerConfig=${JSON.stringify(washerConfig)};
  const washer={did:washerPanel.did,model:washerPanel.model,specType:washerPanel.specType,name:'洗衣机',online:true,roomId:'kitchen',roomName:'厨房'};
  const sensor={did:'mock-sensor',model:'cleargrass.sensor_ht.dk1',specType:'urn:miot-spec-v2:device:temperature-humidity-sensor:0000A00A:cleargrass-dk1:1',name:'温湿度计',online:true,roomId:'kitchen',roomName:'厨房'};
  const sensorPanel=()=>({did:sensor.did,model:sensor.model,specType:sensor.specType,services:[{siid:2,name:'temperature-humidity-sensor',description:'温湿度',actions:[],properties:[
   {siid:2,piid:1,name:'temperature',description:'温度',format:'float',access:['read','notify'],unit:'celsius',value:window.fixtureTemperature??21,code:0},
   {siid:2,piid:2,name:'relative-humidity',description:'湿度',format:'float',access:['read','notify'],unit:'percentage',value:55,code:0},
  ]}]});
  const outlet={did:'mock-outlet',model:'chuangmi.plug.212a01',specType:'urn:miot-spec-v2:device:outlet:0000A002:chuangmi-212a01:2',name:'插座',online:true,roomId:'kitchen',roomName:'厨房'};
  const outletPanel=()=>({did:outlet.did,model:outlet.model,specType:outlet.specType,services:[
   {siid:2,name:'switch',description:'开关',actions:[],properties:[{siid:2,piid:1,name:'on',description:'开关',format:'bool',access:window.fixtureReadOnly?['read']:['read','write'],value:true,code:0}]},
   {siid:3,name:'power-consumption',description:'电量',actions:[],properties:[
    {siid:3,piid:1,name:'electric-power',description:'功率',format:'float',access:['read'],unit:'watt',value:window.fixtureWatts??15,code:0},
    {siid:3,piid:2,name:'power-consumption',description:'用电量',format:'float',access:['read'],unit:'kilowatt-hour',value:7,code:0}
   ]}
  ]});
  const device=params.has('sensor')?sensor:params.has('outlet')?outlet:params.has('washer')?washer:undefined;
  const detailPanel=()=>device===sensor?sensorPanel():device===outlet?outletPanel():washerPanel;
  const homes=(params.has('limited')?['first']:['first','second','third']).map(id=>({id,name:id,ownerId:userId,rooms:[{id:'kitchen',name:'厨房'}],shared:false}));
  if(params.has('shared')){
   if(params.get('shared')==='only')homes.length=0;
   homes.unshift({id:'@shared',name:'共享设备',ownerId:'',rooms:[],shared:true,virtualShared:true});
  }
  const sharedDevices=[
   {...outlet,did:'mock-shared-write',name:'共享插座',roomId:'',roomName:''},
   {...outlet,did:'mock-shared-read',name:'只读插座',roomId:'',roomName:'',sharedReadOnly:true},
  ];
  window.selectedHomes=[];window.heldHome=null;window.finishHeldHome=null;
  window.holdDetailReads=new Set();window.releaseDetailReads=new Map();
  window.startupErrors=[];window.mockCommands=[];
  const callbacks=new Map(),listeners=new Map();
  let hidden=false,resourceRevision=1,inventory=[];
  Object.defineProperty(document,'hidden',{get:()=>hidden});
  const emit=(event,payload)=>{for(const listener of listeners.values())if(listener.event===event)listener.callback({payload});};
  window.emitFixtureEvent=emit;
  window.fixtureApplication={scope:userId,autostart:false,desktopOptions:{autoCheckUpdates:false,monitorSeparateWindow:false},
   settings:{version:1,startupMonitor:false,startupHome:null,closeToTray:true,keepAwake:false,mcp:{enabled:false,localPort:8765,excludedHomes:[]}},
   mcpStatus:{state:'stopped'},update:{state:'idle',revision:0,supported:false}};
  window.setFixtureBackground=value=>{
   hidden=value;
   if(value)emit('desktop-action','background');
   document.dispatchEvent(new Event('visibilitychange'));
   emit('desktop-native-state',{fullscreen:false,visible:!value,minimized:false});
   const state={version:1,revision:++resourceRevision,visible:!value,refreshMs:10000,monitorBackground:value};
   emit('desktop-resource-state',state);
   if(!value)emit('desktop-action','open');
   emit('desktop-resource-state',state);
  };
  if(params.has('restore')){
   let offset=0;
   const now=Date.now,schedule=window.setTimeout.bind(window);
   Date.now=()=>now()+offset;
   window.advanceFixtureTime=ms=>{offset+=ms;};
   window.setTimeout=(callback,delay,...args)=>{
    const timer=schedule(callback,delay,...args);
    if(delay===30000)window.pollFixtureInventory=()=>{clearTimeout(timer);callback(...args);};
    return timer;
   };
  }
  addEventListener('error',event=>startupErrors.push(event.message));
  addEventListener('unhandledrejection',event=>startupErrors.push(String(event.reason?.message??event.reason)));
  window.isTauri=true;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}};
  let sequence=0;
  window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback(callback){const id=++sequence;callbacks.set(id,callback);return id;},invoke:async(command,args={})=>{
   mockCommands.push(command);
   if(holdDetailReads.delete(command))await new Promise(resolve=>releaseDetailReads.set(command,resolve));
   switch(command){
    case 'plugin:event|listen':{const id=++sequence;listeners.set(id,{event:args.event,callback:callbacks.get(args.handler)});return id;}
    case 'plugin:event|unlisten':listeners.delete(args.eventId);return;
    case 'desktop_bootstrap':return {reveal:true,startupMonitorTicket:null};
    case 'application_settings':
     if(params.has('slow-settings'))await new Promise(resolve=>{window.releaseApplicationSettings=resolve;});
     return structuredClone(window.fixtureApplication);
    case 'session':return {loggedIn:true,userId,region};
    case 'list_homes':
     if(params.has('slow-homes'))await new Promise(resolve=>{window.releaseHomes=resolve;});
     return homes;
    case 'account_profile':return {displayName:'Fixture'};
    case 'select_home':{
     const shared=args.homeId==='@shared';
     const value={homeId:args.homeId,generation:++sequence,devices:shared?sharedDevices:device?[device]:[],...(shared?{sharedDevicesAvailable:true}:{})};selectedHomes.push(value.homeId);
     inventory=value.devices;
     if(window.heldHome===value.homeId){window.heldHome=null;await new Promise(resolve=>window.finishHeldHome=resolve);}
     return value;
    }
    case 'home_scenes':return {...args,scenes:[]};
    case 'home_preferences':return {monitor:{enabled:false,excludedDeviceIds:[]},hideOffline:false,dragLocked:false,splitSwitches:false,hiddenDeviceIds:[],homeHiddenDeviceIds:[],roomOrders:{}};
    case 'washer_config':return {did:washer.did,model:washer.model,firmware:'2.2.5',fetchedAt:1,config:washerConfig};
    case 'device_panel':case 'read_properties':return detailPanel();
    case 'device_preview':return {panel:detailPanel(),cachedAt:0,hasCachedState:true};
    case 'sensor_history':return {did:sensor.did,model:sensor.model,fetchedAt:window.fixtureTemperature??21,start:0,end:0,warnings:[],channels:[{name:'temperature',unit:'℃',points:[],complete:false,error:window.fixtureTemperature?'恢复后的温度记录':'暂无读数'}]};
    case 'outlet_energy':return {did:outlet.did,model:outlet.model,selection:args.selection,fetchedAt:1,start:0,end:0,points:[],complete:true,error:null,warnings:[],summary:{today:window.fixtureWatts?2:1,yesterday:0,month:7,switches:null,switchesMore:false,complete:true}};
    case 'refresh_devices':
     if(window.failFixtureInventory)throw {kind:'network',message:'offline test',retryable:true};
     if(args.homeId==='@shared'&&window.revokeFixtureShared)return {...args,devices:[],sharedDevicesAvailable:false};
     return {...args,devices:window.extraFixtureDevice?[...inventory,window.extraFixtureDevice]:inventory};
    case 'home_cards':return {...args,cards:args.homeId==='@shared'?sharedDevices.map(device=>({
     did:device.did,kind:'power',selected:false,enabled:true,visible:true,highlight:false,binding:{siid:2,piid:1},
     action:'on',cardType:1,reason:null})):[],statuses:window.fixtureCaption?[{did:washer.did,text:window.fixtureCaption}]:[]};
    case 'desktop_widget_control':
     if(args.homeId!=='@shared'||args.did!=='mock-shared-write'||args.confirm)throw Error('Unexpected mocked shared control');
     await new Promise(resolve=>window.rejectSharedWrite=resolve);
     throw {kind:'permissionDenied',message:'mock shared write rejection',retryable:false};
    case 'desktop_resource_snapshot':return {version:1,revision:1,visible:true,refreshMs:10000,monitorBackground:false};
    case 'plugin:window|is_minimized':case 'plugin:window|is_maximized':return false;
    case 'plugin:window|show':case 'plugin:window|set_theme':case 'plugin:window|set_background_color':case 'desktop_frontend_idle':return;
    case 'device_ui_resources':throw {kind:'unsupported',message:'Offline fixture',retryable:false};
    default:throw Error('Offline fixture denied '+command);
   }
  }};
 })();`});
 const open=async(query,expected)=>{
  await c.call('Page.navigate',{url:base+'/?'+query});
  try{await until(c,`window.selectedHomes?.[0]===${JSON.stringify(expected)}&&document.querySelector('.home-title')?.textContent===${JSON.stringify(expected)}&&document.querySelector('.home-screen')?.dataset.localPreferencesReady==='true'`,50);}
  catch(error){throw Error(`${error.message}: ${JSON.stringify(await c.evaluate("({selectedHomes,mockCommands,startupErrors,title:document.querySelector('.home-title')?.textContent,body:document.body.textContent.slice(0,300)})"))}`);}
 };
 const choose=id=>c.evaluate(`(()=>{document.querySelector('.home-title').click();document.querySelector('[data-focus-key=home-choice-${id}]').click();})()`);
 const saved=id=>`localStorage.getItem('mijia.last-home.v1:'+JSON.stringify(['cn','simulated-a']))===${JSON.stringify(id)}`;
 await c.evaluate("for(const account of ['simulated-a','simulated-b'])localStorage.removeItem('mijia.last-home.v1:'+JSON.stringify(['cn',account]))");
 await c.call('Page.navigate',{url:base+'/?slow-homes'});
 await until(c,'typeof window.releaseHomes==="function"');
 await c.evaluate("window.emitFixtureEvent('desktop-action','settings');true");
 await until(c,'!!document.querySelector(".settings-page")');
 await c.evaluate('window.releaseHomes();true');
 await until(c,'window.selectedHomes?.[0]==="first"');
 await until(c,'!!document.querySelector(".settings-page")');
 checks.push({name:'the first home load preserves settings opened while inventory was pending',passed:true});
 await open('case=first&slow-settings','first');
 await until(c,'typeof window.releaseApplicationSettings==="function"');
 await c.evaluate('window.releaseApplicationSettings();true');
 checks.push({name:'ordinary startup shows the home before an independent settings read completes',passed:true});
 await choose('second');await until(c,saved('second'));
 await open('case=reopen','second');
 checks.push({name:'the production home switcher restores the confirmed last home on a new page',passed:true});
 await c.evaluate("window.heldHome='third'");await choose('third');await until(c,'typeof window.finishHeldHome==="function"');
 await choose('second');await until(c,"window.selectedHomes?.join(',')==='second,third,second'&&document.querySelector('.home-screen')?.dataset.localPreferencesReady==='true'");
 const preserved=await c.evaluate(`(async()=>{window.finishHeldHome();await new Promise(resolve=>setTimeout(resolve,50));return ${saved('second')}&&document.querySelector('.home-title')?.textContent==='second';})()`);
 checks.push({name:'a late home switch response does not persist or redraw the stale home',passed:!!preserved});if(!preserved)throw Error('stale home selection won');
 await open('account=simulated-b','first');await open('limited','first');await open('case=access-restored','second');
 checks.push({name:'another account or missing home falls back without replacing the original choice',passed:true});
 await open('account=mock-shares&shared&restore','first');
 await c.evaluate("document.querySelector('.home-title').click()");
 await until(c,`document.querySelector('[data-focus-key="home-choice-@shared"]')?.textContent==='共享设备'`);
 const sceneReads=await c.evaluate("mockCommands.filter(cmd=>cmd==='home_scenes').length");
 await c.evaluate(`document.querySelector('[data-focus-key="home-choice-@shared"]').click()`);
 await until(c,`document.querySelector('.home-title')?.textContent==='共享设备'&&!!document.querySelector('[data-device-id=mock-shared-write]')`);
 const sharedView=await c.evaluate(`[...document.querySelectorAll('.room-tab')].map(tab=>tab.dataset.roomId).join(',')==='*'&&
   !document.querySelector('.scene-shortcuts,.scene-dashboard')&&mockCommands.filter(cmd=>cmd==='home_scenes').length===${sceneReads}`);
 if(!sharedView)throw Error('virtual home must omit all scene and unassigned controls and requests');
 checks.push({name:'virtual home shows a single shared label and never asks for scenes',passed:true});
 const sharedShortcut='[data-device-id=mock-shared-write] button.device-shortcut';
 await until(c,`document.querySelector('${sharedShortcut}')?.getAttribute('aria-pressed')==='false'`);
 if(await c.evaluate("!!document.querySelector('[data-device-id=mock-shared-read] button.device-shortcut')"))throw Error('read-only share received a live shortcut');
 await c.evaluate(`document.querySelector('${sharedShortcut}').click()`);
 await until(c,`typeof rejectSharedWrite==='function'&&document.querySelector('${sharedShortcut}')?.getAttribute('aria-pressed')==='true'`);
 await c.evaluate('rejectSharedWrite();document.activeElement.blur()');
 await until(c,`document.querySelector('${sharedShortcut}')?.getAttribute('aria-pressed')==='false'`);
 if(await c.evaluate("document.body.textContent.includes('mock shared write rejection')||mockCommands.filter(cmd=>cmd==='desktop_widget_control').length!==1"))
  throw Error('shared write rejection did not roll back silently');
 checks.push({name:'only the writable share has a shortcut and a rejected write rolls back silently',passed:true});
 await until(c,"document.querySelector('.home-screen')?.dataset.homeCardsReady==='true'&&typeof pollFixtureInventory==='function'");
 await c.evaluate("window.failFixtureInventory=true;window.previousInventoryPoll=pollFixtureInventory;pollFixtureInventory()");
 await until(c,"mockCommands.includes('refresh_devices')&&pollFixtureInventory!==previousInventoryPoll");
 if(await c.evaluate("document.querySelector('.home-title')?.textContent!=='共享设备'"))throw Error('temporary failure removed the shared home');
 await c.evaluate("window.failFixtureInventory=false;window.revokeFixtureShared=true;pollFixtureInventory()");
 await until(c,"window.selectedHomes?.at(-1)==='first'&&document.querySelector('.home-title')?.textContent==='first'");
 await c.evaluate("document.querySelector('.home-title').click()");
 if(await c.evaluate(`!!document.querySelector('[data-focus-key="home-choice-@shared"]')`))throw Error('revoked shared home is still selectable');
 checks.push({name:'a successful empty shared refresh removes its entry and reselects a real home',passed:true});
 await c.call('Page.navigate',{url:base+'/?account=mock-only-shares&shared=only&restore'});
 await until(c,"window.selectedHomes?.[0]==='@shared'&&document.querySelector('.home-screen')?.dataset.homeCardsReady==='true'&&typeof pollFixtureInventory==='function'",60);
 await c.evaluate("window.revokeFixtureShared=true;pollFixtureInventory()");
 await until(c,"!!document.querySelector('.home-content')&&document.querySelector('.home-content').textContent.includes('暂无可访问的家庭')");
 checks.push({name:'a shared-only account falls back to the empty workspace after revocation',passed:true});
 await open('washer&restore','second');
 await until(c,"!!document.querySelector('.device-card-open')",40);
 const onlyLoader="!!document.querySelector('.device-page-opening .device-loading-dots')&&!document.querySelector('.washer-home-status,.native-card')";
 const record=async(name,expression)=>{
  const passed=!!await c.evaluate(expression);
  checks.push({name,passed});if(!passed)throw Error(name);
 };
 await until(c,"document.querySelector('.home-screen')?.dataset.homeCardsReady==='true'&&typeof pollFixtureInventory==='function'");
 await c.evaluate("holdDetailReads.add('refresh_devices');pollFixtureInventory()");
 await until(c,"releaseDetailReads.has('refresh_devices')");
 await c.evaluate(`window.restoreHome=document.querySelector('.home-screen');
  window.restoreCard=restoreHome.querySelector('.device-card');
  window.restoreShortcut=restoreCard.querySelector('.device-status');
  window.restoreRoom=restoreHome.querySelector('[data-room-id=kitchen]');
  window.restoreShortcuts=restoreHome.querySelector('.scene-shortcuts');
  window.homeReadsBeforeRestore=mockCommands.filter(command=>command==='home_cards').length;
  setFixtureBackground(true);
  window.extraFixtureDevice={did:'mock-added',name:'新增设备',model:'fixture.device.extra',online:true,roomId:'',roomName:''};
  releaseDetailReads.get('refresh_devices')();releaseDetailReads.delete('refresh_devices');`);
 const settle='await new Promise(resolve=>setTimeout(resolve,150));';
 await record('inventory that completes in the background leaves the hidden page mounted',`(async()=>{
  ${settle}
  return document.querySelector('.home-screen')===restoreHome&&!document.querySelector('[data-device-id=mock-added]');
 })()`);
 await c.evaluate('setFixtureBackground(false)');
 await record('a quick restore applies the waiting inventory without replacing the home or rereading fresh status',`(async()=>{
  ${settle}
  return document.querySelector('.home-screen')===restoreHome&&restoreHome.querySelector('.device-card')===restoreCard
   &&!!restoreHome.querySelector('[data-device-id=mock-added]')
   &&restoreHome.querySelector('[data-room-id=kitchen]')===restoreRoom&&!!restoreHome.querySelector('[data-room-id="?"]')
   &&restoreHome.querySelector('.scene-shortcuts')===restoreShortcuts
   &&mockCommands.filter(command=>command==='home_cards').length===homeReadsBeforeRestore;
 })()`);
 await c.evaluate("setFixtureBackground(true);advanceFixtureTime(12000);holdDetailReads.add('home_cards');setFixtureBackground(false)");
 await until(c,"releaseDetailReads.has('home_cards')",20);
 await c.evaluate(`setFixtureBackground(true);setFixtureBackground(false);
  window.fixtureCaption='恢复后的读数';
  releaseDetailReads.get('home_cards')();releaseDetailReads.delete('home_cards');`);
 await until(c,"restoreCard.querySelector('.device-room')?.textContent.includes('恢复后的读数')",20);
 await record('one overdue status read survives a second restore and updates the mounted card',`(async()=>{
  ${settle}
  return restoreCard.isConnected&&mockCommands.filter(command=>command==='home_cards').length===homeReadsBeforeRestore+1;
 })()`);
 await c.evaluate(`window.inventoryBeforeResume=mockCommands.filter(command=>command==='refresh_devices').length;
  setFixtureBackground(true);advanceFixtureTime(32000);
  fixtureApplication.settings.keepAwake=true;emitFixtureEvent('application-settings-changed',null);
  holdDetailReads.add('refresh_devices');setFixtureBackground(false);`);
 await until(c,"releaseDetailReads.has('refresh_devices')",20);
 await c.evaluate(`setFixtureBackground(true);setFixtureBackground(false);window.failFixtureInventory=true;
  releaseDetailReads.get('refresh_devices')();releaseDetailReads.delete('refresh_devices');`);
 await record('one overdue inventory read is shared across resumes and a failure keeps the current home visible',`(async()=>{
  ${settle}
  return document.querySelector('.home-screen')===restoreHome&&restoreCard.isConnected&&restoreRoom.isConnected
   &&mockCommands.filter(command=>command==='refresh_devices').length===inventoryBeforeResume+1
   &&!document.querySelector('.home-content .notice-error');
 })()`);
 const shortcutRetained=!!await c.evaluate('restoreShortcut.isConnected&&restoreCard.querySelector(".device-status")===restoreShortcut');
 checks.push({name:'delayed inventory and status replies keep the existing home shortcut placeholder mounted',passed:shortcutRetained});
 await c.evaluate('window.failFixtureInventory=false');
 await c.evaluate("holdDetailReads.add('device_panel');holdDetailReads.add('washer_config');document.querySelector('.device-card-open').click()");
 await until(c,"releaseDetailReads.size===2");
 await record('opening a device immediately shows the shared loader',onlyLoader);
 await c.evaluate("window.firstLoadingPage=document.querySelector('.device-page-opening');releaseDetailReads.get('device_panel')();releaseDetailReads.delete('device_panel')");
 await record('the same loader stays mounted until the first-view program settings settle',`(async()=>{
  await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
  return document.querySelector('.device-page-opening')===firstLoadingPage&&${onlyLoader};
 })()`);
 await c.evaluate("releaseDetailReads.get('washer_config')();releaseDetailReads.delete('washer_config')");
 await until(c,"!!document.querySelector('.washer-home-status')&&!document.querySelector('.washer-runtime-page,.device-page-opening')",40);
 const summary=await c.evaluate("(()=>{const b=document.querySelector('.washer-home-status');return b.textContent.includes('主洗中')&&b.textContent.includes('智能洗')&&/预计.*完成/.test(b.textContent);})()");
 checks.push({name:'an active washer initially opens the overview with a real phase and finish estimate',passed:!!summary});if(!summary)throw Error('washer overview');
 await c.evaluate(`window.restoreDevicePage=document.querySelector('.device-page');
  window.panelReadsBeforeRestore=mockCommands.filter(command=>command==='read_properties').length;
  setFixtureBackground(true);setFixtureBackground(false);`);
 await record('an already fresh detail page stays mounted without a second read on restore',`(async()=>{
  ${settle}
  return document.querySelector('.device-page')===restoreDevicePage
   &&mockCommands.filter(command=>command==='read_properties').length===panelReadsBeforeRestore;
 })()`);
 await c.evaluate(`document.activeElement?.blur();setFixtureBackground(true);advanceFixtureTime(12000);setFixtureBackground(false);`);
 await until(c,"mockCommands.filter(command=>command==='read_properties').length===panelReadsBeforeRestore+1",20);
 await record('an overdue detail read with the same values keeps the mounted detail',`(async()=>{
  ${settle}
  return document.querySelector('.device-page')===restoreDevicePage;
 })()`);
 await c.evaluate("document.querySelector('.washer-home-status').click()");
 await until(c,"document.querySelector('.washer-runtime-hero h3')?.textContent==='工作中'");
 const runtime=await c.evaluate("document.querySelectorAll('.washer-runtime-art i').length===3&&document.querySelector('[aria-current=step]')?.textContent.includes('主洗')&&document.querySelectorAll('.washer-runtime-step').length===4");
 checks.push({name:'the progress card opens the washer phase timeline by explicit click',passed:!!runtime});if(!runtime)throw Error('washer timeline');
 await c.evaluate("document.querySelector('.washer-runtime-page .page-icon-button').click()");
 await until(c,"document.activeElement===document.querySelector('.washer-home-status')&&!document.querySelector('.washer-runtime-page')");
 checks.push({name:'returning from the timeline restores the overview and progress card focus',passed:true});
 await c.evaluate("document.querySelector('.page-washer .page-icon-button').click()");
 await until(c,"!document.querySelector('.device-page,.device-card[data-card-press=activate]')&&!!document.querySelector('.device-card-open')");
 await c.evaluate("holdDetailReads.add('device_panel');document.querySelector('.device-card-open').click()");
 await until(c,"releaseDetailReads.has('device_panel')");
 await record('an already visited device waits for a fresh read before revealing cards',onlyLoader);
 await c.evaluate("document.querySelector('[data-focus-key=device-opening-back]').click();releaseDetailReads.get('device_panel')()");
 await record('closing during the read prevents late replies from reopening the device',`(async()=>{
  await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
  return !document.querySelector('.device-page')&&document.activeElement?.classList.contains('device-card-open');
 })()`);
 await c.evaluate("emitFixtureEvent('desktop-action','settings')");
 await until(c,"!!document.querySelector('[data-focus-key=settings-nav-mcp]')");
 await c.evaluate("document.querySelector('[data-focus-key=settings-nav-mcp]').click()");
 await until(c,"!!document.querySelector('[data-focus-key=mcp-local-port]')");
 await c.evaluate(`window.settingsDraft=document.querySelector('[data-focus-key=mcp-local-port]');
  settingsDraft.focus();settingsDraft.value='9555';settingsDraft.dispatchEvent(new InputEvent('input',{bubbles:true}));
  setFixtureBackground(true);fixtureApplication.settings.keepAwake=false;emitFixtureEvent('application-settings-changed',null);
  setFixtureBackground(false);`);
 await record('a settings event during sleep preserves the focused unsubmitted draft on restore',`(async()=>{
  ${settle}
  return settingsDraft===document.querySelector('[data-focus-key=mcp-local-port]')&&settingsDraft.value==='9555'
   &&document.activeElement===settingsDraft&&!mockCommands.includes('change_application_settings');
 })()`);
 await open('sensor&restore','second');
 await c.evaluate("document.querySelector('.device-card-open').click()");
 await until(c,"document.querySelector('.sensor-history-card')?.dataset.fetchedAt==='21'&&!!document.querySelector('[data-reading=temperature]')");
 await c.evaluate(`window.sensorStageChanges=0;
  window.sensorDetail=document.querySelector('.page-temperature-humidity-sensor');
  window.originalHistory=document.querySelector('.sensor-history-card');
  const shell=document.querySelector('.app-shell');
  new MutationObserver(records=>{for(const record of records)for(const node of record.addedNodes)if(node instanceof HTMLElement&&node.matches('.device-stage'))++sensorStageChanges;}).observe(shell,{childList:true});
  document.activeElement?.blur();setFixtureBackground(true);advanceFixtureTime(301000);
  window.fixtureTemperature=25;holdDetailReads.add('sensor_history');setFixtureBackground(false);`);
 await until(c,"releaseDetailReads.has('sensor_history')",20);
 await record('current sensor readings update on the mounted page while history is pending',`sensorDetail.isConnected&&originalHistory.isConnected&&document.querySelector('[data-reading=temperature]').textContent.includes('25')`);
 await c.evaluate("releaseDetailReads.get('sensor_history')();releaseDetailReads.delete('sensor_history')");
 await until(c,"document.querySelector('.sensor-history-card')?.dataset.fetchedAt==='25'&&document.querySelector('[data-reading=temperature]')?.textContent.includes('25')");
 await record('the delayed history refresh preserves the device page and the last current reading',`(async()=>{
  ${settle}
  return sensorDetail.isConnected&&sensorStageChanges===0&&document.querySelector('.device-card-stack > .sensor-history-card.device-control-unit')?.textContent.includes('恢复后的温度记录');
 })()`);
 await open('outlet&restore','second');
 await c.evaluate("document.querySelector('.device-card-open').click()");
 await until(c,"document.querySelector('.outlet-energy-card')?.textContent.includes('15.0')");
 await c.evaluate(`document.activeElement?.blur();setFixtureBackground(true);advanceFixtureTime(301000);
  window.fixtureWatts=20;holdDetailReads.add('outlet_energy');setFixtureBackground(false);`);
 await until(c,"releaseDetailReads.has('outlet_energy')&&document.querySelector('.outlet-energy-card')?.textContent.includes('20.0')",20);
 await c.evaluate(`window.outletDetail=document.querySelector('.device-stage');releaseDetailReads.get('outlet_energy')();releaseDetailReads.delete('outlet_energy');`);
 await until(c,"document.querySelector('.outlet-energy-card .energy-metric strong')?.textContent==='2.0'",20);
 await record('the delayed energy report only updates the outlet summary',`outletDetail.isConnected&&document.querySelector('.device-card-stack > .outlet-energy-card.device-control-unit')?.textContent.includes('20.0')`);
 await c.evaluate(`(() => {
  document.activeElement?.blur();
  window.unchangedOutlet=document.querySelector('.device-stage .device-page');
  window.outletStageChanges=0;
  new MutationObserver(records=>{
   for(const record of records)for(const node of record.addedNodes)
    if(node instanceof HTMLElement&&node.matches('.device-stage'))++window.outletStageChanges;
  }).observe(document.querySelector('.app-shell'),{childList:true});
  setFixtureBackground(true);
  advanceFixtureTime(12_000);
  holdDetailReads.add('read_properties');
  setFixtureBackground(false);
 })()`);
 await until(c,"releaseDetailReads.has('read_properties')");
 await c.evaluate("releaseDetailReads.get('read_properties')();releaseDetailReads.delete('read_properties')");
 await record('unchanged ordinary outlet readback preserves the existing detail page',`(async()=>{
  ${settle}
  return unchangedOutlet===document.querySelector('.device-stage .device-page')&&outletStageChanges===0;
 })()`);
 await c.evaluate(`(() => {
  window.retainedOutletHome=document.querySelector('.home-screen');
  window.fixtureReadOnly=true;
  setFixtureBackground(true);advanceFixtureTime(40_000);setFixtureBackground(false);
 })()`);
 await until(c,"unchangedOutlet!==document.querySelector('.device-stage .device-page')");
 await record('changed device permissions update detail without replacing the home behind it',
  "retainedOutletHome===document.querySelector('.home-screen')");
 if(!shortcutRetained)throw Error('wake replaced the home shortcut placeholder');
 await c.evaluate(`(async()=>{
  const {historyChart,scaleWeightChart}=await import('/src/ui/history-chart.ts');
  const now=Date.now(),second=now/1000;
  const slots=value=>[value-1,value].map((reading,index)=>({
   time:second-(1-index)*3600,low:reading,high:reading,origin:'measured'
  }));
  const records=[72.5,72.1].map((weight,index)=>({
   key:String(index),timeMs:now-index*86400000,weight,metrics:{}
  }));
  const charts=document.createElement('section');charts.id='retained-line-charts';
  charts.style.cssText='position:absolute;inset:0 auto auto 0;width:420px';
  for(const chart of [historyChart(slots(24),'℃',1),historyChart(slots(55),'%',0),
   scaleWeightChart(records,'weight',records[0],()=>{})]){
   chart.style.height='200px';
   charts.append(chart);
  }
  document.body.append(charts);
 })()`);
 await until(c,"document.querySelectorAll('#retained-line-charts [data-chart-renderer=svg] svg').length===3",20);
 await record('temperature, humidity and weight charts mount with the shared line engine',
  `[...document.querySelectorAll('#retained-line-charts [data-chart-renderer=svg]')].every(chart=>!!chart.querySelector('svg path'))`);

 await c.call('Page.navigate',{url:base+'/scripts/settings-style-fixture.html?pluginApp&ordinaryDevice&preinstalled'});
 await until(c,`(() => {
  const image=document.querySelector('[data-device-id=mock-light] img.device-product-image');
  return !!document.querySelector('[data-room-id="@devices"]')&&image?.complete&&image.naturalWidth>0;
 })()`);
 await c.evaluate(`(() => {
  const home=document.querySelector('.home-screen'),card=document.querySelector('[data-device-id=mock-light]');
  const image=card.querySelector('img.device-product-image');
  window.homeRetention={home,card,image,removed:0};
  new MutationObserver(records=>{
   for(const record of records)for(const removed of record.removedNodes){
    if(removed===home||removed===card||removed===image||removed instanceof Element&&
      (removed.contains(home)||removed.contains(card)||removed.contains(image)))++homeRetention.removed;
   }
  }).observe(document.querySelector('#app'),{childList:true,subtree:true});
  settingsFixture.windowVisible(false);
 })()`);
 await c.evaluate(`(async()=>{
  settingsFixture.unplugKeyboard();settingsFixture.settingsChanged();settingsFixture.homePreferencesChanged();
  const now=Date.now;
  Date.now=()=>now()+31_000;
  await settingsFixture.reloadPluginInventory();
  window.wakeScanStart=settingsFixture.calls.filter(call=>call.args.action?.type==='scan').length;
  window.pausedPropertyReads=settingsFixture.calls.filter(call=>['refresh_devices','read_properties'].includes(call.command)).length;
 })()`);
 await record('plugin and settings changes while covered keep the original home mounted',`(async()=>{
  ${settle}
  return homeRetention.home.isConnected&&homeRetention.removed===0&&
    settingsFixture.calls.filter(call=>['refresh_devices','read_properties'].includes(call.command)).length===pausedPropertyReads;
 })()`);
 await c.evaluate('settingsFixture.windowVisible(true)');
 await until(c,"settingsFixture.calls.filter(call=>call.args.action?.type==='scan').length>wakeScanStart&&settingsFixture.calls.filter(call=>['refresh_devices','read_properties'].includes(call.command)).length>pausedPropertyReads");
 await record('resumed plugin scan on All Home preserves the home, ordinary card and loaded image',`(async()=>{
  ${settle}
  const {home,card,image,removed}=homeRetention;
  return home===document.querySelector('.home-screen')&&card===document.querySelector('[data-device-id=mock-light]')&&
    image===card.querySelector('img.device-product-image')&&removed===0&&!home.querySelector('.peripheral-card');
 })()`);
 await c.evaluate("document.querySelector('[data-room-id=\"@devices\"]').click()");
 await until(c,"!!document.querySelector('[data-device-id=mock-mouse]')&&!document.querySelector('[data-device-id=mock-keyboard]')");
 await c.evaluate(`(() => {
  window.peripheralHome=document.querySelector('.home-screen');
  settingsFixture.windowVisible(false);settingsFixture.plugKeyboard();settingsFixture.windowVisible(true);
 })()`);
 await until(c,"!!document.querySelector('[data-device-id=mock-keyboard-replugged]')");
 await record('the device tab applies hotplug updates in place after resume',
  "peripheralHome===document.querySelector('.home-screen')");
 await c.evaluate("document.querySelector('[data-room-id=\"*\"]').click();document.querySelector('[data-device-id=mock-light] .device-card-open').click()");
 await until(c,"!!document.querySelector('.device-stage .device-page:not(.device-page-opening)')");
 await c.evaluate(`(async()=>{
  window.detailWithPlugin=document.querySelector('.device-stage .device-page');
  const backgroundHome=document.querySelector('.home-screen');
  settingsFixture.windowVisible(false);settingsFixture.settingsChanged();await settingsFixture.reloadPluginInventory();
  settingsFixture.windowVisible(true);
  window.homeWithDetail=backgroundHome;
 })()`);
 await record('unrelated plugin callbacks do not redraw open ordinary device details',`(async()=>{
  ${settle}
  return detailWithPlugin===document.querySelector('.device-stage .device-page')&&homeWithDetail===document.querySelector('.home-screen');
 })()`);

}
