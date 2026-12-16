import {api} from '../api';
import {liveCameraDriver} from '../camera-card-source';
import type {CameraPlayer} from '../camera-page';
import {cameraMediaProfile} from '../camera-profiles';
import {normalizeError} from '../logic';
import type {Device,DeviceContext,Home} from '../types';
import {CameraCard,type CameraCardHandoff,type CameraPreviewDriver} from './camera-card';
import {button,element} from './dom';
import {dismissOnBackdrop} from './dialog-dismiss';
import {bindDialogFocus} from './dialog-focus';
import {deviceOpeningStage} from './device-loading';
import {enter} from './motion';
import './camera-gallery.css';

export interface GalleryCamera {
  device:Device;
  home:Home;
  context:DeviceContext;
  catalogScope?:string;
}

/** The preview and the detail may briefly share the same member during handoff. */
class CameraAccess {
  private users=0;
  private opening?:Promise<DeviceContext>;
  private driver?:{context:DeviceContext;open:CameraPreviewDriver};
  constructor(private member:GalleryCamera,private allLenses:boolean){}

  async acquire(){
    const {context,catalogScope}=this.member;
    if(!catalogScope)return {context,release:()=>{}};
    const opening=this.opening??=api.openGalleryCamera(catalogScope,context).then(galleryId=>({...context,galleryId}));
    this.users++;
    let active=true;
    const release=()=>{
      if(!active)return;
      active=false;
      if(--this.users===0){
        this.opening=undefined;
        void opening.then(c=>api.closeGalleryCamera(c.galleryId!)).catch(()=>{});
      }
    };
    try{return {context:await opening,release};}
    catch(error){release();throw error;}
  }

  preview:CameraPreviewDriver=async view=>{
    const lease=await this.acquire();
    try{
      view.signal.throwIfAborted();
      if(this.driver?.context!==lease.context)this.driver={context:lease.context,open:liveCameraDriver({target:lease.context},this.allLenses)};
      const preview=await this.driver.open(view);
      return {...preview,close:()=>preview.close().finally(lease.release),
        handoff:preview.handoff&&(()=>preview.handoff!().finally(lease.release))};
    }catch(error){lease.release();throw error;}
  };
}

type GalleryCard={card:CameraCard;slot:HTMLElement;lensId?:number};
type Item={member:GalleryCamera;access:CameraAccess;cards:GalleryCard[]};
export class CameraGallery {
  private backButton=button('','page-icon-button',()=>this.back(),'back');
  private monitorButton=button('','page-icon-button',()=>{void this.openMonitor();},'more');
  private title=element('h2');
  private status=element('p','camera-gallery-status');
  private retry=button('重试','button button-secondary',()=>this.reload());
  private groups=element('div','camera-gallery-groups');
  private content=element('div','device-page-scroll device-controls-region',this.status,this.groups);
  private page=element('section','device-page device-surfaces camera-gallery',
    element('header','device-page-header',this.backButton,element('div','device-page-title',this.title),this.monitorButton),this.content);
  private listStage=element('div','device-stage',this.page);
  private root=element('div','camera-gallery-shell',this.listStage);
  private sections=new Map<string,HTMLElement>();
  private items=new Map<string,Item>();
  private detail?:{player:CameraPlayer;item:Item;selected:GalleryCard;context:DeviceContext;handoff?:CameraCardHandoff;release:()=>void};
  private opening?:{item:Item;selected:GalleryCard;stage:HTMLElement;player?:CameraPlayer;release?:()=>void};
  private paused=false;
  private disposed=false;

