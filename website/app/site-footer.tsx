import {guideHref, type SiteLocale} from './site-header';
import {siteAsset} from './site-path';
import {repository as repo} from './windows-release';

export default function SiteFooter({locale, menu, feedbackHref, inner = false}: {
  locale: SiteLocale; menu: boolean; feedbackHref: string; inner?: boolean;
}) {
  const isEn = locale === 'en';
  const homePath = isEn ? 'en/' : '';
  const home = inner ? siteAsset(homePath) : '';
  const docs = guideHref(locale);
  return <footer className="site-footer" inert={menu}><div className="shell footer-content">
   <div className="footer-main">
    <nav className="footer-column" aria-labelledby="footer-product"><h3 id="footer-product">{isEn?'Product':'了解产品'}</h3><a href={home+"#features"}>{isEn?'Key Features':'功能亮点'}</a><a href={home+"#showcase"}>{isEn?'Interactive Demo':'交互演示'}</a><a href={siteAsset('demo/')}>{isEn?'Open Standalone Demo':'打开独立演示'}</a><a href={siteAsset(homePath+'download/')}>{isEn?'Free Download':'免费下载'}</a></nav>
    <nav className="footer-column" aria-labelledby="footer-resources"><h3 id="footer-resources">{isEn?'Resources':'使用帮助'}</h3><a href={docs}>{isEn?'User Guide':'使用指南'}</a><a href={siteAsset(homePath+'faq/')}>{isEn?'FAQ':'常见问题'}</a><a href={siteAsset(homePath+'changelog/')}>{isEn?'Changelog':'更新日志'}</a><a href={siteAsset('licenses/THIRD_PARTY_NOTICES.md')} target="_blank" rel="noreferrer">{isEn?'Third-Party Notices':'第三方说明'}</a></nav>
    <nav className="footer-column" aria-labelledby="footer-community"><h3 id="footer-community">{isEn?'Community':'开源社区'}</h3><a href={repo} target="_blank" rel="noreferrer">{isEn?'View Source':'查看源码'}</a><a href={repo+'/pulls'} target="_blank" rel="noreferrer">{isEn?'Contribute':'参与贡献'}</a><a href={feedbackHref} target="_blank" rel="noreferrer">{isEn?'Report an Issue':'问题反馈'}</a></nav>
   </div>
   <div className="footer-bottom"><div className="footer-legal"><p>{isEn?'Mijia Desktop. Open source under the ':'米家Desktop. 基于 '}<a href={repo+'/blob/main/LICENSE'} target="_blank" rel="noreferrer">{isEn?'MIT License':'MIT 协议'}</a>{isEn?'.':'开源。'}</p></div><p className="footer-credit">{isEn?'Created by ':'开发者 '}<a href="https://github.com/ALittlePandaMan" target="_blank" rel="noreferrer">ALittlePandaMan</a></p></div>
  </div></footer>;
}
