import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { noticePins, nsisPins, readPinnedText, releaseAssets } from './asset-sources.mjs';
import { releaseTarget } from './components.mjs';
import { sha256, sourceText } from './package-sources.mjs';

const root = fileURLToPath(new URL('../..', import.meta.url));
const property = (name, value) => ({ name: 'order:' + name, value });
const hashes = (content) => [{ alg: 'SHA-256', content }];
const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const prop = (object, name) => object?.properties?.find((item) => item.name === 'order:' + name)?.value;
const same = (left, right) => JSON.stringify(left) === JSON.stringify(right);

export function verifyReleaseConfig(config) {
  const { bundle } = config;
  const { windows } = bundle ?? {};
  const { nsis } = windows ?? {};
  if (bundle?.active !== true || !same(bundle.targets, ['nsis']) || !same(bundle.icon, ['icons/order.ico', 'icons/order.png'])
      || bundle.externalBin != null || bundle.resources != null || bundle.createUpdaterArtifacts
      || config.build?.windows?.staticVCRuntime !== false || windows?.bundleVCRuntime !== false
      || windows?.webviewInstallMode?.type !== 'skip' || windows.minimumWebview2Version != null) {
    throw new Error('The Tauri Windows bundle or runtime prerequisite policy changed');
  }
  if (!nsis || nsis.compression !== nsisPins.compression || (nsis.installerTarget ?? 'x86-unicode') !== nsisPins.installerTarget
      || nsis.installMode !== 'currentUser' || nsis.installerHooks !== 'installer/hooks.nsh'
      || (nsis.languages != null && !same(nsis.languages, ['English'])) || nsis.displayLanguageSelector
      || ['template', 'headerImage', 'sidebarImage', 'installerIcon', 'uninstallerIcon', 'uninstallerHeaderImage',
        'minimumWebview2Version', 'customLanguageFiles'].some((key) => nsis[key] != null)) {
    throw new Error('The reviewed NSIS compression, target, or asset configuration changed');
  }
}

function verifyPackageEvidence(config, manifest, lock, sbom, metadata) {
  const product = sbom.metadata?.component;
  const order = metadata.packages.find((pkg) => pkg.name === 'order' && metadata.workspace_members.includes(pkg.id));
  if (sbom.$schema !== 'http://cyclonedx.org/schema/bom-1.6.schema.json' || sbom.bomFormat !== 'CycloneDX'
      || sbom.specVersion !== '1.6' || sbom.version !== 1
      || !Array.isArray(sbom.components) || !Array.isArray(sbom.dependencies)
      || !order || order.license !== 'MIT' || manifest.license !== 'MIT' || lock.packages['']?.license !== 'MIT'
      || [manifest.version, lock.version, lock.packages[''].version, config.version, product?.version].some((version) => version !== order.version)
      || product.name !== order.name || prop(product, 'target') !== releaseTarget
      || prop(product, 'selected-license') !== 'MIT') {
    throw new Error('Expected locked MIT Order package evidence for Windows x64');
  }
  for (const name of ['@tauri-apps/cli', '@tauri-apps/cli-win32-x64-msvc']) {
    const path = 'node_modules/' + name;
    const entry = lock.packages[path];
    const component = sbom.components.find((item) => item.name === name && prop(item, 'lockfile-path') === path);
    const digest = entry?.integrity?.match(/^sha512-(.+)$/)?.[1];
    if (!digest || entry.version !== nsisPins.tauriVersion || component?.version !== nsisPins.tauriVersion
        || entry.license !== 'Apache-2.0 OR MIT' || prop(component, 'package-role') !== 'npm-lock-only'
        || !component.hashes?.some(({ alg, content }) => alg === 'SHA-512' && content === Buffer.from(digest, 'base64').toString('hex'))) {
      throw new Error(`The reviewed Tauri CLI evidence changed: ${name}`);
    }
  }
}

