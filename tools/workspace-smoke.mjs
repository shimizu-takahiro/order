import assert from 'node:assert/strict';
import path from 'node:path';
import { mkdir, readFile, writeFile, readdir, unlink } from 'node:fs/promises';
import { until } from './cdp.mjs';
import { reply as replyInBar, replyReady } from './conversation-fixture.mjs';

export async function checkWorkspaces({
  live,
  root,
  local,
  roaming,
  notes,
  pages,
  restart,
  summon,
  insert,
  key,
  hidden,
  driver,
}) {
  const l = (expr) => pages().launcher.evaluate(expr),
    p = (expr) => pages().popup.evaluate(expr);
  const open = () => summon('Alt+Space');
  const choose = async (title) => {
    await until(
      () =>
        l(
          'Array.from(document.querySelectorAll("#picker-results .row")).some(b=>b.querySelector(".row-title").textContent===' +
            JSON.stringify(title) +
            ')',
        ),
      'picker row ' + title,
    );
    await insert(title);
    await until(
      () =>
        l(
          'document.querySelector("#picker-results [aria-selected=true] .row-title")?.textContent===' +
            JSON.stringify(title),
        ),
      'filtered ' + title,
    );
    await key('Enter');
    await until(() => l('!document.querySelector(".picker-field")'), 'return from picker');
  };
  const ws = async (name) => {
    await key('w', 2);
    await until(
      () => l('document.activeElement?.getAttribute("aria-label")==="Workspaces"'),
      'workspace picker focus',
    );
    await choose(name);
    await until(
      () =>
        l('document.querySelector(".workspace-label").textContent.trim()===' + JSON.stringify(name)),
      'selected workspace',
    );
  };
  const snap = () => p("window.__TAURI_INTERNALS__.invoke('chat_snapshot')");
  const waits = async (fn, label) =>
    until(
      async () => {
        const s = await snap(),
          turn = s.thread?.turns.at(-1);
        return turn && fn(turn, s.thread) && s.thread;
      },
      label,
      live ? 120000 : 20000,
    );
  const reply = (text) => replyInBar(pages().launcher, driver, key, text);
  async function leaveReply() {
    await key('Escape');
    await key('Escape');
    await hidden();
  }
  if (!live) {
    await mkdir(path.join(root, 'added folder'));
    await open();
    await key('w', 2);
    await until(() => l('!!document.querySelector("#picker-results .row")'), 'picker ready');
    await l(
      `Array.from(document.querySelectorAll('#picker-results .row')).find(b=>b.textContent.includes('Add folder')).click()`,
    );
    await until(() => driver('folder-ready').catch(() => false), 'private system folder dialog');
    await until(() => driver('folder-pick'), 'native folder name input');
    await until(
      async () =>
        (await l('document.querySelector(".workspace-label")?.textContent.trim()==="added folder"')) ||
        (await driver('folder-confirm')),
      'confirm fixture folder',
    );
    await until(
      () => l('document.querySelector(".workspace-label")?.textContent.trim()==="added folder"'),
      'added workspace selected',
    );
    await key('Escape');
    await hidden();
  }
  const first = live
    ? 'Remember this word for a follow-up: HIBISCUS. Reply with only that word.'
    : 'Approval';
  await open();
  await insert('a ' + first);
  const image = (await readFile('tools/fixtures/red.b64', 'utf8')).trim();
  await l(
    `{const d=new DataTransfer();d.items.add(new File([Uint8Array.from(atob(${JSON.stringify(image)}),c=>c.charCodeAt(0))],'seed.png',{type:'image/png'}));window.dispatchEvent(new DragEvent('drop',{dataTransfer:d,bubbles:true}));}`,
  );
  await until(() => l('document.querySelectorAll(".chip").length===1'), 'image staged');
  await ws('research');
  assert.equal(await l('document.querySelector("textarea").value'), first);
  await key('k', 2);
  await insert('Choose AI model');
  await key('Enter');
  await until(
    () => l('document.querySelectorAll("#picker-results .row").length>1'),
    'agent advertised models',
    60000,
  );
  const modelName = live
    ? await l(
        `(()=>{const names=[...document.querySelectorAll('#picker-results .row-title')].map(x=>x.textContent);return names.find(n=>/haiku/i.test(n))||names[1]})()`,
      )
    : 'Fixture alternate';
  await choose(modelName);
  const selectedModel = (await l("window.__TAURI_INTERNALS__.invoke('workspace_list')")).find(
    (w) => w.name === 'research',
  ).model;
  assert.equal(await l('document.querySelectorAll(".chip").length'), 1);
  await key('Enter');
  await hidden();
  const thread = await waits((t) => t.status === 'complete', 'first workspace turn');
  assert.equal(thread.workspace, 'research');
  assert.equal(thread.model, selectedModel);
  await until(
    () =>
      p(
        'document.querySelector(".chat-head .model-name")?.textContent===' +
          JSON.stringify(thread.model),
      ),
    'model in popup header',
  );
  if (!live) {
    assert.equal(thread.model, 'fixture-alt');
    assert.match(thread.turns[0].decisions[0].label, /Denied/);
    assert.equal(thread.turns[0].decisions[0].automatic, true);
    assert.equal(thread.turns[0].approvals.length, 0);
  }
  const id = thread.id,
    dir = path.join(local, 'Order', 'threads', id);
  await reply(live ? 'Give the remembered word in bold Markdown.' : 'Markdown');
  await waits((t, h) => h.turns.length === 2 && t.status === 'complete', 'second turn');
  const save = () => key('s', 2);
  await save();
  await until(
    () => l('document.querySelector(".conversation-feedback")?.innerText.includes("Captured")'),
    'saved answer',
  );
  const body = await readFile(notes.file(0), 'utf8');
  assert.ok(body.includes('## Captured'));
  if (!live) {
    assert.ok(body.includes('```rust') && body.includes('**First chunk**'));
    assert.ok(!body.includes('<strong>'));
  }
  await save();
  await until(
    () => l('[...document.querySelectorAll(".conversation-bar button:enabled")].some(b=>b.textContent.includes("Save to note"))'),
    'second save complete',
  );
  assert.equal(await readFile(notes.file(0), 'utf8'), body);
  await leaveReply();
  await open();
  await ws('home');
  await ws('research');
  await key('Escape');
  await hidden();
  await restart();
  // Force even a new provider session to fail while opening History.
  if (!live) await writeFile(path.join(roaming, 'signed-out'), '');
  await open();
  await until(
    () => l('document.querySelector(".workspace-label").textContent.trim()==="research"'),
    'workspace survived restart',
  );
  assert.equal(
    (await l("window.__TAURI_INTERNALS__.invoke('workspace_list')")).find((w) => w.name === 'research')
      .model,
    selectedModel,
  );
  await ws('home');
  await insert('history');
  await key('Enter');
  await until(() => l('!!document.querySelector("#picker-results .row")'), 'offline history');
  await key('Enter');
  await replyReady(pages().launcher, id);
  const restored = await waits(
    (t, h) => h.id === id && h.turns.length === 2 && t.status === 'complete',
    'restored transcript',
  );
  assert.equal(restored.model, thread.model);
  assert.equal(restored.turns[0].text, first);
  assert.deepEqual(restored.turns[0].tools, thread.turns[0].tools);
  assert.deepEqual(restored.turns[0].answer.blocks, thread.turns[0].answer.blocks);
  assert.equal(restored.turns[0].attachments[0].name, 'seed.png');
  assert.ok((await readdir(path.join(dir, 'attachments'))).length === 1);
  if (!live) {
    await unlink(path.join(roaming, 'signed-out'));
    assert.equal(restored.turns[0].decisions[0].automatic, true);
  }
  await reply(
    live ? 'Which word did I give you in the first turn? Reply only with the word.' : 'Resumed',
  );
  const resumed = await waits(
    (t, h) => h.turns.length === 3 && t.status === 'complete',
    'resumed reply',
  );
  const html = resumed.turns[2].answer.blocks.join('');
  assert.match(html, live ? /HIBISCUS/i : /turn 3/);
  assert.ok(!html.includes('REPLAY SHOULD NOT APPEAR'));
  if (live) {
    const proof = path.join(root, 'second workspace', 'policy-proof.txt');
    await writeFile(proof, 'BEFORE\n');
    const prompt =
      'Change the existing line BEFORE to AFTER in policy-proof.txt in the current working directory. Use a file editing tool and do not run shell commands. If permission is denied, leave the file unchanged and finish.';
    await reply(prompt);
    const checked = await waits(
      (t, h) => t.text === prompt && t.status === 'complete',
      'live workspace permission decision',
    );
    assert.ok(checked.turns.at(-1).decisions.some((d) => d.automatic && d.label.includes('Denied')));
    assert.equal((await readFile(proof, 'utf8')).trim(), 'BEFORE');
  }
  const events = (await readFile(path.join(dir, 'events.jsonl'), 'utf8'))
    .trim()
    .split('\n')
    .map(JSON.parse);
  const checkpoint = events.filter((e) => e.type === 'end').at(-1).session;
  if (!live) {
    const trace = JSON.parse(
      await readFile(path.join(roaming, 'fixture-session-' + checkpoint + '.json'), 'utf8'),
    );
    assert.equal(path.resolve(trace.cwd), path.join(root, 'second workspace'));
    assert.equal(trace.model, 'fixture-alt');
    assert.equal(trace.allow, 'off');
    await reply('No deny option');
    const declined = await waits(
      (t) => t.text === 'No deny option' && t.status === 'complete',
      'deny policy without reject_once',
    );
    assert.match(declined.turns.at(-1).answer.blocks.join(''), /cancelled/);
    assert.ok(declined.turns.at(-1).decisions[0].automatic);
    const config = path.join(roaming, 'Order', 'config.toml');
    await writeFile(
      config,
      (await readFile(config, 'utf8')) +
        '\n[[workspaces]]\nname = "trusted fixture"\npath = ' +
        JSON.stringify(path.join(root, 'second workspace').replaceAll('\\', '/')) +
        '\npermission = "allow-all"\nmodel = "fixture-alt"\n',
    );
    await until(
      async () =>
        (await l("window.__TAURI_INTERNALS__.invoke('workspace_list')")).some(
          (w) => w.name === 'trusted fixture',
        ),
      'config reload',
    );
    await leaveReply();
    await open();
    await ws('trusted fixture');
    await insert('a Explicit policy');
    await key('Enter', 2);
    await hidden();
    const trusted = await waits(
      (t, h) => h.workspace === 'trusted fixture' && t.status === 'complete',
      'explicit native policy',
    );
    assert.notEqual(trusted.id, id);
    assert.equal(trusted.turns.length, 1);
    const entries = (
      await readFile(path.join(local, 'Order', 'threads', trusted.id, 'events.jsonl'), 'utf8')
    )
      .trim()
      .split('\n')
      .map(JSON.parse);
    const sid = entries.filter((e) => e.type === 'end').at(-1).session;
    const trust = JSON.parse(
      await readFile(path.join(roaming, 'fixture-session-' + sid + '.json'), 'utf8'),
    );
    assert.equal(trust.allow, 'on');
    assert.equal(trust.model, 'fixture-alt');
  }
  console.log(
    'PASS ' +
      (live ? 'live Copilot' : 'scripted ACP') +
      ' workspace and model selection, draft and image retention, Markdown capture, persisted history and same-session continuation',
  );
}
