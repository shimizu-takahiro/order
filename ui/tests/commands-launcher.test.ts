import assert from 'node:assert/strict';
import test from 'node:test';
import { CommandActivityFeed } from '../src/command-activity.ts';
import { commandFields, commandInput, CommandReviewGate, requiresCommandReview } from '../src/command-draft.ts';
import { actionRoute, decodeCatalog, encodeSubmission } from '../src/launcher-types.ts';
import { filterPickerRows, loadPicker } from '../src/pickers.ts';
import { activateResult, canSubmit, empty, input, keydown, selectedResult, withCatalog } from '../src/state.ts';
import type { CommandRequest } from '../src/launcher-types.ts';
import type { Action, Attachment, Catalog, CommandConfirmation, CommandRun } from '../src/types.ts';

const exec: Action = {
  id: 'builtin:exec', title: 'EXEC', description: 'Browse registered apps', aliases: ['exec'], keywords: [],
  input: 'picker', icon: 'exec', placeholder: '', attachmentPolicy: 'any', primary: { verb: 'exec', label: 'Choose app' },
  secondary: null, fallbackLabel: null,
};
const app: Action = {
  id: 'editor', title: 'File Editor', description: 'Edit a project', aliases: ['editor', 'project'], keywords: ['data'],
  input: 'command', icon: 'exec', placeholder: '', attachmentPolicy: 'any', primary: { verb: 'runCommand', label: 'Review launch' },
  secondary: null, fallbackLabel: null,
  command: {
    id: 'editor', title: 'File Editor', description: null, keywords: ['data'], kind: 'app', acceptsFiles: true, requiresReview: true,
    fields: [{ name: 'message', label: 'Message', kind: 'text', choices: [] },
      { name: 'mode', label: 'Mode', kind: 'choice', choices: ['First', 'Second'] }],
  },
};
const link: Action = { ...app, id: 'link', title: 'Link', aliases: ['link'], command: { ...app.command!, id: 'link', kind: 'url' } };
const script: Action = { ...app, id: 'script', title: 'Script', aliases: ['script'], command: { ...app.command!, id: 'script', kind: 'script' } };
const catalog: Catalog = {
  workspace: 'home', workspaceRevision: 'home/1', model: null, actions: [exec, app, link, script],
  defaultAction: app.id, pinned: [], provider: 'Copilot', ranking: {}, hideOnBlur: 'when-empty',
  draftKeepSeconds: 120, refraction: true, hotkey: 'Alt+Space',
};

test('EXEC filters apps by title, aliases and keywords and never returns scripts or links', async () => {
  const picker = await loadPicker('exec', catalog);
  for (const query of ['', 'file ed', 'project', 'data'])
    assert.deepEqual(filterPickerRows(picker, query).map((item) => item.title), ['File Editor']);
  for (const query of ['script', 'link']) assert.deepEqual(filterPickerRows(picker, query), []);
  const matching = input(empty(), 'exec', catalog, true);
  assert.equal(keydown(matching, { key: 'Enter' }, catalog).effect?.kind, 'exec');
});

test('registered rows and aliases select a command draft before requesting explicit review', () => {
  for (const action of [app, link, script]) {
    const matching = input(empty(), action.id, catalog, true);
    const pointer = activateResult(matching, catalog, selectedResult(matching, catalog)!.id);
    const keyboard = keydown(matching, { key: 'Enter' }, catalog);
    assert.equal(pointer.effect, undefined);
    assert.deepEqual(pointer.model, keyboard.model);
    assert.equal(keyboard.model.action, action.id);
    assert.equal(keydown(keyboard.model, { key: 'Enter', repeat: true }, catalog).effect, undefined);
    assert.equal(keydown(keyboard.model, { key: 'Enter', isComposing: true }, catalog).effect, undefined);
    assert.equal(keydown(keyboard.model, { key: 'Enter', keyCode: 229 }, catalog).effect, undefined);
    assert.equal(keydown(keyboard.model, { key: 'Enter' }, catalog).effect?.kind, 'review-command');

    const aliased = input(empty(), `${action.id}  exact & "quotes" `, catalog, true);
    assert.equal(aliased.action, action.id);
    assert.deepEqual(commandFields(aliased.commandDefinition!, aliased.input, { mode: 'Second' }),
      { message: ' exact & "quotes" ', mode: 'Second' });
    assert.deepEqual(commandFields(aliased.commandDefinition!, aliased.input, { message: '', obsolete: 'x' }),
      { message: '', mode: '' });
  }
  assert.equal(selectedResult(input(empty(), 'unmatched', catalog, true), catalog), undefined);
});

