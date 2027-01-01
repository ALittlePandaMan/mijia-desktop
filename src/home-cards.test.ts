import {describe,expect,it} from 'vitest';
import {cardActive,cardCaption,cardDisplay,cardIntent,cardReportedIntent} from './home-cards';
import type {Device,HomeCardEntry,HomeCardStatusField} from './types';
const device:Device={did:'d',name:'Outlet',model:'fixture.only',online:true,roomId:'r',roomName:'Room'};
const card:HomeCardEntry={did:'d',kind:'power',selected:false,visible:true,highlight:false,enabled:true,reason:null,binding:{siid:2,piid:1},action:'on',cardType:1};
describe('official homepage state presentation',()=>{
  it('keeps outlet watts beside the title and the relay projection in the room line',()=>{
    const source={did:device.did,text:'开',outletPower:'0W'};
    expect(cardCaption(device,'厨房',[source],'关')).toEqual({line:'厨房 | 关',outletPower:'0W'});
    expect(cardCaption(device,'厨房',[{...source,outletPower:'—'}])).toEqual({line:'厨房 | 开',outletPower:'—'});
    expect(cardCaption({...device,online:false},'厨房',[source])).toBe('厨房 | 离线');
    expect(cardCaption(device,'厨房',[{...source,did:'other'}])).toBe('厨房');
  });
  it('keeps switch captions to actual relay states, including cached mode migration',()=>{
    const sw={...device,model:'yeelink.switch.ylsw6'};
    expect(cardCaption(sw,'厨房',[{did:device.did,text:'无线开关 1路 · 灵动开关 2路'}])).toBe('厨房');
    expect(cardCaption(sw,'厨房',[{did:device.did,text:'开关关'}])).toBe('厨房 | 开 关 关');
    expect(cardCaption(sw,'厨房',[{did:device.did,text:'关 关 关'}])).toBe('厨房 | 关 关 关');
  });
  it('shows a device reading only when it belongs to this online device, with no online placeholder or dangling separator',()=>{
    expect(cardCaption(device,'客厅')).toBe('客厅');
    expect(cardCaption(device,'客厅',[{did:'another',text:'连接设备数 35'}])).toBe('客厅');
    expect(cardCaption(device,'餐厅',[{did:'d',text:'常温温度 25.0℃'}])).toBe('餐厅 | 常温温度 25.0℃');
    expect(cardCaption(device,'客厅',[{did:'d',text:'  '}])).toBe('客厅');
    expect(cardCaption({...device,online:false},'客厅',[{did:'d',text:'连接设备数 35'}])).toBe('客厅 | 离线');
  });
  it('never treats online or an unknown read as powered on',()=>{
    expect(cardActive(undefined,device)).toBe(false);
    const unknown=cardDisplay({...card,selected:null,enabled:false},device,null);
    expect(unknown.selected).toBe(null);expect(cardActive(unknown,device)).toBe(false);
  });
  it('shows the cleaner room and only appends verified live battery readings',()=>{
    const cleaner={...device,model:'whykid.cleaner.wk002'};
    const status={did:cleaner.did,text:'电量未读取',fields:[{
      id:'3:1003',value:0,text:'电量 0%',writable:false,visible:true,live:true,gates:[],
      format:{kind:'number' as const,label:'电量',options:[],unit:'%',precision:0,min:0,max:100,integral:true,percentage:true},
    }]};
    expect(cardCaption(cleaner,'储物间')).toBe('储物间');
    expect(cardCaption(cleaner,'储物间',[status])).toBe('储物间 | 电量 0%');
    status.fields[0].live=false;
    expect(cardCaption(cleaner,'储物间',[status])).toBe('储物间');
  });
  it('optimistically changes only a supported power card and keeps the desired intent explicit',()=>{
    const on=cardDisplay(card,device,'on',true);expect(cardActive(on,device)).toBe(true);expect(cardIntent(on)).toBe('off');
    const off=cardDisplay(on,device,'off',true);expect(cardActive(off,device)).toBe(false);expect(cardIntent(off)).toBe('on');
    expect(cardReportedIntent(card)).toBe('off');expect(card.selected).toBe(false);
  });
  it('gate, connectivity and shared permission suppress highlight independently of the last power value',()=>{
    for(const value of [{...card,enabled:false},{...card,visible:false}])expect(cardActive(cardDisplay(value,device,'on'),device)).toBe(false);
    for(const target of [{...device,online:false},{...device,sharedReadOnly:true}]){
      const hidden=cardDisplay(card,target,'on');expect(hidden.visible).toBe(false);expect(hidden.enabled).toBe(false);expect(cardActive(hidden,target)).toBe(false);
    }
  });
  it('curtain position and a pending motor action never produce a power highlight',()=>{
    const curtain={...card,kind:'curtain' as const,selected:true,action:'close' as const,cardType:3};
    const moving=cardDisplay(curtain,device,'open',true);
    expect(cardActive(moving,device)).toBe(false);expect(cardIntent(moving)).toBe('pause');expect(cardReportedIntent(curtain)).toBe(null);
  });
});

it('prioritizes live router count and formats verified rates without borrowing cached text',()=>{
  const router={...device,model:'xiaomi.router.rp04'};
  const field=(routerMetric:'count'|'download'|'upload',value:number,unit:string,live=true):HomeCardStatusField=>({
    id:routerMetric,value,visible:true,live,writable:false,text:'old',gates:[],
    format:{kind:'number',label:'',options:[],unit,routerMetric,precision:null,min:null,max:null,integral:true,percentage:false}
  });
  const caption=(...fields:HomeCardStatusField[])=>cardCaption(router,'书房',[{did:'d',fields,text:'old'}],'old');
  expect(caption(field('count',0,''),field('download',3000,'KByte/s'),field('upload',0,'B/s')))
    .toEqual({room:'书房',primary:'连接 0 台',extra:'↓3 MB/s  ↑0 KB/s'});
  expect(caption(field('count',23,'',false),field('download',8,'Mbps'),field('upload',2,'none')))
    .toEqual({room:'书房',primary:'↓1 MB/s',extra:''});
  expect(caption(field('count',65536,''),field('download',42,'B/s',false)))
    .toEqual({room:'书房',primary:'—',extra:''});
});

it('never labels an AP01 total retained during a read failure as live',()=>{
  const station={...device,model:'njcuk.enstor.ap01'};
  const field:HomeCardStatusField={id:'4:16',value:0,text:'总功率 0W',writable:false,visible:true,live:true,
    format:{kind:'number',label:'总功率',options:[],unit:'W',precision:null,min:0,max:255,integral:true,percentage:false},gates:[]};
  const caption=()=>cardCaption(station,'书房',[{did:'d',fields:[field],text:'总功率 0W'}]);
  expect(caption()).toBe('书房 | 总功率 0W');
  field.live=false;
  expect(caption()).toBe('书房 | 总功率 —');
});
