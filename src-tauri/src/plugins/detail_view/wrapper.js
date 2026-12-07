'use strict';

const frame = document.querySelector('iframe');
const native = window.chrome.webview;
let port;
let snapshot;
native.addEventListener('message', event => {
  snapshot = event.data;
  port?.postMessage(snapshot);
});

function connect(event) {
  if (port || event.source !== frame.contentWindow || event.origin !== 'null'
      || event.data?.type !== 'mijia-detail-ready' || event.data.bridgeVersion !== 1) return;
  const channel = new MessageChannel();
  port = channel.port1;
  port.onmessage = event => {
    try {
      if (JSON.stringify(event.data).length <= 16384) native.postMessage(event.data);
    } catch { /* Invalid structured payload. */ }
  };
  frame.contentWindow.postMessage({type:'mijia-detail-connect',bridgeVersion:1}, '*', [channel.port2]);
  window.removeEventListener('message', connect);
  native.postMessage({type:'ready'});
  if (snapshot) port.postMessage(snapshot);
}
window.addEventListener('message', connect);
frame.src=frame.dataset.entry;
