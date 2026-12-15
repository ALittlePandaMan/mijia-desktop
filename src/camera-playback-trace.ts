export type PlayerMode='system'|'opening'|'software'|'keyframe'|'failed';
export type WorkerProgress='started'|'input'|'frame';

export function forceCameraSoftware():boolean{
 return (globalThis as typeof globalThis & {__MIJIA_CAMERA_FORCE_SOFTWARE__?:boolean}).__MIJIA_CAMERA_FORCE_SOFTWARE__===true;
}

interface PlayResult {
 started_in:PlayerMode;
 returned_in:PlayerMode;
 started_generation:number;
 returned_generation:number;
 rejected:boolean;
 ignored:boolean;
}

/** Only fixed player states and counters. Never retain a source, exception, or decoder ID. */
export class PlaybackTrace{
 changed?:()=>void;
 private generation=0;
 private mode:PlayerMode='system';
 private last?:PlayResult;
 private stale?:PlayResult;
 private ignored=0;
 private started=false;
 private input=false;
 private output=false;
 private presented=false;
 private forced=false;

 enter(mode:PlayerMode,generation:number):void{
  if(this.generation!==generation){
   this.started=this.input=this.output=this.presented=false;
   this.forced=forceCameraSoftware();
  }
  if(this.mode!==mode||this.generation!==generation)this.changed?.();
  this.mode=mode;this.generation=generation;
 }
 settled(mode:PlayerMode,generation:number,rejected:boolean,ignored:boolean):void{
  const result={started_in:mode,returned_in:this.mode,started_generation:generation,
   returned_generation:this.generation,rejected,ignored};
  if(ignored){this.stale=result;this.ignored++;}
  else this.last=result;
  this.changed?.();
 }
 worker(progress:WorkerProgress):void{
  if(!this.started||progress==='input'&&!this.input||progress==='frame'&&!this.output)this.changed?.();
  if(progress==='started')this.started=true;
  if(progress==='input'||progress==='frame')this.started=this.input=true;
  if(progress==='frame')this.output=true;
 }
 rendered():void{if(!this.presented)this.changed?.();this.presented=true;}
 snapshot(){
  if(!this.generation)return;
  return {
   mode:this.mode,generation:this.generation,forced_software:this.forced,
   last_play:this.last,ignored_callbacks:this.ignored,last_ignored_play:this.stale,
   ffmpeg_started:this.started,ffmpeg_input:this.input,ffmpeg_frame:this.output,frame_presented:this.presented,
  };
 }
}