test('an action reusing an old command ID cannot submit the existing draft', () => {
  const draft = input(empty(), 'editor preserve this value', catalog, true);
  const prompt: Action = { ...app, command: undefined, input: 'content', primary: { verb: 'ask', label: 'Ask' } };
  const modifiedApp: Action = { ...app, command: { ...app.command!, fields: [] } };
  for (const replacement of [prompt, modifiedApp]) {
    const next = { ...catalog, workspaceRevision: 'home/2', actions: [replacement] };
    const retained = withCatalog(draft, catalog, next);
    assert.equal(retained.input, 'preserve this value');
    assert.equal(canSubmit(retained, replacement), false);
    assert.equal(keydown(retained, { key: 'Enter' }, next).effect, undefined);
  }
  const oldPrompt = input(empty(), 'editor prompt input', { ...catalog, actions: [prompt] }, true);
  assert.equal(keydown(oldPrompt, { key: 'Enter' }, catalog).effect, undefined);
  const folder: Attachment = { id: 'folder', name: 'Folder', directory: true, mediaType: '', size: 0, thumbnail: null };
  assert.equal(canSubmit({ ...draft, attachments: [folder] }, app), false);
});

test('the review gate ignores out-of-order previews and consumes the accepted review once', () => {
  const gate = new CommandReviewGate();
  const request: CommandRequest = { epoch: 1, workspaceRevision: 'first', action: 'editor', fields: { message: 'first' }, attachmentIds: [] };
  const approval: CommandConfirmation = { confirmationId: 'token', preview: {
    kind: 'app', target: 'C:\\fixture\\app.exe', args: ['next'], cwd: 'C:\\fixture',
  } };
  const older = gate.start(request)!;
  assert.equal(gate.start(request), undefined);
  gate.invalidate();
  const latest = gate.start({ ...request, workspaceRevision: 'second', fields: { message: 'next' } })!;
  assert.equal(gate.accept(older, approval), false);
  assert.equal(gate.invalidate(older), undefined);
  assert.equal(gate.take(latest), undefined);
  assert.equal(gate.accept(latest, approval), true);
  assert.deepEqual(gate.take(latest), approval);
  assert.equal(gate.take(latest), undefined);
  assert.equal(gate.start(request), undefined);
  gate.settled();
  assert.ok(gate.start(request));
});

test('plain and named-field prompts use the same explicit activation and continuation', () => {
  const plain: Action = { ...app, id: 'plain', aliases: ['plain'], input: 'content',
    primary: { verb: 'ask', label: 'Ask' }, secondary: { verb: 'continueLatest', label: 'Continue last conversation' },
    command: { ...app.command!, kind: 'prompt', fields: [], requiresReview: false },
  };
  const named: Action = { ...app, id: 'named', aliases: ['named'], secondary: plain.secondary,
    command: { ...app.command!, kind: 'prompt', requiresReview: false },
  };
  const c = { ...catalog, actions: [plain, named] };
  const sample = '日本語の文章  ';
  const attachment: Attachment = { id: 'file', name: 'File', directory: false, mediaType: '', size: 0, thumbnail: null };
  for (const action of c.actions) {
    const m = input(empty(), `${action.aliases[0]} ${sample}`, c, true);
    assert.equal(m.action, action.id);
    const request = commandInput(action.command!, m.input, { mode: 'Second' }, []);
    assert.deepEqual(request, action === plain ? { text: sample, fields: {}, attachmentIds: [] }
      : { fields: { message: sample, mode: 'Second' }, attachmentIds: [] });
    assert.equal(keydown(m, { key: 'Enter', isComposing: true }, c).effect, undefined);
    assert.equal(keydown(m, { key: 'Enter', repeat: true }, c).effect, undefined);
    assert.deepEqual(keydown(m, { key: 'Enter' }, c).effect, { kind: 'run-command' });
    assert.deepEqual(keydown(m, { key: 'Enter', ctrlKey: true }, c).effect, { kind: 'run-command', continueLatest: true });
    assert.deepEqual(keydown({ ...m, attachments: [attachment] }, { key: 'Enter' }, c).effect, { kind: 'run-command' });
    assert.deepEqual(keydown({ ...m, testRevision: c.workspaceRevision }, { key: 'Enter' }, c).effect, { kind: 'review-command' });
    for (const source of ['needsClipboard', 'needsSelection']) {
      const command = { ...action.command!, [source]: true };
      const sensitive = { ...c, actions: [{ ...action, command }] };
      assert.deepEqual(keydown({ ...m, commandDefinition: command }, { key: 'Enter' }, sensitive).effect, { kind: 'review-command' });
    }
  }
});

test('passing attachment paths to external commands requires review', () => {
  const definition = { ...app.command!, requiresReview: false };
  assert.equal(requiresCommandReview(definition, 0, false), false);
  assert.equal(requiresCommandReview(definition, 1, false), true);
  assert.equal(requiresCommandReview({ ...definition, kind: 'prompt', requiresReview: true }, 1, false), true);
});

