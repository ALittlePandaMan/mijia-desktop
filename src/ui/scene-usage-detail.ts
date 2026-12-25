import type {EChartsType} from 'echarts/core';
import {dateKey} from '../history';
import {icon} from '../icons';
import {missingReadingText} from '../logic';
import {
  formatUsageAmount,
  formatUsagePeriodRange,
  rankUsageDevices,
  usageMinDate,
  type SceneUsageDetailReport,
  type UsageDetailPeriod,
  type UsageKind,
} from '../scene-usage';
import type {AppError,Device,Room} from '../types';
import {segmentedTabs} from '../ui-kit/controls/segmented-tabs';
import {cameraDatePicker,cameraMonthPicker,dismissCameraDatePicker} from './camera-date-picker';
import {deviceArtwork} from './device-artwork';
import {deviceSurfaces} from './device-surfaces';
import {button,element} from './dom';
import {releaseSvgChartPointer} from './chart-pointer';
import {curveEntranceOptions} from './curve-motion';
import './scene-usage-detail.css';

export interface SceneUsageDetailProps {
  kind:UsageKind;
  period:UsageDetailPeriod;
  anchorDate?:string;
  loading:boolean;
  report?:SceneUsageDetailReport;
  error?:AppError;
  devices:readonly Device[];
  rooms:readonly Room[];
  onClose:()=>void;
  onSelectPeriod:(period:UsageDetailPeriod)=>void;
  onStepPeriod:(delta:-1|1)=>void;
  onPickAnchor:(anchorDate:string)=>void;
  onRetry:()=>void;
}

function chartStep(values:(number|null)[]) {
  const peak=Math.max(.04,...values.map(v=>v??0));
  const scale=10**Math.floor(Math.log10(peak/4));
  return ([1,2,2.5,4,5,6,8,10].find(n=>n*scale*4>=peak)??10)*scale;
}

function gradient(top:string,bottom:string) {
  return {type:'linear',x:0,y:0,x2:0,y2:1,colorStops:[{offset:0,color:top},{offset:1,color:bottom}]};
}

function defaultRangeLabel(period:UsageDetailPeriod,anchorDate?:string) {
  const today=new Date();
  const todayIso=dateKey(today);
  if(period==='month'){
    const start=anchorDate?anchorDate.slice(0,7)+'-01':dateKey(new Date(today.getFullYear(),today.getMonth(),1));
    return formatUsagePeriodRange('month',start,start,todayIso);
  }
  const end=anchorDate??todayIso;
  const parts=/^(\d{4})-(\d{2})-(\d{2})$/.exec(end);
  if(!parts)return end;
  const endDate=new Date(Number(parts[1]),Number(parts[2])-1,Number(parts[3]));
  const startDate=new Date(endDate.getFullYear(),endDate.getMonth(),endDate.getDate()-6);
  return formatUsagePeriodRange('week',dateKey(startDate),end,todayIso);
}

export class SceneUsageDetailView {
  readonly stage:HTMLElement;
  private page:HTMLElement;
  private titleEl=element('h2','');
  private periodTabs:ReturnType<typeof segmentedTabs<UsageDetailPeriod>>;
  private prevBtn:HTMLButtonElement;
  private nextBtn:HTMLButtonElement;
  private rangeBtn:HTMLButtonElement;
  private rangeText=element('span','usage-detail-range-text');
  private avgLabelEl=element('div','usage-detail-stat-label');
  private avgValueEl=element('div','usage-detail-stat-value');
  private totalLabelEl=element('div','usage-detail-stat-label');
  private totalValueEl=element('div','usage-detail-stat-value');
  private plotHost=element('div','usage-detail-plot');
  private rankingHeading=element('h3','');
  private rankingList=element('div','native-card usage-ranking-card');
  private errorBanner=element('div','usage-detail-error');
  private props:SceneUsageDetailProps;
  private chart?:EChartsType;
  private observer?:ResizeObserver;
  private chartKey='';
  private disposed=false;
  private drawn=false;
  private initializing=false;

