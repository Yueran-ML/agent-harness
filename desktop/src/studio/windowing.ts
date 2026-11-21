/**
 * What a list that draws only what can be seen works out, wherever it scrolls: which stretch of its
 * length is drawn, which of its items lie in that stretch, and where a key takes the one that has
 * the keyboard. Numbers alone: `useWindowed` reads them of an element that scrolls.
 *
 * The window is the one that the timeline scrolls by (`timeline/geometry.ts`, `scrollWindow`): two
 * views long, beginning a half view before the half view that the scroll is in. It moves by half a
 * view at a time, so that a scroll within that half draws nothing again, and it always covers the
 * view with a half view to spare on either side.
 */

/** A stretch of a length, from `from` up to and not with `to`: of pixels, or of the places of items. */
export interface Stretch { from: number; to: number }

const stepOf = (extent: number): number => Math.max(1, Math.round(extent / 2));

/** Which half view a scroll of `offset` pixels is in, of a view `extent` pixels long. */
export function pageOf(offset: number, extent: number): number {
  return Math.floor(Math.max(0, offset) / stepOf(extent));
}

/** The pixels that are drawn while the scroll is in half view `page` of a view `extent` pixels long. */
export function pixelWindow(page: number, extent: number): Stretch {
  const step = stepOf(extent);
  return { from: Math.max(0, (page - 1) * step), to: (page + 3) * step };
}

/**
 * Which of `count` items, each `size` pixels long and laid end to end, lie in a stretch of pixels.
 * A stretch that begins beyond the last item (the list grew shorter under a scroll that has not yet
 * followed it) gives the last items, as many as it is long, so that something is always drawn.
 */
export function itemsIn(stretch: Stretch, size: number, count: number): Stretch {
  if (count <= 0 || !(size > 0)) return { from: 0, to: 0 };
  let from = Math.max(0, Math.floor(stretch.from / size));
  let to = Math.max(from, Math.ceil(stretch.to / size));
  if (from >= count) {
    from = Math.max(0, count - (to - from));
    to = count;
  }
  return { from, to: Math.min(count, to) };
}

/**
 * As `itemsIn`, of items whose lengths differ (the tracks of a timeline): `starts[i]` is where item
 * `i` begins, ascending, and `end` where the last one ends.
 */
export function itemsAmong(stretch: Stretch, starts: readonly number[], end: number): Stretch {
  const count = starts.length;
  if (count === 0 || stretch.to <= stretch.from) return { from: 0, to: 0 };
  const endOf = (at: number) => (at + 1 < count ? starts[at + 1] : end);
  // The first item that ends after the stretch begins.
  let low = 0;
  let high = count;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (endOf(mid) <= stretch.from) low = mid + 1;
    else high = mid;
  }
  const from = low;
  // The first item that begins at or after where the stretch ends.
  high = count;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (starts[mid] < stretch.to) low = mid + 1;
    else high = mid;
  }
  return { from, to: low };
}

/** How many columns of at least `least` pixels a width holds: one at the least. */
export function columnsIn(width: number, least: number): number {
  return Math.max(1, Math.floor(width / Math.max(1, least)));
}

/**
 * Where a key takes the keyboard from item `at` of `count` items laid out in rows of `columns`
 * (one, for a list), a view showing `pageRows` whole rows: the arrows go by one item or by one row,
 * Home and End to the first and the last, Page Up and Page Down by a view. Null for any other key,
 * and where there is no item.
 */
export function landing(key: string, at: number, count: number, columns: number, pageRows: number): number | null {
  if (count <= 0) return null;
  const last = count - 1;
  const within = (to: number) => Math.max(0, Math.min(last, to));
  const page = Math.max(1, pageRows) * columns;
  switch (key) {
    case 'ArrowLeft': return within(at - 1);
    case 'ArrowRight': return within(at + 1);
    case 'ArrowUp': return within(at - columns);
    case 'ArrowDown': return within(at + columns);
    case 'PageUp': return within(at - page);
    case 'PageDown': return within(at + page);
    case 'Home': return 0;
    case 'End': return last;
    default: return null;
  }
}
