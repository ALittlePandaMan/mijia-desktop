import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const [destination] = process.argv.slice(2);
const { GITHUB_SHA: commit, GITHUB_RUN_NUMBER, GITHUB_RUN_ATTEMPT } = process.env;
const run = Number(GITHUB_RUN_NUMBER), attempt = Number(GITHUB_RUN_ATTEMPT);
assert.ok(destination && /^[a-f0-9]{40}$/.test(commit ?? '') &&
  [run, attempt].every(value => Number.isSafeInteger(value) && value > 0));
const output = path.resolve(destination);
const source = path.resolve('out');
assert.ok(output !== source && !output.startsWith(source + path.sep));
const homepage = fs.readFileSync(path.join(source, 'index.html'), 'utf8');
assert.ok(homepage.includes('href="/demo/"') && fs.existsSync(path.join(source, 'demo/index.html')));
assert.ok(!fs.existsSync(path.join(source, 'api')) && !fs.existsSync(path.join(source, 'vps-sync')));

fs.mkdirSync(output, { recursive: true });
const temporary = path.join(output, 'site.tar.gz');
execFileSync('tar', ['-czf', temporary, '-C', source, '.'], { stdio: 'inherit' });
const archive = fs.readFileSync(temporary);
assert.ok(archive.length <= 64 * 1024 * 1024, 'VPS archive exceeds its download limit');
const sha256 = createHash('sha256').update(archive).digest('hex');
const file = `site-${sha256}.tar.gz`;
fs.renameSync(temporary, path.join(output, file));
fs.writeFileSync(path.join(output, 'manifest.json'), JSON.stringify({
  commit, run, attempt, file, sha256, bytes: archive.length,
}, null, 2) + '\n');
console.log(`Packaged VPS website for ${commit.slice(0, 7)} (${archive.length} bytes).`);
