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
 const purifierPanel=JSON.parse(await fs.readFile('src-tauri/src/fixtures/purifier-panel.json','utf8'));
 purifierPanel.services.find(s=>s.siid===3).description='复合滤芯';
 purifierPanel.services.find(s=>s.siid===5).description='RO滤芯';
 washerPanel.did='mock-washer';
 const mode=washerPanel.services.find(s=>s.name==='washer').properties.find(p=>p.name==='mode').valueList.find(v=>v.description.toLowerCase()==='smart').value;
 washerPanel.washerRuntime={state:'busy',active:true,mode,stage:'washing',remainingMinutes:23,reservationMinutes:null,weighing:false,hasDrying:false,cleaning:false,locked:false,
  steps:['称重','洗涤','漂洗','脱水'].map((label,id)=>({id,label,progress:id===0?'done':id===1?'current':'pending'})),controls:[]};
 await c.call('Page.addScriptToEvaluateOnNewDocument',{source:`(()=>{
  const params=new URLSearchParams(location.search),userId=params.get('account')||'simulated-a',region='cn';
  const washerPanel=${JSON.stringify(washerPanel)},washerConfig=${JSON.stringify(washerConfig)},purifierPanel=${JSON.stringify(purifierPanel)};
  const washer={did:washerPanel.did,model:washerPanel.model,specType:washerPanel.specType,name:'洗衣机',online:true,roomId:'',roomName:''};
  const purifier={did:purifierPanel.did,model:purifierPanel.model,specType:purifierPanel.specType,name:'净水器',online:true,roomId:'',roomName:''};
  const router={did:'mock-router',model:'xiaomi.router.rn02',name:'路由器',online:true,roomId:'',roomName:''};
  const device=params.has('purifier')?purifier:params.has('router')?router:params.has('washer')?washer:undefined;
  const panel= device===purifier?purifierPanel:device===router?{did:router.did,model:router.model,services:[]}:washerPanel;
  window.setFixtureTds=value=>{purifierPanel.services.find(s=>s.siid===4).properties.find(p=>p.name==='tds-out').value=value;};
  const homes=(params.has('limited')?['first']:['first','second','third']).map(id=>({id,name:id,ownerId:userId,rooms:[],shared:false}));
  window.selectedHomes=[];window.heldHome=null;window.finishHeldHome=null;
  window.holdDetailReads=new Set();window.releaseDetailReads=new Map();
  window.startupErrors=[];window.mockCommands=[];
  Object.defineProperty(document,'hidden',{get:()=>false});
  addEventListener('error',event=>startupErrors.push(event.message));
  addEventListener('unhandledrejection',event=>startupErrors.push(String(event.reason?.message??event.reason)));
  window.isTauri=true;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}};
  let sequence=0;
  window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>++sequence,invoke:async(command,args={})=>{
   mockCommands.push(command);
   if(holdDetailReads.delete(command))await new Promise(resolve=>releaseDetailReads.set(command,resolve));
   switch(command){
    case 'plugin:event|listen':case 'plugin:event|unlisten':return ++sequence;
    case 'session':return {loggedIn:true,userId,region};
    case 'list_homes':return homes;
    case 'account_profile':return {displayName:'Fixture'};
    case 'select_home':{
     const value={homeId:args.homeId,generation:++sequence,devices:device?[device]:[]};selectedHomes.push(value.homeId);
     if(window.heldHome===value.homeId){window.heldHome=null;await new Promise(resolve=>window.finishHeldHome=resolve);}
     return value;
    }
    case 'home_scenes':return {...args,scenes:[]};
    case 'home_preferences':return {monitor:{enabled:false,excludedDeviceIds:[]},hideOffline:false,dragLocked:false,splitSwitches:false,hiddenDeviceIds:[],homeHiddenDeviceIds:[],roomOrders:{}};
    case 'washer_config':return {did:washer.did,model:washer.model,firmware:'2.2.5',fetchedAt:1,config:washerConfig};
    case 'device_panel':case 'read_properties':return structuredClone(panel);
    case 'device_preview':return {panel:structuredClone(panel),cachedAt:0,hasCachedState:true};
    case 'router_overview':return {did:router.did,model:router.model,network:'ok',uploadBps:480,downloadBps:1500000,warnings:[]};
    case 'home_cards':return {...args,cards:[],statuses:{}};
    case 'desktop_resource_snapshot':return {version:1,revision:1,visible:true,refreshMs:10000,monitorBackground:false};
    case 'plugin:window|is_minimized':case 'plugin:window|is_maximized':return false;
    case 'plugin:window|show':case 'plugin:window|set_theme':case 'plugin:window|set_background_color':case 'desktop_frontend_idle':return;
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
 await open('case=first','first');
 await choose('second');await until(c,saved('second'));
 await open('case=reopen','second');
 checks.push({name:'the production home switcher restores the confirmed last home on a new page',passed:true});
 await c.evaluate("window.heldHome='third'");await choose('third');await until(c,'typeof window.finishHeldHome==="function"');
 await choose('second');await until(c,"window.selectedHomes?.join(',')==='second,third,second'&&document.querySelector('.home-screen')?.dataset.localPreferencesReady==='true'");
 const preserved=await c.evaluate(`(async()=>{window.finishHeldHome();await new Promise(resolve=>setTimeout(resolve,50));return ${saved('second')}&&document.querySelector('.home-title')?.textContent==='second';})()`);
 checks.push({name:'a late home switch response does not persist or redraw the stale home',passed:!!preserved});if(!preserved)throw Error('stale home selection won');
 await open('account=simulated-b','first');await open('limited','first');await open('case=access-restored','second');
 checks.push({name:'another account or missing home falls back without replacing the original choice',passed:true});
 await open('washer','second');
 await until(c,"!!document.querySelector('.device-card-open')",40);
 const onlyLoader="!!document.querySelector('.device-page-opening .device-loading-dots')&&!document.querySelector('.washer-home-status,.native-card')";
 const record=async(name,expression)=>{
  const passed=!!await c.evaluate(expression);
  checks.push({name,passed});if(!passed)throw Error(name);
 };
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
 await open('purifier','second');
 await c.evaluate("document.querySelector('.device-card-open').click()");
 await until(c,"document.querySelector('.purifier-tds')?.textContent.endsWith('21')&&!!document.querySelector('.purifier-filter-card')");
 await record('purifier shows two passive filter names and percentages',`(() => {
  const list=document.querySelector('.purifier-filter-card');
  return [...list.querySelectorAll('li')].map(row=>row.textContent).join(',')==='1复合滤芯剩余91%,2RO滤芯剩余58%'
   &&!list.querySelector('button,a,[tabindex]');
 })()`);
 await c.evaluate("document.activeElement.blur();setFixtureTds(32)");
 await until(c,"document.querySelector('.purifier-tds')?.textContent.endsWith('32')");
 checks.push({name:'open purifier uses a new water-quality reading from its periodic refresh',passed:true});

 await open('router','second');
 await c.evaluate("document.querySelector('.device-card-open').click()");
 await until(c,"document.querySelectorAll('.router-speed').length===2");
 await record('router displays independent upload and download quantities with units',`
  [...document.querySelectorAll('.router-speed')].map(el=>el.getAttribute('aria-label')).join(',')==='上传速度 480B/S,下载速度 2MB/S'
 `);
}