  constructor(props:SceneUsageDetailProps) {
    this.props=props;
    const back=button('','page-icon-button',()=>this.props.onClose(),'back');
    back.setAttribute('aria-label','返回场景');
    const header=element(
      'header',
      'device-page-header usage-detail-header',
      back,
      element('div','device-page-title',this.titleEl),
      element('span','usage-detail-header-spacer'),
    );

    this.prevBtn=button('','usage-detail-step usage-detail-prev',()=>this.props.onStepPeriod(-1),'chevron');
    this.prevBtn.setAttribute('aria-label','上一周期');
    this.rangeBtn=button('','usage-detail-range-btn',()=>this.openDatePicker());
    this.rangeBtn.setAttribute('aria-haspopup','dialog');
    this.rangeBtn.append(this.rangeText,icon('chevron','usage-detail-range-caret'));
    this.nextBtn=button('','usage-detail-step usage-detail-next',()=>this.props.onStepPeriod(1),'chevron');
    this.nextBtn.setAttribute('aria-label','下一周期');
    const dateNav=element('div','usage-detail-date-nav',this.prevBtn,this.rangeBtn,this.nextBtn);

    this.periodTabs=segmentedTabs<UsageDetailPeriod>(
      [['week','周'],['month','月']],
      '统计周期',
      'usage-detail-period-tabs',
      'usage-detail-period-tab',
      {
        value:props.period,
        disabled:false,
        select:(next)=>{if(next!==this.props.period)this.props.onSelectPeriod(next);},
      },
    );
    const toolbar=element('div','usage-detail-toolbar',dateNav,this.periodTabs.root);

    const metrics=element(
      'div',
      'usage-detail-metrics',
      element('div','usage-detail-stat',this.avgLabelEl,this.avgValueEl),
      element('div','usage-detail-stat',this.totalLabelEl,this.totalValueEl),
    );
    const overviewCard=element(
      'article',
      'native-card usage-detail-overview-card',
      metrics,
      this.plotHost,
    );
    const rankingSection=element(
      'section',
      'usage-detail-ranking',
      element('div','usage-detail-ranking-heading',this.rankingHeading),
      this.rankingList,
    );

    const content=element(
      'div',
      'device-controls-region usage-detail-content',
      toolbar,
      this.errorBanner,
      overviewCard,
      rankingSection,
    );
    const scroll=element('div','device-page-scroll',content);
    this.page=element('section','device-page page-scene-usage-detail',header,scroll);
    this.page.dataset.presentationTemplate='scene-usage-detail';
    this.page.tabIndex=-1;
    this.stage=deviceSurfaces(element('div','device-stage',this.page));
    this.stage.dataset.usageDetail='true';
    window.addEventListener('appearance-change',this.handleAppearance);
    this.update(props);
  }

  private handleAppearance=()=>{
    if(!this.disposed && this.chart)this.drawChart();
  };

  dismissPopup():boolean {
    return dismissCameraDatePicker(this.page);
  }

  dispose() {
    this.disposed=true;
    this.dismissPopup();
    window.removeEventListener('appearance-change',this.handleAppearance);
    this.disposeChart();
  }

  private openDatePicker() {
    if(this.props.loading)return;
    const todayIso=dateKey(new Date());
    const minIso=usageMinDate(todayIso);
    const currentAnchor=this.props.report?.anchorDate ?? this.props.anchorDate ?? todayIso;
    if(this.props.period==='month'){
      cameraMonthPicker(
        this.rangeBtn,
        currentAnchor.slice(0,7),
        month=>this.props.onPickAnchor(`${month}-01`),
        minIso.slice(0,7),
        {host:this.page,today:todayIso,max:todayIso,title:'选择月份'},
      );
      return;
    }
    cameraDatePicker(
      this.rangeBtn,
      currentAnchor,
      picked=>this.props.onPickAnchor(picked),
      minIso,
      {host:this.page,today:todayIso,max:todayIso,title:'选择日期'},
    );
  }

