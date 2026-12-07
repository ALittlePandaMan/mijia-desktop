// Runs package UI with simulated telemetry and writes in an isolated browser.
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import {pages,delay} from './perf/cdp.mjs';

const [browser,output,flyPath,updatedPath,mchosePath]=process.argv.slice(2);
if(!mchosePath)throw Error('Expected browser, output directory and three plugin ZIP paths.');
fs.mkdirSync(output,{recursive:true});
const wrapper=fs.readFileSync(new URL('../src-tauri/src/plugins/detail_view/wrapper.js',import.meta.url),'utf8');
const origin='https://mijia-detail.invalid';
function load(zip){
 const map=JSON.parse(execFileSync('python',['-c',
  'import sys,json,zipfile,base64; z=zipfile.ZipFile(sys.argv[1]);print(json.dumps({n:base64.b64encode(z.read(n)).decode() for n in z.namelist()}))',zip],
  {encoding:'utf8',maxBuffer:16*1024*1024}));
 return {map,manifest:JSON.parse(Buffer.from(map['manifest.json'],'base64')),zip};
}
function fixture(pkg,modelId,theme,overrides={}){
 const model=pkg.manifest.devices.find(d=>d.id===modelId),view=pkg.manifest.extensions.views[modelId];
 const sample={connection:view.online,variant:'标准版','cpu-temperature':48,'gpu-temperature':53,'actual-rpm':2100,
  'target-rpm':2400,'supply-voltage':'9 V','supply-cap':3300,'cooling-mode':1,'thermal-mode':2,
  'rgb-enabled':true,'rgb-effect':1,'rgb-colors':['#0088ff','#332211'],dpi:1600,'dpi-stage':3,'dpi-stage-count':6,
  'polling-rate':1000,battery:81,'lighting-mode':1,'backlight-brightness':100,'lighting-speed':3,
  'dpi-stage-1':400,'dpi-stage-2':800,'dpi-stage-3':1600,'dpi-stage-4':3200,'dpi-stage-5':6400,'dpi-stage-6':26000,...overrides};
 return {type:'state',theme,name:model.name,deviceType:model.deviceType,connection:model.connection,online:true,ready:true,
  artwork:view.image?'../'+view.image:undefined,battery:view.battery,layout:view.sections,stages:view.stages,tasks:{},
  controls:Object.fromEntries(model.controls.map(c=>{
   const value=sample[c.id]??(c.kind==='switch'?false:c.kind==='curve'?c.curve.x.map((_,i)=>c.curve.y.min+i*c.curve.y.step):
    c.kind==='range'?c.ranges[0].min:c.kind==='enum'?c.options[0].value:c.kind==='color'?'#558eff':c.kind==='palette'?['#558eff']:undefined);
   return [c.id,{...c,choices:c.options,options:c.options?.map(e=>e.value),
    maximum:c.curve?.maximumControl?sample[c.curve.maximumControl]:undefined,
    displayed:value,confirmed:value,blocked:c.kind==='reading'}];
  }))};
}
const fly=load(flyPath),updated=load(updatedPath),mchose=load(mchosePath);
assert.equal(updated.map['adapter.wasm'],fly.map['adapter.wasm']);
assert.deepEqual(Object.keys(fly.map).filter(n=>fly.map[n]!==updated.map[n]).sort(),['detail/style.css','manifest.json']);
const reservation=net.createServer();
await new Promise(resolve=>reservation.listen(0,'127.0.0.1',resolve));
const port=reservation.address().port;
await new Promise(resolve=>reservation.close(resolve));
const profile=fs.mkdtempSync(path.join(os.tmpdir(),'mijia-detail-browser-'));
const child=spawn(browser,['--headless=new','--disable-background-networking','--disable-extensions',
 '--no-first-run','--host-resolver-rules=MAP * ~NOTFOUND','--disable-site-isolation-trials',
 '--remote-debugging-port='+port,'--user-data-dir='+profile,'about:blank'],
 {windowsHide:true,stdio:'ignore'});
