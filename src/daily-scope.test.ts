import {describe,it,expect} from 'vitest';
import {dailyPanel,desktopScheduleField,desktopActionShortcut} from './daily-scope';
import type {DevicePanel} from './types';
const panel=(category:string):DevicePanel=>({did:'fixture',model:'fixture',specType:`urn:miot-spec-v2:device:${category}:0000:fixture:1`,services:[{siid:2,name:category,description:'fixture',properties:['on','mode','wireless-switch','flex-switch','reboot','temperature'].map((name,i)=>({siid:2,piid:i+1,name,description:name,format:name==='temperature'?'float':'bool',unit:name==='temperature'?'celsius':null,access:name==='temperature'?['read']:['read','write']})),actions:[{siid:2,aiid:1,name:'factory-reset',description:'reset',in:[],out:[]}]}]} as DevicePanel);
describe('daily desktop scope',()=>{
 it('keeps indicator, screen, beeper and direction settings out of all standard daily cards',()=>{
  const p=panel('air-purifier'),source=p.services[0];
  for(const [siid,name] of ['indicator-light','screen','alarm'].entries()){
    p.services.push({...source,siid:siid+3,name,properties:[{...source.properties[0],siid:siid+3,name:name==='alarm'?'alarm':'on'}]});
  }
  expect(dailyPanel(p).services.map(s=>s.name)).toEqual(['air-purifier']);
  const fan=panel('fan'),service=fan.services[0];
  service.properties.push({...service.properties[0],name:'horizontal-angle',format:'uint8',piid:15,valueRange:[0,90,1]},
    {...service.properties[0],name:'horizontal-swing',piid:16});
  expect(dailyPanel(fan).services[0].properties.map(p=>p.name)).toContain('horizontal-swing');
  expect(dailyPanel(fan).services[0].properties.map(p=>p.name)).not.toContain('horizontal-angle');
 });
 it('only keeps generic transport shortcuts after retiring the action form',()=>{
  const [service]=panel('treadmill').services;
  const [action]=service.actions;
  expect(desktopActionShortcut(service,{...action,name:'start-work'})).toBe(false);
  expect(desktopActionShortcut({...service,name:'pet-feeder'},{...action,name:'pet-food-out'})).toBe(false);
  expect(desktopActionShortcut({...service,name:'play-control'},{...action,name:'play'})).toBe(true);
  expect(desktopActionShortcut({...service,name:'play-control'},{...action,name:'play',in:[1]})).toBe(false);
  expect(desktopActionShortcut({...service,name:'split-tv'},{...action,name:'turn-off'})).toBe(true);
 });
 it('excludes device scheduling while retaining operating time readings and cooking duration',()=>{for(const [service,name]of[['fan','off-delay-time'],['delay','delay'],['light','on-delay'],['timer','on'],['outlet','countdown']])expect(desktopScheduleField(service,name)).toBe(true);for(const name of['remaining-time','target-time','left-time','current-position'])expect(desktopScheduleField('air-fryer',name)).toBe(false);});
 it('does not expose NAS or memory-card states as camera daily controls',()=>{const p=panel('camera');p.services[0].name='camera-control';for(const name of ['memory-card-management','nas']){const siid=p.services.length+2;p.services.push({...p.services[0],siid,name,properties:[{...p.services[0].properties[0],siid,name:'status',access:['read']}],actions:[]});}expect(dailyPanel(p).services.map(s=>s.name)).toEqual(['camera-control']);});
 it('keeps playback state but hides clock configuration fragments from the speaker panel',()=>{const p=panel('speaker');p.services.push({...p.services[0],siid:3,name:'clock',properties:[{...p.services[0].properties[0],siid:3,name:'status',access:['read']}],actions:[]},{...p.services[0],siid:4,name:'play-control',properties:[{...p.services[0].properties[0],siid:4,name:'playing-state',access:['read']}],actions:[]});const d=dailyPanel(p);expect(d.services.map(s=>s.name)).not.toContain('clock');expect(d.services.find(s=>s.name==='play-control')?.properties[0].name).toBe('playing-state');});
 it('keeps every switch channel power and excludes modes even from custom fallback panels',()=>{const p=panel('switch');p.services.push({...p.services[0],siid:3,properties:[{...p.services[0].properties[0],siid:3}]});const d=dailyPanel(p);expect(d.services.map(s=>s.properties.map(p=>p.name))).toEqual([['on'],['on']]);expect(d.services.every(s=>!s.actions.length)).toBe(true);expect(p.services[0].properties).toHaveLength(6);});
 it('keeps ordinary light controls and useful readings, without mode settings or arbitrary actions',()=>{const source=panel('light'),p=dailyPanel(source);expect(p.services[0].properties.map(p=>p.name)).toEqual(['on','temperature']);expect(p.services[0].actions).toEqual([]);expect(source.services[0].properties.some(p=>p.name==='mode')).toBe(true);});
 it('does not expose unknown writable properties as daily controls',()=>{const p=dailyPanel(panel('unknown'));expect(p.services[0].properties.map(p=>p.name)).toEqual(['temperature']);});
 it('retains actual camera power and television shutdown while excluding recording configuration and reset',()=>{const p=panel('camera');p.services[0].name='camera-control';const camera=dailyPanel(p);expect(camera.services[0].properties.map(p=>p.name)).toEqual(['on']);const tv=panel('television');tv.services[0].actions.push({...tv.services[0].actions[0],name:'turn-off',aiid:2});expect(dailyPanel(tv).services[0].actions.map(a=>a.name)).toEqual(['turn-off']);});
});
