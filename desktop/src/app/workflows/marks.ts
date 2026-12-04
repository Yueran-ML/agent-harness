import type { ContentBlock } from '../../protocol';

/**
 * The keyword and the directives of a task in what the user writes, found as the service finds
 * them: `KEYWORD`, `TOKENS` and `MONEY` of `src/columbina/workflows/directives.py`, ported
 * character for character. Their boundaries are ASCII on purpose, so that "用ultracode做" and
 * "花+500k做" are found, as they are by the service.
 *
 * Python's `re` reads text in three ways that JavaScript does not, and which are written out here
 * so that both find the same:
 * - `re.IGNORECASE` folds K (U+212A, the Kelvin sign) to k and ſ (U+017F, the long s) to s, as the
 *   flags `iu` do, and it lets İ (U+0130) and ı (U+0131) stand in `[A-Za-z]`, which they are added for.
 * - `\d` is any decimal digit of Unicode: `\p{Nd}`.
 * - `\s` is the white space of `str.isspace`: it holds U+001C to U+001F and U+0085, and not
 *   U+FEFF, which the `\s` of JavaScript holds.
 */
const WORD = 'A-Za-z0-9_\\u0130\\u0131';
const SPACE = '[\\t\\n\\v\\f\\r\\x1c-\\x20\\x85\\xa0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000]';
const NUMBER = '(\\p{Nd}+(?:\\.\\p{Nd}+)?)';
// _BEFORE and _AFTER of directives.py.
const BEFORE = `(?<![${WORD}.+])`;
const AFTER = `(?![${WORD}])`;
// KEYWORD = re.compile(r"(?<![A-Za-z0-9_])ultracode(?![A-Za-z0-9_])", re.IGNORECASE)
const KEYWORD = new RegExp(`(?<![${WORD}])ultracode${AFTER}`, 'giu');
// TOKENS = _BEFORE + r"\+(\d+(?:\.\d+)?)\s?(?:(千万|百万|千|万|亿|k|m)(?:\s?tokens?)?|tokens?)" + _AFTER
const TOKENS = new RegExp(`${BEFORE}\\+${NUMBER}${SPACE}?(?:(千万|百万|千|万|亿|k|m)(?:${SPACE}?tokens?)?|tokens?)${AFTER}`, 'giu');
// MONEY = _BEFORE + r"\+(?:(US\$|\$|¥|￥|€)\s?(\d+(?:\.\d+)?)|(\d+(?:\.\d+)?)\s?(美元|元|usd|cny|rmb|eur))" + _AFTER
const MONEY = new RegExp(`${BEFORE}\\+(?:(US\\$|\\$|¥|￥|€)${SPACE}?${NUMBER}|${NUMBER}${SPACE}?(美元|元|usd|cny|rmb|eur))${AFTER}`, 'giu');

/** A word of what is written that the service reads as a choice for its task. */
export interface Mark {
  /** `ultracode`: the keyword, which turns ultracode on for the task. `budget`: a target of tokens or a cap of spending. */
  kind: 'ultracode' | 'budget';
  /** Where it begins, in code units of the text. */
  at: number;
  /** The words as they are written. */
  text: string;
}

/** The keyword and the directives in a text, in the order in which they stand in it. */
export function marksOf(text: string): Mark[] {
  const found = (pattern: RegExp, kind: Mark['kind']): Mark[] =>
    [...text.matchAll(pattern)].map(match => ({ kind, at: match.index, text: match[0] }));
  return [...found(KEYWORD, 'ultracode'), ...found(TOKENS, 'budget'), ...found(MONEY, 'budget')]
    .sort((one, other) => one.at - other.at);
}

/** The text of a message as the service reads it for its directives: its blocks of text, a line apart. */
export function taskText(content: readonly ContentBlock[]): string {
  return content.filter(block => block.type === 'text').map(block => block.text ?? '').join('\n');
}
