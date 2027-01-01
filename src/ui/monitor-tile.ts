import {directInput} from './touch-input';
import {hasMediaFrame,mediaView} from '../media-surface';
import {dismissOutsideMenu} from './dialog-dismiss';
import {monitorTool,monitorToolsActivity,paintMonitorRecord,renderMonitorQuality} from './camera-control-view';
import {CameraPlayer,type CameraFrameNotice} from '../camera-page';
import {captureCameraLens} from '../camera-lens-player';
import {api} from '../api';
import {cameraQualityOptions} from '../camera-quality';
import {deviceSurfaces} from './device-surfaces';
import type {AppError,DeviceContext} from '../types';
import type {CameraEvent,CameraOperation} from '../camera-types';
import type {MonitorRow,MonitorOperation} from '../monitor';
import {isMonitorWidescreen} from '../monitor-layout';
import {monitorLensKey,monitorLenses} from '../monitor-panes';
import type {CameraFeatures,CameraReply,SavedCameraMedia} from '../camera-types';
import {normalizeError} from '../logic';
import {cameraViewMessage,DECODER_WAITING} from '../playback-error';
import {cameraOutlineIcon,type CameraOutlineIcon} from './camera-outline-icons';
import {cameraSoundIcon} from './camera-sound-icons';
import {showCameraMediaSaved,clearCameraMediaToast} from './camera-media-toast';
import {cameraTalkingStatus} from './camera-talking-status';
import {CameraFullscreenZoom} from './camera-fullscreen-zoom';
import type {Device} from '../types';
import {button,element} from './dom';
interface MonitorTileActions {
 mini?:{lensId:number;read:(revision:number)=>Promise<CameraEvent[]>};
 label?:string;
 fullscreenInWall:(view:HTMLElement)=>boolean;
 command:(revision:number,operation:MonitorOperation)=>Promise<CameraReply>;
 screenshot:(revision:number,png:string)=>Promise<SavedCameraMedia|null>;
 open:(view?:HTMLElement)=>void;
 split?:(view:HTMLElement,e:PointerEvent)=>void;
 context?:DeviceContext;
 viewerId?:()=>string|undefined;
 detailCommand?:(revision:number,operation:CameraOperation)=>Promise<CameraReply>;
 microphone?:(revision:number,packet:string)=>Promise<void>;
 beforeTalk?:()=>Promise<void>;
}
// Rows arrive at media cadence. Keep repeated snapshots out of the DOM
// without skipping queued media, revision changes or accessibility updates.
function syncButtonState(button:HTMLButtonElement,disabled:boolean):void {
 if(button.disabled!==disabled)button.disabled=disabled;
}
function syncAttribute(node:HTMLElement,key:string,value:string):void {
 if(node.getAttribute(key)!==value)node.setAttribute(key,value);
}
function syncAudioButton(button:HTMLButtonElement,disabled:boolean,busy:boolean,pressed:boolean,label:string):void {
 syncButtonState(button,disabled);
 syncAttribute(button,'aria-busy',String(busy));
 syncAttribute(button,'aria-pressed',String(pressed));
 syncAttribute(button,'aria-description',label);
 syncAttribute(button,'aria-label',label);
}

