import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { inflateSync } from 'node:zlib';
import { cargoArchive, sha256, sourceText } from './package-sources.mjs';

export const nsisPins = JSON.parse(readFileSync(new URL('./nsis-pins.json', import.meta.url), 'utf8'));
const syntaxVersion = '0.5.3+bat-0.27.0';
const syntaxTag = `https://codeberg.org/CosmicHarper/two-face/raw/tag/v${syntaxVersion}/generated/`;
const nugetVersion = '1.0.3800.47';
const nuget = `https://api.nuget.org/v3-flatcontainer/microsoft.web.webview2/${nugetVersion}/microsoft.web.webview2.${nugetVersion}.nupkg`;
const nsisPluginArchive = 'https://static.crates.io/crates/nsis-plugin/nsis-plugin-0.1.2.crate';
const nsisPluginHash = '0e852f681af8063801d7cc4d611e95eec8129e80987c038c4fb96e205a6e5e04';
const cargoRegistry = 'registry+https://github.com/rust-lang/crates.io-index';
const assetNotice = 'tools/release/asset-notices/';

export const noticePins = {
  'LICENSE': '42c775fb00c6566507088989c00e0ac1fda10efc21c3cf69e41e5184b6703ef2',
  [assetNotice + 'webview2-loader.txt']: '324083bf015092054be9d5851dafa1b79cbfab3331ff983476d502839515d8bb',
  [assetNotice + 'webview2-sdk-notice.txt']: '106423785c5b7eba0a8e61d1837f2132e9c828e20ad530f565d981c1df60dd90',
  [assetNotice + 'two-face-syntaxes.md']: '0f40a36dd0226c2905c787f1b3ebf280c176cd922099868a85937b3c8bb1f46b',
  [assetNotice + 'nsis-zlib.txt']: '947f7954ff8614388afe45822993d05034ed0f5bfb3242c28d907fe96c52e29e',
  [assetNotice + 'nsis-modern-ui.txt']: 'ff7e253d44ff99f27b11ce4e57a584d3a54345b093d981e1a2538f888f6e5d25',
  [assetNotice + 'nsis-tauri-utils.txt']: '1c1020fa10a6bf318717e82c911bcc54ebdfb9bb280460ae332bcb2f82f57fbe',
  [assetNotice + 'nsis-plugin.txt']: '387aceac893287fdb8d61aff12b8a77cd901c1b05087f9e4e074337954040e53',
};

export function verifyPinnedBytes(bytes, expected, label) {
  if (!bytes || sha256(bytes) !== expected) throw new Error(`Missing or changed release input: ${label}`);
  return bytes;
}

export function readPinnedText(root, path, hash) {
  return verifyPinnedBytes(sourceText(readFileSync(join(root, path))), hash, path);
}

function cargoAsset(metadata, sbom, name, version, checksum, hashes, sourceFiles) {
  const matches = metadata.packages.filter((pkg) => pkg.name === name);
  const pkg = matches[0];
  const component = sbom.components.find((item) => item.name === name);
  if (matches.length !== 1 || pkg.version !== version || pkg.source !== cargoRegistry
      || component?.purl !== `pkg:cargo/${name}@${encodeURIComponent(version)}`
      || component.scope !== 'required' || !component.hashes?.some(({ alg, content }) => alg === 'SHA-256' && content === checksum)) {
    throw new Error(`Update the release asset evidence for ${name}@${version}`);
  }
  const files = cargoArchive(pkg, checksum, (path) => path in hashes || sourceFiles.includes(path));
  for (const [path, hash] of Object.entries(hashes)) verifyPinnedBytes(files.get(path), hash, `${name}/${path}`);
  // Cargo builds from the unpacked package. Check the used inputs there as well as in the lock-verified archive.
  for (const [path, bytes] of files) verifyPinnedBytes(readFileSync(join(dirname(pkg.manifest_path), path)), sha256(bytes), `${name}/${path}`);
  if (files.size !== Object.keys(hashes).length + sourceFiles.length) throw new Error(`Incomplete ${name} asset source`);
  return { files, ref: component['bom-ref'], features: metadata.resolve.nodes.find((node) => node.id === pkg.id)?.features };
}

const acknowledgementTypes = new Map([[1, 'MIT'], [2, 'BSD-2-Clause'], [3, 'BSD-2-Clause-FreeBSD'], [5, 'BSD-3-Clause'], [6, 'Apache-2.0']]);
const additionalTerms = new Map([
  ['syntaxes/01_Packages/LICENSE', 'LicenseRef-Sublime-Packages'],
  ['syntaxes/02_Extra/GLSL/LICENSE', 'Unlicense'],
  ['syntaxes/02_Extra/Kotlin/LICENSE.md', 'Unlicense'],
  ['syntaxes/02_Extra/GraphQL/LICENSE', 'WTFPL'],
]);

