const cameraPreview = /\/src\/camera-card-live\.ts$/;
const heavyweight = /\/(?:src\/(?:main(?:-entry)?|camera-page|ui\/history-engine|ui\/plugin-(?:blocks|range-blocks|v3-detail)|ui-kit\/composites\/(?:chart-card|wizard-modal|qr-encode|checklist-card|file-picker-card|status-banner))\.(?:ts|js)|node_modules\/(?:echarts|zrender)\/)/;
const playback = /\/node_modules\/mpegts\.js\//;
const normalized = id => id.replaceAll('\\','/');
export function checkWidgetDependencies(entry,getInfo){
 const seen=new Set(),pending=[{id:entry,preview:false}];
 while(pending.length){
  const {id,preview}=pending.pop(),file=normalized(id),key=JSON.stringify([id,preview]);
  if(seen.has(key))continue;
  seen.add(key);
  if(heavyweight.test(file)||!preview&&(playback.test(file)||cameraPreview.test(file))){
   throw Error(`Desktop widget loads a forbidden heavyweight module: ${file}`);
  }
  const info=getInfo(id);
  if(!info)continue;
  pending.push(...info.importedIds.map(id=>({id,preview})),
   ...info.dynamicallyImportedIds.map(id=>({id,preview:preview||cameraPreview.test(normalized(id))})));
 }
 return seen.size;
}
export function widgetBoundary(){return{name:'lightweight-widget-boundary',generateBundle(){const entry=[...this.getModuleIds()].find(id=>normalized(id).endsWith('/src/widget.ts'));if(!entry)this.error('Desktop widget entry is missing');checkWidgetDependencies(entry,id=>this.getModuleInfo(id));}};}
