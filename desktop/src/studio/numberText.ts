/** NFKC accepts full-width digits and signs from IMEs. Only remove this control's own suffix. */
export function readFieldNumber(input: string, unit?: string): number | null {
  let text = input.normalize('NFKC').trim().replace('−', '-').replace(/[,。、]/g, '.');
  const suffix = unit?.normalize('NFKC').trim();
  if (suffix && text.toLowerCase().endsWith(suffix.toLowerCase())) text = text.slice(0, -suffix.length).trim();
  if (!text) return null;
  const number = Number(text);
  return Number.isFinite(number) ? number : null;
}

export function stepAtCursor(text: string, cursor: number, chosenAll: boolean, digits: number): number {
  const least = 10 ** -digits;
  if (chosenAll) return least;
  const point = text.indexOf('.') < 0 ? text.length : text.indexOf('.');
  // The digit at the left of the cursor; the cursor at the start goes by the first digit.
  let at = Math.max(1, cursor) - 1;
  if (text[at] === '.' ) at -= 1;
  if (at < 0 || !/[0-9]/.test(text[at] ?? '')) return least;
  return at < point ? 10 ** (point - at - 1) : 10 ** -(at - point);
}
