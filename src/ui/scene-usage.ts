import type {EChartsType} from 'echarts/core';
import type {SceneUsageReport,UsageKind,UsageSeries} from '../scene-usage';
import {missingReadingText} from '../logic';
import {chevronIcon} from '../icons';
import {element} from './dom';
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
  const name=kind==='water'?'用水':'用电';
  return element('div','scene-usage-overview',
    element('div','scene-usage-stat',
      element('div','scene-usage-label','7 日平均'+name),
      element('div','scene-usage-value',reading(series.average,unit),comparison(series.changeRate))),
    element('div','scene-usage-stat',
      element('div','scene-usage-label','今日'+name),
      element('div','scene-usage-value',reading(series.values[7],unit))));
}

// Four equal, readable intervals with room for fractional daily totals.
export function usageChartStep(values:(number|null)[]) {
  const peak=Math.max(.04,...values.map(v=>v??0));
  const scale=10**Math.floor(Math.log10(peak/4));
  return ([1,2,2.5,4,5,6,8,10].find(n=>n*scale*4>=peak)??10)*scale;
}

export function usageChartGradient(top:string,bottom:string) {
  return {type:'linear',x:0,y:0,x2:0,y2:1,colorStops:[{offset:0,color:top},{offset:1,color:bottom}]};
}

export function usageAxisRightGutter(step:number,fontSize=12) {
  const maxWidth=Math.max(
    fontSize*.65,
    ...[0,step,2*step,3*step,4*step].map(v=>
      [...String(Number(v.toFixed(3)))].reduce((w,ch)=>w+(ch==='.'?fontSize*.32:fontSize*.64),0),
    ),
  );
  return Math.ceil(maxWidth+12);
}

