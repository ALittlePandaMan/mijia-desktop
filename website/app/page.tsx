import type { Metadata } from 'next';
import Promo from './promo';
import { latestReleasePage, repository } from './windows-release';

const homepage = 'https://mijia.panda626.site/';
const name = '米家 Desktop';
const title = '米家桌面版 Mijia Desktop｜Windows 客户端与多路摄像头监控';
const description = '米家 Desktop 是适用于 Windows 10/11 x64 的第三方开源米家客户端。按房间控制智能家居设备，将桌面小组件固定到电脑桌面，同屏查看多路摄像头，或通过 MCP 连接 AI 助手。提供安装版、便携版和在线演示。';
const image = {
  url: homepage + 'social-preview.png',
  width: 1200,
  height: 630,
  alt: '米家 Desktop 在 Windows 上提供设备管理、多路监控和智能家居 MCP',
};

export const metadata: Metadata = {
  title,
  description,
  metadataBase: new URL(homepage),
  alternates: { canonical: homepage },
  robots: { index: true, follow: true },
  openGraph: {
    type: 'website', locale: 'zh_CN', siteName: name, url: homepage,
    title, description, images: [{ ...image, type: 'image/png' }],
  },
  twitter: { card: 'summary_large_image', title, description, images: [image] },
};

const applicationId = homepage + '#software';
const structuredData = {
  '@context': 'https://schema.org',
  '@graph': [
    {
      '@type': 'WebSite', '@id': homepage + '#website',
      name, alternateName: 'Mijia Desktop', url: homepage, inLanguage: 'zh-CN',
      about: { '@id': applicationId },
    },
    {
      '@type': 'SoftwareApplication', '@id': applicationId,
      name, alternateName: ['Mijia Desktop', '米家桌面版'],
      description, url: homepage, sameAs: repository,
      author: { '@type': 'Person', name: 'ALittlePandaMan', url: 'https://github.com/ALittlePandaMan' },
      applicationCategory: 'UtilitiesApplication',
      operatingSystem: ['Windows 10 x64', 'Windows 11 x64'],
      softwareRequirements: 'Microsoft Edge WebView2 Runtime',
      installUrl: latestReleasePage,
      featureList: ['智能家居设备控制', 'Windows 桌面小组件', '多路摄像头监控', 'Model Context Protocol (MCP)'],
      isAccessibleForFree: true,
      offers: { '@type': 'Offer', price: '0', priceCurrency: 'CNY', url: latestReleasePage },
      license: repository + '/blob/main/LICENSE',
    },
  ],
};

export default function Home() {
  return <>
    <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(structuredData).replace(/</g, '\\u003c') }} />
    <Promo />
  </>;
}
