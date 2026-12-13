import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { readCargoTree, readUiEvidence } from './release/components.mjs';
import { validateNoticeTexts } from './release/package-notices.mjs';
import { sha256 } from './release/package-sources.mjs';

test('release Cargo graph keeps edges through repeated nodes', () => {
  const tree = readCargoTree([
    '0order v0.2.0 (checkout)',
    '1serde v1.0.1',
    '2serde_derive v1.0.1 (proc-macro)',
    '3syn v2.0.1',
    '1serde_json v1.0.1',
    '2serde v1.0.1 (*)',
  ].join('\n'));
  assert.equal(tree.root, 'order@0.2.0');
  assert.deepEqual([...tree.edges.get('serde_json@1.0.1')], ['serde@1.0.1']);
  assert.deepEqual([...tree.edges.get('serde_derive@1.0.1')], ['syn@2.0.1']);
  assert.throws(() => readCargoTree('0order v0.2.0\n2serde v1.0.1'), /Malformed/);
});

test('UI evidence must match the exact output set and bytes', (t) => {
  const tmp = mkdtempSync(join(tmpdir(), 'order-ui-evidence-'));
  t.after(() => rmSync(tmp, { recursive: true, force: true }));
  const ui = join(tmp, 'dist');
  mkdirSync(ui);
  const report = join(tmp, 'ui-evidence.json');
  const chunk = join(ui, 'index.js');
  const bundled = 'console.log("release");\n';
  writeFileSync(chunk, bundled);
  writeFileSync(report, JSON.stringify({
    version: 1,
    files: [{
      name: 'index.js',
      sha256: sha256(bundled),
      packageModules: [{ packagePath: 'node_modules/@some/pkg', module: 'lib/foo.js' }],
    }],
  }));
  const evidence = readUiEvidence(ui, report);
  assert.deepEqual([...evidence.get('node_modules/@some/pkg').get('lib/foo.js')], ['index.js']);
  writeFileSync(chunk, 'console.log("stale");\n');
  assert.throws(() => readUiEvidence(ui, report), /differs from evidence/);
  writeFileSync(chunk, bundled);
  writeFileSync(join(ui, 'other.js'), '');
  assert.throws(() => readUiEvidence(ui, report), /account for every file/);
});

test('notice generation requires complete texts for selected conjunctions and license references', () => {
  const mit = {
    path: 'LICENSE-MIT',
    text: readFileSync(new URL('../LICENSE', import.meta.url), 'utf8'),
  };
  assert.doesNotThrow(() => validateNoticeTexts('package@1', 'MIT', [mit]));
  assert.throws(() => validateNoticeTexts('package@1', 'MIT AND Apache-2.0', [mit]), /Missing actual Apache-2.0/);
  const reference = { path: 'LICENSE', text: 'MIT OR Apache-2.0' };
  assert.throws(() => validateNoticeTexts('package@1', 'MIT', [reference, mit]), /Missing actual Apache-2.0/);
  const unsupported = { path: 'NOTICE.md', text: 'See https://creativecommons.org/licenses/by-sa/4.0/.' };
  assert.throws(() => validateNoticeTexts('package@1', 'MIT', [mit, unsupported]), /Unsupported terms/);
});
