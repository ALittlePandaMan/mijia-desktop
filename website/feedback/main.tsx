import {useEffect,useState,type FormEvent} from 'react';
import {createRoot} from 'react-dom/client';
import ThemeToggle from '../app/theme-toggle';
import {setSiteTheme,SITE_THEME_KEY} from '../app/site-theme';
import './style.css';

const admin=location.pathname.startsWith('/feedback/admin');
const en=!admin&&new URLSearchParams(location.search).get('lang')==='en';
const t=(cn:string,english:string)=>en?english:cn;
document.documentElement.lang=en?'en':'zh-CN';
document.title=t('设备问题反馈','Device feedback')+' · 米家 Desktop';
try{
 const value=localStorage.getItem(SITE_THEME_KEY);
 setSiteTheme(value==='light'||value==='dark'?value:'system');
}catch{setSiteTheme('system');}
const categories:Record<string,string>={connection:t('连接异常','Connection'),function:t('功能异常','Malfunction'),
 missing:t('功能缺失','Missing feature'),other:t('其他','Other')};
const published=['confirmed','processing','resolved','unsupported'];
const statuses:Record<string,string>={pending:'待审核',confirmed:t('已确认','Confirmed'),processing:t('处理中','In progress'),
 resolved:t('已解决','Resolved'),unsupported:t('暂不支持','Unsupported'),duplicate:'重复反馈',rejected:'未采纳'};
