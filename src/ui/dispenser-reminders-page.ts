import {dialogPanel} from '../ui-kit/overlays/modal';
import {choiceList} from '../ui-kit/overlays/choice-list';
import {inlineSwitch} from '../ui-kit/controls/inline-switch';
import {describeOperation} from './operation-feedback';
import {deviceSurfaces} from './device-surfaces';
import {DispenserReminders,repeatLabel,weekdayLabel,reminderTitle,reminderSubtitle,reminderDraftError,type ReminderView,type ReminderUpdate,type ReminderDraft,type DrinkRepeat} from '../dispenser-reminders';import {element,button} from './dom';import {icon,officialIcon} from '../icons';import {deviceLoading} from './device-loading';import {purifierWheel} from './purifier-wheel';
interface Props{state:DispenserReminders;view:ReminderView;busy:boolean;artwork:()=>HTMLElement;back:()=>void;changed:()=>void;navigate:(v:ReminderView)=>void;save:(u:ReminderUpdate,revision?:string)=>Promise<boolean>;read:()=>void}
export function dispenserRemindersPage(p:Props):HTMLElement{
 const s=p.state,r=s.report,v=p.view,stage=element('div','device-stage'),page=element('section',`device-page page-dispenser-reminders reminder-${v.page}`),header=element('header','device-page-header'),body=element('div','device-page-scroll reminder-content'),blocked=s.blocked||s.loading||p.busy||!!s.error;
 const back=()=>{if(v.page==='settings')p.back();else if(v.page==='edit')p.navigate({page:'list'});else p.navigate({page:'settings'});};const b=button('','page-icon-button',back,'back');b.setAttribute('aria-label',v.page==='settings'?'返回设备设置':v.page==='edit'?'取消编辑提醒':'返回提醒设置');header.append(b);page.append(header,body);stage.append(page);
 if(s.opening.waiting&&!r||!r){if(s.opening.showing)body.append(deviceLoading('提醒设置'));else if(!s.loading)body.append(element('p','reminder-note',s.error?.message??'提醒设置未能读取。'));return deviceSurfaces(stage);}
 const row=(label:string,value:string,description:string,click?:()=>void,disabled=false)=>{const n=button('','reminder-row',click??(()=>{}));n.setAttribute('aria-label',label);n.disabled=disabled||!click;n.append(element('span','reminder-row-label',element('strong','',label),description?element('small','',description):null));if(value)n.append(element('span','reminder-row-value',value));if(click)n.append(icon('chevron'));return n;};
 const show=(picker:ReminderView['picker'])=>{v.picker=picker;v.validation=undefined;p.changed();};
 const openDraft=(draft:ReminderDraft,key?:string)=>p.navigate({page:'edit',draft:structuredClone(draft),key,revision:r.revision});
 if(v.page==='settings'){
  body.append(element('h1','reminder-title','提醒设置'),row('喝水提醒','','开启后推送通知提醒喝水',()=>p.navigate({page:'list'})));
  body.append(row('管路高温杀菌定时提醒',r.cycle===null?'':r.cycle===0?'关闭':`${r.cycle}天`,'开启后定时提醒进行管路杀菌',()=>show({kind:'cycle',value:r.cycle??0}),blocked||!r.cycleCanEdit));
  for(const[field,title,subtitle]of [['cleanFinish','管路高温杀菌完成提醒','杀菌完成后推送手机通知'],['lackWater','缺水提醒','缺水时推送缺水提醒通知']]as const){const state=r[field],n=element('div','reminder-row reminder-switch-row',element('span','reminder-row-label',element('strong','',title),element('small','',subtitle))),toggle=inlineSwitch({label:title,checked:state.value===true,blocked:blocked||!state.canEdit,
   change:enabled=>{void p.save({operation:'push',field,enabled});}},{className:'device-toggle reminder-switch'}).root;n.append(toggle);body.append(n);if(state.value===null||state.source==='vendorDefault')body.append(element('p','reminder-note',state.source==='unset'?'尚未保存此通知偏好，可明确选择开启或关闭。':state.source==='vendorDefault'?'此项尚未单独保存，按原版缺省关闭显示。':state.reason??'通知状态未能读取。'));}
  if(r.cycleReason)body.append(element('p','reminder-note',r.cycleReason));
 }else if(v.page==='list'){
  body.append(element('h1','reminder-title','喝水提醒'));
  if(!r.reminders.length&&r.canEditSchedules){const empty=element('div','reminder-empty'),art=element('span','reminder-empty-icon');art.append(officialIcon('dispenser:reminder-empty'));empty.append(art,element('p','','暂无提醒，点击“+”添加'));body.append(empty);}
  for(const reminder of r.reminders){const n=element('div','reminder-row reminder-switch-row'),open=button('','reminder-open',()=>openDraft(reminder.draft,reminder.key));open.append(element('strong','',reminderTitle(reminder.draft)),element('small','',reminderSubtitle(reminder.draft)));open.disabled=blocked||!r.canEditSchedules;const toggle=inlineSwitch({label:`${reminderTitle(reminder.draft)}提醒`,checked:reminder.enabled,blocked:blocked||!r.canEditSchedules,
  change:enabled=>{void p.save({operation:'toggle',key:reminder.key,enabled});}},{className:'device-toggle reminder-switch'}).root;n.append(open,toggle);body.append(n);}
  if(r.scheduleReason)body.append(element('p','reminder-note',r.scheduleReason));if(r.active.orphaned){body.append(element('p','reminder-note','设备仍在运行一条未匹配云定时的时段提醒，请核对米家中的记录。'));if(r.active.canStop){const stop=button('停止当前设备提醒','purifier-read',()=>{v.confirmation='stopActive';p.changed();});stop.disabled=blocked;body.append(stop);}}
  if(r.reminders.length<5){const add=button('','reminder-add',()=>show({kind:'type',value:'point'}),'plus');add.setAttribute('aria-label','新增喝水提醒');add.disabled=blocked||!r.canEditSchedules;page.append(add);}
 }else if(v.draft){
  const draft=v.draft,save=button('','page-icon-button',()=>{v.validation=reminderDraftError(draft);if(v.validation)p.changed();else{v.confirmation='save';p.changed();}},'check');save.setAttribute('aria-label','保存喝水提醒');save.disabled=blocked||!r.canEditSchedules;save.replaceChildren(officialIcon('save'));header.append(element('div','device-page-title',element('h2','','提醒周期')),save);
  if(draft.kind==='point'){body.append(row('重复',repeatLabel[draft.repeat],draft.repeat==='custom'?weekdayLabel(draft.weekdays):'',()=>show({kind:'repeat',value:draft.repeat}),blocked),row('提醒时间',draft.time||'未设置','',()=>{const[h,m]=(draft.time||'18:00').split(':').map(Number);show({kind:'clock',field:'time',hour:h,minute:m});},blocked));}
  else{for(const[field,label]of [['startTime','开始时间'],['endTime','结束时间']]as const){const[h,m]=(draft[field]||(field==='startTime'?'08:00':'18:00')).split(':').map(Number);body.append(row(label,draft[field]||'未设置','',()=>show({kind:'clock',field,hour:h,minute:m}),blocked));}body.append(row('提醒间隔',draft.intervalHours?`${draft.intervalHours}h`:'未设置','',()=>show({kind:'interval',value:draft.intervalHours||.5}),blocked));}
  if(v.key){const remove=button('删除','reminder-delete',()=>{v.confirmation='delete';p.changed();},'trash');remove.disabled=blocked||!r.canEditSchedules;page.append(remove);}
  if(v.validation)body.append(element('p','reminder-note',v.validation));
 }
 describeOperation(page,s.message||s.error?.message);
 if(v.picker){const picker=v.picker,close=()=>{v.picker=undefined;p.changed();},content:HTMLElement[]=[],title=picker.kind==='type'?'提醒类型':picker.kind==='cycle'?'管路高温杀菌定时提醒':picker.kind==='repeat'||picker.kind==='weekdays'?'重复':picker.kind==='interval'?'提醒间隔':picker.field==='startTime'?'开始时间':picker.field==='endTime'?'结束时间':'提醒时间';
  const choose=(items:{label:string;value:string|number}[],selected:string|number,multiple=false)=>{
   content.push(choiceList(title,'reminder-choices','',items.map(item=>({...item,graphic:icon('check')})),{
    checked:value=>multiple?picker.kind==='weekdays'&&picker.value.includes(Number(value)):selected===value,
    choose:value=>{
     if(picker.kind==='cycle')picker.value=Number(value);
     else if(picker.kind==='type')picker.value=value as 'point'|'period';
     else if(picker.kind==='repeat'){
      picker.value=value as DrinkRepeat;
      if(picker.value==='custom')v.picker={kind:'weekdays',value:[...(v.draft?.kind==='point'?v.draft.weekdays:[])]};
     }else if(picker.kind==='weekdays'){
      const day=Number(value);
      picker.value=picker.value.includes(day)?picker.value.filter(d=>d!==day):[...picker.value,day];
     }
     p.changed();
    },
   },multiple).root);
  };
  if(picker.kind==='cycle')choose([0,15,30,60].map(n=>({label:n?`${n}天`:'关闭',value:n})),picker.value);
  else if(picker.kind==='type')choose([{label:'定时提醒',value:'point'},{label:'时间段提醒',value:'period'}],picker.value);
  else if(picker.kind==='repeat')choose(Object.entries(repeatLabel).filter(([value])=>value!=='notSelected').map(([value,label])=>({value,label})),picker.value);
  else if(picker.kind==='weekdays')choose([1,2,3,4,5,6,0].map(value=>({label:weekdayLabel([value]),value})),0,true);
  else if(picker.kind==='interval'){const wheel=purifierWheel('提醒间隔',Array.from({length:24},(_,i)=>(i+1)/2),picker.value,n=>{picker.value=n;});content.push(element('div','reminder-clock',wheel.node,element('span','','h')));}
  else{content.push(element('div','reminder-clock',purifierWheel('小时',Array.from({length:24},(_,i)=>i),picker.hour,n=>{picker.hour=n;},n=>String(n).padStart(2,'0')).node,element('span','',':'),purifierWheel('分钟',Array.from({length:60},(_,i)=>i),picker.minute,n=>{picker.minute=n;},n=>String(n).padStart(2,'0')).node));}
  const ok=button('确定','',()=>{if(blocked)return;v.picker=undefined;if(picker.kind==='cycle')void p.save({operation:'cycle',value:picker.value});else if(picker.kind==='type')openDraft(picker.value==='point'?{kind:'point',time:'',repeat:'notSelected',weekdays:[]}:{kind:'period',startTime:'',endTime:'',intervalHours:0});else if(picker.kind==='repeat'&&v.draft?.kind==='point'){if(picker.value==='custom')v.picker={kind:'weekdays',value:[...v.draft.weekdays]};else{v.draft.repeat=picker.value;v.draft.weekdays=[];}}else if(picker.kind==='weekdays'&&v.draft?.kind==='point'){if(!picker.value.length){v.validation='请选择星期';v.draft.repeat='notSelected';v.draft.weekdays=[];}else{v.draft.repeat=picker.value.length===7?'everyDay':'custom';v.draft.weekdays=picker.value.length===7?[]:[...picker.value].sort();}}else if(picker.kind==='interval'&&v.draft?.kind==='period')v.draft.intervalHours=picker.value;else if(picker.kind==='clock'&&v.draft){const value=`${String(picker.hour).padStart(2,'0')}:${String(picker.minute).padStart(2,'0')}`;if(picker.field==='time'&&v.draft.kind==='point')v.draft.time=value;else if(picker.field!=='time'&&v.draft.kind==='period')v.draft[picker.field]=value;}p.changed();});ok.disabled=blocked||(picker.kind==='cycle'&&![0,15,30,60].includes(picker.value));page.append(dialog(title,content,[button('取消','',close),ok],close,['type','repeat','cycle'].includes(picker.kind)));
 }
 if(v.confirmation){const kind=v.confirmation,close=()=>{v.confirmation=undefined;p.changed();},title={save:'保存此提醒？',delete:'删除此提醒？',stopActive:'停止当前设备提醒？'}[kind],ok=button('确定','',()=>{v.confirmation=undefined;if(blocked)return;const update:ReminderUpdate=kind==='stopActive'?{operation:'stopActive'}:kind==='delete'?{operation:'delete',key:v.key!}:{operation:'save',key:v.key??null,draft:structuredClone(v.draft!)};void p.save(update,v.revision).then(saved=>{if(saved&&kind!=='stopActive')p.navigate({page:'list'});});p.changed();});ok.disabled=blocked;page.append(dialog(title,[],[button('取消','',close),ok],close));}
 
 if(s.pending&&s.opening.showing)page.append(element('div','dispenser-pending',deviceLoading('提醒设置')));return deviceSurfaces(stage);
}
function dialog(label:string,content:HTMLElement[],actions:HTMLButtonElement[],close:()=>void,hideTitle=false):HTMLElement {
 return dialogPanel({backdropClass:'reminder-dialog-backdrop',className:'reminder-dialog',label,content,actions,close,hideTitle});
}