export function syntaxEvidence(acknowledgements, text) {
  // two-face 0.5.3 serializes a zlib-compressed bincode vector of (enum, text, path).
  const data = inflateSync(acknowledgements);
  let offset = 0;
  const length = () => {
    const value = data.readBigUInt64LE(offset);
    offset += 8;
    if (value > BigInt(data.length - offset)) throw new Error('Invalid two-face acknowledgements length');
    return Number(value);
  };
  const string = () => {
    const size = length();
    const bytes = data.subarray(offset, offset + size);
    offset += size;
    return sourceText(bytes);
  };
  const count = length();
  if (count !== 70) throw new Error('Unexpected two-face acknowledgements count');
  const entries = new Map();
  for (let index = 0; index < count; index++) {
    const type = data.readUInt32LE(offset);
    offset += 4;
    const terms = acknowledgementTypes.get(type);
    const notice = string();
    const path = string();
    if (!terms || !notice || entries.has(path)) throw new Error(`Unexpected two-face acknowledgements entry: ${path}`);
    entries.set(path, { notice, terms });
  }

  const results = [];
  const remaining = new Map(additionalTerms);
  for (const [, path, content] of text.matchAll(/^<summary>(syntaxes\/[^\n]+)<\/summary>\n\n````text\n([\s\S]*?)\n````$/gm)) {
    const entry = entries.get(path);
    const terms = entry?.terms ?? remaining.get(path);
    if (!terms || !content.trim() || (entry && !content.trimEnd().includes(entry.notice.trimEnd()))) {
      throw new Error(`Missing or different syntax terms for ${path}`);
    }
    results.push({ path, sha256: sha256(content), terms });
    entries.delete(path);
    remaining.delete(path);
  }
  if (entries.size || remaining.size || results.length !== 74 || /^# Themes$/m.test(text)) {
    throw new Error('Incomplete two-face syntax notices');
  }
  return results;
}

const notice = (name, source, path, terms) => ({ path: assetNotice + name, source, sourcePath: path, terms });