export class Tile {
 private readonly openedAt=performance.now();
 readonly root=element('section','monitor-tile');readonly page:CameraPlayer;private viewKey='';private events:CameraEvent[]=[];private features?:CameraFeatures;private poster?:HTMLImageElement;
 private bindTools(view:HTMLElement){
  return monitorToolsActivity(view,{
   full:()=>this.viewIsFullscreen(view),
   fullscreen:()=>{
    if(this.disposed||this.viewIsFullscreen(view))return;
    this.hideQuality();this.clearTools();
    // Keep transient user activation: never await a timer or IPC here.
    void this.fullscreen(view);
   },
   open:()=>this.actions.open(view),
   split:e=>this.actions.split?.(view,e),
  });
 }
 clearTools(){this.toolsActivity.hide();this.secondView?.toolsActivity.hide();}
 private toolsActivity=this.bindTools(this.root);
 private zoom=new CameraFullscreenZoom(this.root,()=>this.isFullscreen&&this.root.contains(this.page.primaryVideo)?this.page.primaryVideo:undefined,()=>this.toolsActivity.toggle());
 private label=element('span','monitor-name');private state=element('div','monitor-state');private spinner=element('i','monitor-spinner');private text=element('span');private retry:HTMLButtonElement;
 private footer=element('div','monitor-tile-footer');
 private secondView?:{root:HTMLElement;label:HTMLElement;shot:HTMLButtonElement;record:HTMLButtonElement;fullscreen:HTMLButtonElement;zoom:CameraFullscreenZoom;toolsActivity:ReturnType<typeof monitorToolsActivity>};
 private lastFeedbackError?:string;
 private revision=-1;private failed=false;private disposed=false;
 private tools=element('div','monitor-tile-tools camera-toolbar-motion');private qualityMenu=element('div','monitor-quality-menu');private recordingMark=element('span','monitor-recording-mark','正在录制');
 private closeQualityListeners?:()=>void;
 private talkingMark=cameraTalkingStatus('monitor-talking-mark');
 private pendingQuality?:string;private qualityWriting=false;private quality='sd';private qualities:CameraFeatures['qualities']=[];private recording=false;private busy=false;private actionEpoch=0;
 get blocksSuspension():boolean{return this.resourcePaused?this.protectedWork:this.recording||this.busy||this.qualityWriting||this.page.blocksSuspension;}
 private resourcePaused=false;
 private presentationHidden=false;
 private playingElsewhere=false;
 get resourceIsPaused():boolean{return this.resourcePaused;}
 get protectedWork():boolean{return this.recording||this.busy||this.qualityWriting||this.page.controls.mode!=='live'||this.page.protectedWork;}
 setPageVisible(visible:boolean,secondaryVisible:boolean):void {
  const secondary=this.secondView?.root;
  if(this.root.hasAttribute('data-off-page')===!visible&&
     (!secondary||secondary.hasAttribute('data-off-page')===!secondaryVisible))return;
  this.markOffPage(this.root,!visible);
  if(secondary)this.markOffPage(secondary,!secondaryVisible);
  this.syncPresentation();
  if(!visible)this.hideQuality();
  else if(!this.failed&&!this.resourcePaused&&this.root.dataset.state==='live'&&hasMediaFrame(this.page.primaryVideo))this.paintPrimaryFrame();
  if((visible||secondaryVisible)&&!this.resourcePaused&&!this.failed){
   this.updateSecondaryFrame();
  }
 }
 private wallFocus?:HTMLElement;
 setWallFocus(active?:HTMLElement):void{
  if(active===this.wallFocus)return;
  this.wallFocus=active;
  this.syncPresentation();
 }
 private syncPresentation():void{
  const full=document.fullscreenElement;
  const focus=this.wallFocus??(full?.classList.contains('monitor-tile')&&full.parentElement===this.root.parentElement?full:undefined);
  const shown=(view?:HTMLElement)=>!!view&&!view.hasAttribute('data-off-page')&&(!focus||focus===view);
  const primary=shown(this.root),secondary=shown(this.secondView?.root);
  this.page.setMonitorPanes(primary,secondary,this.presentationHidden||(!primary&&!secondary));
 }
 private markOffPage(view:HTMLElement,offPage:boolean):void{
  view.toggleAttribute('data-off-page',offPage);view.inert=offPage;
  if(offPage)(view===this.root?this.toolsActivity:this.secondView?.toolsActivity)?.hide();
 }
 setResourcePaused(paused:boolean,presentationHidden=false):boolean{
  this.presentationHidden=paused||presentationHidden;
  if(this.presentationHidden){this.toolsActivity.hide();this.secondView?.toolsActivity.hide();}
  this.syncPresentation();
  if(paused&&this.protectedWork)return false;
  if(this.resourcePaused===paused)return this.resourcePaused;
  this.resourcePaused=paused;
  if(paused){this.events=[];delete this.root.dataset.playing;this.hideQuality();}
  this.page.setMonitorPreviewPaused(paused);
  this.updateSecondaryActions();
  return paused;
 }
 private fullscreenButton=this.tool('画面全屏','fullscreen',()=>{void this.fullscreen();});
 private shotButton=this.tool('截图','snapshot',()=>{void this.snapshot(this.secondView?this.page.primaryVideo:undefined);});
 private recordButton=this.tool('开始录像','record',()=>{void this.record();});
 private soundButton=this.tool('打开声音','muted',()=>{void this.page.toggleSound();});
 private talkButton=this.tool('开始通话','microphone',()=>{void this.page.toggleTalk();});
 private talkGlyph=element('span','camera-talk-glyph');
 private qualityButton=button('流畅','monitor-tile-button monitor-quality-button',()=>{if(!this.qualityMenu.hidden){this.hideQuality();return;}this.qualityMenu.hidden=false;this.renderQuality();this.closeQualityListeners=dismissOutsideMenu(this.tools,this.qualityMenu,()=>this.hideQuality());this.qualityMenu.querySelector<HTMLButtonElement>('[aria-checked=true]')?.focus();});
 constructor(public device:Device,private reconnect:()=>void,private decoderFailed:(issue?:AppError)=>void,private actions:MonitorTileActions){
  this.page=new CameraPlayer(()=>this.actions.open(),{
   feedbackMonitor:()=>{
    const viewerId=this.actions.viewerId?.();
    return viewerId&&this.revision>=0?{viewerId,revision:this.revision}:undefined;
   },
   monitor:true,miniLens:actions.mini?.lensId,reopenQuality:()=>{if(!this.actions.mini&&!this.isBorrowed&&!this.protectedWork)this.reconnect();},
   cameraPower:api.cameraPower,changeCameraPower:api.changeCameraPower,
   cameraAuxiliary:api.cameraAuxiliary,changeCameraAuxiliary:api.changeCameraAuxiliary,
   cameraCare:api.cameraCare,cameraCareVideo:api.cameraCareVideo,
   cameraCareThumbnail:api.cameraCareThumbnail,saveCloudVideo:api.saveCloudVideo,
   cameraFeatures:async()=>this.features??{qualities:this.qualities,listen:false,talk:false,ptz:false,playback:false},
   startCamera:async()=>String(this.revision),stopCamera:async()=>{},readCamera:async(_c,id)=>this.actions.mini?this.actions.mini.read(Number(id)):this.events.splice(0),
   cameraCommand:async(_c,_id,operation)=>{
    const revision=Number(_id);
    if(revision!==this.revision||this.disposed)throw Error('摄像机会话已改变。');
    if(operation.kind==='talk'&&operation.enabled){
     const {talkEpoch}=this.page.audioControls;
     await this.actions.beforeTalk?.();
     const current=this.page.audioControls;
     if(!current.talkPending||current.talkEpoch!==talkEpoch||revision!==this.revision||this.disposed)throw Error('通话已取消。');
    }
    const tileCommand=operation.kind==='quality'||operation.kind==='record'||!this.isBorrowed&&(operation.kind==='listen'||operation.kind==='talk');
    let reply:CameraReply|undefined;
    try{
     reply=tileCommand?await this.actions.command(revision,operation as MonitorOperation):await this.actions.detailCommand?.(revision,operation);
    }catch(error){
     if(!this.actions.mini&&operation.kind==='quality'&&normalizeError(error).kind==='cameraQualityUncertain'&&revision===this.revision&&!this.disposed)this.reconnect();
     throw error;
    }
    if(revision!==this.revision||this.disposed)throw Error('摄像机会话已改变。');
    if(!reply)throw {kind:'staleContext',message:'请重新打开设备详情。',retryable:false};
    if(reply.state==='confirmed'&&operation.kind==='quality'){
     this.quality=operation.quality;this.page.syncControls(this.quality,this.recording);this.updateButtons();
    }
    return reply;
   },cameraMicrophone:async(_c,id,packet)=>{
    const revision=Number(id);
    if(revision!==this.revision||this.disposed||!this.actions.microphone)throw Error('对讲连接已关闭。');
    await this.actions.microphone(revision,packet);
   },
   cameraScreenshot:(_c,_id,png)=>this.actions.screenshot(this.revision,png),
  },issue=>this.fail(issue));
  this.root.dataset.did=device.did;this.label.textContent=actions.label??device.name;this.page.video.setAttribute('aria-label',device.name+'实时画面');
  this.spinner.setAttribute('aria-hidden','true');this.text.setAttribute('role','status');
  this.retry=button('重新连接','monitor-retry',()=>{void this.retryConnection();});this.state.append(this.spinner,this.text,this.retry);
  this.qualityButton.setAttribute('aria-description','切换画质');this.qualityButton.setAttribute('aria-label','切换画质');this.qualityButton.setAttribute('aria-expanded','false');this.qualityButton.setAttribute('aria-haspopup','menu');
  this.soundButton.classList.add('monitor-audio-button');this.talkButton.classList.add('monitor-audio-button');this.talkGlyph.append(...this.talkButton.childNodes);this.talkButton.append(this.talkGlyph);
  this.tools.setAttribute('role','toolbar');this.tools.setAttribute('aria-label','摄像头工具');this.tools.append(this.fullscreenButton,this.shotButton,this.recordButton,this.soundButton,this.talkButton,this.qualityButton);
  this.qualityMenu.hidden=true;this.qualityMenu.setAttribute('role','menu');this.qualityMenu.setAttribute('aria-label','视频画质');this.recordingMark.hidden=true;
  this.root.tabIndex=0;this.root.setAttribute('aria-label',device.name+'，双击打开设备详情');
  this.footer.append(this.label,this.tools);this.root.append(deviceSurfaces(this.page.stage),this.footer,this.state,this.recordingMark,this.talkingMark,this.qualityMenu);
  this.root.addEventListener('dblclick',event=>{if(this.isFullscreen||(event.target as Element).closest('button,.monitor-quality-menu'))return;event.preventDefault();this.actions.open();});
  this.root.addEventListener('keydown',event=>{if(event.key==='Enter'&&event.target===this.root&&!this.isFullscreen){event.preventDefault();this.actions.open();}else if(event.key==='Escape'&&!this.qualityMenu.hidden){event.preventDefault();event.stopPropagation();this.hideQuality();this.qualityButton.focus();}});
  this.root.addEventListener('pointerleave',e=>{if(!directInput(e)&&!this.qualityMenu.contains(document.activeElement))this.hideQuality();});
  this.root.addEventListener('pointerdown',event=>{if(!(event.target as Element).closest('.monitor-tile-tools,.monitor-quality-menu'))this.hideQuality();});
  this.root.addEventListener('focusout',event=>{if(!this.root.contains(event.relatedTarget as Node|null))this.hideQuality();});
  document.addEventListener('fullscreenchange',this.fullscreenChanged);
  this.page.stage.addEventListener('camera-recording-state',event=>{const detail=(event as CustomEvent<{recording:boolean;text:string}>).detail;this.recording=detail.recording;this.recordingMark.textContent=detail.text;this.updateButtons();});
  this.page.stage.addEventListener('camera-recording-saved',event=>this.mediaSaved((event as CustomEvent<SavedCameraMedia>).detail));
  this.page.stage.addEventListener('camera-lens-change',()=>{this.updateLabels();this.updateButtons();});
  this.page.stage.addEventListener('camera-live-role',()=>this.updateButtons());
  this.page.stage.addEventListener('camera-audio-state',()=>this.updateAudioButtons());
  this.page.stage.addEventListener('camera-frame',event=>this.onFrame((event as CustomEvent<CameraFrameNotice>).detail));
  this.page.stage.addEventListener('camera-lens-unavailable',()=>{
   if(!this.page.primaryFramePresented)delete this.root.dataset.playing;
   if(this.page.primaryLensFailed)this.state.hidden=true;
   this.updateSecondaryFrame();this.updateButtons();
  });
  this.status(device.online?'connecting':'offline');
  this.updateButtons();
 }
 private tool(label:string,glyph:CameraOutlineIcon,run:()=>void):HTMLButtonElement{return monitorTool(label,glyph,run);}
 private get isFullscreen():boolean{return this.viewIsFullscreen(this.root);}
 private viewIsFullscreen(view:HTMLElement):boolean{return document.fullscreenElement===view||view.hasAttribute('data-wall-fullscreen');}
 private paintFullscreen(view:HTMLElement,control:HTMLButtonElement):void{
  const full=this.viewIsFullscreen(view),label=full?'退出画面全屏':'画面全屏';
  control.setAttribute('aria-label',label);control.setAttribute('aria-description',label);control.setAttribute('aria-pressed',String(full));
 }
 private fullView?:HTMLElement;
 private readonly moveByKey=(event:KeyboardEvent):void=>{
  const direction=event.key==='ArrowLeft'?'left':event.key==='ArrowRight'?'right':
   event.key==='ArrowUp'?'up':event.key==='ArrowDown'?'down':undefined;
  if(!direction||event.defaultPrevented||event.repeat||event.isComposing||event.altKey||event.ctrlKey||event.metaKey||event.shiftKey||
   this.actions.mini||this.disposed||this.busy||this.isBorrowed||this.qualityWriting||this.resourcePaused||this.presentationHidden||
   this.failed||this.fullView!==this.root||!this.viewIsFullscreen(this.root)||this.root.inert||!this.root.isConnected||
   this.root.dataset.state!=='live'||!this.page.canStepMonitorLens||!hasMediaFrame(this.page.primaryVideo)||
   !this.qualityMenu.hidden||document.hidden||Array.from(document.querySelectorAll<HTMLElement>('dialog[open],[role="dialog"],[role="menu"]'))
    .some(panel=>panel.getClientRects().length>0&&getComputedStyle(panel).visibility==='visible'))return;
  const interactive='button,input,textarea,select,a[href],[contenteditable]:not([contenteditable="false"]),[role="button"],[role="slider"],[role="combobox"]';
  if(document.activeElement?.closest(interactive)||event.target instanceof Element&&event.target.closest(interactive))return;
  event.preventDefault();
  const revision=this.revision;
  void this.perform(async()=>{await this.actions.command(revision,{kind:'ptz',direction});});
 };
 private fullscreenChanged=()=>{
  this.syncPresentation();
  const next=this.orderedViews.find(view=>this.viewIsFullscreen(view));
  if(next!==this.fullView){
   document.removeEventListener('keydown',this.moveByKey);
   this.fullView=next;
   if(next===this.root&&!this.actions.mini)document.addEventListener('keydown',this.moveByKey);
   if(this.orderedViews.some(v=>v.hasAttribute('data-touch-tools')))this.hideQuality();
   this.toolsActivity.resetTouch();this.secondView?.toolsActivity.resetTouch();
  }
  this.paintFullscreen(this.root,this.fullscreenButton);
  if(this.secondView)this.paintFullscreen(this.secondView.root,this.secondView.fullscreen);
  this.zoom.sync();this.secondView?.zoom.sync();
 };
 setWallFullscreen(view:HTMLElement,value:boolean):void{view.toggleAttribute('data-wall-fullscreen',value);this.fullscreenChanged();}
 private async fullscreen(view=this.root):Promise<void>{try{if(document.fullscreenElement===view)await document.exitFullscreen();else if(!this.actions.fullscreenInWall(view))await view.requestFullscreen();}catch(error){if(!this.disposed)this.showNotice(normalizeError(error).message);}}
 get orderedViews():HTMLElement[]{return this.secondView?[this.root,this.secondView.root]:[this.root];}
 private get secondaryLens(){return monitorLenses(this.device).find(lens=>lens.id!==0);}
 setSplitLenses(enabled:boolean):boolean{
  const lens=this.secondaryLens;
  if(enabled&&lens){
   if(this.secondView)return false;
   const root=element('section','monitor-tile monitor-secondary-tile');
   root.dataset.monitorOrderId=monitorLensKey(this.device.did,lens.id);
   const label=element('span','monitor-name');
   const fullscreen=this.tool('画面全屏','fullscreen',()=>{void this.fullscreen(root);});
   const shot=this.tool('截图','snapshot',()=>{
    const video=this.page.monitorSecondaryVideo;
    if(video)void this.snapshot(video);
   });
   const record=this.tool('开始录像','record',()=>{
    const activeLens=this.secondaryLens;
    if(activeLens)void this.record(activeLens.id);
   });
   const tools=element('div','monitor-tile-tools camera-toolbar-motion',fullscreen,shot,record);
   tools.setAttribute('role','toolbar');tools.setAttribute('aria-label','副镜头工具');
   root.tabIndex=0;
   root.addEventListener('dblclick',event=>{
    if(this.viewIsFullscreen(root)||(event.target as Element).closest('button'))return;
    event.preventDefault();this.actions.open(root);
   });
   root.addEventListener('keydown',event=>{
    if(event.key==='Enter'&&event.target===root&&!this.viewIsFullscreen(root)){event.preventDefault();this.actions.open(root);}
   });
   root.append(element('div','monitor-tile-footer',label,tools));
   this.markOffPage(root,this.root.hasAttribute('data-off-page'));this.root.after(root);
   const zoom=new CameraFullscreenZoom(root,()=>this.viewIsFullscreen(root)?this.page.monitorSecondaryVideo:undefined,()=>this.secondView?.toolsActivity.toggle());
   this.secondView={root,label,shot,record,fullscreen,zoom,toolsActivity:this.bindTools(root)};
   this.root.dataset.lensId='0';
   this.page.setMonitorLensHost(root);
  }else{
   if(!this.secondView)return false;
   const root=this.secondView.root;
   this.secondView.toolsActivity.dispose();
   this.secondView.zoom.close();
   const restoreFocus=!this.disposed&&root.contains(document.activeElement);
   if(document.fullscreenElement===root)void document.exitFullscreen().catch(()=>{});
   this.page.setMonitorLensHost();
   root.remove();
   this.secondView=undefined;delete this.root.dataset.lensId;
   if(restoreFocus)this.root.focus({preventScroll:true});
  }
  if(this.page.primaryFramePresented)this.paintPrimaryFrame();
  else if(this.root.dataset.playing==='true'){
   delete this.root.dataset.playing;
   if(!this.page.primaryLensFailed)this.status('connecting');
  }
  this.updateSecondaryFrame();
  this.updateLabels();this.updateButtons();this.fullscreenChanged();
  return true;
 }
 private miniLensLabelId?:number;
 private updateLabels():void{
  const name=this.actions.label??this.device.name,lens=this.secondaryLens;
  this.miniLensLabelId=this.actions.mini?this.page.primaryLensId:undefined;
  const lenses=this.features?.lenses;
  const caption=this.secondView?monitorLenses(this.device).find(l=>l.id===0)?.label??'主镜头'
   :this.actions.mini&&lenses&&lenses.length>1?lenses.find(l=>l.id===this.miniLensLabelId)?.label:undefined;
  const primary=caption?name+' · '+caption:name;
  if(this.label.textContent!==primary)this.label.textContent=primary;
  const primaryName=this.actions.mini?this.device.name+'，双击全屏':`${this.secondView?primary:this.device.name}，双击打开设备详情`;
  if(this.root.getAttribute('aria-label')!==primaryName)this.root.setAttribute('aria-label',primaryName);
  if(this.secondView&&lens){
   const caption=`${name} · ${lens.label}`;
   const view=this.secondView.root,accessibleName=`${caption}，双击打开设备详情`;
   if(this.secondView.label.textContent!==caption)this.secondView.label.textContent=caption;
   if(view.dataset.did!==this.device.did)view.dataset.did=this.device.did;
   if(view.dataset.lensId!==String(lens.id))view.dataset.lensId=String(lens.id);
   if(view.getAttribute('aria-label')!==accessibleName)view.setAttribute('aria-label',accessibleName);
  }
 }
 private hideQuality():void{this.closeQualityListeners?.();this.closeQualityListeners=undefined;this.qualityMenu.hidden=true;this.qualityButton.setAttribute('aria-expanded','false');}
 dismissOverlay():boolean{if(this.qualityMenu.hidden)return this.page.dismissPopup();this.hideQuality();this.qualityButton.focus();return true;}
 private updateButtons():void{
  this.updateAudioButtons();
  if(!this.qualityWriting){const label=this.page.qualityButtonLabel(this.quality),span=this.qualityButton.querySelector('span');if(span){if(span.textContent!==label)span.textContent=label;}else this.qualityButton.replaceChildren(element('span','',label));const title=`切换画质：${label}`;if((this.qualityButton.getAttribute('aria-description')??'')!==title)this.qualityButton.setAttribute('aria-description',title);if(this.qualityButton.getAttribute('aria-label')!==title)this.qualityButton.setAttribute('aria-label',title);}
  if(!this.qualityMenu.hidden){
   const options=cameraQualityOptions(this.page.qualityProfiles,this.page.qualitySizes()),choices=[...this.qualityMenu.querySelectorAll<HTMLButtonElement>('[data-quality]')];
   if(options.length!==choices.length||options.some((q,i)=>q.id!==choices[i]?.dataset.quality)){this.renderQuality();}
   else for(const [i,choice]of choices.entries()){const q=options[i],span=choice.querySelector('span');if(span&&span.textContent!==q.label)span.textContent=q.label;syncAttribute(choice,'aria-checked',String(q.id===this.quality||q.aliases.includes(this.quality)));}
  }
  if(this.retry)syncButtonState(this.retry,this.busy||this.root.dataset.state==='closed'&&!!this.device.sharedReadOnly);
  const ready=this.root.dataset.playing==='true'&&!this.failed;
  const primaryFrame=hasMediaFrame(this.page.primaryVideo);
  syncButtonState(this.shotButton,this.busy||!ready||!(this.secondView?primaryFrame:this.page.hasDecodedVideo));
  syncButtonState(this.qualityButton,this.busy||this.recording||!ready||!this.qualities.length||!this.page.canSwitchLiveQuality);
  const secondaryRecording=this.secondaryRecording;
  this.updateRecordButton(this.recordButton,this.recording&&!secondaryRecording,ready&&primaryFrame);
  this.updateSecondaryActions();
  const markHost=secondaryRecording?this.secondView!.root:this.root;
  if(this.recordingMark.parentElement!==markHost)markHost.append(this.recordingMark);
  const hideRecording=!this.recording||this.isBorrowed;
  if(this.recordingMark.hidden!==hideRecording)this.recordingMark.hidden=hideRecording;
 }
 private get secondaryRecording():boolean{
  return !!this.secondView&&this.recording&&this.page.controls.recordingLens===this.secondaryLens?.id;
 }
 private updateRecordButton(control:HTMLButtonElement,recording:boolean,ready:boolean):void{
  paintMonitorRecord(control,recording,this.page.videoOnly||this.busy||this.resourcePaused||this.isBorrowed||this.qualityWriting||
    (this.recording?!recording:!ready));
 }
 private updateSecondaryActions():void{
  if(!this.secondView)return;
  const ready=hasMediaFrame(this.page.monitorSecondaryVideo);
  const disabled=this.busy||this.resourcePaused||!ready;
  if(this.secondView.shot.disabled!==disabled)this.secondView.shot.disabled=disabled;
  this.updateRecordButton(this.secondView.record,this.secondaryRecording,ready);
 }
 private updateAudioButtons():void{
  if(!this.page)return;const state=this.page.audioControls;
  const hideTalk=!state.talking||state.talkPending;
  if(this.talkingMark.hidden!==hideTalk)this.talkingMark.hidden=hideTalk;
  const sound=state.listening?'on':'off';if(this.soundButton.dataset.sound!==sound){this.soundButton.dataset.sound=sound;this.soundButton.replaceChildren(cameraSoundIcon(state.listening));}
  syncAudioButton(this.soundButton,state.soundDisabled,state.soundPending,state.listening,state.listening?'关闭声音':'打开声音');
  const talk=state.talking?'on':'off';if(this.talkButton.dataset.talk!==talk){this.talkButton.dataset.talk=talk;this.talkGlyph.replaceChildren(cameraOutlineIcon('microphone'));}
  syncAudioButton(this.talkButton,state.talkDisabled,state.talkPending,state.talking,state.talkLabel);
  this.talkButton.classList.toggle('is-speaking',state.speaking);
 }
 private showNotice(message:string):void{this.root.setAttribute('aria-description',message);}
 private mediaSaved(file:SavedCameraMedia):void{this.showNotice(file.kind==='screenshot'?'截图已保存':'录像已保存');showCameraMediaSaved(this.root,file);}
 private async perform(run:()=>Promise<void>):Promise<void>{if(this.busy||this.disposed)return;const epoch=++this.actionEpoch;this.busy=true;this.updateButtons();try{await run();}catch(error){if(epoch===this.actionEpoch&&!this.disposed)this.showNotice(normalizeError(error).message);}finally{if(epoch===this.actionEpoch&&!this.disposed){this.busy=false;this.updateButtons();}}}
 private async wakeCamera():Promise<void>{const context=this.actions.context;if(!context)return;await this.perform(async()=>{const state=await api.cameraPower(context);if(!state.writable||state.awake===null)throw Error(state.reason??'当前不能唤醒此摄像机。');await api.changeCameraPower(context,true,state.awake);});}
 private async snapshot(video?:HTMLVideoElement):Promise<void>{if(video?!hasMediaFrame(video):!this.page.hasDecodedVideo)return;const epoch=this.actionEpoch+1,revision=this.revision;await this.perform(async()=>{const file=await this.actions.screenshot(revision,video?captureCameraLens(video):this.page.screenshotPixels());if(epoch===this.actionEpoch&&!this.disposed&&file)this.mediaSaved(file);});}
 private async record(lensId?:number):Promise<void>{
  const control=lensId===undefined?this.recordButton:this.secondView?.record;
  if(!control||control.disabled)return;
  const requestedLens=this.secondView?lensId??this.page.primaryLensId:undefined;
  await this.perform(()=>this.page.toggleRecord(requestedLens));
 }
 private renderQuality():void{
  this.qualityButton.setAttribute('aria-expanded',String(!this.qualityMenu.hidden));
  renderMonitorQuality(this.qualityMenu,this.page.qualityProfiles,this.quality,id=>{void this.changeQuality(id);},this.page.qualitySizes());
 }
 private async changeQuality(quality:string):Promise<void>{
  this.hideQuality();if(this.recording||!this.page.canSwitchLiveQuality||!this.qualities.some(q=>q.id===quality))return;
  this.pendingQuality=quality;this.qualityButton.replaceChildren(element('span','',this.page.qualityButtonLabel(quality)));
  if(this.qualityWriting)return;this.qualityWriting=true;const epoch=this.actionEpoch,revision=this.revision;this.qualityButton.setAttribute('aria-busy','true');this.updateButtons();
  try{
   while(this.pendingQuality!==undefined&&epoch===this.actionEpoch&&!this.disposed){
    const next=this.pendingQuality;this.pendingQuality=undefined;
    this.page.beginQualityChange(next);
    try{
     const reply=await this.actions.command(revision,{kind:'quality',quality:next});
     if(epoch!==this.actionEpoch)return;
     if(reply.state==='confirmed'){
      this.quality=next;this.page.confirmQualityChange(next);this.page.syncControls(this.quality,this.recording);
     }
     else this.page.cancelQualityChange();
    }catch(error){
     if(epoch!==this.actionEpoch)return;
     this.page.cancelQualityChange();
     if(normalizeError(error).kind==='cameraQualityUncertain'){this.pendingQuality=undefined;if(!this.actions.mini)this.reconnect();else this.showNotice(normalizeError(error).message);}
    }
   }
  }
  finally{if(epoch===this.actionEpoch){this.qualityWriting=false;this.qualityButton.setAttribute('aria-busy','false');this.qualityButton.replaceChildren(element('span','',this.page.qualityButtonLabel(this.quality)));this.updateButtons();}}
 }

