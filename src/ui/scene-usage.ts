import type {EChartsType} from 'echarts/core';
import type {SceneUsageReport,UsageKind,UsageSeries} from '../scene-usage';
import {missingReadingText} from '../logic';
import {element,button} from './dom';
import {releaseSvgChartPointer} from './chart-pointer';
import {curveEntranceOptions} from './curve-motion';
import './scene-usage.css';

export function usageNumber(value:number|null):string {
  if(value==null || !Number.isFinite(value) || value<0)return missingReadingText;
  if(value>0 && value<.01)return '<0.01';
  return String(Number(value.toFixed(2)));
}

function reading(value:number|null,unit:string) {
  return element('span','scene-usage-number',usageNumber(value),value!=null&&element('span','scene-usage-unit',unit));
}

function comparison(rate:number|null) {
  if(rate==null || !Number.isFinite(rate))return null;
  const amount=Math.round(Math.abs(rate));
  const tag=element('span','scene-usage-change',amount ? `较上周 ${rate<0?'↓':'↑'} ${amount}%` : '与上周持平');
  tag.dataset.direction=amount ? rate<0?'less':'more' : 'flat';
  return tag;
}

function header(kind:UsageKind,series:UsageSeries,unit:string) {
  const name=kind==='water'?'用水':'用电', devices=series.source==='devices';
  const note=element('div','scene-usage-note',
    `统计今天之前 7 天的日均${name}量，与此前 7 天比较。`,
    devices ? '仅合计已接入的计量设备，缺报日期留空。' : '使用米家家庭总量。');
  note.hidden=true;
  const toggle=(open:boolean)=>{
    note.hidden=!open;
    info.setAttribute('aria-expanded',String(open));
  };
  const info=button('','scene-usage-info',()=>toggle(note.hidden),'info');
  info.setAttribute('aria-label',name+'统计口径');
  toggle(false);
  info.addEventListener('blur',()=>toggle(false));
  info.addEventListener('keydown',event=>{
    if(event.key==='Escape'&&!note.hidden){toggle(false);event.stopPropagation();}
  });
  return element('div','scene-usage-overview',
    element('div','scene-usage-stat',
      element('div','scene-usage-label','7 日平均'+name,info),
      element('div','scene-usage-value',reading(series.average,unit),comparison(series.changeRate))),
    element('div','scene-usage-stat',
      element('div','scene-usage-label','今日'+name,devices&&element('span','scene-usage-source','设备合计')),
      element('div','scene-usage-value',reading(series.values[7],unit))),
    note);
}

// Four equal, readable intervals with room for fractional daily totals.
function chartStep(values:(number|null)[]) {
  const peak=Math.max(.04,...values.map(v=>v??0));
  const scale=10**Math.floor(Math.log10(peak/4));
  return ([1,2,2.5,4,5,6,8,10].find(n=>n*scale*4>=peak)??10)*scale;
}

function gradient(top:string,bottom:string) {
  return {type:'linear',x:0,y:0,x2:0,y2:1,colorStops:[{offset:0,color:top},{offset:1,color:bottom}]};
}

class UsageCard {
  readonly root=element('section','scene-section');
  private plot=element('div','scene-usage-plot');
  private card=element('article','scene-usage-card');
  private chart?:EChartsType;
  private observer?:ResizeObserver;
  private disposed=false;
  private unit:string;
  private drawn=false;

  constructor(private kind:UsageKind,private dates:string[],private data:UsageSeries) {
    const title=kind==='water'?'用水':'能源';
    this.unit=kind==='water'?'L':'kWh';
    this.root.dataset.usage=kind;
    this.plot.setAttribute('role','img');
    this.plot.setAttribute('aria-label',title+' · '+dates.map((date,i)=>date+' '+usageNumber(data.values[i])+(data.values[i]!=null?this.unit:'')).join('，'));
    this.card.append(header(kind,data,this.unit),this.plot);
    this.root.append(element('div','scene-section-heading',element('h2','',title)),this.card);
    if(data.values.some(v=>v!=null))void this.initialize();
    else this.plot.append(element('div','scene-chart-empty','暂无历史记录'));
  }

  private async initialize() {
    const {initHistoryChart,historyFontReady}=await import('./history-engine');
    await historyFontReady(this.plot);
    if(this.disposed||!this.plot.isConnected)return;
    this.chart=initHistoryChart(this.plot);
    this.draw();
    this.observer=new ResizeObserver(()=>{
      const chart=this.chart;
      if(!chart || !this.plot.clientWidth || Math.abs(chart.getWidth()-this.plot.clientWidth)<1)return;
      chart.resize({silent:true});
      this.draw();
    });
    this.observer.observe(this.plot);
    window.addEventListener('appearance-change',this.draw);
  }

