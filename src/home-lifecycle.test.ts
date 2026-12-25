import {afterEach,describe,expect,it,vi} from 'vitest';
import {App} from './main';
import {showToast} from './ui/toast';
import type {Device} from './types';

vi.mock('./ui/motion',()=>({enter:vi.fn(),leave:vi.fn(),prefersReducedMotion:()=>false}));
vi.mock('./ui/toast',()=>({showToast:vi.fn(),clearToast:vi.fn()}));
vi.mock('./desktop-fullscreen',()=>({setNativeFullscreen:vi.fn(async()=>{}),nativeFullscreen:()=>false,adoptFullscreen:vi.fn()}));

afterEach(()=>{vi.unstubAllGlobals();vi.clearAllMocks();});

describe('login and cloud refusal feedback',()=>{
 const failure={kind:'clientWithdrawn',message:'请求被拒绝',retryable:false,retryAfterSeconds:90};
 function fixture(){
  vi.stubGlobal('document',{body:{}});
  return Object.assign(Object.create(App.prototype),{
   loginEpoch:4,loginState:'ready',session:{loggedIn:true},homeEpoch:3,roomId:'room',
   snapshot:{homeId:'home',generation:2,devices:[{did:'kept'}]},
   transport:{refreshDevices:vi.fn().mockRejectedValue(failure),pollLogin:vi.fn().mockRejectedValue(failure)},
   backgroundPaused:()=>false,render:vi.fn(),syncInventoryRetry:vi.fn(),scheduleHomeRefresh:vi.fn(),
  });
 }
 it.each([true,false])('preserves inventory and only notifies foreground reads (automatic=%s)',async automatic=>{
  const c=fixture(),snapshot=c.snapshot;
  await c.refreshDevices(automatic);
  expect(c.snapshot).toBe(snapshot);
  expect(c.session.loggedIn).toBe(true);
  expect(c.roomId).toBe('room');
  expect(c.render).not.toHaveBeenCalled();
  expect(c.syncInventoryRetry).toHaveBeenCalledOnce();
  expect(showToast).toHaveBeenCalledTimes(automatic?0:1);
  c.retryInventory();
  expect(c.transport.refreshDevices).toHaveBeenCalledExactlyOnceWith('home',2,!automatic);
  expect(showToast).toHaveBeenLastCalledWith(document.body,expect.stringMatching(/秒后重试/),false);
 });
 it('discards an old QR failure and an old home failure after switching sessions',async()=>{
  const c=fixture();
  const pending=[c.pollLogin(4,'old'),c.refreshDevices()];
  ++c.loginEpoch;++c.homeEpoch;
  await Promise.all(pending);
  expect(showToast).not.toHaveBeenCalled();
  expect(c.homeError).toBeUndefined();
  expect(c.render).not.toHaveBeenCalled();
 });
});

