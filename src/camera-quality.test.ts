import {afterEach,describe,expect,it,vi} from 'vitest';
import {cameraQualityButtonLabel,cameraQualityOptions,rememberedCameraQuality} from './camera-quality';
import {CameraQualityReadings} from './camera-quality-readings';
import cameraProfiles from './camera-profiles.json';

afterEach(()=>vi.unstubAllGlobals());
describe('camera quality persistence boundaries',()=>{
  const camera={homeId:'home-a',did:'camera-a',generation:1};
  function storage(value:string){
    vi.stubGlobal('localStorage',{getItem:(key:string)=>key==='mijia.camera-quality.v1:["home-a","camera-a","model-a"]'?value:null});
  }
  it('restores the selected profile across openings without sharing it with another identity',()=>{
    storage('uhd');
    expect(rememberedCameraQuality({...camera,generation:9},'model-a')).toBe('uhd');
    for(const c of [{...camera,did:'camera-b'},{...camera,homeId:'home-b'}])expect(rememberedCameraQuality(c,'model-a')).toBe('auto');
    expect(rememberedCameraQuality(camera,'changed-model')).toBe('auto');
  });
  it('does not accept malformed or arbitrary stored profiles',()=>{
    storage('{bad-json');expect(rememberedCameraQuality(camera,'model-a')).toBe('auto');
    storage('url:arbitrary');expect(rememberedCameraQuality(camera,'model-a')).toBe('auto');
  });
  it('keeps playback usable if the browser denies local storage',()=>{
    vi.stubGlobal('localStorage',{getItem:()=>{throw Error('denied')},setItem:()=>{throw Error('full')}});
    expect(rememberedCameraQuality(camera,'model-a')).toBe('auto');
  });
});

