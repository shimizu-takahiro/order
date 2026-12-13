import test from 'node:test';
import assert from 'node:assert/strict';
import {
  actionOptionKey, blankAction, commandSample, commandTarget, createCommand, matchesCommand, mergeWithDisk,
  moveItem, newCommandId, numericProblem, removeCommandReferences, sameValue, shortcutParts, shortcutText,
  splitLines, usesFreeText,
} from '../src/settings-model.ts';
import { providerOptions } from '../src/provider-options.ts';
import { recordedShortcut } from '../src/settings-shortcuts.ts';
import { conflictLabels, livePreferences, settingsProblem } from '../src/settings-preferences.ts';
import { previewDailyPath, previewVaultOutput } from '../src/vault-preview.ts';
import type { ActionId, AgentConfig, Settings, WireAction } from '../src/types.ts';

const ask = { builtin: 'ask' } as const satisfies ActionId;
const todo = { builtin: 'todo' } as const satisfies ActionId;
const done = { builtin: 'done' } as const satisfies ActionId;
const brief = { custom: 'brief' } as const satisfies ActionId;

function sampleSettings(): Settings {
  const provider: AgentConfig = {
    command: 'auto', model: '', permission: 'ask', title: null, args: null, permissionModeKey: null,
    askModes: null, allowAllModes: null, loginHint: null,
  };
  return {
    hotkeys: { launcher: 'Alt+Space', popup: 'Alt+Shift+Space' },
    launcher: {
      monitor: 'activeWindow', top: 'center', hideOnBlur: 'whenEmpty', draftKeepSeconds: 120,
      imeOffOnSummon: false, defaultAction: brief, pinned: [todo, brief, done],
    },
    appearance: { backdrop: 'acrylic', refraction: true, tintStrength: 35 },
    popup: { corner: 'bottomRight', autoHideSeconds: 0 },
    vault: {
      kind: 'auto', path: 'auto', linkStyle: null, imageEmbed: 'file', taskStyle: 'auto',
      noteTemplate: null, openWith: 'auto', dailyFolder: null, dailyFormat: null,
      dailyTemplate: null, attachmentFolder: null,
    },
    attachments: { imageName: null },
    editor: { code: 'auto' },
    search: {
      batchSize: 20, maxHits: 100, timeBudgetMs: 2000, maxEntries: 100_000,
      maxTotalBytes: 32 * 1024 * 1024, maxFileBytes: 1024 * 1024, maxLineBytes: 64 * 1024, snippetChars: 160,
    },
    agents: { copilot: { ...provider }, gemini: { ...provider }, claude: { ...provider }, codex: { ...provider } },
    workspaces: [{ name: 'Home', path: '~', agent: null, model: null, permission: null }],
    actions: {},
    commands: {
      brief: {
        ...createCommand('prompt'), title: 'Brief', aliases: ['b'], keywords: ['summarize'],
        target: { kind: 'prompt', template: 'Summarize {text}.', agent: null },
      },
    },
  };
}

test('duplicate keeps the template and display fields without reusing aliases or arrays', () => {
  const original = {
    ...sampleSettings().commands.brief, enabled: false, description: 'Short summary', placeholder: 'Summarize what?',
  };
  const copy = createCommand('prompt', original);
  assert.equal(copy.title, 'Brief copy');
  assert.deepEqual(copy.target, original.target);
  assert.equal(copy.description, original.description);
  assert.equal(copy.placeholder, original.placeholder);
  assert.equal(copy.enabled, false);
  assert.deepEqual(copy.aliases, []);
  copy.keywords.push('new');
  assert.deepEqual(original.keywords, ['summarize']);
});

test('automatic command IDs skip builtin aliases, saved IDs and draft aliases', () => {
  const settings = sampleSettings();
  settings.commands.brief.aliases = ['PROMPT-3'];
  settings.commands['prompt-2'] = createCommand('prompt');
  settings.actions.ask = { ...blankAction(), aliases: ['prompt-4'] };
  const catalog: WireAction[] = [{
    id: ask, kind: 'builtin', icon: 'ask', title: 'Ask', description: '', placeholder: '', input: 'optional',
    route: { kind: 'submit' },
    attachmentPolicy: 'any', fallbackLabel: 'Ask', primary: { verb: 'ask', label: 'Ask' },
    secondary: null, aliases: ['Prompt'], keywords: [],
  }];
  assert.equal(newCommandId(settings, catalog, 'prompt'), 'prompt-5');
  assert.deepEqual(splitLines(' b \r\n\r\n brief summary \n要約\n'), ['b', 'brief summary', '要約']);
  assert.ok(matchesCommand('BRIEF   SUMMARIZE', 'Brief', 'Prompt', ...settings.commands.brief.keywords));
  assert.ok(!matchesCommand('BRIEF script', 'Brief', 'Prompt', ...settings.commands.brief.keywords));
});

