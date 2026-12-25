// Exercise the production entry with an offline Tauri bridge and synthetic
// shared-buffer frames. No real login, transport, microphone or file writes.
import {pages,connect,until,delay} from './perf/cdp.mjs';
import fs from 'node:fs/promises';
const client=await connect((await pages(Number(process.env.FEEDBACK_CDP??9444)))[0]);
const checks=[];
const check=async(name,expression)=>{
 const passed=!!await client.evaluate(expression);
 checks.push({name,passed});
 if(!passed)throw Error(name);
};
function mock(){
 window.fixtureErrors=[];
 addEventListener('error',e=>fixtureErrors.push(e.message));
 addEventListener('unhandledrejection',e=>fixtureErrors.push(String(e.reason)));
 const bridge=new EventTarget();
 window.acks=0;
 const released=new WeakSet();
 bridge.releaseBuffer=b=>{if(released.has(b))fixtureErrors.push('duplicate release');released.add(b);};
 window.chrome??={};window.chrome.webview=bridge;
 window.isTauri=true;window.__MIJIA_CAMERA_FORCE_SOFTWARE__=true;
 window.dragPoints=[];window.actions=[];window.q=s=>document.querySelector(s);
 const leases=new Map(),events=[{state:'shared-live'},{state:'authenticated'},...[0,1].map(lensId=>({state:'media',codec:'hevc',lensId,keyframe:true,data:'RwE='}))];
 window.disconnect=()=>events.push({state:'error',error:{kind:'videoConnection',message:'mock-only',retryable:true}});
 window.failSegment=()=>events.push({state:'operation-error',error:{kind:'mediaSaveFailed',message:'mock-only',retryable:false},
  file:{id:'partial',kind:'recording',fileName:'partial.mp4'}});
 let next=1,pin=true,full=false;
 window.__TAURI_INTERNALS__={transformCallback:()=>next++,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
  if(cmd==='plugin:event|listen')return args.handler;
  if(cmd==='plugin:event|unlisten')return;
  if(cmd==='camera_mini_info')return {homeId:'fixture',generation:3,sessionId:'live',lensId:0,
    device:{did:'d',name:'客厅摄像机',model:'chuangmi.camera.046c04',online:true},
    features:{listen:true,talk:false,ptz:false,playback:false,qualities:[{id:'sd',label:'流畅'},{id:'hd',label:'高清'}],lenses:[{id:0,label:'主镜头'},{id:1,label:'副镜头'}]},
    quality:'sd',pinned:true,ready:false};
  if(cmd==='camera_mini_read')return events.splice(0);
  if(cmd==='camera_mini_retry'){
   actions.push('retry');
   events.push({state:'authenticated'},{state:'media',codec:'hevc',lensId:0,keyframe:true,data:'RwE='});
   return 'new-live';
  }
  if(cmd==='camera_mini_ready'){actions.push('ready');events.push({state:'live-owner'});return false;}
  if(cmd==='touch_window_move'){dragPoints.push(args.point);return;}
  if(cmd==='camera_mini_window'){
   actions.push(args.action);
   if(args.action==='pin')return pin=!pin;
   if(args.action==='fullscreen')return full=!full;
   return true;
  }
  if(cmd==='camera_mini_action'){
   const op=args.operation;
   actions.push(op.kind);
   return {state:op.kind==='record'?(op.enabled?'recording':'recorded'):op.kind==='listen'?(op.enabled?'listening':'muted'):'confirmed'};
  }
  if(cmd==='camera_mini_shot'){actions.push('shot');return null;}
  if(cmd==='camera_decode_open'){leases.set(args.id,{seq:0,ack:0});return;}
  if(cmd==='camera_decode_ack'){const l=leases.get(args.id);if(l){if(l.ack+1!==args.sequence)fixtureErrors.push('duplicate ACK');l.ack=args.sequence;acks++;}return;}
  if(cmd==='camera_decode_close'){leases.delete(args.id);return;}
  if(cmd==='camera_decode_feed'||cmd==='camera_decode_viewport')return;
  fixtureErrors.push(cmd);throw Error(cmd);
 }};
 window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
 setInterval(()=>{
  for(const [id,l]of leases){
   if(l.seq!==l.ack)continue;
   const bytes=new Uint8Array(320*180*4),sequence=++l.seq;
   for(let i=0;i<bytes.length;i+=4){bytes[i]=l.seq%180;bytes[i+1]=126;bytes[i+2]=172;bytes[i+3]=255;}
   const event=new Event('sharedbufferreceived');
   event.additionalData={kind:'mijia-software-media',id,sequence,frame:{kind:1,width:320,height:180,sourceWidth:640,sourceHeight:360,pts:sequence/15,duration:0,bytes:bytes.length,rate:0}};
   event.getBuffer=()=>bytes.buffer;bridge.dispatchEvent(event);
  }
 },66);
}
try{
 await client.call('Page.enable');
 await client.call('Page.addScriptToEvaluateOnNewDocument',{source:'('+mock.toString()+')()'});
 await client.call('Emulation.setDeviceMetricsOverride',{width:320,height:180,deviceScaleFactor:1.5,mobile:false});
 await client.call('Page.navigate',{url:'http://127.0.0.1:1421/camera-mini.html'});
 // Cold Vite transforms can outlast playback startup during a concurrent Rust build.
 // Start the frame deadline only after the production entry has mounted.
 await until(client,"!!document.querySelector('.mini-top')||window.fixtureErrors?.length||window.actions?.includes('close')");
 await until(client,"window.actions?.includes('ready')||window.fixtureErrors?.length",60);
 await delay(280);
 await client.evaluate("window.originalRAF=requestAnimationFrame;window.before=acks;window.requestAnimationFrame=()=>-1");
 await delay(970);
 await check('occluded live video releases frames without rAF',"acks>=before+2");
 await client.evaluate("window.before=acks;Object.defineProperty(document,'hidden',{configurable:true,value:true});document.dispatchEvent(new Event('visibilitychange'))");
 await delay(440);
 await check('hidden live buffers are acknowledged once without waiting for paint',"acks>=before+3&&!fixtureErrors.length");
 await client.evaluate("delete document.hidden;window.requestAnimationFrame=originalRAF;document.dispatchEvent(new Event('visibilitychange'))");
 await client.call('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:3});
 const touch=async(type,...xs)=>{
  await client.call('Input.dispatchTouchEvent',{type:'touch'+type,touchPoints:xs.map((x,i)=>({id:i+1,x,y:78}))});
  await delay(35);
 };
 const tap=async()=>{await touch('Start',80);await touch('End');};
 await touch('Start',65);await touch('Move',88);await touch('Move',120);await touch('Move',158);await touch('End');
 await delay(380);
 await check('direct drag follows touch through final release without a native mouse drag',
  "dragPoints[0]?.phase==='start'&&dragPoints.some(p=>p.phase==='move')&&dragPoints.at(-1).phase==='end'&&dragPoints.at(-1).x-dragPoints[0].x>80&&!q('[data-tools-active]')&&!actions.includes('drag')&&!actions.includes('fullscreen')");
 await touch('Start',80);await touch('Move',108);await touch('Start',108,140);await touch('End');
 await check('second contact cancels window drag',"dragPoints.at(-1).phase==='cancel'");
 await touch('Start',80);await touch('Move',112);await touch('Cancel');
 await check('pointercancel terminates only its own drag',"dragPoints.filter(p=>p.phase==='cancel').length===2");
 await tap();await tap();await delay(280);
 await check('double tap enters fullscreen without showing controls',"!!q('[data-wall-fullscreen]')&&!q('[data-tools-active]')");
 await touch('Start',80);await touch('Move',138);await touch('End');
 await check('fullscreen swiping never moves window',"dragPoints.filter(p=>p.phase==='start').length===3");
 await tap();await delay(550);
 await check('single tap reveals fullscreen exit',"!!q('[data-touch-tools]')");
 const exit=await client.evaluate(`(()=>{const r=q('[aria-label="退出画面全屏"]').getBoundingClientRect();
  return {x:r.left+r.width/2,y:r.top+r.height/2};})()`);
 await client.call('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[exit]});
 await client.call('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
 await delay(250);
 await check('touching the exit control leaves fullscreen without moving the mini',
  "!q('[data-wall-fullscreen]')&&actions.filter(a=>a==='fullscreen').length===2&&dragPoints.filter(p=>p.phase==='start').length===3");
 const pen=async(type,x)=>{
  await client.call('Input.dispatchMouseEvent',{type:'mouse'+type,pointerType:'pen',button:'left',buttons:type==='Released'?0:1,clickCount:1,x,y:68});
  await delay(45);
 };
 await pen('Pressed',72);await pen('Moved',100);await pen('Moved',142);await pen('Released',142);
 await check('pen tip drags after cancellation and fullscreen without a mouse move loop',
  "dragPoints.filter(p=>p.phase==='start').length===4&&dragPoints.at(-1).phase==='end'&&!actions.includes('drag')");
 await client.evaluate('document.activeElement.blur()');
 await client.call('Emulation.setTouchEmulationEnabled',{enabled:false});
 const hover=()=>client.call('Input.dispatchMouseEvent',{type:'mouseMoved',x:90,y:64});
 await hover();await delay(450);
 await check('first frame handoff once',"actions.filter(a=>a==='ready').length===1&&q('[data-playing=true]')");
 await check('320 x 180 controls clear resize edges',"[...document.querySelectorAll('.monitor-tile-tools button,.mini-top button')].length===8&&[...document.querySelectorAll('.monitor-tile-tools button,.mini-top button')].every(b=>{const r=b.getBoundingClientRect();return r.width>20&&r.left>=8&&r.right<=312&&r.bottom<=172&&b.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))})");
 const footer=`(()=>{
  const name=q('.monitor-tile-footer .monitor-name'),bar=q('.monitor-tile-footer .monitor-tile-tools');
  const n=name.getBoundingClientRect(),b=bar.getBoundingClientRect();
  return !q('.mini-top .mini-name')&&name.textContent.includes('客厅摄像机')&&getComputedStyle(name).opacity==='1'
   &&n.width>36&&n.left>=8&&n.left<=12&&n.right<b.left&&Math.abs(n.y+n.height/2-b.y-b.height/2)<1
   &&innerWidth-b.right>=8&&innerWidth-b.right<=12&&innerHeight-b.bottom>=8&&innerHeight-b.bottom<=12;
 })()`;
 await check('mini shares the monitor footer at 320 x 180',footer);
 await client.evaluate("q('.monitor-tile').setAttribute('data-touch-tools','')");
 await check('touch keeps name and controls on one row',footer);
 await client.evaluate("q('.monitor-tile').removeAttribute('data-touch-tools')");
 await client.call('Emulation.setDeviceMetricsOverride',{width:832,height:468,deviceScaleFactor:1,mobile:false});
 await delay(240);
 await check('wide mini aligns name left and tools right',footer);
 await client.call('Emulation.setDeviceMetricsOverride',{width:320,height:180,deviceScaleFactor:1.5,mobile:false});
 await delay(240);
 await client.evaluate("q('.mini-top button').click();q('.monitor-quality-button').click()");
 await delay(3400);
 await check('pin and quality menu stay visible',"q('.mini-top button').ariaPressed==='false'&&!q('.monitor-quality-menu').hidden&&Math.abs(q('.monitor-quality-menu').getBoundingClientRect().right-q('.monitor-tile-tools').getBoundingClientRect().right)<1&&getComputedStyle(q('.monitor-tile-tools')).visibility==='visible'");
 await client.evaluate("q('.monitor-quality-menu [data-quality=hd]').click();q('.camera-lens-swap').click()");
 await delay(250);
 await check('quality and camera lens switch',"actions.includes('quality')&&q('.monitor-name').textContent.includes('副镜头')");
 await client.evaluate("q('.monitor-tile-tools button:nth-child(2)').click()");
 await delay(150);
 await check('screenshot',"actions.includes('shot')");
 await client.evaluate("q('.monitor-tile-tools button:nth-child(3)').click()");
 await delay(3300);
 await check('recording keeps controls visible',"actions.includes('record')&&!q('.monitor-recording-mark').hidden&&getComputedStyle(q('.monitor-tile-tools')).visibility==='visible'");
 await client.evaluate("window.savedCount=0; q('.device-stage').addEventListener('camera-recording-saved',()=>savedCount++); failSegment()");
 await until(client,"q('.monitor-recording-mark').hidden&&!!q('button[data-recording=false]:enabled')",40);
 await check('a partial recording on a segment failure never emits a saved event or success toast',
  "savedCount===0&&![...document.querySelectorAll('.camera-media-toast')].some(node=>node.textContent.includes('录像已保存'))");
 await client.evaluate("q('.monitor-tile-tools button:nth-child(3)').click()");
 await until(client,"!q('.monitor-recording-mark').hidden",30);
 await client.evaluate("q('.monitor-tile-tools button:nth-child(3)').click()");
 await delay(160);
 await client.evaluate("q('.monitor-tile-tools button').click()");
 await delay(180);
 await check('fullscreen mode',"actions.includes('fullscreen')&&q('[data-wall-fullscreen]')");
 await client.evaluate("q('.monitor-tile-tools button').click();document.activeElement.blur()");
 await client.call('Input.dispatchMouseEvent',{type:'mouseMoved',x:160,y:68});
 await delay(3650);
 await check('idle auto hide',"getComputedStyle(q('.monitor-tile-tools')).visibility==='hidden'&&getComputedStyle(q('.mini-top')).opacity==='0'&&getComputedStyle(q('.monitor-name')).opacity==='0'");
 await hover();await delay(250);
 await client.evaluate("q('.monitor-tile-tools button:nth-child(4)').click()");
 await until(client,"actions.includes('listen')",30);
 await check('sound command on active viewer',"actions.includes('listen')");
 await client.evaluate("disconnect()");
 await until(client,"q('[data-state=error]')!==null",60);
 await client.evaluate("q('.mini-diagnostic').click()");
 await until(client,"!!q('.camera-diagnostic-dialog[open]')",40);
 await check('redacted diagnostic in mini, no automatic retry',`(()=>{const d=q('.camera-diagnostic-dialog[open]'),r=d.getBoundingClientRect();
  return d.contains(document.elementFromPoint(r.x+25,r.y+25))&&!d.textContent.includes('mock-only')&&!!JSON.parse(d.querySelector('pre').textContent)&&!actions.includes('retry')})()`);
 await client.evaluate("q('.camera-diagnostic-dialog header button').click()");
 await delay(100);
 await client.evaluate("q('.monitor-state button:not(.mini-diagnostic)').click()");
 await until(client,"!!q('[data-playing=true]')",60);
 await check('only explicit retry, no repeated transfer',"actions.filter(a=>a==='retry').length===1&&actions.filter(a=>a==='ready').length===1");
 await check('no unexpected IPC or errors','fixtureErrors.length===0');
} catch(error){
 console.error(await client.evaluate("({errors:window.fixtureErrors,actions:window.actions,body:document.body.innerText,html:document.querySelector('.monitor-tile')?.outerHTML.slice(0,550),buttons:[...document.querySelectorAll('.monitor-tile-tools button,.mini-top button')].map(b=>[b.ariaLabel,b.disabled,b.getBoundingClientRect().toJSON()])})"));
 throw error;
}finally{
 client.close();await fs.writeFile(process.argv[2],JSON.stringify({checks}));
}
