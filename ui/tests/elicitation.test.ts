import assert from 'node:assert/strict';
import { test } from 'node:test';
import { answerLabel, initialAnswers, reviewAnswers, type ElicitationField } from '../src/elicitation.ts';

const choices = [{ value: 'small', title: 'Small team' }, { value: 'large', title: 'Large team' }];
const fields: ElicitationField[] = [
  { name: 'group', type: 'singleSelect', required: true, choices, default: 'small' },
  { name: 'sizes', type: 'multiSelect', required: true, choices, minItems: 1, default: ['small'] },
  { name: 'count', type: 'integer', required: true, minimum: 1, maximum: 5, default: 3 },
  { name: 'enabled', type: 'boolean', required: true, default: false },
  { name: 'note', type: 'string', required: false, minLength: 2, maxLength: 4 },
];

test('review displays named choices but sends raw IDs and typed primitive values', () => {
  const answers = initialAnswers(fields);
  const review = reviewAnswers(fields, answers);
  assert.equal(answerLabel(fields[4], review.content?.note), 'Skipped');
  assert.deepEqual(review.content, { group: 'small', sizes: ['small'], count: 3, enabled: false });
  assert.equal(answerLabel(fields[0], review.content?.group), 'Small team');
  assert.equal(answerLabel(fields[1], review.content?.sizes), 'Small team');
  assert.equal(answerLabel(fields[3], review.content?.enabled), 'No');

  const edited = new Map(answers).set('group', 'large').set('note', '🍃字');
  assert.deepEqual(reviewAnswers(fields, edited).content, {
    group: 'large', sizes: ['small'], count: 3, enabled: false, note: '🍃字',
  });
  assert.equal(review.content?.group, 'small');
});

test('review rejects absent required answers, fractional integers and unoffered choices', () => {
  const answers = new Map(initialAnswers(fields));
  answers.set('group', 'external');
  answers.set('sizes', ['small', 'small']);
  answers.set('count', '2.5');
  answers.delete('enabled');
  assert.deepEqual([...reviewAnswers(fields, answers).errors!.keys()], ['group', 'sizes', 'count', 'enabled']);
});

test('property names from the schema remain ordinary answer keys', () => {
  const fields: ElicitationField[] = [{ name: '__proto__', type: 'string', required: true, default: 'named answer' }];
  const { content } = reviewAnswers(fields, initialAnswers(fields));
  assert.equal(Object.getPrototypeOf(content), Object.prototype);
  assert.equal(JSON.stringify(content), '{"__proto__":"named answer"}');
});
