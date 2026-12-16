import {expect,it} from 'vitest';
import type {DevicePanel,Property} from './types';
import {waterHeatingBindings} from './water-heating';

function fixture(model:string,version:string):DevicePanel{
 const later=model==='mek21';
 const property=(piid:number,name:string,extra:Partial<Property>={}):Property=>({
  siid:2,piid,name,description:name,access:['read','write'],format:'uint8',code:0,value:0,...extra,
 });
 const temperature={valueRange:[40,90,1],unit:'celsius',value:45};
 const properties=[
  property(1,'status',{access:['read'],value:1,valueList:[{value:1,description:'Standby'},{value:2,description:'Heating'}]}),
  property(4,'fault',{access:['read']}),
  property(later?27:5,'target-temperature',temperature),
  property(later?29:8,'keep-warm-temperature',temperature),
  property(later?28:7,'auto-keep-warm',{format:'bool',value:false}),
 ];
 if(model!=='mek101')properties.push(property(later?33:13,'keep-warm-temperature',temperature));
 return {model:'xiaomi.kettle.'+model,did:'fixture',specType:'urn:miot-spec-v2:device:kettle:0000A009:xiaomi-'+model+':'+version,
  services:[{name:'kettle',siid:2,description:'',properties,actions:[{siid:2,aiid:later?1:2,name:'cancel-cooking',description:'',in:[],out:[]}]},
   {name:'recommended-standard',siid:5,description:'',properties:[property(1,'remote-controllable',{siid:5,access:['read'],format:'bool',value:true})],actions:[]}]};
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
 p.services[1].properties[0].value=false;
 expect(read().locked).toBe(true);
});