  private disposeChart() {
    this.observer?.disconnect();
    this.observer=undefined;
    if(this.chart){
      releaseSvgChartPointer(this.chart);
      this.chart.dispose();
      this.chart=undefined;
    }
    this.drawn=false;
    this.chartKey='';
  }

  update(props:SceneUsageDetailProps) {
    this.props=props;
    const {kind,period,loading,report,error,devices,rooms}=props;
    const isWater=kind==='water';
    const unit=isWater?'L':'kWh';
    const metricWord=isWater?'用水':'用电';
    this.page.dataset.usageKind=kind;
    this.page.dataset.usagePeriod=period;
    this.titleEl.textContent=isWater?'用水统计':'用电统计';
    this.periodTabs.update({
      value:period,
      disabled:false,
      select:(next)=>{if(next!==this.props.period)this.props.onSelectPeriod(next);},
    });

    const todayIso=dateKey(new Date());
    const rangeLabel=report
      ? formatUsagePeriodRange(report.period,report.startDate,report.endDate,todayIso)
      : defaultRangeLabel(period,props.anchorDate);
    this.rangeText.textContent=rangeLabel;
    this.rangeBtn.disabled=loading;
    this.rangeBtn.setAttribute('aria-label',`${period==='month'?'选择月份':'选择日期'}，当前 ${rangeLabel}`);
    this.prevBtn.disabled=loading || (report?!report.hasPrevious:false);
    this.nextBtn.disabled=loading || (report?!report.hasNext:true);

    this.avgLabelEl.textContent=`日均${metricWord}`;
    this.totalLabelEl.textContent=`${metricWord}总量`;
    const renderMetric=(value:number|null):HTMLElement[]=>{
      const text=formatUsageAmount(value);
      const nodes=[element('span','usage-detail-number',text)];
      if(text!==missingReadingText)nodes.push(element('span','usage-detail-unit',unit));
      return nodes;
    };
    this.avgValueEl.replaceChildren(...renderMetric(report?.average ?? null));
    this.totalValueEl.replaceChildren(...renderMetric(report?.total ?? null));

    this.errorBanner.replaceChildren();
    if(error){
      this.errorBanner.hidden=false;
      const retry=button('重试','usage-detail-retry',()=>this.props.onRetry());
      this.errorBanner.append(element('span','',error.message || '统计数据加载失败，请稍后重试。'),retry);
    }else{
      this.errorBanner.hidden=true;
    }

    const hasValues=!!report?.values.some(v=>v!=null);
    if(loading && !report){
      this.disposeChart();
      this.plotHost.replaceChildren(
        element('div','usage-detail-plot-state',
          element('span','device-loading-dots',element('i'),element('i'),element('i'))),
      );
    }else if(!hasValues){
      this.disposeChart();
      this.plotHost.replaceChildren(
        element('div','usage-detail-plot-state',loading?'正在加载统计数据…':'该时段暂无历史记录'),
      );
    }else{
      const nextKey=JSON.stringify([report!.kind,report!.period,report!.startDate,report!.endDate,report!.average,report!.values]);
      this.plotHost.classList.toggle('is-loading',loading);
      if(nextKey!==this.chartKey){
        this.chartKey=nextKey;
        if(this.chart){
          this.drawChart();
        }else{
          void this.initChart();
        }
      }
    }

    this.rankingHeading.textContent=`${metricWord}排行`;
    this.renderRanking(report,devices,rooms,unit,metricWord,loading);
  }

