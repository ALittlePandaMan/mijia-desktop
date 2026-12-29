export type IconName = 'speaker:play' | 'speaker:pause' | 'speaker:previous' | 'speaker:next' | 'swing-horizontal' | 'swing-vertical' | 'fan-low' | 'fan-medium' | 'fan-high' | 'music' | 'previous' | 'next' | 'microphone' | 'video' | 'volume' | 'volume-off' | 'fullscreen' | 'ptz' | 'play' | 'eye' | 'records' | 'edit' | 'menu' | 'home' | 'grid' | 'room' | 'refresh' | 'search' | 'chevron' | 'close' | 'logout' | 'link' | 'github' | 'settings' | 'device' | 'light' | 'plug' | 'climate' | 'camera' | 'curtain' | 'info' | 'check' | 'arrow' | 'shield' | 'phone' | 'warning' | 'power' | 'back' | 'more' | 'clock' | 'wind' | 'leaf' | 'moon' | 'pause' | 'curtain-open' | 'curtain-close' | 'snowflake' | 'sun' | 'fan' | 'droplet' | 'plus' | 'minus' | 'light-all-on' | 'light-all-off' | 'trash' | 'select-all'
  | `bath:${'warm_wind_low_gear' | 'warm_wind_high_gear' | 'bhf_switch'}:${'on' | 'off'}`
  | `ceiling:${'light' | 'fan'}:${'normal' | 'selected'}`
  | keyof typeof televisionInputPaths
  | keyof typeof ceilingModePaths
  | keyof typeof peripheralPaths;
import {officialIconAssets} from './mijia-icon-assets';
import roundedCheck from './assets/rounded-check.svg?url';
import githubMark from './assets/brand/github-mark.svg?url&no-inline';
import settingsGear from './assets/brand/settings-gear.svg?url&no-inline';
type IconArtwork = Omit<(typeof officialIconAssets)[string], 'member' | 'size'> & {size?: number[]};
let maskSerial=0;
/** Display original static vendor imagery; never run vendor plugin JavaScript. */
export function officialIcon(name:string,className=''):SVGSVGElement {
 const asset=officialIconAssets[name];if(!asset)throw new Error('Unmapped official icon: '+name);
 return artworkIcon(asset,name,className);
}

function artworkIcon(asset:IconArtwork,name:string,className:string):SVGSVGElement {
 // Reuse the rounded tick from the existing home-selection artwork, without
 // its circle. Each caller keeps its own foreground, background and state.
 const check=name==='check'||name==='camera:selected';
 const ns='http://www.w3.org/2000/svg',node=document.createElementNS(ns,'svg'),[w,h]=check?[24,24]:asset.size??[24,24];
 node.setAttribute('viewBox',check?'0 0 24 24':asset.viewBox?.join(' ')??`0 0 ${w} ${h}`);node.setAttribute('aria-hidden','true');node.setAttribute('class',`icon ${className}`);node.dataset.iconSource=check?'shared-rounded-check':asset.captureDerived?'mijia-original-capture':'mijia-original';if(!check)node.dataset.iconAsset=asset.sha256;node.dataset.iconName=name;
 const image=document.createElementNS(ns,'image');image.setAttribute('href',check?roundedCheck:asset.url);image.setAttribute('width',String(w));image.setAttribute('height',String(h));image.setAttribute('preserveAspectRatio','xMidYMid meet');
 if(asset.literal&&!check)node.append(image);else {const defs=document.createElementNS(ns,'defs'),mask=document.createElementNS(ns,'mask'),id=`mijia-icon-${++maskSerial}`;mask.id=id;mask.setAttribute('maskUnits','userSpaceOnUse');mask.setAttribute('x','0');mask.setAttribute('y','0');mask.setAttribute('width',String(w));mask.setAttribute('height',String(h));mask.style.maskType='alpha';mask.append(image);defs.append(mask);const color=document.createElementNS(ns,'rect');color.setAttribute('width',String(w));color.setAttribute('height',String(h));color.setAttribute('fill','currentColor');color.setAttribute('mask',`url(#${id})`);node.append(defs,color);}
 if(asset.rotate&&!check){const g=document.createElementNS(ns,'g');g.setAttribute('transform',`rotate(${asset.rotate} ${w/2} ${h/2})`);while(node.firstChild)g.append(node.firstChild);node.append(g);}
 return node;
}
const televisionInputPaths = {
  'tv-analog': 'M5 8h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2ZM8 4l4 4 4-4',
  'tv-digital': 'M5 4h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2ZM9 21h6m-3-3v3M10 8v1h-1V8zm5 0v1h-1V8zm-5 5v1h-1v-1zm5 0v1h-1v-1z',
  'tv-av': 'M8 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Zm7 0a3 3 0 1 1-6 0 3 3 0 0 1 6 0Zm7 0a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM5 12h.01M12 12h.01M19 12h.01',
  'tv-hdmi': 'M3 8h18v5.5L17.5 17h-11L3 13.5V8Zm4.5 3v2m3-2v2m3-2v2m3-2v2',
  'tv-input': 'M11 5h8a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-8m-8-7h12m-4-4 4 4-4 4',
} as const;

