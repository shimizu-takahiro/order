import assert from 'node:assert/strict';
import { readFile, unlink, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';
import {
  button, chooseConversation, invoke, openConversationList, rejection, replyReady, sendReply, setReply, snapshot,
} from './conversation-fixture.mjs';

export async function checkConversations({ root, notes, roaming, launcher, popup, driver, openLauncher, insert, key, hidden }) {
  const evaluate = (expression) => launcher.evaluate(expression);
  const current = () => snapshot(popup);
  const ordinaryField = '.launcher-content:not(.concealed) .composer textarea';
  const reply = '[aria-label="Reply"]';
  const ctrl = 2;
  const shift = 8;

  async function waitTurn(text, check, label = text) {
    return until(async () => {
      const { thread } = await current();
      const turn = thread?.turns.at(-1);
      return turn?.text === text && check(turn) ? { thread, turn } : false;
    }, label);
  }

  const output = (turn) => [...turn.answer.blocks, turn.answer.tail].join('');
  const complete = (text, marker) => waitTurn(text, (turn) => turn.status === 'complete' && output(turn).includes(marker));

  async function ask(text, check) {
    await openLauncher();
    await insert('chat ' + text);
    await until(() => evaluate('document.querySelector(".pill")?.textContent.trim() === "Ask"'), 'CHAT selected');
    await key('Enter');
    await hidden();
    return waitTurn(text, check);
  }

  const threadScope = () => evaluate(`(() => {
    const { epoch, authority, thread, turn, request } = document.querySelector('.conversation-bar').dataset;
    return { epoch: Number(epoch), authority, id: thread, turn, request };
  })()`);
  const bar = (scope) => invoke(launcher, 'chat_bar_get', { epoch: scope.epoch });

  async function expectRequest(id, request, kind = 'form') {
    return until(async () => {
      const scope = await threadScope();
      const rendered = await evaluate(kind === 'form'
        ? '!!document.querySelector(".elicitation")'
        : '!!document.querySelector(".conversation-approval")');
      return rendered && scope.authority && scope.id === id && scope.request === request ? scope : false;
    }, kind + ' for ' + id);
  }

  async function pick(id, request, inConversation) {
    await openConversationList(launcher, key, insert, inConversation);
    await chooseConversation(launcher, id, request);
    if (!request) await replyReady(launcher, id);
  }

  async function act(label) {
    await until(() => button(launcher, label), 'button ' + label);
  }

  async function pressFocusedButton(label) {
    assert.ok(await evaluate(`document.activeElement instanceof HTMLButtonElement
      && document.activeElement.textContent.trim() === ${JSON.stringify(label)}`), 'focused ' + label);
    const enter = { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 };
    // WebView2 requires the character on keyDown to activate a native button.
    await launcher.call('Input.dispatchKeyEvent', { ...enter, type: 'keyDown', text: '\r', unmodifiedText: '\r' });
    await launcher.call('Input.dispatchKeyEvent', { ...enter, type: 'keyUp' });
  }

  async function setAnswer(label, value) {
    const applied = await evaluate(`(() => {
      const field = [...document.querySelectorAll('.elicitation input:not([type=checkbox]), .elicitation select')]
        .find((control) => [...control.labels].some((label) => label.textContent.trim().startsWith(${JSON.stringify(label)})));
      if (!field) return false;
      if (field instanceof HTMLSelectElement) {
        field.value = [...field.options].find((option) => option.textContent.trim() === ${JSON.stringify(value)}).value;
        field.dispatchEvent(new Event('change', { bubbles: true }));
      } else {
        field.value = ${JSON.stringify(value)};
        field.dispatchEvent(new Event('input', { bubbles: true }));
      }
      field.focus();
      return true;
    })()`);
    assert.ok(applied, 'editable field ' + label);
  }

  async function review(marker) {
    await key('Enter', ctrl);
    await until(() => evaluate(`document.querySelector('.elicitation dl')?.textContent.includes(${JSON.stringify(marker)})`),
      'review of ' + marker);
  }

  async function selectText(selector, start, end, direction) {
    await evaluate(`(() => {
      const field = document.querySelector(${JSON.stringify(selector)});
      field.focus();
      field.setSelectionRange(${start}, ${end}, ${JSON.stringify(direction)});
    })()`);
  }

  const draftState = (selector, container) => evaluate(`(() => {
    const field = document.querySelector(${JSON.stringify(selector)});
    return {
      text: field?.value,
      caret: [field?.selectionStart, field?.selectionEnd, field?.selectionDirection],
      chips: [...document.querySelectorAll(${JSON.stringify(container + ' .chip')})].map((chip) => chip.title),
      focused: field === document.activeElement,
    };
  })()`);
  const ordinaryDraft = () => draftState(ordinaryField, '.launcher-content:not(.concealed)');
  const replyDraft = () => draftState(reply, '.conversation-bar');
  const ordinaryAction = () => evaluate(`(() => {
    const field = document.querySelector(${JSON.stringify(ordinaryField)});
    const panel = field?.closest('.launcher-content');
    const action = panel?.querySelector('footer .primary');
    return {
      label: field?.getAttribute('aria-label'),
      selected: field?.getAttribute('aria-activedescendant'),
      action: panel?.querySelector('.pill')?.textContent.trim(),
      enter: action?.textContent.trim(),
      disabled: action?.disabled,
    };
  })()`);

  function syntheticKey(selector, key, modifiers) {
    return evaluate(`(document.querySelector(${JSON.stringify(selector)}) ?? window).dispatchEvent(
      new KeyboardEvent('keydown', { ...${JSON.stringify(modifiers)}, key: ${JSON.stringify(key)}, bubbles: true, cancelable: true })
    )`);
  }

  async function pasteFile(name, selector, container) {
    await writeFile(path.join(root, name), name);
    await writeFile(path.join(roaming, 'clipboard.json'), JSON.stringify([name]));
    // A synthetic DOM key has no default OS clipboard action. The bar fallback
    // reads from editor_launcher's private, file-backed clipboard adapter.
    await syntheticKey(selector, 'v', { ctrlKey: true });
    await until(() => evaluate(`[...document.querySelectorAll(${JSON.stringify(container + ' .chip')})]
      .some((chip) => chip.title === ${JSON.stringify(name)})`), 'fixture clipboard attachment ' + name);
  }

  const alpha = await ask('Elicitation alpha', (turn) => turn.forms?.length === 1);
  const betaGate = path.join(roaming, 'hold-beta-elicitation');
  await writeFile(betaGate, '');
  const beta = await ask('Elicitation beta', (turn) => turn.status === 'working' && !turn.forms?.length);
  const a = alpha.thread.id;
  const b = beta.thread.id;
  const alphaQuestion = alpha.turn.forms[0].id;
  assert.notEqual(a, b);
  assert.equal((await driver('bounds')).fgPopup, false);
  assert.equal(await popup.evaluate('!!document.querySelector("textarea, input[type=file], .approval button")'), false);

  await openLauncher();
  await insert('ordinary draft preserved');
  await pasteFile('ordinary.txt', ordinaryField, '.launcher-content:not(.concealed)');
  await selectText(ordinaryField, 2, 10, 'backward');
  await until(() => evaluate('document.querySelector(".pending-indicator")?.textContent.trim() === "1 pending request"'), 'alpha alone pending');
  const ordinary = await ordinaryDraft();
  assert.deepEqual(ordinary, { text: 'ordinary draft preserved', caret: [2, 10, 'backward'], chips: ['ordinary.txt'], focused: true });
  const enter = await ordinaryAction();
  assert.ok(enter.enter && !enter.disabled);
  await evaluate(`(() => {
    window.fixtureOrdinaryBlurred = false;
    document.querySelector(${JSON.stringify(ordinaryField)}).addEventListener('blur',
      () => { window.fixtureOrdinaryBlurred = true; }, { once: true });
  })()`);

  await unlink(betaGate);
  const released = await waitTurn('Elicitation beta', (turn) => turn.forms?.length === 1, 'released beta question');
  const betaQuestion = released.turn.forms[0].id;
  assert.notEqual(alphaQuestion, betaQuestion);
  await until(() => evaluate('document.querySelector(".pending-indicator")?.textContent.trim() === "2 pending requests"'), 'beta arrived in launcher');
  assert.equal(await evaluate('window.fixtureOrdinaryBlurred'), false);
  assert.deepEqual(await ordinaryDraft(), ordinary);
  assert.deepEqual(await ordinaryAction(), enter);

  await driver('hotkey Alt+Shift+Space');
  const betaScope = await expectRequest(b, betaQuestion);
  await setAnswer('Details', 'private fixture beta details');
  await key('Escape');
  await until(async () => (await ordinaryDraft()).focused, 'ordinary draft restored after hotkey');
  assert.deepEqual(await ordinaryDraft(), ordinary);

  await pick(a, undefined, false);
  await setReply(launcher, 'alpha reply payload');
  await pasteFile('alpha.txt', reply, '.conversation-bar');
  await selectText(reply, 6, 11, 'forward');
  const alphaDraft = await replyDraft();
  assert.deepEqual(alphaDraft, { text: 'alpha reply payload', caret: [6, 11, 'forward'], chips: ['alpha.txt'], focused: true });
  await key('Enter');
  assert.deepEqual(await replyDraft(), alphaDraft);
  assert.deepEqual(
    (await bar(await threadScope())).threads.filter((thread) => thread.pending.length).map((thread) => thread.id).sort(),
    [a, b].sort(),
  );

  await pick(b, betaQuestion, true);
  const betaActive = await expectRequest(b, betaQuestion);
  assert.equal(await evaluate('document.querySelector(".elicitation input:not([type=checkbox])").value'), 'private fixture beta details');
  const fakeAnswer = { action: 'accept', content: { strategy: 'careful' } };
  await assert.rejects(invoke(launcher, 'chat_elicit', { ...betaActive, request: alphaQuestion, answer: fakeAnswer }));
  await assert.rejects(invoke(launcher, 'chat_elicit', { ...betaActive, id: a, turn: alpha.turn.id, request: alphaQuestion, answer: fakeAnswer }));
  await review('Careful');
  await syntheticKey('.elicitation h3', 'Enter', { ctrlKey: true, repeat: true });
  assert.ok(await evaluate('!!document.querySelector(".elicitation dl")'), 'repeat leaves review open');
  await key('Tab');
  await pressFocusedButton('Edit answers');
  await until(() => evaluate('!!document.querySelector(".elicitation select")'), 'edit reviewed answers');
  await setAnswer('Strategy', 'Quick');
  assert.equal(await evaluate(`(() => {
    const checkbox = [...document.querySelectorAll('.elicitation label')]
      .find((label) => label.textContent.trim() === 'Tests')?.querySelector('input');
    checkbox?.click();
    return checkbox?.checked;
  })()`), true);
  await review('Quick');
  assert.ok(await evaluate('document.querySelector(".elicitation dl")?.textContent.includes("Tests")'));
  await act('Send answers');
  await replyReady(launcher, a);
  assert.deepEqual(await replyDraft(), alphaDraft);
  assert.equal((await bar(await threadScope())).threads.find((thread) => thread.id === a).pending[0].id, alphaQuestion);

  await driver('hotkey Alt+Shift+Space');
  await expectRequest(a, alphaQuestion);
  await review('Careful');
  await act('Send answers');
  await replyReady(launcher, a);
  await complete('Elicitation alpha', 'elicitation alpha: accept careful');
  assert.deepEqual(await replyDraft(), alphaDraft);
  await key('Tab', ctrl);
  await replyReady(launcher, b);
  await complete('Elicitation beta', 'elicitation beta: accept quick');
  assert.deepEqual((await replyDraft()).chips, []);
  assert.equal((await replyDraft()).text, '');
  await assert.rejects(invoke(launcher, 'chat_elicit', { ...betaScope, answer: fakeAnswer }));
  await setReply(launcher, 'discard this beta draft');
  await pasteFile('beta.txt', reply, '.conversation-bar');
  await key('Backspace', ctrl | shift);
  await until(async () => {
    const draft = await replyDraft();
    return draft.focused && !draft.text && !draft.chips.length;
  }, 'clear only the beta draft');
  await key('Tab', ctrl | shift);
  await replyReady(launcher, a);
  assert.deepEqual(await replyDraft(), alphaDraft);
  console.log('PASS concurrent forms, reverse answers, independent drafts, keyboard review and scoped rejection');

  await key('s', ctrl | shift);
  await until(() => driver('capture-ready').catch(() => false), 'private synthetic crop overlay');
  const duringCrop = await driver('bounds');
  assert.ok(duringCrop.cloaked && !duringCrop.popup);
  await driver('capture-accept');
  await until(async () => {
    const draft = await replyDraft();
    return draft.focused && draft.chips.length === 2;
  }, 'crop added to original reply');
  const cropped = await replyDraft();
  assert.equal(cropped.text, alphaDraft.text);
  assert.deepEqual(cropped.caret, alphaDraft.caret);
  assert.equal(cropped.chips[0], 'alpha.txt');
  assert.match(cropped.chips[1], /\.png$/i);
  await sendReply(launcher, key);
  const sent = await complete('alpha reply payload', 'turn 2 / image true file true');
  assert.deepEqual(sent.turn.attachments.map((attachment) => attachment.name), cropped.chips);
  await until(() => popup.evaluate('document.querySelector("article:last-child .answer")?.textContent.includes("alpha reply payload")'),
    'reply rendered in popup');
  const selectable = await popup.evaluate(`(() => {
    const answer = document.querySelector('article:last-child .answer');
    if (!answer?.textContent.includes('alpha reply payload')) return false;
    const selection = window.getSelection();
    const range = document.createRange();
    range.selectNodeContents(answer);
    selection.removeAllRanges();
    selection.addRange(range);
    const copy = new KeyboardEvent('keydown', { key: 'c', ctrlKey: true, bubbles: true, cancelable: true });
    answer.dispatchEvent(copy);
    const preserved = !copy.defaultPrevented && selection.toString().includes('alpha reply payload');
    selection.removeAllRanges();
    return preserved;
  })()`);
  assert.ok(selectable, 'popup allows native selected-text copy');
  const { seq } = await current();
  const stale = await snapshot(popup, { haveSeq: seq - 1, have: [sent.turn.id] });
  assert.match(output(stale.thread.turns.at(-1)), /alpha reply payload/);
  const recent = await snapshot(popup, { haveSeq: seq, have: [sent.turn.id] });
  assert.equal(recent.thread.turns.at(-1).cached, true);
  await evaluate(`Object.defineProperty(navigator, 'clipboard', {
    configurable: true, value: { writeText: async (text) => { window.fixtureCopiedAnswer = text; } },
  })`);
  await selectText(reply, 0, 0, 'none');
  await syntheticKey(reply, 'c', { ctrlKey: true });
  await until(() => evaluate('window.fixtureCopiedAnswer?.includes("alpha reply payload")'), 'copy using in-page clipboard stub');
  await key('s', ctrl);
  await until(async () => (await readFile(notes.file(0), 'utf8')).includes('**First chunk** alpha reply payload'), 'saved answer Markdown');
  console.log('PASS scoped crop, attachment handoff, copy, answer save and snapshot recovery');

  await key('Escape');
  await until(async () => (await ordinaryDraft()).focused, 'ordinary composer before cold conversation entry');
  assert.deepEqual(await ordinaryDraft(), ordinary);
  await key('Escape');
  await hidden();
  await driver('hotkey Alt+Shift+Space');
  await replyReady(launcher, a);

  for (const [text, label, result] of [['Elicitation alpha', 'Decline', 'decline'], ['Elicitation beta', 'Cancel request', 'cancel']]) {
    await setReply(launcher, text);
    await sendReply(launcher, key);
    const waiting = await waitTurn(text, (turn) => turn.forms?.length === 1);
    await driver('hotkey Alt+Shift+Space');
    await expectRequest(a, waiting.turn.forms[0].id);
    await act(label);
    await replyReady(launcher, a);
    await complete(text, ': ' + result);
  }

  async function approval() {
    await setReply(launcher, 'Approval');
    await sendReply(launcher, key);
    return waitTurn('Approval', (turn) => turn.approvals.length === 1);
  }
  const approveAlpha = await approval();
  await pick(b, undefined, true);
  const approveBeta = await approval();
  await syntheticKey(reply, 'a', { altKey: true });
  assert.equal((await current()).thread.turns.at(-1).approvals.length, 1, 'Alt+A leaves a reply unchanged');
  await driver('hotkey Alt+Shift+Space');
  const permission = await expectRequest(b, approveBeta.turn.approvals[0].id, 'permission');
  const decision = { ...permission, option: 'yes-opaque' };
  await assert.rejects(invoke(launcher, 'chat_decide', { ...decision, request: approveAlpha.turn.approvals[0].id }));
  for (const [command, args] of [
    ['chat_decide', decision], ['chat_elicit', { ...permission, answer: fakeAnswer }],
    ['chat_reply', { ...permission, text: 'blocked', attachments: [] }],
    ['chat_stop', permission], ['chat_retry', permission],
  ]) {
    assert.match(await rejection(popup, command, args) ?? 'accepted', /input is no longer active on this surface/i, 'popup rejected launcher grant for ' + command);
  }
  for (const [command, args] of [
    ['save_answer', permission], ['chat_select', { epoch: permission.epoch, id: b }],
    ['attach_clipboard', {}], ['remove_attachments', { ids: [] }], ['start_capture', { epoch: permission.epoch }],
  ]) {
    assert.match(await rejection(popup, command, args) ?? 'accepted', /not allowed|permission.*associated|acl/i, 'popup denied ' + command);
  }
  await act('Deny once');
  await replyReady(launcher, b);
  await complete('Approval', 'no-opaque');
  await assert.rejects(invoke(launcher, 'chat_decide', decision));
  await pick(a, approveAlpha.turn.approvals[0].id, true);
  await expectRequest(a, approveAlpha.turn.approvals[0].id, 'permission');
  await act('Allow once');
  await replyReady(launcher, b);
  await pick(a, undefined, true);
  await complete('Approval', 'yes-opaque');

  const reloadApproval = await approval();
  await driver('hotkey Alt+Shift+Space');
  const oldPermission = await expectRequest(a, reloadApproval.turn.approvals[0].id, 'permission');
  const config = path.join(roaming, 'Order', 'config.toml');
  const original = await readFile(config, 'utf8');
  try {
    const strictlyDenied = original.replace('permission = "ask"', 'permission = "deny-requests"');
    assert.notEqual(strictlyDenied, original, 'fixture policy tightened');
    await writeFile(config, strictlyDenied);
    await invoke(launcher, 'reload_settings');
    await assert.rejects(invoke(launcher, 'chat_decide', { ...oldPermission, option: 'yes-opaque' }));
    const denied = await complete('Approval', 'no-opaque');
    assert.equal(denied.turn.approvals.length, 0);
    assert.ok(denied.turn.decisions.some((item) => item.automatic), 'policy decided the outstanding request');
  } finally {
    await writeFile(config, original);
    await invoke(launcher, 'reload_settings');
  }
  await key('Escape');
  await replyReady(launcher, a);

  await setReply(launcher, 'Elicitation stop');
  await sendReply(launcher, key);
  const stoppable = await waitTurn('Elicitation stop', (turn) => turn.forms?.length === 1);
  await driver('hotkey Alt+Shift+Space');
  const stoppedQuestion = await expectRequest(a, stoppable.turn.forms[0].id);
  await syntheticKey('.elicitation h3', '.', { ctrlKey: true });
  await waitTurn('Elicitation stop', (turn) => turn.status === 'cancelled' && !turn.forms?.length);
  await assert.rejects(invoke(launcher, 'chat_elicit', { ...stoppedQuestion, answer: fakeAnswer }));
  await key('Escape');
  await replyReady(launcher, a);
  await setReply(launcher, 'Hold');
  await sendReply(launcher, key);
  await waitTurn('Hold', (turn) => output(turn).includes('First chunk') && turn.ended === null);
  await pick(b, undefined, true);
  await setReply(launcher, 'Disconnect now');
  await sendReply(launcher, key);
  await waitTurn('Disconnect now', (turn) => turn.status === 'interrupted');
  await pick(a, undefined, true);
  await waitTurn('Hold', (turn) => turn.status === 'interrupted');
  await act('Retry');
  await waitTurn('Hold', (turn) => output(turn).includes('First chunk') && turn.ended === null, 'explicit retry opened a new session');
  await key('.', ctrl);
  await waitTurn('Hold', (turn) => turn.status === 'cancelled');
  await key('Escape');
  await until(async () => (await ordinaryDraft()).focused, 'return to ordinary launcher draft');
  assert.deepEqual(await ordinaryDraft(), ordinary);
  console.log('PASS decline, cancel, scoped approval, policy reload, popup permission boundary, stop and explicit retry');

  function popupButton(selector, label) {
    return until(() => popup.evaluate(`(() => {
      const item = [...document.querySelectorAll(${JSON.stringify(selector)})]
        .find((button) => !button.disabled && button.firstChild?.textContent.trim() === ${JSON.stringify(label)});
      item?.click();
      return !!item;
    })()`), 'popup button ' + label);
  }

  async function popupScope(request) {
    return until(() => popup.evaluate(`(() => {
      const data = document.querySelector('.popup-input')?.dataset;
      return data?.request === ${JSON.stringify(request)} && data.authority &&
        { id: data.thread, turn: data.turn, authority: data.authority, request: data.request };
    })()`), 'popup input for ' + request);
  }

  async function sendFromPopup(text) {
    await replyReady(popup, a);
    await setReply(popup, text);
    await popupButton('.popup-input .conversation-reply .primary', 'Send');
  }

  const passiveSummary = (request) => popup.evaluate(`[
    ...document.querySelectorAll('.transcript [data-pending-request]')
  ].some((card) => card.dataset.pendingRequest === ${JSON.stringify(request)})`);

  async function assertSingleRequest(request, selector) {
    assert.equal(await popup.evaluate(`document.querySelectorAll(${JSON.stringify(selector)}).length`), 1);
    assert.equal(await passiveSummary(request), false, 'the active card replaces its transcript summary');
  }

  await popupButton('.popup-open-input button', 'Reply here');
  await sendFromPopup('Approval');
  const popupApproval = await waitTurn('Approval', (turn) => turn.approvals.length === 1);
  await popupButton('.popup-input button', 'Done');
  await popupButton('.popup-open-input button', 'Respond here');
  const request = popupApproval.turn.approvals[0].id;
  const previousPopup = await popupScope(request);
  await assertSingleRequest(request, '.popup-input .conversation-approval');
  await popupButton('.popup-input button', 'Done');
  await until(() => passiveSummary(request), 'approval summary restored when input closes');
  await popupButton('.popup-open-input button', 'Respond here');
  const activePopup = await popupScope(request);
  assert.notEqual(activePopup.authority, previousPopup.authority);
  const allow = { ...activePopup, option: 'yes-opaque' };
  await assert.rejects(invoke(popup, 'chat_decide', { ...previousPopup, option: 'yes-opaque' }));
  await assert.rejects(invoke(launcher, 'chat_decide', allow));
  await assert.rejects(invoke(popup, 'chat_decide', { ...allow, id: b }));
  await assert.rejects(invoke(popup, 'chat_decide', { ...allow, turn: approveAlpha.turn.id }));
  await assert.rejects(invoke(popup, 'chat_decide', { ...allow, request: approveAlpha.turn.approvals[0].id }));
  await popup.evaluate(`document.querySelector('.conversation-approval h3').dispatchEvent(
    new KeyboardEvent('keydown', { key: 'a', altKey: true, bubbles: true, cancelable: true }))`);
  await complete('Approval', 'yes-opaque');

  await sendFromPopup('Elicitation alpha');
  const popupQuestion = await waitTurn('Elicitation alpha', (turn) => turn.forms.length === 1);
  await popupButton('.popup-input button', 'Done');
  await popupButton('.popup-open-input button', 'Respond here');
  const question = popupQuestion.turn.forms[0].id;
  await popupScope(question);
  await assertSingleRequest(question, '.popup-input .elicitation');
  await popupButton('.popup-input .elicitation button', 'Review answers');
  await popupButton('.popup-input .elicitation button', 'Send answers');
  await complete('Elicitation alpha', 'elicitation alpha: accept careful');
  await popupButton('.chat-state button', 'Return to bar');
  await replyReady(launcher, a);
  assert.equal(await popup.evaluate('!!document.querySelector(".popup-input")'), false);
  console.log('PASS direct popup replies, keyboard approval, reviewed question and scoped input rejection');
}
