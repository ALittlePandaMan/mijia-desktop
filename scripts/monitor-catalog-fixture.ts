// Standalone offline fixture. All transports are mocks; no device command is sent.
import '../src/style.css';import '../src/theme.css';import '../src/ui/app-font.css';
import {MonitorCatalogController,selectedMonitorMembers,type MonitorCatalog} from '../src/monitor-catalog';
import {monitorPresetKey} from '../src/monitor-layout';
import {settingsPage,createSettingsViewState} from '../src/ui/settings-page';
import {ApplicationSettingsController} from '../src/ui/application-settings';
import {mountDesktopFrame} from '../src/ui/desktop-frame';
import {adoptFullscreen,nativeFullscreen} from '../src/desktop-fullscreen';
import type {CameraEvent} from '../src/camera-types';
import type {Device,Home} from '../src/types';import type {LocalPreferences,PreferenceChange} from '../src/local-preferences';
const root=document.querySelector<HTMLElement>('#app')!,checks:{name:string;passed:boolean}[]=[],calls:{command:string;args?:unknown}[]=[];
const wait=()=>new Promise(r=>setTimeout(r,20));
const check=(name:string,value:unknown)=>{checks.push({name,passed:!!value});if(!value)throw Error(name);};
const device=(did:string,readOnly=false):Device=>({did,name:'同名摄像头',model:'chuangmi.camera.mock',online:false,roomId:'room',roomName:'客厅',sharedReadOnly:readOnly});
const home=(id:string):Home=>({id,name:`家庭 ${id}`,ownerId:'mock',rooms:[],shared:false});
const saved:MonitorCatalog={scope:'mock-account',generation:8,allHomes:false,incomplete:false,homes:[{home:home('a'),devices:[device('one',true),device('two')],excludedDeviceIds:['two']},{home:home('b'),devices:[device('one'),device('three')],excludedDeviceIds:[]},{home:home('empty'),devices:[],excludedDeviceIds:[]}]};
const existingArtwork='data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs=';
const remoteArtwork='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aWZkAAAAASUVORK5CYII=';
saved.homes[1].devices[1]={...saved.homes[1].devices[1],model:'other.camera.mock',productIcon:remoteArtwork};
const prefs:LocalPreferences={hideOffline:false,dragLocked:false,splitSwitches:false,hiddenDeviceIds:[],homeHiddenDeviceIds:[],roomOrders:{},monitor:{enabled:false,excludedDeviceIds:saved.homes[0].excludedDeviceIds}};
let failSave=false;const view=createSettingsViewState('monitor');
const catalog=new MonitorCatalogController(render,{load:async()=>{calls.push({command:'catalog'});await wait();return structuredClone(saved);},change:async(_scope,home,did,excluded)=>{calls.push({command:'selection',args:{home,did,excluded}});await wait();if(failSave){failSave=false;throw Error('disk');}const h=saved.homes.find(h=>h.home.id===home)!;h.excludedDeviceIds=excluded?[...new Set([...h.excludedDeviceIds,did])]:h.excludedDeviceIds.filter(d=>d!==did);return structuredClone(saved);}});catalog.setAccount('mock-account');
const app=new ApplicationSettingsController(render);app.data={settings:{version:1,startupMonitor:true,startupHome:{scope:'mock-account',homeId:'a'},closeToTray:true,keepAwake:false,mcp:{enabled:false,localPort:8765,excludedHomes:[]}},desktopOptions:{autoCheckUpdates:false,monitorSeparateWindow:false},scope:'mock-account',autostart:false,mcpStatus:{state:'stopped'},update:{revision:1,state:'idle',currentVersion:'mock',latestVersion:null,notes:null,checkedAt:null,downloadedBytes:0,totalBytes:null,message:'',packageKind:'portable',supported:false,canInstall:false,canDownload:false}};
(window as any).__TAURI_INTERNALS__={invoke:async(command:string,args:any)=>{calls.push({command,args});if(command==='change_application_settings'){app.data!.settings=structuredClone(args.value);return structuredClone(app.data);}if(command==='change_desktop_option'){app.data!.desktopOptions.monitorSeparateWindow=args.enabled;return structuredClone(app.data);}if(command==='monitor_window')return;if(command==='camera_power')return {awake:true,supported:false,writable:false};if(command==='camera_auxiliary')return {alarm:{supported:false},light:{supported:false}};throw Error('Denied offline IPC: '+command);}};
function change(value:PreferenceChange){if(value.operation==='setMonitorAllHomes'){prefs.monitorAllHomes=value.value;render();if(value.value)void catalog.load();}if(value.operation==='setMonitorExcluded'){catalog.select('a',value.did,value.excluded);}if(value.operation==='setMonitorEnabled'){prefs.monitor!.enabled=value.value;render();}}
function render(){root.replaceChildren(settingsPage({view,homeAvailable:true,homeName:'家庭 a',devices:saved.homes[0].devices.map(d=>({...d,productIcon:existingArtwork})),preferences:prefs,monitorCatalog:catalog,monitorWindow:{separate:app.data!.desktopOptions.monitorSeparateWindow,opening:false,saving:app.saving,change:enabled=>app.changeDesktopOption('monitorSeparateWindow',enabled)},loading:false,pending:false,changed:render,change,back(){},retry(){},artwork(){return document.createElement('span');},application:{card:(category,panel)=>app.card(category,panel,saved.homes.map(h=>h.home),'a')}}));}
const click=(key:string)=>{root.querySelector<HTMLButtonElement>(`[data-focus-key="${key}"]`)!.click();};
async function checkAudio(MonitorWall:typeof import('../src/ui/monitor-wall').MonitorWall){
 const OriginalAudioContext=window.AudioContext;
 const nativeHost=Reflect.get(window,'isTauri');
 let playing=0,closed=0,mutedCommands=0,finishListen:((value:{state:string})=>void)|undefined;
 let rejectAudioStart=false,finishMute:((value:{state:string})=>void)|undefined;
 class FixtureAudio {
  currentTime=0;state='running';destination={};
  async resume(){if(rejectAudioStart)throw Error('Audio output unavailable');}
  async close(){closed++;}
  createGain(){return {connect(){},disconnect(){}};}
  createBuffer(_channels:number,length:number,rate:number){return {duration:length/rate,copyToChannel(){}};}
  createBufferSource(){return {buffer:null,connect(){},disconnect(){},start(){playing++;},stop(){}};}
 }
 Object.defineProperty(window,'AudioContext',{configurable:true,value:FixtureAudio});
 const originalCapture=navigator.mediaDevices.getUserMedia;
 const features={qualities:[{id:'sd',label:'流畅'}],listen:true,talk:true,talkFormat:{codec:'pcma',sampleRate:8000},ptz:false,playback:false};
 const packet:CameraEvent={state:'audio',codec:'pcm',sampleRate:8000,data:btoa('\x00\x20'.repeat(160))};
 const camera={...device('fixture-audio'),online:true};
 let audio:CameraEvent[]=[{state:'authenticated',evidence:{protocolId:1,tutkVersion:25,route:'lan',controls:{talk:true,ptz:false}}}];
 let connections=0,talkCommands=0,released=0,grant:((stream:MediaStream)=>void)|undefined;
 const track={stop:()=>{released++;}};
 const stream={getTracks:()=>[track]} as unknown as MediaStream;
 navigator.mediaDevices.getUserMedia=()=>new Promise(resolve=>{grant=resolve;});
 const wall=new MonitorWall(()=>{},()=>{},{create:async()=>{connections++;return 'fixture';},
  read:async()=>[{did:camera.did,revision:1,state:'live',events:audio.splice(0),features}],
  command:async(_scope,_viewer,_did,_revision,operation)=>{
   if(operation.kind==='talk'){talkCommands++;return {state:operation.enabled?'talking':'talk-stopped'};}
   if(operation.kind!=='listen')throw Error('Unexpected simulated operation');
   if(operation.enabled)return new Promise(resolve=>{finishListen=resolve;});
   mutedCommands++;
   if(rejectAudioStart)return new Promise(resolve=>{finishMute=resolve;});
   return {state:'muted'};
  },retry:async()=>{},stop:async()=>{},
 });
 const sound=()=>wall.root.querySelector<HTMLButtonElement>('.monitor-audio-button[aria-pressed]');
 const until=async(fn:()=>unknown,attempts=100)=>{for(let attempt=0;attempt<attempts;attempt++){if(fn())return;await wait();}};
 try{
  Reflect.set(window,'isTauri',true);
  root.replaceChildren(wall.root);wall.update({homeId:'audio-home',generation:1,devices:[camera]},[],undefined,'mock-audio-account');
  await until(()=>sound()?.disabled===false);
  check('monitor starts muted with a usable sound button',sound()?.getAttribute('aria-pressed')==='false'&&sound()?.disabled===false);
  audio.push(packet);await new Promise(resolve=>setTimeout(resolve,200));
  check('muted monitor does not play a stray audio packet',playing===0);
  sound()!.click();await until(()=>!!finishListen);
  audio.push(packet);
  await until(()=>playing===1);
  check('monitor plays the first audio packet before the separate acknowledgement arrives',
   playing===1&&sound()?.getAttribute('aria-busy')==='true'&&sound()?.getAttribute('aria-pressed')==='false');
  finishListen!({state:'listening'});await until(()=>sound()?.disabled===false);
  check('audio uses the current monitor session',connections===1&&sound()?.getAttribute('aria-pressed')==='true');
  sound()!.click();await until(()=>mutedCommands===1&&sound()?.disabled===false);
  audio.push(packet);await new Promise(resolve=>setTimeout(resolve,200));
  check('muting closes the local output and drops late audio packets',closed===1&&playing===1&&sound()?.getAttribute('aria-pressed')==='false');
  finishListen=undefined;
  sound()!.click();await until(()=>!!finishListen);
  audio.push({...packet,data:'invalid-base64*'});
  finishListen!({state:'listening'});
  await until(()=>mutedCommands===2&&sound()?.disabled===false,150);
  check('a camera acknowledgement without playable audio leaves the monitor muted',
   connections===1&&closed===2&&playing===1&&sound()?.getAttribute('aria-pressed')==='false');
  finishListen=undefined;
  rejectAudioStart=true;
  sound()!.click();await until(()=>!!finishListen&&!!finishMute&&sound()?.disabled===false);
  check('failed local output releases the button before either command replies',
   !!finishListen&&!!finishMute&&closed===3&&sound()?.getAttribute('aria-busy')==='false'&&sound()?.getAttribute('aria-pressed')==='false');
  finishListen!({state:'listening'});finishMute!({state:'muted'});
  rejectAudioStart=false;
  const talk=wall.root.querySelector<HTMLButtonElement>('.monitor-audio-button[aria-label="开始通话"]')!;
  check('a TUTK 25 monitor session enables its microphone but adds no PTZ pad to the wall toolbar',
   !talk.disabled&&!wall.root.querySelector('.monitor-tile-tools .camera-ptz-direction'));
  talk.click();await until(()=>!!grant);
  talk.click();grant!(stream);
  await until(()=>released===1);
  check('cancelling microphone permission releases a late stream without sending a talk command',
   released===1&&talkCommands===0&&talk.getAttribute('aria-pressed')==='false'&&talk.getAttribute('aria-label')==='开始通话');
 }finally{
  finishListen?.({state:'cancelled'});
  finishMute?.({state:'muted'});
  wall.close();
  grant?.(stream);
  navigator.mediaDevices.getUserMedia=originalCapture;
  Object.defineProperty(window,'AudioContext',{configurable:true,value:OriginalAudioContext});
  if(nativeHost===undefined)Reflect.deleteProperty(window,'isTauri');else Reflect.set(window,'isTauri',nativeHost);
 }
}
async function checkPresets(MonitorWall:typeof import('../src/ui/monitor-wall').MonitorWall){
 const account='split-fixture',homeId='split-home';
 const keys=[monitorPresetKey(account,homeId)!,monitorPresetKey(account,null)!,monitorPresetKey('other-split-account',homeId)!];
 for(const key of keys)localStorage.removeItem(key);
 let members:string[]=[],raiseRecording=false,fakeFrames=false,stops=0;
 const opened:string[][]=[];
 const qualityWrites:{did:string;quality:string}[]=[];
 const savedQualities=new Map<string,string>();
 const qualities=[{id:'hd',label:'高清',wireValue:3},{id:'sd',label:'流畅',wireValue:1}];
 const names=Array.from({length:21},(_,i)=>`camera-${i+1}`);
 const cameras=names.map((did,i)=>({...device(did),name:`测试摄像头 ${i+1}`}));
 const viewer=new MonitorWall(()=>{},()=>{},{
  create:async(_scope,dids)=>{members=dids;opened.push(dids);return `split-${opened.length}`;},
  read:async()=>members.map(did=>({did,revision:1,state:fakeFrames||raiseRecording&&did===names[4]?'connecting':'offline',events:raiseRecording&&did===names[4]?[{state:'recording'}]:[],qualities,preferredQuality:savedQualities.get(did)})),
  command:async(_scope,_id,did,_revision,operation)=>{
   if(operation.kind==='quality'){qualityWrites.push({did,quality:operation.quality});savedQualities.set(did,operation.quality);}
   return {state:'confirmed'};
  },
  retry:async()=>{},stop:async()=>{stops++;},
 });
 const catalog=(count:number):MonitorCatalog=>({scope:account,generation:1,allHomes:true,incomplete:false,homes:[{home:home(homeId),devices:cameras.slice(0,count),excludedDeviceIds:[]}]});
 const show=(count:number,scope=account,generation=1)=>viewer.update({homeId,generation,devices:cameras.slice(0,count+1)},[names[count]],undefined,scope);
 const tiles=()=>[...viewer.root.querySelectorAll<HTMLElement>('.monitor-tile:not([data-off-page])')];
 const tileNames=()=>tiles().map(t=>t.getAttribute('aria-label')?.split('，')[0]);
 const blanks=()=>viewer.root.querySelectorAll('.monitor-blank').length;
 const menu=()=>viewer.root.querySelector<HTMLElement>('.monitor-split-menu');
 const options=()=>[...menu()!.querySelectorAll<HTMLButtonElement>('button')];
 const value=(n:number)=>options().find(option=>option.value===String(n))!;
 const checked=()=>options().find(option=>option.getAttribute('aria-checked')==='true')?.value;
 const page=()=>viewer.root.querySelector('.monitor-page-number')?.textContent;
 const next=()=>viewer.root.querySelectorAll<HTMLButtonElement>('.monitor-page-button')[1];
 const right=(target:Element=viewer.root)=>target.dispatchEvent(new PointerEvent('contextmenu',{pointerType:'mouse',bubbles:true,cancelable:true,clientX:innerWidth-1,clientY:innerHeight-1,button:2}));
 const key=(target:Element,key:string,shiftKey=false)=>target.dispatchEvent(new KeyboardEvent('keydown',{key,bubbles:true,cancelable:true,shiftKey}));
 root.replaceChildren(viewer.root);show(5);await wait();await wait();
 const fifth=tiles()[4],video=fifth.querySelector('video');
 const tileBounds=tiles().map(t=>t.getBoundingClientRect());
 check('5 selected plus an excluded device default to the 6 preset with four vacant cells',viewer.root.dataset.columns==='3'&&viewer.root.dataset.rows==='3'&&blanks()===4&&members.join()===names.slice(0,5).join());
 check('every monitor cell is equal and fits a 16:9 stream',tileBounds.every(b=>Math.abs(b.width/b.height-16/9)<.003&&b.width===tileBounds[0].width));
 right(viewer.root.querySelector('.monitor-blank')!);
 const menuBounds=menu()!.getBoundingClientRect(),wallBounds=viewer.root.getBoundingClientRect();
 check('right-click on an empty cell offers only 1, 4 and 6 and clamps to the wall',options().map(o=>o.value).join()==='1,4,6'&&checked()==='6'&&menuBounds.right<=wallBounds.right&&menuBounds.bottom<=wallBounds.bottom);
 viewer.root.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true,isPrimary:true,button:0}));
 check('an outside press dismisses the split menu',!menu());
 fifth.focus();key(fifth,'F10',true);key(document.activeElement!,'ArrowUp');key(document.activeElement!,'Enter');await wait();await wait();
 const swipePage=async(dx:number,kind:'touch'|'pen'='touch')=>{
  const target=tiles()[0];
  for(const [type,x] of [['pointerdown',340],['pointermove',340+dx],['pointerup',340+dx]] as const)
   target.dispatchEvent(new PointerEvent(type,{pointerType:kind,pointerId:71,isPrimary:true,button:0,
      clientX:x,clientY:120,bubbles:true,cancelable:true}));
  await new Promise<void>(resolve=>requestAnimationFrame(()=>resolve()));await wait();
 };
 await swipePage(-155);
 check('touch swipe shows one new page without reopening the group',page()==='2 / 2'&&opened.length===1&&!fifth.inert&&!menu());
 await swipePage(-155);
 check('last page refuses wraparound',page()==='2 / 2');
 await swipePage(155,'pen');
 check('pen swipe restores first page without reconnecting',page()==='1 / 2'&&opened.length===1&&stops===0);
 check('keyboard selects the 4 preset without reconnecting any camera',!menu()&&members.join()===names.slice(0,5).join()&&page()==='1 / 2'&&viewer.root.dataset.columns==='2'&&fifth.isConnected&&fifth.inert);
 next().click();await wait();await wait();
 check('page two reveals the original fifth camera with three vacant cells',opened.length===1&&stops===0&&page()==='2 / 2'&&blanks()===3&&tiles()[0]===fifth&&fifth.querySelector('video')===video&&!fifth.inert);
 right(tiles()[0]);value(1).click();await wait();await wait();
 check('changing capacity around the same page anchor keeps the viewer',page()==='5 / 5'&&opened.length===1&&stops===0);
 raiseRecording=true;await new Promise(resolve=>setTimeout(resolve,160));right(tiles()[0]);
 check('recording blocks split selections that change the visible cameras',value(6).disabled&&!value(4).disabled&&!value(1).disabled);
 key(document.activeElement!,'Escape');await swipePage(160);check('recording blocks swipe navigation',page()==='5 / 5');check('Escape dismisses the menu and restores tile focus',!menu()&&tiles()[0]===document.activeElement);
 raiseRecording=false;await new Promise(resolve=>setTimeout(resolve,160));
 viewer.close();await wait();show(5,account,2);await wait();await wait();
 check('reopening restores the saved preset and connects the whole roster on page one',page()==='1 / 5'&&members.join()===names.slice(0,5).join()&&viewer.root.dataset.columns==='1');
 show(5,'other-split-account',2);await wait();await wait();right();check('switching accounts does not inherit the first account split',checked()==='6');
 viewer.updateAll(catalog(6));await wait();await wait();right(tiles()[0]);
 check('aggregate scope starts independently with six equal tiles and exactly three blanks',checked()==='6'&&blanks()===3&&tiles().length===6);
 value(4).click();viewer.updateAll(catalog(1));await wait();await wait();right();check('smaller rosters clamp without overwriting the saved preset',checked()==='1');
 viewer.updateAll(catalog(6));await wait();await wait();right();check('the previous choice returns when the roster grows',checked()==='4');
 value(6).click();await wait();await wait();const preserved=tiles(),before=opened.length;
 const reordered=catalog(6);reordered.homes[0].devices=[...reordered.homes[0].devices].reverse().map((d,i)=>({...d,online:i%2===0}));
 reordered.deviceOrder=names.slice(0,6).reverse();
 viewer.updateAll(reordered);await wait();await wait();
 const positioned=tiles().sort((a,b)=>Number(a.style.order)-Number(b.style.order));
 check('saved directory order moves the original tiles without reconnecting',positioned.every((tile,i)=>tile===preserved[5-i])&&opened.length===before);
 viewer.updateAll(catalog(5));await wait();await wait();
 // The current page contains the sole tail camera under both presets; only its grid size changes.
 right();value(4).click();await wait();await wait();next().click();await wait();await wait();
 const tail=tiles()[0],tailVideo=tail.querySelector('video'),tailConnection=opened.length;
 right();value(1).click();await wait();await wait();
 check('grid-only resize reuses the same tile and exact video element',!!tailVideo&&tiles()[0]===tail&&tiles()[0].querySelector('video')===tailVideo&&opened.length===tailConnection);
 viewer.close();await wait();localStorage.removeItem(keys[1]);viewer.updateAll(catalog(21));await wait();await wait();
 const beforePage=opened.length;
 right();check('21 connected cameras offer the complete preset list capped at 16 visible tiles',checked()==='16'&&options().map(o=>o.value).join()==='1,4,6,8,9,13,16'&&members.join()===names.join()&&tiles().length===16);
 viewer.dismissPopup();viewer.focusDevice(names[20]);await wait();await wait();
 check('focusing an overflow camera reveals the five remaining cameras without reopening the roster',page()==='2 / 2'&&opened.length===beforePage&&tiles().map(tile=>tile.dataset.did).join()===names.slice(16).join()&&blanks()===11&&document.activeElement===tiles()[4]);
 adoptFullscreen(true);right(tiles()[0]);check('native monitor fullscreen still supports the split menu',!!menu());viewer.dismissPopup();adoptFullscreen(false);
 viewer.close();await wait();viewer.updateAll(catalog(13));await wait();await wait();
 check('13 cameras default to a 4-by-4 grid with three vacant cells',viewer.root.dataset.columns==='4'&&blanks()===3&&members.length===13);
 viewer.close();await wait();fakeFrames=true;show(5);await wait();await wait();
 const frame=()=>tiles()[0].querySelector('.device-stage')!.dispatchEvent(new CustomEvent('camera-frame',{detail:{lensId:0,count:1}}));
 frame();tiles()[0].querySelector<HTMLButtonElement>('.monitor-quality-button')!.click();
 const hd=tiles()[0].querySelector<HTMLButtonElement>('.monitor-quality-menu [data-quality=hd]')!;
 check('HD is selectable when the tile receives a decoded frame',hd&&!hd.disabled);
 hd.click();await wait();
 next().click();await wait();await wait();frame();
 viewer.root.querySelector<HTMLButtonElement>('.monitor-page-button')!.click();await wait();await wait();frame();await wait();
 check('changing page retains the current quality without another quality command',
  tiles()[0].querySelector('.monitor-quality-button')?.textContent==='高清'&&JSON.stringify(qualityWrites)===JSON.stringify([{did:names[0],quality:'hd'}]));
 viewer.close();await wait();for(const key of keys)localStorage.removeItem(key);
}
async function checkWarmPlayback(MonitorWall:typeof import('../src/ui/monitor-wall').MonitorWall,packets:CameraEvent[]){
 const account='warm-monitor-fixture',homeId='warm-home',key=monitorPresetKey(account,homeId)!;
 const cameras=Array.from({length:6},(_,i)=>({...device('warm-'+i),online:true}));
 const sources=new Map(cameras.map(({did})=>[did,[...packets]]));
 let members:string[]=[],opens=0,stops=0,retries=0;
 const viewer=new MonitorWall(()=>{},()=>{},{
  create:async(_scope,dids)=>{members=dids;opens++;return 'warm-monitor';},
  read:async()=>members.map(did=>({did,revision:1,state:'live',events:sources.get(did)!.splice(0,8)})),
  retry:async()=>{retries++;},stop:async()=>{stops++;},
  detailOpen:async()=>({leaseId:'warm-detail',features:{qualities:[],listen:false,talk:false,ptz:false,playback:false}}),
  detailClose:async()=>{},
 });
 const tiles=()=>[...viewer.root.querySelectorAll<HTMLElement>('.monitor-tile')];
 const visible=()=>tiles().filter(tile=>!tile.inert);
 const next=()=>viewer.root.querySelectorAll<HTMLButtonElement>('.monitor-page-button')[1];
 const choose=(preset:number)=>{
  viewer.root.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:10,clientY:10}));
  viewer.root.querySelector<HTMLButtonElement>(`.monitor-split-menu button[value="${preset}"]`)!.click();
 };
 try{
  localStorage.setItem(key,'1');
  viewer.root.style.width='1122px';viewer.root.style.height='630px';
  root.replaceChildren(viewer.root);
  viewer.update({homeId,generation:1,devices:cameras},[],undefined,account);
  const videos=tiles().map(tile=>tile.querySelector('video')!);
  const buffered=()=>videos.every(video=>video.readyState>=2&&video.currentTime>.1);
  for(let attempt=0;attempt<250&&!buffered();attempt++)await wait();
  const positions=videos.map(video=>video.currentTime);
  const advancing=()=>videos.every((video,i)=>video.currentTime>positions[i]+.03);
  for(let attempt=0;attempt<30&&!advancing();attempt++)await wait();
  if(!buffered()||!advancing())throw Error('Warm playback fixture '+JSON.stringify(videos.map(video=>({
   ready:video.readyState,time:video.currentTime,paused:video.paused,presented:video.getVideoPlaybackQuality().totalVideoFrames
  }))));
  check('all six offline videos decode and advance while only one is visible',
   buffered()&&advancing()&&visible().length===1&&members.join()===cameras.map(d=>d.did).join()&&tiles().slice(1).every(tile=>tile.inert&&getComputedStyle(tile).visibility==='hidden'));
  const original=videos.map(video=>video.currentSrc);
  const current=()=>opens===1&&stops===0&&retries===0&&tiles().every((tile,i)=>tile.querySelector('video')===videos[i]&&videos[i].currentSrc===original[i]);
  const video=videos[0],grid=viewer.root.querySelector('.monitor-grid')!.getBoundingClientRect();
  check('near-widescreen playback fills the single tile and the window without stretching',
   getComputedStyle(video).objectFit==='cover'&&grid.width===1122&&grid.height===630&&video.videoWidth>0&&video.videoHeight>0);
  let instant=true;
  for(let i=1;i<cameras.length;i++){
   next().click();
   instant=instant&&visible()[0]===tiles()[i]&&visible()[0].querySelector<HTMLElement>('.monitor-state')!.hidden&&buffered();
  }
  check('flipping each single-camera page instantly reveals the running player',instant&&current());
  choose(6);
  for(let attempt=0;attempt<50&&visible().length!==6;attempt++)await wait();
  const expanded=visible().length===6;
  adoptFullscreen(true);
  const fullscreen=tiles()[0].querySelector<HTMLButtonElement>('[aria-label="画面全屏"]')!;
  fullscreen.click();
  check('single fullscreen suppresses covered video surfaces without replacing the six streams',
   tiles()[0].hasAttribute('data-wall-fullscreen')&&tiles().slice(1).every(tile=>getComputedStyle(tile).visibility==='hidden')&&current());
  fullscreen.click();adoptFullscreen(false);
  check('exiting fullscreen restores the original grid and its live media',
   visible().length===6&&tiles().every(tile=>getComputedStyle(tile).visibility==='visible')&&current());
  choose(1);
  for(let attempt=0;attempt<50&&visible().length!==1;attempt++)await wait();
  check('switching between one and six cameras keeps all media sources running',expanded&&visible().length===1&&buffered()&&current());
  choose(4);
  for(let attempt=0;attempt<50&&viewer.root.dataset.columns!=='2';attempt++)await wait();
  const first=visible()[0],bounds=first.getBoundingClientRect();
  const sameBounds=(element:HTMLElement)=>{
   const {x,y,width,height}=element.getBoundingClientRect();
   return x===bounds.x&&y===bounds.y&&width===bounds.width&&height===bounds.height;
  };
  const verticalEdge=video.videoWidth/video.videoHeight<=bounds.width/bounds.height;
  const visibleEdge=(source:CanvasImageSource,width:number,height:number)=>{
   const canvas=document.createElement('canvas');canvas.width=width;canvas.height=height;
   const context=canvas.getContext('2d')!;context.drawImage(source,0,0,width,height);
   const pixels=context.getImageData(0,0,verticalEdge?1:width,verticalEdge?height:1).data;
   let lit=0;
   for(let i=0;i<pixels.length;i+=4)if(Math.max(pixels[i],pixels[i+1],pixels[i+2])>32)lit++;
   return lit/(pixels.length/4);
  };
  const liveEdge=visibleEdge(video,video.videoWidth,video.videoHeight);
  first.dispatchEvent(new MouseEvent('dblclick',{bubbles:true}));
  for(let attempt=0;attempt<100&&!first.querySelector('.monitor-last-frame');attempt++)await wait();
  const poster=first.querySelector<HTMLImageElement>('.monitor-last-frame');
  await poster?.decode();
  check('opening the first camera keeps its background tile bounds',poster&&sameBounds(first)&&sameBounds(poster));
  check('the background frame preserves the same edge coverage as live video',
   liveEdge>.2&&poster&&visibleEdge(poster,poster.naturalWidth,poster.naturalHeight)>liveEdge*.8);
  viewer.root.querySelector<HTMLButtonElement>('.monitor-detail .page-icon-button')!.click();
  for(let attempt=0;attempt<100&&poster?.isConnected;attempt++)await wait();
  check('closing the detail restores the same player to the same tile bounds',!poster?.isConnected&&sameBounds(first)&&current());
 }finally{
  viewer.close();localStorage.removeItem(key);
 }
}
async function checkMonitorReorder(MonitorWall:typeof import('../src/ui/monitor-wall').MonitorWall){
 const center=(node:Element)=>{const {x,y,width,height}=node.getBoundingClientRect();return {clientX:x+width/2,clientY:y+height/2};};
 const pointer=(node:EventTarget,type:string,point:Element|ReturnType<typeof center>)=>node.dispatchEvent(new PointerEvent(type,
  {pointerId:42,pointerType:'mouse',isPrimary:true,button:0,bubbles:true,cancelable:true,...(point instanceof Element?center(point):point)}));
 const within=(node:Element,host:Element)=>{
  const row=node.getBoundingClientRect(),bounds=host.getBoundingClientRect();
  return row.left>=bounds.left-.5&&row.right<=bounds.right+.5&&row.top>=bounds.top-.5&&row.bottom<=bounds.bottom+.5;
 };
 const dragColor='rgb(245, 245, 247)';
 const hold=()=>new Promise(resolve=>setTimeout(resolve,305));
 const cameras=['drag-a','drag-b','drag-c','drag-d'].map(id=>({...device(id),online:true,model:id==='drag-a'?'chuangmi.camera.068ac1':device(id).model}));
 const fixed='@lens:10:drag-a';
 const snapshot={homeId:'reorder-home',generation:22,devices:cameras};
 let created=0,stopped=0,saves=0,order=['drag-a',fixed,'drag-b','drag-c','drag-d'];
 const viewer=new MonitorWall(()=>{},()=>{},{create:async()=>{created++;return 'fixture-order';},
  read:async()=>cameras.map(({did})=>({did,revision:1,state:'connecting',events:[],
   features:{qualities:[{id:'sd',label:'流畅',wireValue:1}],listen:false,talk:false,playback:false,lenses:did==='drag-a'?[{id:0,label:'主镜头'},{id:10,label:'副镜头'}]:[{id:0,label:'主镜头'}]}})),
  retry:async()=>{},stop:async()=>{stopped++;}},'window');
 const show=()=>viewer.update(snapshot,[],undefined,'mock-order-account',{ids:order,commit:(_before,after)=>{saves++;order=[...after];show();}});
 root.replaceChildren(viewer.root);const grid=viewer.root.querySelector('.monitor-grid')!;
 Object.defineProperty(grid,'moveBefore',{value:undefined});
 viewer.setSplitLenses(true);show();
 const tile=(id:string)=>grid.querySelector<HTMLElement>('.monitor-tile[data-did="'+id+'"]')!;
 for(let i=0;i<50&&!grid.querySelector('.monitor-secondary-tile');i++)await wait();
 await wait();
 const a=tile('drag-a'),b=tile('drag-b'),c=tile('drag-c'),video=a.querySelector('video')!,secondary=grid.querySelector<HTMLElement>('.monitor-secondary-tile')!;
 try{
  check('reorder fixture has live mounted video nodes and the secondary lens',!!video&&!!secondary?.querySelector('video')&&created===1);
  const secondaryVideo=secondary.querySelector('video')!;
  const gridBounds=grid.getBoundingClientRect(),outsideGrid={clientX:gridBounds.right+100,clientY:gridBounds.bottom+100};
  pointer(secondary,'pointerdown',secondary);await hold();
  pointer(document,'pointermove',outsideGrid);
  check('the dragged lens stays within the monitoring grid in both directions',within(secondary,grid)&&secondary.dataset.monitorDragItem==='source');
  check('only the dragged lens gets the light gray background',getComputedStyle(secondary).backgroundColor===dragColor&&getComputedStyle(a).backgroundColor!==dragColor);
  pointer(document,'pointerup',outsideGrid);
  check('dropping outside the grid clears drag feedback without saving',saves===0&&getComputedStyle(secondary).backgroundColor!==dragColor);

  pointer(secondary,'pointerdown',secondary);await hold();
  const blank=grid.querySelector('.monitor-blank')!;
  pointer(document,'pointermove',blank);pointer(document,'pointerup',blank);
  check('a blank grid slot is ignored without saving',saves===0);
  pointer(secondary,'pointerdown',secondary);await hold();
  // The preview moves the target tile. A stationary pointer releases in its original slot.
  const dropPoint=center(c);
  pointer(document,'pointermove',dropPoint);
  check('holding the fixed lens moves it independently of the primary',a.dataset.monitorDragItem!=='source'&&secondary.dataset.monitorDragItem==='source');
  check('dragging a monitor tile does not cast a shadow',getComputedStyle(secondary).boxShadow==='none');
  pointer(document,'pointerup',dropPoint);
  await new Promise<void>(resolve=>requestAnimationFrame(()=>resolve()));
  const ordered=()=>[...grid.querySelectorAll<HTMLElement>('.monitor-tile')].sort((first,last)=>Number(first.style.order)-Number(last.style.order));
  check('fallback grid positions follow independent lens order without pairing',order.join()===['drag-a','drag-b','drag-c',fixed,'drag-d'].join()&&
    ordered().map(node=>node.dataset.monitorOrderId).join()===order.join()&&
    a.style.gridRowStart==='1'&&a.style.gridColumnStart==='1'&&
    secondary.style.gridRowStart==='2'&&secondary.style.gridColumnStart==='1');
  check('drop preserves both videos and their aggregate connection',created===1&&stopped===0&&a.querySelector('video')===video&&
    secondary.querySelector('video')===secondaryVideo&&tile('drag-b')===b&&saves===1);
  pointer(b,'pointerdown',b);await hold();viewer.handleEscape();pointer(document,'pointerup',a);
  check('Escape cancels the drag without saving',saves===1&&!grid.hasAttribute('data-monitor-dragging'));
  pointer(a,'pointerdown',a);await hold();pointer(a,'lostpointercapture',a);
  check('losing pointer capture restores the grid without saving',saves===1&&!grid.hasAttribute('data-monitor-dragging'));
  const tool=a.querySelector('.monitor-tile-tools button')!;
  pointer(tool,'pointerdown',a);await hold();pointer(document,'pointerup',b);
  check('holding the camera toolbar does not start a tile drag',saves===1&&!grid.hasAttribute('data-monitor-dragging'));

  b.focus();b.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowRight',altKey:true,bubbles:true,cancelable:true}));await wait();
  check('keyboard order keeps focus and updates the existing grid',saves===2&&order[1]==='drag-c'&&document.activeElement===b&&created===1);
  order=['drag-a',fixed,'drag-b','drag-c','drag-d'];show();await wait();
  check('external order reuses the same split nodes and connection',ordered()[0]===a&&ordered()[1]===secondary&&video.isConnected&&secondaryVideo.isConnected&&created===1&&stopped===0);
 }finally{viewer.close();}

 const orderedView=createSettingsViewState('monitor');
 const local={...prefs,monitorAllHomes:false,monitor:{enabled:false,excludedDeviceIds:['drag-b']}};
 const settingsCameras=cameras.slice(0,3);
 let settingOrder=settingsCameras.map(camera=>camera.did),savedCount=0,toggles=0;
 const settings=()=>root.replaceChildren(settingsPage({view:orderedView,homeAvailable:true,homeName:'排序夹具',
  devices:settingsCameras,preferences:local,loading:false,pending:false,changed:settings,
  back(){},retry(){},change(change){if(change.operation==='setMonitorExcluded')toggles++;},
  artwork(){return document.createElement('span');},monitorOrder:{ids:settingOrder,enabled:true,mounted(){},ended(){},
   commit(before,from,to){const after=[...before],first=after.indexOf(from),last=after.indexOf(to);after.splice(first,1);after.splice(last,0,from);
    settingOrder=after;savedCount++;queueMicrotask(settings);}}}));
 settings();await wait();
 const row=(id:string)=>root.querySelector<HTMLElement>('.settings-monitor-device[data-monitor-order-id="'+id+'"]')!;
 const first=row('drag-a'),last=row('drag-c');
 const second=row('drag-b'),firstSlotOffset=first.getBoundingClientRect().top-second.getBoundingClientRect().top;
 const list=first.parentElement!,listBounds=list.getBoundingClientRect(),{clientX}=center(first);
 const lastSlot=center(last);
 const aboveList={clientX,clientY:listBounds.top-80},belowList={clientX,clientY:listBounds.bottom+80};
 pointer(first,'pointerdown',first);await hold();
 pointer(document,'pointermove',aboveList);
 check('a settings row stays fully visible at the top of the list',within(first,list)&&Math.abs(first.getBoundingClientRect().top-listBounds.top)<.5);
 pointer(document,'pointermove',lastSlot);
 pointer(document,'pointermove',belowList);
 check('a settings row stays fully visible at the bottom of the list',within(first,list)&&Math.abs(first.getBoundingClientRect().bottom-listBounds.bottom)<.5);
 pointer(document,'pointermove',{clientX,clientY:belowList.clientY+100});
 check('continuing past the last row keeps the neighboring row in the vacated first slot',
   parseFloat(second.style.getPropertyValue('--monitor-drag-y'))===firstSlotOffset&&savedCount===0);
 check('only the dragged settings row gets the light gray background',getComputedStyle(first).backgroundColor===dragColor&&getComputedStyle(last).backgroundColor!==dragColor);
 pointer(document,'pointerup',belowList);
 check('dropping outside the settings list restores the original row without saving',savedCount===0&&
   Math.abs(first.getBoundingClientRect().top-listBounds.top)<.5&&
   second.style.getPropertyValue('--monitor-drag-y')===''&&getComputedStyle(first).backgroundColor!==dragColor);

 pointer(first,'pointerdown',first);await hold();
 pointer(document,'pointermove',lastSlot);
 const draggingStyle=getComputedStyle(first);
 check('settings drag does not draw outlines or shadows',draggingStyle.outlineStyle==='none'&&draggingStyle.boxShadow==='none'&&!root.querySelector('.monitor-order-slot'));
 pointer(document,'pointerup',lastSlot);
 first.dispatchEvent(new MouseEvent('click',{bubbles:true,cancelable:true,detail:1}));
 await wait();
 check('settings drop changes position without activating the enclosing label',settingOrder.join()==='drag-b,drag-c,drag-a'&&savedCount===1&&toggles===0&&
    row('drag-a').querySelector('input')!.checked&&!row('drag-b').querySelector('input')!.checked);
 const checkbox=row('drag-a').querySelector('input')!;
 pointer(checkbox,'pointerdown',checkbox);await hold();pointer(document,'pointerup',checkbox);checkbox.click();
 check('holding and clicking the checkbox remains its normal action',toggles===1&&savedCount===1);
 checkbox.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowUp',altKey:true,cancelable:true,bubbles:true}));await wait();
 check('settings supports keyboard reordering from a row checkbox',settingOrder.join()==='drag-b,drag-a,drag-c'&&savedCount===2);
 const selection:string[]=[];
 root.replaceChildren(settingsPage({view:orderedView,homeAvailable:true,homeName:'排序夹具',
  devices:settingsCameras,preferences:local,loading:false,pending:false,changed(){},
  monitorWindow:{splitLenses:true,separate:false,saving:false,opening:false,change(){}},
  back(){},retry(){},change(change){if(change.operation==='setMonitorExcluded')selection.push(change.did);},
  artwork(){return document.createElement('span');}}));
 const fixedRow=row(fixed);
 check('split settings lists gimbal and fixed lenses as distinct rows',root.querySelectorAll('.settings-monitor-device').length===4&&
   row('drag-a').textContent!.includes('云台镜头')&&fixedRow.textContent!.includes('固定镜头'));
 fixedRow.querySelector('input')!.click();
 check('the fixed lens checkbox changes only the fixed lens',selection.join()===fixed&&row('drag-a').querySelector('input')!.checked);
}
async function run(packets:CameraEvent[]){
 render();check('scope defaults to current household',root.querySelector('[data-focus-key=monitor-all-homes]')?.getAttribute('aria-pressed')==='false');
 check('old household exclusions remain selected',root.querySelectorAll('.settings-monitor-device input:checked').length===1);
 check('monitor settings omit the retired low-power mode',!root.textContent?.includes('低配监控')&&!!root.querySelector('[data-focus-key=monitor-mode]'));
 const noop=async()=>{};
 const titlebar=mountDesktopFrame({minimize:noop,toggleMaximize:noop,close:noop,startDragging:noop,isMaximized:async()=>false,onResized:async()=>()=>{}});
 const actions=titlebar.querySelector<HTMLElement>('.desktop-monitor-actions')!;
 check('monitor title buttons are hidden on cold startup before loading the monitor wall',getComputedStyle(actions).display==='none'&&titlebar.querySelectorAll('.desktop-window-button').length===3);
 click('monitor-all-homes');await wait();await wait();
 check('selecting all homes loads metadata but never starts a stream',calls.every(c=>c.command==='catalog')&&!prefs.monitor!.enabled);
 check('all homes use continuous device rows without empty household headings',root.querySelectorAll('.settings-monitor-device').length===3&&!root.querySelector('.settings-monitor-home-title')&&!root.textContent!.includes('家庭 empty'));
 check('each subtitle includes its real home, room and online state',Array.from(root.querySelectorAll('.settings-monitor-device small')).map(n=>n.textContent).join('|')==='家庭 a 客厅 离线|家庭 a 客厅 离线|家庭 b 客厅 离线');
 const separator=getComputedStyle(root.querySelectorAll('.settings-monitor-device')[1]),separatorWidth=parseFloat(separator.borderTopWidth);
 check('continuous rows retain the existing row separator',separator.borderTopStyle==='solid'&&separatorWidth>0&&separatorWidth<=1);
 check('existing device images are reused without mutating current-home metadata',root.querySelector<HTMLImageElement>('.settings-monitor-device img')?.src===existingArtwork&&catalog.data!.homes[0].devices.every(d=>!d.productIcon));
 check('another household uses its own camera model image without visiting its home',root.querySelector('[data-focus-key=monitor-device-b-three]')?.closest('label')?.querySelector<HTMLImageElement>('img')?.src===remoteArtwork);
 check('whole-home selections keep household exclusions and show each DID once',root.querySelectorAll('.settings-monitor-device input').length===3&&root.querySelectorAll('.settings-monitor-device input:checked').length===2);
 check('duplicate DID counted once, first selected permission retained',selectedMonitorMembers(catalog.data!).length===2&&selectedMonitorMembers(catalog.data!)[0].device.sharedReadOnly);
 click('monitor-device-b-three');await wait();await wait();check('cross-household selection saves to its actual home',saved.homes[1].excludedDeviceIds.includes('three'));
 click('monitor-all-homes');check('single-home scope does not replace exclusions',root.querySelectorAll('.settings-monitor-device input:checked').length===1);
 click('monitor-all-homes');await wait();await wait();check('all-home scope restores saved remote exclusions',!root.querySelector<HTMLInputElement>('[data-focus-key=monitor-device-b-three]')!.checked);
 failSave=true;click('monitor-device-a-one');await wait();await wait();await wait();check('failed selection restores persisted state',root.querySelector<HTMLInputElement>('[data-focus-key=monitor-device-a-one]')!.checked&&catalog.error.includes('保存失败'));
 const remoteDevices=saved.homes[1].devices;
 saved.incomplete=true;saved.homes[1].error={message:'模拟家庭读取失败'};saved.homes[1].devices=[];
 const refresh=catalog.load(true),monitorGroups=()=>root.querySelector('#settings-panel-monitor .settings-groups')!;
 check('monitor catalog loading adds no empty settings card',monitorGroups().children.length===3);
 await refresh;
 check('partial catalog keeps available devices without adding a retry card',
  catalog.data?.incomplete&&root.querySelectorAll('.settings-monitor-device').length===2&&
  !root.querySelector<HTMLButtonElement>('[data-focus-key=monitor-mode]')!.disabled&&
  monitorGroups().children.length===3&&![...monitorGroups().children[1].querySelectorAll('button')].some(button=>button.textContent==='重试'));
 saved.incomplete=false;delete saved.homes[1].error;saved.homes[1].devices=remoteDevices;await catalog.load(true);
 const {MonitorWall}=await import('../src/ui/monitor-wall');
 const {Tile}=await import('../src/ui/monitor-tile');
 const stable=new Tile({...device('stable'),online:true},()=>{},()=>{},{
  fullscreenInWall:()=>false,command:async()=>{throw Error('unexpected command');},screenshot:async()=>null,open:()=>{},
 });
 const observer=new MutationObserver(()=>{});
 try{
  for(const state of ['connecting','waiting-frame','live']){
   if(state==='live')stable.root.dataset.playing='true';
   const row={did:'stable',revision:1,state,events:[]};
   stable.update(row);
   observer.observe(stable.root,{attributes:true,childList:true,characterData:true,subtree:true});
   for(let tick=0;tick<20;tick++)stable.update({...row});
   const mutations=observer.takeRecords();
   observer.disconnect();
   check('20 identical '+state+' snapshots avoid DOM writes'+(mutations.length?' '+mutations.length+' '+mutations[0].attributeName:''),!mutations.length);
  }
 }finally{observer.disconnect();stable.dispose();}
 const viewer=new MonitorWall(()=>{},()=>{}, {create:async(c,dids)=>{calls.push({command:'create',args:{c,dids}});return'mock-viewer';},read:async()=>selectedMonitorMembers(catalog.data!).map(({device})=>({did:device.did,revision:1,state:'offline',events:[]})),retry:async()=>{},stop:async()=>{calls.push({command:'stop'});}});
 root.replaceChildren(viewer.root);viewer.updateAll(catalog.data!);await wait();await wait();
 check('one wall uses one aggregate group',calls.filter(c=>c.command==='create').length===1&&viewer.root.querySelectorAll('.monitor-tile').length===1);
 check('home and room labels survive poll updates',viewer.root.querySelector('.monitor-name')?.textContent?.includes('家庭 a · 客厅'));
 const area=root.getBoundingClientRect();
 check('the windowed wall fits a 16:9 area below its visible title bar',getComputedStyle(titlebar).display==='flex'&&
  getComputedStyle(actions).display==='flex'&&area.top>=titlebar.getBoundingClientRect().bottom&&Math.abs(area.width*9-area.height*16)<1);
 adoptFullscreen(true);
 check('monitor fullscreen hides the entire title bar and uses the whole window',getComputedStyle(titlebar).display==='none'&&root.getBoundingClientRect().top===0);
 adoptFullscreen(false);
 check('leaving fullscreen restores the windowed monitor controls',getComputedStyle(titlebar).display==='flex'&&titlebar.querySelectorAll('.desktop-monitor-action')[1]?.textContent==='全屏');
 const videos=[...viewer.root.querySelectorAll('video')];for(let i=0;i<10;i++){document.body.classList.toggle('desktop-native-fullscreen');window.dispatchEvent(new Event('resize'));viewer.updateAll(catalog.data!);}
 check('fullscreen resize preserves videos and the aggregate group',videos.every((v,i)=>v===viewer.root.querySelectorAll('video')[i])&&calls.filter(c=>c.command==='create').length===1);
 viewer.close();await wait();check('exit stops the group once',calls.filter(c=>c.command==='stop').length===1);render();
 check('monitor title buttons stay hidden after returning to settings',getComputedStyle(actions).display==='none');
 const many=structuredClone(catalog.data!);
 many.homes[1].devices.push(device('four'),device('five'),device('six'));
 many.homes[1].excludedDeviceIds=[];
 let pageMembers:string[]=[],recording=false,stopCount=0;
 const pageOpens:string[][]=[];
 const current=new MonitorWall(()=>{},()=>{},{
  create:async(_scope,dids)=>{pageMembers=dids;pageOpens.push(dids);return 'paginated-'+pageOpens.length;},
  read:async()=>pageMembers.map((did,index)=>({did,revision:1,state:recording&&index===0?'connecting':'offline',events:recording&&index===0?[{state:'recording'}]:[]})),
  retry:async()=>{},stop:async()=>{stopCount++;},
 });
 const presetKey=monitorPresetKey(many.scope,null)!;
 localStorage.setItem(presetKey,'4');
 root.replaceChildren(current.root);current.updateAll(many);await wait();await wait();
 const pageButton=(direction:number)=>current.root.querySelectorAll<HTMLButtonElement>('.monitor-page-button')[direction];
 const lastPageTile=current.root.querySelector<HTMLElement>('.monitor-tile[data-did=six]')!;
 check('opening a preset connects cameras on every page without showing them',pageOpens.length===1&&pageOpens[0].join(',')==='one,three,four,five,six'&&current.root.querySelectorAll('.monitor-tile:not([data-off-page])').length===4&&lastPageTile.inert);
 adoptFullscreen(true);
 const single=current.root.querySelector<HTMLElement>('.monitor-tile')!,singleVideo=single.querySelector('video')!;
 const fullscreenButton=single.querySelector<HTMLButtonElement>('[aria-label="画面全屏"]')!;
 fullscreenButton.click();
 const bounds=single.getBoundingClientRect(),wall=current.root.getBoundingClientRect();
 check('single camera fills the fullscreen wall without changing native or DOM fullscreen',nativeFullscreen()&&document.fullscreenElement===null&&single.hasAttribute('data-wall-fullscreen')&&bounds.width===wall.width&&bounds.height===wall.height);
 fullscreenButton.click();
 check('leaving one camera with the button returns to the same fullscreen wall',nativeFullscreen()&&!single.hasAttribute('data-wall-fullscreen')&&single.querySelector('video')===singleVideo&&pageOpens.length===1);
 fullscreenButton.click();current.handleEscape();
 check('first Escape leaves single camera fullscreen without leaving wall fullscreen',nativeFullscreen()&&!single.hasAttribute('data-wall-fullscreen')&&
  getComputedStyle(titlebar).display==='none'&&pageOpens.length===1);
 fullscreenButton.click();adoptFullscreen(false);
 check('an external fullscreen exit clears the single-camera view and restores the grid',!single.hasAttribute('data-wall-fullscreen')&&pageButton(1).closest('nav')?.hidden===false);
 recording=true;await new Promise(resolve=>setTimeout(resolve,180));pageButton(1).click();
 check('page changes keep active recording sessions',pageButton(1).disabled&&pageOpens.length===1);
 recording=false;await new Promise(resolve=>setTimeout(resolve,180));pageButton(1).click();await wait();await wait();
 check('the last page reveals the already-connected camera without stopping the group',stopCount===0&&pageOpens.length===1&&lastPageTile.isConnected&&!lastPageTile.inert&&pageButton(1).disabled&&selectedMonitorMembers(many).length===5);
 current.close();await wait();localStorage.removeItem(presetKey);await checkPresets(MonitorWall);await checkMonitorReorder(MonitorWall);
 if(packets.length)await checkWarmPlayback(MonitorWall,packets);
 await checkAudio(MonitorWall);render();
 for(const h of catalog.data!.homes)h.excludedDeviceIds=h.devices.map(d=>d.did);render();check('all unselected disables monitor',root.querySelector<HTMLButtonElement>('[data-focus-key=monitor-mode]')!.disabled);
 view.category='application';render();click('app-start-home');const all=[...document.querySelectorAll<HTMLElement>('[role=option]')].find(n=>n.textContent==='全屋');check('startup includes all-household option',!!all);all!.click();await wait();await wait();check('startup target is explicit, without a virtual household ID',JSON.stringify(app.data!.settings.startupHome)===JSON.stringify({scope:'mock-account',allHomes:true}));
 document.documentElement.dataset.theme='dark';view.category='monitor';render();check('dark theme keeps flat all-home settings',root.querySelectorAll('.settings-monitor-device').length===3&&!root.querySelector('.settings-monitor-home-title'));
 catalog.setAccount('other-account');render();check('account change removes old metadata',!catalog.data&&root.querySelector<HTMLButtonElement>('[data-focus-key=monitor-mode]')!.disabled);
 return{complete:true,mockOnly:true,physicalDeviceWrites:0,checks};
}
(window as any).runMonitorChecks=async(packets:CameraEvent[]=[])=>{try{return await run(packets);}catch(error){return{complete:false,mockOnly:true,physicalDeviceWrites:0,checks,error:String(error)};}};

