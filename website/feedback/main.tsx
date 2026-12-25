import {useEffect,useLayoutEffect,useRef,useState,type FormEvent} from 'react';
import {createRoot} from 'react-dom/client';
import ThemeToggle from '../app/theme-toggle';
import {setSiteTheme,SITE_THEME_KEY} from '../app/site-theme';
import {DeviceCategoryIcon} from './device-category-icon';
import FeedbackPublic from './feedback-public';
import './style.css';
try{
 const value=localStorage.getItem(SITE_THEME_KEY);
 setSiteTheme(value==='light'||value==='dark'?value:'system');
}catch{setSiteTheme('system');}

const categories:Record<string,string> = {connection:'连接异常',function:'功能异常',missing:'功能缺失',other:'其他'};
const published=['confirmed','processing','resolved','unsupported'];
const statuses:Record<string,string>={pending:'待审核',confirmed:'已确认',processing:'处理中',
 resolved:'已解决',unsupported:'暂不支持',duplicate:'重复反馈',rejected:'未采纳'};
const statusTabEntries:[string,string][]=[['','全部'],...Object.entries(statuses)];

const adminGlyphs={
 search:'M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16Zm6-2 4 4',
 down:'m6 9 6 6 6-6',
 check:'m4 12 5 5L20 6',
 message:'M21 16a2 2 0 0 1-2 2H7l-5 4V5a2 2 0 0 1 2-2h15a2 2 0 0 1 2 2z',
 right:'m9 6 6 6-6 6',
 left:'m12 5-7 7 7 7M5 12h14',
 inbox:'M2 12l4-8h12l4 8v6a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2zM2 12h6l2 3h4l2-3h6',
 lock:'M7 11V7a5 5 0 0 1 10 0v4M5 11h14a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2Z',
 eye:'M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Zm10 3a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z',
 eyeOff:'M3 3l18 18M10.6 10.6a2 2 0 0 0 2.8 2.8M9.9 5.1A10.6 10.6 0 0 1 12 5c6.5 0 10 7 10 7a17 17 0 0 1-4 4.8M6.6 6.6A16.8 16.8 0 0 0 2 12s3.5 7 10 7a10.4 10.4 0 0 0 4.6-1.1',
 logout:'M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4M16 17l5-5-5-5M21 12H9',
 refresh:'M21 12a9 9 0 1 1-2.64-6.36L21 8M21 3v5h-5',
 external:'M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6M15 3h6v6M10 14 21 3',
 image:'M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Zm0 13 4-4 3 3 4-5 5 6M9 9.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3Z',
};

function AdminGlyph({name}:{name:keyof typeof adminGlyphs}){
 return <svg className="feedback-icon" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.75"
  fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={adminGlyphs[name]}/></svg>;
}

function AdminDate({seconds}:{seconds:number}){
 const d=new Date(seconds*1000);
 const pad=(n:number)=>String(n).padStart(2,'0');
 const text=`${d.getFullYear()}-${pad(d.getMonth()+1)}-${pad(d.getDate())}`;
 return <time dateTime={text}>{text}</time>;
}

function AdminBadge({status,detail=false}:{status:string;detail?:boolean}){
 return <span className={'feedback-status '+status}>
  {detail&&status==='resolved'?<AdminGlyph name="check"/>:<span className="status-dot" aria-hidden="true"/>}
  {statuses[status]??status}
 </span>;
}

interface Item {
 number:string;model:string;product:string;summary:string;category:string;status:string;reply:string;version:string;
 deviceIcon?:string;replyUpdated?:number;
 created:number;updated:number;published:number;duplicateOf:string;revision:number;
 history:{updated:number;status:string;version:string}[];
 notes?:string;description?:string;snapshot?:unknown;images?:string[];
 publicImages?:{slot:number;image:string}[];
}

