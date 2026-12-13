import type { Settings, SettingsSnapshot } from './types.ts';

export function providerOptions(
  agents: Settings['agents'],
  builtinAgents: SettingsSnapshot['builtinAgents'],
): [string, string][] {
  return Object.entries(agents).map(([id, agent]) => [
    id, agent.title ?? (Object.hasOwn(builtinAgents, id) ? builtinAgents[id] : id),
  ]);
}
