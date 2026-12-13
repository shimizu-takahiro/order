<script lang="ts">
  import Icon from './Icon.svelte';
  import Kbd from './Kbd.svelte';
  import { canSubmit } from './state';
  import { useLauncher } from './launcher-context';

  const { draft, effects, elements, execution, input, navigation, view } = useLauncher();
  let panel = $derived(draft.m.panel);
  let primaryDisabled = $derived(effects.busy || execution.launching ||
    (draft.staleTestDraft && !panel) || input.intaking || input.picking || !!draft.preview ||
    (view.editingExecution && (!!execution.execution || view.unmatchedExecutionText || input.ime !== 'idle')) ||
    (view.hasResults && (!view.chosen || view.resultBusy || !!view.resultError)) ||
    (!panel && !!draft.m.action && !canSubmit(draft.m, view.action)));
</script>

<footer>
  {#if panel}
    <button onmousedown={(event) => event.preventDefault()} onclick={input.togglePanel}>
      <Icon name="back" size={14} /> Back <Kbd chord="Esc" />
    </button>
  {:else}
    <button class="workspace-label" title="Switch workspace (Ctrl+W)"
      onmousedown={(event) => event.preventDefault()} onclick={() => navigation.openPicker('workspace')}>
      <Icon name="workspace" size={14} /><span>{draft.catalog?.workspace ?? 'home'}</span><span class="ws-caret"><Icon name="chevron-down" size={12} /></span>
    </button>
  {/if}
  <div class="footer-actions">
    {#if !panel}
      <button aria-expanded="false"
        onmousedown={(event) => event.preventDefault()} onclick={input.togglePanel}>
        Commands <Kbd chord="Ctrl K" />
      </button>
      {#if !view.editingExecution || !execution.approval}
        <span class="footer-sep" aria-hidden="true"></span>
      {/if}
    {/if}
    {#if !view.editingExecution || !execution.approval}
      <button bind:this={elements.primaryButton} class="primary surface-action" disabled={primaryDisabled}
        onmousedown={(event) => event.preventDefault()} onclick={input.clickPrimary}>
        {view.primaryLabel}<Kbd chord="Enter" />
      </button>
    {/if}
  </div>
</footer>
