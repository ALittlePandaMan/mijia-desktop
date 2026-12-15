import {afterEach,expect,it,vi} from 'vitest';
import {invoke} from '@tauri-apps/api/core';
import {CameraAttempt,parseCameraDiagnostic} from './camera-diagnostic';
import {PlaybackTrace} from './camera-playback-trace';
import {watchCamera,clearFeedbackCamera} from './feedback-camera';
import energy from './energy-profiles.json';
import vocabulary from '../website/feedback/feedback-vocabulary.json';
import curtain from '../website/feedback/fixtures/curtain.json';
import camera from '../website/feedback/fixtures/camera.json';
import outlet from '../website/feedback/fixtures/outlet.json';

vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(async()=>{})}));
afterEach(()=>{clearFeedbackCamera();vi.unstubAllGlobals();vi.clearAllMocks();});

it('keeps the feedback validator aligned with the client meter profiles',()=>{
 expect(vocabulary.meterStandard).toEqual(energy.standard);
 expect(vocabulary.meterUnits).toEqual(energy.units);
 expect(vocabulary.conflicting).toEqual(energy.conflictingCounters);
 expect(vocabulary.meterBindings).toEqual(energy.bindings.filter(b=>b.divisor).map(b=>
  [b.model,b.siid,b.piid,b.service,b.name,b.format,b.unit,b.kind,b.divisor,b.specs]));
 const denied=energy.bindings.filter(b=>!b.divisor).map(b=>[b.model,b.kind==='statistics'?'energy':b.kind].join('/'));
 expect(new Set(vocabulary.unverifiedMeters.map(pair=>pair.join('/')))).toEqual(new Set(denied));
});

it('shares the native fixtures and every allowed camera stage with the service',()=>{
 expect(vocabulary.camera.stage).toHaveLength(13);
 for(const stage of vocabulary.camera.stage){
  expect(parseCameraDiagnostic({stage,secret:'CANARY'})).toEqual({stage});
 }
 for(const data of [camera,curtain,outlet]){
  expect(data.schemaVersion).toBe(2);
  expect(JSON.stringify(data)).not.toMatch(/CANARY|"identities"|"did"|"homeId"/);
 }
 expect(camera.camera).toMatchObject({stage:'cloudPlaylist',businessCode:403,priorError:{stage:'transport'}});
 expect(curtain.services[0].properties.find(p=>p.name==='current-position')?.cachedValue).toBe(0);
 expect(outlet.services[0].properties[0].meter.divisor).toBe(100);
});

it('projects both decoders without identity, free text or optimistic first frame',()=>{
 const source=new CameraAttempt(),secondary=new PlaybackTrace();
 source.begin();
 source.mark('authenticated');source.mark('firstMedia');source.format('hevc',16000);
 source.observeTransport({transport:'udp',route:'relay',protocolId:1,legacyMode:'signed',networkPackets:74});
 source.playback.enter('system',1);
 secondary.enter('software',2);
 secondary.worker('frame');
 secondary.settled('system',1,true,true);
 source.fail({message:'CANARY IP 192.0.2.1 token=secret https://example.invalid',kind:'videoDecode',retryable:true},10);
 expect(source.feedback(secondary)).toMatchObject({branch:'legacy',protocol:1,legacyAuth:'signed',
  playback:{framePresented:false},secondaryPlayback:{framePresented:false,ffmpegFrame:true,ignoredCallbacks:1}});
 source.rendered(640,360,0);
 expect(source.feedback(secondary)).toMatchObject({kind:'videoDecode'});
 expect(JSON.stringify(source.feedback(secondary))).not.toMatch(/identities|CANARY|summary|192\.0|example.invalid|secret/);
 source.rendered(640,360,10);
 expect(source.feedback(secondary)).not.toHaveProperty('kind');
});

const target={homeId:'home-canary',generation:1,did:'device-canary'};
const scopes=[
 {target},{target:{...target,galleryId:'gallery'}},
 {target,previewId:'home'},{target,previewId:'pinned'},
 {monitor:{...target,viewerId:'embedded',revision:1}},
 {monitor:{...target,viewerId:'detached',revision:2}},
];
const settle=()=>new Promise(resolve=>setTimeout(resolve,0));
it.each(scopes)('coalesces milestones and suppresses late callbacks for %j',async scope=>{
 vi.stubGlobal('window',{__TAURI_INTERNALS__:{}});
 const source=new CameraAttempt();source.begin();
 const stop=watchCamera(scope,source);
 await settle();
 source.mark('authenticated');source.mark('firstMedia');source.format('h264');
 source.playback.enter('system',1);
 for(let n=0;n<100;n++){
  source.observeTransport({protocolId:4,route:'lan',networkPackets:n});
  source.playback.rendered();source.rendered(800,450);
  if(n===2)await settle();
 }
 await settle();
 const calls=vi.mocked(invoke).mock.calls;
 expect(calls).toHaveLength(2);
 expect(calls[0]).toEqual(['feedback_observation',expect.objectContaining({...scope,sequence:0})]);
 expect(calls[1][1]).toMatchObject({sequence:1,camera:{codec:'h264',playback:{framePresented:true}}});
 expect(JSON.stringify((calls[1][1] as {camera:unknown}).camera)).not.toMatch(/canary/);
 clearFeedbackCamera();source.fail({kind:'videoDecode',message:'CANARY',retryable:true});stop();
 await settle();
 expect(calls).toHaveLength(2);
});
