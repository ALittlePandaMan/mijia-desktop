import {icon} from '../icons';
import {missingReadingText} from '../logic';
import {initialSupplyFilter,supplyPage,supplyRows,supplyTabs,units,
  type ConsumablesReport,type SupplyRow,type SupplyTab} from '../scene-consumables';
import type {Device,Room} from '../types';
import {button,element} from './dom';
import {dropdownSelect} from './dropdown';
import './scene-consumables.css';

function symbol(row:SupplyRow) {
  const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');
  svg.setAttribute('viewBox','0 0 24 24');
  svg.setAttribute('aria-hidden','true');
  const path=document.createElementNS(svg.namespaceURI,'path');
  const paths={
    battery:'M4 6h14v12H4a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2ZM21 10v4M6 10v4m4-4v4',
    filter:'M13 2c0 4 7 8 7 13a7 7 0 0 1-11 6M7 6c0 2-4 5-4 8a4 4 0 0 0 8 0c0-3-4-6-4-8Z',
    cleaning:'M8 14 19 3a2 2 0 0 1 3 3L11 17M14 9l3 3M2 21c1-1 1-2 1-4a4 4 0 1 1 4 4Z',
  };
  path.setAttribute('d',paths[row.category]);
  svg.append(path);
  return svg;
}

function supplyRow(row:SupplyRow) {
  const {reading:r,alert}=row, battery=row.category==='battery';
  const time=r?.updatedAt?new Date(r.updatedAt*1000):null;
  const source=r?.source==='reported'?'云端上报':'上次读取';
  const date=time && (time.getFullYear()===new Date().getFullYear()?'':time.getFullYear()+'/')+
    (time.getMonth()+1)+'/'+time.getDate();
  const context=[row.roomName,battery?row.label:row.device].join(' · ');
  const gauge=element('div','supplies-gauge');
  if(r?.unit==='percent'&&r.value!=null) {
    const fill=element('div','supplies-fill');
    fill.style.width=r.value+'%';
    gauge.append(element('div','supplies-track',fill));
  }
  const text=r?.value!=null ? r.value+units[r.unit] :
    r?.status==='enough'?'正常':alert||missingReadingText;
  gauge.append(element('span','supplies-value',text));
  const node=element('div','supplies-row',
    element('span','supplies-disc',symbol(row)),
    element('div','supplies-copy',
      element('div','supplies-line',element('span','supplies-name',battery?row.device:row.label),
        !!alert&&r?.value!=null&&element('span','supplies-alert',alert)),
      element('div','supplies-context',element('span','supplies-device',context),
        r&&element('span','supplies-source',' · '+source+(date?' '+date:'')))),
    gauge);
  node.dataset.category=row.category;
  if(alert)node.dataset.alert=r?.status==='empty'||r?.value===0?'empty':'low';
  return node;
}

export class SceneConsumablesView {
  private root?:HTMLElement;
  private filter=initialSupplyFilter();
  private rows:SupplyRow[]=[];
  private report?:ConsumablesReport;
  private inventory='';
  private roomKey='';
  private toolbar=element('div','supplies-toolbar');
  private grid=element('div','supplies-grid');
  private tabs=new Map<SupplyTab,HTMLButtonElement>();
  private room=element('button');
  private sort=button('余量','supplies-sort',()=>{
    this.filter.descending=!this.filter.descending;
    this.filter.page=1;
    this.draw();
  });
  private page=element('span','supplies-page');
  private prev=button('','supplies-prev',()=>{this.filter.page--;this.draw();},'chevron');
  private next=button('','supplies-next',()=>{this.filter.page++;this.draw();},'chevron');

  dispose() {
    this.root?.remove();
    this.root=undefined;
    this.toolbar.replaceChildren();
    this.grid.replaceChildren();
    this.room=element('button');
    this.report=undefined;
    this.rows=[];
    this.inventory=this.roomKey='';
    this.filter=initialSupplyFilter();
  }
  update(root:HTMLElement,report:ConsumablesReport|undefined,devices:Device[],rooms:Room[]) {
    if(!report?.items.length){if(this.root)this.dispose();return;}
    const inventory=JSON.stringify([devices.map(d=>[d.did,d.name,d.roomId,d.model]),rooms.map(r=>[r.id,r.name])]);
    if(this.report===report&&this.inventory===inventory)return;
    if(this.report?.homeId!==report.homeId||this.report?.generation!==report.generation)this.dispose();
    this.report=report;
    this.inventory=inventory;
    this.rows=supplyRows(report.items,devices,rooms);
    if(!this.rows.length){this.dispose();return;}
    if(!this.root)this.mount(root);
    const options=[...new Map(this.rows.map(r=>[r.roomId,r.roomName]))].map(([value,label])=>({value,label}));
    options.unshift({value:'*',label:'全部房间'});
    const key=JSON.stringify(options);
    if(this.roomKey!==key) {
      this.roomKey=key;
      if(!options.some(o=>o.value===this.filter.room))this.filter.room='*';
      const room=dropdownSelect({label:'筛选房间',className:'supplies-room',options,value:this.filter.room,
        change:value=>{this.filter.room=value;this.filter.page=1;this.draw();}});
      this.room.replaceWith(room);
      this.room=room;
    }
    this.draw();
  }
  private mount(root:HTMLElement) {
    const tabs=element('div','supplies-tabs');
    for(const key of Object.keys(supplyTabs) as SupplyTab[]) {
      const tab=button(supplyTabs[key],'supplies-tab',()=>{
        this.filter.tab=key;this.filter.page=1;this.draw();
      });
      tab.dataset.tab=key;
      tab.append(element('span','supplies-count'));
      this.tabs.set(key,tab);
      tabs.append(tab);
    }
    const search=element('input');
    search.type='search';
    search.placeholder='搜索设备、耗材或型号';
    search.setAttribute('aria-label',search.placeholder);
    search.dataset.focusKey='supplies-search';
    search.addEventListener('input',()=>{this.filter.query=search.value;this.filter.page=1;this.draw();});
    this.prev.setAttribute('aria-label','上一页');
    this.next.setAttribute('aria-label','下一页');
    this.page.setAttribute('aria-live','polite');
    this.toolbar.replaceChildren(tabs,element('label','supplies-search',icon('search'),search),this.room,this.sort,
      element('div','supplies-paging',this.page,this.prev,this.next));
    this.root=element('section','scene-section scene-supplies',
      element('div','scene-section-heading',element('h2','','耗材检测')),
      element('div','supplies-card',this.toolbar,this.grid));
    root.insertBefore(this.root,root.querySelector('.scene-control-status'));
  }
  private draw() {
    const {counts,pages,page,items}=supplyPage(this.rows,this.filter);
    for(const [key,tab] of this.tabs) {
      tab.setAttribute('aria-pressed',String(key===this.filter.tab));
      tab.lastElementChild!.textContent=String(counts[key]);
    }
    this.filter.page=page;
    this.page.textContent=page+' / '+pages;
    this.prev.disabled=page===1;
    this.next.disabled=page===pages;
    this.sort.dataset.descending=String(this.filter.descending);
    this.sort.setAttribute('aria-label',this.filter.descending?'余量从高到低':'余量从低到高');
    this.grid.replaceChildren(...items.map(supplyRow));
    if(!items.length)this.grid.append(element('div','supplies-empty','暂无匹配结果'));
  }
}