  constructor(private home:HTMLElement,readonly allHomes:boolean,private back:()=>void,private reload:()=>void,
    private launchMonitor:()=>Promise<void>){
    this.title.textContent=allHomes?'全屋监控':'摄像机';
    this.title.id='camera-gallery-title';
    this.page.setAttribute('role','dialog');
    this.page.setAttribute('aria-modal','true');
    this.page.setAttribute('aria-labelledby',this.title.id);
    this.backButton.setAttribute('aria-label','返回首页');
    this.monitorButton.setAttribute('aria-label','打开独立监控窗口');
    this.status.setAttribute('role','status');
    this.home.inert=true;
    this.home.parentElement?.classList.add('has-device-page');
    this.home.after(this.root);
    bindDialogFocus(this.page,()=>this.escape());
    dismissOnBackdrop(this.listStage,this.back);
    enter(this.page,'page');
  }
  private async openMonitor():Promise<void>{
    if(this.monitorButton.disabled)return;
    this.monitorButton.disabled=true;
    try{await this.launchMonitor();}
    finally{this.monitorButton.disabled=false;}
  }
  private escape(){
    if(document.fullscreenElement){void document.exitFullscreen().catch(()=>{});return;}
    if(this.cancelOpening())return;
    if(!this.detail){this.back();return;}
    if(!this.detail.player.dismissPopup())this.closeDetail();
  }
  get blocksSuspension(){return !!this.opening||!!this.detail?.player.blocksSuspension;}
  setPaused(paused:boolean){
    if(this.paused===paused)return;
    this.paused=paused;
    if(paused){this.cancelOpening();this.detail?.player.backgroundPause();}else this.detail?.player.backgroundResume();
    this.suspendCards();
  }
  private suspendCards(except?:GalleryCard){
    for(const item of this.items.values()){
      for(const entry of item.cards)entry.card.setSuspended(this.paused||!!this.detail||!!except&&entry!==except,!this.detail&&!except);
    }
  }

  update(members:GalleryCamera[],message:string,retryable:boolean){
    const seen=new Set<string>(),usedHomes=new Set<string>();
    for(const member of members){
      const {home,device,context,catalogScope}=member;
      const key=JSON.stringify([home.id,device.did,device.model,device.cameraProfileEligible===true,device.sharedReadOnly===true,context.generation,catalogScope]);
      seen.add(key);usedHomes.add(home.id);
      let grid=this.sections.get(home.id);
      if(!grid){
        grid=element('div','camera-gallery-grid');
        const section=element('section','camera-gallery-section');
        if(this.allHomes)section.append(element('h3','',home.name));
        section.append(grid);this.groups.append(section);this.sections.set(home.id,grid);
      }else if(this.allHomes)grid.previousElementSibling!.textContent=home.name;
      let item=this.items.get(key);
      if(!item){
        const lenses=cameraMediaProfile(device.model,device.cameraProfileEligible)?.lenses??[];
        const dual=lenses.length>1;
        const access=new CameraAccess(member,dual);
        const cards=(dual?lenses.slice(0,2):[undefined]).map((lens,index)=>{
          const card=new CameraCard({
            observeVisibility:false,lens,driver:access.preview,
            open:(_fullscreen,prepare)=>{void this.enter(key,index,prepare);},
          });
          const slot=element('div','camera-gallery-slot',card.root);
          if(lens)slot.dataset.lensId=String(lens.id);
          return {card,slot,lensId:lens?.id};
        });
        item={member,access,cards};grid.append(...cards.map(entry=>entry.slot));this.items.set(key,item);
      }
      if(this.detail?.item===item&&(item.member.device.online!==device.online||item.member.device.name!==device.name)){
        this.detail.player.update(this.detail.context,device,{handoff:this.detail.handoff});
      }
      item.member=member;
      const room=home.rooms.find(room=>room.id===device.roomId)?.name;
      for(const {card} of item.cards){
        card.setDevice(device,room);
        card.setSuspended(this.paused||!!this.detail,!this.detail);
      }
    }
    for(const [key,item] of this.items){
      if(seen.has(key))continue;
      if(this.opening?.item===item)this.cancelOpening();
      if(this.detail?.item===item)this.closeDetail();
      for(const {card,slot} of item.cards){card.dispose();slot.remove();}
      this.items.delete(key);
    }
    for(const [id,grid] of this.sections){
      if(!usedHomes.has(id)){grid.parentElement?.remove();this.sections.delete(id);}
    }
    const status=message||(!members.length?'暂无摄像机':'');
    if(this.status.textContent!==status)this.status.textContent=status;
    this.status.hidden=!this.status.textContent;
    if(retryable){if(this.retry.parentNode!==this.content)this.groups.before(this.retry);}
    else this.retry.remove();
  }

