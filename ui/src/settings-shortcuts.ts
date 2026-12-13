import { shortcutText } from './settings-model.ts';

export const shortcutKeys = [
  'Space', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ', ...'0123456789',
  ...Array.from({ length: 24 }, (_, index) => `F${index + 1}`),
  'Enter', 'Tab', 'Escape', 'Insert', 'Delete', 'Home', 'End', 'PageUp', 'PageDown',
  'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Backspace', 'Pause', 'PrintScreen',
  'CapsLock', 'ScrollLock', 'NumLock', 'Comma', 'Period', 'Slash', 'Minus', 'Equal',
  'Backquote', 'Backslash', 'BracketLeft', 'BracketRight', 'Quote', 'Semicolon',
  ...Array.from({ length: 10 }, (_, index) => `Numpad${index}`),
  'NumpadAdd', 'NumpadDecimal', 'NumpadDivide', 'NumpadEnter', 'NumpadEqual', 'NumpadMultiply', 'NumpadSubtract',
  'AudioVolumeDown', 'AudioVolumeUp', 'AudioVolumeMute', 'MediaPlay', 'MediaPause',
  'MediaPlayPause', 'MediaStop', 'MediaTrackNext', 'MediaTrackPrevious',
];

export function shortcutKeyLabel(key: string): string {
  return ({ Super: 'Windows', PageUp: 'Page Up', PageDown: 'Page Down', PrintScreen: 'Print Screen' })[key]
    ?? key.replace(/^Arrow/, '');
}

type Chord = Pick<KeyboardEvent, 'code' | 'altKey' | 'ctrlKey' | 'metaKey' | 'shiftKey'>;

export function recordedShortcut(event: Chord): string | null {
  const key = event.code.replace(/^Key(?=[A-Z]$)|^Digit(?=[0-9]$)/, '');
  if (!shortcutKeys.includes(key)) return null;
  const modifiers = new Set<'Ctrl' | 'Alt' | 'Shift' | 'Super'>();
  if (event.ctrlKey) modifiers.add('Ctrl');
  if (event.altKey) modifiers.add('Alt');
  if (event.shiftKey) modifiers.add('Shift');
  if (event.metaKey) modifiers.add('Super');
  return shortcutText(key, modifiers);
}
