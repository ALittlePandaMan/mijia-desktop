import {cookingPanel,fryerStyleCategory,type CookingCategory,type CookingCommand,type CookingPhase,type CookingView,type FryerRecipeSettings} from '../cooking';
import {detailProperty,detailServices} from '../appliance-details';
import type {Device,DevicePanel,Json,Property} from '../types';
import {deviceUnit} from '../device-labels';
import {booleanValue,controlReason,numericValue} from '../panel-layout';
import {validRange} from '../device-capabilities';
import {icon,type IconName} from '../icons';
import {button,element} from './dom';
import {actionFooter,footerButton} from './action-footer';
import type {ControlNode} from './controls';
import {cookingBubbles,fryerDetailHero,fryerModeArtwork,fryerSettingRow,fryerStopDialog,fryerValuePicker,fryerWarmRow,type FryerSetting} from './fryer-page';
import {deviceUnavailablePage} from './device-unavailable';
import {modeCard} from './mode-card';
import {presetModeIcon} from './mode-icons';
import {powerCard,powerCardRow,roundPowerButton} from './power-button';
import {reservationPicker} from './reservation-picker';
import {dialogPanel} from '../ui-kit/overlays/modal';

export interface CookingEditor {picker?:FryerSetting;confirmStop?:boolean;reservation?:boolean;recipe?:FryerRecipeSettings;recipeConfirmation?:'start'|'reserve';checkingRecipe?:boolean}

const phaseLabels:Record<CookingPhase,string>={ready:'待机中',cooking:'烹饪中',warming:'保温中',scheduled:'预约中',paused:'已暂停'};
const colors=['#39bdc5','#f3ac3e','#f48369','#4bb9ea','#8f74e4','#e77496'];
const fryerArt:Record<string,number>={manual:0,afcustom:0,frenchfries:1,affrozenfries:1,chickenwing:2,afchickenwings:2,
  sweetpotato:3,afsweetpotato:3,eggtart:4,tart:4,steak:5,beefsteak:5,afbeefsteak:5,
  porkbelly:6,afporkbelly:6,shrimp:7,afshrimp:7,cake:8,pizza:9,driedfruit:10,defrost:11,reheat:12};
const namedArt:Record<string,number>={'默认':0,'默认烹饪':0,'手动模式':0,'自定义烹饪':0,'薯条':1,'冷冻薯条':1,'鸡翅':2,'红薯':3,'蜜薯':3,'蛋挞':4,'牛排':5,'五花肉':6,'虾':7,'蛋糕':8,'披萨':9,'果干':10,'解冻':11,'复热':12};
function cookingGlyph(name:string):IconName {
  if(/手动|自定义|manual|custom/i.test(name))return 'edit';
  if(/解冻|defrost/i.test(name))return 'snowflake';
  if(/蔬果|果汁|果茶|corn|juice/i.test(name))return 'leaf';
  if(/豆浆|米糊|汤|粥|milk|pulp|soup|congee|porridge/i.test(name))return 'droplet';
  if(/清洁|除垢|消毒|除菌|clean|descale|steriliz/i.test(name))return 'refresh';
  if(/炒菜|stir/i.test(name))return 'fan-low';
  if(/烤|煎|火锅|温|微波|warm|heat|microwave|bake|roast|hotpot|fry/i.test(name))return 'sun';
  if(/蒸|炖|搅拌|热风|steam|wind|blend/i.test(name))return 'wind';
  return 'device';
}
function cookingIcon(meaning:string,index:number):HTMLElement {
  const mark=element('span','cooking-mode-icon',icon(cookingGlyph(meaning)));
  mark.style.setProperty('--cooking-mode-color',colors[index%colors.length]);
  return mark;
}

const settingText=(property:Property,value:number)=>property.unit==='seconds'&&value>=60
  ?`${Math.floor(value/60)}分钟${value%60?`${value%60}秒`:''}`:`${value}${deviceUnit(property.unit)}`;

