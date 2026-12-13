// Runs Obsidian on the private test desktop from the obsidian_desktop example. Only the disposable vault can be opened here.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import path from 'node:path';
import { readFile, writeFile } from 'node:fs/promises';
import assert from 'node:assert/strict';
import { connect, until } from './cdp.mjs';

export async function checkEditor({ notes, env, launcher, summon, insert, key, hidden, usePrivateOpener }) {
  const profile = path.join(env.APPDATA, 'obsidian');
  await writeFile(path.join(profile, 'order-fixture'), '');
  const helper = path.resolve('target/debug/examples/obsidian_desktop.exe');
  const exe =
    process.env.ORDER_TEST_OBSIDIAN ||
    path.join(process.env.LOCALAPPDATA, 'Programs', 'Obsidian', 'Obsidian.exe');
  const child = spawn(helper, [exe, profile], {
    env,
    windowsHide: true,
    stdio: ['pipe', 'ignore', 'inherit'],
  });
  const closed = once(child, 'close');
  let client;
  try {
    client = await connect(profile, (t) => t.type === 'page' && t.url.startsWith('app://obsidian.md/'));
    const base = await until(
      () => client.evaluate('globalThis.app?.vault?.adapter?.basePath'),
      'fixture vault',
    );
    assert.equal(path.resolve(base).toLowerCase(), path.resolve(notes.vault).toLowerCase());
    await until(() => client.evaluate('app.workspace.layoutReady'), 'layout ready');
    const relative = path.relative(notes.vault, notes.file(0)).replaceAll('\\', '/');
    await client.evaluate(
      'app.workspace.getLeaf(false).openFile(app.vault.getAbstractFileByPath(' +
        JSON.stringify(relative) +
        '))',
    );
    await until(
      () => client.evaluate('app.workspace.activeEditor?.editor?.getValue().includes("buy milk")'),
      'open daily note editor',
    );
    await summon('Ctrl+Shift+F9');
    await insert('t edit while open');
    await key('Enter');
    await hidden();
    await until(
      () =>
        client.evaluate(
          'app.workspace.activeEditor?.editor?.getValue().includes("- [ ] edit while open")',
        ),
      'Obsidian shows launcher write',
    );
    console.log('PASS running Obsidian editor observed the release launcher write');
    const capture = (await readFile(notes.file(0), 'utf8')).match(
      /- \[ \] keep caret\r?\n    !\[\[([^\]]+)\]\]/,
    )?.[1];
    assert.ok(capture, 'capture link in the submitted task');
    await client.evaluate(
      'app.workspace.activeLeaf.setViewState({type:"markdown",state:{file:' +
        JSON.stringify(relative) +
        ',mode:"preview"}})',
    );
    await until(
      () =>
        client.evaluate(`
      (()=>{const view=app.workspace.activeLeaf.view.containerEl.querySelector(".markdown-preview-view");
        if(!view)return false;
        view.scrollTop=view.scrollHeight;
        return [...view.querySelectorAll(".internal-embed img")].some(i=>i.complete && i.naturalWidth===8 && i.naturalHeight===8
          && i.closest(".internal-embed").getAttribute("src")===${JSON.stringify(capture)})
          && app.metadataCache.getFirstLinkpathDest("red 1.png",${JSON.stringify(relative)})?.path==="_assets/red 1.png";
      })()`),
      'Obsidian renders the saved image embed',
    );
    await client.evaluate(
      'app.workspace.activeLeaf.setViewState({type:"markdown",state:{file:' +
        JSON.stringify(relative) +
        ',mode:"source"}})',
    );
    console.log(
      'PASS Obsidian resolves the collision-safe image link and renders the captured fixture image',
    );
    // Deliver generated URIs directly to this profiled Obsidian instance.
    // The system-wide URI association belongs to the user's normal desktop.
    await usePrivateOpener(exe);
    await client.evaluate(
      'app.vault.create("Elsewhere.md","fixture").then(f=>app.workspace.getLeaf(false).openFile(f))',
    );
    await summon('Ctrl+Shift+F9');
    await insert('t open the daily note');
    await key('Enter', 2);
    await hidden();
    await until(
      () => client.evaluate('app.workspace.getActiveFile()?.path').then((p) => p === relative),
      'Ctrl+Enter opens today',
    );
    await until(
      () =>
        client.evaluate(
          'app.workspace.activeEditor?.editor?.getValue().includes("- [ ] open the daily note")',
        ),
      'Ctrl+Enter writes before open',
    );
    await summon('Ctrl+Shift+F9');
    await insert('d previous 7');
    await until(
      () => launcher.evaluate('document.querySelector("#results .task[aria-selected=true] .task-text")?.textContent === "previous 7"'),
      'rendered historical task selection',
    );
    await key('Enter', 2);
    await hidden();
    const prior = path.relative(notes.vault, notes.file(7)).replaceAll('\\', '/');
    await until(
      () => client.evaluate('app.workspace.getActiveFile()?.path').then((p) => p === prior),
      'Ctrl+Enter opens selected historical note',
    );
    await until(
      () =>
        client.evaluate('app.workspace.activeEditor?.editor?.getValue().includes("- [x] previous 7")'),
      'Ctrl+Enter checkbox in earlier note',
    );
    console.log(
      'PASS Ctrl+Enter saves and opens both the new task and the historical completion in the isolated editor',
    );
  } finally {
    client?.close();
    child.stdin.end();
    await closed;
  }
}