test('host submission encodes only the fields for its operation', () => {
  const done: Action = { ...app, id: 'done', wireId: { builtin: 'done' }, route: { kind: 'submit' },
    input: 'tasks', command: undefined, primary: { verb: 'logDone', label: 'Different label' },
    secondary: { verb: 'saveAndOpen', label: 'Save and open' },
  };
  const open: Action = { ...done, id: 'open', wireId: { builtin: 'open' }, input: 'open',
    primary: { verb: 'open', label: 'Open' }, secondary: null,
  };
  const execLike = { ...exec, route: { kind: 'chooser', chooser: 'exec' } as const,
    primary: { verb: 'history' as const, label: 'Different label' } };
  assert.deepEqual(actionRoute(execLike), { kind: 'chooser', chooser: 'exec' });
  const c = { ...catalog, actions: [done, open, execLike] };
  const request = { submissionId: 'test', filter: 'results', workspace: 'home', workspaceRevision: 'home/1' };
  assert.deepEqual(encodeSubmission(c, { ...request, id: done.id, verb: 'saveAndOpen', text: '', attachments: [],
    task: 'item', completionComment: 'Finished' }), {
    ...request, action: { kind: 'note', handoff: 'saveAndOpen', mutation: { kind: 'completeTask', task: 'item', comment: 'Finished' } },
  });
  assert.deepEqual(encodeSubmission(c, { ...request, id: open.id, verb: 'open', text: '', task: null,
    attachments: ['document'], confirmedTarget: 'target' }), {
    ...request, action: { kind: 'open', target: { kind: 'attachment', attachment: 'document' }, confirmedTarget: 'target' },
  });
  assert.throws(() => encodeSubmission(c, { ...request, id: open.id, verb: 'open', text: 'report.pdf', task: null,
    attachments: ['document'] }), /one local document/);
  assert.throws(() => encodeSubmission(c, { ...request, id: execLike.id, verb: 'exec', text: '', task: null,
    attachments: [] }), /Action unavailable/);
});

test('activity merges a concurrent start and completion across the initial snapshot', () => {
  const feed = new CommandActivityFeed();
  const run = (runId: string): CommandRun => ({ runId, title: runId, state: 'running', destination: 'panel',
    output: '', stderr: '', truncated: false, exitCode: null, error: null });
  const first = run('first');
  const second = run('second');
  const finished = { ...first, state: 'exited' as const, output: 'done', exitCode: 0 };
  assert.equal(feed.accept({ revision: 3, run: finished }), undefined);
  assert.deepEqual(feed.hydrate({ revision: 1, runs: [first] }), [first]);
  assert.equal(feed.behind, true);
  assert.deepEqual(feed.accept({ revision: 2, run: second }), [second, finished]);
  assert.equal(feed.behind, false);
  assert.equal(feed.accept({ revision: 1, run: first }), undefined);
  assert.equal(feed.hydrate({ revision: 2, runs: [second, first] }), undefined);
});

test('a named prompt and built-in with the same name retain separate identities and review behavior', () => {
  const promptDefinition = { ...app.command!, kind: 'prompt' as const };
  const workspace = { workspaceId: 'home' };
  const normalized = decodeCatalog({
    ...catalog, ...workspace, hideOnBlur: 'whenEmpty', tintStrength: 0.5, defaultAction: { custom: 'exec' }, pinned: [{ custom: 'exec' }],
    ranking: { hello: { 'custom:exec': { last: 1, uses: 1 } } },
    actions: [
      { ...exec, id: { builtin: 'exec' }, kind: 'builtin', route: { kind: 'chooser', chooser: 'exec' } },
      { ...app, id: { custom: 'exec' }, kind: 'prompt', route: { kind: 'command' }, aliases: ['prompt'], command: promptDefinition,
        fallbackLabel: 'Send as prompt', secondary: { verb: 'continueLatest', label: 'Continue last conversation' } },
    ],
  });
  assert.equal(normalized.defaultAction, 'custom:exec');
  assert.equal(normalized.hideOnBlur, 'when-empty');
  assert.deepEqual(normalized.pinned, ['custom:exec']);
  assert.deepEqual(normalized.actions.map((item) => item.id), ['exec', 'custom:exec']);
  assert.equal(keydown(input(empty(), 'exec', normalized, true), { key: 'Enter' }, normalized).effect?.kind, 'exec');
  const draft = input(empty(), 'prompt Exact input  ', normalized, true);
  assert.equal(draft.input, 'Exact input  ');
  assert.deepEqual(keydown(draft, { key: 'Enter' }, normalized).effect, { kind: 'review-command' });
  assert.deepEqual(keydown(draft, { key: 'Enter', ctrlKey: true }, normalized).effect, {
    kind: 'review-command', continueLatest: true,
  });
});