interface CookingPageProps {device:Device;panel?:DevicePanel;category:CookingCategory;
  view:CookingView;select:(view:CookingView)=>void;execute:(command:CookingCommand)=>void;
  recheckRecipe?:(mode:Json,settings:FryerRecipeSettings,finishAt?:number)=>void;
  busy:boolean;actionBusy?:boolean;retryNetwork?:boolean;animationOwner:object;back:()=>void;editor:CookingEditor;changed:()=>void;
  control:(node:ControlNode)=>HTMLElement;write:(property:Property,value:Json)=>void}

function addStop(p:CookingPageProps,page:HTMLElement,footer:HTMLElement,stop:CookingCommand,label:string,reserved=false):void {
  const end=footerButton(label,()=>{p.editor.confirmStop=true;p.changed();});
  end.disabled=p.busy||!!p.actionBusy||!p.device.online||!!p.device.sharedReadOnly;
  footer.append(end);
  if(p.editor.confirmStop){
    const close=()=>{p.editor.confirmStop=false;p.changed();};
    page.append(fryerStopDialog(reserved,close,()=>{close();p.execute(stop);},end.disabled));
  }
}

function programControls(p:CookingPageProps,state:NonNullable<ReturnType<typeof cookingPanel>>,
  selected:typeof state.selected,page:HTMLElement,body:HTMLElement):void {
  const locked=p.busy||!p.device.online||!!p.device.sharedReadOnly;
  const induction=p.category==='induction-cooker';
  const cards=element('div','device-card-stack');
  const current=state.modeSetting?state.selected:selected??state.selected;
  const power=state.power&&p.control({name:'Power',props:{...state.power,locked:p.busy,label:'电源',openLabel:'开启',closeLabel:'关闭'}});
  const actionOnly=induction&&(!state.power||state.modeInput&&!state.modeSetting);
  const cooking=actionOnly&&(state.hasStart||state.stop)?inductionSwitch(p,state,current,page,locked):undefined;
  if(power&&cooking)cards.append(powerCardRow('induction-power',power,cooking));
  else if(power||cooking)cards.append((power??cooking)!);
  if(state.modes.some(mode=>mode.value!==null)){
    const field=state.modeSetting;
    const choose=(mode:NonNullable<typeof current>)=>{
      if(field)p.write(field,mode.value);
      else p.select({mode:mode.value});
    };
    const enabled=!locked&&(field?state.phase==='ready'&&!controlReason(field,p.device.online,p.busy)
      :state.modeInput&&!state.active);
    const card=modeCard('模式',state.modes.filter(mode=>mode.value!==null).map(mode=>({
      label:mode.label,graphic:presetModeIcon(p.category,mode.meaning,mode.label)??icon(cookingGlyph(mode.meaning+' '+mode.label)),selected:current===mode,
      ariaLabel:`模式：${mode.label}`,focusKey:`cook-program-${JSON.stringify(mode.value)}`,
      press:enabled?()=>choose(mode):undefined,
    })),current?.label);
    card.dataset.modeGroup='cooking';
    if(field){card.dataset.siid=String(field.siid);card.dataset.piid=String(field.piid);card.dataset.propertyName=field.name;}
    cards.append(card);
  }
  if(induction){body.append(cards);return;}
  if(state.status)cards.append(p.control({name:'Status',props:{property:state.status,label:'工作状态',
    displayValue:state.phase?phaseLabels[state.phase]:undefined}}));
  if(state.temperatureReading?.unit==='celsius')cards.append(p.control({name:'Status',props:{property:state.temperatureReading,label:'当前温度',unit:'℃'}}));
  if(state.remainingReading&&(state.active||!cards.childElementCount))cards.append(p.control({name:'Status',props:{
    property:state.remainingReading,label:'剩余时间',unit:deviceUnit(state.remainingReading.unit),
  }}));
  body.append(cards);
  const footer=actionFooter('fryer-actions');
  if(state.active){
    if(state.stop)addStop(p,page,footer,state.stop,'停止');
    const command=state.resume??state.pause;
    if(command){
      const toggle=footerButton(command.kind==='resume'?'继续':'暂停',()=>p.execute(command),'primary');
      toggle.disabled=locked||!!p.actionBusy;footer.append(toggle);
    }
  }else if(state.hasStart){
    const mode=current??state.modes.find(mode=>mode.value===null);
    const command=mode&&state.start(mode.value);
    const start=footerButton('开始',()=>{if(command)p.execute(command);},'primary');
    start.disabled=locked||!!p.actionBusy||!command;
    footer.append(start);
  }
  if(footer.childElementCount)body.append(footer);
}

