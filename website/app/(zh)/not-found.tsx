import type { Metadata } from 'next';
import { siteAsset } from '../site-path';

export const metadata: Metadata = {
  title: '页面不存在｜米家 Desktop',
  robots: { index: false, follow: true },
};

export default function NotFound() {
  return (
    <main className="shell not-found-page">
      <h1>404 · 页面不存在</h1>
      <p>你访问的页面不存在或已移动，请返回米家 Desktop（Mijia Desktop）官网首页或打开在线演示。</p>
      <div className="not-found-actions">
        <a className="button primary" href={siteAsset('')}>返回中文首页</a>
        <a className="button secondary" href={siteAsset('en/')} lang="en">English Overview</a>
        <a className="button secondary" href={siteAsset('demo/')}>打开在线演示</a>
      </div>
    </main>
  );
}