test('launches and their duplicates need explicit activation and distinct aliases', () => {
  const settings = sampleSettings();
  const original = createCommand('app');
  assert.equal(original.enabled, false);
  assert.equal(original.target.kind, 'app');
  original.enabled = true;
  original.aliases = ['open-it'];
  original.fields.push({ name: 'label', label: 'Label', kind: 'choice', choices: ['One', 'Two'] });
  original.target = { kind: 'app', executable: 'C:\\Programs\\Example.exe', args: ['{label}'] };
  const duplicate = createCommand('app', original);
  assert.equal(duplicate.enabled, false);
  assert.deepEqual(duplicate.aliases, []);
  assert.deepEqual(duplicate.target, original.target);
  duplicate.fields[0].choices.push('Three');
  assert.deepEqual(original.fields[0].choices, ['One', 'Two']);
  assert.deepEqual(commandTarget('script', original.target), {
    kind: 'script', interpreter: '', script: '', output: 'panel', args: ['{label}'],
  });
  settings.commands.app = original;
  assert.equal(newCommandId(settings, [], 'app'), 'app-2');
  assert.equal(newCommandId(settings, [], 'open-it'), 'open-it-2');
});

test('free-text and named-field prompt samples carry only the current inputs', () => {
  const command = sampleSettings().commands.brief;
  const sample = { text: 'Free text', count: '5', language: 'French', removed: 'Previous field' };
  assert.ok(usesFreeText(command));
  assert.deepEqual(commandSample(command, sample), { text: 'Free text' });
  command.fields = [
    { name: 'count', label: 'Length', kind: 'integer', choices: [] },
    { name: 'language', label: 'Language', kind: 'choice', choices: ['French', 'Spanish'] },
  ];
  assert.ok(!usesFreeText(command));
  assert.deepEqual(commandSample(command, sample), { count: '5', language: 'French' });
});

test('custom provider options use their configured names and keep builtin labels', () => {
  const { agents } = sampleSettings();
  agents.custom = { ...agents.codex, title: 'Local ACP' };
  assert.deepEqual(providerOptions(agents, { codex: 'Codex', copilot: 'Copilot' }).filter(([id]) =>
    id === 'codex' || id === 'custom'), [['codex', 'Codex'], ['custom', 'Local ACP']]);
  agents.custom.title = null;
  assert.deepEqual(providerOptions(agents, {}).at(-1), ['custom', 'custom']);
});

test('rebasing a target kind change keeps a valid target union', () => {
  const base = sampleSettings();
  base.commands.app = createCommand('app');
  const draft = structuredClone(base);
  const disk = structuredClone(base);
  draft.commands.app.target = { kind: 'url', url: 'https://example.org/' };
  disk.commands.app.target = { kind: 'app', executable: 'C:\\Programs\\Other.exe', args: [] };
  disk.commands.app.description = 'Edited on disk';
  const merged = mergeWithDisk(base, draft, disk);
  assert.deepEqual(merged.conflicts, ['commands.app.target']);
  assert.deepEqual(merged.settings.commands.app.target, draft.commands.app.target);
  assert.equal(merged.settings.commands.app.description, 'Edited on disk');
  disk.commands.app.cwd = 'C:\\Tools';
  const withFolder = mergeWithDisk(base, draft, disk);
  assert.deepEqual(withFolder.conflicts, ['commands.app.target', 'commands.app.cwd']);
  assert.equal(withFolder.settings.commands.app.cwd, null);
  const changedFolder = mergeWithDisk(base, disk, draft);
  assert.equal(changedFolder.settings.commands.app.target.kind, 'app');
  assert.equal(changedFolder.settings.commands.app.cwd, 'C:\\Tools');
});

