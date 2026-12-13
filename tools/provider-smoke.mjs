// Runs on the private Win32 desktop managed by shell-smoke.mjs.
import assert from 'node:assert/strict';
import { readFile, writeFile, unlink } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';
import { button, reply as replyInBar, replyReady } from './conversation-fixture.mjs';

export async function checkProviders({
  root,
  local,
  roaming,
  pages,
  restart,
  summon,
  insert,
  key,
  hidden,
  driver,
}) {
  const launcher = (expr) => pages().launcher.evaluate(expr),
    popup = (expr) => pages().popup.evaluate(expr);
  const snapshot = () => popup("window.__TAURI_INTERNALS__.invoke('chat_snapshot')");
  const open = () => summon('Alt+Space');
  const sessions = new Map();
  const image = (await readFile('tools/fixtures/red.b64', 'utf8')).trim();
  async function answer(text, status = 'complete') {
    return until(
      async () => {
        const { thread } = await snapshot();
        const turn = thread?.turns.at(-1);
        return turn?.text === text && turn.status === status && thread;
      },
      status + ' for ' + text,
    );
  }
  const reply = (text) => replyInBar(pages().launcher, driver, key, text);
  const workspaceFilter = '.picker-field [aria-label="Workspaces"]';
  async function holdLauncherVisibility() {
    // Delay delivery to the real launcher listeners, while the native window and epoch still change normally.
    await launcher(`(() => {
      const tauri = window.__TAURI_INTERNALS__;
      const held = window.fixtureLauncherVisibility = [];
      const restore = [];
      for (const name of ['order-hidden', 'order-summoned']) {
        const listeners = window.__internal_unstable_listeners_object_id__[name];
        const listener = listeners[Object.getOwnPropertyNames(listeners)[0]];
        const original = listener.handlerId;
        const handler = tauri.transformCallback((event) => held.push({ original, event }));
        listener.handlerId = handler;
        restore.push(() => {
          listener.handlerId = original;
          tauri.unregisterCallback(handler);
        });
      }
      window.releaseFixtureLauncherVisibility = () => {
        restore.forEach((reset) => reset());
        for (const { original, event } of held) tauri.runCallback(original, event);
        delete window.fixtureLauncherVisibility;
        delete window.releaseFixtureLauncherVisibility;
      };
    })()`);
  }

  async function openDuringVisibilityEvents(workspace) {
    try {
      await driver('hotkey Alt+Space');
      const [hiddenEpoch, shownEpoch] = await until(() => launcher(`(() => {
        const events = fixtureLauncherVisibility.map(({ event }) => event);
        const hidden = events.find(({ event }) => event === 'order-hidden');
        const shown = events.find(({ event }) => event === 'order-summoned');
        return hidden && shown && [hidden.payload.epoch, shown.payload];
      })()`), 'held launcher visibility events');
      assert.equal(shownEpoch, hiddenEpoch + 1);
      await key('w', 2);
      await until(() => launcher(`document.activeElement?.matches(${JSON.stringify(workspaceFilter)})`), 'early workspace focus');
      await insert(workspace);
      assert.equal(await launcher(`document.querySelector(${JSON.stringify(workspaceFilter)})?.value`), workspace);
      assert.equal(await launcher('document.querySelector(".picker-footer .surface-action")?.disabled'), true,
        'the workspace choice is unavailable until the summon epoch arrives');
    } finally {
      await launcher('releaseFixtureLauncherVisibility()');
    }
  }

  async function attach() {
    await launcher(
      `{const d=new DataTransfer();d.items.add(new File([Uint8Array.from(atob(${JSON.stringify(image)}),c=>c.charCodeAt(0))],'release.png',{type:'image/png'}));window.dispatchEvent(new DragEvent('drop',{dataTransfer:d,bubbles:true}))}`,
    );
    await until(
      () => launcher('document.querySelectorAll(".chip").length===1'),
      'custom prompt attachment',
    );
  }
  for (const agent of ['gemini', 'claude', 'codex']) {
    if (agent === 'claude') await openDuringVisibilityEvents(agent);
    else {
      await open();
      await key('w', 2);
    }
    await until(
      () => launcher('document.activeElement?.getAttribute("aria-label")==="Workspaces"'),
      'workspace search',
    );
    if (agent !== 'claude') await insert(agent);
    await until(
      () =>
        launcher(
          'document.querySelector("#picker-results [aria-selected=true] .row-title")?.textContent===' +
            JSON.stringify(agent),
        ),
      'workspace option',
    );
    await key('Enter');
    await until(
      () =>
        launcher(
          '!document.querySelector(".picker-field") && document.querySelector(".workspace-label").textContent.trim()===' +
            JSON.stringify(agent),
        ),
      'workspace active',
    );
    const input = '日本語 ' + agent + ' & "literal" {text}';
    await insert('b ' + input);
    await until(
      () => launcher('document.querySelector(".pill")?.textContent.trim()==="Brief"'),
      'prompt alias',
    );
    await attach();
    await key('Enter');
    await hidden();
    const thread = await answer('Brief: ' + input);
    assert.equal(thread.provider.toLowerCase(), agent);
    assert.equal(thread.model, 'fixture-alt');
    assert.equal(thread.turns[0].attachments.length, 1);
    const dir = path.join(local, 'Order', 'threads', thread.id);
    const header = JSON.parse(await readFile(path.join(dir, 'thread.json'), 'utf8'));
    assert.equal(header.agent, agent);
    assert.equal(path.resolve(header.cwd), path.join(root, agent + ' project'));
    const events = (await readFile(path.join(dir, 'events.jsonl'), 'utf8'))
      .trim()
      .split('\n')
      .map(JSON.parse);
    const sid = events.findLast((e) => e.type === 'end').session;
    const trace = JSON.parse(
      await readFile(path.join(roaming, 'fixture-session-' + sid + '.json'), 'utf8'),
    );
    assert.equal(trace.provider, agent);
    assert.equal(trace.allow, agent === 'codex' ? 'read-only' : 'default');
    assert.deepEqual(
      trace.prompt.map((b) => b.type),
      ['text', 'image'],
    );
    assert.equal(trace.prompt[0].text, thread.turns[0].text);
    await reply('Approval');
    const denied = await answer('Approval');
    assert.ok(denied.turns.at(-1).decisions.some((d) => d.automatic));
    sessions.set(agent, thread.id);
    await key('Escape');
    if (agent === 'gemini') await holdLauncherVisibility();
    await key('Escape');
    await hidden();
  }
  await open();
  await insert('checkin ');
  await key('Enter');
  await hidden();
  await answer('Daily check-in');
  await restart();
  await open();
  await insert('history');
  await key('Enter');
  await until(() => launcher('!!document.querySelector("#picker-results .row")'), 'history');
  await insert('Brief: 日本語 claude');
  await until(
    () =>
      launcher(
        'document.querySelector("#picker-results [aria-selected=true]")?.innerText.includes("日本語 claude")',
      ),
    'Claude history',
  );
  await key('Enter');
  await replyReady(pages().launcher, sessions.get('claude'));
  await until(
    async () => (await snapshot()).thread?.id === sessions.get('claude'),
    'original Claude thread',
  );
  await reply('Resume marker');
  const resumed = await answer('Resume marker');
  assert.equal(resumed.provider, 'Claude');
  assert.equal(resumed.turns.length, 3);
  // A server that cannot reopen the saved session continues the conversation in a
  // new one, with the earlier turns restored from history and a visible note.
  const claudeEvents = async (id) =>
    (await readFile(path.join(local, 'Order', 'threads', id, 'events.jsonl'), 'utf8'))
      .trim()
      .split('\n')
      .map(JSON.parse);
  const savedSession = (await claudeEvents(resumed.id)).findLast((e) => e.type === 'end').session;
  async function reopenLatest() {
    await restart();
    await open();
    await insert('history');
    await key('Enter');
    await until(() => launcher('!!document.querySelector("#picker-results .row")'), 'saved history');
    await key('Enter');
    await replyReady(pages().launcher, resumed.id);
    await until(async () => (await snapshot()).thread?.id === resumed.id, 'latest Claude thread');
  }
  await writeFile(path.join(roaming, 'no-load'), '');
  await reopenLatest();
  await reply('Resume unavailable');
  const restored = await answer('Resume unavailable');
  assert.equal(restored.id, resumed.id);
  assert.deepEqual(restored.turns.at(-1).restored, { turns: 3, omitted: 0 });
  await until(
    () =>
      popup(
        "document.querySelector('article:last-child .restored-note')?.textContent.includes('3 earlier turns restored')",
      ),
    'restored note',
  );
  const events = await claudeEvents(restored.id);
  assert.deepEqual(events.findLast((e) => e.type === 'restored'), {
    type: 'restored',
    turns: 3,
    omitted: 0,
  });
  const newSession = events.findLast((e) => e.type === 'end').session;
  assert.notEqual(newSession, savedSession);
  const restoredTrace = JSON.parse(
    await readFile(path.join(roaming, 'fixture-session-' + newSession + '.json'), 'utf8'),
  );
  assert.equal(restoredTrace.turns, 1);
  assert.match(restoredTrace.prompt[0].text, /^Order restored this conversation/);
  assert.match(restoredTrace.prompt[0].text, /<user>\nResume marker\n<\/user>/);
  assert.equal(restoredTrace.prompt[1].text, 'Resume unavailable');
  await unlink(path.join(roaming, 'no-load'));
  // A missing executable is not a lost session: it fails, and once fixed, Retry
  // reopens the saved session instead of restoring the conversation again.
  const config = path.join(roaming, 'Order', 'config.toml');
  const original = await readFile(config, 'utf8');
  const missing = original
    .replace('fixture-claude.exe', 'missing-claude.exe')
    .replace('title="Brief"', 'title="Brief unavailable"');
  async function reload(source, title) {
    await writeFile(config, source);
    await until(
      async () =>
        (await launcher("window.__TAURI_INTERNALS__.invoke('get_catalog')")).actions.find(
          (a) => a.id.custom === 'brief',
        )?.title === title,
      'settings reloaded',
    );
  }
  async function retry() {
    await until(() => button(pages().launcher, 'Retry'), 'Retry button in launcher');
  }
  await reopenLatest();
  await reload(missing, 'Brief unavailable');
  await reply('After restart');
  await until(
    async () => (await snapshot()).thread?.turns.at(-1)?.error?.includes('missing-claude.exe'),
    'provider-specific missing executable',
  );
  await reload(original, 'Brief');
  await retry();
  const recovered = await answer('After restart');
  assert.equal(recovered.id, sessions.get('claude'));
  assert.equal(recovered.turns.at(-1).restored, null);
  assert.equal((await claudeEvents(recovered.id)).findLast((e) => e.type === 'end').session, newSession);
  await key('Escape');
  await key('Escape');
  await hidden();
  await open();
  await insert('switch ');
  await until(
    () => launcher('document.activeElement?.getAttribute("aria-label")==="Workspaces"'),
    'SWITCH alias opens the workspace picker',
  );
  await key('Escape');
  await until(() => launcher('!document.querySelector(".picker-field")'), 'close SWITCH');
  await insert('chat ');
  await until(() => launcher('document.querySelector(".pill")?.textContent.trim()==="Ask"'), 'CHAT alias');
  await key('Backspace');
  await insert('b retain this prompt');
  await attach();
  const renamed = original.replace(/^\[commands\.brief\]$/m, '[commands.renamed]');
  assert.notEqual(renamed, original, 'provider fixture config should contain [commands.brief]');
  await reload(renamed, undefined);
  await until(
    () => launcher('document.querySelector("[role=alert]")?.textContent.includes("Action unavailable")'),
    'disabled stale action',
  );
  await key('Enter');
  await key('Enter', 2);
  assert.equal(await launcher('document.querySelector(".primary").disabled'), true);
  assert.equal(await launcher('document.querySelector("textarea").value'), 'retain this prompt');
  assert.equal(await launcher('document.querySelectorAll(".chip").length'), 1);
  assert.equal((await snapshot()).thread.id, recovered.id);
  await reload(original, 'Brief');
  await until(() => launcher('!document.querySelector(".primary").disabled'), 'restored prompt');
  await key('Backspace', 2 | 8);
  await key('Escape');
  await hidden();
  console.log('PASS CHAT and SWITCH aliases, draft retained while a configured command is missing');
  console.log(
    'PASS three provider launch contracts, native permission modes, custom prompts, images, restart and saved-provider resume',
  );
}
