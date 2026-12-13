type Calculation = { ok: true; result: string } | { ok: false; error: string };
type Token = number | string;

const maxLength = 1024;
const maxTokens = 256;
const maxDepth = 32;
const maxMagnitude = Number.MAX_SAFE_INTEGER;
const maxCoefficient = BigInt(maxMagnitude);
const unaryPrecedence = 3;
const precedence = new Map([
  ['+', 1],
  ['-', 1],
  ['*', 2],
  ['/', 2],
  ['^', 4],
]);

class CalculationError extends Error {}

function magnitudeError(): CalculationError {
  return new CalculationError(`A number or intermediate result exceeds ${maxMagnitude} in magnitude.`);
}

function bounded(value: number): number {
  if (!Number.isFinite(value)) throw new CalculationError('Result is not finite.');
  if (Math.abs(value) > maxMagnitude) throw magnitudeError();
  return value;
}

function decimalParts(text: string) {
  const [mantissa, exponent = '0'] = text.split(/[eE]/);
  const dot = mantissa.indexOf('.');
  const places = dot === -1 ? 0 : mantissa.length - dot - 1;
  return { coefficient: BigInt(mantissa.replace('.', '')), exponent: Number(exponent) - places };
}

function readNumber(text: string): number {
  const value = bounded(Number(text));
  if (value === 0) {
    const [mantissa] = text.split(/[eE]/, 1);
    if (/[1-9]/.test(mantissa)) throw new CalculationError('Value is too small to represent.');
  }
  // Check the exact decimal at the boundary, where conversion can round down.
  if (Math.abs(value) === maxMagnitude) {
    const { coefficient, exponent } = decimalParts(text);
    const magnitude = coefficient < 0n ? -coefficient : coefficient;
    const scale = 10n ** BigInt(Math.abs(exponent));
    const exceedsLimit =
      exponent < 0 ? magnitude > maxCoefficient * scale : magnitude * scale > maxCoefficient;
    if (exceedsLimit) throw magnitudeError();
  }
  return value;
}

function tokenize(source: string): Token[] {
  const pattern = /\s+|(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?|[+\-*/^()]/y;
  const tokens: Token[] = [];
  while (pattern.lastIndex < source.length) {
    const position = pattern.lastIndex;
    const text = pattern.exec(source)?.[0];
    if (text === undefined) {
      throw new CalculationError(
        `Unexpected character ${JSON.stringify(source[position])} at position ${position + 1}.`,
      );
    }
    if (!text.trim()) continue;
    if (tokens.length >= maxTokens) throw new CalculationError(`Use at most ${maxTokens} tokens.`);
    tokens.push(/[\d.]/.test(text[0]) ? readNumber(text) : text);
  }
  return tokens;
}

function applyOperator(operator: string, left: number, right: number): number {
  switch (operator) {
    case '+':
    case '-':
    case '*': {
      // Combine the shortest decimal forms before converting back to a Number.
      const a = decimalParts(String(left));
      const b = decimalParts(String(right));
      if (operator === '*') {
        return readNumber(`${a.coefficient * b.coefficient}e${a.exponent + b.exponent}`);
      }

      const exponent = Math.min(a.exponent, b.exponent);
      const leftCoefficient = a.coefficient * 10n ** BigInt(a.exponent - exponent);
      const rightCoefficient = b.coefficient * 10n ** BigInt(b.exponent - exponent);
      const result =
        operator === '+' ? leftCoefficient + rightCoefficient : leftCoefficient - rightCoefficient;
      return readNumber(`${result}e${exponent}`);
    }
    case '/':
    case '^': {
      if (operator === '/' && right === 0) throw new CalculationError('Division by zero.');
      const value = bounded(operator === '/' ? left / right : left ** right);
      if (value === 0 && left !== 0) throw new CalculationError('Value is too small to represent.');
      return value;
    }
    default:
      throw new Error(`Unknown arithmetic operator ${operator}`);
  }
}

export function evaluateCalculation(source: string): Calculation {
  try {
    if (source.length > maxLength) {
      throw new CalculationError(`Use at most ${maxLength} characters.`);
    }
    const tokens = tokenize(source);
    if (!tokens.length) throw new CalculationError('Enter an expression.');

    let cursor = 0;
    function expression(minimumPrecedence: number, depth: number): number {
      if (depth > maxDepth) throw new CalculationError('Expression is nested too deeply.');

      const token = tokens[cursor++];
      let value: number;
      if (typeof token === 'number') {
        value = token;
      } else if (token === '(') {
        value = expression(0, depth + 1);
        if (tokens[cursor++] !== ')') throw new CalculationError('Expected a closing parenthesis.');
      } else if (token === '+' || token === '-') {
        const operand = expression(unaryPrecedence, depth + 1);
        value = token === '-' ? -operand : operand;
      } else {
        throw new CalculationError('Expected a number or an opening parenthesis.');
      }

      while (true) {
        const op = tokens[cursor];
        if (typeof op !== 'string') break;
        const level = precedence.get(op);
        if (level === undefined || level < minimumPrecedence) break;
        cursor++;
        // Powers associate right to left, while the other operators associate left to right.
        const right = expression(op === '^' ? level : level + 1, depth + 1);
        value = applyOperator(op, value, right);
      }
      return value;
    }

    const value = expression(0, 0);
    if (cursor !== tokens.length) {
      throw new CalculationError('Expected an operator or the end of the expression.');
    }
    return { ok: true, result: String(value) };
  } catch (error) {
    if (error instanceof CalculationError) return { ok: false, error: error.message };
    throw error;
  }
}