 get routeRevision():number{return this.revision;}
 get isBorrowed():boolean{return !!this.poster;}
 takeView():HTMLElement {
  if(!this.poster){const image=document.createElement('img');image.className='monitor-last-frame';image.alt='';if(this.page.hasDecodedVideo)try{image.src='data:image/png;base64,'+this.page.screenshotPixels();}catch{/* Retain black placeholder when no frame is available. */}this.poster=image;this.root.prepend(image);}
  this.page.setMonitorPresentation(false);this.page.syncControls(this.quality,this.recording);return this.page.stage;
 }
 returnView():void{this.page.activatePower(false);this.page.setMonitorPresentation(true);if(this.disposed)return;this.root.prepend(this.page.stage);this.poster?.remove();this.poster=undefined;this.quality=this.page.controls.quality;this.recording=this.page.controls.recording;this.updateButtons();}
 update(row:MonitorRow):void {
  if(this.resourcePaused)return;
  if(this.disposed||row.revision<this.revision)return;
  if(row.revision>this.revision){++this.actionEpoch;this.busy=false;this.qualityWriting=false;this.pendingQuality=undefined;this.recording=false;this.hideQuality();this.disposePlayer();this.page.dispose();this.revision=row.revision;this.quality=row.preferredQuality??'sd';this.failed=false;delete this.root.dataset.decoderFailed;this.root.dataset.decodedFrames='0';}
  if(row.qualities)this.qualities=row.qualities;if(row.features){this.features=row.features;this.page.applyFeatures(row.features);}
  this.updateLabels();
  syncAttribute(this.root,'data-revision',String(row.revision));
  if(row.timings)syncAttribute(this.root,'data-startup-timings',JSON.stringify(row.timings));
  const unavailable=['offline','closed','error'].includes(row.state),context=this.actions.context??{homeId:'monitor',generation:1,did:this.device.did};
  const viewKey=JSON.stringify([this.revision,this.device.name,this.device.online,unavailable]);if(this.viewKey!==viewKey){this.viewKey=viewKey;this.page.update(context,this.device,{loading:unavailable});}this.page.syncControls(this.quality,this.recording);
  if(this.secondView&&this.fullView===this.secondView.root)this.secondView.zoom.sync();
  if(unavailable){
   this.disposePlayer();
   const issue=row.error??undefined;
   const stamp=JSON.stringify([row.revision,row.state,issue?.kind,issue?.cameraDiagnostic?.stage,issue?.cameraDiagnostic?.businessCode]);
   this.page.unavailable(row.state,issue,this.lastFeedbackError!==stamp);
   this.lastFeedbackError=stamp;
   this.status(row.state,issue);return;
  }
  this.lastFeedbackError=undefined;
  if(this.failed)return;
  const cloud=this.page.controls.mode==='cloud';
  if(cloud)this.events.length=0;
  for(const event of row.events){
   if(event.state==='authenticated'){
    this.page.applySessionTransport(event.evidence);
    if(!this.page.canSwitchLiveQuality)this.hideQuality();
   }
   if(event.file&&!event.error)this.mediaSaved(event.file);
   if(event.file||event.state==='recording-stopped')this.recording=false;
   if(event.state==='recording')this.recording=true;
   if(event.state==='operation-error'&&event.error)this.showNotice(event.error.message);
   if(!cloud)this.events.push(event);
  }
  if(this.root.dataset.playing!=='true'&&!this.page.primaryLensFailed&&
     (this.secondView||!this.page.liveFramePresented))this.status('connecting');
  else{syncAttribute(this.root,'data-state',row.state);this.updateButtons();}
 }
 private onFrame({lensId,count}:CameraFrameNotice):void{
  if(this.disposed||this.failed||this.resourcePaused)return;
  if(lensId!==this.page.primaryLensId){
   if(this.secondView){this.secondView.root.dataset.decodedFrames=String(count);this.updateSecondaryFrame();}
   else if(!this.page.primaryFramePresented)this.state.hidden=true;
   return;
  }
  if(this.actions.mini&&this.miniLensLabelId!==lensId)this.updateLabels();
  this.root.dataset.decodedFrames=String(count);
  this.paintPrimaryFrame();
 }
 private updateSecondaryFrame():void{
  if(!this.secondView)return;
  const video=this.page.monitorSecondaryVideo,view=video&&mediaView(video);
  this.secondView.root.toggleAttribute('data-monitor-widescreen',!!view&&isMonitorWidescreen(view.videoWidth,view.videoHeight));
  this.updateSecondaryActions();
 }
 private paintPrimaryFrame():void{
  const data=this.root.dataset,ready=data.playing==='true';
  data.firstFrameMs??=(performance.now()-this.openedAt).toFixed(1);
  const view=mediaView(this.page.primaryVideo),width=String(view.videoWidth),height=String(view.videoHeight);
  const changed=data.videoWidth!==width||data.videoHeight!==height;
  if(changed){data.videoWidth=width;data.videoHeight=height;}
  this.root.toggleAttribute('data-monitor-widescreen',isMonitorWidescreen(view.videoWidth,view.videoHeight));
  if(!ready){data.playing='true';this.state.hidden=true;this.page.setMonitorDeviceUnavailable(false);}
  if(!ready||changed)this.updateButtons();
 }
 private async retryConnection():Promise<void>{
  if(this.actions.mini){this.reconnect();return;}
  if(this.root.dataset.state==='closed'){await this.wakeCamera();return;}
  if(this.playingElsewhere&&this.actions.context){
   const revision=this.revision;
   if(await api.focusCameraView(this.actions.context).catch(()=>false)||this.disposed||this.revision!==revision)return;
  }
  this.reconnect();
 }
 private status(state:string,issue?:AppError):void {
  const playingElsewhere=issue?.kind==='cameraInUse';
  const unavailable=['offline','closed','error'].includes(state);
  this.playingElsewhere=playingElsewhere;
  const message=playingElsewhere?'摄像机正在另一个窗口播放':state==='offline'?'摄像机离线':state==='closed'?'摄像机休眠中':state==='error'?cameraViewMessage(issue,'无法连接摄像机。'):this.page.waitingForDecoder?DECODER_WAITING:'';
  if(this.text.textContent!==message)this.text.textContent=message;
  const hideRetry=!['error','closed'].includes(state)||(!this.actions.mini&&issue?.retryable===false&&!playingElsewhere);
  if(this.text.hidden!==!message)this.text.hidden=!message;
  if(this.spinner.hidden!==(state!=='connecting'))this.spinner.hidden=state!=='connecting';
  if(this.retry.hidden!==hideRetry)this.retry.hidden=hideRetry;
  if(this.state.hidden)this.state.hidden=false;
  this.page.setMonitorDeviceUnavailable(unavailable);
  const retryText=this.actions.mini?'重新连接':playingElsewhere?'查看播放窗口':state==='closed'?'唤醒摄像机':'重新连接';
  if(this.retry.textContent!==retryText)this.retry.textContent=retryText;
  syncAttribute(this.root,'data-state',state);
  if(unavailable){++this.actionEpoch;this.busy=false;this.qualityWriting=false;this.pendingQuality=undefined;this.recording=false;this.hideQuality();}this.updateButtons();
 }
 private fail(issue?:AppError):void {if(this.disposed||this.failed)return;this.failed=true;this.disposePlayer();this.status('error',issue);this.root.dataset.decoderFailed='true';this.decoderFailed(issue);}
 private disposePlayer():void{this.viewKey='';this.events=[];this.page.stop();delete this.root.dataset.playing;this.root.removeAttribute('data-monitor-widescreen');}

 dispose():void{document.removeEventListener('keydown',this.moveByKey);this.disposed=true;++this.actionEpoch;this.toolsActivity.dispose();this.hideQuality();clearCameraMediaToast(this.root);document.removeEventListener('fullscreenchange',this.fullscreenChanged);if(document.fullscreenElement===this.root)void document.exitFullscreen().catch(()=>{});this.setSplitLenses(false);this.zoom.close();this.disposePlayer();this.page.dispose();this.poster?.remove();this.root.remove();}
}
