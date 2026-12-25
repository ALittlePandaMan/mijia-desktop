import type { Action, DevicePanel, Property, Service } from '../types';
import { customIconUrl, propertyShapeReason, resolveComponentProperty, type ComponentNode, type PanelDocument } from '../ui-schema';
import type {ControlEnvironment} from './controls';
import {element} from './dom';
import {devicePropertyLabel,deviceServiceLabel} from '../device-labels';
import {dailyActionLabel,dailyPanel,genericFallbackActionLabel,genericFallbackPanel} from '../daily-scope';
import {resolveDeviceCapabilities} from '../device-capabilities';
import {cardStack} from '../ui-kit/layout/detail';
import {standardControl,standardShortcut,shortcutCard} from './standard-controls';

export interface SchemaRendererEnvironment extends ControlEnvironment {
  panel: DevicePanel;
  /** Render a supported shortcut; actions with inputs belong to dedicated device pages. */
  action?: (action: Action) => void;
  /** Existing explicit property input/confirmation view, e.g. write-only values. */
  propertyEditor?: (property: Property, service: Service, label: string) => HTMLElement;
  /** Dedicated visual integrations are registered locally, never by cloud script. */
  adapters?: Readonly<Record<string, (node: ComponentNode) => HTMLElement | undefined>>;
  /** When true, validates against the Tier-4 safe generic MIoT fallback scope. */
  genericFallback?: boolean;
}

export function renderPanelDocument(document:PanelDocument,env:SchemaRendererEnvironment):HTMLElement {
  const view=cardStack('schema-panel');
  view.dataset.schemaSource=document.source;
  if(env.genericFallback)view.dataset.genericFallback='true';
  const {panel,device}=env;
  if(document.did!==device.did||document.model!==device.model||panel.did!==document.did||
     panel.model!==document.model||panel.unsupportedReason)return view;

  // Recheck the live descriptor and the active scope even for cached layouts.
  // Address uniqueness is checked before filtering away unsupported services.
  const allowed=env.genericFallback?genericFallbackPanel(panel):dailyPanel(panel);
  const capabilities=resolveDeviceCapabilities(panel);
  const seen=new Set<string>();
  function renderItems(parent:HTMLElement,items:ComponentNode[]){
    let shortcuts:HTMLElement[]=[];
    const flush=()=>{if(shortcuts.length)parent.append(shortcutCard(shortcuts));shortcuts=[];};
    for(const node of items){
      if(node.name==='Action'){
        const {siid,aiid}=node.props;
        const key='action:'+siid+'.'+aiid;
        const owners=panel.services.filter(service=>service.siid===siid);
        if(!env.action||owners.length!==1||seen.has(key)||
          !allowed.services.some(s=>s.siid===siid&&s.actions.some(a=>a.aiid===aiid)))continue;
        const service=owners[0],action=service.actions.find(a=>a.aiid===aiid);
        const label=action&&(env.genericFallback
          ?genericFallbackActionLabel(panel,service,action)
          :dailyActionLabel(capabilities.category??undefined,service,action));
        const button=action&&label&&standardShortcut(service,action,label,env,env.action,!!env.genericFallback);
        if(button){seen.add(key);shortcuts.push(button);}
        continue;
      }
      flush();
      if(node.name==='Container'){
        const section=cardStack('service-section');
        renderItems(section,node.items);
        if(!section.childElementCount)continue;
        if(node.props.label){
          const service=panel.services.find(s=>node.key==='service:'+s.siid);
          const title=/[\u3400-\u9fff]/.test(node.props.label)?node.props.label:service?deviceServiceLabel(service):'设备功能';
          section.prepend(element('h3','device-section-title',title));
        }
        parent.append(section);
        continue;
      }
      if(node.name==='Adapter'){
        const item=env.adapters?.[node.props.adapter]?.(node);
        if(item)parent.append(item);
        continue;
      }
      const current=resolveComponentProperty(panel,node.props.binding);
      const allowedProperty=resolveComponentProperty(allowed,node.props.binding);
      if(!current||!allowedProperty)continue;
      const {siid,piid}=current,key=siid+'.'+piid;
      if(seen.has(key))continue;
      const service=panel.services.find(s=>s.siid===siid)!;
      const binding=capabilities.properties.find(p=>p.siid===siid&&p.piid===piid);
      const label=devicePropertyLabel(current,node.props.label);
      const labels=node.props.choiceLabels;
      const property=labels&&current.valueList?{...current,valueList:current.valueList.map(choice=>({
        ...choice,localizedDescription:labels.find(item=>item.value===choice.value)?.label??choice.localizedDescription
      }))}:current;
      const passive=node.name==='Status'||binding?.kind==='reading'||!allowedProperty.access.includes('write')||!!propertyShapeReason(property);
      let item:HTMLElement|undefined;
      if(!passive&&node.name==='PropertyEditor'){
        // Motion commands use the original wire choices, feedback and interlocks.
        if(binding?.kind==='command'){
          item=standardControl({panel,service:service.name,property:current,label,kind:'command'},env);
        }else if(!property.access.includes('read')||!(property.format==='bool'||property.valueList||property.valueRange)){
          item=env.propertyEditor?.(property,service,label);
        }
      }else{
        const shape=property.format==='bool'?'Power':property.valueRange?'Slider':property.valueList?'Selector':undefined;
        const kind=passive||node.name!==shape?'reading':binding?.kind??(shape==='Power'?
          property.name==='on'?'power':'toggle':shape==='Slider'?'range':'enum');
        if(kind==='command')continue;
        item=standardControl({panel,service:service.name,property,label,kind,
          primaryPower:kind==='power'&&capabilities.properties.filter(p=>p.kind==='power').length<=1},env);
      }
      if(!item)continue;
      const imageUrl=node.name==='Power'&&customIconUrl(node.props.iconUrl);
      const existing=item.querySelector('.native-power > .icon');
      if(imageUrl&&existing){
        const image=element('img','schema-control-icon');
        image.referrerPolicy='no-referrer';image.alt='';
        image.addEventListener('error',()=>image.replaceWith(existing),{once:true});
        existing.replaceWith(image);image.src=imageUrl;
      }
      seen.add(key);
      item.dataset.schemaKey=node.key;
      parent.append(item);
    }
    flush();
  }
  renderItems(view,document.items);
  return view;
}
