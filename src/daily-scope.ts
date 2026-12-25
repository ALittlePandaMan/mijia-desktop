import rules from './device-capability-rules.json';
import type {Action,DevicePanel,Property,Service} from './types';
import {miotCategory} from './panel-layout';
import {hasCapabilityCategory,readOnlyCategory,resolveDeviceCapabilities,speedNames} from './device-capabilities';
import {sensorReadingVisible} from './sensor-presentation';
import {deviceServiceLabel} from './device-labels';

export function desktopScheduleField(service:string,name:string):boolean{return /(?:^|-)(?:timer|delay|countdown|schedule)(?:-|$)/i.test(service)||/(?:^|-)(?:off-delay|on-delay|delay|countdown|timer|schedule)(?:-|$)/i.test(name);}
function lightModeProperty(name:string):boolean{return name==='mode'||name.endsWith('-mode');}
export function desktopHiddenProperty(category:string|null|undefined,name:string):boolean{return category==='outlet'&&['physical-controls-locked','child-lock'].includes(name);}

/** Presentation choices keep the original descriptor available to compound controls. */
export function desktopHiddenPropertyKeys(panel:DevicePanel):ReadonlySet<string>{
  const hidden=new Set<string>(),capabilities=resolveDeviceCapabilities(panel);
  const speeds=[...speedNames,'stepless-fan-level'];
  for(const service of panel.services){
    const hasGear=service.name==='fan'&&capabilities.properties.some(b=>b.siid===service.siid&&b.service==='fan'&&b.kind==='enum'&&speeds.includes(b.name));
    for(const property of service.properties){
      const lighting=service.name==='light'||capabilities.category==='light'&&!['fan','ceiling-fan'].includes(service.name);
      const auxiliary=service.name==='indicator-light'||service.name==='screen'||service.name==='buzzer'||
        property.name==='buzzer'||(service.name==='alarm'&&property.name==='alarm'&&
          ['air-conditioner','air-condition-outlet','air-purifier','humidifier','dehumidifier','fan'].includes(capabilities.category??''));
      const direction=['fan','fan-control','ceiling-fan'].includes(service.name)&&
        /^(?:horizontal|vertical)(?:-swing)?-angle$/.test(property.name);
      if(auxiliary||direction||(hasGear&&speeds.includes(property.name)&&!property.valueList?.length)||(lighting&&lightModeProperty(property.name)))hidden.add(`${property.siid}.${property.piid}`);
    }
  }
  return hidden;
}

/** Product scope, separate from protocol support and write permissions. */

