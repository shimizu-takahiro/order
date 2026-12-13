import assert from 'node:assert/strict';
import { unlink, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';
import { invoke, snapshot } from './conversation-fixture.mjs';

export async function checkPresenter({ launcher, popup, openLauncher, insert, key, hidden, roaming, driver, logRows, withText }) {
  const name = 'private renderer fixture question Ω';
  function frame(label, check) {
    return until(async () => {
      const data = await driver('presenter-frame');
      assert.equal(data.invalidFrame, undefined, 'the inherited pipe only carries JSON frames');
      if (!data.state) return false;
      assert.equal(data.version, 1);
      if (!withText) assert.equal(data.answer, undefined, 'default connection receives no text');
      assert.ok(!JSON.stringify(data).includes(roaming));
      return check(data) && data;
    }, label);
  }

  await frame('attached with initial replay', ({ state, answer }) => state.behavior === 'idle' && !answer);
  if (!withText) {
    await openLauncher();
    await frame('launcher summon', ({ state }) => state.launcherVisible && state.behavior === 'listening');
    await launcher.evaluate(`(() => {
      const data = new DataTransfer();
      data.setData('text/plain', 'private dropped text');
      window.fixtureDrag = data;
      window.dispatchEvent(new DragEvent('dragenter', { dataTransfer: data, bubbles: true, cancelable: true }));
    })()`);
    await frame('incoming drag', ({ state }) => state.behavior === 'receivingDrop');
    await launcher.evaluate(`window.dispatchEvent(new DragEvent('dragleave', { dataTransfer: fixtureDrag, bubbles: true }))`);
    await frame('drag leaves launcher', ({ state }) => state.behavior === 'listening');

    const epoch = (await logRows()).findLast((row) => row.event === 'summon').epoch;
    await launcher.evaluate(`void (window.fixtureCapture = window.__TAURI_INTERNALS__.invoke('start_capture', { epoch: ${epoch} }))`);
    await until(() => driver('capture-ready').catch(() => false), 'private capture overlay');
    await frame('capture starts', ({ state }) => state.behavior === 'selectingArea');
    await driver('capture-cancel');
    await launcher.evaluate('window.fixtureCapture');
    await frame('capture cancels', ({ state }) => state.behavior === 'interrupted' && state.attention === 'screen');

    const hold = path.join(roaming, 'native-show-hold');
    await writeFile(hold, '');
    await insert('show');
    await key('Enter');
    try {
      await frame('accepted builtin is running', ({ state }) => !state.launcherVisible && state.activeCommands === 1 && state.behavior === 'executing');
    } finally {
      await unlink(hold);
    }
    await frame('builtin command completes', ({ state }) => state.activeCommands === 0 && state.behavior === 'completed' && state.attention === 'command');

    const fail = path.join(roaming, 'native-show-fail');
    await writeFile(fail, '');
    try {
      await openLauncher();
      await insert('show');
      await key('Enter');
      await frame('builtin error notice', ({ state }) => state.activeCommands === 0 && state.behavior === 'error' && state.notice === 'warning');
    } finally {
      await unlink(fail);
    }
  }

  await openLauncher();
  await insert('chat ' + name);
  await key('Enter');
  await hidden();
  await until(async () => (await snapshot(popup)).thread?.turns.at(-1)?.status === 'complete', 'scripted answer finishes');
  const answerFrame = await frame('displayed conversation', ({ state, answer }) => state.conversationVisible && (!withText || answer?.text.includes(name)));
  if (withText) assert.ok(answerFrame.answer.provider);
  else assert.ok(!JSON.stringify(answerFrame).includes(name));
  await invoke(popup, 'chat_hide');
  await frame('conversation hidden', ({ state, answer }) => !state.conversationVisible && !answer);
  console.log('PASS isolated renderer pipe ' + (withText ? 'with opt-in assistant preview' : 'with redacted application lifecycle'));
}
