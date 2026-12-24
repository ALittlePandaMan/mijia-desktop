import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {verifyUpdateSignature} from './updater-signatures.mjs';
const version=JSON.parse(fs.readFileSync('package.json','utf8')).version;
import {targets,releaseFiles,updaterFiles} from './release-platforms.mjs';
const platforms=Object.keys(targets);
const packages=updaterFiles(version);
if(!/^[0-9a-f]{40}$/.test(process.env.GITHUB_SHA??'')) throw Error('Missing release commit.');
const output=path.resolve('release-assets');fs.mkdirSync(output,{recursive:true});
const artifacts=[];
for(const platform of platforms){
 const folder=path.resolve('artifacts',platform),build=JSON.parse(fs.readFileSync(path.join(folder,'build.json'),'utf8'));
 const expectedFiles=new Set(releaseFiles(version,platform));
 if(build.target!==targets[platform]||build.unsignedLocal!==false||build.version!==version||build.platform!==platform||build.commit!==process.env.GITHUB_SHA||build.artifacts.length!==expectedFiles.size) throw Error(`Invalid build manifest: ${platform}.`);
 for(const record of build.artifacts){
  if(path.basename(record.file)!==record.file||!expectedFiles.delete(record.file)) throw Error('Invalid artifact name.');
  const source=path.join(folder,record.file),bytes=fs.readFileSync(source);
  if(!bytes.length||bytes.length!==record.bytes||createHash('sha256').update(bytes).digest('hex')!==record.sha256) throw Error(`Artifact mismatch: ${record.file}.`);
  fs.copyFileSync(source,path.join(output,record.file));artifacts.push({...record,platform});
 }
}
const platformsForUpdate={};
for(const [key,file] of Object.entries(packages)){
 const signature=fs.readFileSync(path.join(output,file+'.sig'),'utf8').trim();
 verifyUpdateSignature(path.join(output,file),signature,version);
 platformsForUpdate[key]={url:`https://github.com/ALittlePandaMan/mijia-desktop/releases/download/v${version}/${file}`,signature};
}
const changelog=fs.readFileSync('CHANGELOG.md','utf8');
const notes=changelog.split(/^## /m).find(section=>section.startsWith(version+' ')||section.startsWith(`[${version}]`))?.trim().slice(0,16000);
if(!notes) throw Error('Missing release notes.');
fs.writeFileSync(path.join(output,'latest.json'),JSON.stringify({version,notes,pub_date:new Date().toISOString(),platforms:platformsForUpdate},null,2)+'\n');
const latest=fs.readFileSync(path.join(output,'latest.json'));
artifacts.push({file:'latest.json',bytes:latest.length,sha256:createHash('sha256').update(latest).digest('hex')});
artifacts.sort((a,b)=>a.file.localeCompare(b.file,'en'));
fs.writeFileSync(path.join(output,'SHA256SUMS'),artifacts.map(a=>`${a.sha256}  ${a.file}`).join('\n')+'\n');
fs.writeFileSync(path.join(output,'SHA256.json'),JSON.stringify({version,commit:process.env.GITHUB_SHA,artifacts},null,2)+'\n');
console.log('Verified six platforms and four signed Windows updater packages.');
