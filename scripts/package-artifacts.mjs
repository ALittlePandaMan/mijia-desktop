// Package and inspect build files only. Never launches the built application.
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {verifyUpdateSignature} from './updater-signatures.mjs';
import {copyDistributionFiles, copyWindowsHardwareBroker, telemetrySourceDirectory, verifyWindowsTelemetryPayload, windowsHardwareBroker} from './distribution-files.mjs';
import {copyMediaDecoder} from './media-decoder-files.mjs';
import {checkWindowsTelemetrySize} from './windows-telemetry-size.mjs';
import {targets} from './release-platforms.mjs';
const unsignedLocal = process.argv[3] === '--unsigned-local';
if (process.argv[3] && !unsignedLocal) throw Error('Unknown packaging option.');
const platform = process.argv[2], target = targets[platform];
if (!target) throw Error('Expected a supported platform identifier.');
const version = JSON.parse(fs.readFileSync('package.json', 'utf8')).version;
const release = path.resolve(process.env.CARGO_TARGET_DIR ?? 'src-tauri/target', target, 'release'), bundle = path.join(release, 'bundle');
const output = path.resolve(process.env.MIJIA_ARTIFACTS_ROOT ?? 'artifacts', platform); fs.mkdirSync(output, {recursive:true});
const prefix = `mijia-desktop-v${version}-${platform}`, files = [];
function walk(directory) { return fs.readdirSync(directory, {withFileTypes:true}).flatMap(entry => entry.isDirectory() ? walk(path.join(directory, entry.name)) : [path.join(directory, entry.name)]); }
function one(list, description) { if(list.length !== 1) throw Error(`Expected one ${description}, found ${list.length}.`); return list[0]; }
function copy(source, suffix) { const name=prefix+suffix; fs.copyFileSync(source, path.join(output,name)); files.push(name); return name; }
function signUpdaterPackage(file) {
 const filename=path.join(output,file);
 // The key comes only from the CI secret or the caller's protected key path.
 execFileSync(process.execPath,['node_modules/@tauri-apps/cli/tauri.js','signer','sign','--app-version',version,filename],{stdio:'pipe'});
 verifyUpdateSignature(filename,fs.readFileSync(filename+'.sig','utf8'),version);
 files.push(file+'.sig');
}
function machine(binary, expected, kind) {
 const buffer=fs.readFileSync(binary);
 let actual;
 if(kind==='pe'){ if(buffer.toString('ascii',0,2)!=='MZ') throw Error('Invalid Windows executable.'); const pe=buffer.readUInt32LE(0x3c); if(buffer.toString('ascii',pe,pe+4)!=='PE\0\0') throw Error('Invalid PE header.'); actual=buffer.readUInt16LE(pe+4); }
 else if(kind==='elf'){ if(buffer.toString('hex',0,4)!=='7f454c46') throw Error('Invalid ELF file.'); actual=buffer.readUInt16LE(18); }
 else { if(buffer.readUInt32LE(0)!==0xfeedfacf) throw Error('Expected a thin 64-bit Mach-O file.'); actual=buffer.readUInt32LE(4); }
 if(actual!==expected) throw Error(`Wrong ${kind} architecture: ${actual}.`);
}
function zip(stage, archivePath, portable = false) {
 const inspect = portable ? `$zip=[IO.Compression.ZipFile]::OpenRead($env:MIJIA_RELEASE_ZIP);try{foreach($item in $zip.Entries){if($item.Name -match '\\.(?:zip|crate)$|^(?:mijia-telemetry-service|PawnIO_setup)'){throw 'Unexpected portable contents.'}};$stream=$zip.GetEntry('mijia-desktop.exe').Open();$sha=[Security.Cryptography.SHA256]::Create();try{([BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-','').ToLowerInvariant()}finally{$stream.Dispose();$sha.Dispose()}}finally{$zip.Dispose()}` : '';
 const script=`$ErrorActionPreference='Stop';Add-Type -AssemblyName System.IO.Compression.FileSystem;[IO.Compression.ZipFile]::CreateFromDirectory($env:MIJIA_RELEASE_STAGE,$env:MIJIA_RELEASE_ZIP,[IO.Compression.CompressionLevel]::Optimal,$false);${inspect}`;
 return execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',script],{encoding:'utf8',env:{...process.env,MIJIA_RELEASE_STAGE:stage,MIJIA_RELEASE_ZIP:archivePath}}).trim();
}
let telemetry, windowsTelemetrySize;
const arch=platform.split('-')[1], arm=arch==='arm64';
if(platform.startsWith('windows-')) {
 const pe=arm?0xaa64:0x8664;
 const binary=path.join(release,'mijia-desktop.exe'); machine(binary,pe,'pe');
 machine(path.join(release,windowsHardwareBroker),pe,'pe');
 if(!arm) telemetry=verifyWindowsTelemetryPayload('src-tauri/telemetry-payload',binary);
 const installer=one(walk(path.join(bundle,'nsis')).filter(name=>name.endsWith('-setup.exe')),'NSIS installer');
 if(!arm) windowsTelemetrySize=checkWindowsTelemetrySize(release,installer);
 copy(installer,'-setup.exe');
 const stage=fs.mkdtempSync(path.join(output,'.portable-'));
 fs.writeFileSync(path.join(stage,'.mijia-desktop-portable'),'1\n');
 fs.copyFileSync(binary,path.join(stage,'mijia-desktop.exe'));
 copyWindowsHardwareBroker(stage,binary);
 copyDistributionFiles(stage);
 copyMediaDecoder(stage,undefined,arch);
 const archive=prefix+'-portable.zip', archivePath=path.join(output,archive);
 const zipHash=zip(stage,archivePath,true);
 if(zipHash!==createHash('sha256').update(fs.readFileSync(binary)).digest('hex')) throw Error('Portable EXE mismatch.');
 fs.rmSync(stage,{recursive:true});
 files.push(archive);
 if(!unsignedLocal)for(const file of [...files]) signUpdaterPackage(file);
 if(!arm){
 const sources=prefix+'-telemetry-sources.zip';
 zip(path.resolve(telemetrySourceDirectory),path.join(output,sources));
 files.push(sources);
 }
} else if(platform.startsWith('linux-')) {
 machine(path.join(release,'mijia-desktop'),arm?183:62,'elf');
 const deb=one(walk(path.join(bundle,'deb')).filter(name=>name.endsWith('.deb')),'Debian package');
 const field=key=>execFileSync('dpkg-deb',['--field',deb,key],{encoding:'utf8'}).trim();
 if(field('Package')!=='mijia-desktop'||field('Architecture')!==(arm?'arm64':'amd64')) throw Error('Unexpected Debian package or architecture.');
 const rpm=one(walk(path.join(bundle,'rpm')).filter(name=>name.endsWith('.rpm')),'RPM package');
 if(execFileSync('rpm',['-qp','--queryformat','%{NAME} %{ARCH}',rpm],{encoding:'utf8'}).trim()!==(arm?'mijia-desktop aarch64':'mijia-desktop x86_64')) throw Error('Unexpected RPM package or architecture.');
 const debFile=copy(deb,'.deb'), rpmFile=copy(rpm,'.rpm');
 if(!unsignedLocal){ signUpdaterPackage(debFile); signUpdaterPackage(rpmFile); }
 // Only collect AppImage when requested explicitly. Never pick up an old build.
 if(process.env.MIJIA_INCLUDE_APPIMAGE==='1'){
  const appImage=one(walk(path.join(bundle,'appimage')).filter(name=>name.endsWith('.AppImage')),'AppImage');
  machine(appImage,arm?183:62,'elf'); copy(appImage,'.AppImage');
 }
} else {
 const app=one(fs.readdirSync(path.join(bundle,'macos')).filter(name=>name.endsWith('.app')),'macOS app');
 const appPath=path.join(bundle,'macos',app); machine(path.join(appPath,'Contents','MacOS','mijia-desktop'),platform==='macos-arm64'?0x0100000c:0x01000007,'macho');
 execFileSync('codesign',['--verify','--deep','--strict',appPath],{stdio:'inherit'});
 const dmg=one(walk(path.join(bundle,'dmg')).filter(name=>name.endsWith('.dmg')),'DMG');
 execFileSync('hdiutil',['verify',dmg],{stdio:'inherit'});
 copy(dmg,'.dmg');
 const archive=prefix+'.app.tar.gz'; execFileSync('tar',['-czf',path.join(output,archive),'-C',path.dirname(appPath),path.basename(appPath)],{env:{...process.env,COPYFILE_DISABLE:'1'}}); files.push(archive);
 if(!unsignedLocal) signUpdaterPackage(archive);
}
const artifacts=files.map(file=>{const bytes=fs.readFileSync(path.join(output,file));return {file,bytes:bytes.length,sha256:createHash('sha256').update(bytes).digest('hex')};});
fs.writeFileSync(path.join(output,'build.json'),JSON.stringify({version,platform,target,commit:process.env.GITHUB_SHA??null,artifacts,telemetry,windowsTelemetrySize,unsignedLocal,scope:'static build/package inspection only; no application/UI/device execution'},null,2)+'\n');
console.log(JSON.stringify({platform,artifacts},null,2));
