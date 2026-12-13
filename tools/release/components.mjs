import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { permittedLicense } from '../license-policy.mjs';
import { cargoArchive, noticeName, safeRelative, sha256, sourceText } from './package-sources.mjs';
import { cargoNotices, npmNotices, validateNoticeTexts } from './package-notices.mjs';

const appRoot = fileURLToPath(new URL('../..', import.meta.url));
const registry = 'registry+https://github.com/rust-lang/crates.io-index';
export const releaseTarget = 'x86_64-pc-windows-msvc';
const cargoFeatures = 'custom-protocol';
const property = (key, value) => ({ name: 'order:' + key, value });
const posix = (path) => path.split(sep).join('/');
const compare = (a, b) => a < b ? -1 : a > b ? 1 : 0;
const sorted = (list) => [...list].sort(compare);
const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const keyFor = (pkg) => pkg.name + '@' + pkg.version;

function cargoOutput(root, args) {
  return execFileSync('cargo', [...args, '--offline', '--locked', '--color', 'never'], {
    cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, windowsHide: true,
  });
}

function readCargoLock(text) {
  const lookup = new Map();
  for (const block of text.split(/^\[\[package\]\]\s*$/m).slice(1)) {
    const pkg = {};
    for (const line of block.split(/\r?\n/)) {
      const field = /^(name|version|source|checksum) = (".*")$/.exec(line);
      if (field) pkg[field[1]] = JSON.parse(field[2]);
    }
    if (!pkg.name || !pkg.version || lookup.has(keyFor(pkg))) {
      throw new Error('Missing or ambiguous Cargo lock package identity');
    }
    lookup.set(keyFor(pkg), pkg);
  }
  if (lookup.size === 0) throw new Error('Cargo.lock lacks package entries');
  return lookup;
}

export function readCargoTree(text) {
  const edges = new Map();
  const lastBranch = [];
  for (const line of text.trimEnd().split(/\r?\n/)) {
    const [, depthText, name, version] = /^(\d+)([\w-]+) v(\S+)(?: .*)?$/.exec(line) ?? [];
    if (!name) throw new Error(`Unsupported Cargo tree output: ${line}`);
    const depth = Number(depthText);
    const id = name + '@' + version;
    if (depth > lastBranch.length || (depth === 0 && lastBranch.length > 0)) {
      throw new Error('Malformed Cargo dependency tree');
    }
    if (!edges.has(id)) edges.set(id, new Set());
    if (depth > 0) edges.get(lastBranch[depth - 1]).add(id);
    lastBranch.length = depth;
    lastBranch.push(id);
  }
  return { root: edges.keys().next().value, edges };
}

function releaseCargoGraph(root) {
  const args = ['tree', '-p', 'order', '--target', releaseTarget, '--features', cargoFeatures,
    '--prefix', 'depth', '--format', '{p}'];
  const runtime = readCargoTree(cargoOutput(root, [...args, '-e', 'normal,no-proc-macro']));
  const all = readCargoTree(cargoOutput(root, [...args, '-e', 'normal,build']));
  const metadata = JSON.parse(cargoOutput(root, [
    'metadata', '--format-version', '1', '--filter-platform', releaseTarget, '--features', 'order/' + cargoFeatures,
  ]));
  const lock = readCargoLock(readFileSync(join(root, 'Cargo.lock'), 'utf8'));
  const packages = new Map();
  for (const pkg of metadata.packages) {
    const id = keyFor(pkg);
    if (packages.has(id)) throw new Error(`Ambiguous Cargo package ${id}`);
    packages.set(id, pkg);
  }
  for (const id of runtime.edges.keys()) {
    if (!all.edges.has(id)) throw new Error(`Unaccounted runtime Cargo package ${id}`);
  }
  return { runtime, all, packages, lock, members: new Set(metadata.workspace_members) };
}

function filePaths(directory) {
  return readdirSync(directory, { recursive: true, withFileTypes: true }).flatMap((entry) => {
    if (entry.isDirectory()) return [];
    if (!entry.isFile()) throw new Error(`Unsupported link or file in ${directory}: ${entry.name}`);
    return [posix(relative(directory, join(entry.parentPath, entry.name)))];
  }).sort(compare);
}