describe('effective camera quality tiers',()=>{
 const presets=[{id:'sd',label:'流畅',wireValue:1},{id:'hd',label:'高清',wireValue:2},{id:'uhd',label:'超清',wireValue:3,resolution:'2960×1666'},{id:'auto',label:'自动',wireValue:0}];
 const low={width:848,height:480},high={width:2960,height:1666},middle={width:1920,height:1080};
 const options=(sizes={})=>cameraQualityOptions(presets,sizes);
 it('uses native tier names even when two models share the same wire value',()=>{
  const forModel=(model:string)=>cameraProfiles.media.find(p=>p.models.includes(model))!.qualities.map(q=>({id:q.id,label:q.label,wireValue:q.value}));
  const c302=forModel('xiaomi.camera.c302'),series069=forModel('xiaomi.camera.069a03');
  expect(cameraQualityOptions(c302).map(q=>[q.mode,q.label])).toEqual([['hd','高清'],['sd','流畅'],['auto','自动']]);
  expect(cameraQualityOptions(series069).map(q=>[q.mode,q.label])).toEqual([['uhd','超清'],['hd','高清'],['sd','流畅'],['auto','自动']]);
  expect(cameraQualityButtonLabel(c302,'hd')).toBe('高清');
  expect(cameraQualityButtonLabel(series069,'uhd')).toBe('超清');
 });
 it('keeps native HD available on every registered model even after a temporary low picture',()=>{
  for(const profile of cameraProfiles.media){
   const profiles=profile.qualities.map(q=>({id:q.id,label:q.label,wireValue:q.value}));
   const hd=profiles.find(q=>q.id==='hd'),sd=profiles.find(q=>q.id==='sd');
   const choices=cameraQualityOptions(profiles,{sd:low,hd:low,uhd:low});
   expect(choices.some(q=>q.id==='hd'),profile.models.join(',')).toBe(!!hd&&hd.wireValue!==sd?.wireValue);
   expect(choices.some(q=>q.id==='sd')).toBe(!!sd);
   expect(choices.some(q=>q.id==='auto')).toBe(profiles.some(q=>q.id==='auto'));
  }
  const alias=presets.map(q=>q.id==='hd'?{...q,wireValue:1}:q);
  expect(cameraQualityOptions(alias).find(q=>q.id==='sd')?.aliases).toContain('hd');
 });
 it('offers HD, smooth and auto for the Mijia camera after a low-stream restart',()=>{
  const v3=cameraProfiles.media.find(p=>p.models.includes('mijia.camera.v3'))!.qualities
   .map(q=>({id:q.id,label:q.label,wireValue:q.value}));
  const readings=new CameraQualityReadings();
  readings.reset('sd');
  for(let i=0;i<3;i++)readings.observe(0,low,'before','sd');
  readings.begin('hd');readings.confirm('hd');
  for(let i=0;i<3;i++)readings.observe(0,low,'after','hd');
  expect(readings.takeLowQualityRetry(0,v3)).toBe(true);
  expect(readings.takeLowQualityRetry(0,v3)).toBe(false);
  const sizes=readings.sizes(0);
  expect(cameraQualityOptions(v3,sizes).map(q=>q.label)).toEqual(['高清','流畅','自动']);
  expect(cameraQualityButtonLabel(v3,'hd',sizes)).toBe('高清');
 });
 it('merges an ultra preset that actually returns the low stream without hiding the real high stream',()=>{
  const sizes={sd:low,hd:high,uhd:low};
  expect(options(sizes).map(q=>[q.id,q.label,q.aliases])).toEqual([['hd','高清',[]],['sd','流畅',['uhd']],['auto','自动',[]]]);
  expect(cameraQualityButtonLabel(presets,'uhd',sizes)).toBe('流畅');
 });
 it('recognizes the declared standard-definition height when Ultra first returns it',()=>{
  const declared=presets.map(profile=>profile.id==='sd'?{...profile,label:'480P'}:profile);
  expect(cameraQualityButtonLabel(declared,'uhd',{uhd:low})).toBe('流畅');
  expect(cameraQualityButtonLabel(declared,'uhd',{uhd:high})).toBe('超清');
  expect(cameraQualityButtonLabel(declared,'uhd',{sd:middle,uhd:low})).toBe('超清');
 });
 it('tries a fresh live start only once for a confirmed Ultra choice that delivers the measured low stream',()=>{
  const readings=new CameraQualityReadings();
  readings.reset('sd');
  for(let i=0;i<3;i++)readings.observe(0,low,'low','sd');
  readings.begin('uhd');
  for(let i=0;i<3;i++)readings.observe(0,low,'old','uhd');
  expect(readings.takeLowQualityRetry(0,presets)).toBe(false);
  readings.confirm('uhd');
  for(let i=0;i<3;i++)readings.observe(10,high,'fixed','uhd');
  expect(readings.takeLowQualityRetry(10,presets)).toBe(false);
  readings.observe(0,low,'main','uhd');
  readings.observe(0,low,'main','uhd');
  expect(readings.takeLowQualityRetry(0,presets)).toBe(false);
  readings.observe(0,low,'main','uhd');
  expect(readings.takeLowQualityRetry(0,presets)).toBe(true);
  expect(readings.takeLowQualityRetry(0,presets)).toBe(false);
  readings.reset('uhd');
  for(let i=0;i<3;i++)readings.observe(0,low,'reopened','uhd');
  expect(readings.takeLowQualityRetry(0,presets)).toBe(false);
 });
 it('keeps three genuine sizes and merges high aliases under the high manual option',()=>{
  expect(options({sd:low,hd:middle,uhd:high}).map(q=>q.label)).toEqual(['超清','高清','流畅','自动']);
  expect(options({sd:low,hd:high,uhd:high})[0]).toMatchObject({id:'hd',aliases:['uhd'],label:'高清'});
  expect(cameraQualityButtonLabel(presets,'uhd',{hd:high,uhd:high})).toBe('高清');
  expect(options({sd:low,hd:low,uhd:high}).map(q=>q.label)).toEqual(['超清','高清','流畅','自动']);
  expect(cameraQualityOptions(presets.map(q=>q.id==='uhd'?{...q,wireValue:2}:q)).map(q=>q.id)).toEqual(['hd','sd','auto']);
  expect(cameraQualityOptions(presets.map(q=>q.id==='hd'?{...q,resolution:'2960×1666'}:q)).map(q=>q.id)).toEqual(['uhd','hd','sd','auto']);
  expect(cameraQualityOptions(presets,{sd:low,hd:high,auto:low}).map(q=>q.id)).toEqual(['uhd','hd','sd','auto']);
 });
 it('uses stable acknowledged frames separately for each lens and rejects storage, transition, and background frames',()=>{
  vi.stubGlobal('localStorage',{getItem:()=>JSON.stringify([{key:'oldCache',lenses:[[0,{sd:low,uhd:low}]]}])});
  const readings=new CameraQualityReadings(),context={homeId:'proof-home',generation:31,did:'lens-camera'};
  readings.bind(context,'fixture');readings.reset('hd');
  const observe=(lens:number,size=high,quality='hd',stream='codec-1')=>readings.observe(lens,size,stream,quality);
  observe(0);observe(0);expect(readings.sizes(0).hd).toBeUndefined();observe(0);expect(readings.sizes(0).hd).toEqual(high);
  readings.begin('uhd');for(let i=0;i<6;i++)observe(0,low,'sd');
  readings.confirm('uhd');for(let i=0;i<6;i++){readings.observe(0,low,'background');observe(0,low,'sd');}
  expect(readings.sizes(0).uhd).toBeUndefined();
  for(let i=0;i<3;i++){observe(0,low,'uhd','codec-2');observe(10,high,'uhd','codec-9');}
  expect(readings.sizes(0).uhd).toEqual(low);expect(readings.sizes(10).uhd).toEqual(high);
  readings.reset('sd');
  for(let i=0;i<3;i++){observe(0,low,'sd','codec-3');observe(10,low,'sd','codec-10');}
  expect(cameraQualityButtonLabel(presets,'uhd',readings.sizes(0))).toBe('流畅');
  expect(cameraQualityButtonLabel(presets,'uhd',readings.sizes(10))).toBe('超清');
  readings.bind({...context,generation:32},'fixture');readings.reset('uhd');expect(readings.sizes(0).uhd).toBeUndefined();
 });
});
