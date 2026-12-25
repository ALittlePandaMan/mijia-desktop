// Run via check-browser.mjs in a disposable, offline profile. Use Chromium's
// touch pipeline (including compositor scrolling), plus pen pointer events.
import {writeFile} from 'node:fs/promises';
import {pages,connect,delay,until} from './perf/cdp.mjs';

const target=(await pages(9444)).find(p=>p.id===process.env.MIJIA_FIXTURE_TARGET);
if(!target)throw Error('Run node scripts/check-browser.mjs with MIJIA_BROWSER_SCRIPTS=scripts/check-touch.mjs');
const c=await connect(target);
const checks=[];
let viewport='';
const ev=expr=>c.evaluate(expr);
const touch=async(type,...points)=>{
 await c.call('Input.dispatchTouchEvent',{type:'touch'+type,touchPoints:points.map(({x,y},id)=>({x,y,id:id+1}))});
 await delay(30);
};
const move=(p,x,y=0)=>({x:p.x+x,y:p.y+y});
const hit=(selector,x=.5,y=.5)=>ev(`(()=>{
 const node=document.querySelector(${JSON.stringify(selector)});
 if(!node)throw Error(${JSON.stringify(selector)});
 const b=node.getBoundingClientRect();
 if(!b.width||!b.height)throw Error('No size '+node.className);
 return {x:Math.round(b.x+b.width*${x}),y:Math.round(b.y+b.height*${y})};
})()`);
const tap=async(p,ms=0)=>{
 await touch('Start',p);
 if(ms)await delay(ms);
 await touch('End');
};
const twice=async p=>{await tap(p);await tap(p);};
const pen=async(type,p)=>ev(`document.elementFromPoint(${p.x},${p.y}).dispatchEvent(new PointerEvent('pointer${type}',{
 pointerId:91,pointerType:'pen',bubbles:true,cancelable:true,isPrimary:true,button:0,
 buttons:${type==='up'?0:1},clientX:${p.x},clientY:${p.y}
}))`);
async function check(name,expr){
 const passed=!!await ev(expr);
 checks.push({name:viewport+' '+name,passed});
 if(!passed)throw Error(name+' failed: '+expr);
}
async function pinch(p){
 const at=x=>move(p,x);
 await touch('Start',at(-40),at(40));
 await touch('Move',at(-90),at(90));
 await touch('End');
}
async function swipe(p,dx,dy,cancel=false,settle=0){
 await touch('Start',p);
 for(let i=1;i<=5;i++)await touch('Move',move(p,dx*i/5,dy*i/5));
 if(settle)await delay(settle);
 await touch(cancel?'Cancel':'End');
}
async function home(){
 await ev('touchFixture.home()');
 await delay(90);
 const card=await hit('#test-1',.4);
 // Stop the finger before release so inertia cannot bleed into the slider test.
 await swipe(card,3,-Math.min(card.y-55,130),false,220);
 await check('native card scroll','fixture.scrollTop>20&&!log.opens&&!log.menus&&!log.sorts');
 await ev('touchFixture.home()');
 await delay(100);
 await check('home starts at rest','fixture.scrollTop===0');
 const slider='.touch-test-control input';
 const start=await hit(slider,.1),end=await hit(slider,.9);
 await swipe(start,end.x-start.x,14);
 await check('slider exclusive single commit','log.changes===1&&log.preview>65&&!fixture.scrollTop&&!log.opens&&!log.sorts');
 await swipe(end,start.x-end.x,3,true);
 await check('cancel restores preview','log.changes===1&&log.preview>65&&!log.opens');
 const chip=await hit('.room-tab:nth-child(3)');
 await swipe(chip,-145,10);
 await check('room pan','document.querySelector(".room-tabs").scrollLeft>55&&!log.roomSorts&&!log.roomMenus&&!log.opens');
 await ev('touchFixture.home()');
 await delay(100);
 const tab=await hit('.room-tab:nth-child(2)');
 await tap(tab,350);
 await check('room stationary menu','log.roomMenus===1&&!log.roomSorts&&!log.opens');
 await touch('Start',tab);await delay(350);await touch('Move',move(tab,184,3));await touch('End');
 await check('room hold then sort','log.roomSorts===1&&log.roomMenus===1&&!log.opens');
 await tap(await hit('#test-1'),360);
 await check('hold opens size menu','log.menus===1&&!!document.querySelector(".device-context-menu")&&!log.opens&&!log.sorts');
 await ev('touchFixture.home()');
 const locked=await hit('#test-2');
 await pen('down',locked);await delay(340);await pen('up',locked);
 await check('locked pen hold','log.menus===2&&!log.sorts');
 await ev('touchFixture.home()');
 const from=await hit('#test-1'),to=await hit('#test-6');
 await touch('Start',from);await delay(350);await touch('Move',move(from,0,30));
 await touch('Move',to);await delay(100);
 await check('vertical held drag','!!document.querySelector(".device-drag-ghost")&&!fixture.scrollTop');
 await touch('End');await delay(380);
 await check('drop and cleanup','log.sorts>0&&!log.opens&&log.menus===2&&!document.querySelector(".device-drag-active,.device-drag-ghost,.device-drag-slot")');
 const drag=await hit('#test-1');
 await touch('Start',drag);await touch('Move',move(drag,45));
 await touch('Move',{x:drag.x,y:await ev('innerHeight-12')});await delay(140);
 await check('arranging auto-scroll follows pointer','fixture.scrollTop>0&&parseFloat(document.querySelector(".device-drag-ghost").style.translate.split(" ")[1])>50');
 await touch('Cancel');await delay(230);
 await check('arrange cancel cleanup','!document.querySelector(".device-drag-active,.device-drag-ghost,.device-drag-slot")');
}
async function lockedScene(){
 await ev('touchFixture.scenes()');
 const p=await hit('.scene-task-open');
 await touch('Start',p);
 await delay(325);
 await ev(`document.querySelector('.scene-task-open').dispatchEvent(new PointerEvent('contextmenu',{
  bubbles:true,button:2,pointerType:'touch',cancelable:true
 }))`);
 await check('no menu before release','log.menus===2&&!log.commands');
 await touch('End');
 await check('locked scene menu never runs scene','log.menus===3&&!log.commands');
}
async function preview(){
 const result=await c.call('Runtime.evaluate',{expression:'touchFixture.preview()',userGesture:true,awaitPromise:true});
 if(result.exceptionDetails)throw Error(result.exceptionDetails.exception?.description);
 await delay(110);
 const center=await hit('.camera-card-preview');
 await pinch(center);
 await check('home fullscreen pinch','!!document.querySelector(".camera-card-preview:fullscreen [data-camera-zoomed]")');
 await touch('Start',center);await delay(350);await touch('Move',move(center,60,36));await touch('End');
 await check('fullscreen pan never reorders home',
  'parseFloat(document.querySelector("[data-camera-zoomed]").style.getPropertyValue("--camera-pan-x"))>10&&!fixture.scrollTop&&!fixture.classList.contains("is-arranging")&&!log.opens&&log.menus===3');
 await ev('document.exitFullscreen()');
}
async function lights(){
 await ev('touchFixture.lights()');
 const slider=await hit('.light-temperature-slider',.25);
 await swipe(slider,130,2,true);
 await check('temperature cancellation restores readout','!log.edits&&log.preview===4000');
 await swipe(slider,140,4);
 await check('temperature commits once','log.edits===1&&log.preview>4000');
 const rgb=await hit('.light-color-plane');
 await swipe(rgb,85,25,true);
 await check('RGB cancel restores color','log.edits===1&&log.preview===0xff00');
 await swipe(rgb,-65,18);
 await check('RGB single commit','log.edits===2&&!document.querySelector("[data-interacting]")&&!fixture.scrollTop');
}
async function wall(){
 await ev('touchFixture.wall()');await delay(240);
 const p=await hit('.monitor-tile');
 const tools='document.querySelector(".monitor-tile-tools")';
 const visible='getComputedStyle('+tools+').visibility==="visible"';
 await tap(p);await delay(550);
 await check('touch tools shown',visible+'&&!!document.querySelector("[data-touch-tools]")');
 const b=await hit('.monitor-tile-tools button');
 await tap(await hit('.monitor-name'));
 await check('name opens detail','log.opens===1&&!log.full');
 await tap(p,340);
 await check('long press split','log.split===1&&!log.full');
 const to=await hit('.monitor-tile:nth-child(2)');
 await touch('Start',p);await delay(335);await touch('Move',to);
 await check('monitor held move starts drag','!!document.querySelector("[data-monitor-dragging]")');
 await touch('End');
 await check('monitor drop only sorts','log.sorts===2&&log.split===1&&log.opens===1&&!document.querySelector("[data-monitor-drag-item]")');
 await tap(p);await delay(560);await tap(p);await delay(560);
 await check('tap hides toolbar','!('+visible+')');
 await twice(b);
 await check('double tap over hidden tool enters clean fullscreen',
   'log.full===1&&log.toolClicks===0&&log.opens===1&&!document.querySelector("[data-tools-active]")&&!!document.querySelector("[data-touch-zoom]")');
 const center=await hit('[data-touch-zoom]');
 const style='document.querySelector("[data-touch-zoom]").style.getPropertyValue';
 await pinch(center);
 await check('fullscreen pinch','Number('+style+'("--camera-zoom"))>1.8');
 await swipe(center,70,0);
 await check('fullscreen pan','parseFloat('+style+'("--camera-pan-x"))>20');
 await twice(center);
 await check('fullscreen double reset','!document.querySelector("[data-camera-zoomed]")');
 await twice(center);
 await check('fullscreen double zoom','Number('+style+'("--camera-zoom"))===2&&!log.toolClicks');
 await pinch(center);await pinch(center);
 await check('video upper bound','Number('+style+'("--camera-zoom"))===6');
 await swipe(center,24,5,true);
 await pen('down',center);await pen('up',center);await pen('down',center);await pen('up',center);
 await check('pen double after cancellation','!document.querySelector("[data-camera-zoomed],[data-tools-active]")&&log.full===1');
}
async function waitingLens(){
 await ev('touchFixture.waitingLens()');
 const lens='.monitor-secondary-tile';
 await twice(await hit(lens));await delay(150);
 await check('waiting secondary lens enters fullscreen before media arrives',
  '!!document.querySelector(".monitor-secondary-tile[data-wall-fullscreen]:not(:has(video))")');
 await tap(await hit(lens));await delay(555);
 await tap(await hit(lens+' [aria-label="退出画面全屏"]'));
 await check('waiting secondary lens has a working touch exit','!document.querySelector("[data-wall-fullscreen]")');
}
async function mouseAndKeys(){
 // Switch back to mouse input immediately after a touchscreen gesture.
 await ev('touchFixture.wall()');await delay(200);
 const p=await hit('.monitor-tile');
 const mouse=(type,extra={})=>c.call('Input.dispatchMouseEvent',{type,...p,...extra});
 await mouse('mouseMoved');await delay(80);
 await check('mouse hover after touch','!!document.querySelector("[data-tools-active]")&&!document.documentElement.hasAttribute("data-direct-input")');
 for(const clickCount of [1,2]){
  await mouse('mousePressed',{button:'left',buttons:1,clickCount});
  await mouse('mouseReleased',{button:'left',buttons:0,clickCount});
 }
 await check('mouse double still opens detail','log.opens===2&&log.full===1');
 // Leave the monitor before unmount so the stationary pointer cannot
 // cause an incidental pointerenter on the next theme's monitor.
 await mouse('mouseMoved',{x:3,y:3});
 await ev('touchFixture.home()');
 const tab=await hit('.room-tab:nth-child(2)');
 await c.call('Input.dispatchMouseEvent',{type:'mouseWheel',...tab,deltaX:0,deltaY:125});
 await until(c,'document.querySelector(".room-tabs").scrollLeft>0',10);
 await ev(`document.querySelector('.room-tab:nth-child(2)').dispatchEvent(new KeyboardEvent('keydown',{bubbles:true,altKey:true,key:'ArrowRight'}))`);
 await check('wheel and Alt+Arrow room sorting','log.roomSorts===2&&document.querySelector(".room-tab:nth-child(3)").dataset.roomId==="1"');
}
async function mapAndReplay(){
 await ev('touchFixture.map()');
 const p=await hit('.vacuum-map');
 const map='document.querySelector(".vacuum-map")';
 await pinch(p);
 await check('map pinch',map+'.dataset.mapScale>1.7');
 await swipe(p,45,0);
 await check('map pan','parseFloat('+map+'.dataset.mapPan)>0.02');
 await twice(p);
 await check('map double reset',map+'.dataset.mapScale==="1"&&'+map+'.dataset.mapPan==="0,0"');
 // Release one finger at a time to exercise the handoff, including
 // devices reporting buttons=0 on a non-mouse pointermove.
 await ev(`(()=>{
   const map=document.querySelector('.vacuum-map');
   window.pairEvent=(type,id,x)=>map.dispatchEvent(new PointerEvent('pointer'+type,{
     bubbles:true,cancelable:true,pointerType:'touch',pointerId:id,isPrimary:id===71,
     button:0,clientX:x,clientY:${p.y}
   }));
   pairEvent('down',71,122);pairEvent('down',72,212);
   pairEvent('move',72,302);pairEvent('up',72,302);
   window.previousPan=parseFloat(map.dataset.mapPan);
   pairEvent('move',71,132);
 })()`);
 await check('two to one keeps anchor',map+'.dataset.mapScale==="2"&&Math.abs(parseFloat('+map+'.dataset.mapPan)-previousPan-10/'+map+'.getBoundingClientRect().width)<.001');
 await ev("pairEvent('cancel',71,132)");
 await swipe(p,24,0,true);
 await check('cancel releases map','!document.querySelector("[data-interacting]")');
 await ev('touchFixture.replay()');
 await tap(await hit('.test-replay',.25));await delay(240);
 await check('pause reachable','getComputedStyle(document.querySelector(".camera-replay-pause")).visibility==="visible"');
 await swipe(await hit('#fixture canvas'),50,30,true);
 await check('redaction cancelled','!edited()');
 await swipe(await hit('#fixture canvas'),50,30);
 await check('redaction committed','edited()');
}
try{
 await c.call('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:5});
 await c.call('Page.navigate',{url:'http://127.0.0.1:1421/scripts/touch-fixture.html'});
 await until(c,'!!window.touchFixture');
 for(const [width,height] of [[1280,800],[912,1368],[768,1024]]){
  await c.call('Emulation.setDeviceMetricsOverride',{width,height,mobile:false,deviceScaleFactor:1});
  for(const theme of ['light','dark']){
   viewport=width+'x'+height+' '+theme;
   await ev(`document.documentElement.dataset.theme='${theme}';window.log=touchFixture.log;
     for(const k in log)if(typeof log[k]==='number')log[k]=0;`);
   await home();await lockedScene();await preview();await lights();await wall();await waitingLens();await mouseAndKeys();await mapAndReplay();
   const title=await hit('.desktop-title-drag');
   await twice(title);
   await check('title double tap no drag','log.max===1&&log.moves===0');
   await swipe(title,52,0);
   await check('title movement only','log.max===1&&log.moves===1');
   await check('no runtime errors or commands','!log.failures.length&&!log.actions&&!log.commands');
  }
 }
}catch(error){
 console.error(viewport,checks.length,await ev(`[window.touchFixture?.log,document.querySelector('#fixture')?.scrollTop,...['#test-1','.room-tab','.monitor-tile','.monitor-name','.monitor-tile-tools','[data-touch-zoom]','.test-replay','.vacuum-map'].map(s=>{
  const n=document.querySelector(s);return n&&[s,n.getBoundingClientRect().toJSON(),n.dataset,getComputedStyle(n).touchAction,n.style.cssText];
 })]`));
 throw error;
}finally{
 await writeFile(process.argv[2],JSON.stringify({checks},null,2));
 c.close();
}
