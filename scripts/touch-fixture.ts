import '../src/style.css';
import '../src/theme.css';
import '../src/ui/home-card.css';
import '../src/ui/home-scenes-page.css';
import '../src/ui/camera-toolbar-motion.css';
import '../src/ui/camera-card.css';
import {CameraFullscreenZoom} from '../src/ui/camera-fullscreen-zoom';
import {renderLightColor} from '../src/ui/light-color';
import '../src/ui/monitor-wall.css';
import '../src/camera-player.css';
import '../src/ui/vacuum-page.css';
import '../src/ui/input-modality';
import {mountDesktopFrame} from '../src/ui/desktop-frame';
import {bindScrollStrip} from '../src/ui/scroll-strip';
import {DeviceDrag} from '../src/ui/device-drag';
import {deviceCardView} from '../src/ui/device-card-view';
import {sizeDeviceGrid} from '../src/ui/device-grid';
import {cardSizeMenu} from '../src/ui/card-size-menu';
import {bindRangeInteraction} from '../src/ui-kit/controls/adjustment-surfaces';
import {MonitorReorder} from '../src/ui/monitor-reorder';
import {Tile} from '../src/ui/monitor-tile';
import {vacuumMap} from '../src/ui/vacuum-map';
import {VacuumMapViewport} from '../src/vacuum-map-view';
import {playbackTools} from '../src/ui/touch-taps';
import {encodePicture,redactCanvas} from '../src/ui/feedback-images';

const root=document.querySelector<HTMLElement>('#fixture')!;
const log={commands:0,edits:0,opens:0,menus:0,moves:0,max:0,sorts:0,roomMenus:0,roomSorts:0,
  toolClicks:0,full:0,split:0,preview:0,actions:0,changes:0,failures:[] as string[]};
const noop=async()=>{};
const bar=mountDesktopFrame({minimize:noop,close:noop,startDragging:async()=>{log.failures.push('unexpected native mouse drag');},
 moveContact:async point=>{if(point.phase==='end')log.moves++;},
 toggleMaximize:async()=>{log.max++;},isMaximized:async()=>false,onResized:async()=>()=>{}});
