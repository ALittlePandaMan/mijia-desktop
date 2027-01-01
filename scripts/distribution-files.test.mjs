import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {verifyInstalledExecutable, distributionDocuments, licenseDirectories, licenseFiles, telemetrySourceDirectory, copyDistributionFiles, copyWindowsHardwareBroker, verifyWindowsTelemetryPayload, windowsHardwareBroker} from './distribution-files.mjs';

test('license inventory follows the release locks and includes local broker provenance', () => {
  const records = JSON.parse(fs.readFileSync('licenses/dependency-inventory.json', 'utf8'));
  const digest = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
  assert.equal(records.inputs.cargoLock, digest('src-tauri/Cargo.lock'));
  assert.equal(records.inputs.packageLock, digest('package-lock.json'));
  assert.equal(records.inputs.telemetryNuGetLock, digest('src-tauri/telemetry-service/packages.lock.json'));
  for (const dep of [...records.cargo, ...records.npm]) {
    for (const file of dep.texts) assert.equal(digest(file.path), file.sha256, file.path);
    if (dep.sourceArchive) assert.equal(digest(dep.sourceArchive.path), dep.sourceArchive.sha256, dep.name);
  }
  const broker = records.cargo.find(p => p.name === 'mijia-hardware-broker');
  assert.equal(broker.source, 'src-tauri/hardware-broker');
  assert.deepEqual(broker.texts, [{path: 'LICENSE', sha256: digest('LICENSE')}]);
});

test('installer and portable share the exact public document list', () => {
  const resources = JSON.parse(fs.readFileSync('src-tauri/tauri.conf.json', 'utf8')).bundle.resources;
  assert.deepEqual(Object.keys(resources).sort(), [
    ...distributionDocuments.map(name => '../' + name),
    ...licenseDirectories.map(name => '../licenses/' + name + '/'),
    ...licenseFiles.map(name => '../licenses/' + name),
    '../' + telemetrySourceDirectory + '/*.txt', '../' + telemetrySourceDirectory + '/sources.json',
    'media-decoder/',
  ].sort());
  for (const name of distributionDocuments) {
    assert.equal(fs.statSync(name).isFile(), true, name);
    assert.equal(resources['../' + name], name);
  }
});

test('copy distributes allowlisted documents and license bytes without development records', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'mijia-distribution-'));
  try {
    const source = path.join(root, 'source'), output = path.join(root, 'output');
    for (const name of distributionDocuments) {
      fs.mkdirSync(path.dirname(path.join(source, name)), {recursive: true});
      fs.writeFileSync(path.join(source, name), 'public:' + name);
    }
    fs.mkdirSync(path.join(source, 'licenses'), {recursive: true});
    for (const name of licenseDirectories) fs.mkdirSync(path.join(source, 'licenses', name));
    for (const name of licenseFiles) fs.writeFileSync(path.join(source, 'licenses', name), Buffer.from([0, 13, 10, 255]));
    const telemetry = path.join(source, telemetrySourceDirectory);
    fs.mkdirSync(telemetry, {recursive: true});
    for (const name of ['sources.json', 'LHM.zip', 'LHM.zip.LICENSE.txt']) fs.writeFileSync(path.join(telemetry, name), 'fixture');
    fs.writeFileSync(path.join(source, 'docs', 'PRIVATE_REVIEW.md'), 'not distributed');
    copyDistributionFiles(output, source);
    for (const name of distributionDocuments) assert.equal(fs.readFileSync(path.join(output, name), 'utf8'), 'public:' + name);
    assert.equal(fs.existsSync(path.join(output, 'docs', 'PRIVATE_REVIEW.md')), false);
    assert.deepEqual(fs.readFileSync(path.join(output, 'licenses', 'github-octicons-LICENSE')), Buffer.from([0, 13, 10, 255]));
    assert.deepEqual(fs.readdirSync(path.join(output, telemetrySourceDirectory)).sort(), ['LHM.zip.LICENSE.txt', 'sources.json']);
  } finally {
    fs.rmSync(root, {recursive: true, force: true});
  }
});

