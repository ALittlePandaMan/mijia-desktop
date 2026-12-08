import { orderedDevices, projectDeviceOrder, visibleHomeDevices } from './home-order';
import { normalizeError } from './logic';
import type { AppError, Device, HomeCardEntry, HomeSnapshot, Room } from './types';
import type {SceneShortcutLayout} from './scene-shortcut-preferences';
import {cardSize,type CardSize} from './card-size';
import {projectMonitorSelection} from './monitor-panes';
import type {MonitorOrderUpdate} from './monitor-catalog';

export interface LocalPreferences {
  monitorAllHomes?:boolean;
  monitorDeviceOrder?:string[];
  monitorOrderRevision?:number;
  monitorOrderGeneration?:number;
  cameraGroupAllHomes?:boolean;
  homeMonitorHidden?:boolean;
  homeMonitorPosition?:number;
  cardSizes?:Record<string,CardSize>;
  roomCardSizes?:Record<string,Record<string,CardSize>>;
  hideOffline: boolean;
  dragLocked: boolean;
  splitSwitches: boolean;
  hiddenDeviceIds: string[];
  homeHiddenDeviceIds: string[];
  roomOrders: Record<string, string[]>;
  routerCommonDevices?: Record<string, string[]>;
  monitor?: {enabled:boolean;excludedDeviceIds:string[];deviceOrder?:string[];orderRevision?:number};
  cameraPrimaryLenses?:Record<string,number>;
  sceneShortcuts?:Record<string,SceneShortcutLayout>;
}
export type PreferenceChange =
  | {operation:'setCardSize';roomId:string;did:string;size:CardSize}
  | {operation:'setCardLayout';roomId:string;deviceIds:string[];cardSizes:Record<string,CardSize>;scenes?:SceneShortcutLayout;homeMonitorPosition?:number}
  | {operation:'setSceneShortcuts';roomId:string;sceneIds:string[];hiddenSceneIds:string[]}
  | { operation:'setCameraPrimaryLens';did:string;lensId:number }
  | { operation: 'setHideOffline' | 'setDragLocked' | 'setSplitSwitches'; value: boolean }
  | { operation: 'setHomeMonitorHidden' | 'setCameraGroupAllHomes'; value:boolean }
  | { operation: 'setMonitorEnabled' | 'setMonitorAllHomes'; value:boolean }
  | { operation: 'setMonitorExcluded'; did:string; excluded:boolean; camera?:Device }
  | { operation: 'setHidden' | 'setHomeHidden'; did: string; hidden: boolean }
  | { operation: 'setOrder'; roomId: string; deviceIds: string[] }
  | { operation: 'resetOrder' };

function own<T>(values: Record<string,T> | undefined, key: string): T | undefined {
  return values && Object.hasOwn(values,key) ? values[key] : undefined;
}

export function cardSizeForRoom(view: LocalPreferences | undefined, roomId: string, did: string): CardSize {
  return cardSize(own(own(view?.roomCardSizes,roomId),did) ?? own(view?.cardSizes,did));
}

function projectRoomCardSizes(view: LocalPreferences, roomId: string, sizes: Record<string,CardSize>): LocalPreferences {
  if (!Object.keys(sizes).length) return view;
  const room = new Map(Object.entries(own(view.roomCardSizes,roomId) ?? {}));
  for (const [did,size] of Object.entries(sizes)) {
    if (size === cardSize(own(view.cardSizes,did))) room.delete(did);
    else room.set(did,size);
  }
  const roomCardSizes = {...view.roomCardSizes,[roomId]:Object.fromEntries(room)};
  if (!room.size) delete roomCardSizes[roomId];
  return {...view,roomCardSizes};
}

