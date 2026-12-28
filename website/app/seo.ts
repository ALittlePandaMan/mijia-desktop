import type { Metadata } from 'next';
import githubStats from '../data/github-stats.json';
import { latestReleasePage, repository } from './windows-release';

export const homepage = 'https://mijia.panda626.site/';
export const englishPage = homepage + 'en/';
export const demoPage = homepage + 'demo/';
export const baiduSiteVerification = 'codeva-guo2VT4FLW';
export const bytedanceSiteVerification = 'cOfFdPcNO0ndEjVj9HtL';
export const sogouSiteVerification = 'abHUeCxXUC';

const licenseUrl = `${repository}/blob/main/LICENSE`;
const authorUrl = 'https://github.com/ALittlePandaMan';
const softwareVersion = githubStats.latestRelease?.tag.replace(/^v/, '');
const directDownloadUrl = githubStats.latestRelease?.installer ?? latestReleasePage;

const languageAlternates = {
  'zh-CN': homepage,
  en: englishPage,
  'x-default': homepage,
};

const zhName = '米家 Desktop';
const zhTitle = '米家桌面版 - 米家电脑版开源客户端 · Mijia Desktop';
const zhDescription =
  '下载米家桌面版（Mijia Desktop），在电脑上按房间管理米家设备、查看多路摄像头监控、用 MCP 连接 AI 助手。提供 Windows 安装版与便携版、macOS 和 Linux 实验版及在线演示。第三方开源项目。';
const zhImage = {
  url: homepage + 'social-preview.png',
  width: 1200,
  height: 630,
  alt: '米家 Desktop（Mijia Desktop）在 Windows 上提供设备管理、桌面小组件、多路监控和智能家居 MCP',
};

export const zhMetadata: Metadata = {
  title: zhTitle,
  description: zhDescription,
  keywords: [
    '米家桌面版',
    '米家电脑版',
    '米家客户端',
    '米家 Windows',
    '米家电脑控制',
    '米家摄像头电脑版',
    '米家多路监控',
    '米家桌面小组件',
    '米家 MCP',
    'mijia-desktop',
    'Mijia Desktop',
    'Xiaomi Home Desktop',
  ],
  metadataBase: new URL(homepage),
  alternates: {
    canonical: homepage,
    languages: languageAlternates,
  },
  verification: {
    google: process.env.GOOGLE_SITE_VERIFICATION || undefined,
    other: {
      ...(process.env.BING_SITE_VERIFICATION ? {'msvalidate.01': process.env.BING_SITE_VERIFICATION} : {}),
      'baidu-site-verification': baiduSiteVerification,
      'bytedance-verification-code': bytedanceSiteVerification,
      'sogou_site_verification': sogouSiteVerification,
    },
  },
  robots: { index: true, follow: true },
  openGraph: {
    type: 'website',
    locale: 'zh_CN',
    alternateLocale: ['en_US'],
    siteName: zhName,
    url: homepage,
    title: zhTitle,
    description: zhDescription,
    images: [{ ...zhImage, type: 'image/png' }],
  },
  twitter: {
    card: 'summary_large_image',
    title: zhTitle,
    description: zhDescription,
    images: [zhImage],
  },
};

const enName = 'Mijia Desktop';
const enTitle = 'Mijia Desktop — Open-Source Xiaomi Home Client for PC, Mac & Linux';
const enDescription =
  'Download the independent Xiaomi Home client for Windows or try experimental macOS and Linux builds. Manage rooms, monitor cameras and connect AI assistants via MCP.';
const enImage = {
  url: homepage + 'social-preview.png',
  width: 1200,
  height: 630,
  alt: 'Mijia Desktop for Windows: smart home device control, desktop widgets, multi-camera monitoring, and MCP',
};