const readings=new Set(['status','fault','temperature','relative-humidity','illumination','battery-level','charging-state','tds-in','tds-out','filter-life-level','filter-used-time','pm2.5-density','pm10-density','co2-density','air-quality','electric-current','voltage','electric-power','power-consumption','weight','bmi','body-fat-rate','water-level','remaining-time','current-position']);
const excludedServices=new Set(['memory-card-management','nas','p2p-stream','camera-ipc-cloud','self-check','user-management','message-router','ble-control','sensor-config','ble-conn','syncinfo','share-cancel']);
const sensorReadings:Record<string,string[]>={
  'occupancy-sensor':['occupancy-status','has-someone-duration','no-one-duration'],
  'magnet-sensor':['contact-state'],
  'gas-sensor':['gas-concentration'],
  'air-fryer':['left-time'],
  'play-control':['playing-state'],
};
const controls:Record<string,string[]>={
  light:['on','brightness','color-temperature','color','rgb','mode'],
  fan:['on','mode','fan-level','speed-level','horizontal-swing','vertical-swing','horizontal-angle','vertical-angle','off-delay-time'],
  'ceiling-fan':['on','mode','fan-level','speed-level','horizontal-swing','vertical-swing','off-delay-time'],
  'air-conditioner':['on','mode','target-temperature','fan-level','vertical-swing','horizontal-swing'],
  'air-purifier':['on','mode','fan-level','favorite-level','child-lock','buzzer'],
  humidifier:['on','mode','target-humidity','fan-level','child-lock'],
  dehumidifier:['on','mode','target-humidity','fan-level','child-lock'],
  ventilator:['on','mode','fan-level'],
  'fresh-air':['on','mode','fan-level'],
  curtain:['motor-control','target-position'],
  vacuum:['on','mode','sweep-mode','suction-state','water-level'],
  television:['on','volume','mute'],
  speaker:['volume','mute'],
  projector:['input-control','volume','mute'],
  'air-fryer':['mode','target-time','target-temperature','auto-keep-warm'],
};
function dailyProperty(category:string|undefined,service:Service,property:Property):boolean {
  if(desktopScheduleField(service.name,property.name))return false;
  if(category==='switch')return service.name==='switch'&&property.name==='on';
  if(excludedServices.has(service.name)||category==='speaker'&&service.name==='clock')return false;
  if(category==='camera')return service.name==='camera-control'&&(property.name==='on'||['status','fault'].includes(property.name)&&property.access.includes('read')&&!property.access.includes('write'))||service.name==='battery'&&property.name==='battery-level';
  if(property.access.includes('read')&&!property.access.includes('write')&&sensorReadings[service.name]?.includes(property.name))return true;
  if(['ceiling-fan','bath-heater'].includes(category??'')&&service.name==='light')return controls.light.includes(property.name);
  if(category==='bath-heater'&&service.name==='ptc-bath-heater')return ['mode','blow','heating','ventilation','heat-level','target-temperature','off-delay','off-delay-time'].includes(property.name);
  if(category==='outlet')return ['outlet','switch'].includes(service.name)&&property.name==='on'||service.name==='physical-controls-locked'&&property.name==='physical-controls-locked'||property.access.includes('read')&&!property.access.includes('write')&&readings.has(property.name);
  if(property.access.includes('read')&&!property.access.includes('write')&&readings.has(property.name))return true;
  if(service.name==='battery')return ['battery-level','charging-state'].includes(property.name);
  if(service.name==='physical-controls-locked')return property.name==='physical-controls-locked';
  return !!category&&!!controls[category]?.includes(property.name)&&[category,'light','fan','speaker'].includes(service.name);
}
function dailyAction(category:string|undefined,service:Service,action:Action):boolean {
  if(action.in.length)return false;
  if(category==='curtain'&&service.name==='curtain')return ['open','close','pause'].includes(action.name);
  if(category==='vacuum'&&['vacuum','battery'].includes(service.name))return ['start-sweep','stop-sweeping','pause-sweeping','start-charge'].includes(action.name);
  if(category==='television'&&service.name==='television')return action.name==='turn-off';
  if(category==='speaker'&&service.name==='play-control')return ['play','pause','next','previous'].includes(action.name);
  if(category==='projector')return service.name==='projector'&&action.name==='turn-off'||service.name==='play-control'&&['play','pause'].includes(action.name);
  if(category==='bath-heater'&&service.name==='ptc-bath-heater')return action.name==='stop-working';
  if(category==='air-fryer'&&service.name==='air-fryer')return ['start-cook','cancel-cooking','pause','resume-cook'].includes(action.name);
  return false;
}
/** User-facing names for the retained parameterless commands; protocol IDs stay intact. */
export function dailyActionLabel(category:string|undefined,service:Service,action:Action):string|undefined {
  if(!dailyAction(category,service,action))return undefined;
  const labels:Record<string,string>={'turn-on':'开机','turn-off':'关机','volume-up':'音量＋','volume-down':'音量－','channel-up':'下一频道','channel-down':'上一频道','mute-on':'静音','mute-off':'取消静音','start-sweep':'开始清扫','stop-sweeping':'停止清扫','pause-sweeping':'暂停清扫','start-charge':'回充','play':'播放','pause':'暂停','next':'下一首','previous':'上一首','open':'打开','close':'关闭','stop-working':'停止','start-cook':'开始烹饪','cancel-cooking':'取消烹饪','resume-cook':'继续烹饪'};
  return labels[action.name];
}

/** Generic details retain transport shortcuts. Device commands use their dedicated controls. */
export function desktopActionShortcut(service:Service,action:Action):boolean {
  return !action.in.length&&!action.unsupportedReason&&(service.name==='play-control'&&['play','pause','next','previous'].includes(action.name)
    ||['television','projector','split-tv'].includes(service.name)&&action.name==='turn-off');
}

const genericHighRiskCategory=/^(?:phone|safe-box)$|(?:^|-)(?:lock|door|garage|gas|alarm|stove|car|safe-box)(?:-|$)/;
const genericReadOnlyHealth=new Set(['sphygmomanometer','thermometer','scale','sleep-monitor','analyzer','watch','bracelet','kitchen-scale']);
const genericExcludedServicePrefix=['ir-','p2p-','camera-ipc-'];
const genericSensitiveProperty=/(?:^|-)(?:mac|ip|ip-address|ssid|wifi|wlan|password|passwd|token|secret|cookie|signature|credential|imei|iccid|sim\d*|uid|did|user-id|account|phone|longitude|latitude|address|location|gps|ota|upgrade|firmware|serial-no|serial-number|debug|log|reset|reboot|factory|unbind|format|calibrate|key-id|encrypt|ble-wifi|dhcp|dns|subnet|gateway-ip|ppp-username|qrcode|stream-address|webrtc|map-ids|map-3d|map-room|map-object|backup-map|voice-url|voice-mdfive|request|response|cmd|common-params|raw-data|anti-lock|child-lock-pwd)(?:-|$)/i;
const genericBlockedAction=/(?:^|-)(?:reset|reboot|restart|unbind|unpair|delete|remove|format|calibrate|upgrade|ota|factory|debug|log|upload|sync|pair|bind|add-user|del-user|unlock|open-door|lock|ble-awake|wake-up|post|emit-virtual|enter-remote|exit-remote|learn|start-p2p|stop-stream)(?:-|$)/i;
const genericReadOnlyModels=new Set(['njcuk.enstor.ap01','fiser.valve.bhq2p','giot.switch.v6oodm']);

