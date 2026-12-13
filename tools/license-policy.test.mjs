import test from 'node:test';
import assert from 'node:assert/strict';
import { permittedLicense } from './license-policy.mjs';

test('accepts a permitted alternative and requires every conjunct', () => {
  assert.equal(permittedLicense('MPL-2.0 OR MIT'), 'MIT');
  assert.equal(permittedLicense('MPL-2.0 OR Apache-2.0 AND MIT'), 'Apache-2.0 AND MIT');
  assert.equal(permittedLicense('(MIT OR Apache-2.0) AND Unicode-3.0'), 'MIT AND Unicode-3.0');
  assert.equal(permittedLicense('Apache-2.0 WITH LLVM-exception'), 'Apache-2.0 WITH LLVM-exception');
  assert.equal(permittedLicense('MIT/Apache-2.0', true), 'MIT');
});
test('missing, restricted, ambiguous and malformed terms require review', () => {
  for (const value of [undefined, '', 'MPL-2.0', 'MIT AND GPL-2.0', 'MIT WITH Surprise',
    'MIT/Unknown', 'MIT OR', '(MIT', 'MIT AND (Unknown OR GPL-3.0-only)', 'MIT OR AND', 'MIT OR ()'])
    assert.equal(permittedLicense(value), null, value);
});
