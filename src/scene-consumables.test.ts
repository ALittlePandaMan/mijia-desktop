import {describe,it,expect,vi} from 'vitest';
import {initialSupplyFilter,supplyPage,supplyRows,type Supply,type SupplyReading} from './scene-consumables';
import {SceneUsageState} from './scene-usage';

const device={did:'d',model:'lumi.sensor.A',name:'门窗',roomName:'外部房间',roomId:'a',online:false};
const rooms=[{id:'a',name:'玄关'}];
const reading=(value:number|null,unit:SupplyReading['unit']='percent',status:SupplyReading['status']=null):SupplyReading=>
  ({value,unit,status,source:'reported',updatedAt:null});
const supply=(kind:Supply['kind'],reading:SupplyReading|null,did='d'):Supply=>({kind,did,label:kind,reading});
const filter=initialSupplyFilter();

describe('scene consumables',()=>{
  it('groups special filters and keeps liquid warnings separate from numeric readings',()=>{
    const rows=supplyRows([
      supply('mosquitoFilter',reading(8)),supply('hchoFilter',reading(50,'days')),supply('cottonFilter',reading(null)),
      supply('laundryDetergent',reading(null,'state','low')),supply('rinse',reading(null,'state','enough')),
      supply('softener',reading(0)),supply('silverIon',reading(9,'days')),supply('sterilizer',reading(5)),
    ],[device],rooms);
    expect(supplyPage(rows,filter).counts).toEqual({all:8,attention:4,battery:0,filter:3,cleaning:5});
    expect(rows[3].alert).toBe('余量低');
    expect(rows[3].reading?.value).toBeNull();
    expect(rows[4].alert).toBe('');
    expect(rows[5].alert).toBe('已用尽');
    expect(rows[6].alert).toBe('');
  });
  it('uses authenticated room names and never includes shares, channels or unknown devices',()=>{
    const devices=[device,{...device,roomId:'unknown',did:'b'},{...device,roomId:'@shared-devices',did:'c'},
      {...device,controlServiceId:3,did:'channel'}];
    const rows=supplyRows(['d','b','c','channel','foreign'].map(did=>supply('filter',null,did)),devices,rooms);
    expect(rows.map(r=>r.roomName)).toEqual(['玄关','未分配']);
  });
  it('honors explicit status before percentage thresholds and separates zero, other units and missing',()=>{
    const rows=supplyRows([
      supply('battery',reading(10)),supply('battery',reading(11)),supply('ro',reading(15)),
      supply('mop',reading(15)),supply('brush',reading(16)),supply('filter',reading(0)),
      supply('battery',reading(2,'percent','enough')),supply('mainBrush',reading(80,'percent','low')),
      supply('battery',reading(null,'state','low')),supply('filter',null),supply('composite',reading(0,'days')),
    ],[device],rooms);
    const page=supplyPage(rows,{...filter,tab:'attention'});
    expect(page.counts).toEqual({all:11,battery:4,filter:4,cleaning:3,attention:6});
    expect(page.items.map(r=>r.reading?.value)).toEqual([0,10,15,15,80,null]);
    expect(supplyPage(rows,{...filter,page:20}).items.slice(-3).map(r=>r.reading?.unit))
      .toEqual(['days','state',undefined]);
  });
  it('paginates by category with lower percentages first and unit-only readings last',()=>{
    const rows=supplyRows(Array.from({length:100},(_,i)=>supply('hepa',reading(99-i,i===99?'liters':'percent'))),[device],rooms);
    const first=supplyPage(rows,filter);
    expect(first.items.map(r=>r.reading?.value)).toEqual([1,2,3,4,5,6]);
    expect(first.pages).toBe(17);
    const last=supplyPage(rows,{tab:'filter',page:17});
    expect(last.items).toHaveLength(4);
    expect(last.items[3].reading?.unit).toBe('liters');
    const narrow=supplyPage(rows,{tab:'filter',page:33},3);
    expect(narrow.pages).toBe(34);
    expect(narrow.items).toEqual(last.items.slice(0,3));
    expect(supplyPage(rows,{tab:'filter',page:34},3).items).toEqual(last.items.slice(3));
    expect(supplyPage(rows,{tab:'battery',page:3})).toMatchObject({items:[],page:1,pages:1});
  });
  it('shares pending lists, drops stale results and forwards only current auth errors',async()=>{
    let late!:(e:unknown)=>void;
    const error={kind:'authExpired',message:'expired',retryable:false};
    const list=vi.fn().mockImplementationOnce(()=>new Promise((_,reject)=>late=reject))
      .mockResolvedValueOnce({homeId:'b',generation:2,items:[supply('filter',null)],incomplete:false})
      .mockRejectedValueOnce(error);
    const expired=vi.fn();
    const state=new SceneUsageState(()=>new Promise(()=>{}),vi.fn(),list,expired);
    state.show(()=>true);
    const home={homeId:'a',generation:1,devices:[device]};
    state.connect(home);state.show(()=>true);
    expect(list).toHaveBeenCalledTimes(1);
    state.connect({...home,homeId:'b',generation:2});
    late(error);
    await Promise.resolve();
    expect(expired).not.toHaveBeenCalled();
    expect(state.consumables?.homeId).toBe('b');
    state.connect({...home,generation:3});
    await Promise.resolve();
    expect(expired).toHaveBeenCalledWith(expect.objectContaining({kind:'authExpired'}));
    expect(state.consumables?.items).toEqual([]);
    state.reset();
  });
});
