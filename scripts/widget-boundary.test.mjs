import{test}from'node:test';import assert from'node:assert/strict';import{checkWidgetDependencies}from'./widget-boundary.mjs';
test('widget cannot acquire the main UI or a lazy media engine',()=>{for(const forbidden of['/src/main.ts','/src/camera-page.ts','/node_modules/echarts/core.js']){const graph=new Map([['/src/widget.ts',{importedIds:['/src/card.ts'],dynamicallyImportedIds:[]}],['/src/card.ts',{importedIds:[],dynamicallyImportedIds:[forbidden]}]]);assert.throws(()=>checkWidgetDependencies('/src/widget.ts',id=>graph.get(id)),/heavyweight/);}});
test('widget may share card, font and image modules without duplicate graph visits',()=>{const graph=new Map([['widget',{importedIds:['card','font'],dynamicallyImportedIds:[]}],['card',{importedIds:['font'],dynamicallyImportedIds:[]}],['font',{importedIds:[],dynamicallyImportedIds:[]}]]);assert.equal(checkWidgetDependencies('widget',id=>graph.get(id)),3);});
test('widget media engine must be reached through the lazy camera preview entry',()=>{
 const entry='/src/widget.ts',preview='/src/camera-card-live.ts',engine='/node_modules/mpegts.js/index.js';
 const graph=new Map([[entry,{importedIds:[],dynamicallyImportedIds:[preview]}],[preview,{importedIds:[engine],dynamicallyImportedIds:[]}]]);
 assert.equal(checkWidgetDependencies(entry,id=>graph.get(id)),3);
 for(const routes of [{importedIds:[preview],dynamicallyImportedIds:[]},{importedIds:[],dynamicallyImportedIds:[engine]}]){
  graph.set(entry,routes);
  assert.throws(()=>checkWidgetDependencies(entry,id=>graph.get(id)),/heavyweight/);
 }
});