export function verifyPackageNotices(notices, sbom) {
  const product = sbom.metadata.component;
  const heading = `Order ${product.version} — third-party package notices\nWindows target: ${releaseTarget}\n`;
  const sections = [...notices.matchAll(/^={72}\n([\da-f]{64})\n\n/gm)];
  if (!notices.startsWith(heading) || !sections.length) throw new Error('Invalid Order package notices');
  const index = new Map();
  for (const entry of notices.slice(0, sections[0].index).split(/\n(?=pkg:)/).slice(1)) {
    const [purl, ...lines] = entry.split('\n');
    if (!index.has(purl)) index.set(purl, new Set());
    for (const line of lines) index.get(purl).add(line);
  }
  const digests = new Set();
  for (const [position, section] of sections.entries()) {
    const [, hash] = section;
    const block = notices.slice(section.index + section[0].length, sections[position + 1]?.index);
    if (!block.endsWith('\n\n') || sha256(block.slice(0, -2)) !== hash || digests.has(hash)) {
      throw new Error(`Invalid package notice text for ${hash}`);
    }
    digests.add(hash);
  }
  const inspect = (component) => {
    const documents = component.properties?.filter((item) => item.name === 'order:license-document') ?? [];
    if (component.scope === 'required' && !prop(component, 'workspace-path') && !documents.length) {
      throw new Error(`Missing package license evidence for ${component.name}`);
    }
    for (const document of documents) {
      const { path, sha256: digest } = JSON.parse(document.value);
      if (!digests.has(digest) || !index.get(component.purl)?.has(`  ${path} [${digest}]`)) {
        throw new Error(`Missing package notice for ${component.name} (${path})`);
      }
    }
    component.components?.forEach(inspect);
  };
  sbom.components.forEach(inspect);
}

function componentFor(asset) {
  if (!/^[\da-f]{64}$/.test(asset.hash)) throw new Error(`Missing asset checksum for ${asset.name}`);
  const component = {
    type: asset.type,
    'bom-ref': asset.ref,
    name: asset.name,
    ...(asset.version && { version: asset.version }),
    ...(asset.id && { purl: asset.id }),
    scope: 'required',
    hashes: hashes(asset.hash),
    licenses: [{ expression: asset.terms }],
    properties: [property('distribution-role', asset.role), property('asset-input', asset.input)],
  };
  if (asset.source) component.externalReferences = [{
    type: 'distribution', url: asset.source.url, ...(asset.source.sha256 && { hashes: hashes(asset.source.sha256) }),
  }];
  if (asset.upstreamPath) component.properties.push(property('upstream-asset-path', asset.upstreamPath));
  if (asset.firstParty) {
    component.properties.push(property('asset-origin', 'Order repository'));
    component.properties.push(property('license-document', JSON.stringify({ path: 'LICENSE', sha256: noticePins.LICENSE, terms: 'MIT' })));
  }
  if (asset.selected) component.properties.push(property('selected-license', asset.selected));
  if (asset.role.startsWith('installer-')) {
    component.properties.push(property('installer-target', nsisPins.installerTarget), property('installer-compression', nsisPins.compression));
  }
  for (const notice of asset.notices) component.properties.push(property('license-document', JSON.stringify({ ...notice, sha256: noticePins[notice.path] })));
  for (const terms of asset.syntaxTerms ?? []) component.properties.push(property('syntax-license-document', JSON.stringify(terms)));
  for (const path of asset.installerInputs ?? []) component.properties.push(property('installer-source-input', JSON.stringify({ path, sha256: nsisPins.cacheFiles[path] })));
  for (const shared of asset.sharedNotices ?? []) component.properties.push(property('installer-source-dependency-notice', JSON.stringify(shared)));
  return component;
}

function appendAssets(sbom, assets) {
  const refFor = (name) => `urn:order:release-asset:${encodeURIComponent(name)}`;
  for (const asset of assets) asset.ref = refFor(asset.name);
  const additional = assets.map(componentFor);
  const installerComponents = assets.filter(({ role, parentAsset }) => !parentAsset && role.startsWith('installer-'));
  const installer = installerComponents.find(({ role }) => role === 'installer-runtime');
  const otherInstallerRefs = installerComponents.filter((asset) => asset !== installer).map(({ ref }) => ref);
  sbom.components.push(...additional);
  sbom.dependencies.push({ ref: installer.ref, dependsOn: [sbom.metadata.component['bom-ref'], ...otherInstallerRefs] });
  for (const asset of assets) {
    if (asset.parentAsset) sbom.dependencies.push({ ref: refFor(asset.parentAsset), dependsOn: [asset.ref] });
    if (!asset.parent) continue;
    const edge = sbom.dependencies.find(({ ref }) => ref === asset.parent);
    if (!edge) throw new Error(`Missing package dependency in asset evidence: ${asset.parent}`);
    edge.dependsOn.push(asset.ref);
    edge.dependsOn.sort();
  }
  sbom.metadata.properties = sbom.metadata.properties.filter(({ name }) => name !== 'order:inventory-coverage');
  sbom.metadata.properties.push(property('inventory-coverage', 'Package inputs, registered embedded assets, and NSIS installer components. Windows, the installed WebView2 Runtime and system toolchains are platform prerequisites or build inputs.'));
  sbom.metadata.component.properties.push(property('license-document', JSON.stringify({ path: 'LICENSE', sha256: noticePins.LICENSE, terms: 'MIT' })));
}

