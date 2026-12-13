import type { Submission } from './launcher-types.ts';
import { sameDraft, type Model } from './state.ts';


export function noteRetryKey(
  request: Pick<Submission, 'id' | 'verb' | 'text' | 'task' | 'completionComment'>,
  attachments: string[],
): string | undefined {
  if (['addTask', 'logDone', 'saveNote', 'saveAndOpen'].includes(request.verb))
    return JSON.stringify([request.id, request.text, request.task, request.completionComment, attachments]);
}

export function failedSubmission(
  attempt: { epoch: number; model: Model; accepted: boolean },
  current: { epoch: number; model: Model; active: boolean; visible: boolean },
  retryNote: boolean,
): 'inline' | 'reopen' | 'recover' | 'keep' {
  const sameEpoch = current.epoch === attempt.epoch;
  if (sameEpoch && current.active && current.visible && sameDraft(attempt.model, current.model)) return 'inline';
  if (sameEpoch && attempt.accepted && retryNote && !current.visible &&
      !current.model.action && !current.model.input && !current.model.attachments.length)
    return 'reopen';
  if (attempt.accepted || !sameDraft(current.model, attempt.model)) return 'recover';
  return 'keep';
}
