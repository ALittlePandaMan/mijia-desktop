import {chevronIcon} from '../icons';
import {formatDisplayNumber,missingReadingText} from '../logic';
import {initialSupplyFilter,supplyPage,supplyRows,supplyTabs,units,
  type ConsumablesReport,type SupplyRow,type SupplyTab} from '../scene-consumables';
import type {Device,Room} from '../types';
import {button,element} from './dom';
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
  const time=r?.source==='previous'&&r.updatedAt?new Date(r.updatedAt*1000):null;
  const date=time && (time.getFullYear()===new Date().getFullYear()?'':time.getFullYear()+'/')+
    (time.getMonth()+1)+'/'+time.getDate();
  const context=[row.roomName,battery?row.label:row.device].join(' · ');
  const gauge=element('div','supplies-gauge');
  const finiteValue=r?.value!=null&&Number.isFinite(r.value)?r.value:null;
  if(r?.unit==='percent'&&finiteValue!=null) {
    const fill=element('div','supplies-fill');
    fill.style.width=Math.max(0,Math.min(100,finiteValue))+'%';
    gauge.append(element('div','supplies-track',fill));
  }
  const text=finiteValue!=null ? formatDisplayNumber(finiteValue)+units[r!.unit] :
    r?.status==='enough'?'正常':alert||missingReadingText;
  gauge.append(element('span','supplies-value',text));
  const node=element('div','supplies-row',
    element('span','supplies-disc',symbol(row)),
    element('div','supplies-copy',
      element('div','supplies-line',element('span','supplies-name',battery?row.device:row.label),
        !!alert&&r?.value!=null&&element('span','supplies-alert',alert)),
      element('div','supplies-context',element('span','supplies-device',context),
        r?.source==='previous'&&element('span','supplies-source',' · 上次读取'+(date?' '+date:'')))),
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
  private toolbar=element('div','supplies-toolbar');
  private grid=element('div','supplies-grid');
  private pager=element('nav','supplies-pager');
  private observer?:ResizeObserver;
  private pageSize:3|6=6;
  private tabs=new Map<SupplyTab,HTMLButtonElement>();
  private prev=button('','supplies-prev',()=>{this.filter.page--;this.draw();});
  private next=button('','supplies-next',()=>{this.filter.page++;this.draw();});

  dispose() {
    this.observer?.disconnect();
    this.observer=undefined;
    this.root?.remove();
    this.root=undefined;
    this.toolbar.replaceChildren();
    this.grid.replaceChildren();
    this.pager.replaceChildren();
    this.tabs.clear();
    this.report=undefined;
    this.rows=[];
    this.inventory='';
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
    this.prev.replaceChildren(chevronIcon('left'));
    this.next.replaceChildren(chevronIcon('right'));
    this.prev.setAttribute('aria-label','上一页');
    this.next.setAttribute('aria-label','下一页');
    this.toolbar.replaceChildren(tabs,element('div','supplies-paging',this.prev,this.next));
    this.pager.setAttribute('aria-label','耗材页码');
    this.root=element('section','scene-section scene-supplies',
      element('div','scene-section-heading',element('h2','','耗材检测')),
      element('div','supplies-card',this.toolbar,this.grid,this.pager));
    root.insertBefore(this.root,root.querySelector('.scene-control-status'));
    this.observer=new ResizeObserver(()=>{
      const size=getComputedStyle(this.grid).getPropertyValue('--supply-columns').trim()==='1'?3:6;
      if(size===this.pageSize)return;
      // Keep the first item of the current page visible across column changes.
      this.filter.page=Math.floor((this.filter.page-1)*this.pageSize/size)+1;
      this.pageSize=size;
      this.draw();
    });
    this.observer.observe(this.grid);
  }
  private draw() {
    const {counts,pages,page,items}=supplyPage(this.rows,this.filter,this.pageSize);
    for(const [key,tab] of this.tabs) {
      tab.setAttribute('aria-pressed',String(key===this.filter.tab));
      tab.lastElementChild!.textContent=String(counts[key]);
    }
    this.filter.page=page;
    this.prev.disabled=page===1;
    this.next.disabled=page===pages;
    this.pager.hidden=pages<=1;
    const focusedIndex=this.pager.contains(document.activeElement)
      ? Number((document.activeElement as HTMLElement).dataset.supplyPage)
      : NaN;
    this.pager.replaceChildren();
    if(pages>1){
      for(let index=1;index<=pages;index++){
        const dot=button('','supplies-dot',()=>{
          if(this.filter.page===index)return;
          this.filter.page=index;
          this.draw();
        });
        dot.append(element('span','supplies-dot-mark'));
        dot.dataset.supplyPage=String(index);
        dot.setAttribute('aria-label',`第 ${index} 页，共 ${pages} 页`);
        if(index===page)dot.setAttribute('aria-current','page');
        dot.addEventListener('keydown',event=>{
          if(event.key!=='ArrowLeft'&&event.key!=='ArrowRight')return;
          event.preventDefault();
          const target=Math.min(pages,Math.max(1,page+(event.key==='ArrowLeft'?-1:1)));
          if(target===page)return;
          this.filter.page=target;
          this.draw();
          this.pager.querySelector<HTMLButtonElement>(`[data-supply-page="${target}"]`)?.focus({preventScroll:true});
        });
        this.pager.append(dot);
      }
      if(Number.isFinite(focusedIndex)){
        this.pager.querySelector<HTMLButtonElement>(`[data-supply-page="${page}"]`)?.focus({preventScroll:true});
      }
    }
    this.grid.replaceChildren(...items.map(supplyRow));
    if(!items.length)this.grid.append(element('div','supplies-empty','暂无匹配结果'));
  }
}
