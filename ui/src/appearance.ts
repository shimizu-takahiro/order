import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { parseHexColor, primaryAccent, shadeForContrast, type Rgb } from './appearance-color';

type WindowAppearance = {
  tintStrength: number;
  acrylic: boolean;
  clear?: boolean;
  refraction: boolean;
  accent: [number, number, number] | null;
};

export async function loadAppearance() {
  let changed = false;
  const root = document.documentElement;
  function apply(appearance: WindowAppearance) {
    root.style.setProperty('--tint-level', String(Math.min(100, Math.max(0, appearance.tintStrength)) / 100));
    root.toggleAttribute('data-acrylic', appearance.acrylic);
    root.toggleAttribute('data-clear', Boolean(appearance.acrylic && appearance.clear));
    root.toggleAttribute('data-refraction', appearance.acrylic && appearance.refraction);
    if (appearance.accent) {
      const palette = getComputedStyle(root);
      const color = (token: string) => parseHexColor(palette.getPropertyValue(token).trim());
      const { fill, label, hoverTint } = primaryAccent(appearance.accent,
        color('--accent-label-dark'), color('--accent-label-light'));
      const set = (token: string, value: Rgb) => root.style.setProperty(token, `rgb(${value.join(' ')})`);
      set('--windows-accent', appearance.accent);
      set('--native-accent-fill', fill);
      set('--native-accent-label', label);
      set('--native-accent-hover-tint', hoverTint);
      set('--native-accent-light-ink', shadeForContrast(
        appearance.accent, color('--accent-light-surface'), color('--accent-label-dark')));
      set('--native-accent-dark-ink', shadeForContrast(
        appearance.accent, color('--accent-dark-surface'), color('--accent-label-light')));
    } else {
      root.style.removeProperty('--windows-accent');
      root.style.removeProperty('--native-accent-fill');
      root.style.removeProperty('--native-accent-label');
      root.style.removeProperty('--native-accent-hover-tint');
      root.style.removeProperty('--native-accent-light-ink');
      root.style.removeProperty('--native-accent-dark-ink');
    }
  }
  try {
    await listen<WindowAppearance>('order-appearance', ({ payload }) => {
      changed = true;
      apply(payload);
    });
    const appearance = await invoke<WindowAppearance>('get_appearance');
    if (!changed) apply(appearance);
  } catch {
    // Use token defaults when the frontend is opened without a desktop host.
  }
}