export function projectPreferences(view: LocalPreferences, change: PreferenceChange): LocalPreferences {
  switch (change.operation) {
    case 'setCardSize': return projectRoomCardSizes(view,change.roomId,{[change.did]:change.size});
    case 'setCardLayout': return {
      ...projectRoomCardSizes(view,change.roomId,change.cardSizes),
      roomOrders:{...view.roomOrders,[change.roomId]:[...change.deviceIds]},
      ...(change.scenes?{sceneShortcuts:{...view.sceneShortcuts,[change.roomId]:change.scenes}}:{}),
      ...(change.homeMonitorPosition===undefined?{}:{homeMonitorPosition:change.homeMonitorPosition}),
    };
    case 'setSceneShortcuts': return {...view,sceneShortcuts:{...view.sceneShortcuts,[change.roomId]:{sceneIds:[...change.sceneIds],hiddenSceneIds:[...change.hiddenSceneIds]}}};
    case 'setCameraPrimaryLens': return {...view,cameraPrimaryLenses:{...view.cameraPrimaryLenses,[change.did]:change.lensId}};
    case 'setHomeMonitorHidden': return {...view,homeMonitorHidden:change.value};
    case 'setCameraGroupAllHomes': return {...view,cameraGroupAllHomes:change.value};
    case 'setMonitorAllHomes': return {...view,monitorAllHomes:change.value};
    case 'setMonitorEnabled': return {...view,monitor:{excludedDeviceIds:[],...view.monitor,enabled:change.value}};
    case 'setMonitorExcluded': {const current=view.monitor??{enabled:false,excludedDeviceIds:[]};return {...view,monitor:{...current,excludedDeviceIds:projectMonitorSelection(current.excludedDeviceIds,change.did,change.excluded,change.camera?[change.camera]:[])}};}
    case 'setHideOffline': return { ...view, hideOffline: change.value };
    case 'setDragLocked': return { ...view, dragLocked: change.value };
    case 'setSplitSwitches': return { ...view, splitSwitches: change.value };
    case 'setHidden': return { ...view, hiddenDeviceIds: change.hidden ? [...new Set([...view.hiddenDeviceIds, change.did])] : view.hiddenDeviceIds.filter(id => id !== change.did) };
    case 'setHomeHidden': return { ...view, homeHiddenDeviceIds: change.hidden ? [...new Set([...(view.homeHiddenDeviceIds ?? []), change.did])] : (view.homeHiddenDeviceIds ?? []).filter(id => id !== change.did) };
    case 'setOrder': return { ...view, roomOrders: { ...view.roomOrders, [change.roomId]: [...change.deviceIds] } };
    case 'resetOrder': return { ...view, roomOrders: {}, homeMonitorPosition:0 };
  }
}

/** Base card projection first, local ranking second, user visibility last.
 * Hidden/offline cards keep their saved slots for a later restore. */
export function localDevices(inventory: readonly Device[], order: HomeSnapshot['order'], rooms: readonly Room[], roomId: string, preferences: LocalPreferences, includeHidden = false, cards: readonly HomeCardEntry[] = []): Device[] {
  const split = !!preferences.splitSwitches;
  const base = orderedDevices(visibleHomeDevices(inventory, split).filter(device => roomId === '*' || (roomId === '?' ? !rooms.some(room => room.id === device.roomId) : device.roomId === roomId)), order, roomId, inventory, split);
  const saved = Object.hasOwn(preferences.roomOrders, roomId) ? preferences.roomOrders[roomId] : [];
  const ranks = new Map<string,number>();
  for(const id of projectDeviceOrder(Array.isArray(saved)?saved:[],inventory,split))if(!ranks.has(id))ranks.set(id,ranks.size);
  const ranked = base.map((device, index) => ({ device, index })).sort((a, b) => {
    const first = ranks.get(a.device.did), second = ranks.get(b.device.did);
    if (first !== undefined || second !== undefined) return (first ?? Infinity) - (second ?? Infinity);
    return a.index - b.index;
  }).map(row => row.device);
  const hidden = new Set(preferences.hiddenDeviceIds);
  const homeHidden = new Set(roomId === '*' ? preferences.homeHiddenDeviceIds ?? [] : []);
  // A hidden physical card stays hidden when its authenticated channels replace
  // it. Hiding one channel still affects only that channel.
  const parents = new Map(inventory.filter(d => d.controlGroup && d.controlServiceId == null).map(d => [d.controlGroup!, d.did]));
  const blockedModes = new Set(cards.filter(card => card.modeAllowed === false).map(card => card.did));
  return includeHidden ? ranked : ranked.filter(device => {
    const parent = device.controlServiceId != null && device.controlGroup ? parents.get(device.controlGroup) : undefined;
    return !hidden.has(device.did) && !homeHidden.has(device.did) && !(parent && (hidden.has(parent) || homeHidden.has(parent)))
      && (!preferences.hideOffline || device.online) && !(split && device.controlServiceId != null && blockedModes.has(device.did));
  });
}

