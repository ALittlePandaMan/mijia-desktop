'use client';

import {useEffect, useRef} from 'react';
import {siteAsset} from './site-path';
import Icon from './site-icon';
import ThemeToggle from './theme-toggle';
import {repository} from './windows-release';
import './site-header.css';

export type SiteLocale = 'zh-CN' | 'en';

export function guideHref(locale: SiteLocale) {
  return siteAsset(locale === 'en' ? 'en/guide/' : 'guide/');
}

type HeaderProps = {
  locale: SiteLocale;
  feedbackHref: string;
  languageHref: string;
  onFeedback?: boolean;
  section?: string;
  menu: boolean;
  setMenu: (open: boolean) => void;
};

export default function SiteHeader({locale, feedbackHref, languageHref, onFeedback, section, menu, setMenu}: HeaderProps) {
  const isEn = locale === 'en';
  const otherLocale = isEn ? 'zh-CN' : 'en';
  const language = isEn ? '简体中文' : 'English';
  const home = onFeedback ? (isEn ? '/en/' : '/') : section ? siteAsset(isEn ? 'en/' : '') : '';
  const links = [
    {label: isEn ? 'Overview' : '首页', href: home || '#top'},
    {label: isEn ? 'Features' : '功能亮点', href: home + '#features'},
    {label: isEn ? 'Live Demo' : '交互演示', href: onFeedback ? '/demo/' : home + '#showcase'},
    {label: isEn ? 'Smart Home MCP' : '智能家居 MCP', href: home + '#mcp'},
    {label: isEn ? 'User Guide' : '使用指南', href: guideHref(locale), current: section === 'guide'},
    {label: isEn ? 'Changelog' : '更新日志', href: siteAsset(isEn ? 'en/changelog/' : 'changelog/'), current: section === 'changelog'},
    {label: isEn ? 'Feedback' : '问题反馈', href: feedbackHref, current: onFeedback},
  ];
  const download = isEn ? 'Free Download' : '免费下载';
  const toggle = useRef<HTMLButtonElement>(null);
  const header = useRef<HTMLElement>(null);

  useEffect(() => {
    if (!menu) return;
    const node = header.current!;
    const root = document.documentElement, body = document.body;
    const rootOverflow = root.style.overflow, bodyOverflow = body.style.overflow;
    const desktop = matchMedia('(min-width:1024px)');
    root.style.overflow = body.style.overflow = 'hidden';
    node.querySelector<HTMLElement>('.mobile-menu-link')?.focus({preventScroll: true});
    const keydown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        setMenu(false);
        return;
      }
      if (event.key !== 'Tab') return;
      const controls = [...node.querySelectorAll<HTMLElement>('a[href],button:not(:disabled)')]
        .filter(control => control.getClientRects().length && !control.closest('[inert]'));
      const first = controls[0], last = controls.at(-1);
      if (!first || !last) return;
      if (event.shiftKey && (document.activeElement === first || !node.contains(document.activeElement))) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (document.activeElement === last || !node.contains(document.activeElement))) {
        event.preventDefault();
        first.focus();
      }
    };
    const resized = () => { if (desktop.matches) setMenu(false); };
    window.addEventListener('keydown', keydown);
    desktop.addEventListener('change', resized);
    return () => {
      root.style.overflow = rootOverflow;
      body.style.overflow = bodyOverflow;
      window.removeEventListener('keydown', keydown);
      desktop.removeEventListener('change', resized);
      if (node.contains(document.activeElement)) {
        (desktop.matches ? node.querySelector<HTMLElement>('.desktop-nav a') : toggle.current)?.focus({preventScroll: true});
      }
    };
  }, [menu, setMenu]);

  const navigation = (mobile: boolean) => links.map(item =>
    <a key={item.href} href={item.href} aria-current={item.current ? 'page' : undefined}
      className={mobile ? 'mobile-menu-link' : undefined} onClick={mobile ? () => setMenu(false) : undefined}>
      {item.label}
    </a>);

  return <header ref={header} className={'site-header public-site-header' + (menu ? ' is-menu-open' : '')}
    role={menu ? 'dialog' : undefined} aria-modal={menu || undefined}
    aria-label={menu ? (isEn ? 'Navigation menu' : '导航菜单') : undefined}>
    <div className="nav-shell shell">
      <nav className="desktop-nav" aria-label={isEn ? 'Primary navigation' : '主导航'}>
        {navigation(false)}
        <a href={siteAsset(isEn ? 'en/download/' : 'download/')} aria-current={section === 'download' ? 'page' : undefined}>{download}</a>
      </nav>
      <div className="header-actions">
        <a className="language-link" href={languageHref} hrefLang={otherLocale} lang={otherLocale} aria-label={language}>
          <svg className="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.8" aria-hidden="true">
            <circle cx="12" cy="12" r="10"/><ellipse cx="12" cy="12" rx="4.5" ry="10"/><path d="M2 12h20"/>
          </svg>
        </a>
        <ThemeToggle locale={locale}/>
        <a className="github-link" href={repository} target="_blank" rel="noreferrer"
          aria-label={isEn ? 'View source on GitHub' : '在 GitHub 查看源码'}><Icon name="github"/></a>
        <button type="button" className="nav-toggle" ref={toggle} aria-controls="mobile-navigation"
          aria-label={menu ? (isEn ? 'Close navigation' : '关闭导航') : (isEn ? 'Open navigation' : '打开导航')}
          aria-expanded={menu} onClick={() => setMenu(!menu)}>
          <span className="nav-toggle-glyph" aria-hidden="true"><span/><span/><span/></span>
        </button>
      </div>
    </div>
    <div id="mobile-navigation" className="mobile-menu" aria-hidden={!menu} inert={!menu}>
      <nav className="mobile-menu-nav shell" aria-label={isEn ? 'Mobile navigation' : '移动导航'}>
        {navigation(true)}
        <div className="mobile-menu-footer">
          <a className="mobile-download" href={siteAsset(isEn ? 'en/download/' : 'download/')} aria-current={section === 'download' ? 'page' : undefined} onClick={() => setMenu(false)}>
            <Icon name="download"/>{download}
          </a>
          <a className="mobile-menu-github" href={repository} target="_blank" rel="noreferrer" onClick={() => setMenu(false)}>
            <Icon name="github"/>{isEn ? 'View Source' : '查看源码'}
          </a>
        </div>
      </nav>
    </div>
  </header>;
}
