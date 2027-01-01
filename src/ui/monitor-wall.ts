import {monitorGridView,monitorHomePicker,monitorPager,monitorSplitMenu,monitorTool,sizeMonitorGrid} from './camera-control-view';
import {api} from '../api';
import {nativeFullscreen,setNativeFullscreen} from '../desktop-fullscreen';
import {bindHorizontalSwipe} from './touch-swipe';
import {isTauri} from '@tauri-apps/api/core';
import {MonitorConnection,monitorEligible,type MonitorContext,type MonitorRow,type MonitorTransport} from '../monitor';
import {monitorPresets,monitorPresetKey,monitorPresetLimit,readMonitorPreset,writeMonitorPreset,type MonitorPreset} from '../monitor-layout';
import type {Device,HomeSnapshot,MonitorHome} from '../types';
import {element} from './dom';
import {Tile} from './monitor-tile';
import {deviceOpeningStage} from './device-loading';
import {dismissOnBackdrop,dismissOutsideMenu} from './dialog-dismiss';
import {enter} from './motion';
import './monitor-wall.css';
import {monitorMembers,type MonitorCatalog} from '../monitor-catalog';
import {monitorPaneExcluded,monitorPanes,orderMonitorPanes} from '../monitor-panes';
import {moveDeviceIds} from '../local-preferences';
import {MonitorReorder} from './monitor-reorder';
import {normalizeError} from '../logic';
type WallScope=Pick<MonitorContext,'allHomes'|'memberHomes'|'homeNames'|'displayHomeId'>;
export interface WallOrdering {
 ids:readonly string[];
 commit?:(before:readonly string[],after:readonly string[])=>void;
}
type WallSelection={snapshot:HomeSnapshot;excluded:readonly string[];scope?:WallScope;account?:string;ordering?:WallOrdering;
 catalog?:{view:MonitorCatalog;displayHomeId?:string}};
type MonitorDetailView={tile:Tile;revision:number;root:HTMLDialogElement;returnTo:HTMLElement};

let windowTransition=Promise.resolve();
export function settleMonitorWindow():Promise<void>{return windowTransition;}
function monitorWindow(enabled:boolean,error:(e:unknown)=>void,startupTicket?:string){if(isTauri())windowTransition=windowTransition.catch(()=>{}).then(()=>api.monitorWindow(enabled,startupTicket)).catch(error);}