  private async enter(key:string,index:number,prepare:()=>CameraCardHandoff|undefined){
    const item=this.items.get(key),selected=item?.cards[index];
    if(!item||!selected||this.opening||this.detail||this.paused||this.disposed)return;
    const stage=deviceOpeningStage(item.member.device.name,()=>this.cancelOpening(),'返回摄像机列表');
    const opening:NonNullable<CameraGallery['opening']>={item,selected,stage};
    this.opening=opening;
    this.listStage.hidden=true;
    this.root.append(stage);
    const page=stage.querySelector<HTMLElement>('.device-page')!;
    page.setAttribute('role','dialog');page.setAttribute('aria-modal','true');
    bindDialogFocus(page,()=>this.cancelOpening());
    dismissOnBackdrop(stage,()=>this.cancelOpening());
    const current=()=>this.opening===opening&&!this.disposed&&!this.paused;
    let handoff:CameraCardHandoff|undefined;
    try{
      const lease=await item.access.acquire();
      if(!current()){lease.release();return;}
      opening.release=lease.release;
      const {CameraPlayer}=await import('../camera-page');
      if(!current())return;
      const player=new CameraPlayer(()=>this.closeDetail(),api);
      opening.player=player;
      await player.prepareDetail(lease.context,item.member.device,selected.lensId);
      if(!current())return;
      this.suspendCards(selected);
      handoff=prepare();
      const detailStage=player.update(lease.context,item.member.device,{handoff,takeGesture:()=>true});
      this.detail={player,item,selected,context:lease.context,handoff,release:lease.release};
      this.opening=undefined;
      stage.replaceWith(detailStage);
      const detailPage=detailStage.querySelector<HTMLElement>('.device-page')!;
      detailPage.setAttribute('role','dialog');detailPage.setAttribute('aria-modal','true');detailPage.setAttribute('aria-label',item.member.device.name);
      const back=detailPage.querySelector<HTMLButtonElement>('.page-icon-button')!;
      back.setAttribute('aria-label','返回摄像机列表');
      bindDialogFocus(detailPage,()=>this.escape());
      dismissOnBackdrop(detailStage,()=>this.closeDetail());
      this.suspendCards();
    }catch(error){
      handoff?.discard();if(this.detail?.item===item)this.closeDetail();
      if(current()){this.status.textContent=normalizeError(error).message;this.status.hidden=false;}
    }finally{if(this.opening===opening)this.cancelOpening();}
  }
  private cancelOpening():boolean{
    const opening=this.opening;if(!opening)return false;
    this.opening=undefined;
    opening.player?.dispose();opening.release?.();opening.stage.remove();
    this.listStage.hidden=false;
    this.suspendCards();
    if(!this.disposed)opening.selected.card.root.querySelector<HTMLElement>('.camera-card-entry')?.focus({preventScroll:true});
    return true;
  }
  private closeDetail(){
    const detail=this.detail;if(!detail)return;
    this.detail=undefined;
    detail.player.dispose();detail.handoff?.discard();detail.player.stage.remove();detail.release();
    this.listStage.hidden=false;
    this.suspendCards();
    if(!this.disposed)detail.selected.card.root.querySelector<HTMLElement>('.camera-card-entry')?.focus({preventScroll:true});
  }
  dispose(){
    this.disposed=true;this.cancelOpening();this.closeDetail();
    for(const item of this.items.values())for(const {card} of item.cards)card.dispose();
    this.items.clear();this.sections.clear();this.root.remove();
    this.home.inert=false;
    this.home.parentElement?.classList.remove('has-device-page');
  }
}
