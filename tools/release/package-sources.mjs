import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gunzipSync } from 'node:zlib';

export const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const utf8 = new TextDecoder('utf-8', { fatal: true });
export const sourceText = (bytes) => utf8.decode(bytes).replaceAll('\r\n', '\n');

export const noticeName = (path) => {
  const name = basename(path);
  return /^(?:licen[sc]es?|copying|copyrights?|notices?|attribution|unlicense|authors|third[-_ ]party)(?:$|[. _-])/i.test(name)
    || /(?:^|\/)licen[sc]es\//i.test(path);
};

export function safeRelative(path) {
  return typeof path === 'string' && /^[^\\:/\x00-\x1f]+(?:\/[^\\:/\x00-\x1f]+)*$/.test(path)
    && path.split('/').every((part) => part !== '.' && part !== '..');
}

// Read the verified .crate directly. Cargo uses an uncompressed tar stream inside
// gzip, and license files must be regular archive members.
function readTar(bytes, prefix, select) {
  const selected = new Map();
  const field = (start, end) => bytes.toString('utf8', start, end).split('\0')[0];
  let longName = null;
  for (let offset = 0; offset + 512 <= bytes.length;) {
    const name = field(offset, offset + 100);
    if (!name) return selected;
    const tarPrefix = field(offset + 345, offset + 500);
    const path = longName ?? (tarPrefix ? tarPrefix + '/' + name : name);
    longName = null;
    const sizeField = field(offset + 124, offset + 136).trim();
    if (!/^[0-7]+$/.test(sizeField)) throw new Error(`Unsupported tar size for ${path}`);
    const size = Number.parseInt(sizeField, 8);
    const type = field(offset + 156, offset + 157);
    const content = bytes.subarray(offset + 512, offset + 512 + size);
    if (content.length !== size) throw new Error(`Truncated tar member ${path}`);
    offset += 512 + Math.ceil(size / 512) * 512;
    if (type === 'L' && name === '././@LongLink') {
      longName = content.toString('utf8').replace(/\0$/, '');
      continue;
    }
    if (type === '5' && (path === prefix || path === prefix + '/')) continue;
    if (!path.startsWith(prefix + '/') || !safeRelative(path.slice(prefix.length + 1).replace(/\/$/, ''))) {
      throw new Error(`Unexpected archive member ${path}`);
    }
    const relative = path.slice(prefix.length + 1);
    if (type !== '5' && select(relative)) {
      if (type !== '0' && type !== '') throw new Error(`License member must be a regular file: ${path}`);
      if (selected.has(relative)) throw new Error(`Duplicate archive member ${path}`);
      selected.set(relative, content);
    }
  }
  throw new Error(`Archive missing its end marker: ${prefix}`);
}

export function cargoArchive(pkg, checksum, select) {
  const packageId = pkg.name + '-' + pkg.version;
  const registry = dirname(dirname(pkg.manifest_path));
  const index = basename(registry);
  const archive = join(registry, '..', '..', 'cache', index, packageId + '.crate');
  const bytes = readFileSync(archive);
  if (sha256(bytes) !== checksum) throw new Error(`Locked archive checksum mismatch for ${packageId}`);
  return readTar(gunzipSync(bytes), packageId, select);
}

const webview = {
  commit: 'edc2caf886175ccaebe86078c9cfe1ae2a187328',
  repository: 'wravery/webview2-rs',
  documents: [['LICENSE', 'webview2-rs-edc2caf.txt', '0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73']],
};
const html5everNotice = (commit) => ({
  commit,
  repository: 'servo/html5ever',
  documents: [
    ['COPYRIGHT', 'html5ever-COPYRIGHT.txt', 'c6b91503fc0a9852e688b56eef715dba9a1ab4b074e86875af2471ce0163b2e5'],
    ['AUTHORS', 'html5ever-AUTHORS.txt', '02930215f07fb88b2ec9503a2a1b2345fdcbd351f525c652583fb9df6bc271b9'],
  ],
});
const upstreamNotices = new Map([
  ['agent-client-protocol@5.7.0', {
    commit: '1e6f090ed714158e0cdda63eb3f01a6362c69f0b',
    repository: 'agentclientprotocol/rust-sdk',
    documents: [['LICENSE', 'agent-client-protocol-5.7.0.txt', '6ed4f049cce59e05197d585bdf8a39980b45d546d6ea718ee344555f3a867c3a']],
  }],
  ['agent-client-protocol-schema@1.23.1', {
    commit: '791a6153d3299e40d4e86e3a92e2e336c0ea7e77',
    repository: 'agentclientprotocol/agent-client-protocol',
    documents: [['LICENSE', 'agent-client-protocol-schema-1.23.1.txt', 'f250d08cee4549b22b3b4aaaf3a743473336fd280316df5d0340717e5127a221']],
  }],
  ['alloc-stdlib@0.3.0', {
    commit: '0a81fd6928ea3b33c8cd484aa4575d50ffb98012',
    repository: 'dropbox/rust-alloc-no-stdlib',
    documents: [['LICENSE', 'alloc-stdlib-0.3.0.txt', 'c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae']],
  }],
  ['html5ever@0.40.1', html5everNotice('d7232d746d3112f08926d169591576bd12fe2fdf')],
  ['markup5ever@0.40.0', html5everNotice('a193ea7f2492d1e51eb32955a09c241345348dba')],
  ['web_atoms@0.3.0', html5everNotice('a193ea7f2492d1e51eb32955a09c241345348dba')],
  ['uuid@1.29.3', {
    commit: '266c044a9cd9845de011251525f45a6bee341774',
    repository: 'uuid-rs/uuid',
    documents: [['COPYRIGHT', 'uuid-1.29.3-COPYRIGHT.txt', 'b4b2c0de2a05de3372d5c828128413ce82bb7dba2272487b7729f09cc3d3519d']],
  }],
  ['webview2-com@0.39.1', webview],
  ['webview2-com-sys@0.39.1', webview],
]);

export function omittedUpstreamNotices(pkg, files) {
  const record = upstreamNotices.get(pkg.name + '@' + pkg.version);
  if (!record) return [];
  const vcs = JSON.parse(sourceText(files.get('.cargo_vcs_info.json')));
  if (vcs.git.sha1 !== record.commit || pkg.repository !== 'https://github.com/' + record.repository) {
    throw new Error(`Repository or revision mismatch for the upstream notices of ${pkg.name}`);
  }
  return record.documents.map(([upstream, local, hash]) => {
    const path = fileURLToPath(new URL('./license-sources/' + local, import.meta.url));
    const text = sourceText(readFileSync(path));
    if (sha256(text) !== hash) throw new Error(`Upstream notice digest mismatch for ${pkg.name}/${upstream}`);
    return {
      source: `https://raw.githubusercontent.com/${record.repository}/${record.commit}/${upstream}`,
      path: upstream + ' (upstream repository)',
      text,
    };
  });
}
