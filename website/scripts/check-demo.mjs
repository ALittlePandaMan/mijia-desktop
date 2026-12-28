// Static build/source checks only; this file never executes the browser demo.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import assert from 'node:assert/strict';
import {
 countDownloads, fetchPublicReleases, latestReleasePage, project, releasesEndpoint,
 releasesPage, repository, repositoryStars, desktopRelease,
} from '../app/windows-release.ts';
const files=[];
function walk(dir){for(const entry of fs.readdirSync(dir,{withFileTypes:true})){const name=path.join(dir,entry.name);if(entry.isDirectory())walk(name);else files.push(name);}}
walk('demo');
for(const name of files){
 if(!/\.(ts|css|html|json)$/.test(name))continue;const text=fs.readFileSync(name,'utf8');
 if(/\b(?:gh[pousr]_[A-Za-z0-9]{25,}|github_pat_[A-Za-z0-9_]{30,})|-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----/.test(text))throw Error('Credential pattern in '+name);
 if(/[A-Za-z]:[\\/](?:Users|agent)[\\/]/.test(text))throw Error('Personal absolute path in '+name);
 if(/\.ts$/.test(name)&&/\b(?:from\s*|import\s*\(?\s*)['"](?:@tauri-apps\/|[^'"]*\/api(?:\.ts)?)['"]/.test(text))throw Error('Forbidden native import in '+name);
 for(const match of text.matchAll(/(?:\bfrom\s*|\bimport\s*\(?\s*)['"](\.[^'"]+)['"]/g)){const ref=path.resolve(path.dirname(name),match[1].split('?')[0]);if(!['','.ts','.css','.json'].some(ext=>fs.existsSync(ref+ext)))throw Error('Broken import: '+name+' -> '+match[1]);}
}
const hash=name=>crypto.createHash('sha256').update(fs.readFileSync(name)).digest('hex');
const brand=JSON.parse(fs.readFileSync('public/brand-icon-provenance.json','utf8'));
if(brand.color!=='#3A83F7'||brand.master.width!==512||brand.master.height!==512)throw Error('Unexpected blue brand master');
for(const file of brand.files)for(const base of ['public','out']){
 const name=path.join(base,file.path),bytes=fs.readFileSync(name);
 if(hash(name)!==file.sha256||bytes.length!==file.bytes)throw Error('Brand resource mismatch: '+name);
 if(name.endsWith('.png')&&(bytes.readUInt32BE(16)!==file.width||bytes.readUInt32BE(20)!==file.height))throw Error('Brand PNG dimensions mismatch: '+name);
}
if(hash('public/app-icon-blue.svg')!==brand.master.sha256)throw Error('Website differs from the desktop brand master');
if(hash('public/demo/fonts/MiSansVF.ttf')!==hash('demo/desktop/src/assets/fonts/MiSansVF.ttf'))throw Error('MiSans original bytes differ');
const productImages=JSON.parse(fs.readFileSync('public/devices/provenance.json','utf8'));
const products=JSON.parse(fs.readFileSync('demo/products.json','utf8'));
if(productImages.assets.length!==Object.keys(products).length||new Set(productImages.assets.map(asset=>asset.id)).size!==Object.keys(products).length)throw Error('Expected all selected Mi Home product icons');
for(const asset of productImages.assets){
 if(products[asset.id]?.model!==asset.model||products[asset.id]?.iconSource!==asset.assetSource)throw Error('Desktop product model/image mismatch: '+asset.id);
 for(const base of ['public','out']){const file=path.join(base,'devices',asset.file),bytes=fs.readFileSync(file);if(hash(file)!==asset.sha256||bytes.length!==asset.bytes||bytes.readUInt32BE(16)!==asset.width||bytes.readUInt32BE(20)!==asset.height)throw Error('Product image hash/size mismatch: '+file);}
}
const manifest=JSON.parse(fs.readFileSync('demo/desktop/provenance.json','utf8'));for(const file of manifest.files)if(hash('demo/desktop/'+file.path)!==file.sha256)throw Error('Snapshot hash mismatch: '+file.path);
for(const entry of ['src/ui/airer-page.ts','src/ui/washer-page.ts','src/ui/washer-runtime-page.ts','src/fixtures/laundry-sample.ts'])if(!manifest.entries.includes(entry))throw Error('Desktop page missing from shared export: '+entry);
for(const entry of ['src/ui/device-grid.ts','src/ui/card-size-menu.ts'])if(!manifest.entries.includes(entry))throw Error('Desktop card sizing export missing: '+entry);
const cards=fs.readFileSync('demo/cards.ts','utf8');for(const binding of ['deviceCardView(','sizeDeviceGrid(','cardSizeMenu(','updateCardControls('])if(!cards.includes(binding))throw Error('Shared desktop card behavior not connected: '+binding);
const laundry=fs.readFileSync('demo/laundry.ts','utf8'),showcase=fs.readFileSync('demo/showcase.ts','utf8'),embeddingCss=fs.readFileSync('demo/showcase.css','utf8');
for(const renderer of ['airerPage','washerPage','washerRuntimePage'])if(!laundry.includes(renderer+'('))throw Error('Desktop laundry renderer not connected: '+renderer);
for(const renderer of ['renderSwitchPage','renderFanPage','renderLightPage','renderAirConditionerPage','renderTemperatureHumidityPage'])if(!showcase.includes('views.'+renderer+'.call('))throw Error('Desktop device renderer not connected: '+renderer);
if(/renderLaundry|showcase-laundry/.test(laundry+showcase+embeddingCss)||/\.showcase-device-dialog\s+\.device-page-(?:header|title)|\.showcase-device-dialog\s+\.outlet-hero/.test(embeddingCss))throw Error('Website device styling override remains');
const media=JSON.parse(fs.readFileSync('public/demo-media/provenance.json','utf8'));
if(media.schemaVersion!==4||media.sourceKind!=='synthetic-scene'||media.images.length!==4||new Set(media.images.map(entry=>entry.id)).size!==4)throw Error('Expected four synthetic camera still images');
// Read JPEG dimensions from the file header; no browser or application execution.
function inspectJpeg(name){
 const bytes=fs.readFileSync(name);if(bytes.readUInt16BE(0)!==0xffd8)throw Error('Invalid JPEG: '+name);let offset=2;
 while(offset+8<bytes.length){if(bytes[offset]!==0xff)throw Error('Invalid JPEG marker');while(bytes[offset]===0xff)offset++;const marker=bytes[offset++];if(marker===0xd9||marker===0xda)break;const size=bytes.readUInt16BE(offset);if(size<2||offset+size>bytes.length)throw Error('Invalid JPEG segment');if([0xc0,0xc1,0xc2].includes(marker))return {width:bytes.readUInt16BE(offset+5),height:bytes.readUInt16BE(offset+3)};offset+=size;}
 throw Error('Missing JPEG dimensions: '+name);
}
let imageBytes=0;
for(const entry of media.images){
 if(!entry.title||entry.source?.kind!==media.sourceKind||entry.processing?.outputKind!=='static-image')throw Error('Incomplete camera still provenance: '+entry.id);
 const asset=entry.image;if(asset.format!=='JPEG'||asset.width<640||asset.width>1920||asset.height<360||asset.height>1920||asset.path!=='/demo-media/'+entry.id+'.jpg'||!/^(?:entryway|courtyard|workshop|garage)$/.test(entry.id))throw Error('Unexpected image format: '+entry.id);
 for(const base of ['public','out']){const name=base+asset.path;if(!fs.existsSync(name)||hash(name)!==asset.sha256||fs.statSync(name).size!==asset.bytes)throw Error('Image hash/size mismatch: '+name);const size=inspectJpeg(name);if(size.width!==asset.width||size.height!==asset.height)throw Error('Actual JPEG dimensions mismatch: '+name);}
 imageBytes+=asset.bytes;
}
if(imageBytes!==media.totalImageBytes)throw Error('Image size mismatch');
const expectedMedia=new Set(['provenance.json',...media.images.map(entry=>path.basename(entry.image.path))]);
for(const base of ['public/demo-media','out/demo-media'])if(fs.readdirSync(base).some(file=>!expectedMedia.has(file)))throw Error('Unexpected files in image-only demo: '+base);
for(const notice of ['public/licenses/demo-media-NOTICE.md','out/licenses/demo-media-NOTICE.md','public/licenses/THIRD_PARTY_NOTICES.md'])if(!fs.existsSync(notice))throw Error('Missing image license: '+notice);
for(const name of ['app/promo.tsx','demo/showcase.ts','demo/monitor-demo.ts'])if(/RoomRenderer|from ['"]\.\/room['"]|\/scenes\//.test(fs.readFileSync(name,'utf8')))throw Error('Old room source reference: '+name);
const cameraSource=fs.readFileSync('demo/camera-source.ts','utf8');for(const entry of media.images)if(!cameraSource.includes("'"+entry.id+"'")||!cameraSource.includes(entry.title))throw Error('Camera image/name not wired: '+entry.id);
if(/HTMLVideoElement|createElement\(['"]video|\.mp4/.test(cameraSource))throw Error('Unexpected video source');
const catalog=fs.readFileSync('demo/catalog.ts','utf8'),catalogDevices=[...catalog.matchAll(/\{id:'([^']+)',kind:'([^']+)',name:'[^']+',room:'([^']+)'\}/g)];
if(catalogDevices.length!==15||new Set(catalogDevices.map(match=>match[1])).size!==15||new Set(catalogDevices.map(match=>match[3])).size!==5)throw Error('Incomplete room/device catalog');
if(catalogDevices.some(device=>['kitchen-outlet','bathroom-outlet'].includes(device[1])))throw Error('Removed outlet remains in catalog');
if(products.ac?.model!=='xiaomi.airc.h55h00'||products['ac-standing']?.model!=='xiaomi.airc.frlysj')throw Error('Requested AC artwork missing');
const cardStatus=JSON.parse(fs.readFileSync('demo/card-status-config.json','utf8')),cardSource=new URL(cardStatus.source.url);
if(cardSource.origin!=='https://api.mijia.tech'||cardSource.pathname!=='/app/service/getappconfig'||!/^[a-f0-9]{64}$/.test(cardStatus.source.sha256)||Object.keys(cardStatus.entries).length!==8)throw Error('Invalid public desktop card configuration');
for(const [category,entry] of Object.entries(cardStatus.entries))if(!entry.types.includes(category)||!entry.card_items?.length||!entry.card_instance?.some(layout=>[5,6].includes(layout.instance_type)))throw Error('Incomplete desktop card category: '+category);
const balcony=catalogDevices.filter(device=>device[3]==='balcony');if(balcony.length!==2||!balcony.some(device=>device[2]==='airer')||!balcony.some(device=>device[2]==='washer'))throw Error('Expected balcony airer and washer');
for(const device of catalogDevices)if(!productImages.assets.some(asset=>asset.id===device[2]))throw Error('Missing catalog product art: '+device[1]);
for(const entry of ['public/demo/index.html','out/index.html','out/demo/index.html','out/demo/fonts/MiSansVF.ttf'])if(!fs.existsSync(entry))throw Error('Missing build output: '+entry);
for(const index of ['public/demo/index.html','out/demo/index.html']){
 const hrefs=[...fs.readFileSync(index,'utf8').matchAll(/(?:src|href)="(\.\/assets\/[^"?#]+)"/g)];
 if(!hrefs.length)throw Error('Missing relative demo bundles: '+index);
 for(const [,href] of hrefs)if(!fs.existsSync(path.resolve(path.dirname(index),href)))throw Error('Missing demo asset: '+href);
}
const base=process.env.NEXT_PUBLIC_SITE_BASE_PATH||'';
const page=fs.readFileSync('out/index.html','utf8');
const homepage = 'https://mijia.panda626.site/';
const enUrl = homepage + 'en/';
const demoUrl = homepage + 'demo/';
const enPage = fs.readFileSync('out/en/index.html', 'utf8');
const demoPage = fs.readFileSync('out/demo/index.html', 'utf8');
const sitemap = fs.readFileSync('out/sitemap.xml', 'utf8');
const guides = ['download','guide','widgets','camera','faq','changelog','mcp'];
const expected = [homepage, enUrl, demoUrl, ...guides.flatMap(slug=>[homepage+slug+'/', enUrl+slug+'/'])];
assert.deepEqual([...sitemap.matchAll(/<loc>([^<]+)<\/loc>/g)].map(match=>match[1].trim()).sort(),expected.sort());
for (const slug of guides) {
 for (const lang of ['', 'en/']) {
  const html = fs.readFileSync('out/'+lang+slug+'/index.html','utf8');
  const url = homepage+lang+slug+'/';
  assert.ok(html.includes(`rel="canonical" href="${url}"`),url);
  assert.ok(html.includes(`property="og:url" content="${url}"`),url);
  assert.ok(html.includes(`hrefLang="zh-CN" href="${homepage}${slug}/"`));
  assert.ok(html.includes(`hrefLang="en" href="${enUrl}${slug}/"`));
  assert.ok(html.includes(`class="language-link" href="${base}/${lang?'':'en/'}${slug}/"`));
  assert.equal(html.match(/<h1\b/g)?.length,1);
  assert.match(html, /name="description" content="[^"]+"/);
  assert.match(html, /"@type":"BreadcrumbList"/);
 }
}
assert.ok(!sitemap.includes('xmlns:xhtml'), 'Keep sitemap pure sitemaps.org 0.9 for Baidu compatibility');
assert.ok(fs.readFileSync('out/robots.txt', 'utf8').includes('Sitemap: ' + homepage + 'sitemap.xml'));
assert.ok(page.includes('<html lang="zh-CN"') && enPage.includes('<html lang="en"'), 'Localized html lang attributes');
const headSection = page.match(/<head>[\s\S]*?<\/head>/)?.[0] ?? '';
assert.ok(headSection.includes('name="baidu-site-verification" content="codeva-guo2VT4FLW"'), 'Baidu verification tag in static homepage head');
assert.ok(headSection.includes('name="bytedance-verification-code" content="cOfFdPcNO0ndEjVj9HtL"'), 'ByteDance verification tag in static homepage head');
assert.ok(headSection.includes('name="sogou_site_verification" content="abHUeCxXUC"'), 'Sogou verification tag in static homepage head');
for (const html of [page, enPage]) {
  const feedback = (base ? homepage : '/') + 'feedback/' + (html === enPage ? '?lang=en' : '');
  const header = html.match(/<header\b[^>]*>[\s\S]*?<\/header>/)?.[0] ?? '';
  assert.equal(header.split('href="' + feedback + '"').length - 1, 2, 'Feedback in desktop and mobile navigation');
  const language = base + (html === enPage ? '/' : '/en/');
  assert.ok(header.includes('class="language-link" href="' + language + '"'), 'Language switch in the header');
  assert.ok(html.includes(`hrefLang="zh-CN" href="${homepage}"`), 'zh-CN hreflang alternate');
  assert.ok(html.includes(`hrefLang="en" href="${enUrl}"`), 'en hreflang alternate');
  assert.ok(html.includes(`hrefLang="x-default" href="${homepage}"`), 'x-default hreflang alternate');
  const imgTags = [...html.matchAll(/<img\b[^>]*>/gi)].map(match => match[0]);
  assert.ok(imgTags.length >= 1, 'Expected brand img tag');
  for (const imgTag of imgTags) {
    const altMatch = imgTag.match(/\balt="([^"]*)"/i);
    assert.ok(altMatch && altMatch[1].trim().length > 0, 'Every <img> must have non-empty alt text: ' + imgTag);
  }
}
for (const [html, url] of [[page, homepage], [enPage, enUrl], [demoPage, demoUrl]]) {
  assert.ok(html.includes(`rel="canonical" href="${url}"`), 'Canonical URL for ' + url);
  assert.ok(html.includes(`property="og:url" content="${url}"`), 'Share URL for ' + url);
  assert.ok(html.includes(`property="og:image" content="${homepage}social-preview.png"`), 'Public preview image for ' + url);
  assert.match(html, /name="description" content="[^"]+"/);
}
assert.equal(fs.readFileSync('out/c8f43e91a7b24d609e51c3a87f204b6d.txt', 'utf8').trim(), 'c8f43e91a7b24d609e51c3a87f204b6d');
const llmsTxt = fs.readFileSync('out/llms.txt', 'utf8');
assert.ok(llmsTxt.startsWith('# Mijia Desktop') && llmsTxt.includes(homepage) && llmsTxt.includes(repository));
const preview = fs.readFileSync('out/social-preview.png');
assert.deepEqual([preview.readUInt32BE(16), preview.readUInt32BE(20)], [1200, 630]);
const graph = JSON.parse(page.match(/<script type="application\/ld\+json">([^<]+)<\/script>/)[1])['@graph'];
const app = graph.find(node => node['@type'] === 'SoftwareApplication');
assert.equal(app.installUrl, homepage+"download/");
assert.equal(app.sameAs, repository);
assert.ok(page.includes(`href="${base}/demo/"`), 'Standalone demo is linked in the initial HTML');
const downloadSection = page.match(/<section[^>]*\bid="download"[^>]*>[\s\S]*?<\/section>/)?.[0] ?? '';
assert.ok(downloadSection.includes(`href="${base}/download/"`));
assert.equal(downloadSection.match(/<a /g)?.length, 2);
assert.doesNotMatch(page,/网盘版本可能滞后|原创代码采用|download-selector/);
assert.match(page,/米家Desktop\. 基于 /);
assert.ok(enPage.includes(`href="${base}/en/download/"`));
const downloadPage = fs.readFileSync('out/download/index.html','utf8');
assert.ok(downloadPage.includes(`href="${releasesPage}"`));
assert.ok(downloadSection.includes(`href="${repository}"`), 'Download section keeps the source link');
assert.ok(page.includes(`href="${repository}/stargazers"`), 'Star count links to GitHub');

for (const provider of ['https://pan.baidu.com/s/', 'https://pan.quark.cn/s/']) {
 assert.ok(downloadPage.includes(`href="${provider}`), 'Missing download mirror ' + provider);
 assert.ok(!page.includes(`href="${provider}`), 'Mirror link outside download section ' + provider);
}
for (const [html, labels] of [[downloadPage, ['百度网盘','夸克网盘']],
 [fs.readFileSync('out/en/download/index.html','utf8'), ['Baidu Netdisk','Quark Drive']]]) {
 assert.equal(html.match(/class="package-mirrors"/g)?.length,1);
 assert.ok(html.indexOf('class="package-mirrors"') > html.lastIndexOf('class="package-group"'));
 assert.match(html, /<\/div><\/div><div class="package-mirrors">[^]*?<\/div><\/section>/);
 assert.doesNotMatch(html,/platform-limit|实验版暂不含桌面卡片|Experimental build\. Desktop widgets/);
 const mirrors = html.match(/<div class="package-mirrors">([\s\S]*?)<\/div>/)?.[1] ?? '';
 assert.deepEqual([...mirrors.matchAll(/<a [^>]*>([^<]+)<\/a>/g)].map(match=>match[1]),labels);
 assert.ok(mirrors.includes('?pwd=4w96'), 'Keep the Baidu access code in the link');
 assert.doesNotMatch(mirrors,/提取码|Code 4w96|网盘下载|Windows x64 mirrors/);
 assert.ok(!html.includes('123pan.cn'));
}

const statsSnapshot = JSON.parse(fs.readFileSync('data/github-stats.json', 'utf8'));
const snapshot = statsSnapshot.latestRelease;
const exactCount = new Intl.NumberFormat('en-US');
assert.equal(statsSnapshot.repository, project);
assert.ok(Number.isSafeInteger(statsSnapshot.stars) && statsSnapshot.stars >= 0);
assert.ok(Number.isSafeInteger(statsSnapshot.downloads) && statsSnapshot.downloads >= 0);
assert.ok(page.includes(`aria-label="GitHub 星标数 ${exactCount.format(statsSnapshot.stars)}"`), 'Initial HTML includes snapshot stars');
assert.ok(page.includes(`aria-label="GitHub 正式版安装包和便携版累计下载 ${exactCount.format(statsSnapshot.downloads)} 次"`), 'Initial HTML includes snapshot downloads');
for (const lang of ['', 'en/']) {
 const html = fs.readFileSync('out/'+lang+'download/index.html','utf8');
 for(const file of snapshot?.downloads ?? []) {
  assert.ok(html.includes(`href="${file.url}"`), 'Missing package '+file.url);
  if(file.size) assert.ok(html.includes((file.size/1024**2).toFixed(1)));
  if(file.sha256) assert.ok(html.includes(file.sha256.slice(0,8)+'…'+file.sha256.slice(-6)));
 }
}

const tag = 'v0.2.0';
const assets = ['setup.exe', 'portable.zip'].map(suffix => {
 const name = `mijia-desktop-${tag}-windows-x64-${suffix}`;
 return { name, state: 'uploaded', browser_download_url: `${releasesPage}/download/${tag}/${name}` };
});
const release = { tag_name: tag, draft: false, prerelease: false, assets };
const [installer, portable] = assets;
assert.deepEqual(desktopRelease(release), { downloads:assets.map(({browser_download_url:url},i)=>({platform:'windows-x64',label:['setup.exe','portable.zip'][i],url})), tag, installer: installer.browser_download_url, portable: portable.browser_download_url });
assert.equal(desktopRelease({ ...release, draft: true }), null);
assert.equal(desktopRelease({ ...release, prerelease: true }), null);
assert.deepEqual(desktopRelease({ ...release, assets: [
 { ...installer, browser_download_url: installer.browser_download_url.replace('/download/v0.2.0/', '/download/v0.1.0/') },
 { ...portable, state: 'open' },
] }), { tag, downloads:[], installer: null, portable: null });
assert.equal(repositoryStars({ full_name: project, stargazers_count: 0 }), 0);
assert.equal(repositoryStars({ full_name: 'wrong/repository', stargazers_count: 40 }), null);
assert.equal(repositoryStars({ full_name: project, stargazers_count: '40' }), null);
const countable = { ...release, assets: [
 { ...installer, id: 1, download_count: 10 },
 { ...portable, id: 2, download_count: 3 },
] };
const ignored = { ...release, assets: [
 { ...installer, name: 'setup.exe.sig', id: 3, download_count: 200 },
 { ...portable, state: 'open', id: 4, download_count: 200 },
 { ...installer, browser_download_url: 'https://example.invalid/setup.exe', id: 5, download_count: 200 },
] };
const withoutPackages = { ...release, assets: [] };
const requests = [];
const releases = await fetchPublicReleases(async endpoint => {
 requests.push(endpoint);
 return requests.length === 1 ? [countable, ...Array(99).fill(withoutPackages)] : [
  countable, ignored, { ...countable, draft: true }, { ...countable, prerelease: true },
 ];
});
assert.deepEqual(requests, [releasesEndpoint + '&page=1', releasesEndpoint + '&page=2']);
assert.equal(countDownloads(releases), 13);
assert.equal(countDownloads([{ ...countable, assets: [{ ...installer, id: 1, download_count: -1 }] }]), null);
assert.equal(countDownloads([{ tag_name: tag }]), null);
const packages = ['windows-x64-setup.exe','windows-x64-portable.zip','windows-arm64-setup.exe','windows-arm64-portable.zip',
 ...['x64','arm64'].flatMap(cpu=>[`linux-${cpu}.deb`,`linux-${cpu}.rpm`,`macos-${cpu}.dmg`,`macos-${cpu}.app.tar.gz`])];
const fixtures = Array.from({length:9},(_,index)=>{
 const version=`v0.1.${index+1}`;
 return {...release,tag_name:version,assets:[...packages.map(suffix=>`mijia-desktop-${version}-${suffix}`),
  `mijia-desktop-${version}-windows-x64-setup.exe.sig`,
  `mijia-desktop-${version}-linux-x64.deb.sig`,
  `mijia-desktop-${version}-linux-arm64.rpm.sig`,
  `mijia-desktop-${version}-macos-arm64.app.tar.gz.sig`,
  `mijia-desktop-${version}-windows-x64-telemetry-sources.zip`,
  'SHA256.json','SHA256SUMS','latest.json'].map((name,n)=>({name,state:'uploaded',id:index*100+n+1,download_count:1,
   browser_download_url:`${releasesPage}/download/${version}/${name}`}))};
});
assert.equal(countDownloads(fixtures),8*2+12);
assert.equal(desktopRelease(fixtures[7]).downloads.length,2);
assert.equal(desktopRelease(fixtures[8]).downloads.length,12);
assert.equal(desktopRelease({...fixtures[8],assets:fixtures[8].assets.slice(4,5)}).downloads.length,1);
let pages = 0;
await assert.rejects(() => fetchPublicReleases(async () => ++pages === 1 ? Array(100).fill(countable) : {}), /Invalid release response/);
for(const asset of ['demo/index.html','demo/fonts/MiSansVF.ttf','app-icon-blue.svg','licenses/THIRD_PARTY_NOTICES.md','_next/static/']){
 if(!page.includes(base+'/'+asset))throw Error('Missing Pages asset URL: '+asset);
}
if(page.includes('/api/github-stats')||fs.existsSync('out/api'))throw Error('Server-only stats endpoint in static website');
console.log(JSON.stringify({sourceFiles:files.length,snapshotFiles:manifest.files.length,originalFont:true,rooms:5,devices:15,cameraStills:4,imageBytes,outputs:'static Pages homepage and browser demo'}));