export function readUiEvidence(uiDirectory, evidencePath) {
  const report = readJson(evidencePath);
  const paths = filePaths(uiDirectory);
  if (report.version !== 1 || !Array.isArray(report.files)
      || JSON.stringify(paths) !== JSON.stringify(sorted(report.files.map((entry) => entry.name)))) {
    throw new Error('UI evidence must account for every file in the release UI directory');
  }
  const shipped = new Map();
  for (const entry of report.files) {
    if (!safeRelative(entry.name) || sha256(readFileSync(join(uiDirectory, entry.name))) !== entry.sha256
        || !Array.isArray(entry.packageModules)) {
      throw new Error(`Release UI output differs from evidence: ${entry.name}`);
    }
    for (const rendered of entry.packageModules) {
      const { packagePath, module } = rendered;
      if (!safeRelative(packagePath) || !safeRelative(module) || !packagePath.startsWith('node_modules/')) {
        throw new Error(`Invalid rendered npm module in ${entry.name}`);
      }
      if (!shipped.has(packagePath)) shipped.set(packagePath, new Map());
      const modules = shipped.get(packagePath);
      if (!modules.has(module)) modules.set(module, new Set());
      modules.get(module).add(entry.name);
    }
  }
  if (shipped.size === 0) throw new Error('Release UI evidence lacks rendered npm modules');
  return shipped;
}

function chooseLicense(id, declared, cargo) {
  const choice = permittedLicense(declared, cargo);
  if (!choice) throw new Error(`Unapproved or ambiguous package terms for ${id}: ${declared}`);
  return choice;
}

function licenseExpression(expression) {
  return [{ expression: expression.replaceAll('/', ' OR ') }];
}

function packageComponent({ purl, name, version, role, declared, chosen, bomRef = purl }) {
  return {
    type: 'library',
    'bom-ref': bomRef,
    name,
    ...(version && { version }),
    purl,
    scope: role === 'cargo-build-only' || role === 'npm-lock-only' ? 'excluded' : 'required',
    licenses: licenseExpression(declared),
    properties: [property('package-role', role), property('selected-license', chosen)],
  };
}

function download(url, hashes) {
  return { type: 'distribution', url, hashes };
}

function archiveHash(hash) {
  return [{ alg: 'SHA-256', content: hash }];
}

const npmPurl = (name, version) => 'pkg:npm/' + name.split('/').map(encodeURIComponent).join('/') + '@' + version;
const patchProvenance = new Map([
  ['dirs-sys@0.5.0', { path: 'vendor/dirs-sys', upstream: 'e01a3366d27ee9890022452ee61b2b63a67e6f13f58900b651ff5665f0bb1fab' }],
  ['dom_query@0.30.0', { path: 'vendor/dom-query' }],
]);

function localCargoEvidence(root, pkg, component, graph, chosen) {
  const id = keyFor(pkg);
  const source = posix(relative(root, dirname(pkg.manifest_path)));
  if (!safeRelative(source) || isAbsolute(source)) throw new Error(`Unexpected local Cargo source for ${id}`);
  component.properties.push(property('workspace-path', source));
  if (graph.members.has(pkg.id)) return null;
  const patch = patchProvenance.get(id);
  if (!patch || source !== patch.path) throw new Error(`Unreviewed local Cargo patch ${id} at ${source}`);
  const directory = join(root, source);
  const pathHashes = filePaths(directory).map((path) => {
    const content = sourceText(readFileSync(join(directory, path)));
    return [path, sha256(content)];
  });
  component.properties.push(property('normalized-source-tree-sha256', sha256(JSON.stringify(pathHashes))));
  if (patch.upstream) {
    component.externalReferences = [download(
      `https://static.crates.io/crates/${pkg.name}/${pkg.name}-${pkg.version}.crate`, archiveHash(patch.upstream),
    )];
  }
  const documents = pkg.name === 'dom_query'
    ? [{ path: 'LICENSE', text: sourceText(readFileSync(join(root, 'LICENSE'))), detail: 'Order-authored adapter.' }]
    : pathHashes.filter(([path]) => noticeName(path)).map(([path]) => ({
      path: source + '/' + path, text: sourceText(readFileSync(join(directory, path))),
    }));
  validateNoticeTexts(id, chosen, documents);
  return documents;
}

function nestedComponent(parent, name, documents, extra) {
  const terms = documents.find((doc) => doc.terms)?.terms;
  if (!terms) throw new Error(`Missing terms for packaged ${name}`);
  validateNoticeTexts(name, terms, documents);
  const component = packageComponent({ ...extra, name, role: extra.role, declared: terms, chosen: terms });
  component.properties.push(property('source-container', parent.purl));
  (parent.components ??= []).push(component);
  return component;
}

