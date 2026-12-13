import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';
import { openConversationList, replyReady } from './conversation-fixture.mjs';

const ctrl = 2;
const shift = 8;
const launcherText = '.launcher-content:not(.concealed) .composer textarea';
const actionRows = '#results .row .row-title';
const chip = '.launcher-content .chip';

async function click(page, selector, label) {
  const point = await until(() => page.evaluate(`(async () => {
    const target = () => [...document.querySelectorAll(${JSON.stringify(selector)})].find((el) =>
      el.getClientRects().length && !el.closest('button:disabled') &&
      (${label === undefined} || [el.textContent.trim(), el.firstChild?.textContent.trim(),
        el.getAttribute('aria-label')].includes(${JSON.stringify(label)})));
    const match = target();
    if (!match) return false;
    match.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    const sample = () => new Promise((resolve) => requestAnimationFrame(() => {
      if (target() !== match) return resolve(null);
      const { x, y, width, height } = match.getBoundingClientRect();
      const point = { x: x + width / 2, y: y + height / 2 };
      resolve(match.contains(document.elementFromPoint(point.x, point.y))
        ? { point, geometry: [x, y, width, height, innerWidth, innerHeight] } : null);
    }));
    const first = await sample();
    const second = await sample();
    return first && second && second.geometry.every((value, index) => value === first.geometry[index]) && second.point;
  })()`), 'click target ' + (label ?? selector));
  await page.call('Input.dispatchMouseEvent', { ...point, type: 'mouseMoved' });
  await page.call('Input.dispatchMouseEvent', { ...point, type: 'mousePressed', button: 'left', buttons: 1, clickCount: 1 });
  await page.call('Input.dispatchMouseEvent', { ...point, type: 'mouseReleased', button: 'left', buttons: 0, clickCount: 1 });
}

async function press(page, key, windowsVirtualKeyCode, modifiers = 0) {
  const args = { key, modifiers, windowsVirtualKeyCode, nativeVirtualKeyCode: windowsVirtualKeyCode };
  const text = !modifiers ? key === 'Enter' ? '\r' : key === ' ' ? ' ' : '' : '';
  await page.call('Input.dispatchKeyEvent', { ...args, type: 'keyDown', ...(text && { text, unmodifiedText: text }) });
  await page.call('Input.dispatchKeyEvent', { ...args, type: 'keyUp' });
}

async function tabTo(page, selector, label) {
  const matches = `document.activeElement?.matches(${JSON.stringify(selector)}) &&
    (${label === undefined} || document.activeElement.textContent.trim() === ${JSON.stringify(label)})`;
  for (let i = 0; i < 18; i++) {
    if (await page.evaluate(matches)) return;
    await press(page, 'Tab', 9);
  }
  assert.fail('Tab could not reach ' + (label ?? selector));
}

