<script lang="ts">
  import type { CommandRun } from './types';

  let { run, stopping = false, stop, close, copy, copied = '' }: {
    run: CommandRun;
    stopping?: boolean;
    stop: () => void;
    close: () => void;
    copy: () => void;
    copied?: string;
  } = $props();

  let status = $derived(run.state === 'running' ? (stopping ? 'Stopping…' : run.destination ? 'Running…' : 'Launching…')
    : run.state === 'exited' ? (run.exitCode ? `Exited with code ${run.exitCode}.` : 'Completed.')
    : run.state === 'timedOut' ? 'Timed out.' : run.state === 'cancelled' ? 'Cancelled.'
    : run.state === 'launched' ? 'Launched.' : 'Failed.');
  let output = $derived(run.output && run.stderr ? `Output\n${run.output}\n\nStandard error\n${run.stderr}` : run.output || run.stderr);
  let panelOutput = $derived(run.destination === 'panel' || output.length > 160 || run.truncated);

</script>

<section class="execution-status" aria-label={run.title} data-run-id={run.runId}>
  <div class="execution-status-header">
    <span><b>{run.title}</b> <span role="status">{status}</span></span>
    <div class="recovery-actions">
      {#if run.state === 'running' && run.destination}
        <button disabled={stopping} onclick={stop}>Stop script</button>
      {:else if run.state !== 'running'}
        <button onclick={close}>Dismiss activity</button>
      {/if}
    </div>
  </div>
  {#if run.error || run.truncated || output}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (Allow keyboard scrolling of command results.) -->
    <div class="execution-output" role="region" aria-label="Command result" tabindex="0">
      {#if run.error}<div role="alert">{run.error}</div>{/if}
      {#if run.truncated}<div role="status">Output was truncated.</div>{/if}
      {#if output}
        {#if panelOutput}
          <pre aria-label="Script output" data-command-output>{output}</pre>
        {:else}
          <div class="execution-notice" role="status" data-command-output>{output}</div>
        {/if}
      {/if}
    </div>
  {/if}
  {#if output}
    <div class="recovery-actions">
      <button onclick={copy}>Copy output</button>
      {#if copied}<span role="status">{copied}</span>{/if}
    </div>
  {/if}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    flex: none;
    gap: var(--space-4);
    max-height: var(--activity-height);
    padding: var(--space-8);
    border-radius: var(--radius-md);
    background: var(--read-layer);
  }
  .execution-status-header {
    display: flex;
    gap: var(--space-8);
    justify-content: space-between;
    align-items: center;
    flex-shrink: 0;
  }
  .execution-output {
    min-height: 0;
    max-height: var(--execution-output-height);
    overflow: auto;
    overflow-wrap: anywhere;
    scrollbar-width: thin;
  }
  .execution-output:focus-visible {
    outline: var(--focus-width) solid var(--focus);
    outline-offset: calc(-1 * var(--focus-width));
  }
  pre { margin: var(--space-4) 0; }
  .recovery-actions { flex-shrink: 0; }
  pre, .execution-notice { white-space: pre-wrap; overflow-wrap: anywhere; user-select: text; }
</style>
