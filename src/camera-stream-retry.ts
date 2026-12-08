import type {AppError} from './types';

const interruptions = new Set([
 'videoLensDisconnected','videoDisconnected','videoNetwork','videoPacketLoss',
 'videoFrameTimeout','videoInputTimeout','videoPresentationTimeout','videoConnectTimeout','videoCloudNetwork','videoCloudService','videoAuthTimeout','cameraTimeout','videoQualityRestore',
]);
const delays=[1500,4000,10000];

export function isCameraInterruption(error:AppError):boolean {
 return error.retryable&&interruptions.has(error.kind);
}

/** Only a viewer that still wants live video may reopen its scoped stream. */
export class CameraStreamRetry {
 private attempt=0;
 private timer?:ReturnType<typeof setTimeout>;

 schedule(reopen:()=>void):boolean {
  if(this.timer!==undefined)return true;
  const delay=delays[this.attempt];
  if(delay===undefined)return false;
  this.attempt++;
  this.timer=setTimeout(()=>{this.timer=undefined;reopen();},delay);
  return true;
 }

 cancel():void{
  clearTimeout(this.timer);this.timer=undefined;
 }

 reset():void{
  this.cancel();this.attempt=0;
 }
}
