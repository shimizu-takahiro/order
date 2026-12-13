import type { CommandRequest } from './launcher-types.ts';
import type { Attachment, CommandConfirmation, CommandDefinition, CommandInput } from './types.ts';

export type CommandFields = CommandInput['fields'];

export function commandFields(definition: CommandDefinition, input: string, values: CommandFields) {
  return Object.fromEntries(definition.fields.map(({ name, kind }, index) => [
    name, Object.hasOwn(values, name) ? values[name] : index === 0 && kind === 'text' ? input : '',
  ]));
}

export function usesCommandFields(definition: CommandDefinition | undefined) {
  return !!definition && (definition.kind !== 'prompt' || definition.fields.length > 0);
}

export function hasUnplacedCommandText(definition: CommandDefinition | undefined, input: string) {
  return !!input && usesCommandFields(definition) && definition?.fields[0]?.kind !== 'text';
}

export function commandInput(definition: CommandDefinition, input: string, values: CommandFields, attachments: Attachment[]): CommandInput {
  const attachmentIds = attachments.map(({ id }) => id);
  return usesCommandFields(definition)
    ? { fields: commandFields(definition, input, values), attachmentIds }
    : { fields: {}, text: input, attachmentIds };
}

export function requiresCommandReview(definition: CommandDefinition, attachments: number, settingsTest: boolean) {
  return !!(definition.requiresReview || definition.needsClipboard || definition.needsSelection ||
    (definition.kind !== 'prompt' && attachments > 0) || settingsTest);
}

export function commandAttachmentProblem(definition: CommandDefinition, attachments: Attachment[]) {
  if (attachments.length && !definition.acceptsFiles)
    return 'Remove the attachments or choose a command that accepts files.';
  if (usesCommandFields(definition) && attachments.some((file) => file.directory))
    return 'Remove folder attachments. This command accepts files.';
}

export type CommandReviewAttempt = { request: CommandRequest; approval?: CommandConfirmation };

export class CommandReviewGate {
  private current?: CommandReviewAttempt;
  private confirming = false;

  start(request: CommandRequest): CommandReviewAttempt | undefined {
    if (this.current || this.confirming) return;
    return this.current = { request };
  }

  accept(attempt: CommandReviewAttempt, approval: CommandConfirmation) {
    if (this.current !== attempt) return false;
    attempt.approval = approval;
    return true;
  }

  take(attempt: CommandReviewAttempt) {
    if (this.current !== attempt || !attempt.approval) return;
    this.current = undefined;
    this.confirming = true;
    return attempt.approval;
  }

  invalidate(attempt = this.current) {
    if (this.current !== attempt) return;
    this.current = undefined;
    return attempt?.approval;
  }

  settled() {
    this.confirming = false;
  }
}
