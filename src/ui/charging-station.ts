import {button,element} from './dom';
import type {Device,DevicePanel} from '../types';
import {missingReadingText} from '../logic';
import './charging-station.css';

export function isChargingStation(device:Device,panel?:DevicePanel) {
  const spec=panel?.specType??device.specType;
  return device.model==='njcuk.enstor.ap01' && (!panel || (panel.did===device.did && panel.model===device.model))
    && /^urn:miot-spec-v2:device:electric-power:0000A0BA:njcuk-ap01:[123]$/.test(spec??'');
}

export function chargingStationPage(device:Device,back:()=>void) {
  const exit=button('','page-icon-button',back,'back');
  exit.setAttribute('aria-label','返回家庭');
  const grid=element('div','device-card-stack charging-ports');
  // 4:4,7,9,11 are opaque port-info words. Only 4:16 is a documented watt value.
  for(const name of ['C1','C2','C3','A']){
    const icon=element('span','charging-port-icon');
    icon.setAttribute('aria-hidden','true');
    const card=element('section','native-card charging-port',
      element('h3','',icon,name),element('div','',missingReadingText,element('span','reading-unit','W')));
    grid.append(card);
  }
  const page=element('section','device-page page-charging-station',
    element('header','device-page-header',exit,element('div','device-page-title',element('h2','',device.name))),
    element('div','device-page-scroll device-controls-region',grid));
  return element('div','device-stage',page);
}
