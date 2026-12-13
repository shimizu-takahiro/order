<script lang="ts">
  import { tick } from 'svelte';
  import ExecutionStatus from './ExecutionStatus.svelte';
  import Icon from './Icon.svelte';
  import { useLauncher } from './launcher-context';

  const { activity, discard, dismissSettingsTest, draft, effects, elements, execution, input, navigation, recover, reviewSettingsTest,
    session, view } = useLauncher();
  let test = $derived(draft.settingsTest);
  let draftBusy = $derived(effects.busy || execution.launching || input.intaking || input.picking);

  async function dismissActivity(runId: string) {
    activity.dismiss(runId);
    await tick();
    const next = elements.executionActivity?.querySelector('button');
    if (next) next.focus();
    else navigation.focus();
  }
</script>

{#if !draft.m.panel}
  {#if view.missing}
    <div class="error" role="alert">Action unavailable. Choose another action to keep this draft.</div>
  {:else if view.changedExecutionDefinition}
    <div class="error" role="alert">The action definition changed. Choose the action again to start a new draft.</div>
  {/if}
  {#if view.invalid}<div class="error" role="alert">{view.invalid}</div>{/if}
  {#if draft.staleTestDraft}<div class="error" role="alert">The action or workspace changed. Stage another test from Settings.</div>{/if}
  {#if test}
    <div class="recoveries" aria-label={draft.testKind + ' test from Settings'}>
      <div>
        <span role="status">{draft.testExpired ? 'The action or workspace changed. Stage another test from Settings.'
          : draft.testKind + ' test ready' + (draft.testTitle ? ' · ' + draft.testTitle : '')}</span>
        <div class="recovery-actions">
          <button bind:this={elements.testReviewButton}
            disabled={!draft.testTitle || draft.testExpired || draftBusy} onclick={() => reviewSettingsTest(test)}>Review test draft</button>
          <button onclick={() => dismissSettingsTest()}>Dismiss test</button>
        </div>
      </div>
    </div>
  {/if}
  {#if activity.visibleRuns.length}
    <section class="command-activity" aria-label="Command activity" tabindex="-1" bind:this={elements.executionActivity}>
      {#each activity.visibleRuns as run (run.runId)}
        {@const controls = activity.control(run.runId)}
        <ExecutionStatus {run} stopping={controls.stopping} copied={controls.copied}
          stop={() => activity.stop(run.runId)} copy={() => activity.copy(run.runId)}
          close={() => dismissActivity(run.runId)} />
      {/each}
    </section>
  {/if}
  {#if draft.recoveries.length}
    <div class="recoveries" aria-label="Saved drafts">
      {#each draft.recentRecoveries as saved (saved.id)}
        <div data-draft-id={saved.id}>
          {#if saved.error}<span role="status">{saved.error}</span>{/if}
          <div class="recovery-actions">
            <button disabled={draftBusy} onmousedown={(event) => event.preventDefault()}
              onclick={() => recover(saved.id)}>Restore {saved.title}</button>
            <button aria-label={'Discard ' + saved.title} onmousedown={(event) => event.preventDefault()}
              onclick={() => discard(saved.id)}>Discard</button>
          </div>
        </div>
      {/each}
    </div>
  {/if}
{/if}

<style>
  .command-activity {
    display: grid;
    flex: none;
    gap: var(--space-4);
    max-block-size: var(--activity-height);
    margin-block: var(--space-8);
    overflow-y: auto;
    scrollbar-width: thin;
  }
</style>
{#if session.error}<div class="error" role="alert">{session.error}</div>{/if}
{#if session.debug}
  <div class="metrics" role="status">
    {#if session.timing}
      Summon {session.timing.ms.toFixed(1)} ms · warm p95 {session.timing.p95.toFixed(1)} ms
      ({session.timing.count}) · next frame {session.timing.frameMs.toFixed(1)} ms
    {:else}
      Waiting for a summon measurement
    {/if}
  </div>
{/if}
{#if navigation.showShortcutHint && navigation.conversationSnapshot?.shortcut}
  <div class="conversation-hint">
    <span><kbd>{navigation.conversationSnapshot.shortcut}</kbd> opens the current conversation in the bar.</span>
    <button aria-label="Dismiss conversation shortcut tip" onclick={navigation.dismissShortcutHint}><Icon name="close" size={14} /></button>
  </div>
{/if}
