import type {Metadata} from 'next';
import {siteThemeInit} from './site-theme';
import {siteAsset} from './site-path';
import './promo.css';
export const metadata: Metadata = {
 icons: {icon:siteAsset('app-icon-blue.svg')}
};
const fontFace = `@font-face{font-family:MiSans;src:url('${siteAsset('demo/fonts/MiSansVF.ttf')}') format('truetype');font-weight:100 900;font-display:swap}`;

export default function RootLayout({children}:Readonly<{children:React.ReactNode}>){
 return <html lang="zh-CN" suppressHydrationWarning>
  <head><script dangerouslySetInnerHTML={{__html:siteThemeInit}}/><style>{fontFace}</style></head>
  <body>{children}</body>
 </html>;
}
