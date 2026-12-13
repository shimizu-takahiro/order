import type {
  ActionId, ActionSettings, BuiltinId, CommandInput, CommandKind, CommandOutput, CommandSettings, CommandTarget,
  Settings, WireAction,
} from './types.ts';

export const sectionNames = {
  commands: 'Commands',
  launcher: 'Launcher',
  workspaces: 'Workspaces',
  agents: 'Agents',
  vault: 'Notes & Vault',
  advanced: 'Advanced',
};

export type Section = keyof typeof sectionNames;

export function blankAction(): ActionSettings {
  return {
    enabled: true,
    title: null,
    description: null,
    placeholder: null,
    keywords: [],
    agent: null,
    saveHeading: null,
    imageMaxEdge: null,
    aliases: null,
    heading: null,
    line: null,
    lookbackDays: null,
    stamp: null,
  };
}

export function actionOptionKey(id: ActionId): string {
  return 'builtin' in id ? id.builtin : `custom:${id.custom}`;
}

export function isBuiltin(action: WireAction): action is WireAction & { id: { builtin: BuiltinId } } {
  return action.kind === 'builtin' && 'builtin' in action.id;
}

export function newCommandId(draft: Settings, catalog: WireAction[], base: string): string {
  const used = new Set([
    ...Object.keys(draft.actions),
    ...catalog.flatMap(({ id, aliases }) => ['builtin' in id ? id.builtin : id.custom, ...aliases.map((alias) => alias.toLowerCase())]),
    ...Object.values(draft.actions).flatMap((action) => action?.aliases?.map((alias) => alias.toLowerCase()) ?? []),
    ...Object.keys(draft.commands),
    ...Object.values(draft.commands).flatMap((command) => command?.aliases.map((alias) => alias.toLowerCase()) ?? []),
  ]);
  base = base.slice(0, 56);
  let id = base;
  for (let number = 2; used.has(id); number++) id = `${base}-${number}`;
  return id;
}

export const commandKinds = [
  ['prompt', 'Prompt'], ['app', 'App'], ['script', 'Script'], ['url', 'URL'],
] as const satisfies readonly (readonly [CommandKind, string])[];

export const commandKindDetails = {
  prompt: { icon: 'prompt', label: 'Prompt', description: 'Send reusable instructions to an agent.' },
  app: { icon: 'app', label: 'App', description: 'Open a Windows executable with arguments.' },
  script: { icon: 'script', label: 'Script', description: 'Run a local script and route its output.' },
  url: { icon: 'url', label: 'URL', description: 'Open a web address with optional inputs.' },
};

export const commandOutputs = [
  ['notice', 'Short notice'], ['panel', 'Output panel'], ['clipboard', 'Copy to clipboard'],
  ['paste', 'Paste into previous app'], ['prompt', 'Ask the workspace agent'], ['note', 'Append to today’s note'],
] as const satisfies readonly (readonly [CommandOutput, string])[];

export function commandTarget(kind: CommandKind, previous?: CommandTarget): CommandTarget {
  if (kind === 'prompt') return { kind, template: '', agent: null };
  if (kind === 'url') return { kind, url: '' };
  const args = previous && 'args' in previous ? [...previous.args] : [];
  if (kind === 'script') return { kind, interpreter: '', script: '', output: 'panel', args };
  return { kind, executable: '', args };
}

export function createCommand(kind: CommandKind, source?: CommandSettings): CommandSettings {
  if (source) return {
    ...structuredClone(source), title: `${source.title} copy`, enabled: kind === 'prompt' && source.enabled, aliases: [],
  };
  return {
    enabled: kind === 'prompt', title: `New ${kind === 'url' ? 'URL' : kind}`, description: null,
    placeholder: null, aliases: [], keywords: [], fields: [], cwd: null, target: commandTarget(kind),
  };
}

export function usesFreeText(command: CommandSettings) {
  return command.target.kind === 'prompt' && command.fields.length === 0;
}

export function commandSample(command: CommandSettings, samples: CommandInput['fields']): CommandInput['fields'] {
  const fields = usesFreeText(command) ? ['text'] : command.fields.map(({ name }) => name);
  return Object.fromEntries(fields.map((name) => [name, Object.hasOwn(samples, name) ? samples[name] : '']));
}

export function matchesCommand(query: string, ...words: (string | null | undefined)[]): boolean {
  const text = words.filter(Boolean).join(' ').toLowerCase();
  return query.trim().toLowerCase().split(/\s+/).every((term) => text.includes(term));
}

export function removeDefaultReference(launcher: Settings['launcher'], id: ActionId) {
  if (sameValue(launcher.defaultAction, id)) launcher.defaultAction = { builtin: 'ask' };
}

export function removeCommandReferences(launcher: Settings['launcher'], id: ActionId) {
  launcher.pinned = launcher.pinned.filter((pin) => !sameValue(pin, id));
  removeDefaultReference(launcher, id);
}

export function moveItem<T>(pins: T[], index: number, direction: -1 | 1): T[] {
  const next = index + direction;
  if (index < 0 || index >= pins.length || next < 0 || next >= pins.length) return pins;
  const reordered = [...pins];
  [reordered[index], reordered[next]] = [reordered[next], reordered[index]];
  return reordered;
}