const date=(seconds:number)=>new Date(seconds*1000).toLocaleDateString(en?'en-GB':'zh-CN');
interface Item {
 number:string;model:string;product:string;summary:string;category:string;status:string;reply:string;version:string;
 created:number;updated:number;published:number;duplicateOf:string;revision:number;
 history:{updated:number;status:string;version:string}[];
 notes?:string;description?:string;snapshot?:unknown;images?:string[];
}
let csrf='';
async function api<T>(path:string,method='GET',data?:unknown,signal?:AbortSignal):Promise<T>{
 const result=await fetch('/api/feedback/v1/'+(admin?'admin/':'public/')+path,{
  method,body:data===undefined?undefined:JSON.stringify(data),signal:signal??AbortSignal.timeout(25000),
  headers:method==='GET'?{}:{'Content-Type':'application/json','X-CSRF-Token':csrf},
  cache:'no-store',credentials:admin?'same-origin':'omit',redirect:'error'
 });
 if(!result.ok){
  if(admin&&result.status===401&&csrf){csrf='';location.reload();}
  throw Error(({401:'密码错误',409:'记录已更新，请重新打开',422:'请检查公开内容、合并编号和敏感信息',429:'请求过于频繁，请稍后重试'} as Record<number,string>)[result.status]??t('暂时无法加载，请重试。','Unable to load. Please try again.'));
 }
 return result.json();
}
function Login({ready}:{ready:()=>void}){
 const [message,set]=useState('');
 async function login(e:FormEvent<HTMLFormElement>){
  e.preventDefault();const form=e.currentTarget;
  try{
   const result=await api<{csrf:string}>('session','POST',{password:new FormData(form).get('password')});
   csrf=result.csrf;form.reset();ready();
  }catch(err){set((err as Error).message);}
 }
 return <form className="card login stack" onSubmit={login}><h1>反馈管理</h1>
  <label>管理员密码<input type="password" name="password" required autoComplete="current-password"/></label>
  <button className="primary">登录</button><p role="alert">{message}</p></form>;
}
function History({item}:{item:Item}){
 return <article className="card stack"><div className="meta"><span className={'badge '+item.status}>{statuses[item.status]}</span>
  {categories[item.category]} · {item.model} · #{item.number}</div>
  <h2>{item.product||item.model}</h2><p>{item.summary}</p>
  {item.reply&&<div className="reply"><b>{t('处理回复','Maintainer reply')}</b><p>{item.reply}</p></div>}
  {item.history.length>0&&<><h3>{t('处理进度','Progress')}</h3>
   <ol>{item.history.map((entry,i)=><li key={i}>{date(entry.updated)} · {statuses[entry.status]} {entry.version&&'v'+entry.version}</li>)}</ol></>}
 </article>;
}
type Playback = {mode?:string;ffmpegFrame?:boolean;framePresented?:boolean};
type Brief = {
 washerDrumsCount?:number;hasPurifier?:boolean;hasDispenser?:boolean;
 schemaVersion:number;model:string;specType?:string;firmware?:string;region?:string;online:boolean;
 sharedReadOnly?:boolean;individuallyShared?:boolean;homeShared?:boolean;virtualShared?:boolean;
 didKind?:string;isSplitChannel?:boolean;groupMemberCount?:number;hasPartner?:boolean;controlServiceId?:number;
 panelSource?:string;panelAgeBucket?:string;uiTemplate?:string;largeCardLayout?:string;truncated:boolean;
 services?:{properties:{readStatus?:string;valueState?:string;code?:number}[]}[];
 recentErrors?:{op:string;siid?:number;piid?:number;aiid?:number;verified?:boolean;kind:string;businessCode?:number;ageBucket:string}[];
 camera?:{stage?:string;kind?:string;businessCode?:number;protocol?:number;route?:string;codec?:string;
   playback?:Playback;secondaryPlayback?:Playback;decoder?:string;decodeStage?:string;timeline?:{stage:string}[];priorError?:{stage?:string}};
};
function DiagnosticSummary({data:d}:{data:Brief}){
 const props=d.services?.flatMap(s=>s.properties)??[];
 const age=(s?:string)=>({fresh:'1 分钟内',recent:'1～5 分钟',stale:'超过 5 分钟'}[s??'']);
 const joined=(items:unknown[])=>items.filter(x=>x!==undefined&&x!==null&&x!==false&&x!=='').join(' · ')||'—';
 const flags=joined([d.region,d.online?'在线':'离线',d.homeShared&&'共享家庭',d.virtualShared&&'虚拟家庭',
  d.individuallyShared&&'单独共享',d.sharedReadOnly&&'共享只读',d.didKind,d.isSplitChannel&&'拆分通道',
  d.controlServiceId!=null&&'服务 '+d.controlServiceId,d.groupMemberCount!=null&&'成员 '+d.groupMemberCount,d.hasPartner&&'合作设备']);
 const camera=d.camera;
 const video=(p?:Playback)=>p&&joined([p.mode,p.ffmpegFrame&&'软解已输出',
  p.framePresented==null?undefined:p.framePresented?'已呈现':'未呈现']);

 const rows=[
  ['型号与固件',joined([d.model,d.firmware])],['公开规格',d.specType],['环境与权限',flags],
  ['面板与布局',joined([d.panelSource,age(d.panelAgeBucket),d.uiTemplate,d.largeCardLayout,
   d.washerDrumsCount!=null&&'洗衣筒 '+d.washerDrumsCount,d.hasPurifier&&'净水器',d.hasDispenser&&'饮水机' ])],
  ['属性诊断',joined([d.schemaVersion===2?'未读 '+props.filter(p=>p.readStatus==='unread').length:undefined,
   d.schemaVersion===2?'回退 '+props.filter(p=>p.readStatus==='reportedFallback').length:undefined,
   d.schemaVersion===2||props.some(p=>p.code!=null)?'异常 '+props.filter(p=>p.code!=null||p.readStatus==='error'||['typeMismatch','outOfRange'].includes(p.valueState??'')).length:undefined,
   d.truncated&&'已截断'])],
  ['最近异常',d.recentErrors?.map(e=>joined([e.op,e.siid&&[e.siid,e.piid??e.aiid].join('/'),
   e.kind,e.businessCode,e.verified===false&&'未确认',age(e.ageBucket)])).join('\n')],
  ['摄像机',camera&&joined([camera.protocol!=null&&'协议 '+camera.protocol,camera.route,camera.codec,camera.decoder,
   camera.priorError?.stage,camera.stage??camera.timeline?.at(-1)?.stage,camera.kind,camera.businessCode,camera.decodeStage,
   video(camera.playback),camera.secondaryPlayback&&'副路 '+video(camera.secondaryPlayback)])],
 ];
 return <section className="diagnostic-summary"><h3>诊断摘要</h3><dl>{rows.map(([label,value])=>
  <div key={label}><dt>{label}</dt><dd>{value||'—'}</dd></div>)}</dl></section>;
}
function Review({item,refresh,back}:{item:Item;refresh:()=>void;back:()=>void}){
 const [status,set]=useState(item.status),[error,fail]=useState(''),[busy,setBusy]=useState(false);
 const [search,query]=useState(''),[copy,setCopy]=useState('');
 const raw=JSON.stringify(item.snapshot,null,2)??'';
 const isPublic=published.includes(status);
 async function save(e:FormEvent<HTMLFormElement>){
  e.preventDefault();
  const form=new FormData(e.currentTarget);
  if(form.has('published')&&!confirm('确认公开产品名、型号、分类、摘要、回复、进度和版本？请再次核对隐私。'))return;
  setBusy(true);
  try{
   await api('reports/'+item.number,'PATCH',{
    product:form.get('product'),summary:form.get('summary'),reply:form.get('reply'),version:form.get('version'),
    notes:form.get('notes')??'',duplicateOf:form.get('duplicateOf')??'',status,published:form.has('published'),revision:item.revision
   });
   refresh();
  }catch(err){fail((err as Error).message);}finally{setBusy(false);}
 }
 async function remove(privateOnly:boolean){
  if(!confirm(privateOnly?'永久删除该条原文、截图、参数和内部备注？':'永久删除整条反馈及其公开记录？'))return;
  setBusy(true);
  try{await api('reports/'+item.number+'?private='+privateOnly,'DELETE',{});privateOnly?refresh():back();}
  catch(err){fail((err as Error).message);}finally{setBusy(false);}
 }
 return <>
 <section className="card stack"><h2>原始反馈 · 仅管理员可见</h2>
  {item.snapshot?<><p>{item.description}</p><div className="images">{item.images?.map((s,i)=>
   <details key={i}><summary>截图 {i+1}</summary><img src={'data:image/jpeg;base64,'+s} alt={'截图 '+(i+1)}/></details>)}</div>
   <DiagnosticSummary data={item.snapshot as Brief}/>
   <div className="bar"><input type="search" placeholder="筛选参数行" aria-label="筛选参数行" value={search} onChange={e=>query(e.target.value)}/>
    <button onClick={async()=>{try{await navigator.clipboard.writeText(raw);setCopy('已复制');}catch{setCopy('请手动复制');}}}>{copy||'复制 JSON'}</button></div>
    <pre>{search?raw.split('\n').filter(line=>line.toLowerCase().includes(search.toLowerCase())).join('\n')||'无匹配参数':raw}</pre>
   </>:<p>原始反馈已清除。</p>}
 </section>
 <form className="card stack" onSubmit={save}><h2>审核与处理</h2>
  <label>处理状态<select value={status} onChange={e=>set(e.target.value)}>{options(statuses)}</select></label>
  {status==='duplicate'&&<label>合并至反馈编号<input name="duplicateOf" required pattern="[A-F0-9]{12}" defaultValue={item.duplicateOf}/></label>}
  {item.snapshot!==undefined&&<label>内部备注<textarea name="notes" maxLength={2000} defaultValue={item.notes}/></label>}
  <h3>公开信息</h3>
  <label>产品名称<input name="product" maxLength={80} defaultValue={item.product}/></label>
  <label>问题摘要<textarea name="summary" maxLength={240} defaultValue={item.summary}/></label>
  <label>处理回复<textarea name="reply" maxLength={1200} defaultValue={item.reply}/></label>
  <label>修复版本<input name="version" placeholder="例如 0.1.6" defaultValue={item.version}/></label>
  {isPublic&&<label><input name="published" type="checkbox" defaultChecked={!!item.published}/> 在官网公开</label>}
  <p role="alert">{error}</p><div className="bar"><button className="primary" disabled={busy}>保存</button>
  {item.snapshot!==undefined&&<button type="button" disabled={busy} onClick={()=>remove(true)}>清除原始资料</button>}
  <button type="button" className="danger" disabled={busy} onClick={()=>remove(false)}>删除整条</button></div>
 </form></>;
}
const options=(values:Record<string,string>)=>Object.entries(values).map(([id,s])=><option key={id} value={id}>{s}</option>);
function App(){
 const [auth,setAuth]=useState<boolean|null>(admin?null:true);
 const [q,query]=useState(''),[category,group]=useState(''),[status,filter]=useState(''),[page,setPage]=useState(1);
 const [data,setData]=useState<{items:Item[];total:number}>(),[id,select]=useState(location.hash.slice(1));
 const [item,setItem]=useState<Item>(),[error,fail]=useState(''),[seq,bump]=useState(0);
 const refresh=()=>bump(n=>n+1);
 useEffect(()=>{
  if(admin)api<{csrf:string}>('session').then(r=>{csrf=r.csrf;setAuth(true);}).catch(()=>setAuth(false));
  const update=()=>{select(location.hash.slice(1));window.scrollTo(0,0);};
  window.addEventListener('hashchange',update);
  return ()=>window.removeEventListener('hashchange',update);
 },[]);
 useEffect(()=>{
  if(!auth)return;
  const abort=new AbortController();
  fail('');setItem(undefined);setData(undefined);
  const timer=setTimeout(()=>{
   const load=id?api<Item>('reports/'+encodeURIComponent(id),'GET',undefined,abort.signal).then(setItem)
    :api<{items:Item[];total:number}>('reports?'+new URLSearchParams({q,category,status,page:String(page)}),'GET',undefined,abort.signal).then(setData);
   load.catch(err=>{if(!abort.signal.aborted)fail(err.message);});
  },q&&!id?200:0);
  return ()=>{clearTimeout(timer);abort.abort();};
 },[auth,id,q,category,status,page,seq]);
 const back=()=>{location.hash='';};
 return <><header><nav><a href={en?'/en/':'/'} className="logo"><img src="/app-icon.png" width="32" height="32" alt=""/>米家 Desktop</a>
  {!admin&&<a href={(en?'?lang=zh':'?lang=en')+location.hash}>{en?'简体中文':'English'}</a>}
  <ThemeToggle locale={en?'en':'zh-CN'}/>
  {admin&&auth&&<button onClick={async()=>{try{await api('session','DELETE',{});location.replace('/feedback/admin/');}catch{fail('退出失败，请重试');}}}>退出</button>}</nav></header>
 <main>{auth===false?<Login ready={()=>setAuth(true)}/>:auth&&
  <>{id?<button onClick={back}>← {t('全部反馈','All feedback')}</button>:<>
  <div className="intro"><span>{admin?'站点管理':t('米家 Desktop 支持','MiJia Desktop support')}</span>
   <h1>{admin?'反馈管理':t('设备问题反馈','Device feedback')}</h1>
   <p>{admin?'原始资料仅供审核，保留不超过 90 天。':t('在客户端「设置 → 关于 → 问题反馈」提交设备问题。这里仅展示审核后公开的摘要和处理进度。',
   'Submit an issue in the desktop app under Settings → About → Feedback. Only reviewed summaries and progress appear here.')}</p></div>
  <div className="bar filters">
   <input type="search" value={q} placeholder={t('搜索产品、型号或反馈编号','Search product, model or report number')} aria-label={t('搜索反馈','Search reports')} onChange={e=>{query(e.target.value);setPage(1);}}/>
   <select value={category} aria-label={t('问题类型','Category')} onChange={e=>{group(e.target.value);setPage(1);}}><option value="">{t('全部类型','All categories')}</option>{options(categories)}</select>
   <select value={status} aria-label={t('处理状态','Status')} onChange={e=>{filter(e.target.value);setPage(1);}}><option value="">{t('全部状态','All statuses')}</option>{options(Object.fromEntries(Object.entries(statuses).filter(([k])=>admin||published.includes(k))))}</select>
  </div></>}
  {error?<div role="alert">{error} <button onClick={refresh}>{t('重试','Retry')}</button></div>:id?
   item&&item.number===id?<><History item={item}/>{admin&&<Review item={item} refresh={refresh} back={back}/>}</>:<Loading/>:
   data?<><div className="meta">{t('共 '+data.total+' 条反馈',data.total+' reports')}</div>
    {data.items.map(row=><a key={row.number} href={'#'+row.number} className="card result">
     <div><h3>{row.product||row.model}</h3><p>{row.summary||categories[row.category]}</p>
     <div className="meta">{row.model} · {categories[row.category]} · {date(row.updated)} · #{row.number} {row.version&&'· v'+row.version}</div></div>
     <aside><span className={'badge '+row.status}>{statuses[row.status]}</span>{admin&&<small>{row.published?'已公开':'未公开'}</small>}</aside>
    </a>)}
    {!data.total&&<div className="card empty"><svg viewBox="0 0 48 48" fill="none" stroke="currentColor" strokeWidth="2.5" aria-hidden="true"><path d="M10 6h28q4 0 4 4v21q0 4-4 4H23L12 43v-8h-2q-4 0-4-4V10q0-4 4-4Z"/><path d="M15 16h18m-18 8h12"/></svg>
     <h3>{q||category||status?t('暂无匹配结果','No matching reports'):t('暂无反馈','No reports yet')}</h3></div>}
    {data.total>20&&<div className="bar"><button disabled={page<=1} onClick={()=>setPage(page-1)}>{t('上一页','Previous')}</button>{page} / {Math.ceil(data.total/20)}
      <button disabled={page*20>=data.total} onClick={()=>setPage(page+1)}>{t('下一页','Next')}</button></div>}</>:<Loading/>}
  </>}</main></>;
}
function Loading(){return <p role="status">{t('加载中…','Loading…')}</p>;}
createRoot(document.getElementById('root')!).render(<App/>);
