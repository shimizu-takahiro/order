// Runs only in shell-smoke's disposable Windows desktop and settings profile.
import assert from 'node:assert/strict';
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';

const ctrl = 2;
const shift = 8;

async function key(client, value, modifiers = 0) {
  const codes = { Enter: 13, Escape: 27, Tab: 9, Home: 36, ArrowLeft: 37, ArrowRight: 39, ArrowDown: 40, ' ': 32, F9: 120, ',': 188 };
  const virtual = codes[value] ?? value.toUpperCase().charCodeAt(0);
  const code = value === ',' ? 'Comma' : value === ' ' ? 'Space' : value.length === 1 ? 'Key' + value.toUpperCase() : value;
  for (const type of ['keyDown', 'keyUp'])
    await client.call('Input.dispatchKeyEvent', {
      type, key: value, code, modifiers, windowsVirtualKeyCode: virtual, nativeVirtualKeyCode: virtual,
      ...(value === 'Enter' && type === 'keyDown' && !modifiers ? { text: '\r', unmodifiedText: '\r' } : {}),
    });
}

const query = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
const active = (client, selector) => client.evaluate(`document.activeElement === ${query(selector)}`);
const value = (client, selector) => client.evaluate(`${query(selector)}?.value`);
const shortcut = (client, selector) => client.evaluate(`${query(selector)}?.dataset.shortcut`);
const text = (client, selector) => client.evaluate(`${query(selector)}?.textContent?.trim()`);
const visible = (client, selector) => client.evaluate(`!!${query(selector)}?.getClientRects().length`);
const typeText = (client, text) => client.call('Input.insertText', { text });

async function tabTo(client, selector, modifiers) {
  await until(() => visible(client, selector), `Keyboard target ${selector}`);
  modifiers ??= await client.evaluate(`
    document.activeElement !== document.body &&
    (document.activeElement.compareDocumentPosition(${query(selector)}) & Node.DOCUMENT_POSITION_PRECEDING)
  `) ? shift : 0;
  for (let count = 0; count < 100; count++) {
    if (await active(client, selector)) return;
    await key(client, 'Tab', modifiers);
  }
  throw Error(`Keyboard focus did not reach ${selector}`);
}

async function press(client, selector, modifiers) {
  await tabTo(client, selector, modifiers);
  await key(client, 'Enter');
}

async function click(client, selector, clicks = 1) {
  const point = await until(() => client.evaluate(`
    (() => {
      const element = ${query(selector)};
      if (!element || element.disabled || element.getAttribute('aria-disabled') === 'true') return null;
      element.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      const rect = element.getBoundingClientRect();
      const x = rect.left + rect.width / 2;
      const y = rect.top + rect.height / 2;
      const hit = document.elementFromPoint(x, y);
      if (!rect.width || !rect.height || !(element.contains(hit) || (element.tagName === 'OPTION' && element.parentElement === hit))) return null;
      return { x, y };
    })()
  `), `Pointer target ${selector}`);
  for (let clickCount = 1; clickCount <= clicks; clickCount++)
    for (const type of ['mousePressed', 'mouseReleased'])
      await client.call('Input.dispatchMouseEvent', { ...point, type, button: 'left', clickCount });
}

async function enterText(client, selector, input) {
  await tabTo(client, selector);
  await key(client, 'a', ctrl);
  await typeText(client, input);
  assert.equal(await value(client, selector), input);
}

async function choose(client, selector, choice) {
  await tabTo(client, selector);
  const index = await client.evaluate(`Array.from(${query(selector)}.options).findIndex((option) => option.value === ${JSON.stringify(choice)})`);
  assert.ok(index >= 0, `Option ${choice} is available in ${selector}`);
  await key(client, 'Home');
  for (let count = 0; count < index; count++) await key(client, 'ArrowDown');
  assert.equal(await value(client, selector), choice);
}

async function replaceByMouse(client, selector, input) {
  const previous = await value(client, selector);
  await click(client, selector, previous ? 3 : 1);
  if (previous) {
    const control = query(selector);
    assert.ok(await client.evaluate(`${control}.selectionStart === 0 && ${control}.selectionEnd === ${control}.value.length`),
      `Pointer selection of ${selector}`);
  }
  // This delivers text to the control selected by the pointer, as the Windows
  // on-screen keyboard does. The fixture never starts that keyboard.
  await typeText(client, input);
  assert.equal(await value(client, selector), input);
}

