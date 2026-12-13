import type { ElicitationAnswer, ElicitationField } from './types.ts';

export type { ElicitationChoice, ElicitationForm } from './types.ts';
export type { ElicitationAnswer, ElicitationField };

export type FormValues = ReadonlyMap<string, string | boolean | string[]>;
type Content = Extract<ElicitationAnswer, { action: 'accept' }>['content'];
type AnswerValue = Content[string];

export function initialAnswers(fields: ElicitationField[]): FormValues {
  const answers = new Map<string, string | boolean | string[]>();
  for (const field of fields) {
    if (field.default !== undefined && field.default !== null) {
      const value = field.default;
      answers.set(field.name, typeof value === 'number' ? String(value) : Array.isArray(value) ? [...value] : value);
    }
  }
  return answers;
}

export function reviewAnswers(fields: ElicitationField[], values: FormValues):
  { content: Content; errors?: never } | { errors: Map<string, string>; content?: never } {
  const entries: [string, AnswerValue][] = [];
  const errors = new Map<string, string>();
  for (const field of fields) {
    const value = values.get(field.name);
    const missing = value === undefined || (value === '' && field.type !== 'string' && field.type !== 'singleSelect');
    if (missing) {
      if (field.required) errors.set(field.name, 'Required');
    } else {
      const answer = validate(field, value);
      if (answer.error !== undefined) errors.set(field.name, answer.error);
      else entries.push([field.name, answer.value]);
    }
  }
  return errors.size ? { errors } : { content: Object.fromEntries(entries) };
}

function validate(field: ElicitationField, value: NonNullable<ReturnType<FormValues['get']>>):
  { value: AnswerValue; error?: never } | { error: string; value?: never } {
  switch (field.type) {
    case 'boolean':
      return typeof value === 'boolean' ? { value } : { error: 'Choose Yes or No.' };
    case 'integer':
    case 'number': {
      const digits = typeof value === 'string' ? value.trim() : '';
      const number = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(digits) ? Number(digits) : NaN;
      if (!Number.isFinite(number)) return { error: 'Enter a number.' };
      if (field.type === 'integer' && !Number.isSafeInteger(number)) return { error: 'Enter a whole number.' };
      if (field.minimum != null && number < field.minimum) return { error: `Use ${field.minimum} or higher.` };
      if (field.maximum != null && number > field.maximum) return { error: `Use ${field.maximum} or lower.` };
      return { value: number };
    }
    case 'singleSelect':
      return typeof value === 'string' && field.choices.some((choice) => choice.value === value)
        ? { value } : { error: 'Choose one of the listed options.' };
    case 'multiSelect':
      if (!Array.isArray(value) || new Set(value).size !== value.length ||
          value.some((item) => !field.choices.some((choice) => choice.value === item)))
        return { error: 'Choose from the listed options.' };
      if (field.minItems != null && value.length < field.minItems) return { error: `Choose at least ${field.minItems}.` };
      if (field.maxItems != null && value.length > field.maxItems) return { error: `Choose no more than ${field.maxItems}.` };
      return { value: [...value] };
    case 'string': {
      if (typeof value !== 'string') return { error: 'Enter text.' };
      const length = [...value].length;
      if (field.minLength != null && length < field.minLength) return { error: `Use at least ${field.minLength} characters.` };
      if (field.maxLength != null && length > field.maxLength) return { error: `Use no more than ${field.maxLength} characters.` };
      return { value };
    }
  }
}

export function answerLabel(field: ElicitationField, value: AnswerValue | undefined): string {
  if (value === undefined) return 'Skipped';
  if (field.type === 'singleSelect') return field.choices.find((choice) => choice.value === value)?.title ?? String(value);
  if (field.type === 'multiSelect' && Array.isArray(value)) {
    const labels = value.map((item) => field.choices.find((choice) => choice.value === item)?.title ?? item);
    return labels.join(', ') || 'No options selected';
  }
  return typeof value === 'boolean' ? value ? 'Yes' : 'No' : String(value);
}
