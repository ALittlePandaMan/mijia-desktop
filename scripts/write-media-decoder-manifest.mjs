import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {mediaDecoderFilesFor,verifyMediaDecoder} from './media-decoder-files.mjs';

const dest=process.argv[2];
if(!dest)throw Error('Decoder output directory is required');
const os=process.env.MIJIA_MEDIA_OS||'windows';
const arch=process.env.MIJIA_MEDIA_ARCH||'x64';
if(process.argv[3]==='--verify'){
 verifyMediaDecoder(dest,arch,os);
 console.log(`Verified downloaded ${os} (${arch}) decoder components.`);
 process.exit(0);
}
const source=JSON.parse(fs.readFileSync('native/media-decoder.json','utf8'));
const files=mediaDecoderFilesFor(os).filter(file=>file!=='manifest.json').sort().map(file=>{
 const bytes=fs.readFileSync(path.join(dest,file));
 return {file,bytes:bytes.length,sha256:createHash('sha256').update(bytes).digest('hex')};
});
fs.writeFileSync(path.join(dest,'manifest.json'),JSON.stringify({schemaVersion:1,source,files},null,2)+'\n');
verifyMediaDecoder(dest,arch,os);
console.log(`Verified all ${os} (${arch}) decoder components and the LGPL source archive.`);
