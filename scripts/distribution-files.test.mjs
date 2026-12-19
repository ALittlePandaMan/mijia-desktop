import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {distributionDocuments, licenseDirectories, licenseFiles, telemetrySourceDirectory, copyDistributionFiles, copyWindowsHardwareBroker, verifyWindowsTelemetryPayload, windowsHardwareBroker} from './distribution-files.mjs';

test('macOS keeps shared notices and omits the Windows worker and updater packages', () => {
  const base = JSON.parse(fs.readFileSync('src-tauri/tauri.conf.json', 'utf8')).bundle;
  const mac = JSON.parse(fs.readFileSync('src-tauri/tauri.macos.conf.json', 'utf8')).bundle;
  // Tauri applies JSON Merge Patch. A null entry removes just this directory.
  assert.equal(mac.resources['media-decoder/'], null);
  assert.equal(mac.resources['../docs/MACOS.md'], 'docs/MACOS.md');
  for (const [source, destination] of Object.entries(mac.resources)) {
    if (destination !== null) assert(fs.statSync(path.join('src-tauri', source)).isFile());
  }
  assert.deepEqual(mac.targets, ['app', 'dmg']);
  assert.equal(mac.createUpdaterArtifacts, false);
  assert.equal(base.createUpdaterArtifacts, true);
  assert.equal(base.resources['media-decoder/'], 'media-decoder/');
  assert.equal(base.resources['../LICENSE'], 'LICENSE');
  assert.equal(base.externalBin, undefined);
  assert.equal(mac.externalBin, undefined);
  assert(base.icon.includes('icons/icon.icns'));
  assert.equal(fs.readFileSync('src-tauri/icons/icon.icns').toString('ascii', 0, 4), 'icns');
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
