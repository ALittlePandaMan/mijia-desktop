'use client';

import {useEffect, useState} from 'react';
import snapshot from '../data/github-stats.json';
import Icon from './site-icon';
import {siteAsset} from './site-path';
import {desktopRelease, latestReleaseEndpoint, latestReleasePage, releasesPage, type DesktopRelease, type Download} from './windows-release';
import './download-page.css';

const systems = [
  {id:'macos', name:'macOS', formats:['dmg','app.tar.gz']},
  {id:'windows', name:'Windows', formats:['setup.exe','portable.zip']},
  {id:'linux', name:'Linux', formats:['deb','rpm']},
] as const;
type OS = typeof systems[number]['id'];

const mirrors = [
  ['百度网盘', 'Baidu Netdisk', 'https://pan.baidu.com/s/1HtshhmrAXEG_JAatM8ClEA?pwd=4w96'],
  ['夸克网盘', 'Quark Drive', 'https://pan.quark.cn/s/3d2917cd3cff'],
];

function architecture(file:Download) {
  if (file.platform === 'macos-arm64') return 'Apple Silicon';
  if (file.platform === 'macos-x64') return 'Intel';
  return file.platform.endsWith('-arm64') ? 'ARM64' : 'x64';
}

function Size({file}:{file:Download}) {
  return file.size ? <span className="package-size">· {(file.size / 1024 ** 2).toFixed(1)} MB</span> : null;
}

function Checksum({file,en}:{file:Download;en:boolean}) {
  const [status, setStatus] = useState<'ready'|'copied'|'manual'>('ready');
  useEffect(() => {
    if (status !== 'copied') return;
    const timer = setTimeout(() => setStatus('ready'), 1800);
    return () => clearTimeout(timer);
  },[status]);
  const hash = file.sha256;
  if (!hash) return null;
  const arch = architecture(file);
  if (status === 'manual') return <label>{arch} <input aria-label={arch+' SHA-256'} value={hash} readOnly autoFocus
    onFocus={event=>event.currentTarget.select()} onBlur={()=>setStatus('ready')}/></label>;
  return <button type="button" aria-label={(en?'Copy SHA-256 for ':'复制 SHA-256 ')+arch} onClick={async()=>{
    try { await navigator.clipboard.writeText(hash); setStatus('copied'); }
    catch { setStatus('manual'); }
  }}>
    {arch} <span aria-live="polite">{status==='copied' ? (en?'Copied':'已复制') : hash.slice(0,8)+'…'+hash.slice(-6)}</span>
    <svg aria-hidden="true" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
      {status==='copied' ? <path d="m4 12 5 5L20 6"/> : <><rect x="8" y="8" width="13" height="13" rx="2"/><path d="M15 5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2"/></>}
    </svg>
  </button>;
}

function PackageRow({format, files, en}:{format:string;files:Download[];en:boolean}) {
  const labels:Record<string,string[]> = {
    'setup.exe':['安装版 (.exe)','标准安装程序','Installer (.exe)','Standard Windows setup'],
    'portable.zip':['便携版 (.zip)','免安装，解压即用','Portable (.zip)','Extract and run without installing'],
    dmg:['磁盘映像 (.dmg)','打开后拖入「应用程序」','Disk image (.dmg)','Drag the app into Applications'],
    'app.tar.gz':['应用归档 (.tar.gz)','解压后移到「应用程序」','App archive (.tar.gz)','Extract and move to Applications'],
    deb:['DEB 包 (.deb)','适用于 Debian、Ubuntu','DEB package (.deb)','For Debian and Ubuntu'],
    rpm:['RPM 包 (.rpm)','适用于 Fedora、openSUSE','RPM package (.rpm)','For Fedora and openSUSE'],
  };
  if (!files.length) return null;
  const [title, description] = labels[format].slice(en?2:0);
  return <div className="package-row">
    <div>
      <h3>{title}{(format==='setup.exe'||format==='dmg') && <small>{en?'Recommended':'推荐'}</small>}</h3>
      <p>{description}</p>
    </div>
    <div className="package-options">{files.map(file=>
      <a key={file.url} href={file.url} aria-label={title+' '+architecture(file)}>
        <Icon name="download"/>{architecture(file)}<Size file={file}/>
      </a>)}</div>
    {files.some(file=>file.sha256) && <div className="package-checks">
      SHA-256 {files.map(file=><Checksum key={file.url} file={file} en={en}/>)}
    </div>}
  </div>;
}