test('unpin, reorder, disabling and deleting preserve other tagged commands', () => {
  const { launcher } = sampleSettings();
  const builtinNote = { builtin: 'note' } as const;
  const customNote = { custom: 'note' } as const;
  assert.notEqual(actionOptionKey(builtinNote), actionOptionKey(customNote));
  launcher.pinned.push(builtinNote, customNote);
  assert.deepEqual(moveItem(launcher.pinned, 0, -1), launcher.pinned);
  assert.deepEqual(moveItem(launcher.pinned, 1, -1), [brief, todo, done, builtinNote, customNote]);
  assert.deepEqual(moveItem(launcher.pinned, 1, 1), [todo, done, brief, builtinNote, customNote]);
  removeCommandReferences(launcher, brief);
  removeCommandReferences(launcher, customNote);
  assert.deepEqual(launcher.pinned, [todo, done, builtinNote]);
  assert.deepEqual(launcher.defaultAction, ask);
});

test('rebase retains edits to different fields and reports overlapping changes by path', () => {
  const base = sampleSettings();
  const draft = structuredClone(base);
  const disk = structuredClone(base);
  draft.commands.brief.title = 'Edit title';
  draft.commands.brief.target = { kind: 'prompt', template: 'Draft {text}', agent: null };
  draft.launcher.pinned = [brief];
  disk.commands.brief.description = 'Disk description';
  disk.commands.brief.target = { kind: 'prompt', template: 'Disk {text}', agent: null };
  disk.launcher.pinned.push(ask);
  disk.vault.path = 'D:\\Notes';
  const merged = mergeWithDisk(base, draft, disk);
  assert.deepEqual(merged.conflicts, ['launcher.pinned', 'commands.brief.target.template']);
  assert.equal(merged.settings.commands.brief.title, 'Edit title');
  assert.equal(merged.settings.commands.brief.description, 'Disk description');
  assert.deepEqual(merged.settings.commands.brief.target, draft.commands.brief.target);
  assert.equal(merged.settings.vault.path, 'D:\\Notes');
  assert.deepEqual(merged.settings.launcher.pinned, [brief]);
  assert.equal(disk.commands.brief.title, 'Brief');
});

test('rebase detects concurrent deletion and does not restore commands deleted only on disk', () => {
  const base = sampleSettings();
  base.commands.obsolete = createCommand('prompt');
  const draft = structuredClone(base);
  const disk = structuredClone(base);
  delete draft.commands.brief;
  delete disk.commands.obsolete;
  disk.commands.brief.description = 'Another editor changed this';
  const rebased = mergeWithDisk(base, draft, disk);
  assert.deepEqual(rebased.conflicts, ['commands.brief']);
  assert.deepEqual(rebased.settings.commands, {});
  assert.ok(sameValue({ one: '1', two: [] }, { two: [], one: '1' }));
  assert.equal(sameValue(['one', 'two'], ['two', 'one']), false);
});

test('blank, non-integer and out-of-range numeric fields identify where to focus', () => {
  const settings = sampleSettings();
  assert.equal(numericProblem(settings), null);
  settings.launcher.draftKeepSeconds = NaN;
  assert.equal(numericProblem(settings)?.id, 'settings-draft-time');
  settings.launcher.draftKeepSeconds = 123;
  settings.popup.autoHideSeconds = 1.5;
  assert.equal(numericProblem(settings)?.id, 'settings-popup-time');
  settings.popup.autoHideSeconds = 2;
  settings.appearance.tintStrength = 101;
  assert.equal(numericProblem(settings)?.id, 'settings-tint-strength');
  settings.appearance.tintStrength = 100;
  settings.search.maxHits = 1001;
  assert.equal(numericProblem(settings)?.id, 'settings-search-maxHits');
});

test('shortcut controls read common modifier spellings and build a chord without recording', () => {
  const { key, selected } = shortcutParts(' Shift + OPTION + F9 ');
  assert.equal(shortcutText(key, selected), 'Alt+Shift+F9');
  selected.add('Ctrl');
  assert.equal(shortcutText('Space', selected), 'Ctrl+Alt+Shift+Space');
  assert.equal(shortcutText('', selected), '');
});

