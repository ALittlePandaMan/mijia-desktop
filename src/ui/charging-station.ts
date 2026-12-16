import {chargingStationPower} from '../energy';
import type {Device,DevicePanel} from '../types';
import {cardStack,controlRegion,detailPage} from '../ui-kit/layout/detail';
import {readingCard} from '../ui-kit/layout/readings';
import {deviceArtwork} from './device-artwork';
import {deviceDetailHeader} from './device-loading';
import {element} from './dom';
import {productHeader} from './product-header';
import './category-page.css';
import './charging-station.css';

export function isChargingStation(device:Device,panel?:DevicePanel) {
  const spec=panel?.specType??device.specType;
  return device.model==='njcuk.enstor.ap01' && (!panel || (panel.did===device.did && panel.model===device.model))
    && /^urn:miot-spec-v2:device:electric-power:0000A0BA:njcuk-ap01:[123]$/.test(spec??'');
}

function powerCard(label:string,watts:number|null,className:string) {
  const {root}=readingCard({label,value:watts,unit:'W'});
  root.classList.add(className);
  return root;
}

export function chargingStationPage(device:Device,panel:DevicePanel|undefined,back:()=>void) {
  const product=productHeader(deviceArtwork(device,'',3,true),device.name,'category-product');
  // 4:4,7,9,11 are opaque port-info words. Only 4:16 is a documented watt value.
  const grid=cardStack('charging-ports',
    powerCard('总功率',chargingStationPower(device,panel),'charging-total'),
    ...['C1','C2','C3','A'].map(name=>powerCard(name,null,'charging-port')));
  const page=detailPage('page-charging-station',deviceDetailHeader('',back,'返回家庭'),controlRegion(product,grid));
  page.setAttribute('aria-label',device.name);
  return element('div','device-stage',page);
}
