import { until } from './cdp.mjs';

export const replyField = '[aria-label="Reply"]';
export const conversationView = '.conversation-bar';

export function invoke(client, command, args = {}) {
  return client.evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)},${JSON.stringify(args)})`,
  );
}

export function snapshot(popup, args = {}) {
  return invoke(popup, 'chat_snapshot', args);
}

export function rejection(client, command, args) {
  return client.evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)},${JSON.stringify(args)})
      .then(() => null, (error) => String(error))`,
  );
}

export function replyReady(launcher, id) {
  return until(
    () => launcher.evaluate(`(() => {
      const field = document.querySelector(${JSON.stringify(replyField)});
      return !!field && document.activeElement === field && !!field.closest(${JSON.stringify(conversationView)})?.dataset.authority && (${id === undefined}
        || field.closest(${JSON.stringify(conversationView)})?.dataset.thread === ${JSON.stringify(id)});
    })()`),
    id ? 'reply field for ' + id : 'reply field focused',
  );
}

export async function openReply(launcher, driver) {
  if (!(await launcher.evaluate(`!!document.querySelector(${JSON.stringify(replyField)})`)))
    await driver('hotkey Alt+Shift+Space');
  await replyReady(launcher);
}

export function setReply(launcher, text) {
  return launcher.evaluate(`(() => {
    const field = document.querySelector(${JSON.stringify(replyField)});
    field.focus();
    field.value = ${JSON.stringify(text)};
    field.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
}

export function button(launcher, label) {
  return launcher.evaluate(`(() => {
    const button = [...document.querySelectorAll('.conversation-bar button')].find((button) =>
      !button.disabled && (button.getAttribute('aria-label') ?? button.firstChild?.textContent.trim())
        === ${JSON.stringify(label)});
    button?.click();
    return !!button;
  })()`);
}

export async function sendReply(launcher, key) {
  await until(
    () => launcher.evaluate('!!document.querySelector(".conversation-reply .primary:enabled")'),
    'reply ready to send',
  );
  await key('Enter');
}

export async function reply(launcher, driver, key, text) {
  await openReply(launcher, driver);
  await setReply(launcher, text);
  await sendReply(launcher, key);
}

export async function openConversationList(launcher, key, insert, inConversation) {
  await key('k', 2);
  if (!inConversation) {
    await until(
      () => launcher.evaluate('document.activeElement?.getAttribute("aria-label") === "Commands"'),
      'command panel',
    );
    await insert('Conversations and pending requests');
    await until(
      () => launcher.evaluate(`document.querySelector('#results [aria-selected="true"]')
        ?.textContent.includes('Conversations and pending requests')`),
      'conversation command selected',
    );
    await key('Enter');
  }
  await until(
    () => launcher.evaluate('document.activeElement?.getAttribute("aria-label") === "Conversations"'),
    'conversation picker focused',
  );
}

export function chooseConversation(launcher, id, request) {
  const row = 'conversation-picker-' + encodeURIComponent(
    request ? 'request:' + JSON.stringify([id, request]) : 'reply:' + id,
  );
  return until(
    () => launcher.evaluate(`(() => {
      const row = document.getElementById(${JSON.stringify(row)});
      if (!row || row.disabled) return false;
      row.click();
      return true;
    })()`),
    request ? 'pending request row' : 'thread reply row',
  );
}