export class MonitorWall {
 readonly root=element('main','monitor-wall');private grid=monitorGridView();private empty=element('div','monitor-empty','当前家庭暂无可显示的摄像头');
 private tiles=new Map<string,Tile>();private connection:MonitorConnection;private key='';private context?:MonitorContext;private paused=false;private presentationHidden=false;private enabled=false;private observer:ResizeObserver;
 private detail?:MonitorDetailView&{leaseId:string;closing?:boolean};
 private detailOpening?:MonitorDetailView;
 private detailEpoch=0;
 private detailClosing:Promise<void>=Promise.resolve();
 private selection?:WallSelection;
 private groupKey='';private order:string[]=[];
 private views=new Map<string,HTMLElement>();
 private reorderDeferred=false;
 private reorder=new MonitorReorder(this.grid,{
  ids:()=>this.pageIds(this.order),
  nodes:id=>{const view=this.views.get(id);return view?[view]:[];},
  canStart:()=>this.canReorder(),
  commit:(before,_after,from,to)=>this.reorderPage(before,from,to),
  keyboardTarget:(id,key,node)=>this.orderNeighbor(id,key,node),
  ended:dragged=>{
   if(this.reorderDeferred){this.reorderDeferred=false;this.refreshSelection();}
   else if(dragged){this.updateLensViews();this.layout();}
  },
  ignore:'button,.monitor-tile-tools,.monitor-quality-menu,.monitor-retry,.camera-lens-swap,.monitor-pagination,.monitor-split-menu',
 });
 private cancelSwipe:()=>void;
 private page=0;private pageCount=0;
 private presetKey?:string;private preferredPreset?:MonitorPreset;private maxPreset:MonitorPreset=1;private preset:MonitorPreset=1;
 private deferredRoster=false;
 private fullscreenTile?:{tile:Tile;view:HTMLElement;events:AbortController};
 private splitMenu?:{node:HTMLElement;returnTo:HTMLElement;x:number;y:number;cleanup:()=>void};
 private renewTimer?:ReturnType<typeof setTimeout>;
 private homePicker?:ReturnType<typeof monitorHomePicker>;
 private switchingHome=false;
 private splitLenses=false;
 private preferSplitLenses=false;
 private startupTicket?:string;
 private manualStart=false;
 private pager=monitorPager(delta=>this.showPage(this.page+delta));
 constructor(private exit:()=>void,private error:(error:unknown)=>void,transport:MonitorTransport={create:api.createMonitor,read:api.readMonitor,retry:api.retryMonitor,stop:api.stopMonitor,command:api.monitorCommand,screenshot:api.monitorScreenshot,detailOpen:api.monitorDetailOpen,detailCommand:api.monitorDetailCommand,microphone:api.monitorMicrophone,detailClose:api.monitorDetailClose},private surface:'inline'|'window'='inline'){
  this.connection=new MonitorConnection(transport,rows=>this.apply(rows),error=>this.connectionError(error),row=>{
   const detail=this.detail;
   return detail?.tile.device.did===row.did&&detail.revision===row.revision&&detail.tile.page.acceleratedReplay;
  });
  const leave=monitorTool('退出监控全屏','fullscreen',()=>{
   if(this.fullscreenTile||!nativeFullscreen()||this.detail||this.detailOpening)return;
   for(const tile of this.tiles.values())tile.clearTools();
   void setNativeFullscreen(false).catch(this.error);
  });
  leave.classList.add('monitor-wall-exit');
  this.cancelSwipe=bindHorizontalSwipe(this.grid,()=>{
   if(!this.canSwipe())return;
   const key=this.key,page=this.page,preset=this.preset;
   return delta=>{
    if(this.key!==key||this.page!==page||this.preset!==preset||!this.canSwipe())return;
    this.showPage(page+delta);
   };
  });
  this.root.append(this.grid,this.empty,this.pager.root,leave);this.root.setAttribute('aria-label','监控模式');
  this.root.tabIndex=0;
  this.root.addEventListener('contextmenu',event=>{
   if((event.target as Element).closest('.monitor-detail'))return;
   event.preventDefault();this.openSplitMenu(event.clientX,event.clientY,event.target as HTMLElement);
  });
  this.root.addEventListener('keydown',event=>{
   if(event.key!=='ContextMenu'&&!(event.shiftKey&&event.key==='F10'))return;
   const target=event.target as HTMLElement;
   if(target.closest('.monitor-detail,.monitor-split-menu'))return;
   event.preventDefault();const box=target.getBoundingClientRect();this.openSplitMenu(box.left+12,box.top+12,target);
  });
  this.observer=new ResizeObserver(()=>this.layout());
 }
 get active():boolean{return this.enabled;}
 setStartupTicket(ticket?:string):void{this.startupTicket=ticket;this.manualStart=ticket===undefined;}
 get canSwitchHome():boolean{return !this.paused&&!this.reorder.engaged&&!this.pageBusy();}
 cancelOrderGesture():boolean{return this.reorder.cancel();}
 private canReorder():boolean {
  return !!this.selection?.ordering?.commit&&this.enabled&&!this.paused&&!this.switchingHome&&
   !this.fullscreenTile&&!this.detail&&!this.detailOpening&&!this.splitMenu&&
   (!document.fullscreenElement||document.fullscreenElement.contains(this.root))&&this.pageIds(this.order).length>=2;
 }
 private pageIds(order:readonly string[]):string[]{const start=this.page*this.preset;return order.slice(start,start+this.preset);}
 private orderNeighbor(id:string,key:string,node:HTMLElement):string|undefined{
  const horizontal=key==='ArrowLeft'||key==='ArrowRight',sign=key==='ArrowLeft'||key==='ArrowUp'?-1:1;
  const from=node.getBoundingClientRect();
  let best: {id:string;distance:number;offset:number}|undefined;
  for(const candidate of this.pageIds(this.order)){
   if(candidate===id)continue;
   const view=this.views.get(candidate);
   if(view){
    const to=view.getBoundingClientRect();
    const x=(to.left+to.width/2)-(from.left+from.width/2),y=(to.top+to.height/2)-(from.top+from.height/2);
    const distance=(horizontal?x:y)*sign,offset=Math.abs(horizontal?y:x);
    if(distance<=0)continue;
    if(!best||offset<best.offset||offset===best.offset&&distance<best.distance)best={id:candidate,distance,offset};
   }
  }
  return best?.id;
 }
 private reorderPage(before:readonly string[],from:string,to:string):void {
  const selection=this.selection,ordering=selection?.ordering;
  if(!selection||!ordering?.commit)return;
  const available=this.selectedPanes(selection).map(pane=>pane.id);
  const current=this.pageIds(orderMonitorPanes(available,ordering.ids)),original=new Set(before);
  if(current.length!==original.size||current.some(id=>!original.has(id)))return;
  const next=moveDeviceIds(current,from,to);
  if(next)ordering.commit(current,next);
 }
 get blocksSuspension():boolean{return !!this.detailOpening||!!this.detail?.closing||[...this.tiles.values()].some(tile=>tile.blocksSuspension);}
 setHomeChoices(homes:readonly MonitorHome[],current:string|null,allowAll:boolean,
  select:(homeId:string|null)=>void,switching=false):void{
  const actions=document.querySelector('.desktop-monitor-actions');
  if(!actions)return;
  if(!this.homePicker){this.homePicker=monitorHomePicker();actions.append(this.homePicker.root);}
  this.switchingHome=switching;
  this.homePicker.update(homes,current,allowAll,select);
  this.homePicker.setBlocked(switching||!this.canSwitchHome);
 }
 updateAll(view:MonitorCatalog,displayHomeId?:string,account=view.scope,ordering?:WallOrdering):void {
  const split=this.enabled?this.splitLenses:this.preferSplitLenses;
  const members=monitorMembers(view,displayHomeId,undefined,split);
  const excluded=members.flatMap(({device,excludedIds})=>
   monitorPanes(device,true).filter(pane=>monitorPaneExcluded(device,pane.selection,excludedIds)).map(pane=>pane.selection)
    .concat(excludedIds.includes(device.did)?[device.did]:[]));
  const memberHomes=Object.fromEntries(members.map(({home,device})=>[device.did,home.id]));
  const homeNames=displayHomeId?undefined:Object.fromEntries(members.map(({home})=>[home.id,home.name]));
  const homeId=displayHomeId??view.homes[0]?.home.id??'';
  const savedOrder=displayHomeId===undefined?view.deviceOrder:view.homes.find(row=>row.home.id===displayHomeId)?.deviceOrder;
  this.empty.textContent=view.incomplete&&!members.some(member=>!member.excluded)?'摄像头列表读取失败':'当前家庭暂无可显示的摄像头';
  this.updateSelection({
   snapshot:{homeId,generation:view.generation,devices:members.map(m=>m.device)},excluded,
   scope:{allHomes:true,memberHomes,homeNames,displayHomeId},account,ordering:ordering??{ids:savedOrder??[]},
   catalog:{view,displayHomeId},
  });
 }
 private selectedPanes(selection:WallSelection){
  const {snapshot,excluded}=selection;
  return snapshot.devices.filter(monitorEligible).flatMap(device=>monitorPanes(device,this.splitLenses)
   .filter(pane=>!monitorPaneExcluded(device,pane.selection,excluded)).map(pane=>({id:pane.id,device})));
 }
 update(snapshot:HomeSnapshot,excluded:readonly string[],scope?:WallScope,account?:string,ordering?:WallOrdering):void {
  this.updateSelection({snapshot,excluded,scope,account,ordering});
 }
 private updateSelection(selection:WallSelection):void {
  const {snapshot,scope,account,ordering}=selection;
  this.selection=selection;
  if(!this.enabled)this.splitLenses=this.preferSplitLenses;
  const panes=this.selectedPanes(this.selection);
  const byId=new Map(panes.map(({device})=>[device.did,device]));
  const homeId=scope?.allHomes?scope.displayHomeId??null:snapshot.homeId;
  const groupKey=JSON.stringify([account,homeId,snapshot.generation,!!scope?.allHomes]),newGroup=groupKey!==this.groupKey;
  const order=orderMonitorPanes(panes.map(pane=>pane.id),ordering?.ids??[]);
  const byPane=new Map(panes.map(pane=>[pane.id,pane.device.did]));
  const deviceIds=[...new Set(order.map(id=>byPane.get(id)!))];
  const devices=deviceIds.map(did=>byId.get(did)!);
  const members=[...byId.keys()].sort().map(did=>{
   const device=byId.get(did)!;
   return [did,device.model,!!device.sharedReadOnly,scope?.memberHomes?.[did]];
  });
  const key=JSON.stringify([groupKey,members]);
  if(this.key!==key)this.cancelSwipe();
  if(this.reorder.engaged){
   if(this.key===key){this.reorderDeferred=true;return;}
   this.reorderDeferred=false;this.reorder.cancel();
  }
  if(newGroup){
   this.closeSplitMenu();this.groupKey=groupKey;this.order=[];this.page=0;
   this.presetKey=monitorPresetKey(account,homeId);this.preferredPreset=readMonitorPreset(this.presetKey);
  }
  const maxPreset=monitorPresetLimit(order.length),preset=this.preferredPreset&&this.preferredPreset<=maxPreset?this.preferredPreset:maxPreset;
  const previousStart=this.page*this.preset,anchor=order.indexOf(this.order[previousStart]??'');
  const page=newGroup?0:key===this.key&&preset===this.preset?this.page:Math.floor((anchor>=0?anchor:previousStart)/preset);
  // Keep the connection for protected media work when the roster only grows.
  // Defer that change unless a current device or its authorized route was removed.
  if(!newGroup&&this.key!==key&&this.pageBusy()&&[...this.tiles.values()].every(tile=>
   byId.get(tile.device.did)?.model===tile.device.model&&!!byId.get(tile.device.did)?.sharedReadOnly===!!tile.device.sharedReadOnly&&
   scope?.memberHomes?.[tile.device.did]===this.context?.memberHomes?.[tile.device.did])){
   this.deferredRoster=true;return;
  }
  this.deferredRoster=false;
  if(maxPreset!==this.maxPreset||order.length===0)this.closeSplitMenu(true);
  this.order=order;this.maxPreset=maxPreset;
  if(!this.enabled){
   this.splitLenses=this.preferSplitLenses;
   if(this.surface==='inline')monitorWindow(true,this.error,this.startupTicket);
   this.startupTicket=undefined;
  }
  this.enabled=true;document.body.classList.add('monitor-mode');this.empty.hidden=devices.length>0;
  this.observer.observe(this.root);
  const rosterChanged=this.key!==key;
  if(rosterChanged){
   this.leaveTileFullscreen();this.closeDetail(true);this.connection.close();for(const tile of this.tiles.values())tile.dispose();this.tiles.clear();this.grid.replaceChildren();this.key=key;this.context={homeId:snapshot.homeId,generation:snapshot.generation,splitLenses:this.splitLenses,...scope};
   for(const device of devices)this.addTile(device);
   for(const tile of this.tiles.values())tile.setResourcePaused(this.paused,this.presentationHidden);
  }else for(const device of devices){const tile=this.tiles.get(device.did);if(tile)tile.device=device;}
  this.setPageLayout(preset,page);
  if(rosterChanged&&devices.length){
   this.connection.setPollingPaused(this.paused);
   const manual=this.manualStart;this.manualStart=false;
   this.connection.open(this.context!,deviceIds,0,manual);
  }
 }
 private pageBusy():boolean{return !!this.detailOpening||!!this.detail||[...this.tiles.values()].some(tile=>tile.protectedWork);}
 private refreshSelection():void{
  const plan=this.selection;if(!plan)return;
  if(plan.catalog)this.updateAll(plan.catalog.view,plan.catalog.displayHomeId,plan.account,plan.ordering);
  else this.updateSelection(plan);
 }
 private connectionError(error:unknown):void{
  if(normalizeError(error).kind!=='monitorSessionRenewed'){this.error(error);return;}
  if(this.renewTimer===undefined)this.renewTimer=setTimeout(()=>{
   this.renewTimer=undefined;
   if(this.enabled){this.key='';this.refreshSelection();}
  },1000);
 }
 focusDevice(did:string):void{
  const tile=this.tiles.get(did);
  if(!tile||this.detail||this.detailOpening||this.fullscreenTile)return;
  const index=this.order.findIndex(id=>tile.orderedViews.some(view=>view.dataset.monitorOrderId===id));
  if(index>=0)this.showPage(Math.floor(index/this.preset));
  tile.orderedViews.find(view=>!view.inert)?.focus({preventScroll:true});
 }
 private resumeRoster():void{if(this.deferredRoster&&!this.paused&&!this.pageBusy())this.refreshSelection();}
 private splitPage(preset:MonitorPreset):number{return Math.floor(this.page*this.preset/preset);}
 private splitBlocked(preset:MonitorPreset):boolean{
  if(!this.pageBusy())return false;
  const start=this.splitPage(preset)*preset,current=this.page*this.preset;
  return start!==current||Math.min(start+preset,this.order.length)!==Math.min(current+this.preset,this.order.length);
 }
 private openSplitMenu(x:number,y:number,target:HTMLElement):void{
  if(!this.enabled||!this.order.length||this.paused||this.reorder.engaged||this.detail||this.detailOpening||this.fullscreenTile||
   document.fullscreenElement&&!document.fullscreenElement.contains(this.root))return;
  const returnTo=target.closest<HTMLElement>('.monitor-tile')??this.root;
  this.dismissPopup();
  const node=monitorSplitMenu(this.preset,this.maxPreset,value=>this.splitBlocked(value),value=>this.chooseSplit(value),()=>this.closeSplitMenu(true));
  this.root.append(node);
  this.splitMenu={node,returnTo,x,y,cleanup:dismissOutsideMenu(node,node,()=>this.closeSplitMenu())};
  this.positionSplitMenu();
  node.querySelector<HTMLButtonElement>('[aria-checked=true]')?.focus({preventScroll:true});
 }
 private positionSplitMenu():void{
  if(!this.splitMenu)return;
  const {node,x,y}=this.splitMenu;
  const bounds=this.root.getBoundingClientRect();
  node.style.maxHeight=`${Math.max(0,bounds.height-12)}px`;
  const box=node.getBoundingClientRect();
  node.style.left=`${Math.max(bounds.left+6,Math.min(x,bounds.right-box.width-6))}px`;
  node.style.top=`${Math.max(bounds.top+6,Math.min(y,bounds.bottom-box.height-6))}px`;
 }
 private chooseSplit(preset:MonitorPreset):void{
  if(!this.splitMenu||this.paused||preset>this.maxPreset||this.splitBlocked(preset))return;
  const {returnTo}=this.splitMenu;this.closeSplitMenu();
  this.preferredPreset=preset;writeMonitorPreset(this.presetKey,preset);
  this.setPageLayout(preset,this.splitPage(preset));
  (returnTo.isConnected&&!returnTo.inert?returnTo:this.root).focus({preventScroll:true});
 }
 private updateSplitMenu():void{
  const node=this.splitMenu?.node;if(!node)return;
  for(const option of node.querySelectorAll<HTMLButtonElement>('button')){
   const preset=monitorPresets.find(p=>String(p)===option.value)!;
   if(option.getAttribute('aria-checked')!==String(preset===this.preset)){this.closeSplitMenu(true);return;}
   const disabled=this.splitBlocked(preset);
   if(disabled&&document.activeElement===option)node.querySelector<HTMLButtonElement>('[aria-checked=true]')?.focus({preventScroll:true});
   if(option.disabled!==disabled)option.disabled=disabled;
  }
 }
 private closeSplitMenu(restoreFocus=false):boolean{
  const menu=this.splitMenu;if(!menu)return false;
  this.splitMenu=undefined;menu.cleanup();menu.node.remove();
  if(restoreFocus)(menu.returnTo.isConnected&&!menu.returnTo.inert?menu.returnTo:this.root).focus({preventScroll:true});
  return true;
 }
 private canSwipe():boolean {
  return this.enabled&&!this.paused&&!this.presentationHidden&&this.pageCount>1&&!this.switchingHome&&
   !this.fullscreenTile&&!this.splitMenu&&!this.pageBusy()&&!this.reorder.engaged&&
   (!document.fullscreenElement||document.fullscreenElement.contains(this.root))&&
   !this.grid.querySelector('.monitor-quality-menu:not([hidden])')&&
   !document.querySelector('.monitor-home-menu,dialog[open]');
 }
 private showPage(page:number):void{
  if(!this.enabled||this.paused||this.reorder.engaged||this.fullscreenTile||this.pageBusy()||page<0||page>=this.pageCount||page===this.page)return;
  const focus=this.root.contains(document.activeElement);
  this.setPageLayout(this.preset,page);
  if(focus)(this.pager.next.disabled?this.pager.previous:this.pager.next).focus({preventScroll:true});
 }
 private setPageLayout(preset:MonitorPreset,page:number):void{
  this.preset=preset;this.pageCount=Math.ceil(this.order.length/preset);this.page=Math.min(page,Math.max(0,this.pageCount-1));
  const start=this.page*preset,visible=new Set(this.order.slice(start,start+preset));
  this.views.clear();
  for(const tile of this.tiles.values()){
   tile.setSplitLenses(this.splitLenses);
   const [primary,secondary]=tile.orderedViews;
   for(const view of tile.orderedViews)this.views.set(view.dataset.monitorOrderId!,view);
   tile.setPageVisible(visible.has(primary.dataset.monitorOrderId!),!!secondary&&visible.has(secondary.dataset.monitorOrderId!));
  }
  this.scopeTileFocus(this.fullscreenTile?.view);
  this.updatePagination();this.updateSplitMenu();this.layout();
 }
 private updatePagination():void{
  this.homePicker?.setBlocked(this.switchingHome||!this.canSwitchHome);
  this.pager.update(this.page,this.pageCount,this.paused||this.pageCount>=2&&!this.fullscreenTile&&this.pageBusy(),!!this.fullscreenTile);
 }
 setSplitLenses(enabled:boolean):void{
  if(this.preferSplitLenses===enabled)return;
  this.preferSplitLenses=enabled;
  if(this.enabled)this.updateLensViews();
 }
 private updateLensViews():void{
  if(this.reorder.engaged||this.paused||this.fullscreenTile||this.pageBusy()||
     document.fullscreenElement&&!document.fullscreenElement.contains(this.root)||
     this.splitLenses===this.preferSplitLenses)return;
  this.splitLenses=this.preferSplitLenses;
  this.refreshSelection();
 }
 private apply(rows:MonitorRow[]):void {
  if(!this.enabled)return;
  for(const row of rows){
   const tile=this.tiles.get(row.did);
   if(this.paused&&tile?.resourceIsPaused)continue;
   const detail=this.detail??this.detailOpening;
   if(detail&&detail.tile===tile&&(row.revision!==detail.revision||
     ['error','offline','closed'].includes(row.state)&&detail.tile.root.dataset.state!==row.state))void this.closeDetail(true);
   tile?.update(row);
  }
  this.resumeRoster();this.updateLensViews();this.updatePagination();this.updateSplitMenu();
 }
 private scopeTileFocus(active?:HTMLElement):void{
  for(const tile of this.tiles.values())tile.setWallFocus(active);
  for(const view of this.grid.querySelectorAll<HTMLElement>(':scope > .monitor-tile'))view.inert=view.hasAttribute('data-off-page')||active!==undefined&&view!==active;
 }
 private toggleFullscreenInWall(tile:Tile,view:HTMLElement):boolean{
  if(this.fullscreenTile?.view===view)return this.leaveTileFullscreen();
  // Keep the existing outer fullscreen owner when inspecting a single tile.
  if(!nativeFullscreen()&&!document.fullscreenElement?.contains(this.root))return false;
  const events=new AbortController();
  const checkOuter=()=>{if(!nativeFullscreen()&&!document.fullscreenElement?.contains(this.root))this.leaveTileFullscreen();};
  window.addEventListener('desktop-fullscreen-state',checkOuter,{signal:events.signal});
  document.addEventListener('fullscreenchange',checkOuter,{signal:events.signal});
  this.closeSplitMenu();this.fullscreenTile={tile,view,events};this.root.classList.add('monitor-single-fullscreen');
  this.scopeTileFocus(view);tile.setWallFullscreen(view,true);this.updatePagination();return true;
 }
 leaveTileFullscreen():boolean{
  const fullscreen=this.fullscreenTile;if(!fullscreen)return false;
  this.fullscreenTile=undefined;fullscreen.events.abort();this.root.classList.remove('monitor-single-fullscreen');
  this.scopeTileFocus();fullscreen.tile.setWallFullscreen(fullscreen.view,false);this.updatePagination();return true;
 }
 private addTile(device:Device):void {
  const tile:Tile=new Tile(device,()=>this.connection.retry(device.did,true),issue=>this.connection.decoderFailed(device.did,issue),{
   split:(view,e)=>this.openSplitMenu(e.clientX,e.clientY,view),
   fullscreenInWall:view=>this.toggleFullscreenInWall(tile,view),
   command:(revision,operation)=>this.connection.command(device.did,revision,operation),
   screenshot:(revision,png)=>this.connection.screenshot(device.did,revision,png),
   viewerId:()=>this.connection.viewerId,
   context:this.context?{homeId:this.context.memberHomes?.[device.did]??this.context.homeId,generation:this.context.generation,did:device.did}:undefined,
   label:this.context?.homeNames?`${device.name} · ${this.context.homeNames[this.context.memberHomes?.[device.did]??'']} · ${device.roomName||'未分配房间'}`:undefined,
   open:view=>{if(this.detail?.tile===tile)void this.closeDetail();else void this.openDetail(tile,view);},
   detailCommand:(revision,operation)=>{const d=this.detail;if(!d||d.tile!==tile||d.revision!==revision)throw Error('详情连接已关闭。');return this.connection.detailCommand(device.did,revision,d.leaseId,operation);},
   microphone:(revision,packet):Promise<void>=>{
    const d=this.detail;if(d&&d.tile===tile){if(d.revision!==revision)throw Error('对讲连接已关闭。');return this.connection.microphone(device.did,revision,d.leaseId,packet);}
    return this.connection.microphone(device.did,revision,null,packet);
   },
   beforeTalk:async()=>{await Promise.all([...this.tiles.values()].filter(other=>other!==tile).map(other=>other.page.stopTalk()));},
  });tile.root.dataset.monitorOrderId=device.did;this.tiles.set(device.did,tile);this.grid.append(tile.root);
 }
 private layoutFrame?:number;
 private layout():void {
  if(this.layoutFrame!==undefined)return;
  this.layoutFrame=requestAnimationFrame(()=>{
   this.layoutFrame=undefined;if(!this.enabled)return;
   if(this.reorder.engaged)return;
   this.placeTiles();
   sizeMonitorGrid(this.root,this.grid,this.preset);
   this.positionSplitMenu();
  });
 }
 private placeTiles():void{
  const views=this.order.map(id=>this.views.get(id)).filter((view):view is HTMLElement=>!!view);
  for(const [index,view] of views.entries())view.style.order=String(index);
  const grid=this.grid as HTMLDivElement & {moveBefore?:(view:Element,next:Element|null)=>void};
  if(typeof grid.moveBefore!=='function')return;
  let next=grid.querySelector(':scope > .monitor-blank');
  for(let index=views.length-1;index>=0;index--){
   const view=views[index];
   if(view.nextElementSibling!==next)grid.moveBefore(view,next);
   next=view;
  }
 }
 private async openDetail(tile:Tile,returnTo=tile.root):Promise<void>{
  if(!this.enabled||this.paused||this.fullscreenTile||document.fullscreenElement===returnTo||this.detail||this.detailOpening)return;
  this.closeSplitMenu();
  const epoch=++this.detailEpoch,revision=tile.routeRevision;
  const current=()=>epoch===this.detailEpoch&&this.enabled&&tile.routeRevision===revision;
  const root=element('dialog','monitor-detail');
  const loading=deviceOpeningStage(tile.device.name,()=>void this.closeDetail(),'返回监控');
  const backdrop=element('div','monitor-detail-backdrop',loading);
  const opening={tile,revision,root,returnTo};
  this.detailOpening=opening;
  root.setAttribute('aria-label',tile.device.name+'设备详情');
  root.addEventListener('cancel',e=>{e.preventDefault();this.handleEscape();});
  dismissOnBackdrop(backdrop,()=>{
   if(this.detailOpening===opening||this.detail?.root===root&&!tile.page.dismissPopup())void this.closeDetail();
  });
  root.append(backdrop);
  let leaseId:string|undefined;
  try{
   this.root.append(root);root.showModal();
   const page=loading.querySelector<HTMLElement>('.device-page');
   if(page)enter(page,'page');
   this.updatePagination();
   await this.detailClosing;if(!current())return;
   leaseId=(await this.connection.detailOpen(tile.device.did,revision)).leaseId;
   if(!current())return;
   await tile.page.prepareDetailControls();
   if(!current())return;
   backdrop.replaceChildren(tile.takeView());
   this.detail={...opening,leaseId};leaseId=undefined;
   tile.page.activatePower(true);
   root.querySelector<HTMLButtonElement>('.page-icon-button')?.focus();
  }catch(error){if(current())this.error(error);}
  finally{
   if(leaseId)this.detailClosing=this.connection.detailClose(tile.device.did,revision,leaseId).catch(()=>{});
   if(this.detailOpening===opening)this.detailOpening=undefined;
   if(this.detail?.root!==root){root.close();root.remove();}
   this.updatePagination();
  }
 }
 private focusAfterDetail(detail:MonitorDetailView):void{
  const {returnTo,tile}=detail;
  const view=returnTo.isConnected&&!returnTo.inert?returnTo:tile.orderedViews.find(node=>node.isConnected&&!node.inert);
  (view??this.root).focus({preventScroll:true});
 }
 private async closeDetail(force=false):Promise<void>{
  ++this.detailEpoch;const d=this.detail;
  if(!d){
   const opening=this.detailOpening;
   if(opening?.root.open){
    opening.tile.page.activatePower(false);opening.root.close();opening.root.remove();
    if(!force)this.focusAfterDetail(opening);
   }
   return;
  }
  if(!force){if(d.closing)return;d.closing=true;try{await d.tile.page.leaveDetail();}catch(error){this.error(error);}if(this.detail!==d)return;}
  this.detail=undefined;d.root.close();d.tile.returnView();d.root.remove();this.focusAfterDetail(d);this.detailClosing=this.connection.detailClose(d.tile.device.did,d.revision,d.leaseId).catch(()=>{});
 }

