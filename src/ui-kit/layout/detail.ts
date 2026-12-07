import {element,type Child} from '../dom';

export function detailHeader(leading: HTMLElement, name: string): HTMLElement {
  return element('header', 'device-page-header', leading, element('div', 'device-page-title', element('h2', '', name)));
}

export function detailPage(className: string, header: HTMLElement | null, ...body: Child[]): HTMLElement {
  return element('section', `device-page ${className}`.trim(), header, element('div', 'device-page-scroll', ...body));
}

export function cardStack(className = '', ...children: Child[]): HTMLElement {
  return element('div', `device-card-stack ${className}`.trim(), ...children);
}

export function controlRegion(...children: Child[]): HTMLElement {
  return element('div', 'device-controls-region', ...children);
}

export function groupedHeaderMetric(label: string, value: string, caption: Child, separator?: Node): HTMLElement {
  const reading=element('span', 'product-stat', separator, caption, element('strong', '', value));
  reading.setAttribute('aria-label', `${label} ${value}`);
  return reading;
}

export function settingRow(label: string, option: HTMLElement, className = ''): HTMLElement {
  return element('div', `device-setting-row ${className}`.trim(), element('span', '', label), option);
}
