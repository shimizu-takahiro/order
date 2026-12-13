<script lang="ts">
  import ResultList from './ResultList.svelte';
  import { useLauncher } from './launcher-context';

  const { draft, elements, input, view } = useLauncher();
</script>

<ResultList bind:this={elements.commandResults} id="results" label="Available commands"
  heading="Commands" rows={view.options} selection={view.chosen?.id} activate={input.choose}
  busy={view.resultBusy} status={draft.catalog && !view.options.length ? 'No matching commands' : ''}
  query={draft.m.panel?.query ?? ''} />