const ipc = (command, params = {}) =>
  `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(params)})`;
const invoke = (client, command, params) => client.evaluate(ipc(command, params));
const rejection = (client, command, params) =>
  client.evaluate(`${ipc(command, params)}.then(() => '', (error) => String(error))`);

async function denied(client, command, params = {}) {
  assert.match(await rejection(client, command, params), /not allowed|denied|permissions|settings window/i, command);
}

export async function checkSettings({ launcher, popup, driver, openLauncher, insert, hidden, field, config, local, connectSettings }) {
  const before = await readFile(config, 'utf8');
  const retainedDraft = 'Original launcher draft';
  const input = 'First line\nSecond line with $& and {text}';
  const template = 'Source: {text}\nRepeat: {text}';
  const expanded = `Source: ${input}\nRepeat: ${input}`;
  let settings;
  let reserved = false;
  const newCommand = '#settings-new-command';
  const newPrompt = '#settings-new-prompt';
  const commandMenuClosed = () => settings.evaluate(`
    !${query(newCommand)}.closest('details').open &&
    !${query(newPrompt)}.checkVisibility({ contentVisibilityAuto: true, visibilityProperty: true })
  `);
  const search = '#settings-command-search';
  const ready = () => until(() => visible(settings, newCommand), 'commands settings ready');
  const saved = () => until(() => text(settings, '#settings-status').then((s) => s === 'Settings saved.'), 'settings saved');
  const diskText = () => readFile(config, 'utf8');
  const prompt = '[data-command-id="prompt"]';
  const title = '#settings-command-title';
  const description = '#settings-command-description';
  const templateControl = '#settings-command-template';
  const discovery = '#settings-command-discovery';
  const aliases = '#settings-command-aliases';
  const editTab = '#settings-command-tab-edit';
  const previewTab = '#settings-command-tab-preview';
  const preview = '#settings-command-preview-text';
  const sample = '#settings-command-sample-text';
  const save = '#settings-save';
  const close = '#settings-close';
  const pendingTest = '[aria-label="Prompt test from Settings"]';
  const previousDraft = '[aria-label="Saved drafts"] button:not([aria-label])';
  const threadDir = path.join(local, 'Order', 'threads');
  const threads = async () => (await readdir(threadDir).catch((error) => {
    if (error.code === 'ENOENT') return [];
    throw error;
  })).sort();
  try {
    await denied(launcher, 'settings_load');
    await denied(popup, 'settings_save', { revision: '', settings: {} });
    await driver('hotkey Alt+Space');
    await until(() => active(launcher, 'textarea'), 'launcher focused by global shortcut');
    await key(launcher, ',', ctrl);
    settings = await connectSettings();
    await ready();
    await denied(settings, 'submit', { request: {} });
    const loaded = await invoke(settings, 'settings_load');
    assert.match(await rejection(settings, 'settings_save', { revision: loaded.revision, settings: {} }),
      /Settings are incomplete|missing field `hotkeys`/i);
    assert.equal(await diskText(), before, 'Opening Settings did not modify config.toml');

    await press(settings, newCommand);
    await tabTo(settings, newPrompt);
    await key(settings, 'Escape');
    assert.ok(await commandMenuClosed() && await active(settings, newCommand),
      'Escape closes the command menu and returns focus to its trigger');
    await press(settings, newCommand);
    await tabTo(settings, search);
    assert.ok(await commandMenuClosed() && await active(settings, search),
      'Tabbing out closes the command menu and preserves the new focus');
    await click(settings, newCommand);
    await click(settings, search);
    assert.ok(await commandMenuClosed() && await active(settings, search),
      'Clicking away closes the command menu and preserves the clicked focus');
    await press(settings, newCommand);
    await press(settings, newPrompt);
    assert.ok(await active(settings, title), 'New prompt focuses its name');
    assert.match(await text(settings, '.command-identity'), /New prompt/);
    await typeText(settings, 'Fixture prompt');
    await press(settings, discovery);
    await enterText(settings, aliases, 'ask');
    await enterText(settings, '#settings-command-keywords', 'explain\nfixture');
    await key(settings, 's', ctrl);
    await until(() => text(settings, '#settings-error').then((s) => s === 'Enter the prompt to send.'), 'empty template feedback');
    await until(() => active(settings, templateControl), 'invalid template focus');
    assert.equal(await diskText(), before, 'Invalid template did not affect the file');
    await enterText(settings, templateControl, template);
    await key(settings, 's', ctrl);
    await until(() => text(settings, '#settings-error').then((s) => /conflicting alias/i.test(s ?? '')),
      'conflicting alias feedback');
    assert.equal(await value(settings, templateControl), template, 'Failed validation kept the draft');
    assert.equal(await diskText(), before, 'Conflicting alias did not affect the file');
    await enterText(settings, aliases, 'fixture-prompt');
    await tabTo(settings, editTab);
    await key(settings, 'ArrowRight');
    assert.ok(await active(settings, previewTab), 'Arrow keys open the preview tab');
    await enterText(settings, sample, input);
    await until(() => text(settings, preview).then((s) => s === expanded), 'exact expanded prompt');
    assert.equal(await diskText(), before, 'A dirty prompt is still local');
    await key(settings, 's', ctrl);
    await saved();
    assert.ok(await active(settings, sample), 'Ctrl+S kept input focus');
    assert.equal(await settings.evaluate(`${query(prompt)}.getAttribute('aria-current')`), 'true');
    assert.match(await diskText(), /title\s*=\s*"Fixture prompt"/);
    assert.match(await diskText(), /# maximum rows per batch/);

    await click(settings, editTab);
    await click(settings, '#settings-command-duplicate');
    assert.equal(await value(settings, title), 'Fixture prompt copy');
    assert.equal(await value(settings, aliases), '');
    await press(settings, close);
    await until(() => visible(settings, 'dialog[open]'), 'dirty close confirmation');
    await key(settings, 'Escape');
    assert.ok(await active(settings, close), 'Escape kept the editor open and returned focus');
    assert.equal(await value(settings, title), 'Fixture prompt copy', 'Closing did not discard the draft');
    await press(settings, '#settings-revert', shift);
    await press(settings, '#settings-confirm-discard');
    await until(() => active(settings, close), 'discard restored keyboard focus');
    assert.equal(await value(settings, title), 'Fixture prompt');

    await click(settings, discovery);
    await replaceByMouse(settings, description, 'Keep this local edit');
    const external = (await diskText()).replace('ime_off_on_summon = false', 'ime_off_on_summon = true') +
      '\n# Independently edited outside the graphical editor\n';
    await writeFile(config, external);
    await until(() => invoke(settings, 'settings_load').then(({ settings }) => settings.launcher.imeOffOnSummon),
      'unrelated disk preference applied');
    assert.equal(await visible(settings, '#settings-disk-conflict'), false, 'Unrelated edits can merge without a dialog');
    const overlapping = external.replace(/(title\s*=\s*"Fixture prompt"\r?\n)/, '$1description = "Another editor changed this"\n');
    assert.notEqual(overlapping, external, 'Fixture has a prompt to edit');
    await writeFile(config, overlapping);
    await until(() => visible(settings, '#settings-disk-conflict'), 'overlapping edit warning');
    assert.equal(await value(settings, description), 'Keep this local edit');
    await click(settings, '#settings-review-disk');
    await click(settings, '#settings-merge-disk');
    await click(settings, save);
    await saved();
    const merged = await diskText();
    assert.match(merged, /description\s*=\s*"Keep this local edit"/);
    assert.match(merged, /ime_off_on_summon\s*=\s*true/);
    assert.match(merged, /# Independently edited outside the graphical editor/);

    const threadFiles = await threads();
    await openLauncher();
    await insert(retainedDraft);
    await click(settings, previewTab);
    await click(settings, '#settings-command-test');
    await until(() => visible(launcher, pendingTest), 'test draft queued in launcher');
    assert.equal(await field(), retainedDraft, 'Staging kept the previous draft');
    await click(launcher, `${pendingTest} button:first-child`);
    assert.equal(await field(), input, 'The launcher uses the preview sample in the test draft');
    await click(launcher, previousDraft);
    assert.equal(await field(), retainedDraft);
    assert.deepEqual(await threads(), threadFiles, 'Staging and reviewing did not create a conversation');
    await key(launcher, 'Escape');
    await hidden();

    await driver('tray-settings');
    await click(settings, editTab);
    await click(settings, '#settings-command-enabled');
    await click(settings, save);
    await saved();
    assert.match(await diskText(), /enabled\s*=\s*false/);
    assert.equal((await invoke(launcher, 'get_catalog')).actions.some((a) => a.id.custom === 'prompt'), false);
    await click(settings, '#settings-command-delete');
    await click(settings, '#settings-confirm-delete');
    await click(settings, save);
    await saved();
    assert.doesNotMatch(await diskText(), /\[commands\.prompt\]/);

    await click(settings, newCommand);
    await click(settings, newPrompt);
    await until(() => active(settings, title), 'pointer-created prompt name focus');
    await typeText(settings, 'Mouse prompt');
    await replaceByMouse(settings, templateControl, 'Explain: {text}');
    await click(settings, discovery);
    await replaceByMouse(settings, aliases, 'mouse-prompt');
    await click(settings, save);
    await saved();
    assert.ok((await invoke(launcher, 'get_catalog')).actions.some((action) =>
      action.title === 'Mouse prompt' && action.aliases.includes('mouse-prompt')),
      'Pointer-created prompt is enabled and selectable');

    await click(settings, search);
    await typeText(settings, 'calc');
    await key(settings, 'ArrowDown');
    assert.ok(await active(settings, '#settings-item-calc'), 'Searching and Arrow Down select a built-in command');
    await click(settings, '#settings-customize-builtin-aliases');
    await enterText(settings, '#settings-builtin-aliases', 'fixture-calc');
    await click(settings, '#settings-panel-title');
    await until(() => diskText().then((file) => /aliases\s*=\s*\["fixture-calc"\]/.test(file)), 'built-in words applied');
    assert.equal(await visible(settings, save), false, 'Ordinary changes apply without an Apply button');
    assert.match(await diskText(), /aliases\s*=\s*\["fixture-calc"\]/);
    await click(settings, '#settings-reset-builtin-aliases');
    assert.match(await text(settings, '.builtin-aliases'), /calc/i);
    assert.doesNotMatch(await text(settings, '.builtin-aliases'), /fixture-calc/i);
    await click(settings, '#settings-builtin-enabled');
    await until(async () => !(await invoke(launcher, 'get_catalog')).actions.some((action) => action.id.builtin === 'calc'),
      'disabled built-in preference applied');
    assert.ok(!(await invoke(launcher, 'get_catalog')).actions.some((action) => action.id.builtin === 'calc'));
    await click(settings, '#settings-builtin-enabled');
    await until(async () => (await invoke(launcher, 'get_catalog')).actions.some((action) => action.id.builtin === 'calc'),
      'enabled built-in preference applied');
    assert.ok((await invoke(launcher, 'get_catalog')).actions.some((action) => action.id.builtin === 'calc'),
      'A built-in command can be enabled again');

    await click(settings, '[data-section="agents"]');
    await click(settings, '#settings-add-agent');
    await enterText(settings, '#settings-new-agent-id', 'fixture-acp');
    await key(settings, 'Enter');
    await enterText(settings, '#settings-agent-command', path.join(local, 'fixture-agent.exe'));
    await enterText(settings, '#settings-agent-title', 'Fixture ACP');
    await click(settings, '[data-section="commands"]');
    await click(settings, newCommand);
    await click(settings, newPrompt);
    await enterText(settings, title, 'Named fields');
    await enterText(settings, templateControl, 'Write {count} points about {topic}.');
    await choose(settings, '#settings-command-agent', 'fixture-acp');
    await press(settings, '#settings-command-add-field');
    await enterText(settings, '#settings-command-field-name-0', 'topic');
    await choose(settings, '#settings-command-field-kind-0', 'choice');
    await enterText(settings, '#settings-command-field-choices-0', 'Forests\nOceans');
    await press(settings, '#settings-command-add-field');
    await enterText(settings, '#settings-command-field-name-1', 'count');
    await choose(settings, '#settings-command-field-kind-1', 'integer');
    await click(settings, previewTab);
    await choose(settings, '#settings-command-sample-0', 'Oceans');
    await enterText(settings, '#settings-command-sample-1', '3');
    await press(settings, '#settings-command-preview-button');
    await until(() => text(settings, preview).then((s) => s === 'Write 3 points about Oceans.'), 'expanded named prompt');
    assert.match(await text(settings, '.preview-group'), /Agent Fixture ACP/);
    await click(settings, save);
    await saved();
    const stored = (await invoke(settings, 'settings_load')).settings;
    const named = Object.values(stored.commands).find((command) => command.title === 'Named fields');
    assert.equal(stored.agents['fixture-acp'].title, 'Fixture ACP');
    assert.deepEqual(named.target, { kind: 'prompt', template: 'Write {count} points about {topic}.', agent: 'fixture-acp' });
    assert.deepEqual(named.fields.map((field) => field.kind), ['choice', 'integer']);

    const scriptFolder = path.join(local, 'settings-fixture-scripts');
    await mkdir(scriptFolder, { recursive: true });
    await writeFile(path.join(scriptFolder, 'example.js'), '// @order.title Settings fixture script\n// @order.alias fixture-script\n');
    await click(settings, '#settings-script-folders');
    await press(settings, '#settings-add-script-folder');
    await enterText(settings, '#settings-script-folder-path', scriptFolder);
    await enterText(settings, '#settings-script-folder-interpreter', process.execPath);
    await press(settings, '#settings-confirm-script-folder');
    assert.doesNotMatch(await diskText(), /settings-fixture-scripts/, 'Trusted folders stay staged before Apply');
    await press(settings, save);
    await saved();
    await until(() => text(settings, '.discovered-script summary').then((s) => s === 'Settings fixture script'),
      'read-only discovered command');
    const discovered = await invoke(settings, 'settings_load');
    assert.equal(discovered.discoveredCommands[0].aliases[0], 'fixture-script');
    assert.ok(!Object.hasOwn(discovered.settings.commands, discovered.discoveredCommands[0].id),
      'Discovered script was not written into commands');
    await press(settings, '#settings-remove-script-folder-0');
    await press(settings, save);
    await saved();

    await click(settings, '[data-section="launcher"]');
    const previousRefraction = stored.appearance.refraction;
    await click(settings, '#settings-refraction');
    await until(() => invoke(settings, 'settings_load').then(({ settings }) => settings.appearance.refraction !== previousRefraction),
      'refraction applied without a save button');
    assert.equal(await visible(settings, save), false);
    const hotkey = '#settings-launcher-hotkey';
    await press(settings, hotkey + '-record');
    await key(settings, 'F9', shift);
    assert.equal(await shortcut(settings, hotkey), 'Shift+F9', 'Pressing a chord records the settings value');
    await click(settings, hotkey + '-choose');
    await until(() => visible(settings, hotkey + '-key'), 'mouse shortcut builder');
    await click(settings, hotkey + '-modifier-ctrl');
    assert.equal(await shortcut(settings, hotkey), 'Ctrl+Shift+F9');
    await click(settings, hotkey + '-use');
    await until(() => invoke(settings, 'settings_load').then(({ settings }) => settings.hotkeys.launcher === 'Ctrl+Shift+F9'),
      'constructed shortcut applied');
    assert.equal(await driver('registered'), true);
    await driver('reserve');
    reserved = true;
    await click(settings, hotkey + '-modifier-ctrl');
    await click(settings, hotkey + '-modifier-shift');
    await click(settings, hotkey + '-modifier-alt');
    await click(settings, `${hotkey}-key option[value="Space"]`);
    assert.equal(await shortcut(settings, hotkey), 'Alt+Space', 'The shortcut builder can set an entire chord');
    const lastWorking = await diskText();
    await click(settings, hotkey + '-use');
    await until(() => text(settings, '#settings-error').then((error) => /unavailable|already|register/i.test(error ?? '')),
      'shortcut collision feedback');
    assert.equal(await diskText(), lastWorking, 'Failed shortcut save left config unchanged');
    assert.equal(await driver('registered'), true, 'Failed shortcut save kept the live launcher hotkey');
    assert.equal(await driver('registered-popup'), true, 'Failed shortcut save kept the live conversation hotkey');
    assert.equal(await shortcut(settings, hotkey), 'Alt+Space', 'Failed shortcut save kept the edited hotkey');
    await click(settings, close);
    await click(settings, '#settings-confirm-discard');
    console.log('PASS Settings keyboard editing and focus, pointer controls, free-text and named prompt previews, custom provider, external merge, built-in recovery, deletion, shortcut rollback and ACL');
  } catch (error) {
    if (settings) {
      const state = await settings.evaluate(`({
        focus: document.activeElement?.id || document.activeElement?.tagName,
        section: document.querySelector('[data-section][aria-current]')?.dataset.section,
        status: document.querySelector('#settings-status')?.textContent?.trim(),
        alert: document.querySelector('[role="alert"]')?.textContent?.trim(),
        dialog: document.querySelector('dialog[open] h2')?.textContent?.trim(),
      })`).catch(() => null);
      if (state) console.error('Private Settings fixture UI:', JSON.stringify(state));
    }
    throw error;
  } finally {
    if (reserved) await driver('release');
    settings?.close();
  }
}
