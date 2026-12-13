// Runs only through shell-smoke with a marked, disposable profile and private desktop.
import assert from 'node:assert/strict';
import { copyFile, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';

export const commandMarker = 'Order.IsolatedCommandRecordingFixture.v1.98da7324';
const scriptBytes = `// ${commandMarker}\n`;
const configPath = (value) => JSON.stringify(value.replaceAll('\\', '/'));
const outputRoutes = ['clipboard', 'paste', 'note', 'prompt'];

export async function prepareExecFixture({ root, roaming, config, workspace, source }) {
  const directory = path.join(root, 'command-fixture');
  const interpreter = path.join(directory, 'node.exe');
  const app = path.join(directory, 'record.exe');
  const script = path.join(directory, 'fixture.mjs');
  const privateOpener = path.join(root, 'private-opener');
  const scriptFolder = path.join(root, 'discovered-scripts');
  assert.ok((await readFile(source)).includes(commandMarker), 'Build the marked command_fixture example.');
  await Promise.all([mkdir(directory), mkdir(privateOpener, { recursive: true }), mkdir(scriptFolder)]);
  await Promise.all([
    copyFile(source, interpreter), copyFile(source, app), writeFile(script, scriptBytes),
    copyFile(source, path.join(privateOpener, 'command_fixture.exe')),
    writeFile(path.join(roaming, 'order-command-fixture'), commandMarker),
  ]);
  const settings = (await readFile(config, 'utf8')) + `
[[script_folders]]
path = ${configPath(scriptFolder)}
interpreter = ${configPath(interpreter)}

[commands.fixtureapp]
enabled = true
confirm = true
title = 'Recorded App'
aliases = ['record-app']
keywords = ['workspace viewer']
cwd = '{workspace}'
fields = [{name='message',label='Message',kind='text'}, {name='count',label='Count',kind='integer'}, {name='mode',label='Mode',kind='choice',choices=['normal','special']}]
target = {kind='app',executable=${configPath(app)},args=['--literal','{message}','{count}','{mode}']}

[commands.fixturelink]
enabled = true
confirm = true
title = 'Recorded Link'
aliases = ['record-link']
fields = [{name='query',label='Query',kind='text'}]
target = {kind='url',url='https://fixture.invalid/search/{query}?q={query}'}

[commands.fixturescript]
enabled = true
confirm = true
title = 'Recorded Script'
aliases = ['record-script']
cwd = '{workspace}'
fields = [{name='mode',label='Mode',kind='text'}, {name='message',label='Message',kind='text'}]
target = {kind='script',interpreter=${configPath(interpreter)},script=${configPath(script)},args=['{mode}','{message}'],output='panel'}

[commands.fixturelease]
enabled = true
title = 'Recorded Attachment'
aliases = ['record-lease']
target = {kind='script',interpreter=${configPath(interpreter)},script=${configPath(script)},args=['lease','{files}'],output='notice'}

[commands.fixturedirect]
enabled = true
title = 'Direct Script'
aliases = ['run-fixture']
fields = [{name='message',label='Message',kind='text'}]
target = {kind='script',interpreter=${configPath(interpreter)},script=${configPath(script)},args=['ok','{message}'],output='panel'}

[commands.fixturesources]
enabled = true
title = 'Recorded Text Sources'
aliases = ['record-sources']
target = {kind='url',url='https://fixture.invalid/inputs?clipboard={clipboard}&selection={selection}'}
` + outputRoutes.map((route) => `
[commands.output-${route}]
enabled = true
title = 'Deliver to ${route}'
aliases = ['deliver-${route}']
cwd = '{workspace}'
fields = [{name='message',label='Message',kind='text'}]
target = {kind='script',interpreter=${configPath(interpreter)},script=${configPath(script)},args=['ok','{message}'],output='${route}'}
`).join('');
  await writeFile(config, settings);
  return { app, interpreter, script, scriptFolder, config, settings, workspace, roaming };
}

const ctrl = 2;
const shift = 8;
const composer = '.launcher-content:not(.concealed) .composer > textarea:not([hidden])';
const fields = '.execution-fields';
const review = '[aria-label="Command review"]';
const activity = '[aria-label="Command activity"]';
const pendingTest = '[aria-label="Command test from Settings"]';
const picker = '[role="combobox"][aria-label="Registered apps"]';
const output = `${activity} [data-command-output]`;
const byLabel = (selector, label) => `Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find((el) =>
  el.getClientRects().length && !el.disabled && (${label === undefined} || el.textContent.trim() === ${JSON.stringify(label)}))`;
const query = (sel) => `document.querySelector(${JSON.stringify(sel)})`;
const active = (page, sel) => page.evaluate(`document.activeElement === ${query(sel)}`);
const value = (page, sel) => page.evaluate(`${query(sel)}?.value`);
const text = (page, sel) => page.evaluate(`${query(sel)}?.textContent?.trim()`);
const insert = (page, text) => page.call('Input.insertText', { text });
const waitFor = (page, sel, label) => until(() => page.evaluate(`!!(${byLabel(sel, label)})`), label ?? sel);
const waitForGone = (page, sel) => until(() => page.evaluate(`!(${byLabel(sel)})`), `closed ${sel}`);

async function press(page, key, modifiers = 0) {
  const codes = { Enter: 13, Escape: 27, Tab: 9, Backspace: 8, ArrowDown: 40, ArrowUp: 38, ArrowLeft: 37, ArrowRight: 39, End: 35, ' ': 32, ',': 188 };
  const code = codes[key] ?? key.toUpperCase().charCodeAt(0);
  for (const type of ['keyDown', 'keyUp'])
    await page.call('Input.dispatchKeyEvent', {
      type, key, modifiers, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code,
      ...(type === 'keyDown' && !modifiers && (key === 'Enter' || key === ' ')
        ? { text: key === 'Enter' ? '\r' : ' ' } : {}),
    });
}

async function click(page, sel, label, count = 1) {
  const point = await until(() => page.evaluate(`(async () => {
    const target = () => ${byLabel(sel, label)};
    const el = target();
    if (!el || el.closest(':disabled')) return;
    el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    const sample = () => new Promise((resolve) => requestAnimationFrame(() => {
      if (target() !== el || el.closest(':disabled')) return resolve(null);
      const { x, y, width, height } = el.getBoundingClientRect();
      const point = { x: x + width / 2, y: y + height / 2 };
      resolve(el.contains(document.elementFromPoint(point.x, point.y))
        ? { point, geometry: [x, y, width, height, innerWidth, innerHeight] } : null);
    }));
    const first = await sample();
    const second = await sample();
    return first && second && second.geometry.every((value, index) => value === first.geometry[index]) && second.point;
  })()`), `pointer target ${label ?? sel}`);
  await page.call('Input.dispatchMouseEvent', { ...point, type: 'mouseMoved' });
  for (let clickCount = 1; clickCount <= count; clickCount++) {
    await page.call('Input.dispatchMouseEvent', { ...point, type: 'mousePressed', button: 'left', buttons: 1, clickCount });
    await page.call('Input.dispatchMouseEvent', { ...point, type: 'mouseReleased', button: 'left', buttons: 0, clickCount });
  }
}

async function tabTo(page, sel, label) {
  await waitFor(page, sel, label);
  const target = byLabel(sel, label);
  const backwards = await page.evaluate(`!!(document.activeElement !== document.body &&
    (document.activeElement.compareDocumentPosition(${target}) & Node.DOCUMENT_POSITION_PRECEDING))`);
  for (let i = 0; i < 80; i++) {
    if (await page.evaluate(`document.activeElement === (${target})`)) return;
    await press(page, 'Tab', backwards ? shift : 0);
  }
  assert.fail(`Tab did not reach ${label ?? sel}`);
}

async function activate(page, sel, label) {
  await tabTo(page, sel, label);
  await press(page, 'Enter');
}

async function enter(page, sel, input, pointer = false) {
  if (pointer) await click(page, sel, undefined, await value(page, sel) ? 3 : 1);
  else {
    await tabTo(page, sel);
    await press(page, 'a', ctrl);
  }
  // The pointer path delivers text to the clicked control as the on-screen keyboard would.
  await insert(page, input);
  assert.equal(await value(page, sel), input);
}

const originalInvoke = (command, params) =>
  `window.fixtureExecInvoke(${JSON.stringify(command)}, ${JSON.stringify(params)})`;
const invoke = (page, command, params) => page.evaluate(originalInvoke(command, params));
const rejected = (page, command, params) => page.evaluate(`${originalInvoke(command, params)}.then(() => '', String)`);
const comparable = (value) => path.normalize(value.replace(/^\\\\\?\\/, '')).toLowerCase();

export async function checkExec({ launcher, popup, driver, openLauncher, hidden, connectSettings, fixture, notes }) {
  const launched = path.join(fixture.roaming, 'command-launches.jsonl');
  const delivered = path.join(fixture.roaming, 'command-deliveries.jsonl');
  const inputReads = path.join(fixture.roaming, 'command-input-reads.jsonl');
  const descendant = path.join(fixture.roaming, 'command-descendant.txt');
  const records = async (file = launched) => {
    const contents = await readFile(file, 'utf8').catch((e) => {
      if (e.code === 'ENOENT') return '';
      throw e;
    });
    return contents.trim().split('\n').filter(Boolean).map((line) => JSON.parse(line));
  };
  const noRuns = async (length) => assert.equal((await records()).length, length);
  const reviewButton = '.footer-actions .primary';
  const reviewAction = (label) => click(launcher, `${review} button`, label);
  const dismiss = () => click(launcher, `${activity} button`, 'Dismiss activity');
  const waitState = (state, time) => until(() => text(launcher, activity).then((s) => s?.includes(state)), state, time);
  const field = (name) => `${fields} [name="${name}"]`;
  const titleIn = (sel, title) => waitFor(launcher, `${sel} .row-title`, title);
  const openAlias = async (alias, tail = '') => {
    await until(() => active(launcher, composer), 'focus on launcher composer');
    await insert(launcher, `${alias} ${tail}`);
    await waitFor(launcher, '.execution-composer');
  };
  const reviewFields = async () => {
    await waitFor(launcher, review);
    return launcher.evaluate(`Object.fromEntries(Array.from((${query(review)}).querySelectorAll('dt'), (label) =>
      [label.textContent, label.nextElementSibling.querySelector('ol')
        ? Array.from(label.nextElementSibling.querySelectorAll('li code'), (arg) => arg.textContent)
        : label.nextElementSibling.textContent.trim()]))`);
  };
  const pickScript = async (mode, content) => {
    await openAlias('record-script', mode);
    await enter(launcher, field('message'), content);
    await press(launcher, 'Enter');
    return reviewFields();
  };

  for (const page of [launcher, popup]) {
    await page.evaluate(`(() => {
      const ipc = window.__TAURI_INTERNALS__;
      window.fixtureExecRequests = [];
      window.fixtureExecInvoke = ipc.invoke.bind(ipc);
      const fetchOriginal = window.fetch;
      const routes = new Map(['preview_command', 'confirm_command', 'run_command', 'command_run_status'].map((name) => [ipc.convertFileSrc(name, 'ipc'), name]));
      window.fetch = async (url, options) => {
        const command = routes.get(url);
        const response = await fetchOriginal(url, options);
        if (command) fixtureExecRequests.push({
          command, args: JSON.parse(options.body), result: await response.clone().json().catch(() => undefined),
        });
        return response;
      };
    })()`);
  }
  await openLauncher();
  await noRuns(0);
  assert.deepEqual(await records(inputReads), [], 'startup and summon leave private sources unread');
  assert.match(await rejected(popup, 'preview_command', { request: {} }), /not allowed|denied|permissions/i);
  assert.match(await rejected(popup, 'run_command', { request: {} }), /not allowed|denied|permissions/i);

  // Keyboard only, including arrow selection in the registered app picker and choice control.
  await insert(launcher, 'exec workspace viewer');
  await titleIn('#picker-results', 'Recorded App');
  assert.equal(await value(launcher, picker), 'workspace viewer');
  assert.deepEqual(await launcher.evaluate('[...document.querySelectorAll("#picker-results .row-title")].map((e) => e.textContent)'), ['Recorded App']);
  await press(launcher, 'ArrowDown');
  await press(launcher, 'Enter');
  await until(() => active(launcher, field('message')), 'keyboard picker focuses first parameter');
  await press(launcher, 'Backspace', ctrl | shift);
  await insert(launcher, 'record-app Alias value');
  assert.equal(await value(launcher, field('message')), 'Alias value', 'clear restores immediate keyboard input to the launcher');
  const message = '日本語 / A & "quoted" \\ tail';
  await enter(launcher, field('message'), message);
  await enter(launcher, field('count'), '17.2');
  await tabTo(launcher, field('mode'));
  await press(launcher, 'ArrowDown');
  assert.equal(await value(launcher, field('mode')), 'normal');
  await activate(launcher, reviewButton);
  await until(() => text(launcher, '.error[role="alert"]').then((s) => s?.includes('whole number')), 'noninteger field feedback');
  assert.equal(await value(launcher, field('message')), message);
  await enter(launcher, field('count'), '+0017');
  await activate(launcher, reviewButton);
  const exact = await reviewFields();
  assert.equal(comparable(exact.Executable), comparable(fixture.app));
  assert.equal(comparable(exact['Working directory']), comparable(fixture.workspace));
  assert.deepEqual(exact.Arguments, ['--literal', message, '17', 'normal']);
  await noRuns(0);
  await until(() => launcher.evaluate(`document.activeElement?.textContent.trim() === 'Confirm launch'`), 'separate confirmation focus');
  for (const values of [{ autoRepeat: true }, { windowsVirtualKeyCode: 229 }]) {
    await launcher.call('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', windowsVirtualKeyCode: 13, ...values });
    await launcher.call('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', windowsVirtualKeyCode: 13 });
  }
  await waitFor(launcher, review);
  await noRuns(0);
  let check = await launcher.evaluate(`fixtureExecRequests.findLast((e) => e.command === 'preview_command')`);
  const different = { ...check.args.request, fields: { ...check.args.request.fields, message: 'different' } };
  assert.match(await rejected(launcher, 'confirm_command', { request: different, confirmationId: check.result.confirmationId }), /review|change|match|confirm/i);
  assert.match(await rejected(launcher, 'run_command', check.args), /review/i);
  await noRuns(0);
  await press(launcher, 'Escape');
  assert.equal(await value(launcher, field('message')), message);
  await activate(launcher, reviewButton);
  await waitFor(launcher, review);
  await activate(launcher, `${review} button`, 'Confirm launch');
  await waitState('Launched.');
  const appCall = (await records())[0];
  assert.equal(appCall.kind, 'app');
  assert.deepEqual(appCall.args, exact.Arguments);
  assert.equal(comparable(appCall.target), comparable(fixture.app));
  assert.equal(comparable(appCall.cwd), comparable(fixture.workspace));
  check = await launcher.evaluate(`fixtureExecRequests.findLast((e) => e.command === 'confirm_command')`);
  assert.match(await rejected(launcher, 'confirm_command', check.args), /review|change|match|confirm/i);
  await noRuns(1);
  await activate(launcher, `${activity} button`, 'Dismiss activity');
  console.log('PASS EXEC keyboard picker, exact app argv/cwd, protected confirmation and replay');

  // Pointer only, including Results, editing, cancelling, and opening an encoded URL.
  await click(launcher, composer);
  await insert(launcher, 'exec');
  await click(launcher, '#results .row-title', 'Exec');
  await click(launcher, '#picker-results .row-title', 'Recorded App');
  await waitFor(launcher, field('message'));
  await click(launcher, '.execution-composer .pill');
  await click(launcher, composer);
  await insert(launcher, 'recorded link');
  await click(launcher, '#results .row-title', 'Recorded Link');
  const queryText = '雪 /?#&=+%';
  await enter(launcher, field('query'), queryText, true);
  await click(launcher, reviewButton);
  const uri = 'https://fixture.invalid/search/%E9%9B%AA%20%2F%3F%23%26%3D%2B%25?q=%E9%9B%AA%20%2F%3F%23%26%3D%2B%25';
  assert.deepEqual(await reviewFields(), { URL: uri });
  await reviewAction('Edit');
  assert.equal(await value(launcher, field('query')), queryText);
  await click(launcher, reviewButton);
  await reviewAction('Cancel');
  await noRuns(1);
  await click(launcher, reviewButton);
  await reviewAction('Confirm launch');
  await waitState('Launched.');
  assert.equal((await records())[1].target, uri);
  await noRuns(2);
  await dismiss();
  console.log('PASS EXEC pointer picker, review edit/cancel and encoded link');

  const outputMarkup = '<img src="invalid" onerror="fixtureOutputExecuted=true">';
  const scriptReview = await pickScript('flood', outputMarkup);
  assert.equal(comparable(scriptReview.Interpreter), comparable(fixture.interpreter));
  assert.equal(comparable(scriptReview.Script), comparable(fixture.script));
  assert.equal(comparable(scriptReview['Working directory']), comparable(fixture.workspace));
  assert.deepEqual(scriptReview.Arguments, [scriptReview.Script, 'flood', outputMarkup]);
  await activate(launcher, `${review} button`, 'Confirm launch');
  await waitState('Output was truncated.');
  assert.ok(await launcher.evaluate(`(${query(output)}).tagName === 'PRE' && !(${query(output)}).children.length && !window.fixtureOutputExecuted`));
  const flood = await text(launcher, output);
  assert.ok(flood.length < 34 * 1024);
  assert.match(flood, /fixtureOutputExecuted=true/);
  assert.match(flood, /Standard error/);
  assert.ok(!flood.includes('\x1b'));
  const beforeCopies = (await records(delivered)).length;
  await activate(launcher, `${activity} button`, 'Copy output');
  await waitState('Output copied.');
  await until(async () => (await records(delivered)).length === beforeCopies + 1, 'keyboard output copy');
  await click(launcher, `${activity} button`, 'Copy output');
  await until(async () => (await records(delivered)).length === beforeCopies + 2, 'pointer output copy');
  const copies = (await records(delivered)).slice(beforeCopies);
  assert.deepEqual(copies.map(({ kind, text }) => [kind, text.trim()]), [['clipboard', flood], ['clipboard', flood]]);
  await dismiss();

  const shutdown = async (method) => {
    await rm(descendant, { force: true });
    await pickScript('wait', 'descendant');
    await reviewAction('Confirm launch');
    const pid = await until(async () => Number((await readFile(descendant, 'utf8')).trim()), 'descendant started');
    if (method === 'keyboard') await activate(launcher, `${activity} button`, 'Stop script');
    if (method === 'pointer') await click(launcher, `${activity} button`, 'Stop script');
    if (method === 'deadline') {
      await click(launcher, '[aria-label="Hide launcher"]');
      await hidden();
      await openLauncher();
    }
    await waitState(method === 'deadline' ? 'Timed out.' : 'Cancelled.', 12000);
    await until(() => {
      try { process.kill(pid, 0); } catch (e) { if (e.code === 'ESRCH') return true; throw e; }
      return false;
    }, 'fixture descendant stopped');
    await dismiss();
  };
  await shutdown('keyboard');
  await shutdown('pointer');
  await shutdown('deadline');

  // The activity feed retains both runs and each control applies to its own run ID.
  await pickScript('wait', 'concurrent');
  await reviewAction('Confirm launch');
  const running = `${activity} [aria-label="Recorded Script"]`;
  const quick = `${activity} [aria-label="Direct Script"]`;
  await waitFor(launcher, `${running} button`, 'Stop script');
  const initialCalls = await launcher.evaluate('fixtureExecRequests.length');
  await openAlias('run-fixture');
  const directText = 'long 日本語 value & "quoted" '.repeat(8) + 'last';
  await enter(launcher, field('message'), directText, true);
  assert.equal(await launcher.evaluate('fixtureExecRequests.length'), initialCalls, 'editing an inline argument never launches it');
  await activate(launcher, reviewButton, 'Run command');
  await until(() => text(launcher, `${quick} [data-command-output]`).then((output) => output?.includes('last')), 'direct command output');
  assert.deepEqual(await launcher.evaluate('fixtureExecRequests.slice(' + initialCalls + ').map(({command}) => command)'), ['run_command']);
  assert.deepEqual(JSON.parse(await text(launcher, `${quick} [data-command-output]`)).args, ['ok', directText]);
  assert.equal(await launcher.evaluate(`!!(${query(review)})`), false);
  await click(launcher, `${quick} button`, 'Copy output');
  await until(() => text(launcher, quick).then((status) => status?.includes('Output copied.')), 'per-run output copy');
  await click(launcher, `${running} button`, 'Stop script');
  await until(() => text(launcher, running).then((status) => status?.includes('Cancelled.')), 'per-run cancellation');
  await click(launcher, `${quick} button`, 'Dismiss activity');
  await click(launcher, `${running} button`, 'Dismiss activity');

  // A changed script makes an existing review unusable and keeps its field values.
  await pickScript('fail', 'preserved');
  await writeFile(fixture.script, scriptBytes + '// changed during review\n');
  try {
    await reviewAction('Confirm launch');
    await until(() => text(launcher, '.error[role="alert"]').then((s) => /changed|fixture|review/i.test(s ?? '')), 'stale script feedback');
    assert.equal(await value(launcher, field('message')), 'preserved');
    assert.equal(await launcher.evaluate(`!!(${query(activity)})`), false);
  } finally {
    await writeFile(fixture.script, scriptBytes);
  }
  await click(launcher, reviewButton);
  await reviewAction('Confirm launch');
  await waitState('Exited with code 7.');
  await dismiss();

  // The in-memory file must survive execution after the launcher removes its chip.
  await openAlias('record-lease');
  await launcher.evaluate(`(() => {
    const data = new DataTransfer();
    data.items.add(new File(['isolated lease payload'], 'lease.txt', { type: 'text/plain' }));
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true }));
  })()`);
  await waitFor(launcher, '.chip[title="lease.txt"]');
  await click(launcher, reviewButton);
  const attachment = (await reviewFields()).Arguments.at(-1);
  assert.match(attachment, /staging/i);
  await reviewAction('Confirm launch');
  await until(() => text(launcher, output).then((s) => /"leaseBytes"\s*:\s*22/.test(s ?? '')), 'script still reads the staged file');
  await dismiss();

  const today = notes.file(0);
  const readNote = () => readFile(today, 'utf8').catch((error) => {
    if (error.code === 'ENOENT') return '';
    throw error;
  });
  const currentThread = async () => (await invoke(popup, 'chat_snapshot')).thread;
  const destinations = {
    clipboard: ['Copy stdout to clipboard', 'Windows clipboard'],
    paste: ['Type stdout into previous window', 'Recording text field'],
    note: ['Append stdout to daily note', `${today} · Captured`],
    prompt: ['Send stdout to ASK', `Copilot · ${fixture.workspace.replaceAll('\\', '/')}`],
  };
  for (const route of outputRoutes) {
    const message = `Script output to ${route} 雪 🐈`;
    const pointer = route === 'paste' || route === 'note';
    const act = pointer ? click : activate;
    const beforeDeliveries = (await records(delivered)).length;
    const beforeNote = await readNote();
    const beforeThread = (await currentThread())?.id;
    await openLauncher();
    await openAlias(`deliver-${route}`);
    await enter(launcher, field('message'), message, pointer);
    await act(launcher, reviewButton);
    const details = await reviewFields();
    assert.equal(details['Output after successful completion'], destinations[route][0]);
    assert.equal(details.Destination, destinations[route][1]);
    assert.deepEqual(details.Arguments.slice(1), ['ok', message]);
    assert.equal((await records(delivered)).length, beforeDeliveries);
    assert.equal(await readNote(), beforeNote);
    assert.equal((await currentThread())?.id, beforeThread);

    await act(launcher, `${review} button`, 'Confirm launch');
    if (route === 'clipboard' || route === 'paste') {
      const entry = await until(async () => (await records(delivered))[beforeDeliveries], `script output to ${route}`);
      assert.equal(entry.kind, route);
      if (route === 'paste') assert.equal(entry.target, details.Destination);
      assert.deepEqual(JSON.parse(entry.text).args, ['ok', message]);
    } else if (route === 'note') {
      const note = await until(async () => {
        const value = await readNote();
        return value.includes(message) && value;
      }, 'script output appended to today’s note');
      assert.ok(note.includes('## Captured'));
      const outputLine = note.split(/\r?\n/).find((line) => line.includes(message));
      assert.deepEqual(JSON.parse(outputLine).args, ['ok', message]);
    } else {
      const thread = await until(async () => {
        const thread = await currentThread();
        const turn = thread?.turns.at(-1);
        return turn?.status === 'complete' && turn.text.includes(message) && thread;
      }, 'script output becomes a completed ASK turn');
      assert.notEqual(thread.id, beforeThread);
      assert.equal(thread.turns.length, 1);
      assert.deepEqual(JSON.parse(thread.turns[0].text).args, ['ok', message]);
      await invoke(popup, 'chat_hide');
    }
    if (route === 'paste') {
      await hidden();
      await openLauncher();
    }
    await waitState('Completed.');
    await dismiss();
  }
  console.log('PASS EXEC review and Unicode output to the clipboard, previous window, daily note, and new ASK turn');

  // Observe invalidation when a catalog reload changes the kind of an existing saved action.
  await openAlias('record-link', queryText);
  await click(launcher, reviewButton);
  await reviewFields();
  const staleConfig = fixture.settings.replace(/\[commands\.fixturelink\][\s\S]*?(?=\[commands\.fixturescript\])/, '') +
    '\n[commands.fixturelink]\ntitle="Fixture replacement prompt"\nenabled=true\naliases=["record-link"]\ntarget={kind="prompt", template="Question: {text}"}\n';
  await writeFile(fixture.config, staleConfig);
  try {
    await waitForGone(launcher, review);
    await until(() => text(launcher, '.error[role="alert"]').then((s) => s?.includes('definition changed')), 'changed action feedback');
    assert.equal(await value(launcher, field('query')), queryText);
    await press(launcher, 'Enter');
    assert.equal(await launcher.evaluate(`!!(${query(review)})`), false);
    await noRuns(2);
  } finally {
    await writeFile(fixture.config, fixture.settings);
  }
  await click(launcher, '.execution-composer .pill');

  const noApps = fixture.settings.replace('[commands.fixtureapp]\nenabled = true', '[commands.fixtureapp]\nenabled = false');
  await writeFile(fixture.config, noApps);
  await until(async () => !(await invoke(launcher, 'get_catalog')).actions.some((item) => item.command?.kind === 'app'),
    'empty registered app list');
  await until(() => active(launcher, composer), 'composer focus before empty EXEC');
  await insert(launcher, 'exec ');
  await activate(launcher, '.picker-footer .surface-action', 'Open Settings');

  await checkExecSettings({ launcher, driver, openLauncher, connectSettings, fixture, noRuns });
  await noRuns(2);

  await openLauncher();
  await click(launcher, composer);
  await press(launcher, 'Backspace', ctrl | shift);
  await waitForGone(launcher, '.composer .pill');
  await until(async () => await active(launcher, composer) && await value(launcher, composer) === '',
    'empty focused launcher after clearing the recovery draft');
  await openAlias('record-sources');
  assert.deepEqual(await records(inputReads), [], 'selecting a command leaves its private sources unread');
  const clipboard = '引用 🐈\r\n/ +&=#?%';
  const selection = '雪 / 日本語 "selected"';
  const clipboardPath = path.join(fixture.roaming, 'clipboard-input.txt');
  const selectionPath = path.join(fixture.roaming, 'selection-input.txt');
  await Promise.all([writeFile(clipboardPath, clipboard), writeFile(selectionPath, selection)]);
  await click(launcher, reviewButton);
  const expectedUrl = `https://fixture.invalid/inputs?clipboard=${encodeURIComponent(clipboard)}&selection=${encodeURIComponent(selection)}`;
  assert.deepEqual(await reviewFields(), { URL: expectedUrl });
  const previewed = await launcher.evaluate(`fixtureExecRequests.findLast((e) => e.command === 'preview_command')`);
  assert.deepEqual(previewed.args.request.fields, {}, 'the request does not supply private source values');
  assert.match(await rejected(launcher, 'run_command', previewed.args), /review/i);
  const oneSnapshot = [{ source: 'clipboard-input.txt' }, { source: 'selection-input.txt' }];
  assert.deepEqual(await records(inputReads), oneSnapshot, 'the explicit review reads each source exactly once');
  await noRuns(2);
  await Promise.all([writeFile(clipboardPath, 'changed clipboard'), writeFile(selectionPath, 'changed selection')]);
  await reviewAction('Confirm launch');
  await waitState('Launched.');
  const urlCall = await until(async () => (await records())[2], 'launch with the approved text sources');
  assert.deepEqual(urlCall, { kind: 'url', target: expectedUrl, args: [], cwd: null });
  assert.deepEqual(await records(inputReads), oneSnapshot, 'confirmation uses the approved source snapshot');
  await noRuns(3);
  await dismiss();
  console.log('PASS EXEC private sources stay unread before review, encode Unicode, and remain fixed during confirmation');

  const discovered = path.join(fixture.scriptFolder, 'watched.mjs');
  const readCatalog = async () => (await invoke(launcher, 'get_catalog')).actions
    .find((action) => action.id.custom === 'watched-script');
  const metadata = (title) => `// @order.id watched-script\n// @order.title ${title}\n// @order.args ["{clipboard}"]\n`;
  await writeFile(discovered, metadata('New script'));
  await until(async () => (await readCatalog())?.title === 'New script', 'new script in the watched folder');
  const definition = (await readCatalog()).command;
  assert.equal(definition.requiresReview, true);
  assert.equal(definition.needsClipboard, true);
  await writeFile(discovered, metadata('Revised script'));
  await until(async () => (await readCatalog())?.title === 'Revised script', 'changed header in the watched folder');
  await rm(discovered);
  await until(async () => !await readCatalog(), 'removed script in the watched folder');
  assert.deepEqual(await records(inputReads), oneSnapshot, 'discovering and refreshing headers leaves text sources unread');
  await noRuns(3);
  console.log('PASS EXEC watched script metadata updates the catalog without reading private text or starting a process');
  console.log('PASS EXEC keyboard and pointer paths, exact reviews, cancellation, output and staged file lifetime, stale reviews, ACL, and Settings draft recovery');
}

