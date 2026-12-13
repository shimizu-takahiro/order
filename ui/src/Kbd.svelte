<script lang="ts">
  let { chord }: { chord: string } = $props();

  const symbols: Record<string, string> = {
    Enter: '↵',
    Backspace: '⌫',
    ArrowUp: '↑',
    ArrowDown: '↓',
  };

  let keys = $derived(
    chord
      .trim()
      .split(/\s+/)
      .filter(Boolean)
      .map((part) => symbols[part] ?? part),
  );
</script>

<span class="kbd-group" aria-hidden="true"
  >{#each keys as key}<kbd>{key}</kbd>{/each}</span
>