export async function checkAccess({ root, notes, roaming, workspace, launcher, popup, driver, openLauncher, insert, key, hidden, field }) {
  const alphaFile = 'parity alpha.md';
  const betaFile = 'parity beta.md';
  const filename = 'attachment parity.txt';
  const clipboardFile = path.join(roaming, 'clipboard.json');
  await Promise.all([
    writeFile(path.join(workspace, alphaFile), '# Alpha'),
    writeFile(path.join(workspace, betaFile), '# Beta'),
    writeFile(path.join(root, filename), 'isolated attachment content'),
    writeFile(clipboardFile, '[]'),
  ]);
  for (const page of [launcher, popup]) {
    // Use a private page stub instead of accessing the Windows clipboard.
    await page.evaluate(`(() => {
      window.fixtureCopies = [];
      Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
        readText: async () => 'pasted text',
        writeText: async (text) => fixtureCopies.push(text),
      }});
    })()`);
  }

  const command = (label) => click(launcher, actionRows, label);
  const actions = () => click(launcher, '.footer-actions button[aria-expanded]');
  const clear = () => key('Backspace', ctrl | shift);
  const copying = (page, index, marker) => until(() => page.evaluate(
    `fixtureCopies[${index}]?.includes(${JSON.stringify(marker)})`), 'copied ' + marker);
  const attach = (selector = chip) => until(() => launcher.evaluate(
    `document.querySelector(${JSON.stringify(selector)})?.title === ${JSON.stringify(filename)}`), 'pasted file');

  await openLauncher();
  await click(launcher, launcherText);
  await insert('find parity');
  await until(() => launcher.evaluate('document.querySelectorAll(".result-entry.has-actions").length === 2'), 'search rows');
  const targets = await launcher.evaluate('[...document.querySelectorAll(".result-entry.has-actions .row-title")].map(el => el.textContent)');
  assert.equal(targets.length, 2);
  assert.ok(targets.every((target) => [alphaFile, betaFile].includes(target)));

  await click(launcher, '.result-entry.has-actions .row-actions', 'Actions for ' + targets[1]);
  await command('Copy location');
  await copying(launcher, 0, targets[1]);
  assert.equal(await field(), 'parity');
  await key('ArrowUp');
  await key('k', ctrl);
  await insert('Copy location');
  await key('Enter');
  await copying(launcher, 1, targets[0]);
  assert.equal(await field(), 'parity');
  await clear();

  await insert('done ');
  await until(() => launcher.evaluate('document.querySelectorAll(".result-entry.has-actions .task:enabled").length >= 2'), 'task rows');
  const taskBefore = await readFile(notes.file(7), 'utf8');
  await click(launcher, '.result-entry.has-actions .row-actions', 'Actions for previous 7');
  await command('Complete with comment…');
  await until(() => launcher.evaluate('document.querySelector(".completion-task")?.textContent === "previous 7"'), 'selected task comment');
  assert.equal(await readFile(notes.file(7), 'utf8'), taskBefore);
  await insert('parity review');
  await click(launcher, '.completion-comment button', 'Complete and open note');
  await hidden();
  await until(async () => (await readFile(notes.file(7), 'utf8')).includes('parity review'), 'task completion');
  assert.match(await readFile(notes.file(7), 'utf8'), /\[x\] previous 7/);

  await openLauncher();
  await command('Todo');
  await insert('draft');
  await actions();
  await command('Paste from clipboard');
  await until(async () => (await field()) === 'draftpasted text', 'explicit text paste');
  await writeFile(clipboardFile, JSON.stringify([filename]));
  await actions();
  await command('Paste from clipboard');
  await attach();
  await click(launcher, chip);
  await until(() => launcher.evaluate('document.querySelector(".attachment-preview pre")?.textContent === "isolated attachment content"'), 'file preview');
  await click(launcher, '.attachment-preview .close');
  await click(launcher, '.launcher-content .chip-remove', 'Remove ' + filename);
  await until(() => launcher.evaluate('!document.querySelector(".launcher-content .chip")'), 'mouse removes chip');

  await actions();
  await command('Capture screen area');
  await until(() => driver('capture-ready').catch(() => false), 'private synthetic capture overlay');
  await driver('capture-accept');
  await until(() => launcher.evaluate('document.querySelector(".launcher-content .chip")?.title.endsWith(".png")'), 'synthetic screen capture');
  assert.equal(await field(), 'draftpasted text');
  await press(launcher, 'Tab', 9, shift);
  await until(() => launcher.evaluate('document.activeElement.classList.contains("chip")'), 'keyboard chip shortcut');
  await press(launcher, ' ', 32);
  await until(() => launcher.evaluate('!!document.querySelector(".attachment-preview img")'), 'keyboard attachment preview');
  await press(launcher, 'Escape', 27);
  await tabTo(launcher, '.footer-actions button[aria-expanded]');
  await press(launcher, 'Enter', 13);
  await until(() => launcher.evaluate('document.activeElement.getAttribute("aria-label") === "Commands"'), 'keyboard actions after chips');
  await key('Escape');
  await clear();
  await click(launcher, 'button[aria-label="Hide launcher"]');
  await hidden();

  await openLauncher();
  await command('Ask');
  await insert('Access check');
  await click(launcher, '.footer-actions .primary');
  await hidden();
  await until(() => popup.evaluate('document.querySelector(".answer")?.textContent.includes("Access check")'), 'scripted answer');
  assert.equal((await driver('bounds')).fgPopup, false, 'automatic output leaves focus alone');

  await openLauncher();
  await openConversationList(launcher, key, insert, false);
  await key('Enter');
  await replyReady(launcher);
  await insert('reply remains a draft');
  await tabTo(launcher, '.conversation-actions button', 'Read transcript');
  await press(launcher, 'Enter', 13);
  await until(() => popup.evaluate('document.activeElement.matches(".transcript")'), 'explicit keyboard transcript focus');
  const popupForeground = (await driver('bounds')).fgPopup;
  await press(popup, 'a', 65, ctrl);
  await until(() => popup.evaluate('window.getSelection().toString().includes("Access check")'), 'keyboard transcript selection');
  await click(popup, '.chat-state button', 'Copy');
  await copying(popup, 0, 'Access check');
  await tabTo(popup, '.popup-open-input button', 'Reply here');
  await press(popup, 'Enter', 13);
  await replyReady(popup);
  await popup.call('Input.insertText', { text: 'Popup keyboard reply' });
  await press(popup, 'Enter', 13);
  await until(() => popup.evaluate('document.querySelector("article:last-child .answer")?.textContent.includes("Popup keyboard reply")'), 'popup keyboard reply sent');
  await tabTo(popup, '.chat-state button', 'Return to bar');
  await press(popup, 'Enter', 13);
  await replyReady(launcher);
  assert.equal(await launcher.evaluate('document.querySelector("[aria-label=Reply]").value'), 'reply remains a draft');
  await click(launcher, '.reply-tools summary');
  await click(launcher, '.reply-tools button', 'Insert line break');
  await until(() => launcher.evaluate('document.querySelector("[aria-label=Reply]").value === "reply remains a draft\\n"'), 'pointer line break');
  console.log('PASS isolated keyboard and pointer launcher, clipboard and capture fixture, popup transcript and return' +
    (popupForeground ? ' (native popup foreground)' : ' (private desktop WebView focus)'));
}
