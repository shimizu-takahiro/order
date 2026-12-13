import type Chips from './Chips.svelte';
import type ExecutionFields from './ExecutionFields.svelte';
import type ExecutionReview from './ExecutionReview.svelte';
import type ResultList from './ResultList.svelte';

export class LauncherElements {
  field = $state.raw<HTMLTextAreaElement>()!;
  completionField = $state.raw<HTMLTextAreaElement>();
  executionFields = $state.raw<ExecutionFields>();
  executionReview = $state.raw<ExecutionReview>();
  executionActivity = $state.raw<HTMLElement>();
  primaryButton = $state.raw<HTMLButtonElement>();
  picker = $state.raw<HTMLInputElement>()!;
  chips = $state.raw<Chips>();
  surface = $state.raw<HTMLElement>()!;
  resultList = $state.raw<ResultList>();
  commandResults = $state.raw<ResultList>();
  testReviewButton = $state.raw<HTMLButtonElement>();
}