let csrf='';
async function api<T>(path:string,method='GET',data?:unknown,signal?:AbortSignal):Promise<T>{
 const result=await fetch('/api/feedback/v1/admin/'+path,{
  method,body:data===undefined?undefined:JSON.stringify(data),signal:signal ? AbortSignal.any([signal,AbortSignal.timeout(25000)]) : AbortSignal.timeout(25000),
  headers:method==='GET'?{}:{'Content-Type':'application/json','X-CSRF-Token':csrf},
  cache:'no-store',credentials:'same-origin',redirect:'error'
 });
 if(!result.ok){
  if(result.status===401&&csrf){csrf='';location.reload();}
  throw Error(({401:'密码错误',409:'记录已更新，请重新打开',422:'请检查公开内容、合并编号和敏感信息',429:'请求过于频繁，请稍后重试'} as Record<number,string>)[result.status]??'暂时无法加载，请重试。');
 }
 return result.json();
}

function Login({ready}:{ready:()=>void}){
 const [message,set]=useState('');
 const [showPassword,setShowPassword]=useState(false);
 const [busy,setBusy]=useState(false);
 async function login(e:FormEvent<HTMLFormElement>){
  e.preventDefault();const form=e.currentTarget;
  set('');setBusy(true);
  try{
   const result=await api<{csrf:string}>('session','POST',{password:new FormData(form).get('password')});
   csrf=result.csrf;form.reset();ready();
  }catch(err){set((err as Error).message);}finally{setBusy(false);}
 }
 return <div className="admin-login-stage">
  <form className="feedback-panel login stack" onSubmit={login}>
   <div className="admin-login-head">
    <span className="admin-login-emblem" aria-hidden="true"><img src="/app-icon.png" width="32" height="32" alt=""/></span>
    <h1>反馈管理</h1>
    <p className="admin-login-sub">登录查看设备诊断快照、审核截图并管理公开回复</p>
   </div>
   <label className="admin-field">
    <span className="admin-field-label">管理员密码</span>
    <span className="admin-password-wrap">
     <AdminGlyph name="lock"/>
     <input type={showPassword?'text':'password'} name="password" required autoComplete="current-password" placeholder="请输入管理员密码"/>
     <button type="button" className="admin-eye-btn" aria-label={showPassword?'隐藏密码':'显示密码'}
      onClick={()=>setShowPassword(v=>!v)}>
      <AdminGlyph name={showPassword?'eyeOff':'eye'}/>
     </button>
    </span>
   </label>
   <button className="primary admin-login-submit" disabled={busy}>{busy?'登录中…':'登录'}</button>
   <p role="alert" className="admin-alert">{message}</p>
  </form>
 </div>;
}

function AdminStatusTabs({status,counts,onSelect}:{
 status:string;
 counts?:Record<string,number>;
 onSelect:(value:string)=>void;
}){
 const track=useRef<HTMLDivElement>(null);
 const indicator=useRef<HTMLSpanElement>(null);
 useLayoutEffect(()=>{
  const group=track.current,pill=indicator.current;
  if(!group||!pill)return;
  const selected=group.querySelector<HTMLButtonElement>('button[aria-pressed="true"]');
  if(!selected)return;
  const align=()=>{
   const {left,width}=selected.getBoundingClientRect();
   pill.style.transform=`translateX(${left-group.getBoundingClientRect().left}px)`;
   pill.style.width=width+'px';
  };
  align();
  const observer=new ResizeObserver(align);
  group.querySelectorAll('button').forEach(button=>observer.observe(button));
  return ()=>observer.disconnect();
 },[status,counts]);

 return <div className="status-scroll">
  <div ref={track} className="status-tabs" role="group" aria-label="处理状态">
   {statusTabEntries.map(([value,label])=>{
    const key=value||'all';
    const count=counts?(value?(counts[value]??0):(counts.all??0)):'—';
    return <button type="button" key={key} className={key} aria-pressed={status===value}
     onClick={()=>onSelect(value)}>
     {value&&<span className="status-dot" aria-hidden="true"/>}
     {label}<span className="status-count">{count}</span>
    </button>;
   })}
   <span ref={indicator} className="status-indicator" aria-hidden="true"/>
  </div>
 </div>;
}

