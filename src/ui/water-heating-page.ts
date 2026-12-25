import {adjustableWaterTemperature,waterHeatingBindings,type WaterHeatingCategory} from '../water-heating';
import {applianceModeLabel} from '../cooking';
import {waterHeatingFrame} from './bathroom-page';
import {numericValue} from '../panel-layout';
import {formatDisplayNumber,missingReadingText} from '../logic';
import type {ControlNode} from './controls';
import {button} from './dom';
import {dialogPanel} from '../ui-kit/overlays/modal';
import {actionFooter,footerButton} from './action-footer';
import type {Action,Device,DevicePanel,Property,Json} from '../types';

const teaModes:Record<string,string>={'keep warm':'保温',boiled:'烧水','strong tea':'浓茶','light tea':'淡茶',
  'flower tea':'花茶','black tea':'红茶','green tea':'绿茶','dark tea':'黑茶','dried tangerine peel':'陈皮','mix milk':'冲奶'};

export function waterHeatingPage(p:{device:Device;panel?:DevicePanel;category:WaterHeatingCategory;
  heat?:(action:Action,inputs:Json[],water:number)=>void;cancel?:(action:Action)=>void;artwork:()=>HTMLElement;back:()=>void;control:(node:ControlNode)=>HTMLElement}):HTMLElement {
  const {power,target,warm,mode,locked,powerLocked,automatic,cancel,program,lock,status,current,waterMode}=waterHeatingBindings(p.panel,p.category);
  const healthPot=p.category==='health-pot';
  const cards:HTMLElement[]=[];
  if(current)cards.push(p.control({name:'Status',props:{property:current,label:'当前水温',unit:'℃',showReportedSource:true}}));
  if(status?.valueList)cards.push(p.control({name:'Status',props:{property:status,label:'工作状态',showReportedSource:true}}));
  if(lock?.format==='bool')cards.push(p.control({name:'Status',props:{property:lock,label:'童锁',showReportedSource:true}}));
  if(cancel&&p.cancel){
    const stop=button('停止加热','button button-secondary',()=>p.cancel?.(cancel));
    stop.dataset.focusKey='kettle-stop';
    stop.disabled=!p.device.online||!!p.device.sharedReadOnly;
    cards.push(stop);
  }
  if(power)cards.push(p.control({name:'Power',props:{...power,locked:powerLocked,label:'电源',openLabel:'开启',closeLabel:'关闭'}}));
  if(automatic)cards.push(p.control({name:'Power',props:{property:automatic,label:'自动保温',locked}}));
  if(mode)cards.push(p.control({name:'Selector',props:{property:mode,locked,label:waterMode?'水源':'模式',choiceLabel:(description,choice)=>
    p.category==='kettle'?choice?.localizedDescription??({'tap water':'自来水','purified water':'纯净水','cooled boiled water':'凉白开','heat':'加热','keep warm':'保温','custom':'自定义'} as Record<string,string>)[description.toLowerCase()]??description:
    healthPot?applianceModeLabel(description,choice?.localizedDescription)
      :choice?.localizedDescription??teaModes[description.trim().toLowerCase()]??description}}));
  const addTemperature=(property:Property|undefined,label:string)=>{
    if(!property)return;
    const value=p.device.online?numericValue(property):undefined;
    if(p.category==='water-dispenser'||!adjustableWaterTemperature(property)){
      if(!healthPot)cards.push(p.control({name:'Status',props:{label,unit:'℃',displayValue:value===undefined?missingReadingText:formatDisplayNumber(value)}}));
    }else if(healthPot&&property.valueList){
      if(property.valueList.length>1)cards.push(p.control({name:'Slider',props:{property,label,locked,unit:'℃',discrete:true,
        choiceLabel:description=>`${property.valueList!.find(v=>v.description===description)?.value??''}℃`}}));
    }else if(property.valueList)cards.push(p.control({name:'Selector',props:{property,label,locked,
      choiceLabel:description=>`${property.valueList!.find(v=>v.description===description)?.value??''}℃`}}));
    else cards.push(p.control({name:'Slider',props:{property,label,locked,unit:'℃',style:'temperature'}}));
  };
  addTemperature(target,p.category==='teabar'?'沸点设置':'目标温度');
  addTemperature(warm,'保温温度');
  const root=waterHeatingFrame({...p,artworkOnly:p.category==='kettle'},p.category,cards);
  const page=root.querySelector<HTMLElement>('.device-page');
  if(page&&program&&p.heat&&p.device.online&&!p.device.sharedReadOnly){
    const start=footerButton('开始加热',()=>{
      if(!page.isConnected||page.querySelector('.ui-modal'))return;
      const close=()=>dialog.remove();
      const submit=footerButton('开始加热',()=>{
        if(!dialog.isConnected)return;
        close();p.heat?.(program.action,program.inputs,program.water);
      },'primary');
      const dialog=dialogPanel({backdropClass:'sterilization-confirm-backdrop',className:'sterilization-confirm',
        label:program.label+'，请确认已加水',actions:[footerButton('取消',close),submit],close});
      page.append(dialog);
    },'primary');
    start.dataset.focusKey='kettle-heat';
    page.append(actionFooter('',start));
  }
  return root;
}