export function usageAverageMarkLine(average:number|null,lineColor:string,fontSize=12) {
  if(average==null)return undefined;
  return {
    silent:true,
    animation:false,
    z:10,
    symbol:'none',
    precision:6,
    lineStyle:{color:lineColor,width:1.25,type:'dashed'},
    label:{
      position:'insideEndTop',
      distance:0,
      verticalAlign:'middle',
      formatter:usageNumber(average),
      color:'#fff',
      backgroundColor:'#099e7c',
      padding:[3,8],
      fontSize,
      fontWeight:600,
      borderRadius:5,
    },
    data:[{yAxis:average}],
  };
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

  constructor(private kind:UsageKind,private dates:string[],private data:UsageSeries,onOpen?:(kind:UsageKind)=>void) {
    const title=kind==='water'?'用水':'能源';
    this.unit=kind==='water'?'L':'kWh';
    this.root.dataset.usage=kind;
    this.plot.setAttribute('role','img');
    this.plot.setAttribute('aria-label',title+' · '+dates.map((_,i)=>this.description(i)).join('，'));
    this.card.append(header(kind,data,this.unit),this.plot);
    const heading=element('div','scene-section-heading',element('h2','',title));
    if(onOpen){
      this.card.classList.add('is-interactive');
      this.card.tabIndex=0;
      this.card.setAttribute('role','button');
      this.card.setAttribute('aria-label',`查看${title}详情`);
      this.card.dataset.focusKey=`scene-usage-${kind}`;
      const cue=element('span','scene-usage-more',chevronIcon('right'));
      cue.setAttribute('aria-hidden','true');
      this.card.querySelector('.scene-usage-overview')?.append(cue);
      this.card.addEventListener('click',()=>onOpen(kind));
      this.card.addEventListener('keydown',event=>{
        if(event.key==='Enter'||event.key===' '){
          event.preventDefault();
          onOpen(kind);
        }
      });
    }
    this.root.append(heading,this.card);
    if(data.values.some(v=>v!=null))void this.initialize();
    else this.plot.append(element('div','scene-chart-empty','暂无历史记录'));
  }

  private description(index:number) {
    const {values}=this.data;
    return this.dates[index]+'   '+usageNumber(values[index])+(values[index]==null?'':' '+this.unit);
  }

  private async initialize() {
    const {initHistoryChart,historyFontReady}=await import('./history-engine');
    await historyFontReady(this.plot);
    if(this.disposed||!this.plot.isConnected)return;
    this.chart=initHistoryChart(this.plot);
    this.draw();
    this.observer=new ResizeObserver(()=>{
      const chart=this.chart;
      const {clientWidth,clientHeight}=this.plot;
      if(!chart || !clientWidth || !clientHeight)return;
      if(Math.abs(chart.getWidth()-clientWidth)<1 && Math.abs(chart.getHeight()-clientHeight)<1)return;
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
    const step=usageChartStep(values);
    const rightGutter=usageAxisRightGutter(step,12);
    const dates=this.dates.map((date,i)=>i===7?'今天':date.slice(5).replace('-','/'));
    const compact=chart.getWidth()<370;
    const markLine=usageAverageMarkLine(average,token('usage-average') || '#19bd93',12);
    const bars={
      type:'bar',barMaxWidth:30,barWidth:'50%',markLine,
      data:values.map((v,i)=>({
        value:v,
        itemStyle:{color:i===7?token('usage-today'):usageChartGradient(token('usage-blue'),token('usage-sky')),
          borderRadius:[5,5,0,0],borderWidth:i===7&&v?1:0,borderColor:token('usage-blue')},
      })),
    };
    const line={
      type:'line',smooth:.35,smoothMonotone:'x',connectNulls:false,markLine,
      symbol:'circle',symbolSize:7,showAllSymbol:true,
      data:[...values.slice(0,7),null],lineStyle:{color:water,width:2},
      itemStyle:{color:token('usage-surface'),borderColor:water,borderWidth:2},
      areaStyle:{color:usageChartGradient(token('usage-area'),'#31c8e808'),opacity:1},
    };
    const today={
      type:'line',symbol:'circle',symbolSize:8,showAllSymbol:true,
      data:[null,null,null,null,null,null,{value:values[6],symbol:'none'},values[7]],
      lineStyle:{color:water,width:2,type:'dashed'},itemStyle:{color:water},
    };
    chart.setOption({
      ...curveEntranceOptions(!this.drawn),textStyle:{fontFamily:style.fontFamily},
      grid:{left:0,right:rightGutter,top:10,bottom:30},
      tooltip:{trigger:'axis',renderMode:'richText',confine:true,backgroundColor:token('chart-tip'),borderColor:grid,
        textStyle:{color:ink,fontSize:13},axisPointer:{type:'line',lineStyle:{color}},
        formatter:(items:{dataIndex:number}[])=>{
          const index=items[0]?.dataIndex;
          if(index==null)return '';
          return this.description(index);
        }},
      xAxis:{type:'category',data:dates,boundaryGap:true,axisLine:{show:false},axisTick:{show:false},
        axisLabel:{color,fontSize:12,margin:11,interval:0,rich:{today:{fontSize:12,color:ink,fontWeight:600}},
          formatter:(v:string,i:number)=>i===7?'{today|今天}':compact&&i%2===0?'':v}},
      yAxis:{type:'value',position:'right',min:0,max:4*step,interval:step,axisLine:{show:false},axisTick:{show:false},
        axisLabel:{color,fontSize:12,align:'right',margin:rightGutter},splitLine:{lineStyle:{color:grid,type:'dashed'}}},
      series:this.kind==='water'?[line,today]:[bars],
    },{notMerge:true});
    this.drawn=true;
  };
}

export class SceneUsageView {
  private row=element('div','scene-usage');
  private cards:UsageCard[]=[];
  private report?:SceneUsageReport;
  private interactive=false;
  private onOpen?:(kind:UsageKind)=>void;

  update(root:HTMLElement,report?:SceneUsageReport,onOpen?:(kind:UsageKind)=>void) {
    const interactive=Boolean(onOpen);
    this.onOpen=onOpen;
    if(this.report===report && this.interactive===interactive)return;
    this.dispose();
    this.report=report;
    this.interactive=interactive;
    this.onOpen=onOpen;
    const open=interactive?(kind:UsageKind)=>this.onOpen?.(kind):undefined;
    if(report)for(const key of ['energy','water'] as const) {
      const data=report[key];
      if(data)this.cards.push(new UsageCard(key,report.dates,data,open));
    }
    if(this.cards.length) {
      this.row.replaceChildren(...this.cards.map(card=>card.root));
      root.insertBefore(this.row,root.querySelector('.scene-supplies, .scene-control-status'));
    }
  }

  dispose() {
    for(const card of this.cards)card.dispose();
    this.cards=[];
    this.report=undefined;
    this.interactive=false;
    this.onOpen=undefined;
    this.row.remove();
    this.row.replaceChildren();
  }
}
