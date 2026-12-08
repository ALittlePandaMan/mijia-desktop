import {describe,it,expect,vi} from 'vitest';
import {adoptCatalogOrder,cameraGroupMembers,catalogOrderContext,MonitorCatalogController,monitorMembers,MonitorOrdering,orderMonitorIds,selectedMonitorMembers,snapshotOrderContext,type MonitorCatalog,type MonitorOrderRequest,type MonitorOrderUpdate} from './monitor-catalog';
import {PreferenceOperations} from './local-preferences';
import {monitorLensKey,monitorPaneExcluded,monitorPanes,orderMonitorPanes,projectMonitorSelection} from './monitor-panes';
import type {Device,Home} from './types';
const home=(id:string):Home=>({id,name:id,ownerId:'owner',rooms:[],shared:false});
const device=(did:string,readOnly=false)=>({did,name:'同名摄像头',model:'test.camera.a',online:true,roomName:'客厅',sharedReadOnly:readOnly})as Device;
const fixture=():MonitorCatalog=>({scope:'account',generation:3,allHomes:true,incomplete:false,homes:[{home:home('a'),devices:[device('1',true),device('2')],excludedDeviceIds:['2']},{home:home('b'),devices:[device('1'),device('3')],excludedDeviceIds:[]}]});
const deferred=<T>()=>{let resolve!:(v:T)=>void;const promise=new Promise<T>(r=>{resolve=r;});return{promise,resolve};};
describe('whole-household monitor selection',()=>{
 it('shows every accessible camera once for manual use, preserving the source home and offline state',()=>{
  const view=fixture();view.homes[0].devices[1].online=false;
  const rows=cameraGroupMembers(view);
  expect(rows.map(row=>[row.home.id,row.device.did])).toEqual([['a','1'],['a','2'],['b','3']]);
  expect(rows[0].device.sharedReadOnly).toBe(true);expect(rows[1].device.online).toBe(false);
  view.homes[0].error={message:'unavailable'};
  expect(cameraGroupMembers(view).map(row=>row.home.id)).toEqual(['b','b']);
 });
 it('keeps household exclusions, deduplicates DID and keeps the first selected source permissions',()=>{
  const view=fixture();const members=selectedMonitorMembers(view);expect(members.map(m=>[m.home.id,m.device.did])).toEqual([['a','1'],['b','3']]);expect(members[0].device.sharedReadOnly).toBe(true);
  view.homes[0].excludedDeviceIds.push('1');expect(selectedMonitorMembers(view)[0].home.id).toBe('b');
  view.homes[1].error={message:'offline directory'};expect(selectedMonitorMembers(view)).toEqual([]);
 });
 it('coalesces metadata reads and never starts a media connection to select a scope',async()=>{
  const pending=deferred<MonitorCatalog>(),load=vi.fn(()=>pending.promise),changed=vi.fn();
  const state=new MonitorCatalogController(changed,{load,change:vi.fn()});state.setAccount('account');const a=state.load(),b=state.load();expect(a).toBe(b);expect(load).toHaveBeenCalledTimes(1);expect(state.loading).toBe(true);pending.resolve(fixture());await a;expect(state.data?.homes).toHaveLength(2);expect(state.loading).toBe(false);
 });
 it('uses the next household when both lenses of a duplicate are deselected in split mode',()=>{
  const view=fixture();
  for(const row of view.homes)row.devices[0].model='chuangmi.camera.068ac1';
  const first=view.homes[0];
  first.excludedDeviceIds.push(monitorLensKey('1',0));
  expect(selectedMonitorMembers(view,undefined,undefined,true)[0].home.id).toBe('a');
  first.excludedDeviceIds.push(monitorLensKey('1',10));
  expect(monitorMembers(view,undefined,undefined,true)[0].home.id).toBe('b');
  expect(selectedMonitorMembers(view,undefined,undefined,true)[0].device.sharedReadOnly).toBe(false);
  expect(selectedMonitorMembers(view,undefined,undefined,false)[0].home.id).toBe('a');
  expect(selectedMonitorMembers(view,'a',undefined,true)).toEqual([]);
 });
 it('rejects a late old-account directory',async()=>{
  const pending=deferred<MonitorCatalog>();const state=new MonitorCatalogController(()=>{},{load:()=>pending.promise,change:vi.fn()});state.setAccount('account');const loading=state.load();state.setAccount('next');pending.resolve(fixture());await loading;expect(state.data).toBeUndefined();expect(state.loading).toBe(false);
 });
 it('does not publish a mismatched account or start another read on each render',async()=>{
  const load=vi.fn(async()=>fixture());
  const state=new MonitorCatalogController(()=>state.loadIfDue(),{load,change:vi.fn()});
  state.setAccount('another');await state.load();state.loadIfDue();
  expect(load).toHaveBeenCalledTimes(1);expect(state.data).toBeUndefined();expect(state.error).toBeTruthy();
 });
 it('projects exclusions immediately and ordered saves do not overwrite a newer choice',async()=>{
  const writes:ReturnType<typeof deferred<MonitorCatalog>>[]=[],change=vi.fn(()=>{const write=deferred<MonitorCatalog>();writes.push(write);return write.promise;});
  const state=new MonitorCatalogController(()=>{},{load:async()=>fixture(),change});state.setAccount('account');await state.load();state.select('a','1',true);state.select('a','1',false);expect(state.data?.homes[0].excludedDeviceIds).toEqual(['2']);await vi.waitFor(()=>expect(writes).toHaveLength(1));
  const old=fixture();old.homes[0].excludedDeviceIds.push('1');writes[0].resolve(old);await vi.waitFor(()=>expect(writes).toHaveLength(2));expect(state.data?.homes[0].excludedDeviceIds).toEqual(['2']);writes[1].resolve(fixture());await vi.waitFor(()=>expect(state.pending).toBe(0));
 });
 it('restores the saved selection after a failed save, and keeps partial-home errors',async()=>{
  const saved=fixture();saved.incomplete=true;saved.homes[1].error={message:'读取失败'};const state=new MonitorCatalogController(()=>{},{load:async()=>structuredClone(saved),change:async()=>{throw Error('disk');}});state.setAccount('account');await state.load();state.select('a','1',true);expect(selectedMonitorMembers(state.data!)).toEqual([]);await vi.waitFor(()=>expect(state.pending).toBe(0));expect(state.data?.homes[0].excludedDeviceIds).toEqual(['2']);expect(state.error).toContain('保存失败');expect(state.data?.incomplete).toBe(true);
 });
});

