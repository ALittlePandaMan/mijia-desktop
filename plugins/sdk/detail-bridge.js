'use strict';

(() => {
// Copy this file next to the detail page and declare it in detailPage.files.
let port;
let actionSequence=0;
let state;
const subscribers=new Set();
function handshake(event){
  if(event.source!==parent||event.origin!=='https://mijia-detail.invalid'
    ||event.data?.type!=='mijia-detail-connect'||event.data.bridgeVersion!==1||event.ports.length!==1)return;
  window.removeEventListener('message',handshake);
  port=event.ports[0];
  port.onmessage=({data})=>{
    if(data?.type!=='state')return;
    state=data;
    for(const update of subscribers)update(data);
  };
}
window.addEventListener('message',handshake);
const send=(type,fields={})=>port?.postMessage({type,...fields});
window.mijiaDetail=Object.freeze({
  subscribe(update){subscribers.add(update);if(state)update(state);return ()=>subscribers.delete(update);},
  read(ids){send('read',{ids});},
  write(id,value){send('write',{id,value});},
  action(id){send('action',{id,sequence:++actionSequence});},
  task(id,value){send('task',{id,value});},
  close(){send('close');},
});
window.addEventListener('keydown',event=>{
  if(event.key==='Escape'&&!event.defaultPrevented){event.preventDefault();send('close');}
});
parent.postMessage({type:'mijia-detail-ready',bridgeVersion:1},'https://mijia-detail.invalid');
})();
