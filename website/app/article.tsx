import type {Metadata} from 'next';
import {notFound} from 'next/navigation';
import DownloadPage from './download-page';
import {homepage, englishPage} from './seo';
import {siteAsset} from './site-path';
import type {SiteLocale} from './site-header';
import Icon from './site-icon';
import {slugs, topic, type Slug} from './topics';
import {releaseNotes} from './notes';
import {releasesPage} from './windows-release';
import ArticleShell from './article-shell';
import './article.css';

function History({en}: {en:boolean}) {
  return releaseNotes(en).map(({version,date,notes}) => <section key={version} id={'v'+version} className="article-section">
    <h2><a href={releasesPage+'/tag/v'+version}>v{version}</a> <time dateTime={date}>{date}</time></h2>
    {notes.map((line,i) => line.startsWith('### ') ? <h3 key={i}>{line.slice(4)}</h3>
      : <p key={i}>{line.replace(/^- /,'')}</p>)}
    {en && <a lang="zh-CN" href={siteAsset('changelog/#v'+version)}>完整中文日志 →</a>}
  </section>);
}

type Props = {params: Promise<{slug:string}>};
function validated(value:string): Slug {
  const slug = slugs.find(id => id === value);
  if (!slug) notFound();
  return slug;
}

export function articlePage(locale:SiteLocale) {
  const en = locale === 'en';
  const root = en ? englishPage : homepage;
  const href = (path:string) => siteAsset((en ? 'en/' : '') + path);
  return {
    generateStaticParams: () => slugs.map(slug => ({slug})),
    async generateMetadata({params}:Props):Promise<Metadata> {
      const slug = validated((await params).slug);
      const item = topic(slug,locale);
      const title = en && item.title.includes('Mijia Desktop') ? item.title : item.title+' · Mijia Desktop';
      const url = root+slug+'/';
      const images = [homepage+'social-preview.png'];
      return {
        title, description:item.description, robots:{index:true,follow:true},
        alternates:{canonical:url, languages:{
          'zh-CN':homepage+slug+'/', en:englishPage+slug+'/', 'x-default':homepage+slug+'/',
        }},
        openGraph:{type:'website',url,title,description:item.description,images,locale:en?'en_US':'zh_CN'},
        twitter:{card:'summary_large_image',title,description:item.description,images},
      };
    },
    async Page({params}:Props) {
      const slug = validated((await params).slug);
      const {title,description,icon,sections} = topic(slug,locale);
      const url = root+slug+'/';
      const homeLabel = en ? 'Mijia Desktop' : '米家桌面版';
      const data = {'@context':'https://schema.org','@graph':[
        {'@type':'WebPage','@id':url,url,name:title,description,inLanguage:locale,
          about:{'@id':homepage+'#software'},isPartOf:{'@id':homepage+'#website'},breadcrumb:{'@id':url+'#breadcrumbs'}},
        {'@type':'BreadcrumbList','@id':url+'#breadcrumbs',itemListElement:[
          {'@type':'ListItem',position:1,name:homeLabel,item:root},
          {'@type':'ListItem',position:2,name:title,item:url},
        ]},
      ]};
      return <ArticleShell locale={locale} slug={slug}>
        <script type="application/ld+json" dangerouslySetInnerHTML={{__html:JSON.stringify(data).replace(/</g,'\\u003c')}}/>
        {slug === 'download' ? <DownloadPage en={en}/> : <>
        <article>
          <a className="article-brand" href={href('')}><Icon name={icon}/>{homeLabel}</a>
          <h1>{title}</h1>
          <p className="article-lead">{description}</p>
          {slug==='changelog' && <History en={en}/>}
          {sections.map(([heading,text]) => <section key={heading} className="article-section">
            <h2>{heading}</h2><p>{text}</p>
          </section>)}
        </article>
        <nav className="article-links" aria-label={en ? 'Related pages' : '相关页面'}>
          {slugs.filter(id=>id!==slug).map(id=><a key={id} href={href(id+'/')}>{topic(id,locale).title}<Icon name="arrow"/></a>)}
        </nav>
        </>}
      </ArticleShell>;
    },
  };
}
