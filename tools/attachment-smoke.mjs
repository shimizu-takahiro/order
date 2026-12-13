import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { once } from 'node:events';
import { mkdir, readFile, readdir, writeFile, unlink } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';

export async function checkAttachments({
  root,
  tmp,
  notes,
  launcher,
  driver,
  summon,
  insert,
  key,
  hidden,
  field,
}) {
  const open = () => summon('Ctrl+Shift+F9'),
    today = () => readFile(notes.file(0), 'utf8');
  const activeComposer = '.launcher-content:not(.concealed)';
  const fileInput = `document.querySelector('${activeComposer} > input[type=file]')`;
  const chips = () => launcher.evaluate('Array.from(document.querySelectorAll(".chip"),b=>b.title)');
  const count = (n) => until(() => chips().then((c) => c.length === n), 'expected ' + n + ' chips');
  const noStaging = () =>
    until(
      async () =>
        !(await readdir(path.join(tmp, 'Order', 'staging'), { recursive: true })).some((s) =>
          path.basename(s).startsWith('asset-'),
        ),
      'staged file cleanup',
    );
  const png = Buffer.from(
    await readFile(new URL('./fixtures/red.b64', import.meta.url), 'utf8'),
    'base64',
  );
  const data = JSON.stringify(png.toString('base64'));
  const virtual =
    'new File([Uint8Array.from(atob(' + data + "),c=>c.charCodeAt(0))],'red.png',{type:'image/png'})";
  const sample = path.join(root, '資料.txt');
  await writeFile(sample, 'fixture words');
  const disposable = path.join(tmp, 'firefox.png');
  await writeFile(disposable, png);
  const assets = path.join(notes.vault, '_assets');
  await mkdir(assets, { recursive: true });
  await writeFile(
    path.join(notes.vault, '.obsidian', 'app.json'),
    JSON.stringify({ attachmentFolderPath: '_assets', newLinkFormat: 'shortest' }),
  );
  await writeFile(path.join(assets, 'red.png'), 'existing');
  async function drop(setup) {
    await launcher.evaluate(
      '{const d=new DataTransfer();' +
        setup +
        ';window.dispatchEvent(new DragEvent("drop",{dataTransfer:d,bubbles:true}));}',
    );
  }
  async function pick(paths) {
    await until(
      () => launcher.evaluate(`document.activeElement === document.querySelector('${activeComposer} .composer > textarea') &&
        !!document.querySelector('${activeComposer} [aria-label="Attach files"]:not(:disabled)')`),
      'composer ready to attach files',
    );
    let chooser;
    launcher.on('Page.fileChooserOpened', (e) => (chooser = e));
    await launcher.call('Page.enable');
    await launcher.call('Page.setInterceptFileChooserDialog', { enabled: true });
    try {
      await launcher.evaluate(
        `window.fixturePickerRequested=false;${fileInput}.addEventListener("click",()=>window.fixturePickerRequested=true,{once:true})`,
      );
      await key('o', 2);
      await until(
        () => launcher.evaluate('window.fixturePickerRequested'),
        'Ctrl+O invokes file chooser',
      );
      const { result } = await launcher.call('Runtime.evaluate', { expression: fileInput });
      await launcher.call(
        'DOM.setFileInputFiles',
        chooser?.backendNodeId
          ? { backendNodeId: chooser.backendNodeId, files: paths }
          : { objectId: result.objectId, files: paths },
      );
    } finally {
      await launcher.call('Page.setInterceptFileChooserDialog', { enabled: false });
    }
  }
  await open();
  await insert('t attachments');
  await drop('d.items.add(' + virtual + ')');
  await count(1);
  await pick([sample, disposable]);
  await count(3);
  await unlink(disposable);
  await key('Tab', 8);
  await until(() => launcher.evaluate('document.activeElement.title==="red.png"'), 'chip focus');
  await key(' ');
  await until(
    () => launcher.evaluate('!!document.querySelector(".attachment-preview img")'),
    'image preview',
  );
  await key('Escape');
  await key('ArrowRight');
  await key(' ');
  await until(
    () =>
      launcher.evaluate(
        'document.querySelector(".attachment-preview pre")?.textContent==="fixture words"',
      ),
    'text preview',
  );
  await key('Escape');
  await key('ArrowRight');
  await key('Delete');
  await count(2);
  await key('Tab');
  await key('Enter');
  await hidden();
  await until(
    async () => (await today()).includes('- [ ] attachments\r\n    ![[red 1.png]]\r\n    [[資料.txt]]'),
    'embedded and linked files',
  );
  assert.deepEqual(await readFile(path.join(assets, 'red 1.png')), png);
  assert.equal(await readFile(path.join(assets, 'red.png'), 'utf8'), 'existing');
  assert.equal(await readFile(sample, 'utf8'), 'fixture words');
  await noStaging();

  await open();
  await insert('t retry missing source');
  await pick([sample]);
  await count(1);
  await unlink(sample);
  await key('Enter');
  await until(
    () => launcher.evaluate('document.querySelector(".error")?.textContent.includes("attachment")'),
    'missing attachment reported',
  );
  assert.deepEqual(await chips(), ['資料.txt']);
  assert.equal(await field(), 'retry missing source');
  await writeFile(sample, 'recovered fixture words');
  await key('Enter');
  await hidden();
  await until(
    async () => (await today()).includes('retry missing source\r\n    [[資料 1.txt]]'),
    'retried attachment published',
  );
  assert.equal((await today()).split('retry missing source').length, 2);
  assert.equal(await readFile(path.join(assets, '資料 1.txt'), 'utf8'), 'recovered fixture words');

  const server = createServer((req, res) => {
    res.writeHead(200, { 'content-type': 'application/octet-stream' });
    res.end(png);
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const url = 'http://127.0.0.1:' + server.address().port + '/remote.png';
  try {
    await open();
    await insert('d ');
    await drop('d.setData("text/html",' + JSON.stringify('<img src="' + url + '">') + ')');
    await count(1);
    assert.equal(await launcher.evaluate('document.querySelectorAll(".task").length'), 1);
    await key('Enter');
    await hidden();
    await until(
      async () => (await today()).includes('- [x] remote.png\r\n    ![[remote.png]]'),
      'attachment-only DONE',
    );
    assert.deepEqual(await readFile(path.join(assets, 'remote.png')), png);
  } finally {
    await new Promise((r) => server.close(r));
  }
  await open();
  await insert('t ');
  await drop('d.setData("text/html",' + JSON.stringify('<img src="' + url + '">') + ')');
  await until(async () => (await field()) === url, 'offline image URL fallback');
  await drop(
    'd.setData("text/uri-list","https://example.test/link");d.items.add(new File(["[InternetShortcut]\\r\\nURL=https://example.test/link"],"link.download"))',
  );
  await until(
    async () => (await field()).endsWith('https://example.test/link'),
    'InternetShortcut inserted as URL',
  );
  await drop('d.items.add(' + virtual + ')');
  await count(1);
  await key('Backspace', 2 | 8);
  await count(0);
  await noStaging();
  console.log(
    'PASS virtual image, native file chooser and file paths, thumbnail and text preview, chip keys, collision, DONE logging, URL download/fallback and clear',
  );
  await key('Escape');
  await hidden();
}
export async function checkCaptureAndPaste({
  root,
  tmp,
  notes,
  launcher,
  driver,
  summon,
  insert,
  key,
  hidden,
  field,
}) {
  const chips = () => launcher.evaluate('Array.from(document.querySelectorAll(".chip"),b=>b.title)');
  const count = (n) => until(() => chips().then((c) => c.length === n), 'expected ' + n + ' chips');
  const noStaging = () =>
    until(
      async () =>
        !(await readdir(path.join(tmp, 'Order', 'staging'), { recursive: true })).some((s) =>
          path.basename(s).startsWith('asset-'),
        ),
      'staged file cleanup',
    );
  const assets = path.join(notes.vault, '_assets');
  const today = () => readFile(notes.file(0), 'utf8');
  const roaming = path.join(root, 'roaming');
  await summon('Ctrl+Shift+F9');
  await insert('t ');
  await writeFile(path.join(root, 'second.txt'), 'second source');
  await writeFile(path.join(roaming, 'clipboard.json'), JSON.stringify(['資料.txt', 'second.txt']));
  const paste = () =>
    launcher.evaluate(
      'document.querySelector("textarea").dispatchEvent(new ClipboardEvent("paste",{bubbles:true,cancelable:true,clipboardData:new DataTransfer()}))',
    );
  await paste();
  await count(2);
  assert.deepEqual(await chips(), ['資料.txt', 'second.txt']);
  await key('Backspace', 2 | 8);
  await writeFile(path.join(roaming, 'clipboard.json'), '[]');
  await writeFile(
    path.join(roaming, 'clipboard.png'),
    Buffer.from(
      await readFile(new URL('./fixtures/red.b64', import.meta.url), 'utf8'),
      'base64',
    ),
  );
  await paste();
  await count(1);
  assert.equal(await launcher.evaluate('document.querySelector(".chip img").naturalWidth'), 8);
  await key('Backspace', 2 | 8);
  await count(0);
  await noStaging();
  await insert('t keep caret');
  await launcher.evaluate('document.querySelector("textarea").setSelectionRange(2,5)');
  for (const accept of [false, true]) {
    await key('s', 2 | 8);
    await until(() => driver('capture-ready').catch(() => false), 'private capture overlay');
    const b = await driver('bounds');
    assert.ok(b.cloaked && !b.popup);
    await driver(accept ? 'capture-accept' : 'capture-cancel');
    await until(() => driver('bounds').then((b) => !b.cloaked), 'return to launcher');
    await count(accept ? 1 : 0);
    assert.equal(await field(), 'keep caret');
    await until(
      () =>
        launcher.evaluate(
          'document.activeElement===document.querySelector("textarea") && document.activeElement.selectionStart===2 && document.activeElement.selectionEnd===5',
        ),
      'caret restored',
    );
  }
  await key('Enter');
  await hidden();
  const capture = await until(
    async () => (await today()).match(/- \[ \] keep caret\r\n    !\[\[([^\]]+)\]\]/)?.[1],
    'capture embedded',
  );
  // Space anchors on a pixel and eight arrow steps reach the pixel eight away;
  // the selection includes both, so the PNG is 9 × 9.
  const bytes = await readFile(path.join(assets, capture));
  assert.equal(bytes.readUInt32BE(16), 9);
  assert.equal(bytes.readUInt32BE(20), 9);
  await noStaging();
  console.log('PASS native capture cancellation, keyboard crop, hidden app windows and restoration');
}
