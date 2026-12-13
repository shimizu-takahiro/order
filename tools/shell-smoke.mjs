// Exercises the actual release binary and WebView2 on a private Windows desktop.
// No SendInput, clipboard use, desktop switching or writes to the user's Order profile.
import assert from 'node:assert/strict';
import { spawn, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { copyFile, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { createInterface } from 'node:readline';
import path from 'node:path';
import { tmpdir } from 'node:os';
import { setTimeout as delay } from 'node:timers/promises';
import { connect, until } from './cdp.mjs';
import { checkProviders } from './provider-smoke.mjs';
import { checkWorkspaces } from './workspace-smoke.mjs';
import { checkChat } from './chat-smoke.mjs';
import { checkConversations } from './conversation-smoke.mjs';
import { replyReady } from './conversation-fixture.mjs';
import { seedNotes, checkTaskActions } from './task-smoke.mjs';
import { checkEditor } from './task-editor-check.mjs';
import { checkAttachments, checkCaptureAndPaste } from './attachment-smoke.mjs';
import { checkNativeLaunches } from './native-smoke.mjs';
import { checkPickers } from './picker-smoke.mjs';
import { checkSearch } from './search-smoke.mjs';
import { checkNotes } from './notes-smoke.mjs';
import { editorMarker, fixtureEnvironment, requireFixture, scriptedAgentMarker, shellMarker, systemDirectory } from './smoke-fixtures.mjs';

const binary = path.resolve(process.argv[2] ?? 'target/release/order.exe');
const fixture = path.resolve(process.argv[3] ?? 'target/debug/examples/shell_fixture.exe');
const measure = process.env.ORDER_SKIP_PERFORMANCE !== '1';
const editorSource = process.env.ORDER_EDITOR_FIXTURE ?? process.env.ORDER_SEARCH_FIXTURE;
const editorDefault = measure ? 'target/release/examples/editor_launcher.exe' : 'target/debug/examples/editor_launcher.exe';
const agentSource = path.resolve(process.env.ORDER_SCRIPTED_AGENT ?? 'target/debug/examples/scripted_agent.exe');
const conversationSuite = process.env.ORDER_CONVERSATION_SUITE === '1';
const searchSuite = !conversationSuite && process.env.ORDER_SEARCH_SUITE === '1';
const notesSuite = !conversationSuite && !searchSuite && process.env.ORDER_NOTES_SUITE === '1';
const accessSuite = !conversationSuite && !searchSuite && !notesSuite && process.env.ORDER_ACCESS_SUITE === '1';
const settingsSuite = !conversationSuite && !searchSuite && !notesSuite && !accessSuite && process.env.ORDER_SETTINGS_SUITE === '1';
const execSuite = !conversationSuite && !searchSuite && !notesSuite && !accessSuite && !settingsSuite && process.env.ORDER_EXEC_SUITE === '1';
const presenterSuite = process.env.ORDER_PRESENTER_SUITE === '1';
const recordingSuite = conversationSuite || searchSuite || notesSuite || accessSuite || settingsSuite || execSuite || presenterSuite;
if (!measure || !recordingSuite) {
  const running = execFileSync(path.join(systemDirectory(), 'tasklist.exe'),
    ['/FI', 'IMAGENAME eq order.exe', '/FO', 'CSV', '/NH'],
    { encoding: 'utf8', windowsHide: true },
  );
  assert.ok(
    !running.toLowerCase().includes('"order.exe"'),
    'Close the running Order instance before this isolated single-instance test.',
  );
}
if (!measure) {
  assert.ok(
    !Object.keys(process.env).some((name) => /^(ORDER_LIVE_|ORDER_SIGNED_OUT_COPILOT$)/i.test(name) && process.env[name] === '1'),
    'Functional-only smoke uses fixture providers and recorded native operations.',
  );
  await requireFixture(fixture, shellMarker);
  await requireFixture(agentSource, scriptedAgentMarker);
}
const root = await mkdtemp(path.join(tmpdir(), 'order-shell-'));
const roaming = path.join(root, 'roaming'),
  local = path.join(root, 'local'),
  profile = path.join(root, 'wv');
const config = path.join(roaming, 'Order', 'config.toml'),
  store = path.join(local, 'Order', 'state.json');
await Promise.all([roaming, local, profile].map((p) => mkdir(p, { recursive: true })));
await writeFile(path.join(roaming, 'order-test-profile'), '');
const notes = await seedNotes(root, roaming);
const tmp = path.join(root, 'temp');
await mkdir(tmp);
const chatWorkspace = path.join(root, 'agent workspace');
await mkdir(chatWorkspace);
const pickerSuite = !recordingSuite && process.env.ORDER_PICKER_SUITE === '1';
const providerSuite = !recordingSuite && !pickerSuite && process.env.ORDER_PROVIDER_SUITE === '1';
const signedOut = !recordingSuite && !pickerSuite && !providerSuite && process.env.ORDER_SIGNED_OUT_COPILOT === '1';
const live =
  !recordingSuite && !pickerSuite && !providerSuite &&
  (signedOut || process.env.ORDER_LIVE_COPILOT === '1' || process.env.ORDER_LIVE_WORKSPACES === '1');
let cli = live
  ? process.env.ORDER_TEST_COPILOT ||
    path.join(process.env.LOCALAPPDATA, 'Microsoft/WinGet/Links/copilot.exe')
  : agentSource;
if (!live && process.env.ORDER_SCRIPTED_AGENT) {
  cli = path.join(root, 'scripted_agent.exe');
  await copyFile(agentSource, cli);
}
await mkdir(path.dirname(config), { recursive: true });
const tomlPath = (p) => JSON.stringify(p.replaceAll('\\', '/'));
await writeFile(
  config,
  (await readFile('crates/order-core/config.default.toml', 'utf8'))
    .replace('command = "auto"', 'command = ' + tomlPath(cli))
    .replace('path = "~"', 'path = ' + tomlPath(chatWorkspace)),
);
const workspaceSuite = process.env.ORDER_WORKSPACE_SUITE === '1' || process.env.ORDER_LIVE_WORKSPACES === '1';
if (workspaceSuite || pickerSuite) {
  const alternate = path.join(root, 'second workspace');
  await mkdir(alternate);
  await writeFile(
    config,
    (await readFile(config, 'utf8')) +
      '\n[[workspaces]]\nname = "research"\npath = ' +
      tomlPath(alternate) +
      '\nagent = "copilot"\npermission = "deny-requests"\n',
  );
}
if (providerSuite) {
  let extra =
    '\n[commands.brief]\ntitle="Brief"\nenabled=true\naliases=["brief","b"]\nkeywords=["summarize"]\ntarget={kind="prompt", template="Brief: {text}"}\n' +
    '[commands.checkin]\ntitle="checkin"\nenabled=true\ntarget={kind="prompt", template="Daily check-in"}\n';
  for (const name of ['gemini', 'claude', 'codex']) {
    const dir = path.join(root, name + ' project'),
      exe = path.join(root, 'fixture-' + name + '.exe');
    await mkdir(dir);
    await copyFile(cli, exe);
    extra +=
      '\n[agents.' +
      name +
      ']\ncommand=' +
      tomlPath(exe) +
      '\nmodel="fixture-alt"\n[[workspaces]]\nname="' +
      name +
      '"\nagent="' +
      name +
      '"\npermission="deny-requests"\npath=' +
      tomlPath(dir) +
      '\n';
  }
  await writeFile(config, (await readFile(config, 'utf8')) + extra);
}
const env = {
  ...(measure ? process.env : fixtureEnvironment()),
  ...(!live && { COPILOT_ALLOW_ALL: '1', COPILOT_ASSISTED_APPROVAL: '1' }),
  APPDATA: roaming,
  TEMP: tmp,
  TMP: tmp,
  LOCALAPPDATA: local,
  WEBVIEW2_USER_DATA_FOLDER: profile,
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:
    '--remote-debugging-port=0 --remote-debugging-address=127.0.0.1',
};
if (!measure) {
  env.HOME = root;
  env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS += ' --disable-background-networking --disable-sync';
}
if (signedOut || !measure) {
  env.COPILOT_HOME = path.join(root, 'empty-copilot');
  env.GH_CONFIG_DIR = path.join(root, 'empty-gh');
  await Promise.all([env.COPILOT_HOME, env.GH_CONFIG_DIR].map((p) => mkdir(p)));
  for (const key of [
    'GITHUB_TOKEN',
    'GH_TOKEN',
    'COPILOT_GITHUB_TOKEN',
    'COPILOT_PROVIDER_BASE_URL',
    'COPILOT_PROVIDER_API_KEY',
    'COPILOT_PROVIDERS_CONFIG',
  ])
    delete env[key];
}
let host,
  closed,
  lines,
  launcher,
  popup,
  appPid,
  desktopGeneration = 0;
async function driver(command) {
  if (command) host.stdin.write(command + '\n');
  let timer;
  try {
    const { value, done } = await Promise.race([
      lines.next(),
      new Promise(
        (_, reject) => (timer = setTimeout(() => reject(Error('Fixture timeout: ' + command)), 12000)),
      ),
    ]);
    if (done) throw Error('Fixture exited before ' + command);
    const msg = JSON.parse(value);
    if (msg.error) throw Error(msg.error);
    return msg.ok ?? msg;
  } finally {
    clearTimeout(timer);
  }
}
async function open(conflict, executable = binary, start = 'start') {
  // Each host owns a different Win32 desktop. WebView2 browser processes can
  // outlive the app briefly; sharing their profile across desktops can attach
  // a new controller to a browser that is already shutting down.
  const desktopProfile = path.join(profile, String(++desktopGeneration));
  await mkdir(desktopProfile);
  env.WEBVIEW2_USER_DATA_FOLDER = desktopProfile;
  host = spawn(fixture, [executable], { env, windowsHide: true, stdio: ['pipe', 'pipe', 'inherit'] });
  closed = once(host, 'close');
  lines = createInterface({ input: host.stdout, crlfDelay: Infinity })[Symbol.asyncIterator]();
  await driver();
  if (conflict) await driver('reserve');
  appPid = await driver(start);
  console.log('fixture process', appPid);
  const data = path.join(desktopProfile, 'EBWebView');
  [launcher, popup] = await Promise.all(
    ['launcher', 'popup'].map((label) =>
      connect(data, (t) => t.type === 'page' && t.url.endsWith('/' + label + '.html')),
    ),
  );
  await until(
    () => launcher.evaluate('document.querySelectorAll(".row").length>=3'),
    'launcher catalogue',
  );
}
async function stop() {
  launcher?.close();
  popup?.close();
  launcher = popup = undefined;
  if (host) {
    host.stdin.end();
    await closed;
    host = undefined;
  }
}
const field = () => launcher.evaluate('document.querySelector("textarea").value');
const titles = () => launcher.evaluate('Array.from(document.querySelectorAll(".row"),e=>e.innerText)');
const logRows = async () => {
  const logs = path.join(local, 'Order', 'logs');
  const file = (await readdir(logs)).sort().at(-1);
  return (await readFile(path.join(logs, file), 'utf8'))
    .trim()
    .split('\n')
    .map((l) => JSON.parse(l));
};
async function key(key, mods = 0, type = 'both') {
  const names = { Enter: 13, Escape: 27, Backspace: 8, Tab: 9, ArrowDown: 40, '.': 190 };
  const code = names[key] ?? (key.length === 1 ? key.toUpperCase().charCodeAt(0) : 0);
  for (const dir of type === 'both' ? ['keyDown', 'keyUp'] : [type])
    await launcher.call('Input.dispatchKeyEvent', {
      type: dir,
      key,
      modifiers: mods,
      windowsVirtualKeyCode: code,
      ...(dir === 'keyDown' && key === 'Enter' && mods === 8 ? { text: '\r' } : {}),
    });
}
const insert = (text) => launcher.call('Input.insertText', { text });
const notice = (text) =>
  until(
    () =>
      popup
        .evaluate('document.querySelector(".notice-text")?.textContent')
        .then((s) => s?.includes(text)),
    'notice ' + text,
  );
async function hidden() {
  await until(() => driver('bounds').then((b) => b.cloaked), 'launcher cloak');
}
async function shown() {
  await until(() => driver('bounds').then((b) => !b.cloaked), 'visible launcher');
}
async function shownWithFocus() {
  await shown();
  await until(
    () => launcher.evaluate('document.activeElement===document.querySelector("textarea")'),
    'composer focus',
  );
}
async function summon(shortcut) {
  await driver('hotkey ' + shortcut);
  await shownWithFocus();
}
async function panel(filter) {
  await key('k', 2);
  await insert(filter);
  await key('Enter');
}
async function moveAndRemember() {
  // Let the renderer deliver its ResizeObserver notification before the
  // fixture sends SetWindowPos and WM_EXITSIZEMOVE on separate calls.
  const height = await launcher.evaluate(`new Promise((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => {
      resolve(Math.ceil(document.querySelector('.shell').getBoundingClientRect().height));
    }));
  })`);
  const area = await driver('work-area');
  const nativeHeight = Math.min(area.height, Math.round(Math.max(96, Math.min(520, height)) * area.scale));
  await until(() => driver('bounds').then((bounds) => bounds.height === nativeHeight), 'launcher resize before drag');

  await driver('move');
  const { x, y } = await driver('bounds');
  assert.equal(x, 44, 'drag moved launcher x');
  assert.equal(y, 88, 'drag moved launcher y');
  const movedArea = await driver('work-area');
  await until(async () => {
    const { positions } = JSON.parse(await readFile(store, 'utf8'));
    return Object.values(positions).some(([left, top]) =>
      movedArea.left + Math.round(left * movedArea.width) === x &&
      movedArea.top + Math.round(top * movedArea.height) === y,
    );
  }, 'remember exact drag coordinates');
}
async function privateFixtureBinary(fallback = editorDefault) {
  const source = path.resolve(editorSource ?? fallback);
  if (!measure || recordingSuite || editorSource) await requireFixture(source, editorMarker);
  const executable = path.join(root, 'private-opener', 'order.exe');
  await mkdir(path.dirname(executable));
  await copyFile(source, executable);
  return executable;
}
async function run() {
  if (recordingSuite) {
    const alternate = path.join(root, '資料 workspace'),
      executable = path.join(root, 'editor 日本語', 'Code.exe');
    await writeFile(path.join(roaming, 'order-native-fixture'), '');
    if (searchSuite) {
      await Promise.all([mkdir(alternate), mkdir(path.dirname(executable))]);
      await writeFile(executable, 'Recording fixture only');
      await writeFile(
        config,
        (await readFile(config, 'utf8'))
          .replace(/^(code\s*=\s*)"auto"/m, '$1' + tomlPath(executable))
          .replace(/^(batch_size\s*=\s*)\d+/m, (_, prefix) => prefix + '1')
          .replace(/^(max_hits\s*=\s*)\d+/m, (_, prefix) => prefix + '2') +
          '\n[[workspaces]]\nname = "search-alternate"\npath = ' + tomlPath(alternate) + '\n',
      );
    }
    const searchExecutable = await privateFixtureBinary('target/debug/examples/editor_launcher.exe');
    await writeFile(path.join(roaming, 'order-search-fixture'), editorMarker);
    env.ORDER_TEST_SEARCH_FIXTURE = editorMarker;
    const exec = execSuite ? await import('./exec-smoke.mjs') : undefined;
    const execFixture = exec && await exec.prepareExecFixture({
      root, roaming, config, workspace: chatWorkspace,
      source: path.resolve(process.env.ORDER_COMMAND_FIXTURE ?? 'target/debug/examples/command_fixture.exe'),
    });
    if (exec) env.ORDER_TEST_COMMAND_FIXTURE = exec.commandMarker;
    const openLauncher = async () => {
      await driver('tray-open');
      await shownWithFocus();
    };
    if (presenterSuite) {
      const { checkPresenter } = await import('./presenter-smoke.mjs');
      for (const withText of [false, true]) {
        await open(false, searchExecutable, withText ? 'start-presenter-text' : 'start-presenter');
        await checkPresenter({ launcher, popup, openLauncher, insert, key, hidden, roaming, driver, logRows, withText });
        await driver('quit');
        await stop();
      }
      return;
    }
    await open(false, searchExecutable);
    const input = { launcher, openLauncher, insert, key, hidden, field };
    if (conversationSuite)
      await checkConversations({ ...input, root, notes, roaming, driver, popup });
    else if (searchSuite)
      await checkSearch({ ...input, roaming, workspace: chatWorkspace, alternate, executable, popup });
    else if (notesSuite) await checkNotes({ ...input, notes, roaming, driver, popup });
    else {
      const context = { ...input, root, notes, roaming, local, config, driver, popup, workspace: chatWorkspace };
      if (accessSuite) {
        const { checkAccess } = await import('./access-smoke.mjs');
        await checkAccess(context);
      } else {
        const connectSettings = () => connect(path.join(env.WEBVIEW2_USER_DATA_FOLDER, 'EBWebView'),
          (target) => target.type === 'page' && target.url.endsWith('/settings.html'));
        if (exec) await exec.checkExec({ ...context, connectSettings, fixture: execFixture });
        else {
          const { checkSettings } = await import('./settings-smoke.mjs');
          await checkSettings({ ...context, connectSettings });
        }
      }
    }
    await driver('quit');
    return;
  }
  if (pickerSuite) {
    await open(false);
    await checkPickers({ notes, launcher, summon, insert, key, hidden, field });
    await driver('quit');
    return;
  }
  if (process.env.ORDER_NATIVE_SUITE === '1') {
    const workspace = path.join(root, '資料 workspace'),
      executable = path.join(root, 'editor 日本語', 'Code.exe');
    await Promise.all([mkdir(workspace), mkdir(path.dirname(executable))]);
    await writeFile(executable, 'Recording fixture only');
    await writeFile(path.join(roaming, 'order-native-fixture'), '');
    await writeFile(
      config,
      (await readFile(config, 'utf8'))
        .replace(tomlPath(chatWorkspace), tomlPath(workspace))
        .replace(/^(code\s*=\s*)"auto"/m, '$1' + tomlPath(executable)),
    );
    await open(false, await privateFixtureBinary());
    await checkNativeLaunches({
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
    });
    await driver('quit');
    return;
  }
  if (workspaceSuite || providerSuite) {
    await open(false);
    const pages = () => ({ launcher, popup });
    const restart = async () => {
      await driver('quit');
      await stop();
      await open(false);
    };
    await (providerSuite ? checkProviders : checkWorkspaces)({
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
    });
    await driver('quit');
    return;
  }
  if (process.env.ORDER_CHAT_ONLY === '1' || live) {
    await open(false);
    await checkChat({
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
    });
    return;
  }
  await open(true);
  const original = await readFile(config, 'utf8');
  await notice('hotkeys.launcher');
  assert.equal(
    await popup.evaluate("window.__TAURI_INTERNALS__.invoke('get_catalog').then(()=>false,()=>true)"),
    true,
  );
  assert.equal((await driver('bounds')).fgPopup, false);
  await driver('tray-open');
  await shown();
  const area = await driver('work-area');
  const initial = await driver('bounds');
  assert.equal(initial.x, area.left + Math.floor((area.width - initial.width) / 2));
  assert.equal(
    initial.y,
    area.top + Math.floor((area.height - Math.min(area.height, Math.round(520 * area.scale))) / 2),
  );
  if (measure && process.env.ORDER_SHELL_PREVIEW) {
    await delay(100);
    const shot = await launcher.call('Page.captureScreenshot', { format: 'png' });
    await writeFile(process.env.ORDER_SHELL_PREVIEW, Buffer.from(shot.data, 'base64'));
  }
  await key('Escape');
  await hidden();
  console.log('PASS startup collision, warning notice and tray Open Order command');
  await driver('release');
  await writeFile(config, original.replace('Alt+Space', 'Ctrl+Shift+F9'));
  await until(() => driver('registered'), 'rebound launcher registration');
  // Try to change both chords while another app owns the proposed popup key.
  await driver('reserve');
  const working = original.replace('Alt+Space', 'Ctrl+Shift+F9');
  await writeFile(
    config,
    working.replace('Ctrl+Shift+F9', 'Ctrl+Shift+F10').replace('Alt+Shift+Space', 'Alt+Space'),
  );
  await notice('hotkeys.popup');
  assert.equal(await driver('registered'), true, 'previous launcher registration retained');
  assert.equal(await driver('registered-popup'), true, 'previous popup registration retained');
  assert.equal(await driver('registered-candidate'), false, 'new launcher registration undone');
  const retained = await launcher.evaluate("window.__TAURI_INTERNALS__.invoke('get_catalog')");
  assert.equal(retained.hotkey, 'Ctrl+Shift+F9');
  await driver('release');
  await writeFile(config, working);
  await launcher.evaluate("window.__TAURI_INTERNALS__.invoke('reload_settings')");
  console.log('PASS conflicting popup rebind preserves both shortcuts and the live config');
  await summon('Ctrl+Shift+F9');
  for (const char of 't buy milk') await insert(char);
  await key('Enter');
  await notice('Added to ' + notes.day());
  await hidden();
  assert.equal((await driver('bounds')).fgPopup, false);
  await until(() => driver('bounds').then((b) => !b.popup), 'confirmation expires', 3500);
  // Start typing immediately after the native shortcut message, before a paint acknowledgement.
  await driver('hotkey Ctrl+Shift+F9');
  await insert('d shipped');
  await until(
    () => launcher.evaluate('document.querySelector("#results .task[aria-selected=true] .task-text")?.textContent === "Log as done: shipped"'),
    'rendered log completion',
  );
  await key('Enter');
  await notice('Logged in ' + notes.day());
  await hidden();
  assert.equal(await popup.evaluate('document.hasFocus()'), false);
  console.log('PASS hot reload, alias, task dispatch, notice expiry and nonactivation');
  const noteP95 = await checkTaskActions({
    fixture: notes,
    summon,
    insert,
    key,
    field,
    launcher,
    hidden,
    notice,
    logRows,
    measure,
  });
  await checkAttachments({ root, tmp, notes, launcher, driver, summon, insert, key, hidden, field });
  if (process.env.ORDER_INPUT_FIXTURE === '1' || process.env.ORDER_LIVE_OBSIDIAN === '1') {
    const privateBin = await privateFixtureBinary();
    async function restart(executable) {
      await driver('quit');
      await stop();
      await open(false, executable);
    }
    if (!measure) {
      await writeFile(path.join(roaming, 'order-native-fixture'), '');
      await writeFile(path.join(roaming, 'order-search-fixture'), editorMarker);
      env.ORDER_TEST_SEARCH_FIXTURE = editorMarker;
    }
    await restart(privateBin);
    await checkCaptureAndPaste({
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
    });
    delete env.ORDER_TEST_SEARCH_FIXTURE;
    await restart(binary);
    if (process.env.ORDER_LIVE_OBSIDIAN === '1') {
      await checkEditor({
        notes,
        env,
        launcher,
        summon,
        insert,
        key,
        hidden,
        usePrivateOpener: async (exe) => {
          env.ORDER_TEST_EDITOR = exe;
          await restart(privateBin);
        },
      });
      await restart(binary);
    }
  }
  await driver('second');
  await shown();
  await insert('xyz');
  assert.equal((await titles()).length, 1);
  await key('Enter');
  await until(
    () => popup.evaluate('document.querySelector(".question")?.textContent.includes("xyz")'),
    'ASK fallback question',
  );
  await hidden();
  await driver('hotkey Alt+Shift+Space');
  await replyReady(launcher);
  assert.equal(await popup.evaluate('!!document.querySelector("textarea")'), false);
  await key('Escape');
  await shownWithFocus();
  await key('Escape');
  await popup.evaluate('document.querySelector("[aria-label=\\"Hide conversation\\"]").click()');
  await hidden();
  await summon('Ctrl+Shift+F9');
  await insert('d ');
  await key('Backspace');
  assert.equal(await launcher.evaluate('!!document.querySelector(".pill")'), false);
  await insert('a ');
  await insert('retain this draft');
  await key('k', 2);
  await insert('reset window');
  assert.deepEqual(await titles(), ['Reset window position']);
  await key('Escape');
  assert.equal(await field(), 'retain this draft');
  assert.equal((await driver('bounds')).cloaked, false);
  await key('Escape', 0, 'keyDown');
  assert.equal((await driver('bounds')).cloaked, false);
  await key('Escape', 0, 'keyUp');
  await hidden();
  await summon('Ctrl+Shift+F9');
  assert.equal(await field(), 'retain this draft');
  await key('Backspace', 2 | 8); // Ctrl+Shift+Backspace
  if (measure) {
    await panel('latency');
    await until(() => launcher.evaluate('!!document.querySelector(".metrics")'), 'debug overlay');
    await panel('latency');
    await until(
      () => launcher.evaluate('!document.querySelector(\'.metrics, [aria-label="Available commands"]\')'),
      'debug overlay and commands panel dismissed',
    );
  }
  console.log('PASS second instance, ASK fallback, action panel, Escape up, retained draft');
  await moveAndRemember();
  await writeFile(config, '[launcher]\ninvalid = [');
  await notice('config.toml line');
  await key('Escape');
  await hidden();
  await summon('Ctrl+Shift+F9');
  await driver('focus-launcher');
  await driver('background');
  await hidden();
  await summon('Ctrl+Shift+F9');
  await driver('focus-launcher');
  await until(() => launcher.evaluate('document.hasFocus()'), 'private desktop focus before editing');
  await insert('a ');
  await driver('background');
  await until(
    () => launcher.evaluate('!!document.querySelector(".shell.dim")'),
    'nonempty dimmed draft',
  );
  assert.equal((await driver('bounds')).cloaked, false);
  await summon('Ctrl+Shift+F9');
  await driver('focus-launcher');
  await until(
    () =>
      launcher.evaluate(
        'document.hasFocus() && document.activeElement === document.querySelector("textarea") && !document.querySelector(".shell.dim")',
      ),
    'refocused composer before IME',
  );
  await launcher.evaluate(
    "document.querySelector('textarea').addEventListener('compositionend',()=>{setTimeout(()=>window.fixtureImeCommitted=true,0)},{once:true})",
  );
  await launcher.call('Input.imeSetComposition', { text: 'かな', selectionStart: 2, selectionEnd: 2 });
  await launcher.call('Input.dispatchKeyEvent', {
    type: 'keyDown',
    key: 'Enter',
    windowsVirtualKeyCode: 229,
  });
  assert.equal((await driver('bounds')).cloaked, false);
  await insert('かな');
  await until(
    async () =>
      (await field()) === 'かな' && (await launcher.evaluate('window.fixtureImeCommitted===true')),
    'IME commit delivered before the separate submit key',
  );
  await key('Enter');
  await until(
    () => popup.evaluate('document.querySelector(".question")?.textContent.includes("かな")'),
    'IME question',
  );
  await hidden();
  console.log('PASS blur, refocus and WebView2 Japanese composition');
  if (measure) {
    await summon('Ctrl+Shift+F9');
    await writeFile(config, working.replace('draft_keep_seconds = 120', 'draft_keep_seconds = 1'));
    await delay(450);
    await insert('expiry');
    await key('Escape');
    await hidden();
    await delay(1100);
    await summon('Ctrl+Shift+F9');
    assert.equal(await field(), '');
    console.log('PASS syntax error, retained shortcut and configured draft expiry');
  } else {
    await writeFile(config, working);
    console.log('PASS syntax error and retained shortcut');
  }
  await driver('quit');
  await stop();
  await open(false);
  await summon('Ctrl+Shift+F9');
  const b = await driver('bounds');
  assert.equal(b.x, 44);
  assert.equal(b.y, 88);
  await launcher.evaluate(
    `document.querySelector('main[aria-label="Order launcher"]').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))`,
  );
  await until(
    () => driver('bounds').then((b) => b.x !== 44 || b.y !== 88),
    'double-click resets position',
  );
  await moveAndRemember();
  await panel('reset window');
  await until(() => driver('bounds').then((b) => b.x !== 44 || b.y !== 88), 'reset position');
  await key('Escape');
  await hidden();
  console.log('PASS position survives restart and reset');
  await writeFile(config, original);
  await until(() => driver('registered').then((registered) => !registered), 'previous shortcut released');
  if (measure) await checkSummonPerformance(noteP95);
  await driver('quit');
}

async function checkSummonPerformance(noteP95) {
  const prior = (await logRows()).filter((r) => r.event === 'summon').length;
  const count = Number(process.env.ORDER_SMOKE_SAMPLES ?? 30);
  for (let i = 0; i < count; i++) {
    await summon('Alt+Space');
    await until(
      async () => (await logRows()).filter((r) => r.event === 'summon').length > prior + i,
      'paint acknowledgement',
    );
    await key('Escape');
    await hidden();
  }
  const samples = (await logRows()).filter((r) => r.event === 'summon').slice(-count);
  const sorted = samples.map((r) => r.ms).sort((a, b) => a - b);
  assert.equal(
    samples.filter((r) => r.focused).length,
    count,
    'composer focus on every sampled summon',
  );
  assert.ok(
    sorted[Math.ceil(count * 0.95) - 1] <= 50,
    'warm hotkey-message-to-paint p95 exceeds 50 ms',
  );
  console.log(
    JSON.stringify({
      privateDesktopSamples: count,
      focused: samples.filter((r) => r.focused).length,
      p50: sorted[Math.ceil(count * 0.5) - 1],
      p95: sorted[Math.ceil(count * 0.95) - 1],
    }),
  );
  // Run every independent functional check even if storage latency varies.
  assert.ok(noteP95 <= 30, 'submit-to-written p95 exceeds 30 ms');
}
try {
  await run();
} catch (error) {
  if (popup) console.error('popup', await popup.evaluate('document.body.innerText').catch(String));
  console.error(
    'last shell events',
    await logRows()
      .then((r) => (measure ? r : r.filter((entry) => !Object.hasOwn(entry, 'ms'))).slice(-4))
      .catch(() => []),
  );
  if (launcher)
    console.error(
      'launcher',
      await launcher
        .evaluate('({text:document.body.innerText, focused:document.hasFocus()})')
        .catch(String),
    );
  if (host) console.error('windows', await driver('bounds').catch(String));
  throw error;
} finally {
  await stop();
  if (process.env.ORDER_KEEP_INSTALLER_FIXTURE !== '1')
    await rm(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
