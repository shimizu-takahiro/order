import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdir, readFile, writeFile, readdir } from 'node:fs/promises';
import path from 'node:path';
import { until } from './cdp.mjs';

export async function seedNotes(root, roaming) {
  const vault = path.join(root, 'Order tasks 日本語');
  const day = (ago = 0) => {
    const t = new Date();
    t.setDate(t.getDate() - ago);
    return [
      t.getFullYear(),
      String(t.getMonth() + 1).padStart(2, '0'),
      String(t.getDate()).padStart(2, '0'),
    ].join('-');
  };
  const file = (ago) => path.join(vault, 'Daily', day(ago).slice(0, 4), day(ago) + '.md');
  const config = path.join(vault, '.obsidian');
  await mkdir(config, { recursive: true });
  await mkdir(path.join(vault, 'Templates'));
  await writeFile(
    path.join(config, 'daily-notes.json'),
    JSON.stringify({ folder: 'Daily', format: 'YYYY/YYYY-MM-DD', template: 'Templates/daily' }),
  );
  await writeFile(
    path.join(vault, 'Templates', 'daily.md'),
    '\uFEFF# {{title}}\r\n\r\n## Tasks\r\n\r\n## Notes\r\n',
  );
  const registry = path.join(roaming, 'obsidian');
  await mkdir(registry, { recursive: true });
  await writeFile(
    path.join(registry, 'obsidian.json'),
    JSON.stringify({
      vaults: { deadbeefdeadbeef: { path: vault, open: true, ts: Date.now() } },
      cli: true,
    }),
  );
  for (const ago of [1, 7, 8]) {
    await mkdir(path.dirname(file(ago)), { recursive: true });
    await writeFile(
      file(ago),
      '# Tasks\n- [ ] previous ' + ago + '\n    keep continuation\n~~~\n- [ ] example\n~~~\n',
    );
  }
  return { vault, day, file };
}

export async function checkTaskActions({
  fixture,
  summon,
  insert,
  key,
  field,
  launcher,
  hidden,
  notice,
  logRows,
  measure = true,
}) {
  const { day, file } = fixture,
    today = file(0),
    yesterday = file(1);
  const open = () => summon('Ctrl+Shift+F9');
  const readToday = () => readFile(today, 'utf8');
  const rows = () =>
    launcher.evaluate('Array.from(document.querySelectorAll(".task"), e=>e.innerText)');
  const done = async () => {
    await open();
    await insert('d ');
    await until(async () => (await rows()).length > 1, 'open task list');
  };
  assert.equal(
    await readToday(),
    '\uFEFF# ' + day() + '\r\n\r\n## Tasks\r\n- [ ] buy milk\r\n- [x] shipped\r\n\r\n## Notes\r\n',
  );
  const before = await readFile(yesterday, 'utf8');
  await done();
  const items = await rows();
  assert.ok(items[0].includes('buy milk'));
  assert.ok(items[1].includes('previous 1'));
  assert.ok(items.some((v) => v.includes('previous 7')));
  assert.ok(items.every((v) => !v.includes('previous 8') && !v.includes('example')));
  await insert('previous 1');
  await key('Enter');
  await hidden();
  await until(
    async () =>
      (await readFile(yesterday, 'utf8')) === before.replace('[ ] previous 1', '[x] previous 1'),
    'exact historical checkbox',
  );
  await notice('Completed in ' + day(1));

  await open();
  await insert('t 買い物');
  await key('Enter', 8);
  await insert('りんご');
  assert.equal(await field(), '買い物\nりんご');
  await key('Enter');
  await hidden();
  await until(
    async () => (await readToday()).includes('- [ ] 買い物\r\n    りんご\r\n'),
    'multiline Japanese task',
  );
  await done();
  await insert('buy milk');
  await writeFile(today, (await readToday()).replace('- [ ] buy milk', '- [ ] different'));
  await until(async () => (await rows()).length === 1, 'external edit refresh', 3000);
  await key('Enter');
  assert.equal(await launcher.evaluate('document.querySelector(".primary").disabled'), true);
  assert.ok(!(await readToday()).includes('- [x] buy milk'));
  await insert('!');
  await key('Enter');
  await hidden();
  await until(
    async () => (await readToday()).includes('- [x] buy milk!'),
    'explicit log after stale selection',
  );

  // Deny file creation in the fixture note folder. The Windows directory
  // ReadOnly attribute alone is cosmetic; this ACL produces a real access error.
  const parent = path.dirname(today);
  const sid = /S-1-[\d-]+/.exec(
    execFileSync('whoami.exe', ['/user', '/fo', 'csv', '/nh'], { encoding: 'utf8' }),
  )[0];
  execFileSync('icacls.exe', [parent, '/deny', '*' + sid + ':(WD)'], { windowsHide: true });
  try {
    await open();
    await insert('t retry this draft');
    await key('Enter');
    await until(
      () =>
        launcher.evaluate(
          '!!document.querySelector("[role=alert]") && document.querySelector("textarea").value==="retry this draft"',
        ),
      'reopened draft',
    );
    assert.equal(await field(), 'retry this draft');
    assert.ok(!(await readToday()).includes('retry this draft'));
  } finally {
    execFileSync('icacls.exe', [parent, '/remove:d', '*' + sid], { windowsHide: true });
  }
  await key('Enter');
  await hidden();
  await until(
    async () => (await readToday()).split('- [ ] retry this draft').length === 2,
    'idempotent retry',
  );
  assert.ok((await readdir(parent)).every((name) => !name.startsWith('.order-')));
  console.log(
    'PASS vault discovery, template, eight-day task picker, stale selection, logging, CRLF, Unicode and denied-write retry',
  );
  if (!measure) return;

  const samples = Number(process.env.ORDER_WRITE_SAMPLES ?? 25);
  const baseline = (await logRows()).filter((r) => r.event === 'note-written').length;
  for (let i = 0; i < samples; i++) {
    await open();
    await insert('t timing ' + i);
    await key('Enter');
    await hidden();
    await until(
      async () => (await readToday()).includes('- [ ] timing ' + i + '\r\n'),
      'published sample',
    );
  }
  await until(
    async () =>
      (await logRows()).filter((r) => r.event === 'note-written').length >= baseline + samples,
    'write timing samples',
  );
  const writes = (await logRows())
    .filter((r) => r.event === 'note-written')
    .slice(baseline, baseline + samples);
  const ms = writes.map((r) => r.ms).sort((a, b) => a - b);
  assert.equal(ms.length, samples);
  const p95 = ms[Math.ceil(0.95 * samples) - 1];
  console.log(
    JSON.stringify({
      noteWrites: samples,
      medianMs: ms[Math.ceil(0.5 * samples) - 1],
      p95Ms: p95,
      vaultP95Ms: writes.map((r) => r.vault_ms).sort((a, b) => a - b)[Math.ceil(0.95 * samples) - 1],
    }),
  );
  return p95;
}
