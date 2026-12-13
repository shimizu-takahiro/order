<script lang="ts">
  import ResultList from './ResultList.svelte';
  import { useLauncher } from './launcher-context';

  const { draft, elements, input, view } = useLauncher();
</script>

{#if view.hasResults}
  <ResultList bind:this={elements.resultList} id="results" label={view.resultLabel} heading={view.resultHeading}
    rows={view.resultRows} selection={view.chosen?.id} activate={input.choose}
    actions={view.searchList || view.taskMode ? input.rowActions : undefined}
    busy={view.resultBusy} loading={view.searchList && draft.m.search?.status === 'running'}
    search={view.searchList} status={view.resultStatus} error={view.resultError}
    query={!draft.m.action || view.taskMode ? draft.m.input : ''} />
{/if}
