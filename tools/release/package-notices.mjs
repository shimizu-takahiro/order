import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { permittedLicense } from '../license-policy.mjs';
import { noticeName, omittedUpstreamNotices, sha256, sourceText } from './package-sources.mjs';

const reviewedFiles = new Map([
  ['crossbeam-channel@0.5.17/LICENSE-THIRD-PARTY', {
    hash: 'b16db96b93b1d7cf7bea533f572091ec6bca3234fbe0a83038be772ff391a44c',
    excluded: 'Attribution for examples/matching.rs, tests/mpsc.rs and tests/golang.rs. Cargo builds the library for Order.',
  }],
  ['keyboard-types@0.8.3/docs/ATTRIBUTION.md', {
    hash: 'c67dfe54608eb71d70000c05083e6fb515f1a797a28363a45da4faf36ce479aa',
    excluded: 'Attribution for SVG diagrams in the upstream documentation.',
  }],
  ['tiff@0.11.3/tests/COPYRIGHT', {
    hash: 'c6d1d56bb6e2fe4f0aed4aa8553261dd65247db6db50c87c9e9f3fbe095e2202',
    excluded: 'Attribution for upstream test images.',
  }],
  ['rfd@0.18.0/src/backend/xdg_desktop_portal/window_identifier/LICENSE', {
    hash: 'ae26bc7b1bc91fb8648f6a298decbb1a77090a56c9d04e2c23b8365e5f54acb5',
    excluded: 'Attribution for the XDG desktop portal backend, which is disabled on Windows.',
  }],
  ['regex-syntax@0.8.12/src/unicode_tables/LICENSE-UNICODE', {
    hash: '74db5baf44a41b1000312c673544b3374e4198af5605c7f9080a402cec42cfa3',
    terms: 'Unicode-DFS-2016',
    detail: 'Permissive Unicode data terms for the lookup tables under src/unicode_tables. Distributed with the exact upstream attribution.',
  }],
  ['onig_sys@69.9.3/oniguruma/COPYING', {
    hash: '70ba5469ea0bab6e18a32d7009068f996503168d27be57747e08da34337ff26f',
    terms: 'BSD-2-Clause',
    child: 'oniguruma',
  }],
  ['onig_sys@69.9.3/oniguruma/AUTHORS', {
    hash: '172a2a72c080d3067969599308c91385af86fdeb2419f8ad687883ca5a8ff912',
    child: 'oniguruma',
  }],
]);

export function termsInText(text) {
  const plain = text.replace(/^> */gm, '').replace(/\s+/g, ' ').toLowerCase();
  const matches = new Set();
  if (plain.includes('terms and conditions for use, reproduction, and distribution')
      && plain.includes('accepting warranty or additional liability')) matches.add('Apache-2.0');
  if (plain.includes('permission is hereby granted, free of charge, to any person obtaining a copy')
      && /the above copyright notice and this permission notice(?: \(including the next paragraph\))? shall be included/.test(plain)
      && plain.includes('in no event shall the authors or copyright holders be liable')) matches.add('MIT');
  if (plain.includes('redistributions of source code must retain')
      && plain.includes('redistributions in binary form must reproduce')
      && plain.includes('however caused and on any theory of liability')) {
    matches.add(plain.includes('endorse or promote') ? 'BSD-3-Clause' : 'BSD-2-Clause');
  }
  if (plain.includes('this is free and unencumbered software released into the public domain')
      && plain.includes('for more information, please refer to')) matches.add('Unlicense');
  if (/permission to use, copy, modify, and\/?or distribute this software for any purpose with or without fee is hereby granted/.test(plain)
      && plain.includes('the author disclaims all warranties')) {
    matches.add(plain.includes('provided that the above copyright notice') ? 'ISC' : '0BSD');
  }
  if (plain.includes('cc0 1.0 universal') && plain.includes('public license fallback') && plain.includes('limitations and disclaimers')) {
    matches.add('CC0-1.0');
  }
  if (plain.includes('the origin of this software must not be misrepresented')
      && plain.includes('this notice may not be removed or altered')
      && plain.includes('altered source versions must be plainly marked')) matches.add('Zlib');
  if (plain.includes('unicode license v3') && plain.includes('copyright and permission notice')
      && plain.includes('either (a) this copyright and permission notice appear')) matches.add('Unicode-3.0');
  return matches;
}

const supplemental = (path) => /(?:^|\/)(?:authors|notices?|copyrights?|attribution|license[-_]third[-_]party)(?:$|[. _-])/i.test(path)
  || /\.spdx$/i.test(path);

