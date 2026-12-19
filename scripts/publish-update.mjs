// Publish a Leave Tracker update to the board folder (the folder everyone already syncs).
//
// 1. Build with update signatures. The private key stays on the build PC, never in the project:
//      Windows (PowerShell, same window as the build):
//        $env:TAURI_SIGNING_PRIVATE_KEY = Get-Content "$HOME\.tauri\leavetracker-update.key" -Raw
//        $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""        # the key's password, empty if none
//        npm run build -- --bundles nsis --config src-tauri/tauri.updater.conf.json
//      Mac:   npm run build -- --bundles dmg
// 2. node scripts/publish-update.mjs --board "<board folder>" --notes "What changed"
//    Copies the installer + latest.json into <board folder>/_app. latest.json goes LAST, so nobody sees a
//    version before its installer has arrived. Run it once on Windows and once on the Mac (it merges).
// Options: --version 0.2.0 (default: tauri.conf.json)   --bundle <dir> (default: src-tauri/target/release/bundle)
import { readFileSync, writeFileSync, existsSync, readdirSync, copyFileSync, mkdirSync, renameSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const opt = (n) => { const i = args.indexOf(`--${n}`); return i >= 0 ? args[i + 1] : undefined; };
const fail = (m) => { console.error(`publish-update: ${m}`); process.exit(1); };

// --github: prepare the files for a GitHub release in ./release-upload and print the command (no board folder needed)
const github = args.includes('--github');
const board = github ? root : opt('board') || fail('give the board folder: --board "<folder>"  (or --github)');
if (!github && !existsSync(join(board, 'leave-tracker-board.json'))) fail(`"${board}" is not a Leave Tracker board folder (leave-tracker-board.json is missing)`);
const conf = JSON.parse(readFileSync(join(root, 'src-tauri', 'tauri.conf.json'), 'utf8'));
const version = opt('version') || conf.version;
const bundle = opt('bundle') || join(root, 'src-tauri', 'target', 'release', 'bundle');
const notes = (opt('notes') || '').trim();
const dest = github ? join(root, 'release-upload') : join(board, '_app');
mkdirSync(dest, { recursive: true });

let manifest = {};
try { manifest = JSON.parse(readFileSync(join(dest, 'latest.json'), 'utf8')); } catch (e) {}
if (manifest.version && manifest.version !== version) manifest = {}; // a new version starts clean

const find = (kind, test, signed) => {
  const dir = join(bundle, kind);
  if (!existsSync(dir)) return null;
  const f = readdirSync(dir).find((n) => test(n) && n.includes(`_${version}_`) && (!signed || existsSync(join(dir, `${n}.sig`))));
  return f ? { path: join(dir, f), name: f, sig: signed ? readFileSync(join(dir, `${f}.sig`), 'utf8').trim() : '' } : null;
};

const win = find('nsis', (n) => n.endsWith('-setup.exe'), true) || find('msi', (n) => n.endsWith('.msi'), true);
// Mac: sign the .dmg with the same update key as Windows (the app checks it before showing the file). Makes <dmg>.sig.
const macKey = join(process.env.HOME || '', '.tauri', 'leavetracker-update.key');
let mac = find('dmg', (n) => n.endsWith('.dmg'), false);
if (mac && !existsSync(`${mac.path}.sig`)) {
  if (!existsSync(macKey)) fail(`no update key at ${macKey}, so the .dmg cannot be signed.`);
  execFileSync('npx', ['tauri', 'signer', 'sign', '-f', macKey, '-p', process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD || '', mac.path], { cwd: root, stdio: 'inherit', shell: process.platform === 'win32' });
}
if (mac && existsSync(`${mac.path}.sig`)) mac.sig = readFileSync(`${mac.path}.sig`, 'utf8').trim();
if (!win && !mac) fail(`no installer of ${version} in ${bundle}. Build first (see the top of this file).`);

const outName = (n) => (github ? n.replace(/\s+/g, '-') : n); // GitHub renames files with spaces
if (win) { copyFileSync(win.path, join(dest, outName(win.name))); manifest.windows = { file: outName(win.name), signature: win.sig }; console.log(`copied ${outName(win.name)}`); }
if (mac) { copyFileSync(mac.path, join(dest, outName(mac.name))); manifest.macos = { file: outName(mac.name), signature: mac.sig || '' }; console.log(`copied ${outName(mac.name)}`); }
manifest.version = version;
manifest.notes = notes || manifest.notes || '';
manifest.pub_date = new Date().toISOString();
const tmp = join(dest, 'latest.json.tmp');
writeFileSync(tmp, JSON.stringify(manifest, null, 2) + '\n');
renameSync(tmp, join(dest, 'latest.json'));
console.log(`published ${version} to ${dest}`);
if (github) {
  const files = readdirSync(dest).filter((n) => n.includes(version) || n === 'latest.json').map((n) => `"${join(dest, n)}"`).join(' ');
  console.log(`\nNow create the GitHub release (the tag must be v${version}); latest.json must be one of its files:\n  gh release create v${version} ${files} --title "Leave Tracker ${version}" --notes "${notes.replace(/"/g, "'")}"`);
}