function History({item}:{item:Item}){
 const timeline=[...item.history].reverse();
 return <article className="feedback-panel report-detail admin-overview-card">
  <div className="detail-device">
   <DeviceCategoryIcon model={item.model} product={item.product} icon={item.deviceIcon}/>
   <div className="detail-name">
    <h1>{item.product||item.model}</h1>
    <div className="report-device">
     <code>{item.model}</code>
     <AdminDate seconds={item.created}/>
     {item.version&&<span className="admin-version-chip">v{item.version}</span>}
    </div>
   </div>
   <AdminBadge status={item.status} detail/>
  </div>
  <div className="detail-body">
   <p className={item.summary?'':'admin-muted-copy'}>{item.summary||'尚未填写公开正文'}</p>
  </div>
  {item.reply&&<div className="admin-reply-preview">
   <div className="admin-reply-head">
    <h2><span><AdminGlyph name="message"/></span>当前公开回复</h2>
    <AdminDate seconds={item.replyUpdated||item.updated}/>
   </div>
   <p>{item.reply}</p>
  </div>}
  {timeline.length>0&&<div className="admin-progress-block feedback-progress">
   <h2>处理进度</h2>
   <ol>{timeline.map((entry,i)=><li key={i} className={entry.status}>
    <span className="step-marker" aria-hidden="true">
     {entry.status==='resolved'?<AdminGlyph name="check"/>:<span className="status-dot"/>}
    </span>
    <span className="admin-step-label">
     {statuses[entry.status]??entry.status}
     {entry.version&&<code className="admin-step-version">v{entry.version}</code>}
    </span>
    <AdminDate seconds={entry.updated}/>
   </li>)}</ol>
  </div>}
 </article>;
}

type Playback = {mode?:string;ffmpegFrame?:boolean;framePresented?:boolean};
type Brief = {
 washerDrumsCount?:number;hasPurifier?:boolean;hasDispenser?:boolean;
 schemaVersion:2;model:string;specType?:string;firmware?:string;region?:string;online:boolean;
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

 const rows:[string,string|undefined,boolean][]=[
  ['型号与固件',joined([d.model,d.firmware]),true],
  ['公开规格',d.specType,true],
  ['环境与权限',flags,false],
  ['面板与布局',joined([d.panelSource,age(d.panelAgeBucket),d.uiTemplate,d.largeCardLayout,
   d.washerDrumsCount!=null&&'洗衣筒 '+d.washerDrumsCount,d.hasPurifier&&'净水器',d.hasDispenser&&'饮水机' ]),false],
  ['属性诊断',joined(['未读 '+props.filter(p=>p.readStatus==='unread').length,
   '回退 '+props.filter(p=>p.readStatus==='reportedFallback').length,
   '异常 '+props.filter(p=>p.code!=null||p.readStatus==='error'||['typeMismatch','outOfRange'].includes(p.valueState??'')).length,
   d.truncated&&'已截断']),false],
  ['最近异常',d.recentErrors?.map(e=>joined([e.op,e.siid&&[e.siid,e.piid??e.aiid].join('/'),
   e.kind,e.businessCode,e.verified===false&&'未确认',age(e.ageBucket)])).join('\n'),true],
  ['摄像机',camera&&joined([camera.protocol!=null&&'协议 '+camera.protocol,camera.route,camera.codec,camera.decoder,
   camera.priorError?.stage,camera.stage??camera.timeline?.at(-1)?.stage,camera.kind,camera.businessCode,camera.decodeStage,
   video(camera.playback),camera.secondaryPlayback&&'副路 '+video(camera.secondaryPlayback)]),true],
 ];
 return <section className="diagnostic-summary">
  <h3>诊断摘要</h3>
  <dl>{rows.map(([label,value,mono])=>
   <div key={label}><dt>{label}</dt><dd className={mono&&value&&value!=='—'?'is-mono':undefined}>{value||'—'}</dd></div>)}
  </dl>
 </section>;
}

