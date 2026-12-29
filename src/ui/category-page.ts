import './category-page.css';
import {meterField} from '../energy';
import {desktopHiddenProperty,desktopScheduleField,desktopHiddenPropertyKeys} from '../daily-scope';
import {standardControl,standardShortcut,shortcutCard} from './standard-controls';
import {cardStack,controlRegion} from '../ui-kit/layout/detail';
import { capabilityActionBinding, capabilityBinding, resolveDeviceCapabilities, type CapabilityProperty } from '../device-capabilities';
import { propertyReading } from '../panel-layout';
import {deviceServiceLabel} from '../device-labels';
import {sensorReadingVisible} from '../sensor-presentation';
import type { Action, Device, DevicePanel, Json, Property } from '../types';
import { type ControlEnvironment } from './controls';
import { element } from './dom';

export interface CategoryPageProps {
  device: Device; panel: DevicePanel; busy: boolean; cached?: boolean;
  artwork?: () => HTMLElement;
  write: (property: Property, value: Json) => void;
  error: (error: unknown) => void;
  action?: (action: Action) => void;
  interactionEnded?: () => void;
}
function labelFor(panel: DevicePanel, binding: CapabilityProperty, bindings: CapabilityProperty[]): string {
  if(binding.role==='indicator-light.on'&&bindings.filter(item=>item.role===binding.role).length===1)return '指示灯';
  if (bindings.filter(item => item.label === binding.label).length <= 1) return binding.label;
  const service = panel.services.find(service => service.siid === binding.siid && service.name === binding.service);
  // Service description is published metadata, not an assumed channel order.
  const siblings=panel.services.filter(s=>s.name===binding.service),prefix=service?deviceServiceLabel(service):'设备功能';
  const samePrefix=siblings.filter(s=>deviceServiceLabel(s)===prefix);
  return `${prefix}${samePrefix.length>1&&!/\d$/.test(prefix)?samePrefix.findIndex(s=>s.siid===binding.siid)+1:''} · ${binding.label}`;
}

type ControlSection = 'power' | 'motion' | 'adjustment' | 'readings' | 'actions';
function sectionFor(binding: CapabilityProperty): ControlSection {
  if (binding.kind === 'reading') return 'readings';
  if (binding.kind === 'power' || binding.kind === 'toggle') return 'power';
  if (binding.kind === 'command' || binding.name === 'motor-control' || binding.name === 'target-position') return 'motion';
  return 'adjustment';
}

/** Shared daily page for published standard capabilities. Exact vendor pages
 * remain the caller's first choice; private commands never enter this renderer. */
export function renderCategoryPage(p: CategoryPageProps): HTMLElement {
  const capabilities = resolveDeviceCapabilities(p.panel);
  const view = controlRegion();
  view.classList.add('category-page-content');
  view.dataset.category = capabilities.category ?? 'unknown';
  view.dataset.family=capabilities.family;
  view.dataset.readOnly=String(capabilities.readOnly);
  view.dataset.referenceKind = 'standard-capability';
  view.dataset.capabilityVersion = String(capabilities.version);
  const env: ControlEnvironment = { device: p.device, busy: p.busy || !!p.cached,
    write: p.write, error: p.error, interactionEnded: p.interactionEnded };
  if (p.artwork) {
    const hero = element('div', 'category-product', p.artwork());
    hero.append(element('h1', '', p.device.name)); view.append(hero);
  }
  if(p.panel.did!==p.device.did||p.panel.model!==p.device.model||p.panel.unsupportedReason)return view;
  const controls = cardStack('category-controls');
  const sections = new Map<ControlSection,HTMLElement>();
  const append = (part: ControlSection, node: HTMLElement) => {
    let section = sections.get(part);
    if (!section) {
      section=cardStack('category-section');
      section.dataset.controlSection=part;
      sections.set(part, section);
    }
    section.append(node);
  };
  const bindings = capabilities.properties;
  const hidden=desktopHiddenPropertyKeys(p.panel);
  for (const binding of bindings) {
    if(hidden.has(`${binding.siid}.${binding.piid}`))continue;
    if(desktopHiddenProperty(capabilities.category,binding.name))continue;
    if(desktopScheduleField(binding.service,binding.name)||!sensorReadingVisible(capabilities.category,binding.service,binding.name))continue;
    if(capabilities.category==='temperature-humidity-sensor'&&binding.service==='battery')continue;
    const property = capabilityBinding(p.panel, binding);
    if (!property) continue;
    if (binding.kind === 'reading' && meterField(p.panel,property)) continue;
    const label=labelFor(p.panel,binding,bindings);
    const node=standardControl({panel:p.panel,service:binding.service,property,label,kind:binding.kind,
      primaryPower:label===binding.label},env);
    if(!node)continue;
    node.dataset.capabilityRole=binding.role;
    append(sectionFor(binding),node);
  }
  if(p.action){
    const buttons:HTMLElement[]=[];
    for(const binding of capabilities.actions){
      if(desktopScheduleField(binding.service,binding.name))continue;
      const bound=capabilityActionBinding(p.panel,binding);
      if(!bound)continue;
      const button=standardShortcut(bound.service,bound.action,binding.label,env,p.action);
      if(button)buttons.push(button);
    }
    if(buttons.length)append('actions',shortcutCard(buttons));
  }
  const readingsFirst = capabilities.readOnly || ['sensor','security','health'].includes(capabilities.family);
  const order: ControlSection[] = readingsFirst
    ? ['readings','power','motion','adjustment','actions']
    : ['power','motion','adjustment','readings','actions'];
  for (const part of order) { const section = sections.get(part); if (section) controls.append(section); }
  view.append(controls);
  const privateFeatures=capabilities.privateFeatures.filter(feature=>!desktopScheduleField('',feature.feature));
  if (privateFeatures.length) {
    const notes = element('div', 'category-private-notes');
    for (const feature of privateFeatures) notes.append(element('p', '', feature.reason));
    view.append(notes);
  }
  const latest = bindings.flatMap(binding => {
    const property = capabilityBinding(p.panel, binding); return property && propertyReading(property).source !== 'missing' ? [binding] : [];
  });
  view.dataset.readableCapabilities = String(bindings.length); view.dataset.populatedCapabilities = String(latest.length);
  return view;
}