const ceilingModePaths = {
  'ceiling-wind-low': 'M4 11h8a2.5 2.5 0 1 0-2.5-2.5M3 17h14a3 3 0 1 0-3-3',
  'ceiling-wind-high': 'M4 8h9a2.5 2.5 0 1 0-2.5-2.5M3 13h15a3 3 0 1 0-3-3M5 18h8a2.5 2.5 0 1 1-2.5 2.5',
  'ceiling-swing': 'M5 13V5h8m4 0 2.5 2.5L22 5M19.5 7.5A12 12 0 0 1 8 19m0-3-3 3 3 3',
} as const;

const peripheralPaths = {
  'charging-station':'M5 14V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v9M13 5.5l-3 3.4h4l-3 3M4 14h16a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2ZM5 17.5h1.5m2.5 0h1.5m2.5 0h1.5m2.5 0H19',
  waves:'M2 6q2.5 2.5 5 0t5 0 5 0 5 0M2 12q2.5 2.5 5 0t5 0 5 0 5 0M2 18q2.5 2.5 5 0t5 0 5 0 5 0',
  'rotate-cw':'M21 4v5h-5m5 0a9 9 0 1 0 .3 5',
  'circle-off':'M2 2l20 20M9.5 3.4a9 9 0 0 1 11.1 11.1M5.6 5.6a9 9 0 0 0 12.8 12.8',
  thermometer:'M14 14.7V5a2 2 0 0 0-4 0v9.7a4 4 0 1 0 4 0ZM12 18h.01',
  gauge:'M4 19a9 9 0 1 1 16 0m-8-3 4-5',
  bolt:'M13 2 4 14h7l-1 8 10-12h-7l1-8Z',
  sliders:'M4 6h5m4 0h7M4 12h10m4 0h2M4 18h2m4 0h10M9 3v6m5 0v6M6 15v6',
  'color-circle':'M12 3a9 9 0 1 0 .01 0',
  palette:'M12 3a9 9 0 0 0 0 18h1a2 2 0 0 0 1.2-3.6 1 1 0 0 1 .6-1.8H17a4 4 0 0 0 4-4c0-4.6-4-8.6-9-8.6ZM7 10h.01M10 7h.01M15 7h.01M18 10h.01',
  sparkles:'M12 2 9.5 9.5 2 12l7.5 2.5L12 22l2.5-7.5L22 12l-7.5-2.5L12 2ZM19 2v4m-2-2h4M5 18v4m-2-2h4',
} as const;

const productOutlinePaths = {
 fan:'M12 10c-1-3 1-6 4-7-6-3-10 2-8 8-2 1-4 0-6-2-1 7 4 10 10 6 2 1 2 4 1 7 6-2 7-8 1-12 1-2 4-3 7-2-3-6-8-6-10 2Zm3 2a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z',
 moon:'M20.5 14a8.7 8.7 0 0 1-10.6-10.6A9 9 0 1 0 20.5 14Z',
 wind:'M2 8h10a2.5 2.5 0 1 0-2.5-2.5M2 12h16a3 3 0 1 0-3-3M3 16h10a2.5 2.5 0 1 1-2.5 2.5',
 clock:'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM12 6v6l4 2',
} as const;

export function productIcon(name:IconName):SVGSVGElement{
 const path=(productOutlinePaths as Partial<Record<IconName,string>>)[name];
 return path?lineIcon(name,path,'peripheral-control'):icon(name);
}

const octicons={
 github:{url:githubMark,sha256:'0b28b57d6003bde6ff4e6bdc3cb13a62f111400fd69869dad6c10511272ab0c5'},
 settings:{url:settingsGear,sha256:'f25378e59fd21d6f0bef66fc452828ef73aecc2794c17feb2cb999dc7095dcaa'},
};

export function hasIcon(name:string):name is IconName{
 return name==='github'||name==='settings'||name in peripheralPaths||name in ceilingModePaths||name in televisionInputPaths||name in officialIconAssets;
}

export function resolveShortcutIconName(name:string|undefined):IconName{
 return name&&hasIcon(name)?name:'power';
}

export function icon(name:IconName,className=''):SVGSVGElement{
 if(name==='github'||name==='settings'){
  const mark=artworkIcon({...octicons[name],size:[16,16]},name,className);
  mark.dataset.iconSource='github-octicons';
  return mark;
 }
 const peripheralPath=(peripheralPaths as Partial<Record<IconName,string>>)[name];
 if(peripheralPath)return lineIcon(name,peripheralPath,'peripheral-control',className);
 const ceilingPath=(ceilingModePaths as Partial<Record<IconName,string>>)[name];
 const pathData=ceilingPath??(televisionInputPaths as Partial<Record<IconName,string>>)[name];
 if(!pathData)return officialIcon(name,className);
 return lineIcon(name,pathData,ceilingPath?'ceiling-fan-mode':'television-input',className);
}

