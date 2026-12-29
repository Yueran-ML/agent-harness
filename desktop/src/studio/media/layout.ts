/**
 * Where the media pool puts its rows, worked out and never measured: every row of a view is as
 * high as every other, so the place of the ten-thousandth is known without drawing the others, and
 * no row changes its height when its picture comes. Lengths are in pixels at the usual size of
 * type and grow with `scale`, the size of type that the user chose (`--type`).
 */
import { columnsIn, pixelWindow } from '../windowing';
import { COLUMNS } from './columns';

/** The List view: a row, and the heads of the columns above the rows. */
const ROW = 28;
const HEADS = 26;
/** The blank between two columns and at either end of a row (`--s2`). */
const GAP = 8;
/** The Thumbnail view: the least width of a card, what a card has on either side of its picture, and the words under it. */
const CARD_LEAST = 129;
const CARD_EDGE = 10;
const CARD_WORDS = 84;

export interface PoolLayout {
  grid: boolean;
  /** How many media a row holds: one in the List view. */
  columns: number;
  rows: number;
  rowHeight: number;
  /** The height of all the rows. */
  height: number;
  /** What stays above the rows as they scroll: the heads of the columns of the List view. */
  lead: number;
  /** How high the picture of a card is, in the Thumbnail view. */
  thumb: number;
}

export function layoutOf(grid: boolean, count: number, width: number, scale: number): PoolLayout {
  if (!grid) {
    const rowHeight = Math.round(ROW * scale);
    return { grid, columns: 1, rows: count, rowHeight, height: count * rowHeight, lead: Math.round(HEADS * scale), thumb: 0 };
  }
  const columns = columnsIn(width, CARD_LEAST);
  const thumb = Math.max(24, Math.round((width / columns - 2 * CARD_EDGE) * 9 / 16));
  const rowHeight = thumb + Math.round(CARD_WORDS * scale);
  const rows = Math.ceil(count / columns);
  return { grid, columns, rows, rowHeight, height: rows * rowHeight, lead: 0, thumb };
}

/** Where the medium at `place` of the order is drawn among the rows: its top in pixels, its left and its width in hundredths of the width. */
export function placeIn(layout: PoolLayout, place: number): { top: number; left: number; width: number } {
  const width = 100 / layout.columns;
  return { top: Math.floor(place / layout.columns) * layout.rowHeight, left: (place % layout.columns) * width, width };
}

/** How many whole rows a view `height` pixels high shows under what stays above them: one at the least. */
export function rowsSeen(layout: PoolLayout, height: number): number {
  return Math.max(1, Math.floor((height - layout.lead) / Math.max(1, layout.rowHeight)));
}

/** Keep the column headers and clip name mounted. Window the other cells along both
 * axes for a scrolling bin. Keep the interactive category menu anchored when scrolling. */
export function columnsInView(page: number, width: number, scale: number, windowed: boolean) {
  const { from, to } = pixelWindow(page, width);
  let left = GAP + Math.round(COLUMNS[0].width * scale) + GAP;
  return COLUMNS.slice(1).flatMap((column, at) => {
    const start = left;
    left += Math.round(column.width * scale) + GAP;
    return !windowed || column.id === 'sound' || (left > from && start < to)
      ? [{ column, gridColumn: at + 2 }] : [];
  });
}

/** The columns of the List view as the style sheet lays them out, and how wide they are together: narrower than that, the list scrolls sideways. */
export function tableOf(scale: number): { template: string; width: number } {
  const widths = COLUMNS.map(column => Math.round(column.width * scale));
  return {
    template: widths.map((width, at) => (at === 0 ? `minmax(${width}px, 1fr)` : `${width}px`)).join(' '),
    width: widths.reduce((sum, width) => sum + width, 0) + GAP * (widths.length + 1),
  };
}
