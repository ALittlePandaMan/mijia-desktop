/** Transport packets can continue arriving even when MSE produces no frames. */
export class CameraFrameWatchdog {
 private timer?:ReturnType<typeof setTimeout>;
 private deadline=0;
 constructor(private stalled:()=>void,private timeoutMs=25000){}
 data():void{
  if(this.timer!==undefined)return;
  this.deadline=performance.now()+this.timeoutMs;
  this.timer=setTimeout(this.check,this.timeoutMs);
 }
 frame():void{if(this.timer!==undefined)this.deadline=performance.now()+this.timeoutMs;}
 private check=()=>{
  const remaining=this.deadline-performance.now();
  if(remaining>0){this.timer=setTimeout(this.check,Math.ceil(remaining));return;}
  this.timer=undefined;this.stalled();
 };
 reset():void{if(this.timer!==undefined)clearTimeout(this.timer);this.timer=undefined;}
}
