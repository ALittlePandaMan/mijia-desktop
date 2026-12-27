import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
const sharedFiles=['COPYING.LGPLv2.1','ffmpeg-source.tar.xz','build-decoder.sh','media-decoder.json','manifest.json'];
export const mediaDecoderFiles=Object.freeze(['mijia-media-decoder.exe','avcodec-63.dll','avformat-63.dll','avutil-61.dll','swscale-10.dll','swresample-7.dll',...sharedFiles]);
const unixDecoderFiles={
 linux:Object.freeze(['mijia-media-decoder','libavcodec.so.63','libavformat.so.63','libavutil.so.61','libswscale.so.10','libswresample.so.7',...sharedFiles]),
 macos:Object.freeze(['mijia-media-decoder','libavcodec.63.dylib','libavformat.63.dylib','libavutil.61.dylib','libswscale.10.dylib','libswresample.7.dylib',...sharedFiles]),
};
export function mediaDecoderFilesFor(os='windows'){
 if(os==='windows')return mediaDecoderFiles;
 if(os==='linux'||os==='macos')return unixDecoderFiles[os];
 throw Error('Unsupported decoder operating system.');
}
export function verifyMediaDecoder(directory,arch='x64',os='windows'){
 if(!['x64','arm64'].includes(arch))throw Error('Unsupported decoder architecture.');
 const expectedFiles=mediaDecoderFilesFor(os);
 const actual=fs.readdirSync(directory).sort();
 if(JSON.stringify(actual)!==JSON.stringify([...expectedFiles].sort()))throw Error('Preview decoder distribution differs from the exact file list.');
 const manifest=JSON.parse(fs.readFileSync(path.join(directory,'manifest.json'),'utf8').replace(/^\uFEFF/,''));
 const expected=JSON.parse(fs.readFileSync('native/media-decoder.json','utf8'));
 if(JSON.stringify(manifest.source)!==JSON.stringify(expected))throw Error('Preview decoder source identity mismatch.');
 const members=new Map(manifest.files.map(entry=>[entry.file,entry]));
 if(members.size!==expectedFiles.length-1)throw Error('Incomplete decoder manifest.');
 for(const file of expectedFiles){if(file==='manifest.json')continue;const bytes=fs.readFileSync(path.join(directory,file)),entry=members.get(file);if(!entry||entry.bytes!==bytes.length||entry.sha256!==createHash('sha256').update(bytes).digest('hex'))throw Error('Preview decoder hash mismatch: '+file);
  if(os==='windows'&&/\.(?:exe|dll)$/.test(file)){const pe=bytes.readUInt32LE(0x3c);if(bytes.toString('ascii',0,2)!=='MZ'||bytes.toString('ascii',pe,pe+4)!=='PE\0\0'||bytes.readUInt16LE(pe+4)!==(arch==='arm64'?0xaa64:0x8664))throw Error('Incorrect decoder binary architecture: '+file);}
  else if(os==='linux'&&(file==='mijia-media-decoder'||/\.so\.\d+$/.test(file))){if(bytes.length<20||bytes.toString('hex',0,4)!=='7f454c46'||bytes.readUInt16LE(18)!==(arch==='arm64'?183:62))throw Error('Incorrect decoder binary architecture: '+file);}
  else if(os==='macos'&&(file==='mijia-media-decoder'||/\.dylib$/.test(file))){if(bytes.length<8||bytes.readUInt32LE(0)!==0xfeedfacf||bytes.readUInt32LE(4)!==(arch==='arm64'?0x0100000c:0x01000007))throw Error('Incorrect decoder binary architecture: '+file);}
 }
 if(members.get('ffmpeg-source.tar.xz').sha256!==expected.sourceSha256)throw Error('Decoder source archive mismatch.');
 return manifest;
}
export function copyMediaDecoder(destination,source='src-tauri/media-decoder',arch='x64'){
 verifyMediaDecoder(source,arch,'windows');const target=path.join(destination,'media-decoder');fs.mkdirSync(target,{recursive:true});
 for(const file of mediaDecoderFiles)fs.copyFileSync(path.join(source,file),path.join(target,file));
}
