import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { permittedLicense } from './license-policy.mjs';

const options = process.argv.slice(2);
if (options.some((option) => option !== '--list')) {
  console.error('Usage: node tools/check-licenses.mjs [--list]');
  process.exit(2);
}

// Cargo metadata resolves every target without --filter-platform. The npm
// lockfile lists optional packages for platforms other than the current host.
const metadata = JSON.parse(execFileSync('cargo', [
  'metadata', '--format-version', '1', '--locked', '--all-features',
], { maxBuffer: 64 * 1024 * 1024, windowsHide: true }));
const read = (name) => JSON.parse(readFileSync(name, 'utf8'));
const npm = read('package-lock.json').packages;
const root = read('package.json');
let blocked = 0;
let checked = 0;
if (!['LICENSE', 'LICENSE.md', 'LICENSE.txt'].some(existsSync)) {
  console.error('Blocked missing project license file');
  blocked++;
}
function check(manager, name, version, terms) {
  checked++;
  const choice = permittedLicense(terms, manager === 'cargo');
  const key = name + '@' + version;
  if (choice) {
    if (options.includes('--list')) console.log(manager, key, choice);
    return;
  }
  console.error('Blocked', manager, key, terms ?? 'missing license');
  blocked++;
}
for (const p of metadata.packages)
  check('cargo', p.name, p.version, p.license);
check('npm', root.name, root.version, root.license);
for (const [path, p] of Object.entries(npm)) {
  if (path) check('npm', p.name ?? path.split('node_modules/').at(-1), p.version, p.license);
}
console.log('Checked', checked, 'package declarations across all platforms and build paths.');
if (blocked) process.exitCode = 1;