function lineIcon(name:string,pathData:string,source:string,className=''):SVGSVGElement{
 const ns='http://www.w3.org/2000/svg',node=document.createElementNS(ns,'svg'),path=document.createElementNS(ns,'path');
 node.setAttribute('viewBox','0 0 24 24');
 node.setAttribute('aria-hidden','true');
 node.setAttribute('class',`icon ${className}`);
 node.setAttribute('fill','none');
 node.setAttribute('stroke','currentColor');
 node.setAttribute('stroke-width','1.7');
 node.setAttribute('stroke-linecap','round');
 node.setAttribute('stroke-linejoin','round');
 node.dataset.iconName=name;
 node.dataset.iconSource=source;
 path.setAttribute('d',pathData);
 node.append(path);
 return node;
}

const chevronDirectionPaths={
 left:'M14.5 6.5 9 12l5.5 5.5',
 right:'M9.5 6.5 15 12l-5.5 5.5',
 down:'M6.5 9.5 12 15l5.5-5.5',
 up:'M6.5 14.5 12 9l5.5 5.5',
} as const;

export function chevronIcon(direction:keyof typeof chevronDirectionPaths,className=''):SVGSVGElement{
 const node=lineIcon(`chevron-${direction}`,chevronDirectionPaths[direction],'shared-chevron',className);
 node.setAttribute('stroke-width','2.1');
 return node;
}

export function numberedModeIcon(number:number,kind:'timer'|'memory'):SVGSVGElement{
 const path=kind==='timer'?'M12 3.5a8.5 8.5 0 1 0 .01 0M10 1.5h4m5 4L21 4':'M6 3h12a2 2 0 0 1 2 2v14l-8-4-8 4V5a2 2 0 0 1 2-2Z';
 const node=lineIcon(`${kind}-${number}`,path,'mode-number');
 const label=document.createElementNS('http://www.w3.org/2000/svg','text');
 label.setAttribute('x','12');label.setAttribute('y',kind==='timer'?'15':'13');
 label.setAttribute('text-anchor','middle');label.setAttribute('font-size','8');
 label.setAttribute('font-weight','600');label.setAttribute('stroke','none');label.setAttribute('fill','currentColor');
 label.textContent=String(number);node.append(label);return node;
}

/** Extract the white symbol from a colored badge so the mode button owns both colors. */
export function badgeGlyphIcon(asset:IconArtwork,name:string,channel:'red'|'blue',background:number,className:string):SVGSVGElement {
  const svg=artworkIcon({...asset,literal:true},name,className);
  const source=svg.querySelector('image')!;
  const width=source.getAttribute('width')!, height=source.getAttribute('height')!;
  const ns='http://www.w3.org/2000/svg', id='badge-glyph-'+ ++maskSerial;
  const defs=document.createElementNS(ns,'defs'), filter=document.createElementNS(ns,'filter');
  const matrix=document.createElementNS(ns,'feColorMatrix'), clip=document.createElementNS(ns,'feComposite');
  filter.id=id+'-filter';
  filter.setAttribute('color-interpolation-filters','sRGB');
  // Map the badge channel to zero and white to full opacity, preserving antialiasing.
  const scale=255/(255-background);
  const channels=channel==='red'?`${scale} 0 0`:`0 0 ${scale}`;
  matrix.setAttribute('values',`0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  ${channels} 0 ${-background/(255-background)}`);
  clip.setAttribute('in2','SourceAlpha');
  clip.setAttribute('operator','in');
  filter.append(matrix,clip);
  const mask=document.createElementNS(ns,'mask');
  mask.id=id;
  mask.setAttribute('maskUnits','userSpaceOnUse');
  mask.style.maskType='alpha';
  mask.setAttribute('x','0');
  mask.setAttribute('y','0');
  mask.setAttribute('width',width);
  mask.setAttribute('height',height);
  source.setAttribute('filter',`url(#${filter.id})`);
  mask.append(source);
  const glyph=document.createElementNS(ns,'rect');
  glyph.setAttribute('width',width);
  glyph.setAttribute('height',height);
  glyph.setAttribute('fill','currentColor');
  glyph.setAttribute('mask',`url(#${id})`);
  defs.append(filter,mask);
  svg.append(defs,glyph);
  return svg;
}

export function bathModeIcon(name:string,selected:boolean):SVGSVGElement {
  const active='bath:'+name+':on';
  const asset=officialIconAssets[active];
  if(!asset)throw new Error('Unmapped official icon: '+active);
  return badgeGlyphIcon(asset,selected?active:'bath:'+name+':off','blue',15,'bath-mode-icon');
}

export function deviceIcon(model: string): IconName {
  if (model === 'njcuk.enstor.ap01') return 'charging-station';
  if (/light|lamp|bulb/.test(model)) return 'light';
  if (/plug|outlet|switch/.test(model)) return 'plug';
  if (/air|humid|heater|fan|thermostat/.test(model)) return 'climate';
  if (/camera|chuangmi\.camera/.test(model)) return 'camera';
  if (/curtain/.test(model)) return 'curtain';
  return 'device';
}
