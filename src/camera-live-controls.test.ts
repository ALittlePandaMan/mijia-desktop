import {describe,expect,it} from 'vitest';
import {canMoveLens,sessionControls} from './camera-live-controls';
import {cameraMediaProfile} from './camera-profiles';
import type {CameraFeatures,CameraMediaEvidence} from './camera-types';

const all={talk:true,ptz:true};
const none={talk:false,ptz:false};
const features:CameraFeatures={...all,qualities:[],listen:true,playback:false};

describe('authenticated live camera controls',()=>{
 it('keeps model identity, firmware gates and each Y2 audio format separate',()=>{
  for(const [suffix,codec,sampleRate] of [
   ['036a02','pcma',8000],['046b02','opus',16000],['046d02','opus',16000],
  ] as const){
   expect(cameraMediaProfile('chuangmi.camera.'+suffix)).toMatchObject({ptz:true,talk:{codec,sampleRate}});
  }
  expect(cameraMediaProfile('mijia.camera.v3')).toBeUndefined();
  expect(cameraMediaProfile('mijia.camera.v3',false)).toBeUndefined();
  expect(cameraMediaProfile('mijia.camera.v3',true)).toMatchObject({ptz:false,talk:{codec:'pcma',sampleRate:8000}});
  expect(cameraMediaProfile('unknown.camera.046b02')).toBeUndefined();
 });
 it('accepts only explicit native control grants on LAN, punch and relay',()=>{
  const blocked:CameraMediaEvidence[]=[
   {},{controls:all},{protocolId:4},{protocolId:4,route:'cloud',controls:all,videoOnly:true},
   {protocolId:1,tutkVersion:25,route:'cloud',controls:all},
   {protocolId:1,tutkVersion:18,controls:all},{protocolId:1,controls:all},{protocolId:6,controls:all},
  ];
  expect(sessionControls()).toEqual(none);
  for(const evidence of blocked)expect(sessionControls(evidence)).toEqual(none);
  for(const route of ['lan','punch','relay'] as const){
   expect(sessionControls({protocolId:4,route,controls:all})).toEqual(all);
   expect(sessionControls({protocolId:1,tutkVersion:25,route,controls:{...none,talk:true}})).toEqual({...none,talk:true});
   expect(sessionControls({protocolId:1,tutkVersion:25,route,controls:none})).toEqual(none);
   expect(sessionControls({protocolId:1,tutkVersion:25,route,videoOnly:true,controls:all})).toEqual(all);
  }
 });
 it('only moves a confirmed motorized lens when both grants allow it',()=>{
  expect(canMoveLens(undefined,0,all)).toBe(false);
  expect(canMoveLens(features,0,none)).toBe(false);
  expect(canMoveLens({...features,ptz:false},0,all)).toBe(false);
  expect(canMoveLens(features,0,all)).toBe(true);
  const dual={...features,lenses:[{id:0,label:'云台',ptz:true},{id:10,label:'固定',ptz:false}]};
  expect(canMoveLens(dual,0,all)).toBe(true);
  expect(canMoveLens(dual,10,all)).toBe(false);
  expect(canMoveLens({...features,lenses:[dual.lenses[1]]},0,all)).toBe(false);
 });
});
