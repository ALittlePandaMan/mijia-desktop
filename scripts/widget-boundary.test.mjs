import{test}from'node:test';import assert from'node:assert/strict';import fs from'node:fs';import{checkWidgetDependencies}from'./widget-boundary.mjs';
test('widget cannot acquire the main UI, detail blocks, or a lazy media engine',()=>{for(const forbidden of['/src/main.ts','/src/camera-page.ts','/src/ui/plugin-blocks.ts','/src/ui/plugin-range-blocks.ts','/src/ui/plugin-v3-detail.ts','/src/ui-kit/composites/chart-card.ts','/src/ui-kit/composites/wizard-modal.ts','/node_modules/echarts/core.js']){const graph=new Map([['/src/widget.ts',{importedIds:['/src/card.ts'],dynamicallyImportedIds:[]}],['/src/card.ts',{importedIds:[],dynamicallyImportedIds:[forbidden]}]]);assert.throws(()=>checkWidgetDependencies('/src/widget.ts',id=>graph.get(id)),/heavyweight/);}});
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
test('plugin-card-snapshot and plugin-v3 stay lightweight and safe for desktop widgets',()=>{
 const snapSource=fs.readFileSync('src/plugin-card-snapshot.ts','utf8');
 assert.doesNotMatch(snapSource,/^\s*import\s+/m,'plugin-card-snapshot.ts must not import runtime modules');
 assert.doesNotMatch(snapSource,/import\s*\(/,'plugin-card-snapshot.ts must not dynamically import modules');
 const v3Source=fs.readFileSync('src/plugin-v3.ts','utf8');
 const v3Imports=[...v3Source.matchAll(/\b(?:from\s+|import\s*\(\s*)['"]([^'"]+)['"]/g)].map(m=>m[1]);
 assert.deepEqual(v3Imports.sort(),['./plugin-card-operations','./plugin-card-snapshot','@tauri-apps/api/core','@tauri-apps/api/event']);
 const operations=fs.readFileSync('src/plugin-card-operations.ts','utf8');
 const imports=[...operations.matchAll(/\b(?:from\s+|import\s*\(\s*)['"]([^'"]+)['"]/g)].map(m=>m[1]);
 assert.deepEqual(imports.sort(),['./plugin-card-snapshot','./property-operations']);
 const graph=new Map([
  ['/src/widget.ts',{importedIds:['/src/plugin-card-snapshot.ts','/src/plugin-v3.ts'],dynamicallyImportedIds:[]}],
  ['/src/plugin-card-snapshot.ts',{importedIds:[],dynamicallyImportedIds:[]}],
  ['/src/plugin-v3.ts',{importedIds:['/src/plugin-card-snapshot.ts','/src/plugin-card-operations.ts'],dynamicallyImportedIds:[]}],
  ['/src/plugin-card-operations.ts',{importedIds:['/src/plugin-card-snapshot.ts','/src/property-operations.ts'],dynamicallyImportedIds:[]}],
  ['/src/property-operations.ts',{importedIds:[],dynamicallyImportedIds:[]}],
 ]);
 assert.equal(checkWidgetDependencies('/src/widget.ts',id=>graph.get(id)),5);
});
