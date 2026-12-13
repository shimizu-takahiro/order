// Keep the explicitly scoped Tauri capabilities in sync with both Rust lists.
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { normalize } from 'node:path';

const read = (file) => readFileSync('src-tauri/' + file, 'utf8');
function names(body, pattern) {
  assert.ok(body, 'Missing Rust command list');
  const entries = body.split(',').map((s) => s.trim()).filter(Boolean);
  const result = entries.map((entry) => {
    const match = entry.match(pattern);
    assert.ok(match, 'Unexpected command entry ' + entry);
    return match[1];
  });
  assert.ok(result.length > 0);
  assert.equal(new Set(result).size, entries.length, 'Duplicate Rust command');
  return new Set(result);
}
const manifest = names(
  read('build.rs').match(/const COMMANDS[^=]*=\s*&\[([^\]]*)\]/)?.[1],
  /^"(\w+)"$/,
);
const handlers = names(
  read('src/lib.rs').match(/generate_handler!\[([^\]]*)\]/)?.[1],
  /^(?:\w+::)*(\w+)$/,
);
assert.deepEqual(handlers, manifest, 'Handlers must match the application manifest');
assert.deepEqual(
  readdirSync('src-tauri/capabilities').filter((name) => /\.(json5?|toml)$/i.test(name)).sort(),
  ['notice.json', 'settings.json', 'shell.json'],
  'Review new capability files and include them in the window checks',
);

function grants(file, window) {
  const spec = JSON.parse(read('capabilities/' + file + '.json'));
  assert.deepEqual(spec.windows, [window]);
  assert.equal(spec.remote, undefined);
  assert.equal(spec.webviews, undefined);
  const core = ['core:event:allow-listen', 'core:event:allow-unlisten'];
  if (window === 'popup') core.push('core:window:allow-start-dragging');
  assert.deepEqual(spec.permissions.filter((p) => p.startsWith('core:')).sort(), core);
  const commands = spec.permissions
    .filter((p) => !p.startsWith('core:'))
    .map((p) => {
      assert.match(p, /^allow-[a-z-]+$/);
      return p.slice(6).replaceAll('-', '_');
    });
  assert.equal(new Set(commands).size, commands.length, 'Duplicate capability ' + file);
  return new Set(commands);
}
const launcher = grants('shell', 'launcher');
const popup = grants('notice', 'popup');
const settings = grants('settings', 'settings');
const editor = new Set([
  'get_appearance',
  'settings_load', 'settings_save', 'settings_test_prompt',
  'settings_open_config', 'settings_pick_path', 'settings_close',
  'settings_preview_command', 'settings_test_command',
]);
assert.deepEqual(settings, editor, 'Settings access is limited to the editor');
assert.deepEqual(
  new Set([...launcher, ...popup, ...settings]),
  manifest,
  'Missing or unknown command permission',
);
const display = new Set([
  'get_appearance',
  'chat_snapshot', 'chat_rendered', 'chat_hide', 'chat_open_link', 'chat_last_answer',
  'current_notice', 'notice_rendered', 'dismiss_notice', 'chat_return_to_bar', 'move_surface',
  'resize_popup',
  'chat_begin_popup_input', 'chat_end_popup_input',
]);
const scopedInput = ['chat_reply', 'chat_stop', 'chat_retry', 'chat_decide', 'chat_elicit'];
assert.deepEqual(popup, new Set([...display, ...scopedInput]), 'Popup access is limited to presentation and scoped conversation input');
for (const id of manifest) {
  const allowsLauncher = id === 'move_surface' || id === 'get_appearance' || (!display.has(id) && !editor.has(id));
  assert.equal(launcher.has(id), allowsLauncher, 'Launcher scope for ' + id);
}
const bridgeReferences = new Map();
for (const file of readdirSync('src-tauri/src', { recursive: true })) {
  if (!file.endsWith('.rs')) continue;
  const count = read('src/' + file).match(/\binstall_bridge\b/g)?.length ?? 0;
  if (count) bridgeReferences.set(normalize(file), count);
}
assert.deepEqual(
  bridgeReferences,
  new Map([[normalize('intake/bridge.rs'), 1], ['lib.rs', 1]]),
  'Review every native file bridge reference',
);
const fileBridgeWindows = Array.from(
  read('src/lib.rs').matchAll(/\bintake\s*::\s*bridge\s*::\s*install_bridge\s*\(\s*&\s*window\s*\(\s*&\s*handle\s*,\s*"(\w+)"\s*,?\s*\)\s*,?\s*\)/g),
  (match) => match[1],
);
assert.deepEqual(
  fileBridgeWindows,
  ['launcher'],
  'Only the launcher may install the native file bridge',
);
console.log('Verified', manifest.size, 'commands and all three window permission sets.');