  dispose() {
    this.disposed=true;
    window.removeEventListener('appearance-change',this.draw);
    this.observer?.disconnect();
    if(this.chart){releaseSvgChartPointer(this.chart);this.chart.dispose();this.chart=undefined;}
  }

  private draw=()=>{
    const chart=this.chart;
    if(!chart)return;
    const style=getComputedStyle(this.plot);
    const token=(name:string)=>style.getPropertyValue('--'+name).trim();
    const color=token('usage-axis'),grid=token('usage-grid'),ink=token('usage-ink'),water=token('usage-water');
    const {values,average}=this.data;
    const step=chartStep(values);
    const dates=this.dates.map((date,i)=>i===7?'今天':date.slice(5).replace('-','/'));
    const compact=chart.getWidth()<370;
    const markLine=average==null ? undefined : {
      silent:true,symbol:'none',precision:6,
      lineStyle:{color:token('usage-average'),width:1.25,type:'dashed'},
      label:{position:'insideEndTop',distance:0,verticalAlign:'middle',formatter:usageNumber(average),color:'#fff',
        backgroundColor:'#099e7c',padding:[3,8],fontSize:12,fontWeight:600,borderRadius:5},
      data:[{yAxis:average}],
    };
    const bars={
      type:'bar',barMaxWidth:30,barWidth:'50%',markLine,
      data:values.map((v,i)=>({
        value:v,
        itemStyle:{color:i===7?token('usage-today'):gradient(token('usage-blue'),token('usage-sky')),
          borderRadius:[5,5,0,0],borderWidth:i===7&&v?1:0,borderColor:token('usage-blue')},
      })),
    };
    const line={
      type:'line',smooth:.35,smoothMonotone:'x',connectNulls:false,markLine,
      symbol:'circle',symbolSize:7,showAllSymbol:true,
      data:[...values.slice(0,7),null],lineStyle:{color:water,width:2},
      itemStyle:{color:token('usage-surface'),borderColor:water,borderWidth:2},
      areaStyle:{color:gradient(token('usage-area'),'#31c8e808'),opacity:1},
    };
    const today={
      type:'line',symbol:'circle',symbolSize:8,showAllSymbol:true,
      data:[null,null,null,null,null,null,{value:values[6],symbol:'none'},values[7]],
      lineStyle:{color:water,width:2,type:'dashed'},itemStyle:{color:water},
    };
    chart.setOption({
      ...curveEntranceOptions(!this.drawn),textStyle:{fontFamily:style.fontFamily},
      grid:{left:0,right:Math.max(44,String(Number((4*step).toFixed(3))).length*8+14),top:10,bottom:30},
      tooltip:{trigger:'axis',renderMode:'richText',confine:true,backgroundColor:token('chart-tip'),borderColor:grid,
        textStyle:{color:ink,fontSize:13},axisPointer:{type:'line',lineStyle:{color}},
        formatter:(items:{dataIndex:number}[])=>{
          const index=items[0]?.dataIndex;
          if(index==null)return '';
          const value=values[index];
          return this.dates[index]+'   '+usageNumber(value)+(value==null?'':' '+this.unit);
        }},
      xAxis:{type:'category',data:dates,boundaryGap:true,axisLine:{show:false},axisTick:{show:false},
        axisLabel:{color,fontSize:12,margin:11,interval:0,rich:{today:{fontSize:12,color:ink,fontWeight:600}},
          formatter:(v:string,i:number)=>i===7?'{today|今天}':compact&&i%2===0?'':v}},
      yAxis:{type:'value',position:'right',min:0,max:4*step,interval:step,axisLine:{show:false},axisTick:{show:false},
        axisLabel:{color,fontSize:12,margin:12},splitLine:{lineStyle:{color:grid,type:'dashed'}}},
      series:this.kind==='water'?[line,today]:[bars],
    },{notMerge:true});
    this.drawn=true;
  };
}

export class SceneUsageView {
  private row=element('div','scene-usage');
  private cards:UsageCard[]=[];
  private report?:SceneUsageReport;

  update(root:HTMLElement,report?:SceneUsageReport) {
    if(this.report===report)return;
    this.dispose();
    this.report=report;
    if(report)for(const key of ['energy','water'] as const) {
      const data=report[key];
      if(data)this.cards.push(new UsageCard(key,report.dates,data));
    }
    if(this.cards.length) {
      this.row.replaceChildren(...this.cards.map(card=>card.root));
      root.append(this.row);
    }
    const empty=root.querySelector<HTMLElement>('.scene-empty');
    if(empty){
      empty.hidden=!!this.cards.length;
      root.classList.toggle('is-empty',!this.cards.length);
    }
  }

  dispose() {
    for(const card of this.cards)card.dispose();
    this.cards=[];
    this.report=undefined;
    this.row.remove();
    this.row.replaceChildren();
  }
}
