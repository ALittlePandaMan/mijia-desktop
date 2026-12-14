/** A live lens may rebuild its decoder once after an interruption in a playback cycle. */
export class CameraLensRecovery {
 readonly preference={software:false,startupRetryUsed:false};
 private failure?:'waiting'|'manual'|'terminal';
 private used=false;

 get canRecover():boolean{return this.failure==='waiting';}
 get waitingForManualFrame():boolean{return this.failure==='manual';}
 get locked():boolean{return this.failure==='terminal';}

 newCycle(resetPreference=false):void {
  this.used=false;
  this.failure=undefined;
  this.preference.startupRetryUsed=false;
  if(resetPreference)this.preference.software=false;
 }

 retry():void {
  this.newCycle();
  this.failure='manual';
 }

 interrupted(retryable:boolean):void {
  this.failure=retryable&&!this.used&&this.failure!=='terminal'?'waiting':'terminal';
 }

 accept(keyframe?:boolean):boolean {
  if(!this.failure)return true;
  if(this.locked||keyframe!==true)return false;
  if(this.failure==='waiting')this.used=true;
  this.failure=undefined;
  return true;
 }
}
