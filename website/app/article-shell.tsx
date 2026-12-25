'use client';

import {useState, type ReactNode} from 'react';
import SiteHeader, {type SiteLocale} from './site-header';
import SiteFooter from './site-footer';
import {siteAsset} from './site-path';

export default function ArticleShell({locale, slug, children}: {locale: SiteLocale; slug: string; children: ReactNode}) {
  const [menu, setMenu] = useState(false);
  const en = locale === 'en';
  const feedbackHref = siteAsset('feedback/') + (en ? '?lang=en' : '');
  return <div id="top" className={en ? 'locale-en' : undefined}>
    <a className="skip" href="#main">{en ? 'Skip to main content' : '跳到主要内容'}</a>
    <SiteHeader locale={locale} feedbackHref={feedbackHref} section={slug} menu={menu} setMenu={setMenu}
      languageHref={siteAsset((en ? '' : 'en/') + slug + '/')}/>
    <main id="main" className={slug === 'download' ? 'download-page' : 'article shell'} inert={menu}>{children}</main>
    <SiteFooter locale={locale} menu={menu} feedbackHref={feedbackHref} inner/>
  </div>;
}
