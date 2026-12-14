// Revalidate saved public fixtures with the live TypeScript resolver. This never
// contacts Xiaomi, changes device values, or silently rewrites expected bindings.
import fs from 'node:fs/promises';
import {createHash} from 'node:crypto';
import {isDeepStrictEqual} from 'node:util';
import {createServer} from 'vite';

const hash=bytes=>createHash('sha256').update(bytes).digest('hex');
const server=await createServer({server:{middlewareMode:true},appType:'custom',optimizeDeps:{noDiscovery:true,entries:[],include:[]}});
try {
 const {resolveDeviceCapabilities,capabilityCategoryTitle}=await server.ssrLoadModule('/src/device-capabilities.ts');
 const {dailyPanel,desktopScheduleField}=await server.ssrLoadModule('/src/daily-scope.ts');
 const {propertyShapeReason,compilePanelDocument}=await server.ssrLoadModule('/src/ui-schema.ts');
 const {panelLayout}=await server.ssrLoadModule('/src/panel-layout.ts');
 const {records:expansion}=JSON.parse(await fs.readFile('src-tauri/src/fixtures/expansion/provenance.json','utf8'));
 const audit=new Map();
 for(const [name,directory] of [['device-capabilities-matrix','compatibility'],['device-catalog-matrix','catalog'],['device-expansion-matrix','expansion']]){
 const file=`src-tauri/src/fixtures/regression/${name}.json`;
 const report=JSON.parse(await fs.readFile(file,'utf8'));
 for(const row of report.records){
  const bytes=await fs.readFile(`src-tauri/src/fixtures/${directory}/${row.file}`);
  const source=directory==='expansion'?expansion.find(x=>x.file===row.file&&x.model===row.model):row;
  if(hash(bytes)!==source?.sha256)throw Error(`Fixture changed: ${row.model}`);
  const raw=JSON.parse(bytes),panel={did:'public-model-fixture',model:row.model,specType:raw.type,services:raw.services.map(s=>({siid:s.iid,name:s.type.split(':')[3],description:s.description,
   properties:(s.properties??[]).map(p=>({siid:s.iid,piid:p.iid,name:p.type.split(':')[3],description:p.description,format:p.format,access:p.access??[],unit:p.unit,valueList:p['value-list'],valueRange:p['value-range']})),
   actions:(s.actions??[]).map(a=>({siid:s.iid,aiid:a.iid,name:a.type.split(':')[3],description:a.description,in:a.in??[],out:a.out??[]})),
   events:(s.events??[]).map(e=>({siid:s.iid,eiid:e.iid,name:e.type.split(':')[3],description:e.description,arguments:e.arguments??[]})),
  }))};
  const caps=resolveDeviceCapabilities(panel);
  if(!isDeepStrictEqual(caps,row.capabilities))throw Error(`Semantic binding changed: ${row.model}`);
  const device={...panel,online:true,name:row.model,roomId:'',roomName:''};
  const daily=dailyPanel(panel);
  const doc=compilePanelDocument({device,panel:daily,includeModelFallback:true});
  if(new Set(doc.consumedPropertyKeys).size!==doc.consumedPropertyKeys.length)throw Error('Duplicate binding '+row.model);
  const controls=[],readings=[],guarded=[],excluded=[];
  for(const field of caps.properties){
   const service=daily.services.find(s=>s.siid===field.siid);
   const p=service?.properties.find(p=>p.piid===field.piid);
   const address=field.role+' ('+field.siid+'.'+field.piid+')';
   if(!p){excluded.push(address);continue;}
   if(desktopScheduleField(service.name,p.name)||['screen','indicator-light','buzzer'].includes(service.name))
    throw Error('Hidden setting in daily model '+row.model+' '+address);
   if(field.kind==='reading')readings.push(address);
   else if(field.kind==='command'||propertyShapeReason(p))guarded.push(address);
   else controls.push(address);
  }
  const actions=caps.actions.map(a=>a.role+' ('+a.siid+'.'+a.aiid+')');
  const data={category:capabilityCategoryTitle(caps.category),layout:panelLayout(device,panel),controls,readings,actions,guarded,excluded};
  const variants=audit.get(row.model)??[];
  if(!variants.some(item=>isDeepStrictEqual(item,data)))variants.push(data);
  audit.set(row.model,variants);
 }
 if(directory==='expansion'){
  console.log(JSON.stringify({matrix:name,models:report.records.length,bindingsUnchanged:true,provenanceVerified:true}));
  continue;
 }
 const policySha256=hash(await fs.readFile('src/device-capability-rules.json')),resolverSha256=hash(await fs.readFile('src/device-capabilities.ts'));
 if(process.argv.includes('--refresh-hashes')){
  Object.assign(report,{generatedAt:new Date().toISOString(),policySha256,resolverSha256});
  await fs.writeFile(file,JSON.stringify(report,null,2)+'\n');
 }else if(report.policySha256!==policySha256||report.resolverSha256!==resolverSha256)throw Error('Matrix source hash is stale; verify bindings and use --refresh-hashes.');
 console.log(JSON.stringify({matrix:name,models:report.records.length,bindingsUnchanged:true,sourceHashesCurrent:true}));
 }
 const path=process.env.MIJIA_MATRIX_AUDIT;
 if(path){
  const columns=['型号','品类','基础布局识别','标准属性候选（服务.属性）','读数','声明动作（服务.动作）','需专用控制或仅展示','日常页排除项'];
  const lines=[columns];
  for(const [model,variants] of [...audit].sort(([a],[b])=>a.localeCompare(b))){
   for(const {category,layout,controls,readings,actions,guarded,excluded} of variants)
    lines.push([model,category,layout,...[controls,readings,actions,guarded,excluded].map(fields=>fields.join('、'))]);
  }
  const escape=value=>'"'+String(value).replace(/^[=+@-]/,"'$&").replaceAll('"','""')+'"';
  await fs.writeFile(path,'\uFEFF'+lines.map(fields=>fields.map(escape).join(',')).join('\r\n')+'\r\n');
 }
 console.log(JSON.stringify({uniqueModels:audit.size,variants:[...audit.values()].flat().length}));
} finally {await server.close();}