async function checkExecSettings({ launcher, driver, openLauncher, connectSettings, fixture, noRuns }) {
  const navigation = '[data-section="commands"]';
  const newCommand = '#settings-new-command';
  const create = '#settings-new-app';
  const title = '#settings-command-title';
  const enable = '#settings-command-enabled';
  const kind = '#settings-command-kind';
  const save = '#settings-save';
  const editTab = '#settings-command-tab-edit';
  const previewTab = '#settings-command-tab-preview';
  const preview = '#settings-command-preview-button';
  const result = '#settings-command-preview-result';
  const test = '#settings-command-test';
  const remove = '#settings-command-delete';
  const confirmDelete = '#settings-confirm-delete';
  const openTest = `${pendingTest} button`;
  const savedDraft = '[aria-label="Saved drafts"] button';
  const saved = (page) => until(() => text(page, '#settings-status').then((s) => s === 'Settings saved.'), 'saved command');
  const catalog = () => invoke(launcher, 'get_catalog');
  const hasAction = async (id) => (await catalog()).actions.some((action) => action.id.custom === id);

  const settings = await connectSettings();
  try {
    await click(settings, navigation);
    await click(settings, newCommand);
    await click(settings, create);
    assert.equal(await settings.evaluate(`${query(enable)}.checked`), false, 'New apps start disabled');
    assert.match(await text(settings, '#settings-command-enabled-hint'), /enable and apply/i);
    await enter(settings, title, 'Mouse registered app', true);
    await enter(settings, '#settings-command-executable', fixture.app, true);
    await click(settings, '#settings-command-confirm');
    await click(settings, enable);
    await click(settings, save);
    await saved(settings);
    await until(() => hasAction('app'), 'mouse registration in the catalog');
    assert.ok((await catalog()).actions.find((action) => action.id.custom === 'app').command.requiresReview,
      'Always-confirm applies to the registered launch');
    await click(settings, previewTab);
    await click(settings, preview);
    await waitFor(settings, result);
    assert.match(await text(settings, result), /record\.exe/i);
    await openLauncher();
    await click(launcher, composer);
    await insert(launcher, 'Keep this pointer draft');
    await click(settings, test);
    await waitFor(launcher, pendingTest);
    assert.equal(await value(launcher, composer), 'Keep this pointer draft');
    await click(launcher, openTest, 'Review test draft');
    await click(launcher, '.footer-actions .primary');
    await waitFor(launcher, review);
    await click(launcher, `${review} button`, 'Cancel');
    await click(launcher, savedDraft, 'Restore Previous draft');
    assert.equal(await value(launcher, composer), 'Keep this pointer draft');
    await noRuns(2);

    await driver('tray-settings');
    await click(settings, editTab);
    await click(settings, enable);
    await click(settings, save);
    await saved(settings);
    await until(async () => !await hasAction('app'), 'disabled app removed from the catalog');
    await click(settings, remove);
    await click(settings, confirmDelete);
    await click(settings, save);
    await saved(settings);
    assert.doesNotMatch(await readFile(fixture.config, 'utf8'), /\[commands\.app\b/);

    await activate(settings, newCommand);
    await activate(settings, create);
    await enter(settings, title, 'Keyboard registered link');
    await tabTo(settings, kind);
    await press(settings, 'End');
    assert.equal(await value(settings, kind), 'url');
    await enter(settings, '#settings-command-url', 'https://fixture.invalid/keyboard/{text}');
    await activate(settings, '#settings-command-add-field');
    assert.equal(await value(settings, '#settings-command-field-name-0'), 'text');
    await tabTo(settings, enable);
    await press(settings, ' ');
    assert.equal(await settings.evaluate(`${query(enable)}.checked`), true, 'Keyboard can enable the new command');
    await activate(settings, save);
    await saved(settings);
    await until(() => hasAction('app'), 'keyboard registration in the catalog');
    await tabTo(settings, editTab);
    await press(settings, 'ArrowRight');
    await enter(settings, '#settings-command-sample-0', '雪 + ?');
    await activate(settings, preview);
    await until(() => text(settings, result).then((s) => s?.includes('https://fixture.invalid/keyboard/%E9%9B%AA%20%2B%20%3F')), 'keyboard preview encoded URL');
    await openLauncher();
    await press(launcher, 'a', ctrl);
    await insert(launcher, 'Keep this keyboard draft');
    await driver('tray-settings');
    await activate(settings, test);
    await waitFor(launcher, pendingTest);
    assert.equal(await value(launcher, composer), 'Keep this keyboard draft');
    await activate(launcher, openTest, 'Review test draft');
    assert.equal(await value(launcher, `${fields} [name="text"]`), '雪 + ?');
    await press(launcher, 'Enter');
    await waitFor(launcher, review);
    await press(launcher, 'Escape');
    await activate(launcher, savedDraft, 'Restore Previous draft');
    assert.equal(await value(launcher, composer), 'Keep this keyboard draft');
    await activate(launcher, savedDraft, 'Restore Mouse registered app test');
    await waitFor(launcher, '.execution-composer');
    assert.equal(await text(launcher, '.execution-composer .pill'), 'Mouse registered app');
    assert.ok(await launcher.evaluate(`(${query('.footer-actions .primary')}).disabled`), 'old test cannot launch using a reused action ID');
    await press(launcher, 'Enter');
    assert.equal(await launcher.evaluate(`!!(${query(review)})`), false);
    await activate(launcher, savedDraft, 'Restore Previous draft');
    assert.equal(await value(launcher, composer), 'Keep this keyboard draft');
    await noRuns(2);

    await driver('tray-settings');
    await tabTo(settings, previewTab);
    await press(settings, 'ArrowLeft');
    await tabTo(settings, enable);
    await press(settings, ' ');
    assert.equal(await settings.evaluate(`${query(enable)}.checked`), false, 'Keyboard can disable the saved command');
    await activate(settings, save);
    await saved(settings);
    await until(async () => !await hasAction('app'), 'disabled link removed from the catalog');
    await activate(settings, remove);
    await activate(settings, confirmDelete);
    await activate(settings, save);
    await saved(settings);
    assert.doesNotMatch(await readFile(fixture.config, 'utf8'), /\[commands\.app\b/);
    await activate(settings, '#settings-close');
  } finally {
    settings.close();
  }
}