export default function DownloadPage({en}:{en:boolean}) {
  const [release, setRelease] = useState<DesktopRelease|null>(snapshot.latestRelease);
  const [preferred, setPreferred] = useState<OS>('windows');
  const [arm, setArm] = useState<boolean>();
  const [choice, setChoice] = useState<OS>();
  useEffect(() => {
    const ua = navigator.userAgent;
    if (/Macintosh/.test(ua) && navigator.maxTouchPoints < 2) setPreferred('macos');
    else if (/Linux/.test(ua) && !/Android/.test(ua)) setPreferred('linux');
    if (/aarch64|arm64/i.test(ua)) setArm(true);
    const hints = (navigator as Navigator & {
      userAgentData?:{getHighEntropyValues?:(keys:string[])=>Promise<{architecture?:string}>};
    }).userAgentData;
    void hints?.getHighEntropyValues?.(['architecture']).then(({architecture}) => {
      if (architecture) setArm(/^arm/i.test(architecture));
    }).catch(()=>{});

    // The static export remains usable without GitHub access or client-side scripting.
    const controller = new AbortController();
    const timeout = setTimeout(()=>controller.abort(),5000);
    void fetch(latestReleaseEndpoint,{signal:controller.signal}).then(async response=>{
      if (!response.ok) return;
      const live = desktopRelease(await response.json());
      if (!controller.signal.aborted && live?.downloads.length) {
        setRelease(previous => previous && previous.tag.localeCompare(live.tag,'en',{numeric:true}) >= 0 ? previous : live);
      }
    }).catch(()=>{}).finally(()=>clearTimeout(timeout));
    return () => {controller.abort();clearTimeout(timeout);};
  },[]);
  const files = release?.downloads ?? [];
  const available = systems.filter(os=>files.some(file=>file.platform.startsWith(os.id+'-')));
  const active = available.find(os=>os.id===(choice ?? preferred)) ?? available[0];
  const current = files.filter(file=>file.platform.startsWith(active?.id+'-'));
  const preferArm = arm ?? active?.id==='macos';
  const primary = current.find(file=>file.platform.endsWith(preferArm?'-arm64':'-x64') && file.label===active.formats[0]) ?? current[0];
  const date = release?.publishedAt && new Date(release.publishedAt);
  const releaseUrl = release ? releasesPage+'/tag/'+release.tag : latestReleasePage;
  return <div className="download-inner shell">
    <div className="download-intro">
      <h1>{en?'Download Mijia Desktop':'下载米家Desktop'}</h1>
      <p>{en?'Control devices and watch live cameras from your desktop.':'在电脑上管理米家设备，查看多路摄像头监控。'}</p>
      {release && <div className="release-date">
        {en?'Latest version ':'最新版本 '}<a href={releaseUrl}>{release.tag}</a>
        {date && <> · {en?'Released ':'发布于 '}<time dateTime={release.publishedAt}>
          {date.toLocaleDateString(en?'en-US':'zh-CN',{year:'numeric',month:'long',day:'numeric',timeZone:'Asia/Shanghai'})}
        </time></>}
      </div>}
      <a className="button primary package-primary" href={primary?.url ?? releaseUrl}>
        <Icon name="download"/>
        {primary ? <>{en?'Download ':'下载 '}{active.name} {architecture(primary)}<Size file={primary}/></> : 'GitHub Releases'}
      </a>
    </div>
    {!!available.length && <section aria-labelledby="all-platforms">
      <h2 id="all-platforms">{en?'All platforms':'全部平台'}</h2>
      <div className="system-options" role="group" aria-labelledby="all-platforms">
        {available.map(os=><button key={os.id} type="button" aria-pressed={os===active}
          aria-controls={'packages-'+os.id} onClick={()=>setChoice(os.id)}>{os.name}</button>)}
      </div>
      {available.map(os=>{
        const packages = files.filter(file=>file.platform.startsWith(os.id+'-'));
        return <div id={'packages-'+os.id} key={os.id} className="package-group" data-active={os===active}>
          <h3 className="system-heading">{os.name}</h3>
          <div className="package-list">{os.formats.map(format=><PackageRow key={format} en={en}
            format={format} files={packages.filter(file=>file.label===format)}/>)}</div>
          {os.id!=='windows' && <p className="platform-limit">{en?
            'Experimental build. Desktop widgets, Windows notifications and FFmpeg fallback are unavailable. Some H.265 cameras may not play.':
            '实验版暂不含桌面卡片、Windows 原生通知和 FFmpeg 软解回退，部分 H.265 摄像头可能无法播放。'}</p>}
          {os.id==='windows' && packages.some(file=>file.platform==='windows-x64') &&
            <div className="package-mirrors">
              {mirrors.map(([zh,name,href])=><a key={href} href={href} target="_blank" rel="noreferrer">{en?name:zh}</a>)}
            </div>}
        </div>;
      })}
    </section>}
    <nav className="download-resources" aria-label={en?'Resources':'下载帮助'}>
      <a href={siteAsset(en?'en/guide/':'guide/')}>{en?'Installation guide':'安装指南'}</a>
      <a href={siteAsset(en?'en/changelog/':'changelog/')}>{en?'Changelog':'更新日志'}</a>
      <a href={releasesPage}>{en?'All releases':'历史版本'}</a>
    </nav>
  </div>;
}