export function releaseAssets(root, metadata, sbom, notices) {
  const loaderPath = 'x64/WebView2LoaderStatic.lib';
  const loaderHash = '89c6b872783b8f6c3cedbff618adb42082d455c615453ae10cfc753f1e8f25d8';
  const loader = cargoAsset(metadata, sbom, 'webview2-com-sys', '0.39.1',
    'b3a07132775117d6065853d9d1178157b8c90e228de47129d6bce2c7edebedfb',
    { [loaderPath]: loaderHash }, ['build.rs', 'src/lib.rs']);
  const syntaxPath = 'generated/syntaxes-onig-newlines.bin';
  const syntaxHash = '640d377bdf3467e8c7f9bab944f334a974c3962d3aea513471d173f02620a658';
  const acknowledgements = 'generated/acknowledgements_full.bin';
  const syntax = cargoAsset(metadata, sbom, 'two-face', syntaxVersion,
    '8476eba391d01c32d3ef40325aa305a890d797aa57d906d14ac632479ceb22b5',
    { [syntaxPath]: syntaxHash, [acknowledgements]: 'a8133ed263938bd486a089695be8ebe4bbb434cdbded7f6712f14ef03d06d286' },
    ['src/syntax.rs']);
  const syntect = metadata.resolve.nodes.find((node) => metadata.packages.some((pkg) => pkg.id === node.id && pkg.name === 'syntect'));
  const markdown = sourceText(readFileSync(join(root, 'crates/order-core/src/markdown.rs')));
  if (syntax.features?.join() !== 'syntect-onig' || !syntect?.features.includes('regex-onig')
      || syntect.features.some((feature) => feature.startsWith('default') || feature === 'regex-fancy')
      || JSON.stringify(markdown.match(/\btwo_face::[\w:]+/g)) !== JSON.stringify(['two_face::syntax::extra_newlines'])) {
    throw new Error('The embedded syntax selection changed');
  }
  const syntaxNotice = notice('two-face-syntaxes.md', syntaxTag + 'acknowledgements_full.md', 'Syntaxes section');
  const syntaxTerms = syntaxEvidence(syntax.files.get(acknowledgements), notices.get(syntaxNotice.path));
  const { cacheFiles, installerTarget, nsisVersion, nsisArchive, pluginVersion, pluginArchive } = nsisPins;
  const cache = `NSIS-${nsisVersion}/`;
  const stub = `Stubs/zlib_solid-${installerTarget}`;
  const pluginPath = `Plugins/${installerTarget}/nsis_tauri_utils.dll`;
  const pluginTag = `https://raw.githubusercontent.com/tauri-apps/nsis-tauri-utils/nsis_tauri_utils-v${pluginVersion}/`;
  const sharedNotices = [
    { name: 'semver', requirement: '^1.0', noticeVersion: '1.0.28', manifest: pluginTag + 'crates/nsis-tauri-utils/Cargo.toml' },
    { name: 'windows-sys', requirement: '^0.61.2', noticeVersion: '0.61.2', manifest: pluginTag + 'Cargo.toml' },
    { name: 'windows-link', requirement: '^0.2.1', noticeVersion: '0.2.1', manifest: 'https://static.crates.io/crates/windows-sys/windows-sys-0.61.2.crate' },
  ];
  for (const { name, noticeVersion } of sharedNotices) {
    if (!sbom.components.some((item) => item.purl === `pkg:cargo/${name}@${noticeVersion}` && item.scope === 'required'
        && item.properties.some(({ name }) => name === 'order:license-document'))) {
      throw new Error(`Missing shared installer plug-in notices for ${name}@${noticeVersion}`);
    }
  }

  return [
    {
      name: 'WebView2LoaderStatic.lib', type: 'library', version: nugetVersion, id: `pkg:nuget/Microsoft.Web.WebView2@${nugetVersion}`, role: 'windows-static-library',
      hash: loaderHash, source: { url: nuget, sha256: '56c9f26bdd07916a2d1949fb58a5c7e434dfa1173577dca879206050c4e718db' },
      terms: 'BSD-3-Clause', parent: loader.ref, input: loaderPath, upstreamPath: 'build/native/' + loaderPath,
      notices: [
        notice('webview2-loader.txt', nuget, 'LICENSE.txt', 'BSD-3-Clause'),
        notice('webview2-sdk-notice.txt', nuget, 'NOTICE.txt'),
      ],
    },
    {
      name: 'two-face syntax definitions', type: 'file', version: syntaxVersion, role: 'embedded-syntax-data',
      hash: syntaxHash, input: syntaxPath, parent: syntax.ref, source: { url: syntaxTag + 'syntaxes-onig-newlines.bin' },
      terms: [...new Set(syntaxTerms.map(({ terms }) => terms))].sort().join(' AND '), notices: [syntaxNotice], syntaxTerms,
    },
    {
      name: 'NSIS installer and uninstaller stubs', type: 'framework', version: nsisVersion, role: 'installer-runtime',
      hash: cacheFiles[cache + stub], input: stub, source: nsisArchive, terms: 'Zlib',
      installerInputs: Object.keys(cacheFiles).filter((path) => path.startsWith(cache) && /\/(Stubs|Plugins)\//.test(path)),
      notices: [notice('nsis-zlib.txt', nsisArchive.url, 'COPYING (applicable Zlib sections)', 'Zlib')],
    },
    {
      name: 'NSIS Modern UI 2', type: 'framework', version: nsisVersion, role: 'installer-ui',
      hash: cacheFiles[cache + 'Contrib/Modern UI 2/MUI2.nsh'], input: 'Contrib/Modern UI 2/MUI2.nsh',
      source: nsisArchive, terms: 'Zlib',
      installerInputs: Object.keys(cacheFiles).filter((path) => path.startsWith(cache) && /(?:Modern UI 2\/|Contrib\/Graphics\/|Include\/MUI2\.nsh$)/.test(path)),
      notices: [notice('nsis-modern-ui.txt', nsisArchive.url, 'Docs/Modern UI 2/License.txt', 'Zlib')],
    },
    {
      name: 'nsis_tauri_utils.dll', type: 'library', version: pluginVersion, role: 'installer-plugin',
      hash: cacheFiles[`NSIS-plugins/nsis_tauri_utils-${pluginVersion}/` + pluginPath], input: pluginPath,
      source: pluginArchive, terms: 'Apache-2.0 OR MIT', selected: 'MIT', sharedNotices,
      notices: [notice('nsis-tauri-utils.txt', pluginArchive.url, 'LICENSE_MIT', 'MIT')],
    },
    {
      name: 'nsis-plugin', type: 'library', version: '0.1.2', id: 'pkg:cargo/nsis-plugin@0.1.2', role: 'installer-plugin-source-dependency',
      hash: nsisPluginHash, input: 'nsis-plugin-0.1.2.crate', parentAsset: 'nsis_tauri_utils.dll',
      source: { url: nsisPluginArchive, sha256: nsisPluginHash }, terms: 'MIT OR Apache-2.0', selected: 'MIT',
      notices: [notice('nsis-plugin.txt', nsisPluginArchive, 'LICENSE-MIT', 'MIT')],
    },
    ...[
      ['order.ico', '76b22839bc4bedd725ddb25c1fb90ba853abccd06f2ebeba4c2a707c0810c19f', 'application-and-installer-icon'],
      ['order.png', '9d7aaa803fc017bff0dd5e2e0d3968e7e24f9c4f905fe3b85eb0707b841dda7b', 'tray-and-popup-icon'],
      ['warning.png', '26deb9a822dc9232e14d1080dd5b5b699d7858dfe2267f83d2a3928d387003b8', 'popup-warning-icon'],
    ].map(([name, hash, role]) => {
      const input = 'src-tauri/icons/' + name;
      verifyPinnedBytes(readFileSync(join(root, input)), hash, input);
      return {
        name, type: 'file', role, hash, input, parent: sbom.metadata.component['bom-ref'], terms: 'MIT',
        firstParty: true, notices: [],
      };
    }),
  ];
}
