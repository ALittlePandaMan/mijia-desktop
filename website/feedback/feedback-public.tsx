import {useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode} from 'react';
import ThemeToggle from '../app/theme-toggle';
import {repository} from '../app/windows-release';
import {DeviceCategoryIcon} from './device-category-icon';

const en = new URLSearchParams(location.search).get('lang') === 'en';
const t = (zh: string, english: string) => en ? english : zh;
function ReportDate({seconds}: {seconds: number}) {
  const date = new Date(seconds * 1000);
  const pad = (value: number) => String(value).padStart(2, '0');
  const day = `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  return <time dateTime={day}>{day}</time>;
}

const categoryLabels = {
  connection: t('连接异常', 'Connection'),
  function: t('功能异常', 'Malfunction'),
  missing: t('功能缺失', 'Missing feature'),
  other: t('其他', 'Other'),
};
const statusLabels = {
  all: t('全部', 'All'),
  processing: t('处理中', 'In progress'),
  confirmed: t('已确认', 'Confirmed'),
  resolved: t('已解决', 'Resolved'),
  unsupported: t('暂不支持', 'Unsupported'),
};

type Status = keyof typeof statusLabels;
type ReportStatus = Exclude<Status, 'all'>;
type Category = keyof typeof categoryLabels;
type Report = {
  number: string;
  product: string;
  model: string;
  deviceIcon?: string;
  summary: string;
  category: Category;
  status: ReportStatus;
  created: number;
  updated: number;
};
type Detail = Report & {
  reply: string;
  replyUpdated?: number;
  history: {status: ReportStatus; updated: number}[];
  images?: string[];
};
type Page = {items: Report[]; total: number; counts: Record<Status, number>};

const home = en ? '/en/' : '/';
const feedback = en ? '/feedback/?lang=en' : '/feedback/';
const readNumber = () => /^#[A-F0-9]{12}$/.test(location.hash) ? location.hash.slice(1) : '';
const imageSrc = (image: string) => 'data:image/jpeg;base64,' + image;

async function read<T>(path: string, abort: AbortSignal): Promise<T> {
  const response = await fetch('/api/feedback/v1/public/reports' + path, {
    signal: AbortSignal.any([abort, AbortSignal.timeout(15000)]),
    credentials: 'omit',
    cache: 'no-store',
    redirect: 'error',
  });
  if (!response.ok) {
    throw Error(response.status === 404 ? t('该反馈不可查看。', 'This report is unavailable.')
      : t('暂时无法加载。', 'Unable to load.'));
  }
  return response.json();
}

const glyphs = {
  globe: 'M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20M2 12h20M12 2a15 15 0 0 1 0 20 15 15 0 0 1 0-20',
  search: 'M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16Zm6-2 4 4',
  github: 'M9 22v-3c-4 1.2-4-2-6-2.5M15 22v-3.9c0-1.1-.3-1.8-.9-2.3 3-.3 6-1.5 6-6.6 0-1.4-.5-2.5-1.3-3.4.1-.4.6-1.8-.1-3.6 0 0-1.1-.4-3.7 1.3a13 13 0 0 0-6 0C6.4 1.8 5.3 2.2 5.3 2.2c-.7 1.8-.2 3.2-.1 3.6A4.9 4.9 0 0 0 4 9.2c0 5.1 3 6.3 6 6.6-.6.5-1 1.2-1 2.3V19',
  down: 'm6 9 6 6 6-6',
  check: 'm4 12 5 5L20 6',
  message: 'M21 16a2 2 0 0 1-2 2H7l-5 4V5a2 2 0 0 1 2-2h15a2 2 0 0 1 2 2z',
  expand: 'M14 4h6v6m0-6-6 6M4 14v6h6m-6 0 6-6',
  right: 'm9 6 6 6-6 6',
  left: 'm12 5-7 7 7 7M5 12h14',
  close: 'm6 6 12 12M18 6 6 18',
  inbox: 'M2 12l4-8h12l4 8v6a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2zM2 12h6l2 3h4l2-3h6',
};

function Glyph({name}: {name: keyof typeof glyphs}) {
  return <svg className="feedback-icon" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.75"
    fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={glyphs[name]}/></svg>;
}

function Header({number}: {number: string}) {
  return <header className="site-header"><div className="feedback-shell nav-shell">
    <a href={home} className="logo"><img src="/app-icon.png" width="30" height="30" alt=""/>米家 Desktop</a>
    <nav className="site-links" aria-label={t('主导航', 'Main navigation')}>
      <a href={home}>{t('首页', 'Home')}</a>
      <a href={home + '#features'}>{t('功能亮点', 'Features')}</a>
      <a href="/demo/">{t('在线演示', 'Live Demo')}</a>
      <a href={feedback} aria-current="page">{t('问题反馈', 'Feedback')}</a>
    </nav>
    <div className="nav-actions">
      <a className="language-link" href={(en ? '/feedback/' : '/feedback/?lang=en') + (number ? '#' + number : '')}
        hrefLang={t('en', 'zh-CN')} aria-label={t('English', '简体中文')}>
        <Glyph name="globe"/><span className="language-full">{t('English', '简体中文')}</span>
        <span className="language-short" aria-hidden="true">{t('EN', '中')}</span>
      </a>
      <ThemeToggle locale={en ? 'en' : 'zh-CN'}/>
      <a className="github-link" href={repository} aria-label="GitHub">
        <Glyph name="github"/>
      </a>
    </div>
  </div></header>;
}

function Badge({status, detail = false}: {status: ReportStatus; detail?: boolean}) {
  return <span className={'feedback-status ' + status}>
    {detail && status === 'resolved' ? <Glyph name="check"/> : <span className="status-dot" aria-hidden="true"/>}
    {statusLabels[status]}
  </span>;
}

function ReportRow({item, onOpen}: {item: Report; onOpen: (event: MouseEvent) => void}) {
  return <li><a className="report-row" href={'#' + item.number} onClick={onOpen}>
    <DeviceCategoryIcon model={item.model} product={item.product} icon={item.deviceIcon}/>
    <div className="report-copy">
      <p className="report-excerpt">{item.summary}</p>
      <div className="report-device"><span>{item.product || item.model}</span><code>{item.model}</code></div>
    </div>
    <div className="report-meta">
      <span className="category-label">{categoryLabels[item.category]}</span>
      <ReportDate seconds={item.created}/><code>#{item.number}</code>
    </div>
    <div className="report-state"><Badge status={item.status}/><Glyph name="right"/></div>
  </a></li>;
}

function Empty({filtered}: {filtered: boolean}) {
  return <div className="feedback-empty">
    <span><Glyph name="inbox"/></span>
    <h2>{filtered ? t('暂无匹配结果', 'No matching reports') : t('暂无公开反馈', 'No public feedback')}</h2>
  </div>;
}

function Screenshots({images}: {images: string[]}) {
  const [index, setIndex] = useState(0);
  const dialog = useRef<HTMLDialogElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const select = (delta: number) => setIndex(i => (i + delta + images.length) % images.length);
  const label = (i: number) => t('截图 ' + (i + 1), 'Screenshot ' + (i + 1));
  return <>
    <div className="screenshot-grid">
      {images.map((image, i) => <button key={i} type="button" onClick={event => {
        opener.current = event.currentTarget;
        setIndex(i);
        dialog.current?.showModal();
      }} aria-label={t('放大' + label(i), 'Enlarge ' + label(i))}>
        <img src={imageSrc(image)} alt={label(i)}/>
        <span className="expand-icon"><Glyph name="expand"/></span>
      </button>)}
    </div>
    <dialog className="feedback-lightbox" ref={dialog} aria-label={t('查看截图', 'View screenshot')}
      onClose={() => opener.current?.focus()} onClick={event => {
        if (event.target === event.currentTarget) dialog.current?.close();
      }} onKeyDown={event => {
        if (event.key === 'ArrowLeft') select(-1);
        if (event.key === 'ArrowRight') select(1);
      }}>
      <div className="lightbox-inner">
        <div className="lightbox-bar">
          <span aria-live="polite">{index + 1} / {images.length}</span>
          <button type="button" autoFocus aria-label={t('关闭', 'Close')} onClick={() => dialog.current?.close()}>
            <Glyph name="close"/>
          </button>
        </div>
        <img src={imageSrc(images[index])} alt={label(index)}/>
        {images.length > 1 && <div className="lightbox-pages">
          <button type="button" onClick={() => select(-1)}>{t('上一张', 'Previous')}</button>
          <button type="button" onClick={() => select(1)}>{t('下一张', 'Next')}</button>
        </div>}
      </div>
    </dialog>
  </>;
}

function ReportDetail({item, back}: {item: Detail; back: ReactNode}) {
  const timeline = item.history.filter((step, i, all) => step.status !== all[i - 1]?.status).reverse();
  return <div className="detail-layout">
    <div className="detail-toolbar">{back}<div><span className="category-label">{categoryLabels[item.category]}</span>
      <code>#{item.number}</code></div></div>
    <article className="feedback-panel report-detail">
      <div className="detail-device">
        <DeviceCategoryIcon model={item.model} product={item.product} icon={item.deviceIcon}/>
        <div className="detail-name"><h1>{item.product || item.model}</h1>
          <div className="report-device"><code>{item.model}</code><ReportDate seconds={item.created}/></div>
        </div>
        <Badge status={item.status} detail/>
      </div>
      <div className="detail-body">
        {!!item.images?.length && <Screenshots images={item.images}/>}
        <p>{item.summary}</p>
      </div>
    </article>
    <div className={'detail-lower' + (item.reply ? ' has-reply' : '')}>
      {item.reply && <section className="feedback-panel detail-reply">
        <div>
          <h2><span><Glyph name="message"/></span>{t('处理回复', 'Reply')}</h2>
          <ReportDate seconds={item.replyUpdated || item.updated}/>
        </div>
        <p>{item.reply}</p>
      </section>}
      <section className="feedback-panel feedback-progress">
        <h2>{t('处理进度', 'Progress')}</h2>
        <ol>{timeline.map(({status, updated}, i) => <li key={i} className={status}>
          <span className="step-marker" aria-hidden="true">
            {status === 'resolved' ? <Glyph name="check"/> : <span className="status-dot"/>}
          </span>
          <span>{statusLabels[status]}</span><ReportDate seconds={updated}/>
        </li>)}</ol>
      </section>
    </div>
  </div>;
}

export default function FeedbackPublic() {
  const [number, setNumber] = useState(readNumber);
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState('');
  const [status, setStatus] = useState<Status>('all');
  const [page, setPage] = useState(1);
  const [list, setList] = useState<{key: string; data: Page}>();
  const [totals, setTotals] = useState<{key: string; counts: Page['counts']}>();
  const [detail, setDetail] = useState<Detail>();
  const [failure, setFailure] = useState<{key: string; message: string}>();
  const [reload, retry] = useState(0);
  const scroll = useRef<number | null>(null);
  const opening = useRef(false);
  const focusedReport = useRef<string | null>(null);
  const search = new URLSearchParams({q: query.trim(), category, status: status === 'all' ? '' : status, page: String(page)});
  const totalsKey = new URLSearchParams({q: query.trim(), category}).toString();
  const counts = totals?.key === totalsKey ? totals.counts : undefined;
  const listKey = '?' + search.toString();
  const key = number ? '/' + number : listKey;
  const data = list?.key === listKey ? list.data : undefined;
  const item = detail?.number === number ? detail : undefined;
  const error = failure?.key === key ? failure.message : '';
  const filtered = !!(query.trim() || category || status !== 'all');
  const emptyBoard = !!data && !data.counts?.all && !filtered && !data.total;

  useEffect(() => {
    const update = () => {
      const next = readNumber();
      if (!next) opening.current = false;
      setDetail(undefined);
      setNumber(next);
    };
    window.addEventListener('hashchange', update);
    return () => window.removeEventListener('hashchange', update);
  }, []);

  useEffect(() => {
    const abort = new AbortController();
    setFailure(undefined);
    const timer = setTimeout(async () => {
      try {
        if (number) {
          const next = await read<Detail>(key, abort.signal);
          if (!abort.signal.aborted) setDetail(next);
        } else {
          const next = await read<Page>(key, abort.signal);
          if (abort.signal.aborted) return;
          if (page > 1 && (page - 1) * 20 >= next.total) {
            setPage(Math.max(1, Math.ceil(next.total / 20)));
          } else {
            setList({key, data: next});
            setTotals({key: totalsKey, counts: next.counts});
          }
        }
      } catch (err) {
        if (!abort.signal.aborted) setFailure({key, message: (err as Error).message});
      }
    }, number || !query ? 0 : 180);
    return () => { clearTimeout(timer); abort.abort(); };
  }, [key, number, page, query, reload, totalsKey]);

  useLayoutEffect(() => {
    if (number) {
      window.scrollTo(0, 0);
    } else if (data && scroll.current !== null) {
      window.scrollTo(0, scroll.current);
      if (focusedReport.current) {
        document.querySelector<HTMLAnchorElement>('.report-row[href="#' + focusedReport.current + '"]')?.focus({preventScroll: true});
      }
      scroll.current = null;
    }
  }, [number, data]);

  function rememberList(event: MouseEvent, id: string) {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    scroll.current = window.scrollY;
    focusedReport.current = id;
    opening.current = true;
  }

  const back = <a className="back-link" href={feedback} onClick={event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    if (opening.current) window.history.back();
    else {
      window.history.replaceState(null, '', feedback);
      setDetail(undefined);
      setNumber('');
    }
  }}><Glyph name="left"/>{t('全部反馈', 'All feedback')}</a>;
  const loading = <p className="feedback-loading" role="status">{t('加载中…', 'Loading…')}</p>;
  const errorMessage = <div className="feedback-loading" role="alert">{error}{' '}
    <button type="button" onClick={() => retry(n => n + 1)}>{t('重试', 'Retry')}</button></div>;

  return <div className={'public-feedback' + (number ? ' showing-detail' : '')} lang={en ? 'en' : 'zh-CN'}>
    <Header number={number}/>
    <main className="feedback-shell feedback-main">
      {number ? error ? <>{back}{errorMessage}</> : item ? <ReportDetail key={number} item={item} back={back}/>
        : <>{back}{loading}</> : <>
        <h1>{t('设备问题反馈', 'Device feedback')}</h1>
        <section className="feedback-panel feedback-board">
          <div className={'public-filters' + (emptyBoard ? ' filters-empty' : '')}>
            {!emptyBoard && <div className="status-scroll">
              <div className="status-tabs" role="group" aria-label={t('状态', 'Status')}>
                {Object.entries(statusLabels).map(([value, label]) =>
                  <button type="button" key={value} className={value} aria-pressed={status === value} onClick={() => {
                    setStatus(value as Status); setPage(1);
                  }}>
                    {value !== 'all' && <span className="status-dot" aria-hidden="true"/>}
                    {label}<span className="status-count">{counts?.[value as Status] ?? '—'}</span>
                  </button>)}
              </div>
            </div>}
            <div className="search-filters">
              <label className="feedback-search"><Glyph name="search"/>
                <input type="search" value={query} maxLength={100} placeholder={t('搜索产品、型号或编号', 'Search product, model or number')}
                  aria-label={t('搜索反馈', 'Search feedback')} onChange={event => { setQuery(event.target.value); setPage(1); }}/>
              </label>
              <div className="filter-select">
                <select className="compact-category" value={category} aria-label={t('问题类型', 'Category')}
                  onChange={event => { setCategory(event.target.value); setPage(1); }}>
                  <option value="">{t('全部类型', 'All categories')}</option>
                  {Object.entries(categoryLabels).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
                </select>
                <Glyph name="down"/>
              </div>
              {emptyBoard ? <div className="filter-select">
                <select className="empty-status" value={status} aria-label={t('状态', 'Status')}
                  onChange={event => { setStatus(event.target.value as Status); setPage(1); }}>
                  {Object.entries(statusLabels).map(([value, label]) => <option key={value} value={value}>
                    {value === 'all' ? t('全部状态', 'All statuses') : label}
                  </option>)}
                </select>
                <Glyph name="down"/>
              </div> : <div className="category-tabs" role="group" aria-label={t('问题类型', 'Category')}>
                {Object.entries({'': t('全部类型', 'All categories'), ...categoryLabels}).map(([value, label]) =>
                  <button type="button" key={value} aria-pressed={category === value} onClick={() => {
                    setCategory(value); setPage(1);
                  }}>{label}</button>)}
              </div>}
            </div>
          </div>
          {error ? errorMessage : data ? data.items.length
            ? <ul className="report-list">{data.items.map(row => <ReportRow key={row.number} item={row}
                onOpen={event => rememberList(event, row.number)}/>)}</ul>
            : <Empty filtered={filtered}/> : loading}
          {!!data && data.total > 20 && <div className="feedback-pages">
            <button type="button" disabled={page <= 1} onClick={() => setPage(n => n - 1)}>{t('上一页', 'Previous')}</button>
            <span>{page} / {Math.ceil(data.total / 20)}</span>
            <button type="button" disabled={page * 20 >= data.total} onClick={() => setPage(n => n + 1)}>{t('下一页', 'Next')}</button>
          </div>}
        </section>
      </>}
    </main>
  </div>;
}
