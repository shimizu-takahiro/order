import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { until } from './cdp.mjs';

export async function checkPickers({ notes, launcher, summon, insert, key, hidden, field }) {
  const open = () => summon('Alt+Space');
  const evaluate = (expression) => launcher.evaluate(expression);
  const taskTexts = () => evaluate(`Array.from(document.querySelectorAll('#results .task-text'),
    row => row.textContent.trim())`);
  const selection = (selector) => evaluate(
    `document.querySelector(${JSON.stringify(selector)})?.textContent.trim()`,
  );
  const selectedTask = () => selection('#results .task[aria-selected=true] .task-text');
  const selectedWorkspace = () => selection('#picker-results [aria-selected=true] .row-title');

  await open();
  await insert('d ');
  await until(async () => (await selectedTask()) === 'previous 1', 'initial tasks');
  await key('ArrowDown');
  await until(async () => (await selectedTask()) === 'previous 7', 'second task selected');
  const recent = notes.file(1);
  const older = notes.file(7);
  const before = await readFile(recent, 'utf8');
  await writeFile(recent, before.replace('# Tasks\n', '# Tasks\n- [ ] inserted while open\n'));
  await until(async () => (await taskTexts()).includes('inserted while open'), 'watched task refresh', 4000);
  assert.equal(await selectedTask(), 'previous 7');

  const prior = await readFile(older, 'utf8');
  await writeFile(older, prior.replace('previous 7', 'revised historical task'));
  await until(async () => (await taskTexts()).includes('revised historical task'), 'selected task changed', 4000);
  assert.equal(await selectedTask(), undefined);
  await key('Enter');
  assert.equal(await readFile(older, 'utf8'), prior.replace('previous 7', 'revised historical task'));
  await key('Escape');
  await hidden();

  await open();
  await key('Backspace', 2 | 8);
  await insert('d revised historical task');
  await until(async () => (await selectedTask()) === 'revised historical task', 'task selection after reopening');
  await key('Enter');
  await hidden();
  await until(async () => (await readFile(older, 'utf8')).includes('- [x] revised historical task'), 'completed reopened task');

  await open();
  await insert('a keep this draft');
  await evaluate(`(() => {
    const transfer = new DataTransfer();
    transfer.items.add(new File(['example'], 'example.txt', {type:'text/plain'}));
    window.dispatchEvent(new DragEvent('drop', {dataTransfer: transfer, bubbles: true}));
  })()`);
  await until(() => evaluate('document.querySelectorAll(".chip").length === 1'), 'draft chip');
  await evaluate('document.querySelector("textarea").setSelectionRange(2, 6)');
  const checkDraft = async () => {
    await until(() => evaluate('document.activeElement === document.querySelector("textarea")'), 'composer focus restored');
    assert.equal(await field(), 'keep this draft');
    assert.deepEqual(await evaluate('[document.activeElement.selectionStart, document.activeElement.selectionEnd]'), [2, 6]);
    assert.equal(await evaluate('document.querySelectorAll(".chip").length'), 1);
  };
  await key('w', 2);
  await until(() => evaluate('document.activeElement?.getAttribute("aria-label") === "Workspaces"'), 'workspace picker focus');
  await key('Escape');
  await checkDraft();

  await key('k', 2);
  await insert('Choose AI model');
  await key('Enter');
  await until(() => evaluate('document.activeElement?.getAttribute("aria-label") === "AI models"'), 'model picker focus');
  await until(() => evaluate('document.querySelector("#picker-results")?.textContent.includes("Fixture alternate")'), 'scripted model options');
  await key('Escape');
  await checkDraft();

  await key('k', 2);
  await insert('Open conversation history');
  await key('Enter');
  await until(() => evaluate('document.activeElement?.getAttribute("aria-label") === "History"'), 'history picker focus');
  await until(() => evaluate('document.querySelector(".shell")?.textContent.includes("No saved conversations")'), 'empty history message');
  await key('Escape');
  await checkDraft();

  await key('Backspace', 2 | 8);
  await insert('switch research');
  await until(async () => (await selectedWorkspace()) === 'research', 'SWITCH selects the fixture workspace');
  await key('Enter');
  await until(async () => (await selection('.workspace-label')) === 'research', 'workspace switched');

  await key('k', 2);
  await insert('Choose AI model');
  await key('Enter');
  await until(() => evaluate('document.querySelector("#picker-results")?.textContent.includes("Fixture alternate")'), 'models for switched workspace');
  await insert('Fixture alternate');
  await until(async () => (await selectedWorkspace()) === 'Fixture alternate', 'alternate model selection');
  await key('Enter');
  await until(async () => (await evaluate("window.__TAURI_INTERNALS__.invoke('get_catalog')")).model === 'fixture-alt', 'alternate model applied');
  await until(() => evaluate('document.activeElement === document.querySelector("textarea")'), 'composer returns after model selection');

  await evaluate(`(() => {
    globalThis.fixtureCopies = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: async (text) => { fixtureCopies.push(text); } },
    });
  })()`);
  await insert('calc 2^3 + 4');
  await until(async () => (await selection('#results [role=option] .row-title')) === '12', 'CALC preview');
  await key('Enter');
  await until(async () => (await evaluate('fixtureCopies')).length === 1, 'stub clipboard write');
  assert.deepEqual(await evaluate('fixtureCopies'), ['12']);
  assert.equal(await field(), '2^3 + 4');

  await evaluate('document.querySelector("textarea").select()');
  await insert('1/0');
  await until(() => evaluate('!!document.querySelector("[role=alert]")'), 'CALC validation message');
  assert.equal(await evaluate('!!document.querySelector("#results [role=option]")'), false);
  await key('Enter');
  assert.deepEqual(await evaluate('fixtureCopies'), ['12']);
  console.log('PASS watched DONE selection, nested picker restoration, SWITCH and CALC');
}
