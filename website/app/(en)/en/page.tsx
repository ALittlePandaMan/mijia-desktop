import type { Metadata } from 'next';
import Promo from '../../promo';
import { buildStructuredData, enMetadata } from '../../seo';

export const metadata: Metadata = enMetadata;

const structuredData = buildStructuredData('en');

export default function EnglishHome() {
  return (
    <>
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{
          __html: JSON.stringify(structuredData).replace(/</g, '\\u003c'),
        }}
      />
      <Promo locale="en" />
    </>
  );
}
