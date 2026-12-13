// Validate a staged Windows release with the existing private-desktop fixtures.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { open, realpath } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { commandMarker } from '../exec-smoke.mjs';
import { editorMarker, fixtureEnvironment, requireFixture, scriptedAgentMarker, shellMarker } from '../smoke-fixtures.mjs';

const suites = new Map([
  ['baseline', 'ORDER_INPUT_FIXTURE'],
  ['native', 'ORDER_NATIVE_SUITE'],
  ['exec', 'ORDER_EXEC_SUITE'],
  ['settings', 'ORDER_SETTINGS_SUITE'],
  ['access', 'ORDER_ACCESS_SUITE'],
  ['presenter', 'ORDER_PRESENTER_SUITE'],
  ['conversation', 'ORDER_CONVERSATION_SUITE'],
  ['chat-only', 'ORDER_CHAT_ONLY'],
  ['provider', 'ORDER_PROVIDER_SUITE'],
  ['workspace', 'ORDER_WORKSPACE_SUITE'],
  ['picker', 'ORDER_PICKER_SUITE'],
  ['notes', 'ORDER_NOTES_SUITE'],
  ['search', 'ORDER_SEARCH_SUITE'],
]);

const [directory, ...selection] = process.argv.slice(2);
if (!directory || !selection.every((suite) => suites.has(suite))) {
  console.error('Usage: node tools/release/functional.mjs <release directory> [suite ...]');
  console.error('Suites: ' + [...suites.keys()].join(', '));
  process.exit(2);
}
assert.equal(process.platform, 'win32', 'Windows private-desktop fixtures require Windows.');
const release = await realpath(directory);
const repo = fileURLToPath(new URL('../..', import.meta.url));
const smoke = fileURLToPath(new URL('../shell-smoke.mjs', import.meta.url));

async function executable(relative, marker) {
  const expected = path.join(release, relative);
  const file = await realpath(expected);
  assert.equal(file.toLowerCase(), expected.toLowerCase(), 'Executable must be in the release directory.');
  const handle = await open(file, 'r');
  try {
    const magic = Buffer.alloc(2);
    await handle.read(magic, 0, magic.length, 0);
    assert.equal(magic.toString('ascii'), 'MZ', 'Expected a Windows executable at ' + file);
  } finally {
    await handle.close();
  }
  if (marker) await requireFixture(file, marker);
  return file;
}

const [binary, shell, editor, command, agent] = await Promise.all([
  executable('order.exe'),
  executable('examples/shell_fixture.exe', shellMarker),
  executable('examples/editor_launcher.exe', editorMarker),
  executable('examples/command_fixture.exe', commandMarker),
  executable('examples/scripted_agent.exe', scriptedAgentMarker),
]);

const environment = {
  ...fixtureEnvironment(),
  ORDER_SKIP_PERFORMANCE: '1',
  ORDER_EDITOR_FIXTURE: editor,
  ORDER_COMMAND_FIXTURE: command,
  ORDER_SCRIPTED_AGENT: agent,
};

const selected = selection.length ? selection : [...suites.keys()];
for (const suite of selected) {
  console.log(`Running functional suite ${suite}`);
  const child = spawn(process.execPath, [smoke, binary, shell], {
    cwd: repo,
    env: { ...environment, [suites.get(suite)]: '1' },
    windowsHide: true,
    stdio: 'inherit',
  });
  const [code, signal] = await once(child, 'close');
  assert.equal(code, 0, `${suite} failed (${signal ?? code}).`);
}
console.log(`PASS ${selected.length} Windows functional suites`);
