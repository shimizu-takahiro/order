// Connect only to the debugging port written by a disposable test profile.
import { once } from 'node:events';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

export async function until(check, label, timeout = 15000) {
  let last;
  const deadline = Date.now() + timeout;
  do {
    try {
      const value = await check();
      if (value) return value;
    } catch (error) {
      last = error;
    }
    await delay(100);
  } while (Date.now() < deadline);
  throw Error(label + ' timed out' + (last ? ' (' + last.message + ')' : ''));
}

export async function connect(profile, matches) {
  const target = await until(async () => {
    const port = Number((await readFile(path.join(profile, 'DevToolsActivePort'), 'utf8')).split(/\r?\n/)[0]);
    return (await (await fetch('http://127.0.0.1:' + port + '/json/list')).json()).find(matches);
  }, 'fixture page');
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await once(socket, 'open');
  let seq = 0;
  const calls = new Map(),
    events = new Map();
  socket.onmessage = ({ data }) => {
    const msg = JSON.parse(data);
    if (msg.method) {
      events.get(msg.method)?.(msg.params);
      return;
    }
    const cb = calls.get(msg.id);
    if (!cb) return;
    calls.delete(msg.id);
    clearTimeout(cb.timer);
    msg.error ? cb.reject(Error(msg.error.message)) : cb.resolve(msg.result);
  };
  function call(method, params = {}) {
    return new Promise((resolve, reject) => {
      const id = ++seq;
      const timer = setTimeout(() => {
        calls.delete(id);
        reject(Error(method + ' timeout'));
      }, 10000);
      calls.set(id, { resolve, reject, timer });
      socket.send(JSON.stringify({ id, method, params }));
    });
  }
  async function evaluate(expression) {
    const r = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
    return r.result.value;
  }
  return { call, evaluate, on: (name, fn) => events.set(name, fn), close: () => socket.close() };
}
