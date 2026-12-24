import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {SITE_ORIGIN, sha256Hex} from './indexnow.mjs';

// Pages remains the VPS transport. Never put the root export or a catch-all
// redirect in this directory: the updater fetches both sync files directly.
export function writeRedirects(directory) {
  const root = path.resolve(directory);
  const sync = path.join(root, 'vps-sync');
  const manifest = JSON.parse(fs.readFileSync(path.join(sync, 'manifest.json'),'utf8'));
  assert.match(manifest.file, /^site-[0-9a-f]{64}\.tar\.gz$/);
  const archive = fs.readFileSync(path.join(sync,manifest.file));
  assert.equal(manifest.file,'site-'+manifest.sha256+'.tar.gz');
  assert.equal(manifest.sha256, sha256Hex(archive));
  assert.equal(manifest.bytes,archive.length);
  for (const folder of ['', 'en/', 'demo/']) {
    const target = SITE_ORIGIN + '/' + folder;
    const en = folder === 'en/';
    const title = en ? 'Mijia Desktop' : '米家桌面版';
    const html = `<!doctype html>
<html lang="${en?'en':'zh-CN'}"><head>
<meta charset="utf-8">
<title>${title}</title>
<link rel="canonical" href="${target}">
<script>
const next = new URL("${target}");
if (/^#(top|features|showcase|mcp|download)$/.test(location.hash)) next.hash = location.hash;
if (next.pathname === "/demo/") {
  const instance = new URLSearchParams(location.search).get("instance");
  if (instance === "hero" || instance === "showcase") next.searchParams.set("instance", instance);
}
location.replace(next.href);
</script>
<meta http-equiv="refresh" content="0;url=${target}">
</head><body><a href="${target}">${title}</a></body></html>
`;
    const output = path.join(root,folder);
    fs.mkdirSync(output,{recursive:true});
    fs.writeFileSync(path.join(output,'index.html'),html);
  }
  const files = fs.readdirSync(root,{recursive:true,withFileTypes:true})
    .filter(entry=>!entry.isDirectory()).map(entry=>path.relative(root,path.join(entry.parentPath,entry.name)).split(path.sep).join('/'));
  assert.deepEqual(files.sort(), ['index.html','en/index.html','demo/index.html','vps-sync/manifest.json','vps-sync/'+manifest.file].sort());
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  writeRedirects(process.argv[2]);
}