function inductionSwitch(p:CookingPageProps,state:NonNullable<ReturnType<typeof cookingPanel>>,
  current:typeof state.selected,page:HTMLElement,locked:boolean):HTMLElement {
  const mode=current??state.modes.find(option=>option.value===null);
  const command=state.active?state.stop:mode&&state.start(mode.value);
  const label=state.active?'停止烹饪':'开启烹饪';
  const disabled=locked||!!p.actionBusy||!command;
  const control=roundPowerButton({label,graphic:icon('power'),on:state.active,
    press:disabled?undefined:()=>{
      if(command.kind==='stop'){p.editor.confirmStop=true;p.changed();}
      else p.execute(command);
    }});
  control.dataset.focusKey='induction-cooking';
  if(p.editor.confirmStop&&state.stop){
    const stop=state.stop,close=()=>{p.editor.confirmStop=false;p.changed();};
    page.append(fryerStopDialog(state.phase==='scheduled',close,()=>{close();p.execute(stop);},disabled));
  }
  return powerCard(label,control);
}

export function cookingPage(p:CookingPageProps):HTMLElement {
  const state=cookingPanel(p.panel);
  const standard=fryerStyleCategory(p.category);
  const program=p.category==='induction-cooker'||p.category==='juicer';
  const oven=p.category==='oven'||p.category==='microwave-oven';
  const extraReadings=!state&&p.category==='juicer'?detailServices(p.panel).filter(service=>service.name===p.category)
    .flatMap(service=>{const status=detailProperty(service,'status');return status?[status]:[];}):[];
  const otherReadings=p.category!=='induction-cooker'&&(program||oven)&&
    (state?.status||state?.target||state?.temperatureReading||state?.remainingReading);
  if(!(state?.modes.length||state?.power||state?.stop&&p.category==='induction-cooker'||extraReadings.length||otherReadings))
    return deviceUnavailablePage(p.device,p.back);
  const draft=p.view&&'mode' in p.view?p.view:undefined;
  const selected=draft?state?.modes.find(mode=>mode.value===draft.mode):undefined;
  const task=!!p.view&&'task' in p.view;
  const detail=!program&&!!(task||selected);
  const title=detail?(task?state?.selected?.label??'当前任务':selected?.label??p.device.name):p.device.name;
  const back=button('','page-icon-button',()=>detail?p.select(undefined):p.back(),'back');
  back.setAttribute('aria-label',detail?'返回模式':'返回家庭');
  const body=element('div',`device-page-scroll fryer-content ${detail?'fryer-detail':'fryer-home'}${program?' device-controls-region':''}`);
  const page=element('section','device-page page-fryer page-cooker',
    element('header','device-page-header',back,element('div','device-page-title',element('h2','',title))),body);
  page.dataset.presentationTemplate=p.category;
  const stage=element('div','device-stage',page);
  if(!state){
    body.append(element('div','device-card-stack',...extraReadings.map((property,index)=>
      p.control({name:'Status',props:{property,label:`炉区 ${index+1}`}}))));
    return stage;
  }
  if(program){
    programControls(p,state,selected,page,body);
    return stage;
  }
  const glyph=(mode:typeof state.modes[number],index:number,kind:'icon'|'image')=>{
    const art=Object.hasOwn(fryerArt,mode.meaning)?fryerArt[mode.meaning]:Object.hasOwn(namedArt,mode.label)?namedArt[mode.label]:undefined;
    return standard&&art!==undefined?fryerModeArtwork(art,kind):cookingIcon(mode.meaning+' '+mode.label,index);
  };
  const active=p.device.online&&state.active;
  const running=active&&(task||!!selected&&selected.value===state.selected?.value);
  const remaining=state.remaining==null?undefined:`剩余 ${Math.ceil(state.remaining)} 分钟`;
  if(!detail){
    if(active&&state.phase){
      const taskButton=button('','fryer-task',()=>p.select({task:true}));
      taskButton.append(element('span','fryer-task-icon',icon('clock')),
        element('span','fryer-task-copy',element('strong','',state.selected?.label??'当前任务'),
          element('small','',[phaseLabels[state.phase],remaining].filter(Boolean).join(' · '))),icon('chevron'));
      body.append(taskButton);
    }
    const grid=element('div','fryer-mode-grid');
    for(const [index,mode] of state.modes.entries()){
      const tile=button('','fryer-mode',()=>p.select({mode:mode.value}));
      tile.append(glyph(mode,index,'icon'),element('span','',mode.label));grid.append(tile);
    }
    if(grid.childElementCount)body.append(element('section','fryer-modes ui-card',element('p','fryer-section-title','设备上的模式'),grid));
    if(oven&&(state.power||!grid.childElementCount)){
      const cards=element('div','device-card-stack fryer-overview-controls');
      if(state.power)cards.append(p.control({name:'Power',props:{...state.power,locked:p.busy,label:'电源',openLabel:'开启',closeLabel:'关闭'}}));
      if(!grid.childElementCount){
        if(state.status)cards.append(p.control({name:'Status',props:{property:state.status,label:'工作状态',displayValue:state.phase?phaseLabels[state.phase]:undefined}}));
        if(state.temperatureReading?.unit==='celsius')cards.append(p.control({name:'Status',props:{property:state.temperatureReading,label:'当前温度',unit:'℃'}}));
        if(state.target)cards.append(p.control({name:'Status',props:{property:state.target,label:'目标温度',unit:'℃'}}));
        if(state.remainingReading&&!cards.childElementCount)cards.append(p.control({name:'Status',props:{
          property:state.remainingReading,label:'剩余时间',unit:deviceUnit(state.remainingReading.unit),
        }}));
      }
      if(cards.childElementCount)body.append(cards);
    }
  }else{
    const time=state.duration&&numericValue(state.duration);
    const shownMode=selected??state.selected;
    const recipe=selected&&!running?state.fryerRecipe?.(selected.value):undefined;
    const recipeSettings=recipe&&(p.editor.recipe??recipe.settings);
    const art=running&&state.phase&&['cooking','paused','warming'].includes(state.phase)?cookingBubbles(p.animationOwner,state.phase==='cooking'):
      shownMode?glyph(shownMode,state.modes.indexOf(shownMode),'image'):undefined;
    const minutes=selected&&state.programMinutes?.(selected.value);
    const estimate=recipeSettings?`${recipeSettings.minutes} 分钟`:standard&&time!==undefined&&state.duration&&time>0?settingText(state.duration,time)
      :minutes&&minutes>0?`${Math.ceil(minutes)} 分钟`:undefined;
    const headline=running&&state.phase?phaseLabels[state.phase]:estimate?`大约需要 ${estimate}`
      :selected?.label??(state.phase?phaseLabels[state.phase]:undefined);
    body.append(fryerDetailHero(art,headline,running?remaining:undefined));
    if(running&&state.temperature!=null&&Number.isFinite(state.temperature)){
      body.append(element('section','fryer-fields ui-card',element('div','fryer-field',element('span','','当前温度'),
        element('span','fryer-field-value',`${state.temperature}℃`))));
    }
    const disabled=p.busy||!p.device.online||!!p.device.sharedReadOnly;
    if(recipe&&recipeSettings){
      const settings=element('section','fryer-fields ui-card');
      const locked=disabled||state.phase!=='ready';
      const edit=(patch:Partial<FryerRecipeSettings>)=>{
        const next={...recipeSettings,...patch};
        next.minutes=Math.min(next.minutes,recipe.timeLimit(next.temperature));
        p.editor.recipe=next;
        p.changed();
      };
      if(recipe.supportsWarm)settings.append(fryerWarmRow(recipeSettings.keepWarm,()=>edit({keepWarm:!recipeSettings.keepWarm}),locked));
      for(const [kind,range,value] of [
        ['temperature',recipe.temperatureRange,recipeSettings.temperature],
        ['time',recipe.timeLimit(recipeSettings.temperature)>1&&selected?.value!==43&&selected?.value!==44
          ?[1,recipe.timeLimit(recipeSettings.temperature),1] as const:undefined,recipeSettings.minutes],
      ] as const){
        const format=(value:number)=>`${value}${kind==='temperature'?'℃':'分钟'}`;
        settings.append(fryerSettingRow(kind,format(value),()=>{p.editor.picker=kind;p.changed();},locked||!range));
        if(p.editor.picker===kind&&range){
          const close=()=>{p.editor.picker=undefined;p.changed();};
          page.append(fryerValuePicker({kind,range,value,format,blocked:locked,close,apply:next=>{
            p.editor.picker=undefined;edit(kind==='temperature'?{temperature:next}:{minutes:next});
          }}));
        }
      }
      body.append(settings);
    }else if(standard&&(selected||running)){
      const settings=element('section','fryer-fields ui-card');
      const locked=disabled||state.phase!=='ready';
      const unavailable=(property:Property)=>locked||!!controlReason(property,p.device.online,p.busy);
      if(state.warm){
        const field=state.warm,warm=booleanValue(field);
        settings.append(fryerWarmRow(warm,()=>p.write(field,!warm),unavailable(field)||warm===undefined));
      }
      for(const [kind,property] of [['temperature',state.target],['time',state.duration]] as const){
        if(!property)continue;
        const value=numericValue(property);
        const range=validRange(property)?property.valueRange as [number,number,number]:undefined;
        const values=property.valueList?.map(option=>option.value).filter((choice):choice is number=>typeof choice==='number');
        const lockedField=unavailable(property)||value===undefined||!(range||values?.length);
        const row=fryerSettingRow(kind,value===undefined?undefined:settingText(property,value),()=>{p.editor.picker=kind;p.changed();},lockedField);
        row.dataset.siid=String(property.siid);row.dataset.piid=String(property.piid);row.dataset.propertyName=property.name;
        settings.append(row);
        if(p.editor.picker===kind&&value!==undefined&&(range||values?.length)){
          const close=()=>{p.editor.picker=undefined;p.changed();};
          page.append(fryerValuePicker({kind,value,range,values,seconds:property.unit==='seconds',blocked:lockedField,format:value=>settingText(property,value),close,
            apply:next=>{p.editor.picker=undefined;p.write(property,next);p.changed();}}));
        }
      }
      if(settings.childElementCount)body.append(settings);
    }
    const footer=actionFooter('fryer-actions');
    const add=(label:string,command:CookingCommand|undefined,primary=false)=>{
      if(!command)return;
      const kind=primary||command.kind==='pause'||command.kind==='resume'?'primary':'secondary';
      const action=footerButton(label,()=>p.execute(command),kind);
      action.disabled=disabled||!!p.actionBusy;footer.append(action);
    };
    if(running){
      if(state.stop){
        const reserved=state.phase==='scheduled';
        addStop(p,page,footer,state.stop,reserved?'取消预约':standard?'终止':'结束烹饪',reserved);
      }
      add('暂停',state.pause,true);add('继续',state.resume,true);
    }
    else if(recipe&&recipeSettings){
      const command=recipe.command(recipeSettings,0);
      const recheck=!!p.recheckRecipe&&(recipe.canRecheck(recipeSettings,0)||p.retryNetwork&&!!command);
      const locked=!p.device.online||!!p.device.sharedReadOnly||!!p.actionBusy||
        (p.busy&&!p.retryNetwork)||(!command&&!recheck);
      const remaining=(at:number)=>Math.floor(at/60)-Math.floor(Date.now()/60_000);
      const submit=(finishAt?:number)=>{
        if(locked||!selected)return;
        const delay=finishAt===undefined?0:remaining(finishAt);
        if(finishAt!==undefined&&delay<=recipeSettings.minutes)return;
        const next=recipe.command(recipeSettings,delay);
        if(next&&!p.retryNetwork)p.execute(next);
        else if(next||recipe.canRecheck(recipeSettings,delay))p.recheckRecipe?.(selected.value,recipeSettings,finishAt);
      };
      const choose=(kind:'start'|'reserve')=>{
        if(locked)return;
        if(recipe.confirmation)p.editor.recipeConfirmation=kind;
        else if(kind==='reserve')p.editor.reservation=true;
        else submit();
        p.changed();
      };
      if(recipe.reservationLimit){
        const reserve=footerButton('预约',()=>choose('reserve'));
        reserve.disabled=locked||recipeSettings.minutes>=recipe.reservationLimit;
        footer.append(reserve);
      }
      const start=footerButton('开始',()=>choose('start'),'primary');
      start.disabled=locked;
      footer.append(start);
      if(p.editor.recipeConfirmation){
        const next=p.editor.recipeConfirmation;
        const close=()=>{p.editor.recipeConfirmation=undefined;p.changed();};
        const confirm=footerButton('确定',()=>{
          p.editor.recipeConfirmation=undefined;
          if(!locked&&next==='reserve')p.editor.reservation=true;
          else submit();
          p.changed();
        },'primary');
        confirm.disabled=locked;
        page.append(dialogPanel({label:recipe.confirmation==='water'?'请确认水箱已加水':'请确认烤架已放稳',
          backdropClass:'fryer-backdrop',className:'fryer-dialog',close,actions:[footerButton('取消',close),confirm]}));
      }
      if(p.editor.reservation&&recipe.reservationLimit){
        const duration=recipeSettings.minutes,limit=recipe.reservationLimit;
        const close=()=>{p.editor.reservation=false;p.changed();};
        page.append(reservationPicker({durationMinutes:duration,earliestAt:Math.floor(Date.now()/60_000)*60+(duration+1)*60,
          blocked:locked,close,problem:at=>remaining(at)<=duration?'请选择更晚的完成时间。':
            remaining(at)>limit?'请选择 24 小时内的完成时间。':undefined,
          submit:at=>{close();submit(at);},
        }));
      }
    }else if(selected){
      const reservation=state.reservation;
      if(reservation?.schedulable&&reservation.mode===selected.value){
        const locked=disabled||!!p.actionBusy||!reservation.available;
        const reserve=footerButton('预约',()=>{p.editor.reservation=true;p.changed();});
        reserve.disabled=locked;
        footer.append(reserve);
        if(p.editor.reservation){
          const duration=reservation.cookingMinutes+reservation.ventingMinutes;
          const delay=(at:number)=>Math.floor(at/60)-Math.floor(Date.now()/60_000);
          const close=()=>{p.editor.reservation=false;p.changed();};
          page.append(reservationPicker({durationMinutes:duration,earliestAt:Math.floor(Date.now()/60_000)*60+(duration+1)*60,
            blocked:locked,close,problem:at=>delay(at)<=duration?'请选择更晚的完成时间。':
              delay(at)>reservation.limitMinutes?'请选择 24 小时内的完成时间。':undefined,
            submit:at=>{const command=reservation.command(delay(at));if(command){close();p.execute(command);}},
          }));
        }
      }
      const start=state.start(selected.value);
      const field=state.modeSetting;
      if(start)add('开始',start,true);
      else if(p.category==='air-fryer'&&state.hasStart){
        const unavailable=footerButton('开始',()=>{},'primary');
        unavailable.disabled=true;footer.append(unavailable);
      }
      else if(field&&selected.value!==null&&selected.value!==state.selected?.value){
        const select=footerButton('设为当前模式',()=>{if(!select.disabled)p.write(field,selected.value);},'primary');
        select.disabled=disabled||!!p.actionBusy||state.phase!=='ready'||!!controlReason(field,p.device.online,p.busy);
        footer.append(select);
      }
      else if(oven&&state.hasStart){
        const unavailable=footerButton('开始',()=>{},'primary');
        unavailable.disabled=true;footer.append(unavailable);
      }
    }
    if(footer.childElementCount)(p.category==='air-fryer'?page:body).append(footer);
  }
  return stage;
}
