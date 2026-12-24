"use client";
import {useCallback,useEffect,useRef,useState} from 'react';
import DemoFrame,{type DemoMode} from './demo-frame';
import {useScrollReveal} from './use-scroll-reveal';
import SiteHeader, {guideHref, type SiteLocale} from './site-header';
import Icon, {type Glyph} from './site-icon';
import SiteFooter from './site-footer';
import GithubStats from './github-stats';
import {siteAsset} from './site-path';
import githubStats from '../data/github-stats.json';
import {repository} from './windows-release';

const supportedSystems = (['macOS','Windows','Linux'] as const)
 .filter(name => githubStats.latestRelease?.downloads.some(file => file.platform.startsWith(name.toLowerCase()+'-')))
 .join(' · ');

// Match the desktop caption SVGs; these spans are decorative, with no actions.
function WindowCaptionIcons(){return <span className="window-caption-icons" aria-hidden="true">{(['minimize','maximize','close'] as const).map(kind=><span className="window-caption-icon" key={kind}><svg viewBox="0 0 16 16" data-icon-name={'desktop:'+kind} data-icon-source="desktop-window" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">{kind==='maximize'?<rect x="3.5" y="3.5" width="9" height="9" rx="1"/>:<path d={kind==='minimize'?'M3 8h10':'M3 3l10 10M13 3L3 13'}/>}</svg></span>)}</span>;}

function Preview({instance,mode,locale,onMode}:{instance:'hero'|'showcase';mode:DemoMode;locale:SiteLocale;onMode?:(mode:DemoMode)=>void}){
 const isEn=locale==='en';
 const windowRef=useRef<HTMLDivElement>(null),fullscreenButton=useRef<HTMLButtonElement>(null),currentMode=useRef(mode);
 const [fullscreen,setFullscreen]=useState(false),[canFullscreen,setCanFullscreen]=useState(false);
 currentMode.current=mode;
 const exitFullscreen=useCallback(()=>{
  const node=windowRef.current;
  if(node&&document.fullscreenElement&&node.contains(document.fullscreenElement))return document.exitFullscreen().catch(()=>{});
  return Promise.resolve();
 },[]);
 useEffect(()=>{
  const node=windowRef.current;if(!node)return;
  setCanFullscreen(document.fullscreenEnabled&&typeof node.requestFullscreen==='function');
  let wasFullscreen=false;
  const changed=()=>{
   const active=document.fullscreenElement===node;setFullscreen(active);
   if(wasFullscreen&&!active&&!document.fullscreenElement){
    if(currentMode.current==='monitor')fullscreenButton.current?.focus({preventScroll:true});
    else document.getElementById('tab-devices')?.focus({preventScroll:true});
   }
   wasFullscreen=active;
  };
  document.addEventListener('fullscreenchange',changed);
  return()=>document.removeEventListener('fullscreenchange',changed);
 },[]);
 useEffect(()=>{if(mode!=='monitor')void exitFullscreen();},[mode,exitFullscreen]);
 const toggleFullscreen=async()=>{
  const node=windowRef.current;if(!node)return;
  if(document.fullscreenElement){await exitFullscreen();return;}
  try{await node.requestFullscreen();}catch{node.setAttribute('aria-description',isEn?'Fullscreen is unavailable in this browser':'当前浏览器无法进入全屏');}
 };
 return <div className={'preview-container preview-'+instance}><div ref={windowRef} className={'desktop-window'+(mode==='monitor'?' is-monitor':'')}><div className="titlebar"><span className="titlebar-icon" style={{backgroundImage:`url('${siteAsset('app-icon-blue.svg')}')`}} aria-hidden="true"/><span>{isEn?'Mijia':'米家'}</span>{mode==='monitor'&&<div className="preview-monitor-actions"><button type="button" onClick={()=>{void exitFullscreen();onMode?.('devices');}}>{isEn?'Exit monitor':'退出监控'}</button><button ref={fullscreenButton} type="button" disabled={!canFullscreen} aria-pressed={fullscreen} onClick={()=>{void toggleFullscreen();}}>{fullscreen?(isEn?'Exit full screen':'退出全屏'):(isEn?'Full screen':'全屏')}</button></div>}<WindowCaptionIcons/></div><DemoFrame instance={instance} mode={mode} locale={locale} onMode={onMode} fullscreen={fullscreen} onExitFullscreen={exitFullscreen}/></div></div>;
}

const zhBenefits:[Glyph,string,string][]=[
 ['home','按房间管理设备','在米家桌面版切换家庭，按客厅、卧室等房间管理设备。也可以在「全屋」浏览所有设备，点开温湿度计卡片查看历史曲线。'],
 ['cloud','扫码登录米家','用手机上的米家 App 扫描电脑上的登录二维码，确认后即可查看账号中的家庭和设备。智能家居助手会在后台连接，需要时可在设置里开启 MCP。'],
 ['grid','多路监控同屏','在监控设置中选择支持的摄像机，在电脑上同时查看一个或多个家庭的画面。需要看清细节时，可以放大单路画面或切换全屏。'],
 ['sliders','米家桌面小组件','把常用设备卡片固定到 Windows 桌面。拖动可排序，右键可切换小、中、大三种尺寸。支持快捷控制的型号可以直接调节空调温度、灯光亮度或窗帘位置。'],
 ['folder','截图录像保存到电脑','在支持的摄像机画面上可以截图或录制视频。文件默认保存在系统的「视频／米家Desktop」目录，可在设置中更改保存位置或直接打开文件夹。'],
 ['code','免费开源','按系统与架构选择下载包。Windows 安装版按提示安装，便携版完整解压后运行。项目基于 MIT 协议开源，可在 GitHub 查看源码、反馈问题或贡献代码。']
];

const enBenefits:[Glyph,string,string][]=[
 ['home','Control Devices by Room','Switch households and browse rooms in the Mi Home desktop client. Inspect temperature and humidity history charts or adjust lights, air conditioners, fans, curtains, washers, and airers.'],
 ['cloud','Xiaomi Home QR Sign-In','Scan the sign-in QR code with the Xiaomi Home (Mi Home) mobile app to load your homes and devices. The smart home assistant connects in the background for optional MCP integration.'],
 ['grid','Multi-Camera Monitoring','Select supported Xiaomi and Mijia security cameras across one or multiple homes to watch them together on one screen. Zoom into any single camera feed or expand the wall to full screen.'],
 ['sliders','Windows Desktop Widgets','Pin frequently used device cards directly onto the Windows desktop with independent per-monitor grid layouts. Drag to reorder and right-click to switch small, medium, or large widget sizes.'],
 ['folder','Local Snapshots & Recording','Capture snapshots or record video clips from supported camera streams directly to your PC under Videos/米家Desktop, or choose a custom local folder in Settings.'],
 ['code','Free & Open Source','Choose the download for your system and architecture. Built with Tauri 2, Rust, and TypeScript under the MIT License on GitHub (ALittlePandaMan/mijia-desktop).']
];

function McpSection({locale}:{locale:SiteLocale}){
 const isEn=locale==='en';
 return (
  <section className="mcp-section shell" id="mcp" aria-labelledby="mcp-title">
   <div className="section-heading mcp-heading" data-reveal="heading">
    <a className="eyebrow" href={siteAsset(isEn?'en/mcp/':'mcp/')}>{isEn?'Smart Home MCP':'智能家居 MCP'}</a>
    <h2 id="mcp-title">{isEn?<>Control Xiaomi Home<span>with AI Assistants</span></>:<>用 AI 助手<span>控制米家设备</span></>}</h2>
    <p>{isEn?'Enable the built-in Model Context Protocol (MCP) server to connect compatible AI assistants and control devices, query sensor readings, or run scenes in natural language via Xiaomi Home cloud execution.':'开启米家 MCP 服务，通过 Model Context Protocol 接入兼容的 AI 助手，就能用自然语言控制设备、查询状态和启动场景。指令由米家云端执行。'}</p>
   </div>
   <figure className="mcp-conversation" data-reveal="preview">
    <figcaption>{isEn?'Example Conversation':'对话示例'}</figcaption>
    <div className="mcp-messages">
     <div className="mcp-message mcp-message-user">
      <span>{isEn?'You':'你'}</span>
      <p>{isEn?'Turn on the living room AC and set it to 26°C.':'把客厅空调打开，设为 26°C。'}</p>
     </div>
     <div className="mcp-message">
      <span>{isEn?'AI Assistant':'AI 助手'}</span>
      <p>{isEn?'Living room AC is now on and set to 26°C.':'客厅空调已开启，温度设为 26°C。'}</p>
     </div>
    </div>
   </figure>
  </section>
 );
}

export default function Promo({locale='zh-CN'}:{locale?:SiteLocale}){
 const isEn=locale==='en';
 const docs=guideHref(locale);
 // The feedback service lives on the main domain, not in the GitHub Pages export.
 const feedbackHref=(siteAsset('')==='/'?'':'https://mijia.panda626.site')+'/feedback/'+(isEn?'?lang=en':'');
 const benefits=isEn?enBenefits:zhBenefits;
 const [mode,setMode]=useState<DemoMode>('devices'),[menu,setMenu]=useState(false),page=useRef<HTMLDivElement>(null);
 useScrollReveal(page);
 const tabs:readonly [DemoMode,Glyph,string][]=isEn?[['devices','home','Smart Home'],['monitor','grid','Camera Wall']]:[['devices','home','米家模式'],['monitor','grid','监控模式']];
 return <div id="top" ref={page} className={isEn?'locale-en':undefined}><a className="skip" href="#main">{isEn?'Skip to main content':'跳到主要内容'}</a>
  <SiteHeader locale={locale} feedbackHref={feedbackHref} languageHref={siteAsset(isEn?'':'en/')} menu={menu} setMenu={setMenu}/>
  <main id="main" inert={menu}>
   <section className="hero shell"><div className="hero-copy"><h1 className="hero-brand" aria-labelledby="hero-brand-name"><img src={siteAsset('app-icon-blue.svg')} width="52" height="52" alt={isEn?'Mijia Desktop application icon':'米家 Desktop 应用图标'}/><span id="hero-brand-name">{isEn?'Mijia Desktop':'米家桌面版'}</span></h1><p className="hero-tagline">{isEn?<>Control Xiaomi Home on your PC,<br/>pin widgets &amp; watch multiple cameras.</>:<>在电脑上管理米家设备，<br/>查看多路摄像头监控。</>}</p><div className="hero-actions"><a className="button primary" href={siteAsset(isEn?'en/download/':'download/')}><Icon name="download"/>{isEn?'Download now':'立即下载'}</a><a className="button secondary" href={docs} >{isEn?'User Guide':'使用指南'}<Icon name="arrow"/></a></div><div className="availability">{[supportedSystems, isEn?'Free & Open Source':'免费开源'].filter(Boolean).join(' · ')}</div></div><div className="hero-product"><Preview instance="hero" mode="devices" locale={locale}/></div></section>
   <section className="features shell" id="features"><div className="section-heading" data-reveal="heading"><h2>{isEn?'Key Features':'功能亮点'}</h2><GithubStats locale={locale}/></div><div className="benefit-grid">{benefits.map(([icon,title,copy])=><article className="benefit-card" data-reveal="card" key={title}><span className="benefit-icon"><Icon name={icon}/></span><h3>{icon==='grid' || icon==='sliders'
     ? <a href={siteAsset((isEn?'en/':'')+(icon==='grid'?'camera/':'widgets/'))}>{title}</a> : title}</h3><p>{copy}</p></article>)}</div></section>
   <section className="showcase-section shell" id="showcase"><div className="section-heading" data-reveal="heading"><h2>{isEn?'Try Mijia Desktop':'体验米家Desktop'}</h2></div><div className="mode-tabs" data-reveal="tabs" role="tablist" aria-label={isEn?'Interactive demo mode':'交互演示模式'}>{tabs.map(([id,icon,label])=><button key={id} type="button" id={'tab-'+id} role="tab" aria-selected={mode===id} aria-controls="showcase-panel" tabIndex={mode===id?0:-1} onClick={()=>setMode(id)} onKeyDown={event=>{if(['ArrowLeft','ArrowRight','Home','End'].includes(event.key)){event.preventDefault();const next=event.key==='Home'?'devices':event.key==='End'?'monitor':mode==='devices'?'monitor':'devices';setMode(next);document.getElementById('tab-'+next)?.focus();}}}><Icon name={icon}/>{label}</button>)}</div><div id="showcase-panel" data-reveal="preview" role="tabpanel" aria-labelledby={'tab-'+mode}><Preview instance="showcase" mode={mode} locale={locale} onMode={setMode}/></div></section>
   <McpSection locale={locale}/>
   <section className="download-section" id="download" aria-labelledby="download-title">
    <div className="shell download-content" data-reveal="download">
     <h2 id="download-title">{isEn?<>Ready to use Mijia<br/>on your computer?</>:<>准备好在电脑上<br/>使用米家了吗？</>}</h2>
     <p className="download-description">{isEn?'Download Mijia Desktop to control devices and watch cameras in one place.':<>下载米家 Desktop，<span>在同一窗口控制设备、查看监控。</span></>}</p>
     <div className="download-actions">
      <a className="button download-primary" href={siteAsset(isEn?'en/download/':'download/')}><Icon name="download"/>{isEn?'Download now':'立即下载'}</a>
      <a className="button download-secondary" href={repository} target="_blank" rel="noreferrer">{isEn?'View on GitHub':'查看 GitHub'}<Icon name="arrow"/></a>
     </div>
     {supportedSystems && <p className="download-systems">{isEn?'Available for ':'支持 '}{supportedSystems}</p>}
    </div>
   </section>
  </main><SiteFooter locale={locale} menu={menu} feedbackHref={feedbackHref}/>
 </div>;
}
