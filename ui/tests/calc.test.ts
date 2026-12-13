import assert from 'node:assert/strict';
import test from 'node:test';
import { evaluateCalculation } from '../src/calc.ts';

test('CALC follows arithmetic precedence, signs and grouping', () => {
  for (const [source, result] of [
    ['1 + 2 * 3', '7'],
    ['(1 + 2) * 3', '9'],
    ['18 / 3 / 2 - 1 - 1', '1'],
    ['\t+(2 * -3) - -4 ', '-2'],
    ['2^3^2', '512'],
    ['-2^2', '-4'],
    ['(-2)^2', '4'],
    ['2^-2', '0.25'],
    ['.5 + 1. + 2e-1', '1.7'],
  ]) {
    assert.deepEqual(evaluateCalculation(source), { ok: true, result }, source);
  }
});

test('CALC formats results for preview and copying', () => {
  for (const [source, result] of [
    ['0.1 + 0.2', '0.3'],
    ['0.1 + 0.7', '0.8'],
    ['0.1 + 0.2 - 0.3', '0'],
    ['0.1 * 0.2 - 0.02', '0'],
    ['0.3000000000000001 - 0.3', '1e-16'],
    ['-0', '0'],
    ['0e-400', '0'],
    ['3e-100 / 3', '1e-100'],
    ['1 / 3', '0.3333333333333333'],
    ['2^0.5', '1.4142135623730951'],
    ['123456789012345.5', '123456789012345.5'],
    ['123456789012345 + 0.5', '123456789012345.5'],
    ['1000000000000000 + 1', '1000000000000001'],
    ['9007199254740990 + 1', '9007199254740991'],
  ]) {
    assert.deepEqual(evaluateCalculation(source), { ok: true, result }, source);
  }
});

test('CALC reports syntax and arithmetic errors inline', () => {
  for (const [source, message] of [
    ['', /enter an expression/i],
    ['1 / -0', /division by zero/i],
    ['1 / (2^1024)', /not finite/i],
    ['1e309', /not finite/i],
    ['(-1)^0.5', /not finite/i],
    ['1e-400', /too small/i],
    ['1e-200 * 1e-200', /too small/i],
    ['1e-315 / 1e10', /too small/i],
    ['2^-2000', /too small/i],
    ['(3 + 4', /closing parenthesis/i],
    ['3 +', /expected a number/i],
    ['2(4)', /expected an operator/i],
    ['1.2.3', /expected an operator/i],
    ['1e+', /unexpected character/i],
    ['alert(1)', /unexpected character/i],
    ['1; 2', /unexpected character/i],
    ['0xFF', /unexpected character/i],
  ] as const) {
    const result = evaluateCalculation(source);
    assert.ok(!result.ok, source);
    assert.match(result.error, message, source);
  }
});

test('CALC rejects values outside the safe integer magnitude', () => {
  for (const source of [
    '9007199254740993 + 1',
    '9.0071992547409911e15',
    '-9007199254740991.1',
    '9007199254740990 + 2 - 2',
    '9007199254740991 + 0.1',
    '9007199254740991 * 2',
    '9007199254740991 / 0.5',
    '(-2)^53',
  ]) {
    const result = evaluateCalculation(source);
    assert.ok(!result.ok, source);
    assert.match(result.error, /exceeds 9007199254740991 in magnitude/i, source);
  }
});

test('CALC bounds source length, token count and recursive expressions', () => {
  assert.equal(evaluateCalculation(' '.repeat(1023) + '0').ok, true);
  assert.equal(evaluateCalculation(Array(128).fill('1').join('+')).ok, true);
  assert.equal(evaluateCalculation('('.repeat(32) + '1' + ')'.repeat(32)).ok, true);

  for (const [source, message] of [
    [' '.repeat(1024) + '0', /at most 1024 characters/i],
    [Array(129).fill('1').join('+'), /at most 256 tokens/i],
    ['('.repeat(33) + '1' + ')'.repeat(33), /nested too deeply/i],
    ['-'.repeat(33) + '1', /nested too deeply/i],
    [Array(34).fill('1').join('^'), /nested too deeply/i],
  ] as const) {
    const result = evaluateCalculation(source);
    assert.ok(!result.ok);
    assert.match(result.error, message);
  }
});