function packageNotice(component, documents, source) {
  for (const doc of documents) {
    component.properties.push(property('license-document', JSON.stringify({
      path: doc.path, sha256: sha256(doc.text), source: doc.source ?? source, terms: doc.terms,
    })));
  }
  return { component, documents, source };
}

function cargoComponents(root, graph) {
  const components = new Map();
  const notices = [];
  for (const id of sorted(graph.all.edges.keys())) {
    const pkg = graph.packages.get(id);
    const lock = graph.lock.get(id);
    if (!pkg || !lock || (lock.source ?? null) !== pkg.source) throw new Error(`No matching locked Cargo metadata for ${id}`);
    const chosen = chooseLicense(id, pkg.license, true);
    const runtime = graph.runtime.edges.has(id);
    const patch = patchProvenance.get(id);
    const version = encodeURIComponent(pkg.version);
    const purl = patch && !patch.upstream
      ? `pkg:generic/order-dom-query@${version}`
      : `pkg:cargo/${pkg.name}@${version}` + (patch ? '?patch=order' : '');
    const component = packageComponent({
      purl, name: pkg.name, version: pkg.version, role: runtime ? 'windows-runtime' : 'cargo-build-only',
      declared: pkg.license, chosen,
    });
    components.set(id, component);
    if (!pkg.source) {
      const documents = localCargoEvidence(root, pkg, component, graph, chosen);
      if (documents) notices.push(packageNotice(component, documents));
      continue;
    }
    if (pkg.source !== registry || !/^[\da-f]{64}$/.test(lock.checksum)) {
      throw new Error(`Unrecognized Cargo registry or archive checksum for ${id}`);
    }
    const source = `https://static.crates.io/crates/${pkg.name}/${pkg.name}-${pkg.version}.crate`;
    component.hashes = archiveHash(lock.checksum);
    component.externalReferences = [download(source, component.hashes)];
    if (!runtime) continue;
    const files = cargoArchive(pkg, lock.checksum, (path) =>
      noticeName(path) || path === pkg.license_file || path === '.cargo_vcs_info.json'
      || (pkg.name === 'onig_sys' && path === 'oniguruma/src/oniguruma.h'));
    const { documents, excluded, nested } = cargoNotices(pkg, files, chosen);
    for (const exclusion of excluded) {
      component.properties.push(property('unshipped-notice', JSON.stringify(exclusion)));
    }
    notices.push(packageNotice(component, documents, source));
    for (const [name, docs] of nested) {
      const header = sourceText(files.get('oniguruma/src/oniguruma.h'));
      const version = ['MAJOR', 'MINOR', 'TEENY'].map((part) => {
        const match = new RegExp('#define ONIGURUMA_VERSION_' + part + '\\s+(\\d+)').exec(header);
        if (!match) throw new Error('Cannot verify the bundled Oniguruma version');
        return match[1];
      }).join('.');
      const child = nestedComponent(component, name, docs, {
        purl: 'pkg:generic/oniguruma@' + version, version, role: 'windows-runtime',
      });
      notices.push(packageNotice(child, docs, source));
    }
  }
  return { components, notices };
}

function integrityHashes(integrity, id) {
  const match = /^(sha512|sha384|sha256|sha1)-([A-Za-z0-9+/]+={0,2})$/.exec(integrity);
  if (!match) throw new Error(`Unrecognized npm archive integrity for ${id}`);
  const [, algorithm, base64] = match;
  const digest = Buffer.from(base64, 'base64');
  if (digest.length * 8 !== Number(algorithm.slice(3) === '1' ? '160' : algorithm.slice(3))
      || digest.toString('base64') !== base64) {
    throw new Error(`Invalid npm archive digest for ${id}`);
  }
  return [{ alg: 'SHA-' + algorithm.slice(3), content: digest.toString('hex') }];
}

