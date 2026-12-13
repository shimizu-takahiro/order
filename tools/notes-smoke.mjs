import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';
import { openConversationList, chooseConversation, replyReady, snapshot } from './conversation-fixture.mjs';

export async function checkNotes({ notes, roaming, launcher, popup, openLauncher, driver, insert, key, hidden, field }) {
  const readNote = (offset = 0) => readFile(notes.file(offset), 'utf8').catch((error) => {
    if (error.code === 'ENOENT') return '';
    throw error;
  });
  const clear = () => key('Backspace', 2 | 8);
  const chooseNote = async (text = '') => {
    await insert('note ' + text);
    await until(() => launcher.evaluate('document.querySelector(".pill.action-pill--note")?.textContent.trim() === "Note"'),
      'selected NOTE action');
  };
  const commentField = 'textarea[aria-label="Completion comment"]';
  const preview = (text) => launcher.evaluate(
    `document.querySelector('.note-review')?.textContent.includes(${JSON.stringify(text)})`,
  );
  const command = async (title) => {
    await key('k', 2);
    await insert(title.replace(/…$/, ''));
    await until(() => launcher.evaluate(`(() => {
      const row = document.querySelector('[role=option][aria-selected=true]');
      return row && !row.disabled && row.querySelector('.row-title')?.textContent === ${JSON.stringify(title)};
    })()`), title);
    await key('Enter');
  };
  const startComment = async (filter) => {
    await openLauncher();
    await insert('done ' + filter);
    await until(() => launcher.evaluate(`document.querySelector('.row.task[aria-selected=true]:not(:disabled)')
      ?.querySelector('.task-text')?.textContent === ${JSON.stringify(filter)}`), 'selected task ' + filter);
    await command('Complete with comment…');
    await until(() => launcher.evaluate(`document.activeElement.matches(${JSON.stringify(commentField)})`),
      'comment focus');
    assert.equal(await field(), filter);
  };
  const drop = (items) => launcher.evaluate(`(() => {
    const data = new DataTransfer();
    ${items}
    window.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true }));
  })()`);
  const chipCount = (count) => until(() => launcher.evaluate(
    `document.querySelectorAll('.chip').length === ${count}`), count + ' NOTE chips');
  async function capture(accept, count) {
    await launcher.evaluate('document.querySelector("textarea").setSelectionRange(2, 5)');
    await key('s', 2 | 8);
    await until(() => driver('capture-ready').catch(() => false), 'private capture overlay');
    const bounds = await driver('bounds');
    assert.ok(bounds.cloaked && !bounds.popup);
    await driver(accept ? 'capture-accept' : 'capture-cancel');
    await until(() => driver('bounds').then((bounds) => !bounds.cloaked), 'return from capture');
    await chipCount(count);
    await until(() => launcher.evaluate(`document.activeElement === document.querySelector('textarea') &&
      document.activeElement.selectionStart === 2 && document.activeElement.selectionEnd === 5 &&
      !!document.querySelector('footer .primary:not(:disabled)')`), 'restored NOTE caret');
  }

  const image = (await readFile(new URL('./fixtures/red.b64', import.meta.url), 'utf8')).trim();
  const assets = path.join(notes.vault, '_assets');
  await writeFile(path.join(notes.vault, '.obsidian', 'app.json'),
    JSON.stringify({ attachmentFolderPath: '_assets', newLinkFormat: 'shortest' }));
  await openLauncher();
  await chooseNote('**Research notes**');
  await key('Enter', 8);
  await insert('Captured with Markdown and attachments.');
  await drop(`data.items.add(new File([Uint8Array.from(atob(${JSON.stringify(image)}), c => c.charCodeAt(0))],
    'red.png', { type: 'image/png' }));
    data.items.add(new File(['fixture document'], 'report.txt', { type: 'text/plain' }));`);
  await chipCount(2);
  await capture(false, 2);
  assert.equal(await field(), '**Research notes**\nCaptured with Markdown and attachments.');
  await capture(true, 3);
  assert.equal(await field(), '**Research notes**\nCaptured with Markdown and attachments.');
  const capturedName = await launcher.evaluate('Array.from(document.querySelectorAll(".chip")).at(-1).title');
  assert.match(capturedName, /\.png$/i);
  await key('Enter', 2);
  await hidden();
  const opened = path.join(roaming, 'native-launches.jsonl');
  const operation = await until(async () => JSON.parse((await readFile(opened, 'utf8')).trim()), 'recorded Obsidian handoff');
  assert.equal(operation.kind, 'note');
  const today = await readNote();
  assert.ok(today.includes('## Captured'));
  assert.match(today, new RegExp(notes.day() + ' \\d{2}:\\d{2}'));
  assert.match(today, /\*\*Research notes\*\*\r?\nCaptured with Markdown and attachments\./);
  assert.match(today, /!\[\[[^\n]*red\.png\]\]/);
  assert.match(today, /\[\[[^\n]*report\.txt\]\]/);
  assert.ok(today.includes('![[' + capturedName + ']]'));
  assert.deepEqual(await readFile(path.join(assets, 'red.png')), Buffer.from(image, 'base64'));
  assert.equal(await readFile(path.join(assets, 'report.txt'), 'utf8'), 'fixture document');
  const captured = await readFile(path.join(assets, capturedName));
  assert.equal(captured.readUInt32BE(16), 9);
  assert.equal(captured.readUInt32BE(20), 9);

  const clipboardName = 'clipboard fixture.txt';
  const clipboardContent = 'Private native clipboard fixture';
  await writeFile(path.join(path.dirname(roaming), clipboardName), clipboardContent);
  await writeFile(path.join(roaming, 'clipboard.json'), JSON.stringify([clipboardName]));
  await openLauncher();
  await chooseNote();
  await launcher.evaluate(`document.querySelector('textarea').dispatchEvent(new ClipboardEvent('paste', {
    bubbles: true, cancelable: true, clipboardData: new DataTransfer(),
  }))`);
  await chipCount(1);
  assert.equal(await launcher.evaluate('document.querySelector(".chip").title'), clipboardName);
  assert.equal(await field(), '');
  await key('Enter');
  await hidden();
  await until(async () => (await readNote()).includes('[[' + clipboardName + ']]'), 'saved attachment-only NOTE');
  assert.equal(await readFile(path.join(assets, clipboardName), 'utf8'), clipboardContent);

  await startComment('previous 1');
  await insert('Sent separately');
  await key('Enter', 8);
  await insert('Second line');
  await key('Enter');
  await hidden();
  const completed = await until(async () => (await readNote(1)).includes('Second line') && await readNote(1),
    'saved completion comment');
  assert.match(completed, /- \[x\] previous 1/);
  assert.match(completed, /    > Sent separately\r?\n    > Second line/);
  assert.equal(completed.match(/previous 1/g).length, 1);

  await startComment('previous 7');
  await insert('Hold this comment');
  const changed = (await readNote(7)).replace('previous 7', 'changed externally');
  await writeFile(notes.file(7), changed);
  await until(() => launcher.evaluate(`document.querySelector('.completion-comment [role=status]')?.textContent
    .includes('must be selected') && !Array.from(document.querySelectorAll('.row.task .task-text'))
      .some(row => row.textContent === 'previous 7')`), 'stale completion selection');
  await key('Enter');
  assert.equal(await readNote(7), changed);
  assert.equal(await launcher.evaluate(`document.querySelector(${JSON.stringify(commentField)}).value`), 'Hold this comment');
  await clear();
  await until(() => launcher.evaluate(`document.activeElement === document.querySelector('.composer textarea') &&
    !document.querySelector('.completion-comment') && !document.querySelector('.pill')`), 'composer focus after clearing comment');
  assert.equal(await field(), '');

  const linkOnly = 'https://example.test/link-only';
  const previewUrl = 'https://example.test/article';
  const source = 'https://example.test/final';
  const excerpt = 'A reviewed paragraph\n![[untrusted]]';
  // Tauri defines invoke as immutable. Stub only this page's successful preview IPC response.
  await launcher.evaluate(`(() => {
    const fetchOriginal = window.fetch;
    const route = window.__TAURI_INTERNALS__.convertFileSrc('preview_page', 'ipc');
    window.noteFixture = { previews: [], reset() { window.fetch = fetchOriginal; } };
    window.fetch = (url, options) => {
      if (url === route) {
        const input = JSON.parse(options.body).url;
        noteFixture.previews.push(input);
        if (input === ${JSON.stringify(previewUrl)}) {
          return Promise.resolve(new Response(${JSON.stringify(JSON.stringify({ source, text: excerpt }))}, {
            headers: {'Content-Type': 'application/json', 'Tauri-Response': 'ok'},
          }));
        }
      }
      return fetchOriginal(url, options);
    };
  })()`);
  await chooseNote();
  await drop(`data.setData('text/uri-list', ${JSON.stringify(linkOnly)});`);
  await until(async () => await field() === linkOnly, 'dropped source URL');
  await key('Enter');
  await hidden();
  await until(async () => (await readNote()).includes(linkOnly), 'saved link-only NOTE');
  assert.deepEqual(await launcher.evaluate('noteFixture.previews'), []);

  await openLauncher();
  await chooseNote(previewUrl);
  await command('Include page text…');
  await until(() => preview('A reviewed paragraph'), 'plain text preview');
  assert.equal(await launcher.evaluate('document.querySelector(".note-review pre").textContent'), excerpt);
  assert.ok(!(await readNote()).includes(previewUrl));
  await command('Include excerpt');
  assert.equal(await field(), `${previewUrl}\n\nPage source: <${source}>\n\n> A reviewed paragraph\n> \\!\\[\\[untrusted\\]\\]`);
  await insert('\n\nEdited after review');
  await key('Enter');
  await hidden();
  await until(async () => (await readNote()).includes('Edited after review'), 'saved editable excerpt');
  assert.deepEqual(await launcher.evaluate('noteFixture.previews'), [previewUrl]);

  const blocked = 'https://127.0.0.1/blocked';
  await openLauncher();
  await chooseNote(blocked);
  await command('Include page text…');
  await until(() => preview('Could not include page text'), 'private address rejected');
  await command('Keep link only');
  assert.equal(await field(), blocked);
  await key('Enter');
  await hidden();
  await until(async () => (await readNote()).includes(blocked), 'saved original link after preview rejection');
  await launcher.evaluate('noteFixture.reset()');

  const question = 'Captured answer from the local scripted peer';
  await openLauncher();
  await insert('ask ' + question);
  await until(() => launcher.evaluate('!!document.querySelector(".pill.action-pill--ask")'), 'selected ASK action');
  await key('Enter');
  await hidden();
  await until(() => popup.evaluate(`document.querySelector('article[data-status="complete"] .answer')
    ?.textContent.includes(${JSON.stringify(question)})`), 'local scripted answer');
  assert.ok(!(await readNote()).includes(question));
  const { thread } = await snapshot(popup);
  await openLauncher();
  await openConversationList(launcher, key, insert, false);
  await chooseConversation(launcher, thread.id);
  await replyReady(launcher, thread.id);
  await key('s', 2);
  await until(() => launcher.evaluate('document.querySelector(".conversation-feedback")?.textContent.includes("Captured")'),
    'answer save confirmation');
  const written = await readNote();
  assert.match(written, new RegExp('## Captured[\\s\\S]*\\*\\*First chunk\\*\\* ' + question));
  console.log('PASS NOTE Markdown, file paste, native crop, DONE comments, stale tasks, page review and saved answer');
}
