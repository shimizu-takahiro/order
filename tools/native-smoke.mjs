import assert from 'node:assert/strict';
import { readFile, realpath, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';

function windowsPath(value) {
  return path.win32.normalize(value).replace(/^[a-z]:/, (drive) => drive.toUpperCase());
}

export async function checkNativeLaunches({
  root,
  roaming,
  workspace,
  executable,
  launcher,
  summon,
  key,
  insert,
  hidden,
  field,
  notice,
  logRows,
}) {
  const document = path.join(workspace, '報告 summary.md');
  const attached = path.join(root, '添付 outside.txt');
  const web = 'https://example.invalid/report?q=a%2Fb&v=%22note%22';
  const script = 'shortcut.url';
  await Promise.all([
    writeFile(document, '# Disposable document'),
    writeFile(attached, 'Disposable text'),
    writeFile(path.join(workspace, script), 'Fixture with a rejected extension'),
    writeFile(path.join(roaming, 'clipboard.json'), JSON.stringify([path.basename(attached)])),
  ]);

  async function operations() {
    let content;
    try {
      content = await readFile(path.join(roaming, 'native-launches.jsonl'), 'utf8');
    } catch (error) {
      if (error.code === 'ENOENT') return [];
      throw error;
    }
    return content.trim().split('\n').map((line) => {
      const entry = JSON.parse(line);
      if (['show', 'code', 'document'].includes(entry.kind))
        entry.target = windowsPath(entry.target);
      if (entry.executable) entry.executable = windowsPath(entry.executable);
      return entry;
    });
  }

  const expected = [];
  async function recorded(entry) {
    expected.push(entry);
    await until(async () => (await operations()).length >= expected.length, 'native ' + entry.kind);
    assert.deepEqual(await operations(), expected);
  }

  const show = { kind: 'show', target: windowsPath(workspace) };
  let epoch = 0;
  async function open() {
    await summon('Alt+Space');
    epoch = await until(async () => {
      const latest = (await logRows()).findLast((row) => row.event === 'summon');
      return latest?.epoch > epoch && latest.epoch;
    }, 'native suite summon epoch');
  }
  async function rejectForgedConfirmation(text, confirmedTarget) {
    const error = await launcher.evaluate(`(async () => {
      const invoke = (command, args) => window.__TAURI_INTERNALS__.invoke(command, args);
      const {workspace, workspaceRevision} = await invoke('get_catalog');
      return invoke('submit', {epoch: ${epoch}, request: {
        action: { kind: 'open', target: { kind: 'text', text: ${JSON.stringify(text)} },
          confirmedTarget: ${JSON.stringify(confirmedTarget)} },
        filter: '', submissionId: crypto.randomUUID(), workspace, workspaceRevision,
      }}).then(() => '', String);
    })()`);
    assert.match(error, /Preview the OPEN target before confirming/);
    assert.deepEqual(await operations(), expected);
  }
  await open();
  await rejectForgedConfirmation(web, web);
  await insert('show');
  assert.deepEqual(await operations(), []);
  await key('Enter');
  await hidden();
  await recorded(show);

  await open();
  await insert('code ');
  assert.equal(await field(), '');
  await key('Enter');
  await hidden();
  await recorded({ kind: 'code', target: show.target, executable: windowsPath(executable) });

  async function preview(value) {
    await key('Enter');
    await until(
      () => launcher.evaluate('document.querySelector(".open-target")?.textContent')
        .then((displayed) => displayed?.includes(value)),
      `OPEN preview for ${value}`,
    );
    assert.deepEqual(await operations(), expected);
  }
  async function confirm(entry) {
    await key('Enter');
    await hidden();
    await recorded(entry);
  }
  const realDocument = await realpath(document);
  await open();
  await insert('open ');
  await insert(path.basename(document));
  await preview(realDocument);
  const revision = () => launcher.evaluate(
    "window.__TAURI_INTERNALS__.invoke('get_catalog').then((catalog) => catalog.workspaceRevision)",
  );
  const previewRevision = await revision();
  assert.equal(typeof previewRevision, 'string');
  await launcher.evaluate("window.__TAURI_INTERNALS__.invoke('reload_settings')");
  assert.equal(await revision(), previewRevision, 'unchanged settings preserve the workspace revision');
  assert.ok(
    (await launcher.evaluate('document.querySelector(".open-target")?.textContent'))?.includes(realDocument),
    'unchanged settings preserve the OPEN preview',
  );
  await confirm({ kind: 'document', target: windowsPath(realDocument) });

  await open();
  await insert('open ');
  await insert(web);
  await preview(web);
  await insert('#revised');
  assert.equal(await field(), web + '#revised');
  assert.equal(await launcher.evaluate('document.querySelector(".open-target")?.textContent'), undefined);
  await rejectForgedConfirmation(web + '#revised', web);
  await preview(web + '#revised');
  await confirm({ kind: 'web', target: web + '#revised' });

  for (const rejected of [
    script,
    `..\\${path.basename(attached)}`,
    attached,
    '\\\\order-invalid\\fixture\\document.txt',
    '\\\\.\\C:\\document.txt',
    'file:///C:/document.txt',
  ]) {
    await open();
    await insert('open ');
    await insert(rejected);
    await key('Enter');
    await until(
      () => launcher.evaluate('!!document.querySelector(".error[role=alert]")'),
      'OPEN restriction',
    );
    assert.equal(await field(), rejected);
    assert.deepEqual(await operations(), expected);
    await key('Backspace', 2 | 8); // Clear draft before the next case.
    await key('Escape');
    await hidden();
  }

  const realAttached = await realpath(attached);
  await open();
  await insert('open ');
  await launcher.evaluate(
    'document.querySelector("textarea").dispatchEvent(new ClipboardEvent("paste",{bubbles:true,cancelable:true,clipboardData:new DataTransfer()}))',
  );
  await until(
    () => launcher.evaluate('document.querySelector(".chip")?.title'),
    'disk attachment in OPEN',
  );
  await preview(realAttached);
  await confirm({ kind: 'document', target: windowsPath(realAttached) });
  console.log('PASS SHOW, configured CODE, OPEN confirmation, document restrictions and attachment');

  const hold = path.join(roaming, 'native-show-hold');
  await writeFile(hold, '');
  await writeFile(path.join(roaming, 'native-show-fail'), '');
  try {
    await open();
    await insert('show ');
    await key('Enter');
    await hidden();
    await recorded(show);
    await open();
    await insert('newer draft');
    assert.equal(await field(), 'newer draft');
  } finally {
    await rm(hold, { force: true });
  }
  await notice('Fixture could not open workspace');
  assert.equal(await field(), 'newer draft');
  assert.deepEqual(await operations(), expected);
  console.log('PASS slow SHOW leaves the next summon usable and preserves its draft after failure');
}
