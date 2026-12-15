import {invoke} from '@tauri-apps/api/core';
import type {CameraAttempt} from './camera-diagnostic';
import type {PlaybackTrace} from './camera-playback-trace';
import type {DeviceContext} from './types';

let epoch=0;
export function clearFeedbackCamera():void {++epoch;}

type Scope={target:DeviceContext;previewId?:string}|{monitor:DeviceContext&{viewerId:string;revision:number}};
export function observeFeedback(data:Record<string,unknown>):Promise<void>{
 if(!('__TAURI_INTERNALS__' in window))return Promise.resolve();
 return invoke<void>('feedback_observation',data).catch(()=>{});
}

// One pending snapshot per playback attempt. Media samples never schedule a timer or a read.
export function watchCamera(scope:Scope,source:CameraAttempt,lenses:()=>[PlaybackTrace?,PlaybackTrace?]=()=>[]){
 const attempt=crypto.randomUUID(),owner=epoch;
 let sequence=0,queued=false,busy=false,dirty=false,finished=false;
 let final:unknown;
 function flush(){
  queued=false;
  if(owner!==epoch||busy||!dirty)return;
  const [primary,secondary]=lenses();
  if(!finished&&primary)primary.changed=changed;
  if(!finished&&secondary)secondary.changed=changed;
  busy=true;dirty=false;
  void observeFeedback({...scope,attempt,sequence:sequence++,camera:final??source.feedback(secondary,primary)})
   .finally(()=>{busy=false;if(dirty)flush();});
 }
 function changed(){
  if(finished||owner!==epoch)return;
  dirty=true;
  if(!busy&&!queued){queued=true;queueMicrotask(flush);}
 }
 source.changed=source.playback.changed=changed;
 changed();
 return ()=>{
  if(finished)return;
  const [primary,secondary]=lenses();
  final=source.feedback(secondary,primary);
  finished=true;dirty=true;
  if(source.changed===changed)source.changed=undefined;
  for(const trace of [source.playback,primary,secondary])if(trace?.changed===changed)trace.changed=undefined;
  flush();
 };
}
