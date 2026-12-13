/** Let native controls handle normal activation, but ignore repeat and IME confirmation. */
export function ignoreControlActivation(event: KeyboardEvent, composing = false): boolean {
  if (event.key !== 'Enter' && event.key !== ' ') return false;
  if (!(event.repeat || event.isComposing || event.keyCode === 229 || composing)) return false;
  if (!(event.target instanceof Element) || !event.target.closest('button,summary,a[href]')) return false;
  event.preventDefault();
  return true;
}
