import { invoke } from '@tauri-apps/api/core';
import type { ElicitationAnswer } from './elicitation';
import type { PendingRequest, liveRequest } from './conversations';

export type PendingInput = NonNullable<ReturnType<typeof liveRequest>>;

export function answerRequest(
  authority: string,
  { thread: id, turn, request }: PendingInput,
  answer: ElicitationAnswer | string | null,
) {
  const args = { authority, id, turn, request: request.id };
  if (request.kind === 'form' && typeof answer === 'object' && answer !== null)
    return invoke<void>('chat_elicit', { ...args, answer });
  if (request.kind === 'permission' && (typeof answer === 'string' || answer === null))
    return invoke<void>('chat_decide', { ...args, option: answer });
  return Promise.reject(new Error('The response does not match the request.'));
}

export function permissionShortcut(
  event: KeyboardEvent,
  pending: PendingRequest | undefined,
  respond: (option: string | null) => void,
) {
  if (pending?.kind !== 'permission' || !event.altKey || event.ctrlKey || event.metaKey) return false;
  const key = event.key.toLowerCase();
  if (key !== 'a' && key !== 'd') return false;
  const kind = key === 'd' ? 'reject_once' : event.shiftKey ? 'allow_always' : 'allow_once';
  const option = pending.options.find((choice) => choice.kind === kind);
  if (!event.repeat && (option || key === 'd')) respond(option?.id ?? null);
  event.preventDefault();
  return true;
}
