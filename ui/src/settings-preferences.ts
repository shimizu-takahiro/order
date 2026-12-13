import { numericProblem, sameValue, type Section } from './settings-model.ts';
import type { Settings } from './types.ts';

/** Construct a transaction that can apply while launch and provider edits are staged. */
export function livePreferences(applied: Settings, draft: Settings): Settings {
  const { appearance, attachments, hotkeys, vault, popup, search } = draft;
  const actions = { ...draft.actions };
  if (actions.ask && actions.ask.agent !== (applied.actions.ask?.agent ?? null)) {
    actions.ask = { ...actions.ask, agent: applied.actions.ask?.agent ?? null };
  }
  const commandEdits = !sameValue(draft.commands, applied.commands);
  const launcher = commandEdits
    ? { ...draft.launcher, defaultAction: applied.launcher.defaultAction, pinned: applied.launcher.pinned }
    : draft.launcher;
  return { ...applied, appearance, attachments, hotkeys, vault, popup, search, actions, launcher };
}

const fieldNames: Readonly<Record<string, string>> = {
  hotkeys: 'Keyboard shortcuts',
  launcher: 'Launcher',
  appearance: 'Appearance',
  attachments: 'Attachments',
  vault: 'Notes & Vault',
  popup: 'Conversation window',
  search: 'Workspace search',
  commands: 'Commands',
  agents: 'Agent setup',
  editor: 'Text editor',
  workspaces: 'Workspaces',
  actions: 'Built-in commands',
  scriptFolders: 'Script folders',
};

export function conflictLabels(paths: string[]) {
  return [...new Set(paths.map((path) => fieldNames[path.split('.')[0]] ?? 'Settings file'))];
}

type Problem = { section: Section; id: string; message: string; command?: string };

export function settingsProblem(settings: Settings): Problem | null {
  const numeric = numericProblem(settings);
  if (numeric) return numeric;
  if (settings.vault.noteTemplate !== null && !settings.vault.noteTemplate.includes('{text}')) {
    return {
      section: 'vault',
      id: 'settings-note-template',
      message: 'Captured note format must include {text}.',
    };
  }
  for (const [id, command] of Object.entries(settings.commands)) {
    const target = command.target;
    const required = [
      [command.title, 'Give the command a name.', 'title'],
      ...(target.kind === 'prompt' ? [[target.template, 'Enter the prompt to send.', 'template']] : []),
      ...(target.kind === 'app' ? [[target.executable, 'Choose the app to open.', 'executable']] : []),
      ...(target.kind === 'script' ? [[target.interpreter, 'Choose which program runs the script.', 'interpreter'],
        [target.script, 'Choose a script file.', 'script']] : []),
      ...(target.kind === 'url' ? [[target.url, 'Enter a web address.', 'url']] : []),
    ];
    const missing = required.find(([value]) => !value.trim());
    if (missing) return { section: 'commands', command: id, message: missing[1], id: `settings-command-${missing[2]}` };
  }
  return null;
}
