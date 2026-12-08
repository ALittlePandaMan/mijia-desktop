/** A live lens may rebuild its decoder once after an interruption in a playback cycle. */
export class CameraLensRecovery {
 readonly preference={software:false};
 private failure?:'waiting'|'terminal';
 private used=false;

 get canRecover():boolean{return this.failure==='waiting';}

 newCycle(resetPreference=false):void {
  this.used=false;
  this.failure=undefined;
  if(resetPreference)this.preference.software=false;
 }

 interrupted(retryable:boolean):void {
  this.failure=retryable&&!this.used&&this.failure!=='terminal'?'waiting':'terminal';
 }

 accept(keyframe?:boolean):boolean {
  if(!this.failure)return true;
  if(this.failure!=='waiting'||keyframe!==true)return false;
  this.used=true;
  this.failure=undefined;
  return true;
 }
}