function npmComponents(root, lock, rendered) {
  if (lock.lockfileVersion !== 3) throw new Error('Expected npm lockfile version 3');
  const entries = new Map(Object.entries(lock.packages).filter(([path]) => path !== ''));
  for (const path of rendered.keys()) {
    if (!entries.has(path)) throw new Error(`UI module package is missing from package-lock.json: ${path}`);
  }
  const components = new Map();
  const notices = [];
  for (const path of sorted(entries.keys())) {
    const pkg = entries.get(path);
    if (!safeRelative(path) || !path.startsWith('node_modules/')) throw new Error(`Unexpected npm lock path ${path}`);
    const name = pkg.name ?? path.split('node_modules/').at(-1);
    const id = name + '@' + pkg.version;
    const source = new URL(pkg.resolved);
    if (source.protocol !== 'https:' || source.username || source.password || source.search || source.hash) {
      throw new Error(`Unapproved npm source for ${id}`);
    }
    const chosen = chooseLicense(id, pkg.license);
    const purl = npmPurl(name, pkg.version);
    const modules = rendered.get(path);
    const component = packageComponent({
      purl, name, version: pkg.version, role: modules ? 'bundled-ui' : 'npm-lock-only', declared: pkg.license, chosen,
      bomRef: purl + '#' + path,
    });
    component.properties.push(property('lockfile-path', path));
    component.hashes = integrityHashes(pkg.integrity, id);
    component.externalReferences = [download(source.href, component.hashes)];
    components.set(path, component);
    if (!modules) continue;
    const directory = join(root, path);
    if (posix(relative(realpathSync(root), realpathSync(directory))) !== path) {
      throw new Error(`Rendered npm package is linked outside its locked install path: ${path}`);
    }
    const installed = readJson(join(directory, 'package.json'));
    if (installed.name !== name || installed.version !== pkg.version || installed.license !== pkg.license) {
      throw new Error(`Installed manifest differs from npm lock: ${path}`);
    }
    for (const module of sorted(modules.keys())) {
      if (!module.startsWith('vite/') || name !== 'vite') {
        if (!existsSync(join(directory, module))) throw new Error(`Rendered npm module is missing: ${path}/${module}`);
      }
      component.properties.push(property('rendered-module', JSON.stringify({ module, chunks: sorted(modules.get(module)) })));
    }
    const files = new Map(filePaths(directory)
      .filter((name) => !name.startsWith('node_modules/') && noticeName(name))
      .map((path) => [path, readFileSync(join(directory, path))]));
    const { documents, nested } = npmNotices(directory, id, chosen, files, sorted(modules.keys()));
    notices.push(packageNotice(component, documents, source.href));
    for (const [name, docs] of nested) {
      const child = nestedComponent(component, name, docs, {
        purl: 'pkg:npm/tslib', bomRef: component['bom-ref'] + '/external/tslib', role: 'bundled-ui',
      });
      notices.push(packageNotice(child, docs, source.href));
    }
  }
  return { components, notices };
}

function renderNotices(version, notices) {
  const index = [
    `Order ${version} — third-party package notices`,
    `Windows target: ${releaseTarget}`,
    '',
    'This document includes the license texts and attribution for the Windows runtime',
    'Cargo dependencies, rendered UI packages and local Cargo patches. The package',
    'SBOM records the scope of each component. Embedded assets and installer payloads',
    'are covered by their accompanying distribution notices.',
    '',
    'Each document is reproduced below. Text IDs are SHA-256 digests of the UTF-8 text',
    'with LF line endings. Identical texts are printed once.',
    '',
  ];
  const texts = new Map();
  for (const { component, documents, source } of [...notices].sort((a, b) => compare(a.component.purl, b.component.purl))) {
    index.push(component.purl, 'License: ' + component.licenses[0].expression);
    if (source) index.push('Package source: ' + source);
    for (const doc of documents) {
      const hash = sha256(doc.text);
      texts.set(hash, doc.text);
      index.push(`  ${doc.path} [${hash}]`);
      if (doc.source) index.push('    ' + doc.source);
      if (doc.terms) index.push('    Terms: ' + doc.terms);
      if (doc.detail) index.push('    ' + doc.detail);
    }
    index.push('');
  }
  for (const hash of sorted(texts.keys())) {
    index.push('='.repeat(72), hash, '', texts.get(hash), '');
  }
  return index.join('\n') + '\n';
}