async function runDualCameraChecks(main:CameraEvent[],fixed:CameraEvent[]){
 const {MonitorWall}=await import('../src/ui/monitor-wall');
 const camera={...device('dual-fixture'),online:true,model:'chuangmi.camera.068ac1'};
 const caps={qualities:[{id:'sd',label:'流畅'}],listen:false,talk:false,ptz:false,playback:false,
  lenses:[{id:0,label:'云台镜头'},{id:10,label:'固定镜头'}]};
 const account='dual-fixture-account',homeId='dual-fixture-home',key=monitorPresetKey(account,homeId)!;
 const pending:CameraEvent[]=[];
 let opens=0,stops=0,retries=0;
 let wallError:CameraEvent['error'];
 const wall=new MonitorWall(()=>{},()=>{},{create:async()=>{opens++;return 'dual-device-fixture';},
  read:async()=>[{did:camera.did,revision:1,state:wallError?'error':'live',error:wallError,events:pending.splice(0,8),features:caps}],
  retry:async()=>{retries++;},stop:async()=>{stops++;}});
 const resolve=async(test:()=>unknown,message:string)=>{
  for(let attempt=0;attempt<500;attempt++){if(test())return;await wait();}
  throw Error(message);
 };
 const feed=(packets:CameraEvent[],revision:number)=>pending.push(...packets.map(packet=>({...packet,streamRevision:revision})));
 const unavailable=(revision:number)=>pending.push({state:'lens-unavailable',lensId:10,streamRevision:revision,
  error:{kind:'videoFrameTimeout',message:'模拟镜头读取失败。',retryable:true}});
 const sameConnection=()=>opens===1&&stops===0&&retries===0;
 const move=Object.getOwnPropertyDescriptor(Element.prototype,'moveBefore'),append=Element.prototype.append;
 try{
  localStorage.setItem(key,'4');
  root.replaceChildren(wall.root);
  wall.update({homeId,generation:1,devices:[camera]},[],undefined,account);
  await resolve(()=>wall.root.querySelector('.camera-secondary-viewport video'),'Dual camera detail was not created');
  const mainVideo=wall.root.querySelector<HTMLVideoElement>('.camera-video-viewport video')!;
  const fixedVideo=wall.root.querySelector<HTMLVideoElement>('.camera-secondary-viewport video')!;
  const view=fixedVideo.parentElement!;
  feed(main,0);
  await resolve(()=>mainVideo.currentTime>.1,'Primary preview did not start');
  const start=mainVideo.currentTime;
  unavailable(0);
  await resolve(()=>view.dataset.videoState==='error'&&mainVideo.currentTime>start+.05,'Missing fixed lens interrupted the primary');
  check('a missing first frame only shows a status on the fixed lens',sameConnection()&&
   !!view.querySelector('.camera-state:not([hidden])')&&!wall.root.querySelector('.camera-video-overlay:not([hidden])'));
  feed(fixed,1);
  await resolve(()=>view.dataset.videoState==='playing'&&fixedVideo.currentTime>.1,'Fixed lens did not recover from its keyframe');
  unavailable(1);
  await resolve(()=>view.dataset.videoState==='error','Second interruption was not scoped to the fixed lens');
  feed(fixed.slice(0,2),2);
  await resolve(()=>!pending.length,'The fixture did not deliver the next lens revision');
  check('the next automatic rebuild stays capped despite a newer stream revision',view.dataset.videoState==='error'&&sameConnection());
  view.querySelector<HTMLButtonElement>('.camera-retry')!.click();
  feed(fixed,3);
  await resolve(()=>view.dataset.videoState==='playing'&&fixedVideo.currentTime>.1,'Manual repair did not rearm the fixed lens');
  check('manual repair keeps both original video nodes and the scoped session',sameConnection()&&
   fixedVideo===view.querySelector('video')&&mainVideo===wall.root.querySelector('.camera-video-viewport video'));

  let legacyMoves=0;
  Object.defineProperty(Element.prototype,'moveBefore',{configurable:true,value:undefined});
  Element.prototype.append=function(...nodes){
   const moved=nodes.includes(view)&&this.matches('.camera-lens-deck,.monitor-secondary-tile');
   const result=append.apply(this,nodes);
   // Model the pause on browsers that coalesce detach and reinsert.
   if(moved){legacyMoves++;fixedVideo.pause();}
   return result;
  };
  const advancing=async(message:string)=>{
   const time=fixedVideo.currentTime;
   await resolve(()=>!fixedVideo.paused&&fixedVideo.currentTime>time+.05,message);
  };
  wall.setSplitLenses(true);
  await resolve(()=>legacyMoves===1&&view.parentElement?.matches('.monitor-secondary-tile'),'Fixed lens did not move into the grid');
  await advancing('System video stayed paused after the legacy move into the grid');
  check('legacy DOM moves play the same system video in its split tile',sameConnection());
  wall.root.dispatchEvent(new KeyboardEvent('keydown',{key:'F10',shiftKey:true,bubbles:true}));
  wall.root.querySelector<HTMLButtonElement>('.monitor-split-menu button[value="1"]')!.click();
  wall.root.querySelectorAll<HTMLButtonElement>('.monitor-page-button')[1].click();
  await resolve(()=>wall.root.querySelector('.monitor-tile[data-lens-id="0"]')?.hasAttribute('data-off-page')&&
   !view.parentElement?.hasAttribute('data-off-page'),'The fixed lens did not appear alone on its own page');
  await advancing('The only visible lens stopped playing after paging');
  check('a page with only the fixed lens keeps the shared media session playing',sameConnection());
  wall.setSplitLenses(false);
  await resolve(()=>legacyMoves===2&&view.parentElement?.matches('.camera-lens-deck'),'Fixed lens did not return to PiP');
  await advancing('System video stayed paused after the legacy move into PiP');
  check('legacy DOM moves resume the original video in PiP',sameConnection()&&view.querySelector('video')===fixedVideo);

  const retryWithShortDeadline=(button:HTMLButtonElement,deadline:number)=>{
   const setTimeout=window.setTimeout;
   let armed=false;
   try{
    window.setTimeout=(callback,delay,...args)=>{
     if(!armed&&delay===deadline){armed=true;return setTimeout(callback,180,...args);}
     return setTimeout(callback,delay,...args);
    };
    button.click();
   }finally{window.setTimeout=setTimeout;}
   return armed;
  };
  unavailable(3);
  await resolve(()=>view.dataset.videoState==='error','Fixed lens did not expose its manual retry');
  const fixedRetry=view.querySelector<HTMLButtonElement>('.camera-retry')!;
  const secondaryArmed=retryWithShortDeadline(fixedRetry,15000);
  await resolve(()=>view.dataset.videoState==='error'&&!fixedRetry.hidden,'Fixed lens retry did not time out into a retryable error');
  feed(fixed.slice(0,2),4);
  await resolve(()=>!pending.length,'Late fixed frame was not delivered');
  check('secondary retry deadline keeps the button and locks late frames without stopping the primary',
   secondaryArmed&&view.dataset.videoState==='error'&&!fixedRetry.hidden&&!mainVideo.paused&&sameConnection());
  fixedRetry.click();
  feed(fixed,5);
  await resolve(()=>view.dataset.videoState==='playing'&&fixedVideo.currentTime>.1,'Fixed lens could not be retried again');

  pending.push({state:'lens-unavailable',lensId:0,streamRevision:0,
   error:{kind:'cloud',message:'fixture-secret',retryable:true,cameraDiagnostic:{stage:'power',businessCode:-6}}});
  const primaryStage=mainVideo.closest<HTMLElement>('.device-stage')!;
  const primaryOverlay=primaryStage.querySelector('.camera-video-overlay')!;
  const primaryRetry=primaryOverlay.querySelector<HTMLButtonElement>('.camera-retry')!;
  await resolve(()=>primaryStage.dataset.videoState==='error','Primary lens did not expose its manual retry');
  check('detail displays the numeric diagnostic in the primary video status',
   primaryOverlay.querySelector('.camera-state')?.textContent==='摄像机休眠状态读取失败（代码 -6）。'&&!primaryRetry.hidden);
  const primaryArmed=retryWithShortDeadline(primaryRetry,25000);
  await resolve(()=>primaryStage.dataset.videoState==='error'&&!primaryRetry.hidden,'Primary lens retry did not time out into a retryable error');
  feed(main.slice(0,2),1);
  await resolve(()=>!pending.length,'Late primary frame was not delivered');
  check('primary retry deadline keeps the button and locks late frames without stopping the fixed lens',
   primaryArmed&&primaryStage.dataset.videoState==='error'&&!primaryRetry.hidden&&!fixedVideo.paused&&sameConnection());
  primaryRetry.click();
  feed(main,2);
  await resolve(()=>primaryStage.dataset.videoState==='playing'&&mainVideo.currentTime>.1,'Primary lens could not be retried again');
  check('both timed-out detail lenses can retry again in their existing session',sameConnection());

  wallError={kind:'videoCloudRejected',message:'fixture-secret',retryable:false,cameraDiagnostic:{stage:'negotiation',businessCode:-6}};
  await resolve(()=>wall.root.textContent?.includes('视频协商被拒绝（代码 -6）。'),'Monitor tile did not show the negotiation code');
  check('monitor status shows the negotiation code without raw error text',!wall.root.textContent?.includes('fixture-secret'));
  return {complete:true,mockOnly:true,physicalDeviceWrites:0,checks};
 }finally{
  Element.prototype.append=append;
  if(move)Object.defineProperty(Element.prototype,'moveBefore',move);
  else Reflect.deleteProperty(Element.prototype,'moveBefore');
  wall.close();localStorage.removeItem(key);
 }
}
(window as any).runDualCameraChecks=async(main:CameraEvent[],fixed:CameraEvent[])=>{
 try{return await runDualCameraChecks(main,fixed);}
 catch(error){return {complete:false,mockOnly:true,physicalDeviceWrites:0,checks,error:String(error)};}
};
