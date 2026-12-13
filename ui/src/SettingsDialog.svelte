<script lang="ts" module>
  import type { SettingsSnapshot } from './types.ts';

  export type Confirmation =
    | { kind: 'delete'; id: string; title: string }
    | { kind: 'revert' | 'close' }
    | { kind: 'reload'; snapshot: SettingsSnapshot; conflicts: string[] };
</script>

<script lang="ts">
  import { conflictLabels } from './settings-preferences.ts';
  let { dialog = $bindable(), confirmation, diskReady, dismiss, removeCommand, resolveDisk, discard, save }: {
    dialog?: HTMLDialogElement;
    confirmation: Confirmation | null;
    diskReady: boolean;
    dismiss: () => void;
    removeCommand: () => void;
    resolveDisk: (keepEdits: boolean) => void;
    discard: (closing: boolean) => void;
    save: () => void;
  } = $props();
</script>

<dialog bind:this={dialog} oncancel={(event) => { event.preventDefault(); dismiss(); }} aria-labelledby="settings-dialog-title">
  {#if confirmation}
    <div class="dialog-content">
      {#if confirmation.kind === 'delete'}
        <h2 id="settings-dialog-title">Delete {confirmation.title}?</h2>
        <p>Applying this change removes the command from the launcher and unpins it. If it was your default, Ask takes its place.</p>
        <div class="dialog-actions">
          <button type="button" onclick={dismiss}>Cancel</button>
          <button type="button" class="destructive-button" id="settings-confirm-delete" onclick={removeCommand}>Delete command</button>
        </div>
      {:else if confirmation.kind === 'reload'}
        <h2 id="settings-dialog-title">Review changes from another editor</h2>
        {#if confirmation.conflicts.length}
          <p>These fields also changed on disk. Keep edits to use your values for these fields and bring in the other disk changes.</p>
          <ul class="conflict-list">
            {#each conflictLabels(confirmation.conflicts) as conflict (conflict)}<li>{conflict}</li>{/each}
          </ul>
        {:else}
          <p>Your edits can be combined with the latest file.</p>
        {/if}
        <div class="dialog-actions">
          <button type="button" onclick={dismiss}>Cancel</button>
          <button type="button" class="danger-text" id="settings-use-disk" onclick={() => resolveDisk(false)}>Use disk version</button>
          <button type="button" class="primary-button" id="settings-merge-disk" onclick={() => resolveDisk(true)}>Keep edits</button>
        </div>
      {:else}
        {@const closing = confirmation.kind === 'close'}
        <h2 id="settings-dialog-title">{closing ? 'Apply edits before closing?' : 'Discard your edits?'}</h2>
        <p>Applied settings will remain in use.</p>
        <div class="dialog-actions">
          <button type="button" onclick={dismiss}>Keep editing</button>
          <button type="button" class="danger-text" id="settings-confirm-discard" onclick={() => discard(closing)}>
            {closing ? 'Discard and close' : 'Discard changes'}
          </button>
          {#if closing}
            <button type="button" class="primary-button" id="settings-save-and-close" disabled={!diskReady} onclick={save}>Apply and close</button>
          {/if}
        </div>
      {/if}
    </div>
  {/if}
</dialog>
