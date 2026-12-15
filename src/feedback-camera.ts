import type {CameraAttempt} from './camera-diagnostic';
import type {DeviceContext} from './types';

// Only retain recent enum/counter data, never the diagnostic document or its identities.
const samples=new Map<string,{scope:DeviceContext;data?:unknown}>();
export function clearFeedbackCamera():void {samples.clear();}
export function rememberCameraFailure(context:DeviceContext,attempt:CameraAttempt):void {
 const entry:{scope:DeviceContext;data?:unknown}={scope:{...context}};
 if(samples.size>=32)samples.delete(samples.keys().next().value!);
 samples.set(context.did,entry);
 void attempt.document(context).then(({diagnostic,negotiation,transport,media,counters})=>{
  entry.data={protocol:negotiation?.returned_vendor,stage:diagnostic?.stage,businessCode:diagnostic?.businessCode,
   codec:media.codec,decoder:media.decoder,route:transport?.route,transport:transport?.type,
   decodeFailures:counters.decode_failures,queueDrops:counters.queue_drops,reassemblyDrops:counters.reassembly_drops};
 }).catch(()=>{});
}
export function feedbackCamera(context:DeviceContext):unknown {
 const entry=samples.get(context.did);
 return entry?.scope.homeId===context.homeId&&entry.scope.generation===context.generation?entry.data:undefined;
}