export function splitLines(value: string): string[] {
  return value.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function sameValue(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (Array.isArray(a) && Array.isArray(b)) return a.length === b.length && a.every((value, i) => sameValue(value, b[i]));
  if (!isRecord(a) || !isRecord(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length &&
    keys.every((key) => Object.hasOwn(b, key) && sameValue(a[key], b[key]));
}

export interface DiskMerge {
  settings: Settings;
  conflicts: string[];
}

// Reapply only changes from the draft. Overlapping changes take the draft value
// only after the user explicitly accepts the listed conflicts.
export function mergeWithDisk(base: Settings, draft: Settings, disk: Settings): DiskMerge {
  const conflicts: string[] = [];
  function merge(saved: unknown, edited: unknown, current: unknown, path: string): unknown {
    if (sameValue(edited, saved)) return current;
    if (sameValue(current, saved) || sameValue(edited, current)) return edited;
    if (isRecord(saved) && isRecord(edited) && isRecord(current)) {
      if (/^commands\.[^.]+\.target$/.test(path) && (saved.kind !== edited.kind || saved.kind !== current.kind)) {
        conflicts.push(path);
        return edited;
      }
      const keys = new Set([...Object.keys(saved), ...Object.keys(edited), ...Object.keys(current)]);
      const result: Record<string, unknown> = Object.fromEntries(Array.from(keys).flatMap((key) => {
        const values = [saved, edited, current].map((object) => Object.hasOwn(object, key) ? object[key] : undefined);
        const value = merge(values[0], values[1], values[2], path ? `${path}.${key}` : key);
        return value === undefined ? [] : [[key, value]];
      }));
      // A target without a working directory and a concurrent folder edit need one coherent pair.
      if (/^commands\.[^.]+$/.test(path) && isRecord(result.target) &&
          (result.target.kind === 'url' || result.target.kind === 'prompt') && result.cwd !== null) {
        const cwd = `${path}.cwd`;
        if (!conflicts.includes(cwd)) conflicts.push(cwd);
        result.target = edited.target;
        result.cwd = edited.cwd;
      }
      return result;
    }
    conflicts.push(path);
    return edited;
  }
  return { settings: merge(base, draft, disk, '') as Settings, conflicts };
}

export const searchFields = [
  ['batchSize', 'Results per update', 100, 1, 'Show results in groups this size.'],
  ['maxHits', 'Results to show', 1_000, 1, 'Maximum number of matching results.'],
  ['timeBudgetMs', 'Stop searching after (seconds)', 10_000, 1000, 'Order returns the matches found so far.'],
  ['maxEntries', 'Folders and files to check', 1_000_000, 1, 'Stop after checking this many items.'],
  ['maxTotalBytes', 'Read per search (MiB)', 256 * 1024 * 1024, 1024 * 1024, 'Overall text scan limit.'],
  ['maxFileBytes', 'Read per file (MiB)', 8 * 1024 * 1024, 1024 * 1024, 'Limit for an individual file.'],
  ['maxLineBytes', 'Read per line (KiB)', 1024 * 1024, 1024, 'Limit for an individual line.'],
  ['snippetChars', 'Preview length (characters)', 500, 1, 'Text shown around each match.'],
] as const;

type NumericField = [value: number | null, section: Section, id: string, label: string, min: number, max: number, scale?: number];

export function numericProblem(settings: Settings) {
  const fields: NumericField[] = [
    [settings.launcher.draftKeepSeconds, 'launcher', 'settings-draft-time', 'Keep drafts for', 0, 0xffff_ffff],
    [settings.appearance.tintStrength, 'launcher', 'settings-tint-strength', 'Tint strength', 0, 100],
    [settings.popup.autoHideSeconds, 'launcher', 'settings-popup-time', 'Hide answer after', 0, 86_400],
    [settings.actions.ask?.imageMaxEdge ?? null, 'advanced', 'settings-image-edge', 'Maximum image edge', 1, 8_192],
    [settings.actions.done?.lookbackDays ?? null, 'vault', 'settings-lookback', 'Task lookback', 0, 65_535],
    ...searchFields.map(([key, label, max, scale]): NumericField =>
      [settings.search[key], 'advanced', `settings-search-${key}`, label, 1, max, scale]),
  ];
  for (const [value, section, id, label, min, max, scale = 1] of fields) {
    if (value !== null && (!Number.isInteger(value) || value < min || value > max))
      return { section, id, message: scale === 1 ? `${label} must be a whole number between ${min} and ${max}.`
        : `Enter a value above zero and at most ${max / scale} for ${label.toLowerCase()}.` };
  }
  const top = settings.launcher.top;
  if (typeof top === 'number' && (!Number.isFinite(top) || top < 0 || top > 1))
    return { section: 'launcher' as const, id: 'settings-position', message: 'Vertical position must be between 0 and 100%.' };
  return null;
}

export const modifiers = ['Ctrl', 'Alt', 'Shift', 'Super'] as const;
type Modifier = (typeof modifiers)[number];
const modifierNames: Record<string, Modifier> = {
  ctrl: 'Ctrl', control: 'Ctrl', commandorcontrol: 'Ctrl', commandorctrl: 'Ctrl',
  cmdorcontrol: 'Ctrl', cmdorctrl: 'Ctrl', alt: 'Alt', option: 'Alt', shift: 'Shift',
  cmd: 'Super', command: 'Super', super: 'Super',
};

export function shortcutParts(shortcut: string) {
  const pieces = shortcut.split('+').map((piece) => piece.trim());
  const key = pieces.pop() ?? '';
  const selected = new Set(pieces.map((piece) => modifierNames[piece.toLowerCase()]).filter(Boolean));
  return { key, selected };
}

export function shortcutText(key: string, selected: Set<Modifier>): string {
  return key ? [...modifiers.filter((modifier) => selected.has(modifier)), key].join('+') : '';
}
