import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {execFileSync} from 'node:child_process';

const limit = 2.5 * 1024 * 1024;

// Preserve the exact client binary and NSIS compressor used by the real bundle.
export function checkWindowsTelemetrySize(release, installer) {
  const template = path.join(release, 'nsis', 'x64');
  const source = fs.readFileSync(path.join(template, 'installer.nsi'), 'utf8');
  const lines = source.split(/\r?\n/);
  const includes = lines.filter(line => /^!include ".*[\\/]telemetry-hooks\.nsh"$/.test(line));
  if (includes.length !== 1 || !source.includes('!define OUTFILE "nsis-output.exe"')) {
    throw Error('The generated NSIS template cannot be used for the telemetry size comparison.');
  }
  const temporary = fs.mkdtempSync(path.join(os.tmpdir(), 'mijia-nsis-baseline-'));
  try {
    for (const entry of fs.readdirSync(template)) {
      if (entry.endsWith('.nsh')) fs.copyFileSync(path.join(template, entry), path.join(temporary, entry));
    }
    const baseline = lines.filter(line => line !== includes[0] &&
      !line.includes('licenses\\sources\\hardware-telemetry')).join('\r\n')
      .replace('!define OUTFILE "nsis-output.exe"', '!define OUTFILE "size-baseline.exe"');
    const script = path.join(temporary, 'installer.nsi');
    fs.writeFileSync(script, baseline.startsWith('\uFEFF') ? baseline : '\uFEFF' + baseline);
    const compiler = path.join(process.env.LOCALAPPDATA, 'tauri', 'NSIS', 'makensis.exe');
    execFileSync(compiler, ['/V1', script], {cwd: temporary, timeout: 180000, windowsHide: true});
    const baselineBytes = fs.statSync(path.join(temporary, 'size-baseline.exe')).size;
    const installerBytes = fs.statSync(installer).size;
    const deltaBytes = installerBytes - baselineBytes;
    const result = {baselineBytes, installerBytes, deltaBytes, limitBytes: limit};
    console.log(JSON.stringify({windowsTelemetrySize: result}));
    if (deltaBytes > limit) throw Error(`Telemetry adds ${deltaBytes} bytes. The budget is ${limit} bytes.`);
    return result;
  } finally {
    fs.rmSync(temporary, {recursive: true, force: true});
  }
}