export const enMetadata: Metadata = {
  title: enTitle,
  description: enDescription,
  keywords: [
    'Mijia Desktop',
    'mijia-desktop',
    'Xiaomi Home Desktop',
    'Mi Home Windows',
    'Xiaomi Home Windows Client',
    'Mi Home Desktop Client',
    'Xiaomi Camera Viewer Windows',
    'Xiaomi Home MCP',
  ],
  metadataBase: new URL(homepage),
  alternates: {
    canonical: englishPage,
    languages: languageAlternates,
  },
  robots: { index: true, follow: true },
  openGraph: {
    type: 'website',
    locale: 'en_US',
    alternateLocale: ['zh_CN'],
    siteName: enName,
    url: englishPage,
    title: enTitle,
    description: enDescription,
    images: [{ ...enImage, type: 'image/png' }],
  },
  twitter: {
    card: 'summary_large_image',
    title: enTitle,
    description: enDescription,
    images: [enImage],
  },
};

const applicationId = homepage + '#software';
const authorId = homepage + '#author';

export function buildStructuredData(locale: 'zh-CN' | 'en') {
  const isEn = locale === 'en';
  return {
    '@context': 'https://schema.org',
    '@graph': [
      {
        '@type': 'WebSite',
        '@id': homepage + '#website',
        name: isEn ? enName : zhName,
        alternateName: ['Mijia Desktop', '米家桌面版', '米家电脑版', 'Xiaomi Home Desktop'],
        url: isEn ? englishPage : homepage,
        inLanguage: locale,
        about: { '@id': applicationId },
        publisher: { '@id': authorId },
      },
      {
        '@type': 'Person',
        '@id': authorId,
        name: 'ALittlePandaMan',
        url: authorUrl,
      },
      {
        '@type': 'SoftwareApplication',
        '@id': applicationId,
        name: isEn ? enName : zhName,
        alternateName: [
          'Mijia Desktop',
          'mijia-desktop',
          '米家桌面版',
          '米家电脑版',
          '米家 Windows 客户端',
          'Xiaomi Home Desktop',
          'Mi Home Windows',
          'Xiaomi Home Windows Client',
        ],
        description: isEn ? enDescription : zhDescription,
        url: isEn ? englishPage : homepage,
        sameAs: repository,
        image: homepage + 'social-preview.png',
        screenshot: homepage + 'social-preview.png',
        author: { '@id': authorId },
        applicationCategory: 'UtilitiesApplication',
        applicationSubCategory: isEn ? 'Smart Home Desktop Client' : '智能家居桌面客户端',
        operatingSystem: [...new Set(githubStats.latestRelease?.downloads.flatMap(({platform})=>{
          if(platform==='windows-x64')return ['Windows 10 x64','Windows 11 x64'];
          if(platform==='windows-arm64')return ['Windows 11 ARM64'];
          return [platform.replace('macos-','macOS 12+ ').replace('linux-','Linux ')];
        })??[])],
        processorRequirements: githubStats.latestRelease?.downloads.some(d=>d.platform.endsWith('arm64'))?'x64, ARM64':'x64',
        softwareRequirements: 'Windows: Microsoft Edge WebView2 Runtime',
        softwareVersion,
        inLanguage: ['zh-CN', 'en'],
        installUrl: (isEn ? englishPage : homepage) + 'download/',
        downloadUrl: directDownloadUrl,
        releaseNotes: (isEn ? englishPage : homepage) + 'changelog/',
        featureList: isEn
          ? [
              'Room-based Xiaomi Home (Mi Home) smart device control on Windows',
              'Pinnable Windows desktop widgets with per-monitor grid layout',
              'Multi-camera monitoring wall with local snapshots and recording',
              'Built-in Model Context Protocol (MCP) server for AI assistants',
              'Windows 10/11 x64 installer and portable ZIP',
            ]
          : [
              '米家电脑控制与按房间管理智能家居设备',
              '可固定到 Windows 桌面的米家桌面小组件',
              '米家摄像头电脑版多路监控同屏查看、截图与录像',
              '内置智能家居 Model Context Protocol (MCP) 服务接入 AI 助手',
              '提供 Windows 10/11 x64 安装版与便携版',
            ],
        isAccessibleForFree: true,
        offers: {
          '@type': 'Offer',
          price: '0',
          priceCurrency: isEn ? 'USD' : 'CNY',
          url: latestReleasePage,
        },
        license: licenseUrl,
      },
    ],
  };
}