 setPaused(paused:boolean,presentationHidden=false):void {
  if(!paused&&!this.paused&&presentationHidden===this.presentationHidden)return;
  if(paused||presentationHidden)this.cancelSwipe();
  this.paused=paused;this.presentationHidden=presentationHidden;if(!this.enabled)return;
  if(paused){
   this.reorder.cancel();this.closeSplitMenu();
   for(const tile of this.tiles.values())tile.setResourcePaused(true);
   this.connection.setPollingPaused(!this.detailOpening&&[...this.tiles.values()].every(t=>t.resourceIsPaused));
   if(this.layoutFrame!==undefined)cancelAnimationFrame(this.layoutFrame);this.layoutFrame=undefined;
  }else{
   for(const tile of this.tiles.values())tile.setResourcePaused(false,presentationHidden);
   this.connection.setPollingPaused(false);
   this.resumeRoster();
   this.updateLensViews();
   this.layout();
  }
  this.updatePagination();
 }
 dismissPopup():boolean{return !!this.homePicker?.dismiss(true)||this.closeSplitMenu(true)||(this.detail?this.detail.tile.page.dismissPopup():[...this.tiles.values()].some(tile=>tile.dismissOverlay()));}
 handleEscape():void {if(this.cancelOrderGesture()||this.dismissPopup()||this.leaveTileFullscreen())return;if(document.fullscreenElement){void document.exitFullscreen().catch(this.error);}else if(this.detail||this.detailOpening?.root.open){void this.closeDetail();}else this.exit();}
 close():void {
  this.cancelSwipe();this.reorderDeferred=false;this.reorder.cancel();
  this.closeSplitMenu();this.leaveTileFullscreen();this.deferredRoster=false;
  if(this.layoutFrame!==undefined)cancelAnimationFrame(this.layoutFrame);this.layoutFrame=undefined;
  if(this.enabled&&this.surface==='inline')monitorWindow(false,this.error);this.enabled=false;void this.closeDetail(true);this.connection.close();for(const tile of this.tiles.values())tile.dispose();this.tiles.clear();this.grid.replaceChildren();this.observer.disconnect();this.key='';this.context=undefined;
  clearTimeout(this.renewTimer);this.renewTimer=undefined;
  this.homePicker?.dismiss();this.homePicker?.root.remove();this.homePicker=undefined;this.switchingHome=false;
  this.splitLenses=false;
  this.empty.textContent='当前家庭暂无可显示的摄像头';document.body.classList.remove('monitor-mode');
  this.selection=undefined;this.views.clear();this.groupKey='';this.order=[];this.page=0;this.pageCount=0;this.preset=1;this.pager.root.hidden=true;
 }
}
