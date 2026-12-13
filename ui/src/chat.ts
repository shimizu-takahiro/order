import type { CachedTurn, Change, Restored, ThreadEvent, ThreadOut, ViewTurn as Turn } from './types.ts';

export type { Approval, Decision, Question as PendingForm, Tool } from './types.ts';
export type { Change, Restored, ThreadEvent, Turn };

/** A finished turn the popup already holds arrives as its ID only. */
export type Wire<T> = T | CachedTurn;

export type Thread = Omit<ThreadOut, 'turns'> & { turns: Turn[] };

/**
 * Restore cached turns from the previous view. Returns null when one is
 * missing, so the caller asks for a complete snapshot instead.
 */
export function mergeTurns<T extends { id: string }>(previous: T[], next: Wire<T>[]): T[] | null {
  const known = new Map(previous.map((t) => [t.id, t]));
  const turns: T[] = [];
  for (const t of next) {
    const turn = 'cached' in t ? known.get(t.id) : t;
    if (!turn) return null;
    turns.push(turn);
  }
  return turns;
}

/** IDs of finished turns, which the backend need not send again. */
export function finished<T extends { id: string; ended: number | null }>(turns: T[] = []): string[] {
  return turns.filter((t) => t.ended !== null).map((t) => t.id);
}

function patchTurn(thread: Thread, id: string, f: (t: Turn) => Turn | null): Thread | null {
  const i = thread.turns.findIndex((t) => t.id === id);
  if (i < 0) return null;
  const next = f(thread.turns[i]);
  if (!next) return null;
  const turns = thread.turns.slice();
  turns[i] = next;
  return { ...thread, turns };
}

/** Apply one change. Returns null when it does not fit, so the caller resynchronises. */
export function applyChange(thread: Thread, c: Change): Thread | null {
  switch (c.kind) {
    case 'model':
      return { ...thread, model: c.model };
    case 'turn': {
      if (c.replaces === null) return { ...thread, turns: [...thread.turns, c.turn] };
      return patchTurn(thread, c.replaces, () => c.turn);
    }
    case 'block':
      return patchTurn(thread, c.turn, (t) => {
        // Blocks arrive in order; a gap means a missed change. A snapshot may
        // already hold the block, so setting it again is harmless.
        if (c.index > t.answer.blocks.length) return null;
        const blocks = t.answer.blocks.slice();
        blocks[c.index] = c.html;
        return { ...t, answer: { blocks, tail: t.answer.tail } };
      });
    case 'tail':
      return patchTurn(thread, c.turn, (t) => ({ ...t, answer: { ...t.answer, tail: c.html } }));
    case 'thought':
      return patchTurn(thread, c.turn, (t) => ({ ...t, thought: t.thought + c.text }));
    case 'tool':
      return patchTurn(thread, c.turn, (t) => {
        const i = t.tools.findIndex((x) => x.id === c.tool.id);
        const tools = t.tools.slice();
        if (i < 0) tools.push(c.tool);
        else tools[i] = c.tool;
        return { ...t, tools };
      });
    case 'approvals':
      return patchTurn(thread, c.turn, (t) => ({ ...t, approvals: c.approvals, decisions: c.decisions }));
    case 'forms':
      return patchTurn(thread, c.turn, (t) => ({ ...t, forms: c.forms }));
    case 'status':
      return patchTurn(thread, c.turn, (t) => ({ ...t, status: c.status, error: c.error, ended: c.ended }));
    case 'restored':
      return patchTurn(thread, c.turn, (t) => ({ ...t, restored: c.restored }));
  }
}

export function activeTurn(status: string | null | undefined): boolean {
  return !!status && !['complete', 'failed', 'cancelled', 'interrupted'].includes(status);
}

export function turnStatus(status: string | null | undefined): string {
  switch (status) {
    case 'starting': return 'Connecting…';
    case 'working': return 'Working…';
    case 'finishing': return 'Finishing…';
    case 'stopping': return 'Stopping…';
    case 'failed': return 'Failed';
    case 'cancelled': return 'Stopped';
    case 'interrupted': return 'Interrupted';
    case 'complete': return 'Complete';
    default: return 'Ready';
  }
}

/** The note on a turn that went to a new session with history restored. */
export function restoredNote(provider: string, r: Restored): string {
  const turns = r.turns === 1 ? '1 earlier turn' : `${r.turns} earlier turns`;
  const left = r.omitted === 0 ? '' : ` (${r.omitted} older left out)`;
  return `New ${provider} session · ${turns} restored from history${left}`;
}

/**
 * Apply queued events to the shown thread at `seq`. Events for another thread
 * or already contained in the snapshot are dropped. `resync` is set when an
 * event is missing or does not apply: the caller then fetches a snapshot.
 */
export function applyEvents(
  thread: Thread | null,
  seq: number,
  events: ThreadEvent[],
): { thread: Thread | null; seq: number; resync: boolean } {
  let resync = false;
  for (const ev of events) {
    if (!thread || ev.thread !== thread.id || ev.seq <= seq) continue;
    if (ev.seq !== seq + 1) {
      resync = true;
      break;
    }
    const next = applyChange(thread, ev);
    if (!next) {
      resync = true;
      break;
    }
    thread = next;
    seq = ev.seq;
  }
  return { thread, seq, resync };
}

/** Elapsed time of a turn, "4.2 s" or "1:05". */
export function elapsed(ms: number): string {
  const s = Math.max(0, ms) / 1000;
  if (s < 60) return `${s.toFixed(1)} s`;
  const whole = Math.floor(s);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
}
