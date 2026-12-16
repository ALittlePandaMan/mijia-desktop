// Run only on an isolated CDP browser with a local Vite server.
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {pages,connect,until,delay} from './perf/cdp.mjs';
const client=await connect((await pages(Number(process.env.FEEDBACK_CDP??19466)))[0]);
const test=(expr)=>client.evaluate(expr);
const size=async(width,height=840)=>{await client.call('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:false});await delay(130);};
async function screen(name){
 if(!process.argv[2])return;
 const {data}=await client.call('Page.captureScreenshot',{format:'png'});
 await writeFile(process.argv[2]+'/'+name+'.png',Buffer.from(data,'base64'));
}
try{
 await client.call('Page.enable');await client.call('Runtime.enable');
 await size(1050);
 await client.call('Page.addScriptToEvaluateOnNewDocument',{source:"window.settingsPageErrors=[];addEventListener('error',e=>settingsPageErrors.push(e.message));addEventListener('unhandledrejection',e=>settingsPageErrors.push(String(e.reason)));"});
 await client.call('Page.navigate',{url:'http://127.0.0.1:1421/scripts/settings-style-fixture.html'});
 await until(client,'!!window.settingsFixture?.controller.data');
 await test(`(async()=>{
   settingsFixture.select('about');
   const {api}=await import('/src/api.ts'),{openDeviceFeedback}=await import('/src/ui/device-feedback.ts');
   window.sent=[];window.cancels=[];window.calls=[];
   api.previewFeedback=async(ctx,id)=>{calls.push(ctx);return {model:'test.power.mini',online:false,services:[]};};
   api.sendFeedback=async body=>{sent.push(body);if(sent.length===1)throw Error('offline');return 'AB12CD34EF56';};
   api.cancelFeedback=async id=>cancels.push(id);
   const devices=Array.from({length:9},(_,i)=>({did:'private-'+i,name:['米家 LED 射灯','小米米家智能摄像机','米家加湿器'][i%3],model:'test.power.mini',roomName:['客厅','卧室','共享设备'][i%3],roomId:String(i%3),online:!!i}));
   settingsFixture.controller.feedback=()=>{window.feedback=openDeviceFeedback({id:'fake-home',name:'我的家'},{homeId:'fake-home',generation:3,devices},()=>true,()=>{});};
   window.one=s=>document.querySelector(s);
   window.click=s=>one(s).click();
   window.type=(s,v)=>{const n=one(s);n.value=v;n.dispatchEvent(new Event('input'));};
   click('[data-focus-key=device-feedback]');
 })()`);
 await until(client,"document.querySelectorAll('.fb-device').length===9");
 const titleStyle=await test(`['.fb-header h2','.fb-picker > .fb-row > h3'].map(selector=>{
  const style=getComputedStyle(one(selector));
  return [style.fontSize,style.fontWeight,style.lineHeight];
 })`);
 assert.deepEqual(titleStyle[1],titleStyle[0],'The device list and dialog titles use the same typography');
 const geometry="(()=>{const r=one('.feedback-dialog').getBoundingClientRect();return [r.width,r.height,r.top]})()";
 assert.deepEqual(await test(geometry),[800,714,63]);
 await screen('choose');
 for(const [width,columns] of [[1920,4],[800,4],[799,3],[600,3],[599,2],[480,2],[375,2]]){
  await size(width);
  const layout=await test(`(()=>{
   const cards=Array.from(document.querySelectorAll('.fb-device'));
   const content=one('.fb-content');
   return [cards.filter(card=>card.offsetTop===cards[0].offsetTop).length,content.scrollWidth<=content.clientWidth];
  })()`);
  assert.deepEqual(layout,[columns,true],`Device grid at ${width}px`);
  if(width===599||width===600)await screen('choose-'+width);
 }
 await size(1050);
 const roomButton='.fb-picker .dropdown-select';
 const roomBackground=()=>test(`getComputedStyle(one('${roomButton}')).backgroundColor`);
 const restingBackground=await roomBackground();
 const roomPoint=await test(`(()=>{
  const r=one('${roomButton}').getBoundingClientRect();
  return {x:r.x+r.width/2,y:r.y+r.height/2};
 })()`);
 await client.call('Input.dispatchMouseEvent',{type:'mouseMoved',...roomPoint});
 assert.ok(await test(`one('${roomButton}').matches(':hover')`));
 await delay(180);
 assert.equal(await roomBackground(),restingBackground,'Hover keeps the room button background');
 await client.call('Input.dispatchMouseEvent',{type:'mousePressed',...roomPoint,button:'left',buttons:1,clickCount:1});
 await delay(180);
 assert.equal(await roomBackground(),restingBackground,'Pressing keeps the room button background');
 await client.call('Input.dispatchMouseEvent',{type:'mouseReleased',...roomPoint,button:'left',buttons:0,clickCount:1});
 await until(client,"!!one('.dropdown-popup')");
 await delay(180);
 assert.equal(await roomBackground(),restingBackground,'Opening keeps the room button background');
 await test("click('.dropdown-popup .dropdown-item:nth-child(2)')");
 assert.equal(await test("document.querySelectorAll('.fb-device').length"),3);
 await test("type('.fb-search input','未找到')");
 assert.equal(await test("one('.fb-empty').textContent"),'暂无匹配设备');
 await test("type('.fb-search input','test.power');click('.fb-device')");
 assert.equal(await test("one('.fb-footer .primary').disabled"),true);
 await test("one('.fb-description textarea').focus()");
 assert.deepEqual(await test("(()=>{const s=getComputedStyle(document.activeElement);return [s.boxShadow,s.borderBottomWidth]})()"),['none','0px']);
 const icons=await test(`Array.from(document.querySelectorAll('.fb-types .fb-disc svg[data-icon-source="mijia-original"]'),svg=>svg.dataset.iconName)`);
 assert.deepEqual(icons,['feedback:connection','feedback:function','feedback:missing','feedback:other']);
 await test(`Promise.all(Array.from(document.querySelectorAll('.fb-disc image'),node=>{
  const image=new Image();image.src=node.href.baseVal;return image.decode();
 }))`);
 const colors=`Array.from(document.querySelectorAll('.fb-types button'),button=>[
   getComputedStyle(button).color,getComputedStyle(button.querySelector('rect')).fill,
   getComputedStyle(button.querySelector('.fb-disc')).backgroundColor
 ])`;
 const normal=await test(colors);
 assert.equal(normal.length,4);
 for(const point of await test(`Array.from(document.querySelectorAll('.fb-disc'),disc=>{
  const r=disc.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};
 })`)){
  await client.call('Input.dispatchMouseEvent',{type:'mouseMoved',...point});
  assert.ok(await test("!!one('.fb-types button:hover')"));
  assert.deepEqual(await test(colors),normal);
 }
 await test("click('.fb-types button:nth-child(2)');type('.fb-description textarea','192.168.1.1')");
 await until(client,"getComputedStyle(one('.fb-types [aria-pressed=true]')).color==='rgb(85, 142, 255)'");
 assert.deepEqual((await test(colors))[1],['rgb(85, 142, 255)','rgb(255, 255, 255)','rgb(85, 142, 255)']);
 assert.equal(await test("one('.fb-footer .primary').disabled"),true);
 for(const code of ['-704002000','-704010000','-704030003','-704030013','-704042011','-704083036','-704220043']){
  assert.equal(await test("type('textarea','设备读取失败（代码 "+code+"）。');one('.fb-footer .primary').disabled"),false,code);
 }
 for(const value of ['13800138000','１３８００１３８０００','-7040830361','-704083035','-704083036 13800138000',
  'token=-704083036','DID：-704083036','192.168.1.1 -704083036','cam_aabbccddeeff','cam_aa_bb_cc_dd_ee_ff','aabb.ccdd.eeff']){
  assert.equal(await test("type('textarea',"+JSON.stringify(value)+");one('.fb-footer .primary').disabled"),true,value);
 }
 await test(`(async()=>{
  type('.fb-description textarea','灯具调到最低亮度时，读数未同步。');
  const c=document.createElement('canvas');c.width=100;c.height=60;
  const ctx=c.getContext('2d');ctx.fillStyle='#6496ed';ctx.fillRect(0,0,100,60);
  const blob=await new Promise(r=>c.toBlob(r));
  const clipboardData=new DataTransfer();clipboardData.items.add(new File([blob],'private-name.png',{type:'image/png'}));
  clipboardData.items.add(new File([blob],'private-second.png',{type:'image/png'}));
  one('textarea').dispatchEvent(new ClipboardEvent('paste',{clipboardData,bubbles:true}));
 })()`);
 await until(client,"document.querySelectorAll('.fb-images img').length===2&&!one('.fb-footer .primary').disabled");
 // Identical screenshots make an index or data-only guard insufficient.
 await test(`(()=>{
  const decode=HTMLImageElement.prototype.decode;
  const gate=new Promise(resolve=>window.releaseImage=resolve);
  HTMLImageElement.prototype.decode=function(){return window.pendingImage=Promise.all([decode.call(this),gate]);};
  try{click('.fb-images button');}finally{HTMLImageElement.prototype.decode=decode;}
 })()`);
 assert.ok(await test("!!pendingImage&&one('.fb-footer .primary').disabled"));
 await test("click('[aria-label=\"删除截图 1\"]');releaseImage();pendingImage.then(()=>true)");
 assert.ok(await test("!one('.fb-editor')&&document.querySelectorAll('.fb-images img').length===1&&!one('.fb-footer .primary').disabled"));
 await screen('edit');
 await test("click('.fb-images button')");
 await until(client,"!!one('.fb-editor canvas')");
 const rect=await test("one('.fb-editor canvas').getBoundingClientRect().toJSON()");
 for(const [type,n] of [['mousePressed',4],['mouseMoved',35],['mouseReleased',35]]){
  await client.call('Input.dispatchMouseEvent',{type,x:rect.x+n,y:rect.y+n,button:'left',buttons:type==='mouseReleased'?0:1,clickCount:1});
 }
 assert.equal(await test("one('.fb-editor canvas').getContext('2d').getImageData(15,15,1,1).data[0]"),22);
 await test("click('.fb-footer .primary');click('.fb-header button');click('.fb-device')");
 assert.ok(await test("one('textarea').value.includes('亮度')&&one('.fb-images img')!==null"));
 await test("window.draftText=one('.fb-description textarea');click('.fb-footer .primary')");
 await until(client,"!!one('.fb-confirm[open]')");
 assert.deepEqual(await test("Array.from(document.querySelectorAll('.fb-confirm button'),b=>b.textContent)"),['取消','确认反馈']);
 assert.ok(await test("!one('.feedback-dialog :is(pre,details)')&&!one('.fb-confirm').textContent.includes('亮度')&&document.activeElement===one('.fb-confirm button')"));
 await screen('confirm');
 await test("click('.fb-confirm button')");
 assert.ok(await test("!one('.fb-confirm')&&document.activeElement===one('.fb-footer .primary')&&draftText===one('.fb-description textarea')&&one('.fb-images img')!==null"));
 assert.ok(await test("sent.length===0&&calls.length===0"));
 await size(600);
 assert.deepEqual(await test(geometry),[552,714,63]);
 await size(599,650);
 assert.deepEqual(await test(geometry),[599,650,0]);
 await test("document.documentElement.dataset.theme='dark';document.documentElement.style.setProperty('--desktop-title-height','40px')");
 await size(480,480);
 assert.deepEqual(await test(geometry),[480,440,40]);
 await screen('narrow');
 assert.ok(await test("one('.fb-footer button').offsetHeight>=48&&one('.fb-content').scrollHeight>one('.fb-content').clientHeight"));
 await test("one('.fb-content').scrollTop=100;window.beforeConfirm=one('.fb-content').scrollTop;click('.fb-footer .primary')");
 await until(client,"!!one('.fb-confirm[open]')");
 await screen('confirm-narrow');
 await client.call('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
 await until(client,"!one('.fb-confirm')");
 assert.ok(await test("sent.length===0&&calls.length===0&&draftText===one('.fb-description textarea')&&one('.fb-content').scrollTop===beforeConfirm"));
 await test("click('.fb-footer .primary')");
 await until(client,"!!one('.fb-confirm[open]')");
 await test("click('.fb-confirm .primary');click('.fb-confirm .primary')");
 await until(client,"one('.fb-confirm .fb-error').textContent.includes('失败')");
 assert.ok(await test("!one('.camera-media-toast')&&sent.length===1&&calls.length===1&&calls[0].did==='private-0'&&!one('.fb-confirm').textContent.includes('test.power.mini')"));
 await test(`click('.fb-confirm button');click('.fb-header button');click('.fb-device');
  click('.fb-types [aria-pressed=true]');type('textarea','  '+one('textarea').value+'  ');click('.fb-images button')`);
 await until(client,"!!one('.fb-editor canvas')");
 await test("click('.fb-footer .primary');click('.fb-footer .primary')");
 await until(client,"!!one('.fb-confirm[open]')");
 assert.ok(await test("cancels.length===0"));
 await test("click('.fb-confirm .primary')");
 await until(client,"one('body > .camera-media-toast[role=status]')?.textContent==='反馈已提交'");
 assert.ok(await test("document.querySelectorAll('.camera-media-toast').length===1&&!one('#app').inert&&!one('.feedback-dialog')"));
 await until(client,"getComputedStyle(one('.camera-media-toast')).opacity==='1'");
 await screen('success-toast');
 assert.ok(await test("!one('.fb-confirm')&&calls.length===1&&sent.length===2&&sent[0].requestId===sent[1].requestId&&sent[0].images[0].startsWith('/9j/')&&!JSON.stringify(sent).includes('private-')"));
 assert.ok(await test("JSON.stringify(sent[0])===JSON.stringify(sent[1])"),'Retry sends exactly the original body and snapshot handle');
 await until(client,"!one('.camera-media-toast')",24);
 assert.ok(await test("cancels.length===1&&settingsPageErrors.length===0"));
 await test(`(async()=>{
   const {api}=await import('/src/api.ts');
   api.previewFeedback=async()=>{throw Error('unavailable')};
   click('[data-focus-key=device-feedback]');click('.fb-device');click('.fb-types button');
   type('.fb-description textarea','设备状态未刷新');click('.fb-footer .primary');
 })()`);
 await until(client,"!!one('.fb-confirm[open]')");
 await test("click('.fb-confirm .primary')");
 await until(client,"one('.fb-confirm .fb-error').textContent.includes('无法获取')");
 assert.ok(await test("sent.length===2&&!one('.fb-confirm button').disabled"));
 await test(`(async()=>{
   const {api}=await import('/src/api.ts');
   api.previewFeedback=()=>new Promise(resolve=>{window.finishSnapshot=resolve});
   click('.fb-confirm .primary');
 })()`);
 assert.ok(await test("one('.fb-confirm .primary').disabled&&one('.fb-confirm button').disabled"));
 await test("feedback.close();finishSnapshot({});");
 await delay(30);
 assert.ok(await test("!one('.feedback-dialog')&&!one('.fb-confirm')&&!one('#app').inert&&sent.length===2&&settingsPageErrors.length===0"));
 await test(`(async()=>{
   const {api}=await import('/src/api.ts');
   api.previewFeedback=async()=>({});
   api.sendFeedback=()=>new Promise(resolve=>{window.finishSend=resolve});
   click('[data-focus-key=device-feedback]');click('.fb-device');click('.fb-types button');
   type('.fb-description textarea','设备状态未刷新');click('.fb-footer .primary');
 })()`);
 await until(client,"!!one('.fb-confirm[open]')");
 await test("click('.fb-confirm .primary')");
 await until(client,"!!window.finishSend");
 await test("feedback.close();finishSend('AB12CD34EF56')");
 await delay(30);
 assert.ok(await test("!one('.camera-media-toast')&&!one('.feedback-dialog')&&!one('#app').inert&&settingsPageErrors.length===0"));
 // Two failed drafts can coexist. Only the edited one should be re-keyed.
 await test(`(async()=>{
   const {api}=await import('/src/api.ts');
   window.attempts=[];window.released=[];
   api.cancelFeedback=async id=>released.push(id);
   api.sendFeedback=async body=>{attempts.push(body);throw {kind:'feedbackUnavailable'};};
   click('[data-focus-key=device-feedback]');
 })()`);
 for(const [index,description] of [[1,'灯光异常'],[2,'画面异常'],[1,'灯光异常'],[1,'灯光调节异常']]){
  await test(`click('.fb-device:nth-child(${index})');click('.fb-types button');
    type('textarea','${description}');click('.fb-footer .primary')`);
  await until(client,"!!one('.fb-confirm[open]')");
  await test("click('.fb-confirm .primary')");
  await until(client,"one('.fb-confirm .fb-error').textContent.includes('失败')");
  await test("click('.fb-confirm button');click('.fb-header button')");
 }
 assert.ok(await test("attempts.length===4&&JSON.stringify(attempts[0])===JSON.stringify(attempts[2])"));
 for(const key of ['requestId','previewId']){
  assert.equal(await test(`new Set(attempts.map(a=>a.${key})).size`),3);
 }
 assert.ok(await test("released.length===1&&released[0]===attempts[0].previewId"));
 await test('feedback.close()');
 assert.ok(await test("released.length===3&&attempts.every(a=>released.includes(a.previewId))&&settingsPageErrors.length===0"));
 console.log('Device feedback passed · responsive layout, original icons, focus, hover, filters, drafts, local redaction, privacy, confirmation, cancellation, idempotent retry, success toast, teardown');
}finally{client.close();}
