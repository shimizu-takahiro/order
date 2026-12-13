import assert from 'node:assert/strict';
import { readFile, writeFile, unlink } from 'node:fs/promises';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { until } from './cdp.mjs';
import { button, invoke, openReply, replyReady, sendReply, setReply } from './conversation-fixture.mjs';

export async function checkChat({
  live,
  appPid,
  signedOut,
  root,
  roaming,
  launcher,
  popup,
  driver,
  summon,
  insert,
  key,
  hidden,
  logRows,
}) {
  const measure = live || process.env.ORDER_SKIP_PERFORMANCE !== '1';
  assert.ok(Number.isSafeInteger(appPid) && appPid > 0);
  function ownedAgents() {
    const name = live ? 'copilot.exe' : 'scripted_agent.exe';
    return execFileSync(
      'powershell.exe',
      [
        '-NoProfile',
        '-NonInteractive',
        '-Command',
        `Get-CimInstance Win32_Process -Filter "ParentProcessId=${appPid} AND Name='${name}'" -Property ProcessId | Select-Object -ExpandProperty ProcessId`,
      ],
      { windowsHide: true, encoding: 'utf8' },
    )
      .trim()
      .split(/\s+/)
      .map(Number)
      .filter((pid) => Number.isSafeInteger(pid) && pid > 0);
  }
  const image = (await readFile('tools/fixtures/red.b64', 'utf8')).trim();
  async function attach(client, both) {
    await client.evaluate(
      `{const d=new DataTransfer();d.items.add(new File([Uint8Array.from(atob(${JSON.stringify(image)}),c=>c.charCodeAt(0))],'sample.png',{type:'image/png'}));${both ? `d.items.add(new File(['ZINNIA'],'word.txt',{type:'text/plain'}));` : ''}window.dispatchEvent(new DragEvent('drop',{dataTransfer:d,bubbles:true}));}`,
    );
    await until(
      () => client.evaluate('document.querySelectorAll(".chip").length===' + (both ? 2 : 1)),
      'attached image/file',
    );
  }
  async function ask(text, files = false) {
    const previous = (await snap()).thread?.id;
    if ((await driver('bounds')).cloaked) await summon('Alt+Space');
    else {
      if (await launcher.evaluate('!!document.querySelector(".conversation-bar")')) await key('Escape');
      await until(
        () => launcher.evaluate('document.activeElement === document.querySelector(".launcher-content textarea")'),
        'ordinary composer after conversation',
      );
    }
    await insert('a ' + text);
    if (files) await attach(launcher, true);
    await key('Enter');
    await hidden();
    await until(async () => {
      const t = (await snap()).thread;
      return t && t.id !== previous && t.turns.at(-1)?.text === text;
    }, 'new ASK thread');
  }
  const snap = () => popup.evaluate("window.__TAURI_INTERNALS__.invoke('chat_snapshot')");
  const expect = async (fn, label, ms = 18000) =>
    until(
      async () => {
        const v = await snap();
        if (!v.thread) return false;
        const turn = v.thread.turns.at(-1);
        const rendered = await popup.evaluate(
          "(()=>{const a=document.querySelector('article:last-child');return a&&{id:a.dataset.turn,status:a.dataset.status,text:a.querySelector('.answer')?.textContent}})()",
        );
        return (
          rendered?.id === turn.id &&
          rendered.status === turn.status &&
          fn({ ...turn, answer: rendered.text.trim() }, v)
        );
      },
      label,
      ms,
    );
  async function reply(text, files = false) {
    await openReply(launcher, driver);
    await setReply(launcher, text);
    if (files) {
      await attach(launcher, false);
      const file = path.join(root, 'picked.txt');
      await writeFile(file, 'reply attachment');
      await launcher.call('Page.enable');
      await launcher.call('Page.setInterceptFileChooserDialog', { enabled: true });
      try {
        await launcher.evaluate(`document.querySelector('.conversation-reply [aria-label="Attach files"]').click()`);
        const { result } = await launcher.call('Runtime.evaluate', {
          expression: 'document.querySelector("input[data-conversation-files]")',
        });
        await launcher.call('DOM.setFileInputFiles', { objectId: result.objectId, files: [file] });
      } finally {
        await launcher.call('Page.setInterceptFileChooserDialog', { enabled: false });
      }
      await until(
        () => launcher.evaluate('document.querySelectorAll(".conversation-bar .chip").length===2'),
        'disk file in bar reply',
      );
    }
    await sendReply(launcher, key);
  }
  async function shortcut(chord, mods) {
    if (mods.altKey) {
      await driver('hotkey Alt+Shift+Space');
      await until(
        () => launcher.evaluate('!!document.querySelector(".conversation-approval button")'),
        'permission card rendered',
      );
    } else await openReply(launcher, driver);
    await launcher.evaluate(
      `window.dispatchEvent(new KeyboardEvent("keydown",{
        ...${JSON.stringify(mods)},key:${JSON.stringify(chord)},bubbles:true,cancelable:true,
      }))`,
    );
  }
  const waitAnswer = (text) =>
    expect((t) => t.status === 'complete' && t.answer.includes(text), 'answer ' + text);
  if (signedOut) {
    await ask('Reply OK.');
    await expect(
      (t) => t.status === 'failed' && t.error.includes('copilot login'),
      'live signed-out CLI',
    );
    console.log('PASS isolated signed-out Copilot CLI shows login and Retry');
    await driver('quit');
    return;
  }
  if (live) {
    await ask(
      'What color is the attached image? Read the attached text file and include its word. Give just the color and word.',
      true,
    );
    await expect(
      (t) => t.status === 'complete' && /red/i.test(t.answer) && /zinnia/i.test(t.answer),
      'live Copilot image and file',
      120000,
    );
    await driver('hotkey Alt+Shift+Space');
    await reply('What word was in my file in the previous message? Reply with just that word.');
    await expect(
      (t) => t.text.startsWith('What word') && t.status === 'complete' && /zinnia/i.test(t.answer),
      'live same-session follow-up',
      120000,
    );
    const file = path.join(root, 'agent workspace', 'edit-proof.txt');
    await writeFile(file, 'BEFORE\n');
    const durations = (await snap()).thread.turns.map((t) => t.ended - t.started);
    console.log('Live turn durations (ms)', durations);
    for (const approve of [false, true]) {
      const question =
        'Change the existing line BEFORE to IRIS in edit-proof.txt in the current working directory. Use a file editing tool and do not run shell commands. If permission is denied, leave the file unchanged and finish.';
      await ask(question);
      await expect(
        (t) => t.text === question && (t.approvals.length || t.ended),
        'Copilot edit request',
        120000,
      );
      // The disposable test only approves the precise file and text it requested.
      const card = (await snap()).thread.turns.at(-1).approvals[0];
      assert.ok(card, 'Copilot completed the turn without an edit request');
      assert.equal(card.tool.kind, 'edit');
      assert.deepEqual(
        card.tool.paths.map((p) => path.resolve(p).toLowerCase()),
        [file.toLowerCase()],
      );
      assert.ok(card.tool.detail.includes('+IRIS'));
      assert.ok(card.options.some((o) => o.kind === 'allow_once'));
      await shortcut(approve ? 'a' : 'd', { altKey: true });
      await expect((t) => t.status === 'complete', 'Copilot continued after approval decision', 120000);
      if (approve) assert.equal((await readFile(file, 'utf8')).trim(), 'IRIS');
      else assert.equal((await readFile(file, 'utf8')).trim(), 'BEFORE');
    }
    console.log(
      'PASS live Copilot image, file, contextual reply, displayed diff, denied edit and once-approved edit',
    );
  } else {
    await ask('Images', true);
    assert.equal((await driver('bounds')).fgPopup, false);
    await waitAnswer('turn 1 / image true file true');
    await until(
      () =>
        popup.evaluate(
          '!!document.querySelector(".answer strong") && !document.querySelector(".answer script,.answer a[href^=javascript]") && document.querySelector(".answer").textContent.includes("<script>")',
        ),
      'inert markup and formatted Markdown',
    );
    await driver('hotkey Alt+Shift+Space');
    await replyReady(launcher);
    await reply('Second', true);
    await waitAnswer('turn 2 / image true file true');
    if (measure) {
      const first = (await snap()).thread;
      assert.ok(
        first.turns[1].ended - first.turns[1].started < first.turns[0].ended - first.turns[0].started,
      );
    }
    await reply('Approval');
    await expect(
      (t) => t.approvals.length === 1 && t.approvals[0].tool.detail.includes('+ after'),
      'approval diff',
    );
    await shortcut('d', { altKey: true });
    await waitAnswer('no-opaque');
    await reply('Approval');
    await expect((t) => t.approvals.length === 1, 'second approval');
    await shortcut('a', { altKey: true });
    await waitAnswer('yes-opaque');
    // A previously rendered allow button must be inert after a policy reload.
    const config = path.join(roaming, 'Order', 'config.toml');
    const original = await readFile(config, 'utf8');
    await reply('Approval');
    await expect((t) => t.approvals.length === 1, 'pending approval before policy change');
    const pending = (await snap()).thread;
    const stale = {
      authority: await launcher.evaluate('document.querySelector(".conversation-bar").dataset.authority'),
      id: pending.id,
      turn: pending.turns.at(-1).id,
      request: pending.turns.at(-1).approvals[0].id,
      option: 'yes-opaque',
    };
    const reload = () => launcher.evaluate("window.__TAURI_INTERNALS__.invoke('reload_settings')");
    await writeFile(config, original.replace('permission = "ask"', 'permission = "deny-requests"'));
    await reload();
    assert.equal(
      await invoke(launcher, 'chat_decide', stale).then(() => true, () => false),
      false,
      'stale allow after policy tightened',
    );
    await waitAnswer('no-opaque');
    const denied = (await snap()).thread.turns.at(-1);
    assert.equal(denied.approvals.length, 0);
    assert.equal(denied.decisions.length, 1);
    assert.equal(denied.decisions[0].automatic, true);
    const { seq } = await snap();
    const cached = (haveSeq) =>
      popup.evaluate(
        `window.__TAURI_INTERNALS__.invoke('chat_snapshot',${JSON.stringify({have: [denied.id], haveSeq})}).then(s => s.thread.turns.at(-1))`,
      );
    assert.match((await cached(seq - 1)).answer.blocks.join(''), /no-opaque/);
    assert.equal((await cached(seq)).cached, true);
    await writeFile(config, original);
    await reload();
    console.log('PASS outstanding approval denied on configuration reload');
    await ask('Hold');
    await expect((t) => t.answer === 'First chunk' && !t.ended, 'live stream');
    await ask('Parallel');
    await waitAnswer('Parallel');
    await shortcut('Tab', { ctrlKey: true });
    await expect((t) => t.text === 'Images' || t.text === 'Approval', 'cycle initial thread');
    await shortcut('Tab', { ctrlKey: true });
    await expect((t) => t.text === 'Hold', 'concurrent thread');
    const stop = measure ? Date.now() : null;
    await shortcut('.', { ctrlKey: true });
    await expect((t) => t.status === 'cancelled', 'cancelled');
    if (stop !== null) assert.ok(Date.now() - stop < 1000);
    await ask('Hold');
    await expect((t) => t.text === 'Hold' && t.answer === 'First chunk' && !t.ended, 'crash fixture');
    const pid = Number(await readFile(path.join(roaming, 'agent-pid'), 'utf8'));
    assert.ok(ownedAgents().includes(pid), 'recorded peer belongs to this disposable Order instance');
    process.kill(pid);
    await expect((t) => ['failed', 'interrupted'].includes(t.status), 'connection died');
    await openReply(launcher, driver);
    await until(() => button(launcher, 'Retry'), 'Retry in the conversation bar');
    await expect(
      (t) => t.text === 'Hold' && t.answer === 'First chunk' && !t.ended,
      'retry restarted process',
    );
    await shortcut('.', { ctrlKey: true });
    await expect((t) => t.status === 'cancelled', 'stop retry');
    await writeFile(path.join(roaming, 'signed-out'), '');
    await ask('Login');
    await expect((t) => t.error?.includes('copilot login'), 'signed out');
    await unlink(path.join(roaming, 'signed-out'));
    await openReply(launcher, driver);
    await until(() => button(launcher, 'Retry'), 'Retry in the conversation bar');
    await waitAnswer('Login');
    await writeFile(path.join(root, 'agent workspace', 'palette.png'), Buffer.from(image, 'base64'));
    await ask('Markdown');
    await waitAnswer('Markdown');
    await until(
      () =>
        popup.evaluate(
          `document.querySelector('.answer img')?.naturalWidth===8 && !!document.querySelector('.answer a[href^="https://example.test"]') && !!document.querySelector('.answer .code-block pre span')`,
        ),
      'local image, remote link and highlighted code',
    );
    await ask('Overlap one');
    await expect(
      (t) => !t.ended && t.answer.includes('First chunk'),
      'first concurrent question streaming',
    );
    await ask('Overlap two');
    await waitAnswer('Overlap two');
    await shortcut('Tab', { ctrlKey: true, shiftKey: true });
    await waitAnswer('Overlap one');
    console.log(
      'PASS threads, bar replies and attachments, Markdown popup, diff approvals, denial, cancellation, process death, retry and sign-in',
    );
  }
  if (measure) {
    const samples = (await logRows()).filter((r) => r.event === 'ask-popup');
    assert.ok(
      samples.length && samples[0].ms <= 100 && !samples[0].foreground,
      'first ASK nonactivating popup <=100ms: ' + JSON.stringify(samples[0]),
    );
    console.log('ASK to popup', samples[0].ms.toFixed(1), 'ms');
  }
  const pids = ownedAgents();
  assert.ok(pids.length, 'expected owned agent process before quit');
  await driver('quit');
  for (const pid of pids)
    await until(() => {
      try {
        process.kill(pid, 0);
        return false;
      } catch {
        return true;
      }
    }, 'agent exited on Quit');
}