test('Windows installer and portable distribution bind the bundled broker', () => {
  const windowsConfig = JSON.parse(fs.readFileSync('src-tauri/tauri.windows.conf.json', 'utf8'));
  assert(windowsConfig.bundle.externalBin.some(bin => path.basename(bin) + '.exe' === windowsHardwareBroker));
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'mijia-broker-distribution-'));
  try {
    const payload = Buffer.from('mock broker payload');
    const executable = path.join(directory, 'mijia-desktop.exe');
    const broker = path.join(directory, windowsHardwareBroker);
    const digest = createHash('sha256').update(payload).digest('hex');
    const portable = path.join(directory, 'portable');
    fs.mkdirSync(portable);
    fs.writeFileSync(executable, Buffer.from(digest));
    fs.writeFileSync(broker, payload);
    copyWindowsHardwareBroker(portable, executable);
    assert.deepEqual(fs.readFileSync(path.join(portable, windowsHardwareBroker)), payload);
    fs.writeFileSync(broker, 'unexpected broker contents');
    assert.throws(() => copyWindowsHardwareBroker(portable, executable), /embedded digest/);
  } finally {
    fs.rmSync(directory, {recursive: true, force: true});
  }
});

test('telemetry payload manifest and executable bind every installer-only file', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'mijia-telemetry-distribution-'));
  try {
    const build = path.join(root, 'mijia-desktop.exe');
    const name = 'mijia-telemetry-service.exe';
    const digest = value => createHash('sha256').update(value).digest('hex');
    fs.mkdirSync(path.join(root, 'service'));
    fs.writeFileSync(path.join(root, 'service', name), 'service');
    const manifest = JSON.stringify({
      format: 2, framework: 'net472',
      pawnIoUrl: 'https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe',
      pawnIoSha256: '1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032',
      serviceFiles: {[name]:digest('service')},
    });
    fs.writeFileSync(path.join(root, 'manifest.json'), manifest);
    fs.writeFileSync(build, digest(manifest));
    assert.equal(verifyWindowsTelemetryPayload(root, build).serviceSha256,digest('service'));
    fs.writeFileSync(path.join(root, 'PawnIO_setup.exe'), 'unexpected bundled driver');
    assert.throws(()=>verifyWindowsTelemetryPayload(root, build), /incomplete/);
    fs.unlinkSync(path.join(root, 'PawnIO_setup.exe'));
    fs.writeFileSync(path.join(root, 'service', name), 'replacement');
    assert.throws(()=>verifyWindowsTelemetryPayload(root, build), /SHA-256/);
    fs.writeFileSync(build, 'different build');
    assert.throws(()=>verifyWindowsTelemetryPayload(root, build), /embedded digest/);
  } finally { fs.rmSync(root, {recursive:true,force:true}); }
});

