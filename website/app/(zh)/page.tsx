import type { Metadata } from 'next';
import Promo from '../promo';
import { buildStructuredData, zhMetadata } from '../seo';

export const metadata: Metadata = zhMetadata;

const structuredData = buildStructuredData('zh-CN');

export default function Home() {
  return (
    <>
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{
          __html: JSON.stringify(structuredData).replace(/</g, '\\u003c'),
        }}
      />
      <Promo locale="zh-CN" />
    </>
  );
}