/** Insert at the hovered slot, keeping intermediate cards in relative order. */
export function moveDeviceIds(ids: readonly string[], from: string, target: string): string[] | undefined {
  const start = ids.indexOf(from), end = ids.indexOf(target);
  if (start < 0 || end < 0 || start === end || new Set(ids).size !== ids.length) return undefined;
  const result = [...ids]; result.splice(start, 1); result.splice(end, 0, from); return result;
}

/** Existing room order wins. Peripherals without a saved position start the grid. */
export function mergeRoomCardOrder(deviceIds:readonly string[], peripheralIds:readonly string[], savedOrder:readonly string[]):string[] {
  if (!peripheralIds.length) return [...deviceIds];
  const ranks = new Map<string,number>();
  for (const id of savedOrder) if (!ranks.has(id)) ranks.set(id,ranks.size);
  const newPeripherals = peripheralIds.filter(id=>!ranks.has(id));
  const ranked = [...peripheralIds.filter(id=>ranks.has(id)),...deviceIds];
  ranked.sort((a,b)=>(ranks.get(a)??Infinity)-(ranks.get(b)??Infinity));
  return [...newPeripherals,...ranked];
}

/** Keep filtered cards in their existing slots when a visible draft is saved. */
export function mergeVisibleOrder(all: readonly string[], visible: readonly string[], reordered: readonly string[]): string[] | undefined {
  const allowed = new Set(visible), full = new Set(all);
  if (full.size !== all.length || allowed.size !== visible.length || reordered.length !== visible.length || new Set(reordered).size !== reordered.length || visible.some(id => !full.has(id)) || reordered.some(id => !allowed.has(id))) return undefined;
  let index = 0; return all.map(id => allowed.has(id) ? reordered[index++] : id);
}

/** Immediate local projection with ordered persistence and context cancellation. */
export class PreferenceOperations {
  private confirmed: LocalPreferences | undefined;
  private changes: PreferenceChange[] = [];
  private epoch = 0;
  private flushing = false;
  error: AppError | undefined;
  constructor(private persist: (change: PreferenceChange) => Promise<LocalPreferences>, private changed: (change?:PreferenceChange) => void) {}
  get view(): LocalPreferences | undefined { return this.confirmed ? this.changes.reduce(projectPreferences, this.confirmed) : undefined; }
  get pendingCount(): number { return this.changes.length; }
  adoptMonitorOrder(update:MonitorOrderUpdate,homeId:string|undefined):void {
    const view=this.confirmed;
    if(!view||view.monitorOrderGeneration!==update.generation)return;
    if(update.homeId===null&&(view.monitorOrderRevision??0)<update.revision){
      this.confirmed={...view,monitorDeviceOrder:update.deviceIds,monitorOrderRevision:update.revision};
    }else if(update.homeId!==null&&update.homeId===homeId&&(view.monitor?.orderRevision??0)<update.revision){
      this.confirmed={...view,monitor:{enabled:false,excludedDeviceIds:[],...view.monitor,deviceOrder:update.deviceIds,orderRevision:update.revision}};
    }
  }
  reset(view?: LocalPreferences): void { ++this.epoch; this.confirmed = view; this.changes = []; this.error = undefined; this.flushing = false; }
  change(change: PreferenceChange): void {
    if (!this.confirmed) return;
    this.error = undefined; this.changes.push(change); this.changed(change);
    if (!this.flushing) { this.flushing = true; void this.flush(this.epoch); }
  }
  private async flush(epoch: number): Promise<void> {
    while (epoch === this.epoch && this.changes.length) {
      const change=this.changes[0];
      try {
        const view = await this.persist(change);
        if (epoch !== this.epoch) return;
        const current=this.confirmed;
        if(current&&current.monitorOrderGeneration===view.monitorOrderGeneration){
          if((current.monitorOrderRevision??0)>(view.monitorOrderRevision??0)){
            view.monitorOrderRevision=current.monitorOrderRevision;view.monitorDeviceOrder=current.monitorDeviceOrder;
          }
          if(current.monitor&&(current.monitor.orderRevision??0)>(view.monitor?.orderRevision??0)){
            view.monitor={enabled:false,excludedDeviceIds:[],...view.monitor,
              deviceOrder:current.monitor.deviceOrder,orderRevision:current.monitor.orderRevision};
          }
        }
        this.confirmed = view;
      } catch (error) {
        if (epoch !== this.epoch) return;
        this.error = normalizeError(error);
      }
      this.changes.shift(); this.changed(change);
    }
    if(epoch === this.epoch)this.flushing = false;
  }
}