window.addEventListener('error',e=>log.failures.push(e.message));
window.addEventListener('unhandledrejection',e=>log.failures.push(String(e.reason)));
const style=document.createElement('style');
style.textContent=`
 #fixture{position:absolute;inset:48px 0 0;overflow:auto;padding:24px;height:auto;width:auto}
 #fixture .device-grid{display:grid;grid-template-columns:repeat(var(--grid-columns),minmax(0,1fr));gap:12px}
 .room-tabs{width:100%;min-height:54px}.room-tab{flex:0 0 130px}
 #fixture .monitor-grid{grid-template-columns:1fr 1fr;width:96%;height:380px}
 .vacuum-map{width:420px;height:360px;position:relative}
 .touch-test-control{position:absolute;left:12%;width:76%;bottom:14%;height:40px}
 .touch-test-control input{width:100%;height:36px}
 .camera-lens-deck.test-replay{width:90%;height:330px}
 .test-replay .camera-video-viewport{width:100%;height:100%;position:relative}
`;
document.head.append(style);
const device=(did:string)=>({did,online:true,name:'模拟设备'+did,roomId:'local',roomName:'房间',model:'example.camera.mock'});
let cleanup=()=>{};
function mount(){
 cleanup();root.replaceChildren();root.className='';root.scrollTop=0;cleanup=()=>{};
}
function home(){
 mount();root.className='home-screen';
 const chips=document.createElement('nav');chips.className='room-tabs';
 for(let i=0;i<22;i++){
  const tab=document.createElement('button');tab.className='room-tab';tab.textContent='房间 '+i;
  tab.dataset.roomId=String(i);tab.dataset.reorderable='true';tab.onclick=()=>log.opens++;
  chips.append(tab);
 }
 root.append(chips);
 bindScrollStrip(chips,{save:()=>log.roomSorts++,menu:()=>log.roomMenus++,ended:()=>{}});
 const grid=document.createElement('div');grid.className='device-grid';root.append(grid);
 const drag=new DeviceDrag({begin:()=>{root.classList.add('is-arranging');return true;},
  preview:()=>{log.sorts++;},ended:()=>{},arranging:()=>root.classList.contains('is-arranging')});
 cleanup=()=>drag.cancel();
 const ids:string[]=[];
 for(let i=0;i<60;i++){
  const id=String(i);ids.push(id);
  const card=deviceCardView({device:device(id),shortcut:{did:id,kind:'power',visible:true,enabled:true,selected:false},
   pending:false,artwork:document.createElement('span'),caption:'模拟',selected:false,open:()=>log.opens++,activate:()=>log.commands++});
  card.dataset.cardSize=i===0?'large':'medium';card.id='test-'+i;
  if(!i){
   const control=document.createElement('div');control.className='card-control touch-test-control';
   const slider=document.createElement('input');slider.type='range';slider.value='0';
   control.append(slider);card.append(control);
   for(const type of ['click','pointerdown','pointerup'])control.addEventListener(type,e=>e.stopPropagation());
   bindRangeInteraction(slider,control,{preview:()=>log.preview=slider.valueAsNumber,commit:()=>log.changes++});
  }
  drag.bind(card,id,i===2,()=>{
   log.menus++;
   const menu=document.createElement('div');menu.className='device-context-menu';
   menu.append(cardSizeMenu('medium',()=>{}));root.append(menu);
  });
  grid.append(card);
 }
 sizeDeviceGrid(grid,ids);
}
async function preview(){
 home();
 const host=document.createElement('section');host.className='camera-card-preview';
 const surface=document.createElement('div');surface.className='camera-card-video';
 const video=document.createElement('video');
 Object.defineProperties(video,{readyState:{value:3},videoWidth:{value:1280},videoHeight:{value:720}});
 surface.append(video);host.append(surface);root.querySelector('#test-0')!.append(host);
 const zoom=new CameraFullscreenZoom(host,()=>document.fullscreenElement===host?video:undefined);
 const previous=cleanup;
 cleanup=()=>{zoom.close();previous();};
 await host.requestFullscreen();
 zoom.sync();
}
function lights(){
 mount();
 const temperature={siid:2,piid:2,name:'color-temperature',format:'uint32',unit:'kelvin',
  value:4000,valueRange:[2700,6500,100],access:['read','write']};
 const property={...temperature,name:'color',piid:3,unit:'rgb',value:0xff00,valueRange:[0,0xffffff,1]};
 const env={device:device('test'),busy:false,write:()=>log.edits++,error:(e:unknown)=>log.failures.push(String(e))};
 const preview=(_:unknown,value:number)=>log.preview=value;
 const group=document.createElement('div');group.style.width='420px';
 group.append(renderLightColor({temperature,preview},env),renderLightColor({property,preview},env));
 root.append(group);
}
function scenes(){
 mount();root.className='home-screen';
 const host=document.createElement('section');host.className='scene-shortcuts';root.append(host);
 const card=document.createElement('article');card.className='scene-task';host.append(card);
 const button=document.createElement('button');button.className='scene-task-open';button.textContent='模拟场景';
 card.append(button);card.onclick=()=>log.commands++;
 card.oncontextmenu=()=>{log.menus++;};
 const drag=new DeviceDrag({begin:()=>false,preview:()=>log.sorts++,ended:()=>{}},
  {grid:'.scene-shortcuts',card:'.scene-task',id:'sceneId'});
 drag.bind(card,'task',true,()=>log.menus++);
 cleanup=()=>drag.cancel();
}
function wall(){
 mount();root.className='monitor-wall';
 const grid=document.createElement('div');grid.className='monitor-grid';root.append(grid);
 const tiles=['first','second'].map(id=>{
  const tile=new Tile(device(id),()=>{},()=>{},{
   open:()=>log.opens++,split:()=>log.split++,
   fullscreenInWall:view=>{log.full++;tile.setWallFullscreen(view,true);return true;},
   screenshot:async()=>null,command:async()=>{log.actions++;return {};}
  });
  const view=tile.root;view.dataset.monitorOrderId=id;grid.append(view);
  Object.defineProperties(tile.page.video,{readyState:{value:3},videoWidth:{value:1280},videoHeight:{value:720}});
  view.querySelector('.monitor-state')?.setAttribute('hidden','');
  for(const button of view.querySelectorAll<HTMLButtonElement>('.monitor-tile-tools button')){
   button.disabled=false;
   button.addEventListener('click',e=>{log.toolClicks++;e.stopImmediatePropagation();},{capture:true});
  }
  return tile;
 });
 const reorder=new MonitorReorder(grid,{ids:()=>['first','second'],nodes:id=>[tiles[id==='first'?0:1].root],
  canStart:()=>!grid.querySelector('[data-wall-fullscreen]'),ignore:'button,.monitor-tile-tools,.monitor-quality-menu,.camera-lens-swap',commit:()=>{log.sorts++;},ended:()=>{}});
 cleanup=()=>{reorder.cancel();tiles.forEach(t=>t.dispose());};
}
function waitingLens(){
 mount();root.className='monitor-wall';
 const grid=document.createElement('div');grid.className='monitor-grid';root.append(grid);
 const tile=new Tile({...device('dual'),model:'chuangmi.camera.068ac1',cameraProfileEligible:true},()=>{},()=>{},{
  open:()=>log.opens++,
  fullscreenInWall:view=>{tile.setWallFullscreen(view,!view.hasAttribute('data-wall-fullscreen'));return true;},
  screenshot:async()=>null,command:async()=>{log.actions++;return {};}
 });
 grid.append(tile.root);tile.setSplitLenses(true);
 cleanup=()=>tile.dispose();
}
function map(){
 mount();root.append(vacuumMap({width:2,height:2,cells:'AQEBAQ==',rooms:[],path:[],rotation:0},new VacuumMapViewport(),()=>{}));
}
async function replay(){
 mount();
 root.innerHTML='<div data-camera-view="playback" data-video-mode="playback" data-video-state="playing"><div class="camera-lens-deck test-replay"><div class="camera-video-viewport"><button class="camera-replay-pause">暂停</button></div></div></div>';
 const deck=root.querySelector<HTMLElement>('.test-replay')!;
 const controls=playbackTools(deck,()=>true);cleanup=()=>controls.clear();
 const source=document.createElement('canvas');source.width=300;source.height=180;
 const edit=await redactCanvas(encodePicture(source));root.append(edit.canvas);edit.canvas.style.touchAction='none';
 Object.assign(window,{edited:edit.edited});
}
bar.dataset.testFrame='';
home();
Object.assign(window,{touchFixture:{home,preview,lights,scenes,wall,waitingLens,map,replay,log}});
