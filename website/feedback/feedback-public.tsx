import {useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode} from 'react';
import SiteHeader from '../app/site-header';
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
  search: 'M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16Zm6-2 4 4',
  down: 'm6 9 6 6 6-6',
  check: 'm4 12 5 5L20 6',
  message: 'M21 16a2 2 0 0 1-2 2H7l-5 4V5a2 2 0 0 1 2-2h15a2 2 0 0 1 2 2z',
  right: 'm9 6 6 6-6 6',
  left: 'm12 5-7 7 7 7M5 12h14',
  close: 'm6 6 12 12M18 6 6 18',
  inbox: 'M2 12l4-8h12l4 8v6a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2zM2 12h6l2 3h4l2-3h6',
};

function Glyph({name}: {name: keyof typeof glyphs}) {
  return <svg className="feedback-icon" viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.75"
    fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={glyphs[name]}/></svg>;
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

function StatusTabs({status, counts, onSelect}: {
  status: Status;
  counts?: Page['counts'];
  onSelect: (value: Status) => void;
}) {
  const track = useRef<HTMLDivElement>(null);
  const indicator = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const group = track.current!;
    const pill = indicator.current!;
    const selected = group.querySelector<HTMLButtonElement>('button[aria-pressed="true"]')!;
    const align = () => {
      const {left, width} = selected.getBoundingClientRect();
      pill.style.transform = `translateX(${left - group.getBoundingClientRect().left}px)`;
      pill.style.width = width + 'px';
    };
    align();
    // A new font or a wider count on an earlier tab also moves the selection.
    const observer = new ResizeObserver(align);
    group.querySelectorAll('button').forEach(button => observer.observe(button));
    return () => observer.disconnect();
  }, [status]);

  return <div className="status-scroll">
    <div ref={track} className="status-tabs" role="group" aria-label={t('状态', 'Status')}>
      {Object.entries(statusLabels).map(([value, label]) =>
        <button type="button" key={value} className={value} aria-pressed={status === value}
          onClick={() => onSelect(value as Status)}>
          {value !== 'all' && <span className="status-dot" aria-hidden="true"/>}
          {label}<span className="status-count">{counts?.[value as Status] ?? '—'}</span>
        </button>)}
      <span ref={indicator} className="status-indicator" aria-hidden="true"/>
    </div>
  </div>;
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
        <img key={index} src={imageSrc(images[index])} alt={label(index)}/>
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
  const [menu, setMenu] = useState(false);
  const [number, setNumber] = useState(readNumber);
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState('');
  const [status, setStatus] = useState<Status>('all');
  const [page, setPage] = useState(1);
  const [list, setList] = useState<{key: string; data: Page; page: number; filtered: boolean; offset: number}>();
  const filters = useRef<HTMLDivElement>(null);
  const [detail, setDetail] = useState<Detail>();
  const [failure, setFailure] = useState<{key: string; message: string}>();
  const [reload, retry] = useState(0);
  const scroll = useRef<number | null>(null);
  const opening = useRef(false);
  const focusedReport = useRef<string | null>(null);
  const search = new URLSearchParams({q: query.trim(), category, status: status === 'all' ? '' : status, page: String(page)});
  const listKey = '?' + search.toString();
  const key = number ? '/' + number : listKey;
  // Keep rows, counts and pagination from the same response until the next one is ready.
  const data = list?.data;
  const counts = data?.counts;
  const item = detail?.number === number ? detail : undefined;
  const error = failure?.key === key ? failure.message : '';
  const filtered = !!(query.trim() || category || status !== 'all');
  const refreshing = !!list && list.key !== listKey && !error;
  const emptyBoard = !!list && !list.data.counts?.all && !list.filtered && !list.data.total;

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
            // A shorter result must not push the visible filters back down the viewport.
            const offset = filters.current && filters.current.getBoundingClientRect().bottom > 0 ? window.scrollY : 0;
            setList({key, data: next, page, filtered, offset});
          }
        }
      } catch (err) {
        if (!abort.signal.aborted) setFailure({key, message: (err as Error).message});
      }
    }, number || !query ? 0 : 180);
    return () => { clearTimeout(timer); abort.abort(); };
  }, [key, number, page, query, reload, filtered]);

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

  return <div className={'public-feedback' + (number ? ' showing-detail' : '')} lang={en ? 'en' : 'zh-CN'}
    style={!number && list?.offset ? {minHeight: `calc(100dvh + ${list.offset}px)`} : undefined}>
    <SiteHeader locale={en ? 'en' : 'zh-CN'} feedbackHref={feedback} onFeedback menu={menu} setMenu={setMenu}
      languageHref={(en ? '/feedback/' : '/feedback/?lang=en') + (number ? '#' + number : '')}/>
    <main className="shell feedback-main" inert={menu} aria-label={t('问题反馈', 'Feedback')}>
      {number ? error ? <>{back}{errorMessage}</> : item ? <ReportDetail key={number} item={item} back={back}/>
        : <>{back}{loading}</> : <>
        <section className="feedback-panel feedback-board" aria-busy={refreshing}>
          <div ref={filters} className={'public-filters' + (emptyBoard ? ' filters-empty' : '')}>
            {!emptyBoard && <StatusTabs status={status} counts={counts} onSelect={value => {
              setStatus(value); setPage(1);
            }}/>}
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
            ? <ul key={list.key} className="report-list" inert={refreshing}>{data.items.map(row => <ReportRow key={row.number} item={row}
                onOpen={event => rememberList(event, row.number)}/>)}</ul>
            : <Empty filtered={list.filtered}/> : loading}
          {!error && list && list.data.total > 20 && <div className="feedback-pages" inert={refreshing}>
            <button type="button" disabled={list.page <= 1} onClick={() => setPage(n => n - 1)}>{t('上一页', 'Previous')}</button>
            <span>{list.page} / {Math.ceil(list.data.total / 20)}</span>
            <button type="button" disabled={list.page * 20 >= list.data.total} onClick={() => setPage(n => n + 1)}>{t('下一页', 'Next')}</button>
          </div>}
        </section>
      </>}
    </main>
  </div>;
}
