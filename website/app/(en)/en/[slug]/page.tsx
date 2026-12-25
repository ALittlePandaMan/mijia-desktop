import {articlePage} from '../../../article';

export const dynamicParams = false;
const route = articlePage('en');
export const generateMetadata = route.generateMetadata;
export const generateStaticParams = route.generateStaticParams;
export default route.Page;
