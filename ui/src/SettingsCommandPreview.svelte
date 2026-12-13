<script lang="ts">
  import SettingsControl from './SettingsControl.svelte';
  import { settingsClient } from './settings-client.ts';
  import { commandOutputs, commandSample, sameValue, usesFreeText } from './settings-model.ts';
  import type { CommandInput, CommandReview, CommandSettings } from './types.ts';

  type Fields = CommandInput['fields'];
  let { command, providers, active, values, dirty, diskReady, busy, changeSample, test }: {
    command: CommandSettings;
    providers: [string, string][];
    active: boolean;
    values: Fields;
    dirty: boolean;
    diskReady: boolean;
    busy: boolean;
    changeSample: (name: string, value: string) => void;
    test: (sample: Fields) => void;
  } = $props();

  type Check = { command: CommandSettings; sample: Fields; review?: CommandReview; error?: string };
  let preview = $state.raw<Check | null>(null);
  let automatic = $state(false);
  let manual = $state(false);
  let freeText = $derived(usesFreeText(command));
  let sample = $derived(commandSample(command, values));
  let valid = $derived(preview && sameValue(preview.command, command) && sameValue(preview.sample, sample) ? preview : null);
  let waiting = $derived(freeText ? automatic : manual);
  let needsText = $derived(freeText && command.target.kind === 'prompt' &&
    !command.target.template.replaceAll('{text}', '').trim() && !sample.text.trim());
  let hint = $derived(!command.enabled ? 'Enable this command before testing.'
    : !diskReady ? 'Resolve the config file issue before testing.'
    : dirty ? 'Apply your changes before testing.'
    : needsText ? 'Enter sample text before testing.'
    : !valid?.review || waiting ? 'Preview the command before testing.'
    : 'Opens a draft in the launcher for review.');
  let provider = $derived(command.target.kind === 'prompt' && command.target.agent
    ? providers.find(([id]) => command.target.kind === 'prompt' && id === command.target.agent)?.[1]
    : null);
  const outputs = Object.fromEntries(commandOutputs);

  async function check(request: Check) {
    try {
      request.review = await settingsClient.previewCommand(request.command, request.sample);
    } catch (reason) {
      request.error = String(reason);
    }
    return request;
  }

  // Free-text template preview tracks edits. Structured inputs and local paths
  // are resolved when the user asks to preview a complete sample.
  $effect(() => {
    if (!active || !freeText || command.target.kind !== 'prompt' || !command.target.template.trim()) {
      automatic = false;
      return;
    }
    const request = { command: $state.snapshot(command), sample: { ...sample } };
    let current = true;
    automatic = true;
    const timer = setTimeout(async () => {
      const result = await check(request);
      if (!current) return;
      preview = result;
      automatic = false;
    }, 120);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  });

  async function previewCommand() {
    if (manual) return;
    manual = true;
    const result = await check({ command: $state.snapshot(command), sample: { ...sample } });
    if (!sameValue(preview?.command, command) || sameValue(result.command, command)) preview = result;
    manual = false;
  }
</script>

<div class="command-preview">
  {#if freeText}
    <SettingsControl id="settings-command-sample-text" label="Sample input" type="textarea" rows={3} value={sample.text}
      change={(value) => changeSample('text', value)} />
  {:else}
    {#each command.fields as field, index (index)}
      <SettingsControl id={`settings-command-sample-${index}`} label={`Sample ${field.label || `field ${index + 1}`}`}
        type={field.kind === 'integer' ? 'number' : 'text'} step={field.kind === 'integer' ? 1 : undefined}
        options={field.kind === 'choice' ? [['', 'Choose a value'], ...Array.from(new Set(field.choices), (choice) => [choice, choice] as const)] : undefined}
        value={sample[field.name]} required change={(value) => changeSample(field.name, value)} />
    {/each}
    {#if 'args' in command.target && command.target.args.includes('{files}')}
      <p class="field-hint">Attach files in the launcher to include their paths in the review.</p>
    {/if}
    <div class="card-actions">
      <button type="button" id="settings-command-preview-button" disabled={waiting} onclick={previewCommand}>
        {waiting ? 'Expanding…' : 'Preview command'}
      </button>
    </div>
  {/if}

  {#if valid?.error && !waiting}
    <p class="error-message" role="alert">{valid.error}</p>
  {:else if command.target.kind === 'prompt'}
    {@const review = valid?.review?.kind === 'prompt' ? valid.review : null}
    <div class="preview-group">
      <div class="card-title">
        <span class="field-label" id="settings-command-expansion-label">Expanded prompt</span>
        {#if review}<span class="field-hint">Agent {provider ?? review.target}</span>{/if}
      </div>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (Keyboard users can scroll the preview.) -->
      <pre id="settings-command-preview-text" tabindex="0" role="region" aria-labelledby="settings-command-expansion-label"
        aria-busy={waiting}>{waiting ? 'Expanding…' : review?.text ?? (freeText
          ? 'Enter a prompt template to preview it.' : 'Enter sample values, then preview the command.')}</pre>
    </div>
  {:else if valid?.review}
    {@const review = valid.review}
    <dl class="command-review" id="settings-command-preview-result" role="status">
      <dt>{review.kind === 'url' ? 'URL' : review.kind === 'script' ? 'Interpreter' : 'Executable'}</dt>
      <dd><code>{review.target}</code></dd>
      {#if review.kind === 'script'}
        <dt>Script</dt><dd><code>{review.script}</code></dd>
        <dt>Output</dt><dd>{outputs[review.output]}{review.deliveryTarget ? ` · ${review.deliveryTarget}` : ''}</dd>
      {/if}
      {#if review.kind === 'app' || review.kind === 'script'}
        <dt>Working folder</dt><dd><code>{review.cwd}</code></dd>
        {#if review.args.length}
          <dt>Arguments</dt><dd><ol>{#each review.args as arg}<li><code>{arg || 'Empty argument'}</code></li>{/each}</ol></dd>
        {/if}
      {/if}
    </dl>
  {:else}
    <p class="field-hint">Preview to see the resolved target and values Order passes to it.</p>
  {/if}
  <div class="test-actions">
    <button type="button" id="settings-command-test" aria-describedby="settings-command-test-hint"
      disabled={dirty || !diskReady || busy || waiting || !command.enabled || needsText || !valid?.review}
      onclick={() => test({ ...sample })}>Test in launcher</button>
    <span id="settings-command-test-hint" class="field-hint">{hint}</span>
  </div>
</div>
