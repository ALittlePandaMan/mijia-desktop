'use client';

import {useEffect,useState} from 'react';
import snapshot from '../data/github-stats.json';
import {
  countWindowsDownloads,fetchPublicReleases,releasesPage,repository,repositoryEndpoint,repositoryStars,
} from './windows-release';
const compact=new Intl.NumberFormat('en-US',{notation:'compact',maximumFractionDigits:1});
const exact=new Intl.NumberFormat('en-US');
function count(value:number){return compact.format(value).replace('K','k');}
export default function GithubStats({locale='zh-CN'}:{locale?:'zh-CN'|'en'}){
 const isEn=locale==='en';
 const [stats,setStats]=useState({stars:snapshot.stars,downloads:snapshot.downloads});
 useEffect(()=>{
  const controller=new AbortController();
  const timeout=window.setTimeout(()=>controller.abort(),5000);
  const read=async(endpoint:string):Promise<unknown>=>{
   const response=await fetch(endpoint,{signal:controller.signal,credentials:'omit',cache:'no-store'});
   if(!response.ok)throw new Error('GitHub statistics are unavailable');
   return response.json();
  };
  void Promise.all([read(repositoryEndpoint),fetchPublicReleases(read)])
   .then(([repo,releases])=>{
    const stars=repositoryStars(repo),downloads=countWindowsDownloads(releases);
    if(!controller.signal.aborted&&stars!==null&&downloads!==null)setStats({stars,downloads});
   })
   .catch(()=>controller.abort())
   .finally(()=>window.clearTimeout(timeout));
  return()=>{controller.abort();window.clearTimeout(timeout);};
 },[]);
 return <ul className="github-stats" aria-label={isEn?'GitHub project statistics':'GitHub 项目数据'}>
  <li><a href={repository+'/stargazers'} target="_blank" rel="noreferrer" aria-label={isEn?'GitHub stars '+exact.format(stats.stars):'GitHub 星标数 '+exact.format(stats.stars)}><svg className="icon stat-star" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-2.9-5.6 2.9 1.1-6.2L3 9.6l6.2-.9Z"/></svg><strong>{count(stats.stars)}</strong><span>{isEn?'Stars':'星标'}</span></a></li>
  <li><a href={releasesPage} target="_blank" rel="noreferrer" aria-label={isEn?'GitHub Windows release downloads '+exact.format(stats.downloads):'GitHub 正式版安装包和便携版累计下载 '+exact.format(stats.downloads)+' 次'}><svg className="icon stat-download" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M12 3v12m-4-4 4 4 4-4M5 16v4h14v-4"/></svg><strong>{count(stats.downloads)}</strong><span>{isEn?'GitHub downloads':'GitHub 下载'}</span></a></li>
 </ul>;
}