  private renderRanking(
    report:SceneUsageDetailReport|undefined,
    devices:readonly Device[],
    rooms:readonly Room[],
    unit:string,
    metricWord:string,
    loading:boolean,
  ) {
    this.rankingList.replaceChildren();
    if(loading && !report){
      this.rankingList.append(
        element('div','usage-ranking-empty',
          element('span','device-loading-dots',element('i'),element('i'),element('i'))),
      );
      return;
    }
    const ranked=report ? rankUsageDevices(report.devices,devices,rooms) : [];
    if(!ranked.length){
      const emptyText=report?.source==='household'
        ? `当前家庭${metricWord}来自云端汇总，暂无单设备排行`
        : `该时段暂无设备${metricWord}记录`;
      this.rankingList.append(element('div','usage-ranking-empty',emptyText));
      return;
    }
    for(const item of ranked){
      const art=deviceArtwork(item.device,'usage-ranking-art');
      const fill=element('div','usage-ranking-bar-fill');
      const widthPct=item.total>0 ? Math.max(3,Math.round(item.ratio*1000)/10) : 0;
      fill.style.width=`${widthPct}%`;
      const row=element(
        'div',
        'usage-ranking-row',
        art,
        element(
          'div',
          'usage-ranking-body',
          element(
            'div',
            'usage-ranking-top',
            element(
              'div',
              'usage-ranking-meta',
              element('span','usage-ranking-name',item.device.name),
              element('span','usage-ranking-room',item.roomName),
            ),
            element('span','usage-ranking-value',`${formatUsageAmount(item.total)} ${unit}`),
          ),
          element('div','usage-ranking-bar-track',fill),
        ),
      );
      this.rankingList.append(row);
    }
  }

  private async initChart() {
    if(this.initializing)return;
    this.initializing=true;
    try{
      const {initHistoryChart,historyFontReady}=await import('./history-engine');
      await historyFontReady(this.plotHost);
      if(this.disposed || !this.plotHost.isConnected)return;
      if(!this.props.report?.values.some(v=>v!=null))return;
      this.plotHost.replaceChildren();
      this.chart=initHistoryChart(this.plotHost);
      this.drawChart();
      this.observer=new ResizeObserver(()=>{
        const chart=this.chart;
        if(!chart || chart.isDisposed())return;
        const {clientWidth,clientHeight}=this.plotHost;
        if(!clientWidth || !clientHeight)return;
        if(Math.abs(chart.getWidth()-clientWidth)<1 && Math.abs(chart.getHeight()-clientHeight)<1)return;
        chart.resize({silent:true});
        this.drawChart();
      });
      this.observer.observe(this.plotHost);
    }finally{
      this.initializing=false;
    }
  }

