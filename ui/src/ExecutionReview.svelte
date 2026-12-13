<script lang="ts">
  import type { Attachment, CommandOutput, CommandReview } from './types';

  let { preview, title, attachments, disabled = false, confirm, edit, cancel }: {
    preview: CommandReview;
    title: string;
    attachments: Attachment[];
    disabled?: boolean;
    confirm: () => void;
    edit: () => void;
    cancel: () => void;
  } = $props();
  let confirmation: HTMLButtonElement;
  const destinations: Record<CommandOutput, string> = {
    notice: 'Show stdout in a notice',
    panel: 'Show stdout in the launcher',
    clipboard: 'Copy stdout to clipboard',
    paste: 'Type stdout into previous window',
    prompt: 'Send stdout to ASK',
    note: 'Append stdout to daily note',
  };

  export function focusConfirmation() {
    confirmation?.focus({ preventScroll: true });
  }

  function argumentAnnotations(argument: string) {
    const names: Record<string, string> = { '\r': 'CR', '\n': 'LF', '\t': 'Tab' };
    const annotations = [];
    let previous = 0;
    let characters = 0;
    for (const match of argument.matchAll(/[\p{Cc}\p{Bidi_Control}]|^ +| +$/gu)) {
      const text = match[0];
      characters += [...argument.slice(previous, match.index)].length;
      const at = characters + 1;
      if (text.length > 1) annotations.push(`${text.length} spaces from character ${at}`);
      else if (text === ' ') annotations.push(`Space at character ${at}`);
      else {
        const hex = text.charCodeAt(0).toString(16).toUpperCase().padStart(4, '0');
        annotations.push(`${names[text] ?? `U+${hex}`} at character ${at}`);
      }
      previous = match.index + text.length;
      characters += text.length;
    }
    return annotations.join(', ');
  }

  function copyArgument(event: ClipboardEvent) {
    const selection = document.getSelection();
    if (!event.clipboardData || !selection?.rangeCount || selection.isCollapsed) return;
    const range = selection.getRangeAt(0);
    const start = range.startContainer;
    const code = (start instanceof Element ? start : start.parentElement)?.closest('ol code');
    if (!(event.currentTarget instanceof HTMLElement) || !code || !event.currentTarget.contains(code) ||
        !code.contains(range.endContainer)) return;
    event.clipboardData.setData('text/plain', range.toString());
    event.preventDefault();
  }
</script>

<section class="execution-review" aria-label={preview.kind === 'prompt' ? 'Prompt review' : 'Command review'} oncopy={copyArgument}>
  <div class="section-name">Review {title}</div>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex (Allow keyboard scrolling of long reviews.) -->
  <dl tabindex="0" aria-label={preview.kind === 'prompt' ? 'Prompt details' : 'Launch details'}>
    {#if preview.kind === 'prompt'}
      <dt>Agent</dt><dd>{preview.target}</dd>
      <dt>Prompt</dt><dd><pre>{preview.text}</pre></dd>
    {:else}
      <dt>{preview.kind === 'url' ? 'URL' : preview.kind === 'script' ? 'Interpreter' : 'Executable'}</dt>
      <dd><code>{preview.target}</code></dd>
    {/if}
    {#if preview.kind === 'app' || preview.kind === 'script'}
      {#if preview.kind === 'script'}
        <dt>Script</dt><dd><code>{preview.script}</code></dd>
      {/if}
      <dt>Working directory</dt><dd><code>{preview.cwd ?? 'Inherited'}</code></dd>
      <dt>Arguments</dt>
      <dd>
        {#if preview.args.length}
          <ol>
            {#each preview.args as arg}
              {@const annotations = argumentAnnotations(arg)}
              <li>
                <code>{arg}</code>
                {#if annotations}<small>{annotations}</small>{/if}
                {#if !arg}<em>Empty argument</em>{/if}
              </li>
            {/each}
          </ol>
        {:else}None{/if}
      </dd>
    {/if}
    {#if preview.kind === 'script'}
      <dt>Output after successful completion</dt>
      <dd>{destinations[preview.output]}</dd>
      {#if preview.deliveryTarget}<dt>Destination</dt><dd>{preview.deliveryTarget}</dd>{/if}
    {/if}
    {#if attachments.length}
      <dt>Attachments</dt>
      <dd><ul>{#each attachments as attachment (attachment.id)}<li>{attachment.name}</li>{/each}</ul></dd>
    {/if}
  </dl>
  <div class="recovery-actions">
    <button {disabled} onclick={edit}>Edit</button>
    <button {disabled} onclick={cancel}>Cancel</button>
    <button class="primary" bind:this={confirmation} {disabled}
      onclick={(event) => { if (event.detail <= 1) confirm(); }}>
      {preview.kind === 'prompt' ? 'Send prompt' : 'Confirm launch'}
    </button>
  </div>
</section>

<style>
  section { display: flex; flex-direction: column; min-height: 0; margin-block: var(--space-8); }
  dl {
    overflow: auto;
    min-height: 0;
    max-height: var(--execution-detail-height);
    margin: 0 0 var(--space-8);
    padding: var(--space-8);
    background: var(--subtle-fill);
    border-radius: var(--radius-md);
    user-select: text;
  }
  dt { color: var(--text-secondary); font-size: var(--type-label); }
  dd { margin: 0 0 var(--space-4); }
  ol, ul { margin: 0; padding-inline-start: var(--space-24); }
  ol li {
    padding: var(--space-2) var(--space-6);
    margin-block: var(--space-4);
    border: var(--border-width) solid var(--glass-hairline);
    border-radius: var(--radius-sm);
    background: var(--edit-layer);
  }
  ol code { white-space: break-spaces; unicode-bidi: isolate; }
  ol small { display: block; color: var(--text-tertiary); font-size: var(--type-sm); user-select: none; }
  pre, code { white-space: pre-wrap; overflow-wrap: anywhere; }
  pre { font: inherit; margin: 0; }
  .recovery-actions { justify-content: end; flex-shrink: 0; gap: var(--space-8); }
  .recovery-actions button {
    min-height: var(--space-32);
    padding: var(--space-6) var(--space-12);
    border: var(--border-width) solid var(--control-border);
    border-radius: var(--radius-md);
    color: var(--text);
  }
  .recovery-actions button:hover { background: var(--hover-fill); }
  button.primary {
    color: var(--on-accent);
    background: var(--accent-fill);
    border-color: transparent;
    font-weight: var(--weight-semibold);
  }
  button.primary:hover { background: var(--accent-hover); }
  button.primary:focus-visible {
    outline: var(--focus-width) solid var(--focus);
    outline-offset: var(--focus-width);
  }
</style>
