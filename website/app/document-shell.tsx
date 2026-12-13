import type { Metadata } from 'next';
import { siteThemeInit } from './site-theme';
import { siteAsset } from './site-path';
import './promo.css';

export const sharedIconsMetadata: Metadata = {
  icons: {
    icon: [
      { url: siteAsset('app-icon-blue.svg'), type: 'image/svg+xml' },
      { url: siteAsset('app-icon.png'), sizes: '128x128', type: 'image/png' },
    ],
    apple: [{ url: siteAsset('app-icon.png'), sizes: '128x128', type: 'image/png' }],
  },
};

const fontFace = `@font-face{font-family:MiSans;src:url('${siteAsset('demo/fonts/MiSansVF.ttf')}') format('truetype');font-weight:100 900;font-display:swap}`;

export default function DocumentShell({
  lang,
  children,
}: Readonly<{
  lang: 'zh-CN' | 'en';
  children: React.ReactNode;
}>) {
  return (
    <html lang={lang} suppressHydrationWarning>
      <head>
        <script dangerouslySetInnerHTML={{ __html: siteThemeInit }} />
        <style>{fontFace}</style>
      </head>
      <body>{children}</body>
    </html>
  );
}