describe('empty household lifecycle',()=>{
 it.each([
  ['empty with split switches',[],true,false],
  ['ordinary devices with split switches',[{}],true,false],
  ['split channels with split switches disabled',[{controlServiceId:2}],false,false],
  ['split channels with split switches enabled',[{controlServiceId:2}],true,true],
 ] as const)('refreshes inventory for %s with only the needed card request',async(_label,devices,splitSwitches,expectCards)=>{
  const snapshot={homeId:'home',generation:1,devices:devices as readonly Partial<Device>[]};
  const controller={
   snapshot,homeEpoch:1,transport:{refreshDevices:vi.fn(async()=>snapshot)},backgroundPaused:()=>false,
   hasSharedRoom:()=>false,preferences:{view:{splitSwitches}},loadHomeCards:vi.fn(),
   scenes:{load:vi.fn(),usage:{connect:vi.fn()}},applyDeferredUpdates:vi.fn(),scheduleHomeRefresh:vi.fn(),handleSessionError:vi.fn(),
  };
  await App.prototype['refreshDevices'].call(controller,true);
  expect(controller.transport.refreshDevices).toHaveBeenCalledOnce();
  expect(controller.scenes.usage.connect).toHaveBeenCalledExactlyOnceWith(snapshot);
  expect(controller.loadHomeCards).toHaveBeenCalledTimes(Number(expectCards));
  expect(controller.handleSessionError).not.toHaveBeenCalled();
  expect(controller.scheduleHomeRefresh).toHaveBeenCalledOnce();
 });

 it.each([[false,false],[true,false],[false,true]])('exits monitor with scope flags %s/%s', (monitorAllActive,monitorAllHomes)=>{
  vi.stubGlobal('window',{});
  vi.stubGlobal('document',{fullscreenElement:null});
  const controller={
   monitorAllActive,preferences:{view:{monitorAllHomes}},monitorStartEpoch:1,
   cancelStartupMonitor:vi.fn(),monitorWall:{close:vi.fn()},monitorCatalog:{load:vi.fn()},loadPreferences:vi.fn(),render:vi.fn(),
  };
  App.prototype['exitMonitor'].call(controller);
  expect(controller.monitorWall.close).toHaveBeenCalledOnce();
  expect(controller.monitorCatalog.load).toHaveBeenCalledTimes(Number(monitorAllActive||monitorAllHomes));
  expect(controller.monitorAllActive).toBe(false);
 });

 it('retries selecting the failed household before preferences can be loaded',()=>{
  const controller={selectedHomeId:'failed-home',selectHome:vi.fn(),loadPreferences:vi.fn(),loadHomes:vi.fn()};
  App.prototype['retryHomeSettings'].call(controller);
  expect(controller.selectHome).toHaveBeenCalledExactlyOnceWith('failed-home');
  expect(controller.loadPreferences).not.toHaveBeenCalled();
 });
});

describe('desktop pin routing',()=>{
 const did='@peripheral:'+'b'.repeat(64),pluginId='local';
 const fixture=()=>({
   session:{loggedIn:true},selectedHomeId:'B',snapshot:{homeId:'B',devices:[]},homes:[{id:'A'}],
   currentDevice:vi.fn(),closeDeviceMenu:vi.fn(),clearPanel:vi.fn(),cancelStartupMonitor:vi.fn(),
   render:vi.fn(),loadHomes:vi.fn(),selectHome:vi.fn(),openPanel:vi.fn(),openDevices:vi.fn(),
   plugins:{enabledPlugins:[{manifest:{id:pluginId}}],endpoints:[{cardId:did,pluginId,id:'ep'}],scan:vi.fn()},
   peripheralPluginsInRoom:()=>new Set([pluginId]),pluginDeviceId:undefined,
 });
 it('opens a local pin inside B even if A no longer exists',async()=>{
   const c={...fixture(),homes:[],settingsOpen:true,monitorWall:{active:true},exitMonitor:vi.fn(()=>{c.monitorWall.active=false;})};
   await App.prototype['openDesktopWidget'].call(c,'A',did,false,pluginId);
   expect(c.exitMonitor).toHaveBeenCalledWith(false);
   expect(c.openDevices).toHaveBeenCalledWith(pluginId);
   expect(c.pluginDeviceId).toBe('ep');
   expect(c.selectedHomeId).toBe('B');
   expect(c.loadHomes).not.toHaveBeenCalled();
   expect(c.selectHome).not.toHaveBeenCalled();
 });
 it('ignores late plugin scans and invalid pin events',async()=>{
   const c=fixture(), endpoints=c.plugins.endpoints;
   c.plugins.endpoints=[];
   c.plugins.scan.mockImplementation(()=>{c.selectedHomeId='C';c.plugins.endpoints=endpoints;});
   await App.prototype['openDesktopWidget'].call(c,'A',did,false,pluginId);
   await App.prototype['openDesktopWidget'].call(c,'A',did);
   expect(c.pluginDeviceId).toBeUndefined();
   expect(c.selectHome).not.toHaveBeenCalled();
 });
 it('still selects A for its cloud device',async()=>{
   const c=fixture();
   c.selectHome.mockImplementation(()=>Object.assign(c.snapshot,{homeId:'A',devices:[{did:'cloud'}]}));
   await App.prototype['openDesktopWidget'].call(c,'A','cloud');
   expect(c.selectHome).toHaveBeenCalledWith('A');
   expect(c.openPanel).toHaveBeenCalledWith({did:'cloud'});
 });
});
