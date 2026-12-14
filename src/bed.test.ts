import {describe,expect,it} from 'vitest';
import {BedPositionWatch,bedCommandAvailable,bedCommandReady,bedControls} from './bed';
import specs from './fixtures/bed-specs.json';
import {mediaSpecPanel} from './fixtures/television-sample';
import {climateStepValue} from './panel-layout';

function fixture(model:keyof typeof specs='qushui.bed.okin1'){
  const panel=mediaSpecPanel(model,specs[model]);
  panel.did='mock-'+model;
  for(const p of panel.services.flatMap(s=>s.properties)){
    p.value=p.format==='bool'?p.name==='remote-controllable':p.valueList?.[0]?.value??p.valueRange?.[0];
    if(!p.access.includes('read')){delete p.value;delete p.code;}
  }
  return panel;
}

describe('posture-only smart beds and mattresses',()=>{
  it('tracks travel until the live positions settle, with a hard deadline for missing readings',()=>{
    const panel=fixture(),watch=new BedPositionWatch(0);
    const axes=bedControls(panel).axes;
    expect(watch.delay(0)).toBe(250);
    watch.observe(panel,250);
    expect(watch.delay(1000)).toBe(750);
    axes[1].property.value=10;
    watch.observe(panel,3000);
    watch.observe(panel,5000);
    expect(watch.delay(5000)).toBe(750);
    expect(watch.delay(6500)).toBeUndefined();
    const missing=new BedPositionWatch(7000);
    axes[0].property.code=-1;
    missing.observe(panel,7500);
    expect(missing.delay(14000)).toBe(750);
    expect(missing.delay(37000)).toBeUndefined();
  });
  it('uses the exact Steady axes, ranges and existing Mi Home slots without exposing saves',()=>{
    const panel=fixture(),controls=bedControls(panel);
    const {ready,axes,groups,memories}=controls;
    expect(ready).toBe(true);
    expect(axes.map(a=>[a.part,a.unit,a.property.siid,a.property.piid,a.property.valueRange])).toEqual([
      ['背部','°',3,1,[0,60,1]],['腿部','°',4,1,[0,40,1]],['腰部','mm',2,6,[0,100,5]],
    ]);
    expect(climateStepValue(axes[2].property,1)).toBe(5);
    expect(()=>climateStepValue(axes[2].property,-1)).toThrow();
    expect(groups.map(g=>g.choices.map(c=>c.label))).toEqual([['阅读','零重力','防打鼾','电视','平躺','撑腰模式','护脊模式','养护模式']]);
    expect(memories).toHaveLength(2);
    const save=panel.services.find(s=>s.siid===7)!.properties.find(p=>p.piid===2)!;
    for(const m of memories){
      expect(m.recall).toMatchObject({property:{siid:2,piid:4},value:8+m.slot,momentary:false});
      expect(bedCommandAvailable(controls,m.recall)).toBe(true);
      expect(bedCommandAvailable(controls,{property:save,value:8+m.slot,momentary:true})).toBe(false);
    }
  });
  it('keeps separate memory slot and verb encodings, including zero',()=>{
    const panel=fixture('qushui.bed.009');
    const slot=bedControls(panel).memories[1];
    expect(slot.recall).toMatchObject({property:{siid:7,piid:2},value:1,momentary:true});
    const property=panel.services.find(s=>s.siid===7)!.properties.find(p=>p.piid===2)!;
    expect(bedCommandAvailable(bedControls(panel),{property,value:2,momentary:true})).toBe(false);
    const mattress=bedControls(fixture('bw1994.mattress.cnx25'));
    expect(mattress.memories[0].recall).toMatchObject({property:{siid:3,piid:10},value:0});
    expect(mattress.memories.map(m=>m.slot)).toEqual([1,2]);
    expect(mattress.axes.map(a=>a.part)).toEqual(['背部','腿部']);
  });
  it('rejects save actions and stale recalls even if the device still supports saving',()=>{
    const panel=fixture('ql0782.bed.001');
    const {memories,groups}=bedControls(panel);
    expect(groups.map(g=>g.label)).toEqual(['背部升降','腿部升降','模式']);
    const service=panel.services.find(s=>s.siid===6)!;
    const action=service.actions.find(a=>a.name==='memory-location-save')!;
    expect(bedCommandAvailable(bedControls(panel),{action,inputs:[2]})).toBe(false);
    expect(bedCommandAvailable(bedControls(panel),memories[1].recall)).toBe(true);
    service.properties.find(p=>p.name==='memory-location')!.access=['read'];
    expect(bedControls(panel).memories).toEqual([]);
    expect(bedCommandAvailable(bedControls(panel),memories[1].recall)).toBe(false);
  });
  it('keeps each side isolated even for repeated service names',()=>{
    const twins=bedControls(fixture('qushui.bed.twins'));
    const [left,right]=twins.memories;
    expect(left.recall).toMatchObject({property:{siid:10,piid:1},value:9});
    expect(right.recall).toMatchObject({property:{siid:11,piid:1},value:9});
    expect([left.side,right.side]).toEqual(['左侧','右侧']);
    const split=bedControls(fixture('xhjtkj.bed.e10rs'));
    expect(split.axes.map(a=>[a.side,a.part,a.property.siid])).toEqual([
      ['左侧','背部',3],['右侧','背部',9],['左侧','腿部',4],['右侧','腿部',10],
    ]);
    expect(split.groups.map(g=>g.label)).toEqual(['左侧模式','右侧模式']);
  });
  it('only exposes the available controls and never guesses save, direction or abdominal commands',()=>{
    const modes=bedControls(fixture('mpe.mattress.xmgjb'));
    expect(modes.axes).toEqual([]);
    expect(modes.memories).toEqual([]);
    expect(modes.groups.map(g=>g.label)).toEqual(['模式']);
    const recall=bedControls(fixture('miwu.bed.1yznc'));
    expect(recall.memories.map(m=>m.slot)).toEqual([1,2,3]);
    expect(recall.memories.every(m=>bedCommandAvailable(recall,m.recall))).toBe(true);
    const legs=fixture('qushui.mattress.mt');
    const prop=legs.services.flatMap(s=>s.properties).find(p=>p.name==='left-leg')!;
    prop.valueList=prop.valueList!.filter(c=>c.description!=='Stop');
    expect(bedControls(legs).groups.map(g=>g.label)).toEqual(['右侧腿部升降']);
    const panel=fixture(),s=panel.services.find(s=>s.siid===4)!;
    s.name='abdomen-control';
    expect(bedControls(panel).axes.map(a=>a.part)).toEqual(['背部','腰部']);
    s.properties[0].name='abdomen-angle';
    expect(bedControls(panel).axes.map(a=>a.part)).toEqual(['背部','腹部','腰部']);
    s.properties[0].valueRange=[0,40,0];
    expect(bedControls(panel).axes.map(a=>a.part)).toEqual(['背部','腰部']);
  });
  it('fails closed on unavailable, stale or duplicate control data without blocking unrelated valid fields',()=>{
    const panel=fixture();
    const controls=bedControls(panel);
    for(const prop of panel.services.flatMap(s=>s.properties).filter(p=>['fault','physical-controls-locked','remote-controllable'].includes(p.name))){
      const original=prop.value;
      prop.code=-1;prop.lastReported={value:original!,retrievedAt:123,updatedAt:123};
      expect(bedControls(panel).ready).toBe(false);
      prop.code=0;prop.value=prop.name==='fault'?1:!original;
      expect(bedCommandAvailable(bedControls(panel),controls.memories[0].recall)).toBe(false);
      prop.value=original;prop.pending='sending';
      expect(bedControls(panel).ready).toBe(false);
      delete prop.pending;
    }
    const bed=panel.services.find(s=>s.siid===2)!;
    const mode=bed.properties.find(p=>p.name==='mode')!;
    mode.code=-1;
    expect(bedCommandReady(controls.groups[0].choices[0].command)).toBe(false);
    expect(bedControls(panel).ready).toBe(true);
    bed.properties.push({...mode});
    expect(bedControls(panel).groups).toEqual([]);
    expect(bedControls(panel).memories).toEqual([]);
    expect(bedControls({...panel,specType:'urn:miot-spec-v2:device:light:00000001'}).axes).toEqual([]);
  });
});