const ended=new Promise(resolve=>child.once('exit',resolve));
let socket;
try{
 let target;
 for(let i=0;i<60&&!target;i++){try{target=(await pages(port))[0];}catch{}if(!target)await delay(150);}
 assert(target);
 const pending=new Map(),contexts=new Map();let sequence=0,current,root;
 const requests=[],events=[],served=[];
 socket=new WebSocket(target.webSocketDebuggerUrl);
 await new Promise((resolve,reject)=>{socket.onopen=resolve;socket.onerror=reject;});
 const call=(method,params={})=>new Promise((resolve,reject)=>{
  const id=++sequence;
  const timeout=setTimeout(()=>{pending.delete(id);reject(Error(method+' timed out'));},10000);
  pending.set(id,{resolve,reject,timeout});socket.send(JSON.stringify({id,method,params}));
 });
 const resourceTypes={html:'text/html; charset=utf-8',css:'text/css',js:'text/javascript',webp:'image/webp',png:'image/png'};
 socket.addEventListener('message',event=>{
  const message=JSON.parse(event.data);
  if(message.id){
   const item=pending.get(message.id);
   if(item){pending.delete(message.id);clearTimeout(item.timeout);if(message.error)item.reject(Error(message.error.message));else item.resolve(message.result);}
  }
  if(message.method==='Runtime.executionContextCreated')contexts.set(message.params.context.id,message.params.context.auxData);
  if(message.method==='Runtime.executionContextDestroyed')contexts.delete(message.params.executionContextId);
  if(message.method==='Runtime.executionContextsCleared')contexts.clear();
  if(message.method==='Runtime.exceptionThrown'||message.method==='Log.entryAdded')events.push(message.params);
  if(message.method==='Fetch.requestPaused')void (async()=>{
   const {requestId,request}=message.params;
   served.push(request.url);
   const wrapperUrl=root+'/host/', pageUrl=root+'/page/';
   let body,mime,csp;
   if(request.url===wrapperUrl){
    body=Buffer.from('<!doctype html><meta charset=utf-8><title>Offline fixture</title><link rel=stylesheet href=wrapper.css><iframe title="Plugin" sandbox=allow-scripts data-entry="'+pageUrl+'detail/index.html"></iframe><script src=wrapper.js></script>').toString('base64');
    mime=resourceTypes.html;
    csp="default-src 'none'; script-src "+wrapperUrl+"; style-src "+wrapperUrl+"; frame-src "+pageUrl;
   }else if(request.url===wrapperUrl+'wrapper.js'){
    const shim="globalThis.mockMessages=[];const mockChannel=new EventTarget();mockChannel.postMessage=data=>mockMessages.push(data);globalThis.mockState=data=>mockChannel.dispatchEvent(new MessageEvent('message',{data}));Object.defineProperty(window.chrome??=(Object.create(null)),'webview',{value:mockChannel});";
    body=Buffer.from(shim+wrapper).toString('base64');mime=resourceTypes.js;
   }else if(request.url===wrapperUrl+'wrapper.css'){
    body=Buffer.from('html,body,iframe{border:0;margin:0;display:block;width:100%;height:100%;overflow:hidden}').toString('base64');mime=resourceTypes.css;
   }else if(request.url.startsWith(pageUrl)){
    const file=request.url.slice(pageUrl.length);
    if(current.files.includes(file)){
     body=current.map[file];mime=resourceTypes[file.split('.').at(-1)];
     csp="default-src 'none'; script-src "+pageUrl+"; style-src "+pageUrl+"; img-src "+pageUrl+"; connect-src 'none'; frame-src 'none'; webrtc 'block'; base-uri 'none'; sandbox allow-scripts";
    }
   }
   if(!body)requests.push(request.url);
   await call('Fetch.fulfillRequest',{requestId,responseCode:body?200:403,body:body??'',
    responseHeaders:[{name:'Content-Type',value:mime??'text/plain'},{name:'Content-Security-Policy',value:csp??"default-src 'none'"},
     {name:'Cache-Control',value:'no-store'},{name:'Access-Control-Allow-Origin',value:'null'}]});
  })().catch(error=>{process.exitCode=1;console.error(error);});
 });
 await call('Page.enable');await call('Runtime.enable');await call('Log.enable');await call('Fetch.enable',{patterns:[{urlPattern:'*'}]});
 async function evaluate(expression,contextId){
  const r=await call('Runtime.evaluate',{expression,contextId,awaitPromise:true,returnByValue:true});
  if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description??'Fixture evaluation failed');
  return r.result.value;
 }
 async function until(test){
  for(let i=0;i<75;i++){try{const value=await test();if(value)return value;}catch{}await delay(120);}
  throw Error('Offline detail did not reach its expected state. '+JSON.stringify({requests,served,events,
   frames:(await call('Page.getFrameTree')).frameTree}).slice(0,6400));
 }
 async function run(pkg,modelId,{theme='light',width=474,update={},label}){
  current={...pkg,files:pkg.manifest.extensions.views[modelId].detailPage.files};
  root=origin+'/'+label;
  await call('Emulation.setDeviceMetricsOverride',{width,height:780,deviceScaleFactor:1,mobile:false});
  await call('Page.navigate',{url:root+'/host/'});
  await until(()=>evaluate('globalThis.mockMessages?.some?.(m=>m.type==="ready")'));
  const tree=(await call('Page.getFrameTree')).frameTree;
  const id=tree.childFrames[0].frame.id;
  const context=await until(()=>[...contexts].find(([,v])=>v?.frameId===id&&v.isDefault)?.[0]);
  const evaluatePlugin=expr=>evaluate(expr,context);
  const state=fixture(pkg,modelId,theme,update);
  await evaluate('mockState('+JSON.stringify(state)+')');
  await until(()=>evaluatePlugin('document.querySelector("h1")?.textContent?.length'));
  assert.equal(await evaluatePlugin('document.documentElement.dataset.theme'),theme);
  assert.equal(await evaluatePlugin('document.documentElement.scrollWidth<=innerWidth'),true);
  assert.deepEqual(await evaluatePlugin(`(async()=>{let parentBlocked=false,storageBlocked=false,fetchBlocked=false;try{parent.document}catch{parentBlocked=true}try{localStorage}catch{storageBlocked=true}try{await fetch("https://blocked.invalid/fixture")}catch{fetchBlocked=true}return [parentBlocked,storageBlocked,fetchBlocked,typeof window.__TAURI_INTERNALS__]})()`),
   [true,true,true,'undefined']);
  const swatch=await evaluatePlugin('document.querySelector(".swatch")?.getBoundingClientRect().width??0');
  const hero=await evaluatePlugin('document.querySelector(".status").innerText');
  const image=(await call('Page.captureScreenshot',{format:'png'})).data;
  fs.writeFileSync(path.join(output,label+'.png'),Buffer.from(image,'base64'));
  if(swatch){
   await evaluatePlugin('document.querySelector(".swatch").closest(".palette").scrollIntoView({block:"center"})');
   const palette=(await call('Page.captureScreenshot',{format:'png'})).data;
   fs.writeFileSync(path.join(output,label+'-palette.png'),Buffer.from(palette,'base64'));
  }
  return {swatch,hero,evaluatePlugin,state};
 }
 const before=await run(fly,'bs2-pro',{label:'flydigi-0.2.13'});
 assert.equal(before.swatch,42);assert.match(before.hero,/48.*°C/s);assert.match(before.hero,/53.*°C/s);
 assert.equal(await before.evaluatePlugin('document.querySelectorAll(".curve-point").length>1'),true);
 await before.evaluatePlugin('document.querySelector(".swatch").value="#ff8844";document.querySelector(".swatch").dispatchEvent(new Event("change"))');
 await until(()=>evaluate('mockMessages.some(x=>x.type==="write"&&x.id==="rgb-colors"&&x.value[0]==="#ff8844")'));
 const after=await run(updated,'bs2-pro',{label:'flydigi-0.2.14'});
 assert.equal(after.swatch,50);
 await run(fly,'bs2-pro',{label:'flydigi-dark-narrow',theme:'dark',width:320,update:{variant:'EVA'}});
 assert.equal(await evaluate('mockMessages.filter(x=>x.type==="write").length'),0);
 for(const id of ['a5-pro-max-24g','g87-24g']){
  const evidence=await run(mchose,id,{label:id,theme:id.startsWith('g87')?'dark':'light',width:id.startsWith('g87')?320:474});
  assert.match(evidence.hero,/已连接/);assert.doesNotMatch(evidence.hero,/DPI|回报率/);
  assert.equal(await evidence.evaluatePlugin('document.querySelectorAll(".rate-bars").length>0'),true);
 }
 assert(!requests.some(url=>url.includes('blocked.invalid')));
 const report={offline:true,swatchPixels:[before.swatch,after.swatch],externalRequests:0,
  zipDigests:[fly,updated,mchose].map(p=>createHash('sha256').update(fs.readFileSync(p.zip)).digest('hex'))};
 fs.writeFileSync(path.join(output,'results.json'),JSON.stringify(report,null,2)+'\n');
 console.log(JSON.stringify(report));
}finally{
 socket?.close();child.kill();await Promise.race([ended,delay(2000)]);
 fs.rmSync(profile,{recursive:true,force:true,maxRetries:3});
}