export function collectPackageEvidence({ root = appRoot, uiEvidencePath, uiDirectory = join(root, 'ui', 'dist') }) {
  if (process.platform !== 'win32' || process.arch !== 'x64') throw new Error('Run the release inventory on Windows x64');
  for (const name of ['RUSTONIG_DYNAMIC_LIBONIG', 'RUSTONIG_STATIC_LIBONIG', 'RUSTONIG_SYSTEM_LIBONIG']) {
    if (process.env[name] !== undefined) throw new Error(`The release uses bundled Oniguruma. Remove the ${name} override.`);
  }
  const graph = releaseCargoGraph(root);
  const rendered = readUiEvidence(uiDirectory, uiEvidencePath);
  const manifest = readJson(join(root, 'package.json'));
  const lock = readJson(join(root, 'package-lock.json'));
  const config = readJson(join(root, 'src-tauri', 'tauri.conf.json'));
  const application = graph.packages.get(graph.all.root);
  const version = application.version;
  if (manifest.version !== version || lock.version !== version || lock.packages['']?.version !== version || config.version !== version) {
    throw new Error('Release versions must agree across Cargo, npm and Tauri');
  }
  const cargo = cargoComponents(root, graph);
  const npm = npmComponents(root, lock, rendered);
  const product = cargo.components.get(graph.all.root);
  product.type = 'application';
  product.properties.push(property('cargo-features', cargoFeatures), property('target', releaseTarget));
  const dependencies = Array.from(graph.all.edges, ([id, children]) => ({
    ref: cargo.components.get(id)['bom-ref'],
    dependsOn: sorted([...children].map((dep) => cargo.components.get(dep)['bom-ref'])),
  }));
  const runtimeNpm = [...rendered.keys()].map((id) => npm.components.get(id)['bom-ref']);
  const productDependencies = dependencies.find((item) => item.ref === product['bom-ref']);
  productDependencies.dependsOn = sorted([...productDependencies.dependsOn, ...runtimeNpm]);
  const components = [...cargo.components.values(), ...npm.components.values()]
    .filter((component) => component !== product)
    .sort((a, b) => compare(a['bom-ref'], b['bom-ref']));
  const sbom = {
    $schema: 'http://cyclonedx.org/schema/bom-1.6.schema.json',
    bomFormat: 'CycloneDX',
    specVersion: '1.6',
    version: 1,
    metadata: {
      component: product,
      properties: [
        property('windows-runtime-evidence', 'Locked Cargo normal edges without proc macros. Source-level evidence for the release target; does not assert link-time retention.'),
        property('cargo-build-evidence', 'Additional locked Cargo build and proc-macro edges for this target. Build tools may generate code or supply embedded inputs.'),
        property('npm-ui-evidence', 'Positive rendered module lengths per Rollup chunk, checked against the output hashes. npm-lock-only entries are inventory; selection at build time is unspecified.'),
        property('dependency-graph-coverage', 'Cargo release build edges and the application links to the rendered UI packages. For embedded code see the source-container property.'),
        property('archive-evidence', 'Cargo runtime .crate archives are verified against Cargo.lock. Other Cargo and npm archive digests come from their lockfiles. npm notices are read from the locked npm ci install.'),
        property('inventory-coverage', 'Package inputs only. Toolchains, platform prerequisites, installer payloads and non-package assets require separate distribution evidence.'),
      ],
    },
    components,
    dependencies: dependencies.sort((a, b) => compare(a.ref, b.ref)),
  };
  const notices = renderNotices(version, [...cargo.notices, ...npm.notices]);
  return { sbom, components, dependencies: sbom.dependencies, notices };
}

function main(argv) {
  const options = new Map();
  for (let i = 0; i < argv.length; i += 2) {
    if (!['--out-dir', '--ui-evidence', '--ui-dir'].includes(argv[i]) || !argv[i + 1] || options.has(argv[i])) {
      throw new Error('Usage: node tools/release/components.mjs --out-dir <path> --ui-evidence <path> [--ui-dir <path>]');
    }
    options.set(argv[i], resolve(argv[i + 1]));
  }
  const directory = options.get('--out-dir');
  const uiEvidencePath = options.get('--ui-evidence');
  if (!directory || !uiEvidencePath) {
    throw new Error('Usage: node tools/release/components.mjs --out-dir <path> --ui-evidence <path> [--ui-dir <path>]');
  }
  const { sbom, notices } = collectPackageEvidence({ uiEvidencePath, uiDirectory: options.get('--ui-dir') });
  mkdirSync(directory, { recursive: true });
  writeFileSync(join(directory, 'sbom.cdx.json'), JSON.stringify(sbom, null, 2) + '\n');
  writeFileSync(join(directory, 'THIRD-PARTY-PACKAGES.txt'), notices);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
