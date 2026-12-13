import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { deflateSync } from 'node:zlib';
import { noticePins, releaseAssets, syntaxEvidence, verifyPinnedBytes } from './release/asset-sources.mjs';
import { verifyPackageNotices, verifyReleaseConfig } from './release/artifacts.mjs';
import { sha256, sourceText } from './release/package-sources.mjs';

test('release config pins loader mode, VC runtime policy, and NSIS compression and target', () => {
  const config = JSON.parse(readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8'));
  verifyReleaseConfig(config);
  for (const [path, value, error] of [
    [['bundle', 'windows', 'webviewInstallMode', 'type'], 'embedBootstrapper', /runtime prerequisite/],
    [['build', 'windows', 'staticVCRuntime'], true, /runtime prerequisite/],
    [['bundle', 'windows', 'nsis', 'compression'], 'lzma', /compression/],
    [['bundle', 'windows', 'nsis', 'installerTarget'], 'amd64-unicode', /target/],
    [['bundle', 'windows', 'nsis', 'template'], 'installer/replacement.nsi', /configuration/],
  ]) {
    const changed = structuredClone(config);
    const object = path.slice(0, -1).reduce((parent, key) => parent[key], changed);
    object[path.at(-1)] = value;
    assert.throws(() => verifyReleaseConfig(changed), error);
  }
});

test('the loader must match the reviewed Cargo package and notices must match their pins', () => {
  const packages = [{ name: 'webview2-com-sys', version: '0.39.2' }];
  assert.throws(() => releaseAssets('', { packages }, { components: [] }, new Map()), /webview2-com-sys@0\.39\.1/);
  assert.throws(() => verifyPinnedBytes(Buffer.from('different loader'), '89c6b872783b8f6c3cedbff618adb42082d455c615453ae10cfc753f1e8f25d8',
    'webview2-com-sys/x64/WebView2LoaderStatic.lib'), /changed release input: webview2-com-sys\/x64\/WebView2LoaderStatic\.lib/);
  for (const [path, hash] of Object.entries(noticePins)) {
    const text = sourceText(readFileSync(new URL('../' + path, import.meta.url)));
    assert.equal(verifyPinnedBytes(text, hash, path), text);
    assert.throws(() => verifyPinnedBytes('', hash, path), /changed release input/);
    assert.throws(() => verifyPinnedBytes('Changed\n' + text, hash, path), /changed release input/);
  }
});

test('every two-face acknowledgement must match a syntax path and text', () => {
  const integer = (value, size) => {
    const data = Buffer.alloc(size);
    data.writeUIntLE(value, 0, 4);
    return data;
  };
  const field = (text) => [integer(Buffer.byteLength(text), 8), Buffer.from(text)];
  const entries = Array.from({ length: 70 }, (_, i) => [`syntaxes/grammar-${i}/LICENSE`, `Original attribution ${i}\n`]);
  const data = deflateSync(Buffer.concat([integer(entries.length, 8), ...entries.flatMap(([path, text]) => [integer(1, 4), ...field(text), ...field(path)])]));
  const additional = [
    'syntaxes/01_Packages/LICENSE', 'syntaxes/02_Extra/GLSL/LICENSE', 'syntaxes/02_Extra/Kotlin/LICENSE.md', 'syntaxes/02_Extra/GraphQL/LICENSE',
  ].map((path) => [path, 'Other license terms\n']);
  const render = (items) => items.map(([path, text]) => `<summary>${path}</summary>\n\n\`\`\`\`text\n${text}\n\`\`\`\`\n`).join('\n');
  const text = render([...entries, ...additional]);
  assert.equal(syntaxEvidence(data, text).length, 74);
  assert.throws(() => syntaxEvidence(data, text.replace('Original attribution 17', 'Changed terms')), /grammar-17/);
  assert.throws(() => syntaxEvidence(data, render([...entries, ...additional.slice(1)])), /Incomplete two-face syntax notices/);
});

test('a package notice must have its exact indexed license text', () => {
  const heading = 'Order 0.2.0 — third-party package notices\nWindows target: x86_64-pc-windows-msvc\n';
  const text = 'Original notice\n';
  const hash = sha256(text);
  const purl = 'pkg:cargo/example@1.0.0';
  const sbom = {
    metadata: { component: { version: '0.2.0' } },
    components: [{
      scope: 'required', name: 'example', purl,
      properties: [{ name: 'order:license-document', value: JSON.stringify({ path: 'LICENSE-MIT', sha256: hash }) }],
    }],
  };
  const indexEntry = `  LICENSE-MIT [${hash}]\n`;
  const document = heading + purl + '\n' + indexEntry + '='.repeat(72) + `\n${hash}\n\n${text}\n\n`;
  verifyPackageNotices(document, sbom);
  assert.throws(() => verifyPackageNotices(document.replace(text, 'Different terms\n'), sbom), /Invalid package notice text/);
  assert.throws(() => verifyPackageNotices(document.replace(indexEntry, ''), sbom), /Missing package notice/);
  assert.throws(() => verifyPackageNotices(document.replace(purl, 'pkg:cargo/wrong-package@1.0.0'), sbom), /Missing package notice/);
});