function renderNotices(packageNotices, assets, text) {
  const headings = ['='.repeat(72), 'Order distribution asset notices', ''];
  for (const asset of assets) {
    headings.push(`${asset.name}${asset.version ? ' ' + asset.version : ''}`, `  Input: ${asset.input}`, `  SHA-256: ${asset.hash}`);
    headings.push(`  License: ${asset.terms}${asset.selected ? ` (selected ${asset.selected})` : ''}`);
    if (asset.source) headings.push(`  Source: ${asset.source.url}`);
    if (asset.firstParty) headings.push('  Origin: Order repository. See LICENSE for the Order terms.');
    for (const notice of asset.notices) headings.push(`  ${notice.sourcePath} [${noticePins[notice.path]}]`);
    for (const shared of asset.sharedNotices ?? []) headings.push(`  Source dependency ${shared.name} ${shared.requirement}. See pkg:cargo/${shared.name}@${shared.noticeVersion} in the package notices above.`);
    headings.push('');
  }
  const documents = assets.flatMap(({ notices }) => notices).map(({ path, source, sourcePath }) =>
    `${'='.repeat(72)}\n${noticePins[path]}\n${sourcePath}\n${source}\n\n${text.get(path)}`);
  return packageNotices + '\n' + headings.join('\n') + '\n' + documents.join('\n');
}

function main(argv) {
  if (argv.length !== 4 || !argv[1] || !argv[3]) throw new Error(usage);
  const options = new Map([[argv[0], resolve(argv[1])], [argv[2], resolve(argv[3])]]);
  const inputs = options.get('--components');
  const output = options.get('--out-dir');
  if (!inputs || !output || inputs === output) throw new Error(usage);
  if (existsSync(output) && realpathSync(inputs) === realpathSync(output)) throw new Error('The output directory must be separate from the package evidence input');
  const config = readJson(join(root, 'src-tauri', 'tauri.conf.json'));
  verifyReleaseConfig(config);
  readPinnedText(root, 'src-tauri/installer/hooks.nsh', '93641a9b39ffa208c937d706c99da50ec8b95d2472ab77fd965d8dd29ed05139');

  const metadata = JSON.parse(execFileSync('cargo', [
    'metadata', '--format-version', '1', '--filter-platform', releaseTarget,
    '--features', 'order/custom-protocol', '--offline', '--locked', '--color', 'never',
  ], { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, windowsHide: true }));
  const sbom = readJson(join(inputs, 'sbom.cdx.json'));
  verifyPackageEvidence(config, readJson(join(root, 'package.json')), readJson(join(root, 'package-lock.json')), sbom, metadata);
  const packages = sourceText(readFileSync(join(inputs, 'THIRD-PARTY-PACKAGES.txt')));
  verifyPackageNotices(packages, sbom);
  const notices = new Map(Object.entries(noticePins).map(([path, hash]) => [path, readPinnedText(root, path, hash)]));
  const assets = releaseAssets(root, metadata, sbom, notices);
  appendAssets(sbom, assets);
  const allNotices = renderNotices(packages, assets, notices);

  mkdirSync(output, { recursive: true });
  writeFileSync(join(output, 'LICENSE'), notices.get('LICENSE'));
  writeFileSync(join(output, 'sbom.cdx.json'), JSON.stringify(sbom, null, 2) + '\n');
  writeFileSync(join(output, 'THIRD-PARTY-NOTICES.txt'), allNotices);
}

const usage = 'Usage: node tools/release/artifacts.mjs --components <packageEvidenceDir> --out-dir <target-release-dir>';
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