  private drawChart() {
    const chart=this.chart;
    const report=this.props.report;
    if(!chart || chart.isDisposed() || !report)return;
    const style=getComputedStyle(this.page);
    const token=(name:string)=>style.getPropertyValue('--'+name).trim();
    const axis=token('usage-detail-axis') || '#798c9c';
    const grid=token('usage-detail-grid') || '#e3e9ed';
    const ink=token('usage-detail-ink') || '#182431';
    const unit=report.kind==='water'?'L':'kWh';
    const isWater=report.kind==='water';
    const todayIso=dateKey(new Date());
    const {dates,values,average,period}=report;
    const step=chartStep(values);
    const labels=dates.map((iso,i)=>{
      if(period==='month')return String(Number(iso.slice(8,10)));
      return iso===todayIso && i===dates.length-1 ? '今天' : iso.slice(5).replace('-','/');
    });
    const avgColor=isWater ? (token('usage-detail-water-avg') || '#099e7c') : (token('usage-detail-avg') || '#dd742d');
    const avgLabel=average==null ? '' : formatUsageAmount(average);
    const maxTickChars=Math.max(
      1,
      ...[0,step,2*step,3*step,4*step].map(v=>String(Number(v.toFixed(3))).length),
    );
    const yLabelWidth=Math.ceil(maxTickChars*7+2);
    const pillWidth=average==null ? 0 : Math.ceil(avgLabel.length*6.8+14);
    const rightGutter=Math.max(yLabelWidth+10,pillWidth+6);

    const markLine=average==null ? undefined : {
      silent:true,
      z:10,
      symbol:'none',
      precision:6,
      lineStyle:{color:avgColor,width:1.25,type:'dashed'},
      label:{
        position:'end',
        distance:6,
        verticalAlign:'middle',
        formatter:avgLabel,
        color:'#fff',
        backgroundColor:avgColor,
        padding:[3,7],
        fontSize:11,
        fontWeight:600,
        borderRadius:5,
      },
      data:[{yAxis:average}],
    };
    const blueTop=token('usage-detail-blue') || '#488bfa';
    const blueBottom=token('usage-detail-sky') || '#3fb6fa';
    const waterColor=token('usage-detail-water') || '#17b4d7';
    const waterArea=token('usage-detail-water-area') || '#35cbed5c';
    const surface=token('usage-detail-surface') || '#fff';

    const series=isWater
      ? [{
          type:'line',
          smooth:.32,
          smoothMonotone:'x',
          connectNulls:false,
          markLine,
          symbol:'circle',
          symbolSize:period==='month'?5:7,
          showSymbol:period==='week',
          showAllSymbol:period==='week',
          data:values,
          lineStyle:{color:waterColor,width:2},
          itemStyle:{color:surface,borderColor:waterColor,borderWidth:2},
          areaStyle:{color:gradient(waterArea,'#31c8e808'),opacity:1},
        }]
      : [{
          type:'bar',
          barMaxWidth:period==='month'?10:26,
          barWidth:period==='month'?'62%':'46%',
          markLine,
          data:values.map(v=>({
            value:v,
            itemStyle:{
              color:gradient(blueTop,blueBottom),
              borderRadius:[4,4,0,0],
            },
          })),
        }];

    const lastIdx=dates.length-1;
    chart.setOption({
      ...curveEntranceOptions(!this.drawn),
      textStyle:{fontFamily:style.fontFamily},
      grid:{left:isWater?6:0,right:rightGutter,top:14,bottom:28},
      tooltip:{
        trigger:'axis',
        renderMode:'richText',
        confine:true,
        backgroundColor:token('chart-tip') || '#fff',
        borderColor:grid,
        textStyle:{color:ink,fontSize:13},
        axisPointer:{type:'line',lineStyle:{color:axis}},
        formatter:(items:{dataIndex:number}[])=>{
          const index=items[0]?.dataIndex;
          if(index==null)return '';
          const v=values[index];
          return `${dates[index]}   ${formatUsageAmount(v)}${v==null?'':` ${unit}`}`;
        },
      },
      xAxis:{
        type:'category',
        data:labels,
        boundaryGap:!isWater,
        axisLine:{show:false},
        axisTick:{show:false},
        axisLabel:{
          color:axis,
          fontSize:11,
          margin:10,
          interval:0,
          alignMinLabel:isWater?'left':undefined,
          alignMaxLabel:isWater?'right':undefined,
          rich:{today:{fontSize:11,color:ink,fontWeight:600}},
          formatter:(v:string,i:number)=>{
            if(period==='month'){
              const day=i+1;
              return day===1 || day%5===0 || i===lastIdx ? `${day}日` : '';
            }
            return v==='今天' ? '{today|今天}' : v;
          },
        },
      },
      yAxis:{
        type:'value',
        position:'right',
        min:0,
        max:4*step,
        interval:step,
        axisLine:{show:false},
        axisTick:{show:false},
        axisLabel:{color:axis,fontSize:11,align:'right',margin:rightGutter},
        splitLine:{lineStyle:{color:grid,type:'dashed'}},
      },
      series,
    },{notMerge:true});
    this.drawn=true;
    this.plotHost.setAttribute('role','img');
    this.plotHost.setAttribute('aria-label',`${this.titleEl.textContent} · ${this.rangeText.textContent}`);
  }
}