function Review({item,refresh,back}:{item:Item;refresh:()=>void;back:()=>void}){
 const [status,set]=useState(item.status),[error,fail]=useState(''),[busy,setBusy]=useState(false);
 const [search,query]=useState(''),[copy,setCopy]=useState('');
 const [selected, setSelected] = useState(() => new Set(item.publicImages?.map(image => image.slot)));
 const shots = new Map(item.publicImages?.map(image => [image.slot, image.image]));
 item.images?.forEach((image, slot) => shots.set(slot, image));
 const raw=JSON.stringify(item.snapshot,null,2)??'';
 const isPublic=published.includes(status);
 async function save(e:FormEvent<HTMLFormElement>){
  e.preventDefault();
  const form=new FormData(e.currentTarget);
  if (form.has('published')) {
   const message = selected.size
    ? '确认发布正文和 ' + selected.size + ' 张截图？请核对图中可见的个人信息。'
    : '确认发布这条反馈？';
   if (!confirm(message)) return;
  }
  setBusy(true);fail('');
  try{
   await api('reports/'+item.number,'PATCH',{
    product:form.get('product'),summary:form.get('summary'),reply:form.get('reply'),version:form.get('version'),
    notes:form.get('notes')??'',duplicateOf:form.get('duplicateOf')??'',status,published:form.has('published'),
    revision:item.revision,publicImageIndices:[...selected].sort((a,b) => a-b)
   });
   refresh();
  }catch(err){fail((err as Error).message);}finally{setBusy(false);}
 }
 async function remove(privateOnly:boolean){
  if(!confirm(privateOnly?'永久删除原文、原始截图、参数和内部备注？已审核图片将保留。':'永久删除整条反馈及其公开记录？'))return;
  setBusy(true);fail('');
  try{await api('reports/'+item.number+'?private='+privateOnly,'DELETE',{});privateOnly?refresh():back();}
  catch(err){fail((err as Error).message);}finally{setBusy(false);}
 }
 return <div className="admin-detail-grid">
  <div className="admin-detail-main">
   <History item={item}/>
   <section className="feedback-panel admin-private-card stack">
    <div className="admin-card-head">
     <h2><span className="admin-head-icon"><AdminGlyph name="lock"/></span>原始反馈</h2>
     <span className="admin-private-badge">仅管理员可见</span>
    </div>
    {item.description && <div className="admin-raw-desc"><span className="admin-sub-label">用户原始描述</span><p>{item.description}</p></div>}
    {!!shots.size && <div className="admin-shots-section">
     <div className="admin-sub-bar">
      <span className="admin-sub-label">附件截图（{shots.size} 张）</span>
      <span className="admin-shots-hint">已允许公开 {selected.size} 张</span>
     </div>
     <div className="review-images">{[...shots].sort(([a],[b]) => a-b).map(([slot,image]) =>
      <div className={'review-image'+(selected.has(slot)?' is-approved':'')} key={slot}>
       <details><summary><AdminGlyph name="image"/><span>截图 {slot+1}</span></summary>
        <div className="review-image-frame"><img src={'data:image/jpeg;base64,'+image} alt={'截图 '+(slot+1)}/></div>
       </details>
       <label className="review-image-toggle"><input type="checkbox" checked={selected.has(slot)} disabled={busy} onChange={event => {
        const next = new Set(selected);
        if (event.target.checked) next.add(slot);
        else next.delete(slot);
        setSelected(next);
       }}/> 允许随公开详情展示</label>
      </div>)}</div>
    </div>}
    {item.snapshot?<>{(item.snapshot as Brief).schemaVersion===2&&<DiagnosticSummary data={item.snapshot as Brief}/>}
     <div className="admin-json-section">
      <div className="bar admin-json-bar">
       <label className="feedback-search"><AdminGlyph name="search"/>
        <input type="search" placeholder="筛选参数行" aria-label="筛选参数行" value={search} onChange={e=>query(e.target.value)}/>
       </label>
       <button type="button" className="admin-copy-btn" onClick={async()=>{try{await navigator.clipboard.writeText(raw);setCopy('已复制');}catch{setCopy('请手动复制');}}}>{copy||'复制 JSON'}</button>
      </div>
      <pre>{search?raw.split('\n').filter(line=>line.toLowerCase().includes(search.toLowerCase())).join('\n')||'无匹配参数':raw}</pre>
     </div>
    </>:<p className="admin-muted-copy">原始反馈已清除。</p>}
   </section>
  </div>
  <aside className="admin-detail-aside">
   <form className="feedback-panel admin-review-form stack" onSubmit={save}>
    <div className="admin-card-head">
     <h2>审核与处理</h2>
     <AdminBadge status={status}/>
    </div>
    <div className="admin-field-row">
     <label className="admin-field">处理状态
      <span className="admin-select-wrap">
       <select value={status} onChange={e=>set(e.target.value)}>{options(statuses)}</select>
       <AdminGlyph name="down"/>
      </span>
     </label>
     <label className="admin-field">修复版本
      <input name="version" placeholder="例如 0.1.10" defaultValue={item.version}/>
     </label>
    </div>
    {status==='duplicate'&&<label className="admin-field">合并至反馈编号
     <input name="duplicateOf" required pattern="[A-F0-9]{12}" placeholder="12位大写编号" defaultValue={item.duplicateOf}/>
    </label>}
    <div className="admin-form-section">
     <h3>公开信息</h3>
     <label className="admin-field">产品名称<input name="product" maxLength={80} placeholder="面向官网展示的设备名称" defaultValue={item.product}/></label>
     <label className="admin-field">公开正文<textarea name="summary" maxLength={500} placeholder="脱敏后的问题描述摘要" defaultValue={item.summary}/></label>
     <label className="admin-field">处理回复<textarea name="reply" maxLength={1200} placeholder="展示在官网详情页的处理进展与回复" defaultValue={item.reply}/></label>
    </div>
    {item.snapshot!==undefined&&<label className="admin-field">内部备注
     <textarea name="notes" maxLength={2000} placeholder="仅管理员可见的排查记录" defaultValue={item.notes}/>
    </label>}
    {isPublic&&<label className="admin-publish-toggle">
     <input name="published" type="checkbox" defaultChecked={!!item.published}/>
     <span><strong>在官网公开</strong><small>勾选后将在公开反馈看板展示脱敏正文与回复</small></span>
    </label>}
    <p role="alert" className="admin-alert">{error}</p>
    <div className="bar admin-form-actions">
     <button className="primary" disabled={busy}>{busy?'保存中…':'保存'}</button>
    </div>
    <div className="admin-danger-zone">
     {item.snapshot!==undefined&&<button type="button" className="admin-secondary-btn" disabled={busy} onClick={()=>remove(true)}>清除原始资料</button>}
     <button type="button" className="danger" disabled={busy} onClick={()=>remove(false)}>删除整条</button>
    </div>
   </form>
  </aside>
 </div>;
}
const options=(values:Record<string,string>)=>Object.entries(values).map(([id,s])=><option key={id} value={id}>{s}</option>);