export function validateNoticeTexts(id, selected, documents) {
  const covered = new Set();
  const references = [
    { terms: ['Unlicense', 'MIT'], pattern: /^This project is dual-licensed under the Unlicense and MIT licenses\.\s+You may use this code under the terms of either license\.\s*$/ },
    { terms: ['MIT', 'Apache-2.0'], pattern: /^MIT OR Apache-2\.0\s*$/ },
    { terms: ['MIT', 'Apache-2.0'], pattern: /^(?:This project is licensed under either of|Copyright [^\n]+\nCopyright [^\n]+\n\s*Licensed under the Apache License, Version 2\.0)[\s\S]*\bLICENSE-APACHE\b[\s\S]*\bLICENSE-MIT\b[\s\S]*at\s+your\s+option\.\s*$/ },
  ];
  const referenced = [];
  for (const doc of documents) {
    if (/gnu (?:lesser |affero )?general public license|attribution-sharealike|creativecommons\.org\/licenses\/by/i.test(doc.text)) {
      throw new Error(`Unsupported terms in notice for ${id}: ${doc.path}`);
    }
    const terms = doc.terms ? [doc.terms] : [...termsInText(doc.text)];
    if (terms.length === 0 && !supplemental(doc.path)) {
      const reference = references.find(({ pattern }) => pattern.test(doc.text));
      if (!reference) throw new Error(`Unrecognized license text for ${id}: ${doc.path}`);
      referenced.push(...reference.terms);
    }
    for (const term of terms) covered.add(term);
  }
  for (const term of [...selected.split(' AND '), ...referenced]) {
    if (!covered.has(term)) throw new Error(`Missing actual ${term} license text for ${id}`);
  }
}

export function cargoNotices(pkg, files, selected) {
  const id = pkg.name + '@' + pkg.version;
  const documents = omittedUpstreamNotices(pkg, files);
  const excluded = [];
  const nested = new Map();
  for (const [path, bytes] of files) {
    if (!noticeName(path) && path !== pkg.license_file) continue;
    const text = sourceText(bytes);
    const reviewed = reviewedFiles.get(id + '/' + path);
    if (reviewed && sha256(bytes) !== reviewed.hash) throw new Error(`Reviewed file digest mismatch for ${id}/${path}`);
    if (reviewed?.excluded) {
      excluded.push({ path, reason: reviewed.excluded, hash: reviewed.hash });
      continue;
    }
    const doc = { path, text, terms: reviewed?.terms, detail: reviewed?.detail };
    if (reviewed?.child) {
      if (!nested.has(reviewed.child)) nested.set(reviewed.child, []);
      nested.get(reviewed.child).push(doc);
    } else {
      documents.push(doc);
    }
  }
  for (const key of reviewedFiles.keys()) {
    if (key.startsWith(id + '/') && !files.has(key.slice(id.length + 1))) {
      throw new Error(`Missing reviewed upstream file ${key}`);
    }
  }
  validateNoticeTexts(id, selected, documents);
  return { documents, excluded, nested };
}

export function npmNotices(root, id, selected, files, modules) {
  const documents = [...files].map(([path, bytes]) => ({ path, text: sourceText(bytes) }));
  if (id.startsWith('vite@')) {
    const license = documents.find((doc) => doc.path === 'LICENSE.md');
    const helpers = new Set(['vite/modulepreload-polyfill.js', 'vite/preload-helper.js']);
    if (id !== 'vite@7.3.8' || modules.some((name) => !helpers.has(name))
        || !license || sha256(license.text) !== 'a77a1c089806b39ad339535bdf3677f636c91d96693e8ad7b11fe733f650ea64') {
      throw new Error('Review which parts of the Vite license apply to the rendered code');
    }
    license.text = license.text.split('\n# Licenses of bundled dependencies\n')[0];
    license.detail = 'Upstream Vite core notice. The UI bundle contains only Vite-generated preload helpers.';
  }

  const nested = new Map();
  const external = modules.filter((name) => name.startsWith('external/'));
  if (external.length > 0 && id.startsWith('@tauri-apps/api@')) {
    if (id !== '@tauri-apps/api@2.13.0' || external.some((name) => name !== 'external/tslib/tslib.es6.js')) {
      throw new Error('Review code bundled under the Tauri API package external/ directory');
    }
    const bytes = readFileSync(join(root, 'external/tslib/tslib.es6.js'));
    if (sha256(bytes) !== '88571c39817ebe327cfb45cf2d5ff9e68c544523d526f09ac2cc99acfc8fcf1b') {
      throw new Error('Tauri API tslib source differs from the reviewed module');
    }
    const source = sourceText(bytes);
    const text = source.slice(0, source.indexOf('*/') + 2);
    const doc = { path: 'external/tslib/tslib.es6.js (license header)', text, terms: '0BSD' };
    if (!termsInText(text).has('0BSD') || !permittedLicense(doc.terms)) {
      throw new Error('Tauri API tslib module lacks its complete license header');
    }
    nested.set('tslib', [doc]);
  }
  validateNoticeTexts(id, selected, documents);
  return { documents, nested };
}
