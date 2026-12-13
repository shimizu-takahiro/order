import { invoke } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import type { Attachment } from './types';

type WebView = { postMessageWithAdditionalObjects(message: string, objects: File[]): void };
type Reply = { seq: number; chip?: Attachment; error?: string };
const pending = new Map<number, (reply: Reply) => void>();
let sequence = 0;
export const release = (chips: Attachment[]) =>
  chips.length
    ? invoke<void>('remove_attachments', { ids: chips.map((c) => c.id) })
    : Promise.resolve();
export function listenForFiles() {
  return getCurrentWebviewWindow().listen<Reply>('order-file', ({ payload }) => {
    const resolve = pending.get(payload.seq);
    if (resolve) {
      pending.delete(payload.seq);
      resolve(payload);
    } else if (payload.chip) void release([payload.chip]);
  });
}
function nativeFile(file: File): Promise<Reply> {
  const seq = ++sequence;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(seq);
      reject(Error('Timed out reading dropped file'));
    }, 15000);
    pending.set(seq, (r) => {
      clearTimeout(timer);
      resolve(r);
    });
    try {
      const host = (window as unknown as { chrome: { webview: WebView } }).chrome.webview;
      host.postMessageWithAdditionalObjects('order-intake:' + seq, [file]);
    } catch (e) {
      pending.delete(seq);
      clearTimeout(timer);
      reject(e);
    }
  });
}
async function oneFile(file: File): Promise<Attachment> {
  // WebView2 rejects a virtual File synchronously when it has no disk path.
  let result: Reply | undefined;
  try {
    result = await nativeFile(file);
  } catch (e) {
    if (
      !(
        e instanceof TypeError ||
        (e instanceof DOMException && ['DataCloneError', 'NotSupportedError'].includes(e.name))
      )
    )
      throw e;
  }
  if (result?.error) throw Error(result.error);
  if (result?.chip) return result.chip;
  if (file.size > 20 * 1024 * 1024) throw Error('Virtual file exceeds 20 MiB');
  const name = btoa(
    Array.from(new TextEncoder().encode(file.name), (b) => String.fromCharCode(b)).join(''),
  );
  return invoke('attach_bytes', new Uint8Array(await file.arrayBuffer()), {
    headers: { 'x-order-name': name },
  });
}
export async function files(input: File[]): Promise<Attachment[]> {
  const results = await Promise.allSettled(input.map(oneFile));
  const chips = results.flatMap((r) => (r.status === 'fulfilled' ? [r.value] : []));
  const failure = results.find((r) => r.status === 'rejected');
  if (failure) {
    await release(chips);
    throw failure.reason;
  }
  return chips;
}
async function isShortcutFor(file: File, url: string) {
  if (!url || file.size > 64 * 1024) return false;
  const [header, ...lines] = (await file.text().catch(() => '')).trimStart().split(/\r?\n/);
  if (header.trim().toLowerCase() !== '[internetshortcut]') return false;
  for (const entry of lines) {
    const line = entry.trim();
    if (line.startsWith('[')) break;
    const match = /^URL\s*=\s*(.*)$/i.exec(line);
    if (match) return match[1] === url;
  }
  return false;
}
export interface Transfer {
  chips: Attachment[];
  text?: string;
}
export function droppedWebTarget(...values: (string | null)[]): string | undefined {
  return values.map((value) => value?.trim()).find((value) => value && /^https?:\/\/\S+$/i.test(value));
}
export async function drop(data: DataTransfer, target?: 'open' | 'note'): Promise<Transfer> {
  // Read all formats before the first await. Windows protects the object after dispatch.
  const incoming = Array.from(data.files);
  const fragment = document.createElement('template');
  fragment.innerHTML = data.getData('text/html');
  // A dragged text selection can contain an inline image: it is text, not an image drop.
  const img = fragment.content.querySelector('img');
  const src = img && !fragment.content.textContent?.trim() ? img.getAttribute('src') : null;
  const uri =
    data
      .getData('text/uri-list')
      .split(/\r?\n/)
      .map((s) => s.trim())
      .find((s) => s && !s.startsWith('#')) ?? '';
  const plain = data.getData('text/plain');
  const webTarget = target && droppedWebTarget(src, uri, plain);
  if (target === 'open' && webTarget) return { chips: [], text: webTarget };
  const source = target === 'note' ? webTarget : undefined;
  if (incoming.length && !(incoming.length === 1 && !src && (await isShortcutFor(incoming[0], uri))))
    return { chips: await files(incoming), text: source };
  const bareImage =
    uri &&
    !fragment.content.querySelector('a') &&
    /\.(png|jpe?g|gif|webp|bmp|tiff?|ico)$/i.test(uri.split(/[?#]/, 1)[0]);
  if (src || bareImage) {
    const url = src && /^(https?:\/\/|data:image\/)/i.test(src) ? src : uri || src!;
    if (/^data:/i.test(url) && !/^data:image\/[\w.+-]+;base64,/i.test(url))
      throw Error('Only base64 image data can be attached');
    if (/^data:/i.test(url)) {
      const encoded = url.slice(url.indexOf(',') + 1);
      if (encoded.length > Math.ceil((20 * 1024 * 1024) / 3) * 4) throw Error('Image exceeds 20 MiB');
      const bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
      return {
        chips: [await invoke<Attachment>('attach_bytes', bytes, { headers: { 'x-order-image': '1' } })],
      };
    }
    if (!/^https?:\/\//i.test(url)) {
      // blob: and other page-local URLs mean nothing outside the source page.
      if (plain.trim()) return { chips: [], text: plain };
      throw Error('This image cannot be attached. Save it and attach the file.');
    }
    try {
      return { chips: [await invoke<Attachment>('attach_url', { url })], text: source };
    } catch {
      return { chips: [], text: url };
    }
  }
  return { chips: [], text: uri || plain };
}
export async function clipboard(fallback: File[] = []): Promise<Transfer> {
  const native = await invoke<Attachment[]>('attach_clipboard');
  return { chips: native.length ? native : await files(fallback) };
}
/** Explicit Paste can be clicked or activated with the keyboard. */
export async function pasteClipboard(attachments: boolean): Promise<Transfer> {
  const result = attachments ? await clipboard() : { chips: [] };
  if (result.chips.length) return result;
  let text: string;
  try {
    text = await navigator.clipboard.readText();
  } catch {
    throw Error('Could not read clipboard text. Right-click the text field and choose Paste.');
  }
  if (!text) throw Error(attachments ? 'No text, files, or image to paste.' : 'No text to paste.');
  return { chips: [], text };
}
