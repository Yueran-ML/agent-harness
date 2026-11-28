/**
 * The search, the filter by kind and the sorting of the media pool, as pure work on the media of
 * the project (Reference Manual 20, pp. 396, 401–402).
 *
 * The index. What is searched of a medium, and what it is sorted by, is worked out once for the
 * object that the copy of the project holds for it and kept beside that object. The copy changes a
 * project by replacing only what an operation touched (`applyOp` in `engine.ts`): a medium that no
 * operation touched is the same object in every version of the project, so its words are never
 * worked out twice, and one that an operation changed is another object, whose words are worked out
 * when they are next asked for. The index thus follows the operations that the page receives
 * without hearing of them, and holds nothing of media that the project has no more (it is weak).
 * A keystroke then looks through words that are ready: one `includes` for each medium and term.
 */
import type { Media } from '../engine';
import { COLUMNS, columnOf, kindOf, type ColumnId, type MediaKind, type Said } from './columns';

/** How long the pool waits after a keystroke before it searches, in milliseconds: typing on does not search for each letter. */
export const SEARCH_DELAY_MS = 60;

/** Where a search looks: in the bin that is open, or in every bin of the project. */
export type SearchScope = 'bin' | 'all';
export type SearchField = ColumnId | 'all';

/** What the pool is sorted by; null is the order of the project. */
export interface Sort { by: ColumnId; descending: boolean }

/**
 * Words as they are compared: letters of either case alike, the wide and narrow forms of a letter,
 * a digit or a kana alike (NFKC), and the `×` of a size as the `x` that is typed for it.
 */
export function fold(text: string): string {
  return text.normalize('NFKC').toLowerCase().replace(/×/g, 'x');
}

/** The terms of what is typed: parted at blanks, each to be found. */
export function termsOf(text: string): string[] {
  return fold(text).split(/\s+/).filter(Boolean);
}

/**
 * Words as they are sorted: folded, and every number in them written as long as any other, so that
 * `clip 2` comes before `clip 10` as it is read.
 */
export function naturalKey(text: string): string {
  return fold(text).replace(/\d+/g, digits => digits.padStart(12, '0'));
}

export class MediaIndex {
  private readonly texts = new Map<SearchField, WeakMap<Media, string>>();
  private readonly keys = new Map<ColumnId, WeakMap<Media, number | string>>();

  constructor(private readonly said: Said) {}

  /** What a search of `field` looks in, of `media`: the cell of that column, or of all of them a line each. */
  text(media: Media, field: SearchField): string {
    let kept = this.texts.get(field);
    if (!kept) { kept = new WeakMap(); this.texts.set(field, kept); }
    let text = kept.get(media);
    if (text === undefined) {
      text = fold(field === 'all' ? COLUMNS.map(column => column.cell(media, this.said)).join('\n') : columnOf(field).cell(media, this.said));
      kept.set(media, text);
    }
    return text;
  }

  /** What `media` is sorted by in column `by`. */
  key(media: Media, by: ColumnId): number | string {
    let kept = this.keys.get(by);
    if (!kept) { kept = new WeakMap(); this.keys.set(by, kept); }
    let key = kept.get(media);
    if (key === undefined) {
      const given = columnOf(by).key(media, this.said);
      key = typeof given === 'string' ? naturalKey(given) : given;
      kept.set(media, key);
    }
    return key;
  }
}

export interface Asked {
  /** The terms typed (`termsOf`): media has every one of them, each anywhere in what is searched. */
  terms: readonly string[];
  field: SearchField;
  kind: MediaKind | 'all';
}

/** Whether anything is asked: with nothing typed and every kind shown, the media are shown as they are. */
export const asks = (asked: Asked): boolean => asked.terms.length > 0 || asked.kind !== 'all';

/** Those of `media` that are of the kind asked for and have every term, in their order: the same list where nothing is asked. */
export function found(index: MediaIndex, media: readonly Media[], asked: Asked): readonly Media[] {
  if (!asks(asked)) return media;
  const { terms, field, kind } = asked;
  return media.filter((each) => {
    if (kind !== 'all' && kindOf(each) !== kind) return false;
    if (terms.length === 0) return true;
    const text = index.text(each, field);
    for (const term of terms) if (!text.includes(term)) return false;
    return true;
  });
}

/**
 * `media` sorted by a column, ascending or descending; media that are alike in it keep the order
 * that they came in, either way. The same list where there is nothing to sort by.
 */
export function sortedBy(index: MediaIndex, media: readonly Media[], sort: Sort | null): readonly Media[] {
  if (sort === null || media.length < 2) return media;
  // A column is sorted by numbers or by words, never by both: the keys are compared as what the first is.
  const keys = media.map(each => index.key(each, sort.by));
  const places = media.map((_, place) => place);
  const turn = sort.descending ? -1 : 1;
  if (typeof keys[0] === 'number') {
    const numbers = keys as number[];
    places.sort((one, other) => (numbers[one] === numbers[other] ? one - other : (numbers[one] < numbers[other] ? -1 : 1) * turn));
  } else {
    const words = keys as string[];
    places.sort((one, other) => (words[one] === words[other] ? one - other : (words[one] < words[other] ? -1 : 1) * turn));
  }
  return places.map(place => media[place]);
}