test('the installer deploys PawnIO before starting telemetry and treats driver failure as nonfatal', () => {
  const hooks = fs.readFileSync('src-tauri/windows/telemetry-hooks.nsh', 'utf8');
  const postinstall = hooks.match(/!macro NSIS_HOOK_POSTINSTALL\r?\n([\s\S]*?)!macroend/)[1];
  const deploy = postinstall.indexOf('!insertmacro TelemetryRun "--deploy-pawnio"');
  const install = postinstall.indexOf('!insertmacro TelemetryRun "--install-service"');
  assert(deploy >= 0 && deploy < install);
  assert.match(postinstall.slice(0, deploy), /\$TelemetryFramework >= 461808/);
  assert.match(hooks, /NDP\\v4\\Full" "Release"/);
  assert.doesNotMatch(postinstall.slice(deploy, install), /TelemetryFailure|Abort/);
  assert.match(postinstall.slice(install), /TelemetryFailure/);
  const stage = fs.readFileSync('scripts/stage-windows-telemetry.ps1', 'utf8');
  assert.doesNotMatch(stage, /File .*PawnIO_setup\.exe|Invoke-WebRequest/);
  const driver = fs.readFileSync('src-tauri/telemetry-service/PawnIo.cs', 'utf8');
  assert.match(driver, /finally\s*\{\s*File\.Delete\(file\);/);
});

import {targets,releaseFiles,updaterFiles} from './release-platforms.mjs';
import {mediaDecoderFilesFor,verifyMediaDecoder} from './media-decoder-files.mjs';

test('NSIS may change only the first Tauri bundle type marker in the client',()=>{
 const portable=Buffer.from('MZ..__TAURI_BUNDLE_TYPE_VAR_UNK..__TAURI_BUNDLE_TYPE_VAR_UNK..');
 const installed=Buffer.from(portable.toString().replace('VAR_UNK','VAR_NSS'));
 verifyInstalledExecutable(installed,portable);
 assert.throws(()=>verifyInstalledExecutable(portable,portable));
 installed[1]^=1;
 assert.throws(()=>verifyInstalledExecutable(installed,portable));
 assert.throws(()=>verifyInstalledExecutable(installed,installed.subarray(0,5)));
});

test('six platforms include exactly twelve user downloads and ten matching updater targets',()=>{
 const {version}=JSON.parse(fs.readFileSync('package.json','utf8'));
 const files=Object.keys(targets).flatMap(platform=>releaseFiles(version,platform));
 assert.equal(files.length,23);
 assert.equal(new Set(files).size,23);
 assert.equal(files.filter(name=>name.endsWith('-telemetry-sources.zip')).length,1);
 assert.equal(files.filter(name=>name.endsWith('.sig')).length,10);
 const updates=updaterFiles(version);
 assert.equal(Object.keys(updates).length,10);
 for(const cpu of ['x86_64','aarch64']){
  const arch=cpu==='aarch64'?'arm64':'x64';
  for(const portable of [true,false]){
   const file=updates['windows-'+cpu+(portable?'-portable':'')];
   assert.equal(file,`mijia-desktop-v${version}-windows-${arch}-${portable?'portable.zip':'setup.exe'}`);
   assert.ok(files.includes(file)&&files.includes(file+'.sig'));
  }
  for(const ext of ['deb','rpm']){
   const file=updates[`linux-${cpu}-${ext}`];
   assert.equal(file,`mijia-desktop-v${version}-linux-${arch}.${ext}`);
   assert.ok(files.includes(file)&&files.includes(file+'.sig'));
  }
  const macFile=updates[`darwin-${cpu}`];
  assert.equal(macFile,`mijia-desktop-v${version}-macos-${arch}.app.tar.gz`);
  assert.ok(files.includes(macFile)&&files.includes(macFile+'.sig'));
 }
});

test('common installer hooks only clean up notifications and x64 opts in to telemetry',()=>{
 const hook=profile=>JSON.parse(fs.readFileSync('src-tauri/tauri.'+profile+'.conf.json','utf8')).bundle.windows.nsis.installerHooks;
 for(const profile of ['windows','windows-x64']){
  const text=fs.readFileSync('src-tauri/'+hook(profile),'utf8');
  assert.match(text,/notification-macros\.nsh/);
  assert.match(text,/hardware-control-macros\.nsh/);
  assert.match(text,/!insertmacro RemoveNotificationRegistration/);
  assert.match(text,/!insertmacro StopHardwareControlService/);
  assert.match(text,/!insertmacro InstallHardwareControlServiceIfOptedIn/);
  assert.match(text,/!insertmacro RemoveHardwareControlService/);
  assert.equal(text.includes('payload-files.nsh'),profile==='windows-x64');
  if(profile==='windows')assert.doesNotMatch(text,/telemetry|PawnIO/i);
 }
 const hwMacros=fs.readFileSync('src-tauri/windows/hardware-control-macros.nsh','utf8');
 assert.match(hwMacros,/StrCpy \$HardwareControlOptIn "0"/);
 assert.match(hwMacros,/--stop-service/);
 assert.match(hwMacros,/--remove-service/);
 assert.match(hwMacros,/--install-service/);
 const macro=name=>hwMacros.split('!macro '+name+'\n')[1].split('!macroend')[0];
 const detect=macro('DetectHardwareControlService');
 assert.match(detect,/ReadRegStr .*"ImagePath"[\s\S]*\$0 == '"\$\{HW_CONTROL_BROKER_EXE\}" --service'/);
 const before=macro('StopHardwareControlService');
 assert.match(before,/!insertmacro DetectHardwareControlService[\s\S]*\$HardwareControlOptIn == "1"[\s\S]*--stop-service[\s\S]*\$\{GetOptions\} \$CMDLINE "\/INSTALL_HARDWARE_CONTROL="/);
 assert.match(macro('RemoveHardwareControlService'),/!insertmacro DetectHardwareControlService[\s\S]*\$HardwareControlOptIn == "1"[\s\S]*--remove-service/);
 const steps=hwMacros.split('nsExec::ExecToStack').slice(1);
 assert.equal(steps.length,3);
 for(const step of steps){
  assert.match(step.split('!macroend')[0],/Pop \$0\s+Pop \$1\s+\$\{If\} \$0 != "0"\s+SetErrorLevel 2\s+Abort/);
 }
});

test('decoder manifest verification validates Windows PE, Linux ELF, and macOS Mach-O binaries',()=>{
 const source=JSON.parse(fs.readFileSync('native/media-decoder.json','utf8'));
 const sha=bytes=>createHash('sha256').update(bytes).digest('hex');
 const fakeBinary=(osName,arch)=>{
  const buf=Buffer.alloc(128);
  if(osName==='windows'){
   buf.write('MZ',0,'ascii');buf.writeUInt32LE(64,0x3c);buf.write('PE\0\0',64,'ascii');
   buf.writeUInt16LE(arch==='arm64'?0xaa64:0x8664,68);
  }else if(osName==='linux'){
   Buffer.from('7f454c46','hex').copy(buf,0);
   buf.writeUInt16LE(arch==='arm64'?183:62,18);
  }else{
   buf.writeUInt32LE(0xfeedfacf,0);
   buf.writeUInt32LE(arch==='arm64'?0x0100000c:0x01000007,4);
  }
  return buf;
 };
 for(const osName of ['windows','linux','macos']){
  for(const arch of ['x64','arm64']){
   const dir=fs.mkdtempSync(path.join(os.tmpdir(),`mijia-decoder-${osName}-${arch}-`));
   try{
    const list=mediaDecoderFilesFor(osName).filter(name=>name!=='manifest.json');
    const files=[];
    for(const name of list){
     let content;
     if(name==='ffmpeg-source.tar.xz'){
      // Match expected hash by patching source object for this offline fixture.
      content=Buffer.from('offline-source-fixture');
     }else if(name==='COPYING.LGPLv2.1'||name==='build-decoder.sh'||name==='media-decoder.json'){
      content=Buffer.from('meta:'+name);
     }else{
      content=fakeBinary(osName,arch);
     }
     fs.writeFileSync(path.join(dir,name),content);
     files.push({file:name,bytes:content.length,sha256:sha(content)});
    }
    // Verify real sourceSha256 check rejects a mismatched source archive.
    fs.writeFileSync(path.join(dir,'manifest.json'),JSON.stringify({schemaVersion:1,source,files}));
    assert.throws(()=>verifyMediaDecoder(dir,arch,osName),/source archive mismatch/);
    // Wrong architecture is caught before the source archive check.
    const otherArch=arch==='x64'?'arm64':'x64';
    assert.throws(()=>verifyMediaDecoder(dir,otherArch,osName),/Incorrect decoder binary architecture/);
   }finally{fs.rmSync(dir,{recursive:true,force:true});}
  }
 }
});