describe('monitor order persistence',()=>{
 it('expands a saved device order into independently selectable, persistent lens slots',async()=>{
  const view=fixture(),camera={...view.homes[0].devices[0],model:'chuangmi.camera.068ac1'};
  view.homes[0].devices[0]=camera;
  const fixed=monitorLensKey(camera.did,10),primary=monitorLensKey(camera.did,0);
  expect(monitorPanes(camera,true)).toEqual([
   {id:'1',selection:primary,label:'云台镜头'},{id:fixed,selection:fixed,label:'固定镜头'},
  ]);
  expect(orderMonitorPanes(['1',fixed,'2','3'],['3','1','2'])).toEqual(['3','1',fixed,'2']);
  expect(projectMonitorSelection(['1'],fixed,false,[camera])).toEqual([primary]);
  expect(monitorPaneExcluded(camera,fixed,[primary])).toBe(false);
  expect(monitorPaneExcluded(camera,primary,[primary])).toBe(true);
  view.homes[0].deviceOrder=['1',fixed,'2'];
  const transport=vi.fn(async request=>({...request,revision:1,saved:true}));
  const ordering=new MonitorOrdering(()=>{},()=>{},transport);
  ordering.account(view.scope);
  const context=catalogOrderContext(view,'a')!;
  await ordering.reorder(context,['1',fixed,'2'],['1','2',fixed]);
  expect(transport.mock.calls[0][0].deviceIds).toEqual(['1','2',fixed]);
  expect(ordering.order(context)).toEqual(['1','2',fixed]);
 });

 it('mixes shared and ordinary cameras while preserving the selected route and single-home defaults',()=>{
  const view=fixture();
  view.homes.push({home:home('@shared'),devices:[device('shared',true)],excludedDeviceIds:[]});
  view.deviceOrder=['shared','missing','3','1','3'];
  expect(orderMonitorIds(['a','b','a','new'],['missing','b','b'])).toEqual(['b','a','new']);
  expect(monitorMembers(view).map(member=>member.device.did)).toEqual(['shared','3','1','2']);
  expect(monitorMembers(view,'a').map(member=>member.device.did)).toEqual(['1','2']);
  view.homes[0].deviceOrder=['2','1'];
  expect(monitorMembers(view,'a').map(member=>member.device.did)).toEqual(['2','1']);
  view.homes[0].excludedDeviceIds.push('1');
  expect(monitorMembers(view).find(member=>member.device.did==='1')?.home.id).toBe('b');
 });

 it('accepts a complete single household in a partial directory',()=>{
  const view=fixture();view.incomplete=true;view.homes[1].error={message:'offline'};
  expect(catalogOrderContext(view,null)).toBeUndefined();
  expect(catalogOrderContext(view,'b')).toBeUndefined();
  expect(catalogOrderContext(view,'a')?.deviceIds).toEqual(['1','2']);
 });

 it('preserves off-page and excluded slots and rolls back a write silently',async()=>{
  const view=fixture();
  view.homes.push({home:home('@shared'),devices:[device('4')],excludedDeviceIds:[]});
  const write=deferred<MonitorOrderUpdate>(),save=vi.fn(()=>write.promise);
  const controller=new MonitorOrdering(()=>{},()=>{},save);controller.account(view.scope);
  const context=catalogOrderContext(view,null)!;
  const pending=controller.reorder(context,['1','3'],['3','1']);
  expect(controller.order(context)).toEqual(['3','2','1','4']);
  expect(save.mock.calls).toHaveLength(1);
  write.resolve({scope:view.scope,generation:view.generation,homeId:null,revision:1,deviceIds:['1','2','4','3'],saved:false});
  await pending;
  expect(controller.order(context)).toEqual(['1','2','4','3']);
  const failed=new MonitorOrdering(()=>{},()=>{},async()=>{throw Error('disk');});
  failed.account(view.scope);
  await failed.reorder(context,['1','3'],['3','1']);
  expect(failed.order(context)).toEqual(['1','2','3','4']);
 });

 it('advances preferences and catalog together across entries and ignores delayed replies',async()=>{
  const view=fixture(),generation=view.generation,scope=view.scope;
  const preferences=new PreferenceOperations(async()=>{throw Error('unused');},()=>{});
  preferences.reset({monitorOrderGeneration:generation,hideOffline:false,dragLocked:false,splitSwitches:false,
   hiddenDeviceIds:[],homeHiddenDeviceIds:[],roomOrders:{}});
  const reply=deferred<MonitorOrderUpdate>(),writes:MonitorOrderRequest[]=[];
  const controller=new MonitorOrdering(()=>{},update=>{
   adoptCatalogOrder(view,update);preferences.adoptMonitorOrder(update,'a');
  },request=>{
   writes.push(request);
   return writes.length===1?reply.promise:Promise.resolve({...request,saved:true,revision:request.baseRevision+1});
  });
  controller.account(scope);
  const first=controller.reorder(catalogOrderContext(view,'a')!,['1','2'],['2','1']);
  controller.receive({scope,generation,homeId:'a',deviceIds:['2','1'],revision:2,saved:true});
  reply.resolve({scope,generation,homeId:'a',deviceIds:['2','1'],revision:1,saved:true});
  await first;
  const p=preferences.view!.monitor!;
  expect(p.orderRevision).toBe(2);expect(view.homes[0].orderRevision).toBe(2);
  const fromPreferences=snapshotOrderContext(scope,generation,'a',4,view.homes[0].devices,p.deviceOrder,p.orderRevision)!;
  await controller.reorder(fromPreferences,['2','1'],['1','2']);
  await controller.reorder(catalogOrderContext(view,'a')!,['1','2'],['2','1']);
  expect(writes.map(write=>write.baseRevision)).toEqual([0,2,3]);
  expect(preferences.view!.monitor!.orderRevision).toBe(4);
  const delayed=fixture();controller.reconcile(delayed);
  expect(delayed.homes[0].deviceOrder).toEqual(['2','1']);
  controller.reconcilePreferences(scope,{...preferences.view!,monitorDeviceOrder:['3','1','2'],monitorOrderRevision:8},'a',
   update=>adoptCatalogOrder(view,update));
  expect(catalogOrderContext(view,null)?.revision).toBe(8);
  controller.receive({scope,generation,homeId:null,deviceIds:['1','2','3'],revision:7,saved:true});
  expect(view.deviceOrder).toEqual(['3','1','2']);
  controller.account('new-account');
  controller.receive({scope,generation,homeId:'a',deviceIds:['1','2'],revision:9,saved:true});
  expect(view.homes[0].orderRevision).toBe(4);
 });
});
