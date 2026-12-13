import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { CommandInput, CommandReview, CommandSettings, Settings, SettingsSnapshot } from './types.ts';

export type PickerKind = 'workspace' | 'vault' | 'editor'
  | 'commandExecutable' | 'commandInterpreter' | 'commandScript' | 'commandDirectory';

export const settingsClient = {
  load: () => invoke<SettingsSnapshot>('settings_load'),
  save: (revision: string, settings: Settings) => invoke<SettingsSnapshot>('settings_save', { revision, settings }),
  testPrompt: (revision: string, id: string, input: string) => invoke<void>('settings_test_prompt', { revision, id, input }),
  previewCommand: (command: CommandSettings, fields: CommandInput['fields']) =>
    invoke<CommandReview>('settings_preview_command', { command, fields }),
  testCommand: (revision: string, id: string, input: CommandInput) =>
    invoke<void>('settings_test_command', { revision, id, input }),
  openFile: () => invoke<void>('settings_open_config'),
  pick: (kind: PickerKind) => invoke<string | null>('settings_pick_path', { kind }),
  close: () => invoke<void>('settings_close'),
  onChange: (callback: () => void) => listen('order-settings-changed', callback),
  onClose: (callback: () => void) => listen('order-settings-close', callback),
};
