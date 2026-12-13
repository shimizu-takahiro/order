import { rows } from './match';
import { hasUnplacedCommandText, usesCommandFields } from './command-draft';
import { selected } from './results';
import { searchMode, searchRows, searchStatus } from './search-results';
import { calculation, calculationRows, canAttach, canSubmit, commandDefinitionChanged, commands, doneRows,
  inputProblem, isCalculator, primaryTitle, selectedAction } from './state';
import type { LauncherDraft } from './launcher-draft.svelte.ts';

type EditingState = Readonly<{ composing: boolean; confirming: boolean }>;
type FeedState = Readonly<{ taskLoading: boolean; listError: string }>;
type EffectState = Readonly<{ busy: boolean; copied: string; copyRequest: unknown }>;

export class LauncherView {
  constructor(
    private draft: Readonly<Pick<LauncherDraft, 'm' | 'catalog' | 'recoveries'>>,
    private editing: EditingState,
    private feeds: FeedState,
    private status: EffectState,
  ) {}
  action = $derived.by(() => this.draft.catalog ? selectedAction(this.draft.m, this.draft.catalog) : undefined);
  executionDefinition = $derived.by(() => this.draft.m.commandDefinition);
  changedExecutionDefinition = $derived.by(() => commandDefinitionChanged(this.draft.m, this.action));
  editingExecution = $derived.by(() => !!this.executionDefinition && !this.draft.m.panel);
  inlineArguments = $derived(this.editingExecution && usesCommandFields(this.executionDefinition));
  unmatchedExecutionText = $derived.by(() => this.editingExecution && hasUnplacedCommandText(this.executionDefinition, this.draft.m.input));
  missing = $derived.by(() => !!this.draft.m.action && !this.action);
  taskMode = $derived.by(() => !this.changedExecutionDefinition && this.action?.input === 'tasks');
  calcMode = $derived.by(() => !this.changedExecutionDefinition && isCalculator(this.action));
  queryMode = $derived.by(() => this.changedExecutionDefinition ? undefined : searchMode(this.action));
  acceptsAttachments = $derived.by(() => canAttach(this.draft.m, this.action));
  invalid = $derived.by(() => inputProblem(this.draft.m, this.action));
  editingQuery = $derived.by(() => !this.draft.m.panel && (this.editing.composing || this.editing.confirming));
  taskRows = $derived.by(() => this.taskMode ? doneRows(this.draft.m) : []);
  matches = $derived.by(() => this.draft.catalog && !this.draft.m.action ? rows(this.draft.catalog, this.draft.m.input) : []);
  rootSelection = $derived.by(() => selected(this.matches, this.draft.m.selection));
  options = $derived.by(() => this.draft.catalog && this.draft.m.panel ? commands(this.draft.m, this.draft.catalog, !!this.draft.recoveries.length).map((option) =>
    this.taskMode && (this.feeds.taskLoading || !!this.feeds.listError) && ['primary', 'secondary', 'complete-with-comment'].includes(option.id)
      ? { ...option, disabled: true } : option) : []);
  calc = $derived.by(() => this.editing.composing ? undefined : calculation(this.draft.m, this.action));
  searchList = $derived.by(() => !this.draft.m.panel && !!this.queryMode);
  hasResults = $derived.by(() => !!this.draft.m.panel || !this.draft.m.action || this.taskMode || this.calcMode || this.searchList);
  resultRows = $derived.by(() => this.draft.m.panel ? this.options : this.taskMode ? this.taskRows : this.calcMode ? calculationRows(this.action, this.calc)
    : this.searchList ? searchRows(this.draft.m.search) : this.matches);
  chosen = $derived.by(() => selected(this.resultRows, this.draft.m.panel ? this.draft.m.panel.selection : this.draft.m.selection));
  searchHeading = $derived.by(() => this.queryMode === 'grep' ? 'Workspace text matches' : 'Workspace files');
  resultHeading = $derived.by(() => this.draft.m.panel ? 'Commands' : this.taskMode ? 'Open tasks' : this.calcMode ? 'Result'
    : this.searchList ? this.searchHeading : 'Actions');
  resultLabel = $derived.by(() => this.draft.m.panel ? 'Available commands' : this.calcMode ? 'Calculation result' : this.taskMode
    ? 'Open tasks' : this.searchList ? this.searchHeading : 'Matching actions');
  resultStatus = $derived.by(() => this.draft.m.panel ? (!this.options.length && this.draft.catalog ? 'No matching commands' : '')
    : this.taskMode ? (this.feeds.taskLoading || (!this.draft.m.tasks && !this.draft.m.attachments.length && !this.feeds.listError) ? 'Reading daily notes…'
      : this.draft.m.selection === null ? 'The selected task changed. Choose a task again.' : '')
    : this.calcMode ? this.status.copied
    : this.searchList ? [this.status.copied, searchStatus(this.draft.m.search, this.draft.m.input, !!this.invalid, this.editing.composing || this.editing.confirming, this.draft.m.selection)].filter(Boolean).join(' · ')
    : !this.matches.length && this.draft.catalog ? 'No matching actions' : '');
  resultError = $derived.by(() => this.draft.m.panel ? '' : this.taskMode ? this.feeds.listError : this.calcMode && this.calc && !this.calc.ok ? this.calc.error
    : this.searchList && this.draft.m.search?.status === 'failed' ? this.draft.m.search.message ?? 'Search failed.' : '');
  resultBusy = $derived.by(() => this.status.busy || (!this.draft.m.panel && (this.taskMode && this.feeds.taskLoading || this.calcMode && (!!this.status.copyRequest || this.editing.composing))));
  label = $derived.by(() => this.draft.m.panel ? 'Commands' : (this.action?.title ?? this.draft.m.action ?? 'Search actions'));
  value = $derived.by(() => this.draft.m.panel?.query ?? this.draft.m.input);
  primaryLabel = $derived.by(() => this.draft.m.panel
    ? 'Run command'
    : this.action
      ? this.draft.m.testRevision && !this.action.command ? 'Send test' : primaryTitle(this.draft.m, this.action)
      : this.rootSelection?.fallback
        ? 'Run action'
        : this.rootSelection?.action.input === 'none' && !this.draft.m.attachments.length
          ? this.rootSelection.action.primary.label
          : 'Choose action');

}