function isGenericExcludedService(name:string):boolean {
  return name==='device-information'||rules.excludedServices.includes(name)||
    genericExcludedServicePrefix.some(prefix=>name.startsWith(prefix))||
    ['ble-control','ble-conn','customized-service-for-ble','customized-wifi-lock','lock-history','lock-manage'].includes(name);
}

export function genericFallbackReadOnly(panel:DevicePanel):boolean {
  const capabilities=resolveDeviceCapabilities(panel);
  const category=capabilities.category??miotCategory(panel.specType);
  if(readOnlyCategory(panel.specType)||capabilities.readOnly)return true;
  if(category&&(genericHighRiskCategory.test(category)||genericReadOnlyHealth.has(category)))return true;
  if(['security','sensor'].includes(capabilities.family))return true;
  if(category&&['switch','camera','kettle','washer','air-condition-outlet'].includes(category))return true;
  return genericReadOnlyModels.has(panel.model)||panel.model.includes('.acpartner.');
}

/** Label for safe, verified parameterless MIoT actions in Tier-4 generic fallback. */
export function genericFallbackActionLabel(panel:DevicePanel,service:Service,action:Action):string|undefined {
  if(genericFallbackReadOnly(panel)||action.in.length||action.unsupportedReason)return undefined;
  if(isGenericExcludedService(service.name)||desktopScheduleField(service.name,action.name))return undefined;
  if(genericBlockedAction.test(action.name))return undefined;
  const category=miotCategory(panel.specType);
  const mapped=dailyActionLabel(category,service,action)??(rules.actionLabels as Record<string,string>)[action.name];
  if(mapped)return mapped;
  if(/[\u3400-\u9fff]/.test(action.description))return action.description.trim();
  const clean=action.description?.trim();
  return clean&&clean.length<=32&&!/^\d+$/.test(clean)?clean:undefined;
}

/**
 * Tier-4 generic MIoT fallback panel: dynamically exposes verified readable
 * status properties, bounded controls, and safe parameterless actions from the
 * device's real MIoT Spec when no dedicated or standard category view applies.
 * Preserves high-risk, read-only, switch, camera, schedule, and privacy guards.
 */
export function genericFallbackPanel(panel:DevicePanel):DevicePanel {
  const category=miotCategory(panel.specType);
  const readOnly=genericFallbackReadOnly(panel);
  const hidden=desktopHiddenPropertyKeys(panel);
  return {
    ...panel,
    services: panel.services
      .filter(service=>!isGenericExcludedService(service.name))
      .map(service=>({
        ...service,
        description: deviceServiceLabel(service),
        properties: service.properties
          .filter(property=>{
            if(property.unsupportedReason)return false;
            if(hidden.has(`${property.siid}.${property.piid}`))return false;
            if(desktopHiddenProperty(category,property.name)||desktopScheduleField(service.name,property.name))return false;
            if(genericSensitiveProperty.test(property.name))return false;
            const readable=property.access.includes('read');
            const writable=property.access.includes('write');
            if(!readable&&!writable)return false;
            if(readOnly)return readable;
            // Write-only properties in generic fallback require bounded bool/enum/range shape.
            if(!readable){
              return property.format==='bool'||!!property.valueList?.length||!!property.valueRange;
            }
            return true;
          })
          .map(property=>readOnly&&property.access.includes('write')
            ?{...property,access:property.access.filter(access=>access!=='write')}
            :property),
        actions: readOnly
          ? []
          : service.actions
              .filter(action=>!!genericFallbackActionLabel(panel,service,action))
              .map(action=>({...action,description:genericFallbackActionLabel(panel,service,action)??action.description})),
      }))
      .filter(service=>service.properties.length||service.actions.length),
  };
}

export function dailyPanel(panel:DevicePanel):DevicePanel {
  const category=miotCategory(panel.specType);
  const capabilities=resolveDeviceCapabilities(panel);
  const known=hasCapabilityCategory(capabilities.category);
  const allowedProperties=new Set(capabilities.properties.map(property=>`${property.siid}.${property.piid}`));
  const allowedActions=new Set(capabilities.actions.map(action=>`${action.siid}.${action.aiid}`));
  const hidden=desktopHiddenPropertyKeys(panel);
  return {...panel,services:panel.services.map(service=>({...service,
    description:service.name==='ir-tv-control'?'电视遥控':service.name==='ir-stb-control'?'机顶盒遥控':deviceServiceLabel(service),
    properties:service.properties.filter(property=>!hidden.has(`${property.siid}.${property.piid}`)&&!desktopHiddenProperty(category,property.name)&&!desktopScheduleField(service.name,property.name)&&sensorReadingVisible(category,service.name,property.name)&&(known?allowedProperties.has(`${property.siid}.${property.piid}`):dailyProperty(category,service,property))),
    actions:service.actions.filter(action=>!desktopScheduleField(service.name,action.name)&&(known?allowedActions.has(`${action.siid}.${action.aiid}`):dailyAction(category,service,action))).map(action=>({...action,description:dailyActionLabel(category,service,action)??action.description})),
  })).filter(service=>service.properties.length||service.actions.length)};
}
