import type {AppError,Device,DeviceContext,DevicePanel,RouterReport} from './types';
import {detailProperty,detailServices} from './appliance-details';
import {normalizeError,sameContext} from './logic';
import {capabilityCategory} from './device-capabilities';
import {numericValue} from './panel-layout';
export const routerModel='xiaomi.router.rn02';
const rateUnits:ReadonlyMap<string,number>=new Map([
 ['B/s',1],['b/s',1],['byte/s',1],['Bps',1],['KB/s',1000],['kbyte/s',1000],['MB/s',1000000],['mbyte/s',1000000],
 ['Kbps',125],['kbps',125],['Mbps',125000],['mbps',125000],['bps',1/8],
]);
export function routerPageEligible(device:Device,panel?:DevicePanel):boolean {
 const type=panel?.did===device.did&&panel.model===device.model?panel.specType:undefined;
 return capabilityCategory(type??device.specType)==='router'||/^[^.]+\.router\.[^.]+$/.test(device.model);
}

function routerRate(panel:DevicePanel|undefined,direction:'up'|'down') {
 const routers=detailServices(panel).filter(service=>service.name==='router');
 if(routers.length!==1)return;
 const property=detailProperty(routers[0],direction==='up'?'upload-speed':'download-speed');
 if(!property||!/^(u?int(8|16|32|64)|float|double)$/.test(property.format))return;
 const value=numericValue(property);
 if(value===undefined||!Number.isFinite(value)||value<0||value>Number.MAX_SAFE_INTEGER)return;
 const unit=property.unit?.trim()??'';
 return {value,unit};
}

export function routerPublicSpeed(panel:DevicePanel|undefined,direction:'up'|'down'):number|undefined {
 const rate=routerRate(panel,direction);
 if(!rate)return;
 const multiplier=rateUnits.get(rate.unit)??rateUnits.get(rate.unit.toLowerCase());
 if(multiplier===undefined)return;
 const bytes=Math.round(rate.value*multiplier);
 return Number.isSafeInteger(bytes)?bytes:undefined;
}

export function routerSpeedReading(gateway:number|null|undefined,panel:DevicePanel|undefined,direction:'up'|'down'){
 const wan=routerSpeed(gateway);
 if(wan.unit)return wan;
 const speed=routerSpeed(routerPublicSpeed(panel,direction));
 if(speed.unit)return speed;
 const raw=routerRate(panel,direction);
 // Several published models supply a number but omit the unit.
 return raw&&(!raw.unit||raw.unit.toLowerCase()==='none')?{value:String(raw.value),unit:''}:speed;
}
export function routerSpeed(value:number|null|undefined):{value:string;unit:string}{
 if(typeof value!=='number'||!Number.isSafeInteger(value)||value<0)return{value:'--',unit:''};
 if(value>0&&value<1000)return{value:String(value),unit:'B/S'};
 return value>=1000000?{value:(value/1000000).toFixed(0),unit:'MB/S'}:{value:(value/1000).toFixed(0),unit:'KB/S'};
}
export class RouterState {
 report?:RouterReport;error?:AppError;loading=false;
 private epoch=0;private context?:DeviceContext;private scope='';private timer?:ReturnType<typeof setTimeout>;
 constructor(private read:(context:DeviceContext)=>Promise<RouterReport>,private changed:()=>void,private failed:(error:AppError)=>void){}
 bind(context:DeviceContext,scope:string):void{if(!sameContext(context,this.context)||scope!==this.scope){this.close();this.context={...context};this.scope=scope;}}
 close():void{++this.epoch;if(this.timer)clearTimeout(this.timer);this.timer=undefined;this.context=undefined;this.report=undefined;this.error=undefined;this.loading=false;}
 async load(context:DeviceContext):Promise<void>{
  if(this.loading||!sameContext(context,this.context))return;
  if(this.timer)clearTimeout(this.timer);this.timer=undefined;
  const epoch=this.epoch,current=()=>epoch===this.epoch&&sameContext(context,this.context);
  this.loading=true;this.changed();
  try{const report=await this.read({...context});if(!current())return;if(report.did!==context.did||report.model!==routerModel)throw{kind:'protocol',message:'路由器状态与当前设备不匹配。',retryable:false};this.report=report;this.error=undefined;}
  catch(error){if(!current())return;this.error=normalizeError(error);this.failed(this.error);}
  finally{if(current()){this.loading=false;this.changed();if(this.error?.kind!=='authExpired')this.timer=setTimeout(()=>{this.timer=undefined;void this.load(context);},10000);}}
 }
}
