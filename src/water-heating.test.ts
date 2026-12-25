import {expect,it} from 'vitest';
import mek01 from './fixtures/kettle-mek01.json';
import type {DevicePanel,Property} from './types';
import {waterHeatingBindings} from './water-heating';

function fixture(model:string,version:string):DevicePanel{
 const later=model==='mek21';
 const property=(piid:number,name:string,extra:Partial<Property>={}):Property=>({
  siid:2,piid,name,description:name,access:['read','write'],format:'uint8',code:0,value:0,...extra,
 });
 const temperature={valueRange:[40,90,1],unit:'celsius',value:45};
 const properties=[
  property(1,'status',{access:['read'],value:1,valueList:[{value:later?10:0,description:later?'Off':'Power Off'},{value:1,description:'Standby'},{value:2,description:'Heating'}]}),
  property(4,'fault',{access:['read']}),
  property(later?27:5,'target-temperature',temperature),
  property(later?29:8,'keep-warm-temperature',temperature),
  property(later?28:7,'auto-keep-warm',{format:'bool',value:false}),
 ];
 if(model!=='mek101')properties.push(property(later?33:13,'keep-warm-temperature',temperature));
 if(model==='mek02'||later)properties.push(property(later?23:19,'on',{format:'bool',value:false}));
 const remote=model==='mek101'?9:later&&['3','4'].includes(version)?8:undefined;
 return {model:'xiaomi.kettle.'+model,did:'fixture',specType:'urn:miot-spec-v2:device:kettle:0000A009:xiaomi-'+model+':'+version,
  services:[{name:'kettle',siid:2,description:'',properties,actions:[{siid:2,aiid:later?1:2,name:'cancel-cooking',description:'',in:[],out:[]}]},
   ...(remote?[{name:'recommended-standard',siid:remote,description:'',properties:[property(1,'remote-controllable',{siid:remote,access:['read'],format:'bool',value:true})],actions:[]}]:[])]};
}

it.each([['mek01','1'],['mek01','2'],['mek02','1'],['mek101','1:0000D06C'],['mek21','1'],['mek21','2'],['mek21','3'],['mek21','4']])('validates %s spec %s independently', (model,version)=>{
 const p=fixture(model,version);
 const read=()=>waterHeatingBindings(p,'kettle');
 const fields=p.services[0].properties;
 expect(read().locked).toBe(false);
 expect(read().warm?.piid).toBe(version==='4'?undefined:model==='mek21'?29:8);
 expect(read().target?.piid).toBe(version==='4'?undefined:model==='mek21'?27:5);
 expect(read().automatic?.value).toBe(false);
 expect(read().cancel).toBeUndefined();
 fields[0].value=2;
 expect(read().locked).toBe(true);
 expect(read().cancel?.aiid).toBe(model==='mek101'?undefined:model==='mek21'?1:2);
 p.services[0].actions[0].in=[1];
 expect(read().cancel).toBeUndefined();
 fields[0].value=1;
 fields[1].code=-1;
 expect(read().locked).toBe(true);
 fields[1].code=0;
 fields[3].unit='fahrenheit';
 expect(read().warm).toBeUndefined();
 if(p.services[1]){
  const permission=p.services[1].properties[0];
  permission.value=false;
  expect(read().locked).toBe(true);
  permission.value=true;
  permission.code=-1;
  expect(read().powerLocked).toBe(true);
  p.services.pop();
  expect(read().locked).toBe(true);
 }
});

it.each([['mek02','1'],['mek21','1'],['mek21','2'],['mek21','3'],['mek21','4']])('only permits a verified switch from off on %s spec %s',(model,version)=>{
 const panel=fixture(model,version),fields=panel.services[0].properties;
 const read=()=>waterHeatingBindings(panel,'kettle');
 fields[0].value=model==='mek02'?0:10;
 expect(read()).toMatchObject({locked:true,powerLocked:false,power:{property:{piid:model==='mek02'?19:23}}});
 const on=fields.find(p=>p.name==='on')!;
 on.value=true;
 expect(read().powerLocked).toBe(true);
 on.value=false;
 fields[1].value=1;
 expect(read().powerLocked).toBe(true);
 fields[1].value=0;
 on.code=-1;
 expect(read().powerLocked).toBe(true);
 on.code=0;
 on.piid=25;
 expect(read().powerLocked).toBe(true);
});

it('does not infer a power switch from a power-off state',()=>{
 const panel=fixture('mek101','1:0000D06C');
 panel.services[0].properties[0].value=0;
 expect(waterHeatingBindings(panel,'kettle')).toMatchObject({locked:true,powerLocked:true,power:undefined});
});

it.each([1,2])('only offers the directly read MEK01 v%s program in published input order',version=>{
 const panel=structuredClone(mek01) as DevicePanel;
 panel.specType=panel.specType!.slice(0,-1)+version;
 const read=()=>waterHeatingBindings(panel,'kettle');
 expect(read().program).toMatchObject({inputs:['sample-mode',85,true,60,false,true,45,60],water:2,label:'纯净水 · 85℃'});
 for(const prop of panel.services.flatMap(s=>s.properties)){
  const last=prop.value!;
  prop.code=-1;prop.lastReported={value:last,retrievedAt:1,updatedAt:1};
  expect(read().program).toBeUndefined();
  prop.code=0;prop.pending='sending';
  expect(read().program).toBeUndefined();
  delete prop.pending;
 }
 const lock=panel.services[1].properties[0];
 lock.value=true;
 expect(read()).toMatchObject({locked:true,program:undefined});
 panel.services[0].properties[0].value=2;
 expect(read().cancel?.aiid).toBe(2);
 lock.value=false;panel.services[0].properties[0].value=1;
 panel.services[0].actions[0].in.reverse();
 expect(read().program).toBeUndefined();
 panel.services[0].actions[0].in.reverse();
 panel.services[0].properties.find(p=>p.piid===5)!.value=101;
 expect(read().program).toBeUndefined();
});
