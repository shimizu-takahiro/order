// Fail closed on syntax outside the SPDX subset used by Cargo and npm.
// Keep the selected alternative for downstream attribution work.
const allowed = new Set([
  '0BSD', 'Apache-2.0', 'Apache-2.0 WITH LLVM-exception', 'BSD-2-Clause', 'BSD-3-Clause',
  'CC0-1.0', 'ISC', 'MIT', 'MIT-0', 'Unicode-3.0', 'Unlicense', 'Zlib',
]);

export function permittedLicense(expression, cargo = false) {
  if (typeof expression !== 'string' || !expression) return null;
  const source = cargo ? expression.replaceAll('/', ' OR ') : expression;
  const tokens = source.match(/[()]|[^()\s]+/g) ?? [];
  let cursor = 0;
  const consume = (token) => tokens[cursor] === token && ++cursor;
  function identifier() {
    const token = tokens[cursor++];
    if (!token || !/^[a-zA-Z0-9.+-]+$/.test(token) || /^(OR|AND|WITH)$/.test(token))
      throw new Error('Expected SPDX identifier');
    return token;
  }
  function term() {
    if (consume('(')) {
      const result = alternative();
      if (!consume(')')) throw new Error('Unclosed expression');
      return result;
    }
    let token = identifier();
    if (consume('WITH')) token += ' WITH ' + identifier();
    return allowed.has(token) ? token : null;
  }
  function conjunction() {
    let result = term();
    while (consume('AND')) {
      const other = term();
      result = result && other ? result + ' AND ' + other : null;
    }
    return result;
  }
  function alternative() {
    let result = conjunction();
    while (consume('OR')) {
      const other = conjunction();
      result ??= other;
    }
    return result;
  }
  try {
    const choice = alternative();
    return cursor === tokens.length ? choice : null;
  } catch {
    return null;
  }
}