test('shortcut recording uses physical keys and recognizes modifiers without recording them alone', () => {
  const chord = { code: 'KeyS', ctrlKey: true, altKey: false, shiftKey: true, metaKey: false };
  assert.equal(recordedShortcut(chord), 'Ctrl+Shift+S');
  assert.equal(recordedShortcut({ ...chord, code: 'ControlLeft' }), null);
  assert.equal(recordedShortcut({ ...chord, code: 'Digit1', shiftKey: false }), 'Ctrl+1');
  assert.equal(recordedShortcut({ ...chord, code: 'ArrowLeft', metaKey: true }), 'Ctrl+Shift+Super+ArrowLeft');
});

test('ordinary changes apply while launches, scripts and provider settings are staged', () => {
  const base = sampleSettings();
  const draft = structuredClone(base);
  draft.appearance.refraction = false;
  draft.hotkeys.launcher = 'Ctrl+Shift+F9';
  draft.commands.brief.target = { kind: 'url', url: 'https://example.org/{selection}' };
  draft.launcher.defaultAction = ask;
  draft.launcher.pinned = [todo, done];
  draft.agents.codex.permission = 'allowAll';
  draft.actions.ask = { ...blankAction(), agent: 'codex', imageMaxEdge: 2048 };
  draft.editor.code = 'C:\\My Editor\\Code.exe';
  draft.scriptFolders = [{ path: 'C:\\Tools\\Scripts', interpreter: 'C:\\Tools\\pwsh.exe' }];

  const candidate = livePreferences(base, draft);
  assert.equal(candidate.appearance.refraction, false);
  assert.equal(candidate.hotkeys.launcher, 'Ctrl+Shift+F9');
  assert.equal(candidate.actions.ask.imageMaxEdge, 2048);
  assert.equal(candidate.actions.ask.agent, null);
  assert.deepEqual(candidate.commands, base.commands);
  assert.deepEqual(candidate.launcher.defaultAction, brief);
  assert.deepEqual(candidate.launcher.pinned, base.launcher.pinned);
  assert.deepEqual(candidate.agents, base.agents);
  assert.deepEqual(candidate.editor, base.editor);
  assert.equal(candidate.scriptFolders, undefined);

  const savedWhileEditing = mergeWithDisk(candidate, draft, candidate);
  assert.deepEqual(savedWhileEditing.settings, draft);
});

test('incomplete commands identify their editable control and conflicts use section names', () => {
  const settings = sampleSettings();
  settings.commands.launch = createCommand('script');
  assert.deepEqual(settingsProblem(settings), {
    section: 'commands', command: 'launch', id: 'settings-command-interpreter',
    message: 'Choose which program runs the script.',
  });
  assert.deepEqual(conflictLabels(['commands.launch.target', 'commands.launch.title', 'hotkeys.popup']),
    ['Commands', 'Keyboard shortcuts']);
});

test('vault preview reflects PKM adapters, plain Markdown links, and inline Base64 images', () => {
  const settings = sampleSettings();
  settings.vault.kind = 'logseq';
  assert.equal(previewDailyPath(settings.vault), 'journals/2026_12_13.md');
  const logseq = previewVaultOutput(settings.vault, settings.actions);
  assert.match(logseq.markdown, /- TODO Review project spec/);
  assert.match(logseq.markdown, /!\[screenshot\.png\]\(\.\.\/assets\/screenshot\.png\)/);
  assert.match(logseq.markdown, /\[report\.pdf\]\(\.\.\/assets\/report\.pdf\)/);

  settings.vault.kind = 'obsidian';
  const obsidian = previewVaultOutput(settings.vault, settings.actions);
  assert.match(obsidian.markdown, /- \[ \] Review project spec/);
  assert.match(obsidian.markdown, /!\[\[screenshot\.png\]\]/);
  assert.match(obsidian.markdown, /\[\[report\.pdf\]\]/);

  settings.vault.kind = 'markdown';
  settings.vault.dailyFolder = '20_Daily';
  settings.vault.dailyFormat = 'YYYY/YYYY-MM-DD';
  settings.vault.imageEmbed = 'base64';
  settings.vault.noteTemplate = '### {time}\n{text}';
  const standalone = previewVaultOutput(settings.vault, settings.actions);
  assert.equal(standalone.dailyPath, '20_Daily/2026/2026-12-13.md');
  assert.match(standalone.markdown, /### 14:05\nCaptured UI feedback/);
  assert.match(standalone.markdown, /!\[screenshot\.png\]\(data:image\/png;base64,/);
  assert.match(standalone.markdown, /\[report\.pdf\]\(\.\.\/\.\.\/assets\/report\.pdf\)/);
});
