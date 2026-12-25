import type {MetadataRoute} from 'next';
import {homepage, englishPage, demoPage} from './seo';
import {slugs} from './topics';

export const dynamic = 'force-static';

export default function sitemap(): MetadataRoute.Sitemap {
  return [homepage, englishPage, demoPage, ...slugs.flatMap(slug =>
    [homepage + slug + '/', englishPage + slug + '/'])].map(url=>({url}));
}
