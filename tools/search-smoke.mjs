import assert from 'node:assert/strict';
import { readFile, realpath, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';

const eventName = 'order-search-batch';
const files = '[role=listbox][aria-label="Workspace files"]';
const matches = '[role=listbox][aria-label="Workspace text matches"]';
const windowsPath = (value) => path.win32.normalize(value)
  .replace(/^[a-z]:/, (drive) => drive.toUpperCase());

export async function checkSearch({
  roaming, workspace, alternate, executable, launcher, popup, openLauncher, insert, key, hidden, field,
}) {
  const document = path.join(workspace, '概要 report.md');
  const invoice = path.join(workspace, 'invoice.rs');
  const tax = path.join(alternate, 'tax report.md');
  const unsafe = 'link fixture.url';
  await Promise.all([
    writeFile(document, '# Search fixture'),
    writeFile(invoice, 'first line\ninvoice 注文[.*]\n'),
    writeFile(tax, 'first line\ntax match\n'),
    writeFile(path.join(workspace, unsafe), 'Unsupported shell document'),
    ...[1, 2, 3].map((n) => writeFile(path.join(alternate, `partial ${n}.md`), 'fixture')),
  ]);
  const invoke = (command, args) => launcher.evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`,
  );
  const rejection = (selection, page = launcher) => page.evaluate(
    `window.__TAURI_INTERNALS__.invoke('activate_search_result',
      {request: ${JSON.stringify(selection)}}).then(() => '', String)`,
  );
  const selection = ({ epoch, generation, workspaceRevision, rows }, verb) =>
    ({ epoch, generation, workspaceRevision, rowId: rows[0].id, verb });
  const batchFor = (name, revision = null) => until(() => launcher.evaluate(
    `searchFixture.events.findLast(({payload}) =>
      payload.rows.some(row => row.path === ${JSON.stringify(name)}) &&
      (${JSON.stringify(revision)} === null ||
       payload.workspaceRevision === ${JSON.stringify(revision)}))?.payload`,
  ), 'recorded search batch for ' + name);
  const option = (list, title) => until(() => launcher.evaluate(
    `Array.from(document.querySelectorAll(${JSON.stringify(list + ' button.row')}))
      .some(row => row.querySelector('.row-title')?.textContent === ${JSON.stringify(title)})`,
  ), 'visible result ' + title);
  const expected = [];
  async function operations() {
    try {
      return (await readFile(path.join(roaming, 'native-launches.jsonl'), 'utf8'))
        .trim().split('\n').map((line) => {
          const operation = JSON.parse(line);
          operation.target = windowsPath(operation.target);
          if (operation.executable) operation.executable = windowsPath(operation.executable);
          return operation;
        });
    } catch (error) {
      if (error.code === 'ENOENT') return [];
      throw error;
    }
  }
  async function recorded(entry) {
    expected.push(entry);
    await until(async () => (await operations()).length >= expected.length, 'recorded ' + entry.kind);
    assert.deepEqual(await operations(), expected);
  }
  const clear = () => key('Backspace', 2 | 8);
  async function rowAction(label) {
    await key('k', 2);
    await until(() => launcher.evaluate(`(() => {
      const button = Array.from(document.querySelectorAll('button.row'))
        .find(row => row.querySelector('.row-title')?.textContent === ${JSON.stringify(label)});
      if (!button || button.disabled) return false;
      button.click();
      return true;
    })()`), 'search action ' + label);
  }

  // Intercept only the private fixture's search listener to exercise delayed delivery.
  await until(() => launcher.evaluate(`Object.getOwnPropertyNames(
    window.__internal_unstable_listeners_object_id__?.[${JSON.stringify(eventName)}] ?? {}).length`),
  'search list listener');
  await launcher.evaluate(`(() => {
    const listeners = window.__internal_unstable_listeners_object_id__[${JSON.stringify(eventName)}];
    const listener = listeners[Object.getOwnPropertyNames(listeners)[0]];
    const original = listener.handlerId;
    window.searchFixture = {
      events: [], pending: [], copies: [], hold: false,
      deliver(event) { window.__TAURI_INTERNALS__.runCallback(original, event); },
    };
    listener.handlerId = window.__TAURI_INTERNALS__.transformCallback((event) => {
      searchFixture.events.push(event);
      if (searchFixture.hold) searchFixture.pending.push(event);
      else searchFixture.deliver(event);
    });
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: async (text) => searchFixture.copies.push(text) },
    });
  })()`);

  await openLauncher();
  await insert('find 概要');
  await option(files, path.basename(document));
  const findBatch = await batchFor(path.basename(document));
  assert.match(await rejection(selection(findBatch, 'open'), popup), /not allowed|permission|launcher/i);
  assert.match(await rejection({ ...selection(findBatch, 'open'), rowId: 'unpublished' }),
    /no longer selectable/);
  assert.deepEqual(await operations(), []);
  await key('Enter');
  await hidden();
  await recorded({ kind: 'document', target: windowsPath(await realpath(document)) });
  await openLauncher();
  assert.match(await rejection(selection(findBatch, 'open')), /no longer selectable/);
  await clear();

  await insert('find link fixture');
  await option(files, unsafe);
  const unsafeBatch = await batchFor(unsafe);
  assert.match(await rejection(selection(unsafeBatch, 'open')), /no longer selectable/);
  await clear();
  await insert('grep 注文[.*]');
  await option(matches, 'invoice.rs:2');
  const oldMatch = await batchFor('invoice.rs');
  assert.match(await rejection(selection(unsafeBatch, 'reveal')), /no longer selectable/);
  await key('Enter');
  await hidden();
  await recorded({
    kind: 'code-file', executable: windowsPath(executable),
    target: windowsPath(await realpath(invoice)), line: 2,
  });

  await openLauncher();
  await clear();
  await insert('grep invoice');
  await option(matches, 'invoice.rs:2');
  const old = await until(() => launcher.evaluate(`searchFixture.events.findLast(({payload}) =>
    payload.rows[0]?.path === 'invoice.rs' && payload.epoch > ${oldMatch.epoch})`), 'new invoice query');
  await launcher.evaluate('searchFixture.hold = true');
  await invoke('select_workspace', { name: 'search-alternate', epoch: old.payload.epoch,
    workspaceRevision: old.payload.workspaceRevision });
  await until(() => launcher.evaluate(
    'document.querySelector(".workspace-label")?.textContent.includes("search-alternate")',
  ), 'alternate workspace selected');
  const { workspaceRevision } = await invoke('get_catalog', {});
  await launcher.evaluate('document.querySelector("textarea").select()');
  await insert('tax');
  const fresh = await batchFor('tax report.md', workspaceRevision);
  await launcher.evaluate(`searchFixture.deliver(${JSON.stringify(old)})`);
  await key('Enter');
  assert.deepEqual(await operations(), expected, 'Enter before the current row was rendered');
  assert.deepEqual(await launcher.evaluate(`Array.from(document.querySelectorAll(
    ${JSON.stringify(matches + ' button.row')}), row => row.textContent)`), []);
  assert.match(await rejection(selection(old.payload, 'code')), /no longer selectable/);
  assert.match(await rejection({ ...selection(fresh, 'code'), rowId: old.payload.rows[0].id }),
    /no longer selectable/);
  await launcher.evaluate(`(() => {
    searchFixture.hold = false;
    for (const event of searchFixture.pending.splice(0)) searchFixture.deliver(event);
  })()`);
  await option(matches, 'tax report.md:2');

  const taxTarget = windowsPath(await realpath(tax));
  await rowAction('Copy location');
  const copies = await until(() => launcher.evaluate('searchFixture.copies.length && searchFixture.copies'),
    'stub clipboard');
  assert.deepEqual(copies.map(windowsPath), [taxTarget + ':2']);
  assert.equal(await field(), 'tax');
  await rowAction('Reveal in File Explorer');
  await hidden();
  await recorded({ kind: 'reveal', target: taxTarget });

  await openLauncher();
  await clear();
  await insert('grep tax');
  await option(matches, 'tax report.md:2');
  const beforeEdit = await until(() => launcher.evaluate(`searchFixture.events.findLast(({payload}) =>
    payload.rows[0]?.path === 'tax report.md' && payload.epoch > ${fresh.epoch})?.payload`),
  'match before changing file');
  await writeFile(tax, 'changed line lengths\nremoved match\ntax match\n');
  assert.match(await rejection(selection(beforeEdit, 'code')), /Search result changed/);
  assert.deepEqual(await operations(), expected);
  await launcher.evaluate('document.querySelector("textarea").select()');
  await insert('tax match');
  await option(matches, 'tax report.md:3');
  await rowAction('Attach to chat draft');
  await until(() => launcher.evaluate('document.querySelector(".chip")?.title.includes("tax report.md")'),
    'search attachment chip');
  assert.equal(await field(), 'tax report.md:3\n');
  assert.deepEqual(await operations(), expected);
  await clear();
  await insert('find partial');
  await until(() => launcher.evaluate(
    'document.querySelector(".search-results [role=status]")?.textContent.includes("Partial results · 2 results")',
  ), 'visible truncation');
  assert.equal(await launcher.evaluate(`document.querySelectorAll(${JSON.stringify(files + ' button.row')}).length`), 2);
  console.log('PASS FIND, literal GREP, recording actions, stale scope and line, isolated copy and attach, bounded results');
}
