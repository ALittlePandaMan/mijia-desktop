// Offline static bundle check. Never open an actual report or contact the service.
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {readFile} from 'node:fs/promises';
import {pages,connect,until} from './perf/cdp.mjs';

const root=new URL('../website/feedback/',import.meta.url);
const example=async name=>JSON.parse(await readFile(new URL('fixtures/'+name+'.json',root),'utf8'));
const data=[await example('curtain'),await example('outlet'),await example('camera'),
 {schemaVersion:1,model:'old.sensor.fixture',services:[],online:true}];
const ids=data.map((_,i)=>String(i+1).padStart(12,'0'));
const server=createServer(async(req,res)=>{
 const route=req.url;
 const json=value=>{res.setHeader('Content-Type','application/json');res.end(JSON.stringify(value));};
 if(req.method==='GET'&&route==='/api/feedback/v1/admin/session')return json({csrf:'fixture'});
 const item=route.match(/^\/api\/feedback\/v1\/(admin|public)\/reports\/(\d{12})$/);
 if(item&&ids.includes(item[2])){
  const snapshot=data[ids.indexOf(item[2])];
  return json({number:item[2],category:'other',summary:'模拟反馈',status:'confirmed',history:[],
   created:123,updated:123,revision:0,model:snapshot.model,...(item[1]==='admin'?{description:'仅测试',images:[],snapshot}:{})});
 }
 if(/^\/feedback\/(admin\/)?$/.test(route)||/^\/feedback\/assets\/[a-zA-Z0-9_-]+\.(css|js)$/.test(route)){
  const type=route.endsWith('/')?'text/html':route.endsWith('js')?'text/javascript':'text/css';
  res.setHeader('Content-Type',type+'; charset=utf-8');
  return res.end(await readFile(new URL('dist/'+route.slice(10)+(route.endsWith('/')?'index.html':''),root)));
 }
 res.writeHead(404);res.end();
});
const client=await connect((await pages(Number(process.env.FEEDBACK_CDP??19466)))[0]);
try{
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 const base='http://127.0.0.1:'+server.address().port+'/feedback/';
 for(const [index,snapshot] of data.entries()){
  await client.call('Page.navigate',{url:base+'admin/#'+ids[index]});
  await until(client,'document.querySelector(".diagnostic-summary")?.textContent.includes('+JSON.stringify(snapshot.model)+')');
  const summary=await client.evaluate('document.querySelector(".diagnostic-summary").textContent');
  assert.ok(summary.includes('诊断摘要'));
  if(index===2)assert.ok(summary.includes('403')&&summary.includes('cloudPlaylist'));
  if(index===3)assert.ok(summary.includes('—'));
  if(index===0){
   assert.ok(await client.evaluate(`(()=>{
    const input=document.querySelector('input[type=search]');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(input,'target-position');
    input.dispatchEvent(new Event('input',{bubbles:true}));return true;
   })()`));
   await until(client,'document.querySelector("pre").textContent.includes("target-position")&&!document.querySelector("pre").textContent.includes("current-position")');
   // A mock clipboard prevents any interaction with the user's clipboard.
   await client.evaluate(`(()=>{
    Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async text=>{window.fixtureCopy=text;}}});
    [...document.querySelectorAll('button')].find(b=>b.textContent==='复制 JSON').click();
   })()`);
   await until(client,'window.fixtureCopy?.includes("current-position")');
   assert.deepEqual(JSON.parse(await client.evaluate('window.fixtureCopy')),snapshot);
  }
  assert.ok(await client.evaluate('!!document.querySelector("input[type=search]")&&/复制 JSON|已复制/.test(document.body.innerText)'));
 }
 await client.call('Page.navigate',{url:base+'#'+ids[2]});
 await until(client,'document.body.innerText.includes("模拟反馈")&&!document.querySelector(".diagnostic-summary")');
 assert.ok(await client.evaluate('!document.body.innerText.includes("cloudPlaylist")&&!document.body.innerText.includes("仅测试")'));
 console.log('Feedback v1/v2 admin summary, filters, JSON and public separation passed (loopback only).');
}finally{client.close();server.close();}
