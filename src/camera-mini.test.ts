import {describe,expect,it,vi} from 'vitest';
import {CameraPlayer} from './camera-page';

function detail(){
 const header={append:vi.fn()};
 const target={
  data:{openMini:vi.fn(async()=>{})},headerTitle:{parentElement:header},
  miniButton:{disabled:false,remove:vi.fn()},browserView:'live',online:true,
  context:{homeId:'A',generation:4,did:'camera'},session:'opaque',epoch:1,
  primaryFramePresented:true,hasDecodedVideo:true,recordingOrTalking:false,
  qualityOps:{pendingCount:0},stage:{inert:false},quality:'hd',listening:true,primaryLensId:1,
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
 it('late success cannot close a new detail',async()=>{
  const {target,open}=detail();
  const pending=open();target.epoch++;target.session='replacement';
  await pending;expect(target.back).not.toHaveBeenCalled();expect(target.stage.inert).toBe(false);
 });
});
