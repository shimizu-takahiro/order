<script lang="ts">
  import { untrack } from 'svelte';
  import SettingsControl from './SettingsControl.svelte';
  import { sameValue, splitLines } from './settings-model.ts';

  let { id, label, hint, lines, change }: {
    id: string;
    label: string;
    hint: string;
    lines: string[];
    change: (lines: string[]) => void;
  } = $props();

  let raw = $state('');
  $effect.pre(() => {
    if (!sameValue(lines, splitLines(untrack(() => raw)))) raw = lines.join('\n');
  });
</script>

<SettingsControl {id} {label} {hint} type="textarea" rows={2} value={raw} change={(value) => {
  raw = value;
  change(splitLines(value));
}} />
