import {describe,expect,it,vi} from 'vitest';
import {CameraPlayer} from './camera-page';

function detail(){
 const header={append:vi.fn()};
 const target={
  data:{openMini:vi.fn(async()=>{})},headerTitle:{parentElement:header},
  miniButton:{disabled:false,remove:vi.fn()},browserView:'live',online:true,
  context:{homeId:'A',generation:4,did:'camera'},session:'opaque',epoch:1,
  primaryFramePresented:true,hasDecodedVideo:true,recordingOrTalking:false,
  source:{returnCameraMini:vi.fn(async()=>{})},miniReturnArmed:true,sharedViewing:true,
  qualityOps:{pendingCount:0},stage:{inert:false,isConnected:true},quality:'hd',listening:true,primaryLensId:1,
  back:vi.fn(),syncMini:CameraPlayer.prototype['syncMini'],
 };
 return {target,sync:()=>target.syncMini.call(target),open:()=>CameraPlayer.prototype['openMini'].call(target)};
}

describe('camera mini entry',()=>{
 it('attaches only to live detail and disables before frames or during protected work',()=>{
  const {target,sync}=detail();
  sync();
  expect(target.headerTitle.parentElement.append).toHaveBeenCalledWith(target.miniButton);
  expect(target.miniButton.disabled).toBe(false);
  for(const changes of [{online:false},{primaryFramePresented:false},{hasDecodedVideo:false},{recordingOrTalking:true},{starting:true},{stopping:true},{operation:true},{soundPending:true},{miniPending:true}]){
   const c=detail();Object.assign(c.target,changes);c.sync();
   expect(c.target.miniButton.disabled).toBe(true);
  }
  for(const browserView of ['care','playback']){
   target.browserView=browserView;sync();expect(target.miniButton.remove).toHaveBeenCalled();
  }
 });
 it('coalesces double activation and waits for the destination frame',async()=>{
  const {target,open}=detail();
  const first=open(),second=open();
  expect(target.stage.inert).toBe(true);
  expect(target.data.openMini).toHaveBeenCalledTimes(1);
  expect(target.data.openMini).toHaveBeenCalledWith(target.context,'opaque','hd',true,1);
  expect(target.back).not.toHaveBeenCalled();
  await Promise.all([first,second]);
  expect(target.back).toHaveBeenCalledOnce();
  expect(target.stage.inert).toBe(false);
 });
 it('takes back only a presented shared live session once and interlocks the mini button',async()=>{
  const {target,sync}=detail();
  const frame=()=>CameraPlayer.prototype['returnMiniOnFrame'].call(target);
  target.stage.isConnected=false;frame();expect(target.source.returnCameraMini).not.toHaveBeenCalled();
  target.stage.isConnected=true;frame();frame();sync();
  expect(target.miniButton.disabled).toBe(true);
  expect(target.source.returnCameraMini).toHaveBeenCalledOnce();
  expect(target.source.returnCameraMini).toHaveBeenCalledWith(target.context,'opaque');
  await Promise.resolve();await Promise.resolve();
  expect(target.miniButton.disabled).toBe(false);
  expect(target.back).not.toHaveBeenCalled();
 });
 it('never retires a mini for unrelated, outgoing or non-live views',()=>{
  for(const patch of [{session:undefined},{miniReturnArmed:false},{sharedViewing:false},{miniPending:true},
   {switchingMedia:true},{stopping:true},{backgrounded:true},{browserView:'care'},{clip:{}},{cloudEvent:{}}]){
   const {target}=detail();Object.assign(target,patch);
   CameraPlayer.prototype['returnMiniOnFrame'].call(target);
   expect(target.source.returnCameraMini).not.toHaveBeenCalled();
  }
 });
 it('late success cannot close a new detail',async()=>{
  const {target,open}=detail();
  const pending=open();target.epoch++;target.session='replacement';
  await pending;expect(target.back).not.toHaveBeenCalled();expect(target.stage.inert).toBe(false);
 });
});