function FeedbackAdmin() {
 const [auth,setAuth] = useState<boolean|null>(null);
 const [q,query] = useState('');
 const [category,setCategory] = useState('');
 const [status,setStatus] = useState('');
 const [page,setPage] = useState(1);
 const [id,setId] = useState(location.hash.slice(1));
 const [data,setData] = useState<{items:Item[];total:number;counts?:Record<string,number>}>();
 const [item,setItem] = useState<Item>();
 const [error,fail] = useState('');
 const [sequence,setSequence] = useState(0);
 const refresh = () => setSequence(n => n+1);
 const back = () => { location.hash = ''; };
 const filtered = !!(q.trim() || category || status);

 useEffect(() => {
  api<{csrf:string}>('session').then(result => { csrf = result.csrf; setAuth(true); }).catch(() => setAuth(false));
  const update = () => { setId(location.hash.slice(1)); window.scrollTo(0,0); };
  window.addEventListener('hashchange',update);
  return () => window.removeEventListener('hashchange',update);
 }, []);

 useEffect(() => {
  if (!auth) return;
  const abort = new AbortController();
  fail('');
  if (id) setItem(undefined);
  const timer = setTimeout(async () => {
   try {
    if (id) {
     const detail = await api<Item>('reports/'+encodeURIComponent(id),'GET',undefined,abort.signal);
     if (!abort.signal.aborted) setItem(detail);
    } else {
     const parameters = new URLSearchParams({q,category,status,page:String(page)});
     const result = await api<NonNullable<typeof data>>('reports?'+parameters,'GET',undefined,abort.signal);
     if (abort.signal.aborted) return;
     if (page > 1 && (page-1)*20 >= result.total) setPage(Math.max(1,Math.ceil(result.total/20)));
     else setData(result);
    }
   } catch(err) {
    if (!abort.signal.aborted) fail((err as Error).message);
   }
  },q&&!id?200:0);
  return () => {clearTimeout(timer);abort.abort();};
 },[auth,id,q,category,status,page,sequence]);

 async function logout(){
  try {
   await api('session','DELETE',{});
   location.replace('/feedback/admin/');
  } catch {
   fail('退出失败，请重试');
  }
 }

 const loading = <p className="feedback-loading" role="status">加载中…</p>;
 const pendingCount = data?.counts?.pending ?? 0;

 return <div className={'feedback-admin'+(id?' showing-detail':'')}>
  <header className="site-header admin-site-header">
   <div className="shell nav-shell">
    <a href="/" className="logo"><img src="/app-icon.png" width="30" height="30" alt=""/><span>米家 Desktop</span></a>
    <span className="admin-role-pill">管理后台</span>
    {auth&&<nav className="desktop-nav admin-nav" aria-label="后台导航">
     <a href="/feedback/admin/" aria-current="page" onClick={e=>{if(id){e.preventDefault();back();}}}>反馈管理</a>
     <a href="/feedback/" target="_blank" rel="noreferrer">公开看板</a>
     <a href="/">返回官网</a>
    </nav>}
    <div className="header-actions">
     <ThemeToggle/>
     {auth&&<button type="button" className="admin-logout-btn" onClick={logout}>
      <AdminGlyph name="logout"/><span>退出</span>
     </button>}
    </div>
   </div>
  </header>
  <main className="shell admin-main">
   {auth===false ? <Login ready={() => setAuth(true)}/> : auth===null ? loading : id ? <>
    <div className="detail-toolbar">
     <button className="back-link" type="button" onClick={back}><AdminGlyph name="left"/>全部反馈</button>
     {item?.number===id&&<div className="admin-detail-badges">
      <span className="category-label">{categories[item.category]}</span>
      <code>#{item.number}</code>
      <span className={'admin-vis-pill '+(item.published?'is-public':'is-private')}>{item.published?'官网已公开':'仅后台可见'}</span>
      {!!item.published&&<a className="admin-public-link" href={'/feedback/#'+item.number} target="_blank" rel="noreferrer">
       查看公开页<AdminGlyph name="external"/>
      </a>}
     </div>}
    </div>
    {error ? <div className="feedback-panel feedback-loading" role="alert">{error}{' '}<button type="button" onClick={refresh}>重试</button></div>
     : item?.number===id ? <Review key={item.number+':'+item.revision} item={item} refresh={refresh} back={back}/> : loading}
   </> : <>
    <div className="admin-page-head">
     <div>
      <h1>反馈管理</h1>
      <p className="admin-page-sub">
       {data?.counts
        ? `共 ${data.counts.all ?? 0} 条反馈 · 待审核 ${pendingCount} · 处理中 ${data.counts.processing ?? 0} · 已解决 ${data.counts.resolved ?? 0}`
        : '管理用户提交的设备问题、脱敏诊断与公开回复'}
      </p>
     </div>
     <div className="admin-head-actions">
      {pendingCount>0&&status!=='pending'&&<button type="button" className="admin-pending-pill" onClick={()=>{setStatus('pending');setPage(1);}}>
       <span className="status-dot" aria-hidden="true"/>{pendingCount} 条待审核
      </button>}
      <button type="button" className="admin-refresh-btn" onClick={refresh}>
       <AdminGlyph name="refresh"/><span>刷新</span>
      </button>
     </div>
    </div>
    <section className="feedback-panel feedback-board admin-board">
     <div className="public-filters">
      <AdminStatusTabs status={status} counts={data?.counts} onSelect={value => { setStatus(value); setPage(1); }}/>
      <div className="search-filters">
       <label className="feedback-search">
        <AdminGlyph name="search"/>
        <input type="search" value={q} maxLength={100} placeholder="搜索产品、型号或编号" aria-label="搜索反馈"
         onChange={e => {query(e.target.value);setPage(1);}}/>
       </label>
       <div className="filter-select">
        <select value={category} aria-label="问题类型" onChange={e => {setCategory(e.target.value);setPage(1);}}>
         <option value="">全部类型</option>{options(categories)}
        </select>
        <AdminGlyph name="down"/>
       </div>
       <div className="category-tabs" role="group" aria-label="问题类型">
        {Object.entries({'': '全部类型', ...categories}).map(([value, label]) =>
         <button type="button" key={value} aria-pressed={category === value} onClick={() => {
          setCategory(value); setPage(1);
         }}>{label}</button>)}
       </div>
      </div>
     </div>
     {error ? <div className="feedback-loading" role="alert">{error}{' '}<button type="button" onClick={refresh}>重试</button></div>
      : data ? data.items.length ? <ul className="report-list">
       {data.items.map(row => <li key={row.number}>
        <a href={'#'+row.number} className="report-row admin-report-row">
         <DeviceCategoryIcon model={row.model} product={row.product} icon={row.deviceIcon}/>
         <div className="report-copy">
          <p className="report-excerpt">{row.summary||row.product||categories[row.category]}</p>
          <div className="report-device">
           <span>{row.product||row.model}</span>
           <code>{row.model}</code>
           {row.version&&<span className="admin-version-chip">v{row.version}</span>}
          </div>
         </div>
         <div className="report-meta">
          <span className="category-label">{categories[row.category]}</span>
          <AdminDate seconds={row.updated}/>
          <code>#{row.number}</code>
          <span className={'admin-vis-pill '+(row.published?'is-public':'is-private')}>{row.published?'已公开':'未公开'}</span>
         </div>
         <div className="report-state">
          <AdminBadge status={row.status}/>
          <AdminGlyph name="right"/>
         </div>
        </a>
       </li>)}
      </ul> : <div className="feedback-empty">
       <span><AdminGlyph name="inbox"/></span>
       <h2>{filtered?'暂无匹配结果':'暂无反馈记录'}</h2>
      </div> : loading}
     {!error&&data&&data.total>20&&<div className="feedback-pages">
      <button type="button" disabled={page<=1} onClick={()=>setPage(page-1)}>上一页</button>
      <span>{page} / {Math.ceil(data.total/20)}</span>
      <button type="button" disabled={page*20>=data.total} onClick={()=>setPage(page+1)}>下一页</button>
     </div>}
    </section>
   </>}
  </main>
 </div>;
}

const adminRoute = /^\/feedback\/admin(?:\/|$)/.test(location.pathname);
const english = !adminRoute && new URLSearchParams(location.search).get('lang') === 'en';
document.documentElement.lang = english ? 'en' : 'zh-CN';
document.title = (adminRoute ? '反馈管理' : english ? 'Device feedback' : '设备问题反馈') + ' · 米家 Desktop';
createRoot(document.getElementById('root')!).render(adminRoute ? <FeedbackAdmin/> : <FeedbackPublic/>);
