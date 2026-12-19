// Shows the Leave Tracker version and raises it everywhere it is stored (run before each release build).
//   npm run version:raise              -> shows it and asks: 1 patch / 2 minor / 3 major / or type a version
//   npm run version:raise -- patch     (or minor / major / 0.2.0) -> no question
//   npm run version:raise -- show      -> only shows it
// Files: src-tauri/tauri.conf.json (the one the app and updater read), src-tauri/Cargo.toml, package.json, package-lock.json.
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createInterface } from 'node:readline/promises';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const FILES = [
  ['src-tauri/tauri.conf.json', /("version"\s*:\s*")(\d+\.\d+\.\d+)(")/],
  ['src-tauri/Cargo.toml', /(^\[package\][\s\S]*?^version\s*=\s*")(\d+\.\d+\.\d+)(")/m],
  ['package.json', /("version"\s*:\s*")(\d+\.\d+\.\d+)(")/],
  ['package-lock.json', /("version"\s*:\s*")(\d+\.\d+\.\d+)(")/g],
];
const fail = (m) => { console.error(m); process.exit(1); };
const read = (f) => readFileSync(join(root, f), 'utf8');

const current = read(FILES[0][0]).match(FILES[0][1])?.[2] || fail('No version in src-tauri/tauri.conf.json.');
const [maj, min, pat] = current.split('.').map(Number);
const next = { patch: `${maj}.${min}.${pat + 1}`, minor: `${maj}.${min + 1}.0`, major: `${maj + 1}.0.0` };
console.log(`\nLeave Tracker is now version ${current}`);

const args = process.argv.slice(2);
let pick = (args[0] || '').trim().toLowerCase();
if (pick === 'show') process.exit(0);
if (!pick) {
  console.log(`
  1  patch  ${next.patch}   a fix or a small change
  2  minor  ${next.minor}   new features
  3  major  ${next.major}    a big change
  or type a version, e.g. ${next.minor}   (Enter = cancel)`);
  const rl = createInterface({ input: process.stdin, output: process.stdout });
  pick = (await rl.question('\nWhich one? ')).trim().toLowerCase();
  rl.close();
  if (!pick) { console.log('Nothing changed.'); process.exit(0); }
}
const to = { 1: next.patch, patch: next.patch, 2: next.minor, minor: next.minor, 3: next.major, major: next.major }[pick] || pick;
if (!/^\d+\.\d+\.\d+$/.test(to)) fail(`"${pick}" is not 1, 2, 3, patch, minor, major or a version like ${next.patch}.`);
const n = (v) => v.split('.').map(Number);
const newer = (a, b) => { const [x, y] = [n(a), n(b)]; for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] > y[i]; return false; };
if (!newer(to, current)) fail(`${to} is not higher than ${current}: installed copies would not take it as an update.`);

for (const [f, re] of FILES) {
  if (!existsSync(join(root, f))) continue;
  const text = read(f);
  let count = 0;
  const out = text.replace(re, (m, a, _v, c) => (re.global && count++ >= 2 ? m : `${a}${to}${c}`));
  writeFileSync(join(root, f), out);
  console.log(`  ${f} -> ${to}`);
}
console.log(`\nVersion raised: ${current} -> ${to}. Now build and publish (scripts/release.ps1).`);
