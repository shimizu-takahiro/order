import { getContext, setContext } from 'svelte';
import type { LauncherController } from './launcher-controller.svelte.ts';

const launcherContext = Symbol('launcher');

export function provideLauncher(launcher: LauncherController) {
  setContext(launcherContext, launcher);
}

export function useLauncher(): LauncherController {
  return getContext(launcherContext);
}
