/**
 * The numbers of a list that draws only what can be seen (`src/studio/windowing.ts`): which pixels
 * are drawn, which items lie in them, and where a key takes the keyboard.
 */
import { describe, expect, it } from 'vitest';
import { columnsIn, itemsAmong, itemsIn, landing, pageOf, pixelWindow } from '../src/studio/windowing';

describe('the window of a list that draws only what is seen', () => {
  it('is two views long and begins a half view before the half view that the scroll is in', () => {
    expect(pixelWindow(pageOf(0, 600), 600)).toEqual({ from: 0, to: 900 });
    expect(pixelWindow(pageOf(300, 600), 600)).toEqual({ from: 0, to: 1200 });
    expect(pixelWindow(pageOf(900, 600), 600)).toEqual({ from: 600, to: 1800 });
    expect(pixelWindow(pageOf(140_000, 600), 600)).toEqual({ from: 139_500, to: 140_700 });
  });

  it('stays the same while the scroll stays within a half view, and moves by half a view', () => {
    expect(pixelWindow(pageOf(600, 600), 600)).toEqual(pixelWindow(pageOf(899, 600), 600));
    expect(pixelWindow(pageOf(900, 600), 600).from - pixelWindow(pageOf(899, 600), 600).from).toBe(300);
  });

  it('covers the view wherever the scroll is, of a view of any length', () => {
    for (const extent of [1, 37, 599, 600, 601, 1080]) {
      for (let offset = 0; offset < 5000; offset += 37) {
        const { from, to } = pixelWindow(pageOf(offset, extent), extent);
        expect(from).toBeLessThanOrEqual(offset);
        expect(to).toBeGreaterThanOrEqual(offset + extent);
        expect(to - from).toBeLessThanOrEqual(2 * extent + 2);
      }
    }
  });

  it('takes a scroll before the start for the start', () => {
    expect(pageOf(-40, 600)).toBe(0);
  });
});

describe('the items in a stretch of pixels', () => {
  it('are those that the stretch touches, of items of one length', () => {
    expect(itemsIn({ from: 0, to: 900 }, 28, 5000)).toEqual({ from: 0, to: 33 });
    expect(itemsIn({ from: 600, to: 1800 }, 28, 5000)).toEqual({ from: 21, to: 65 });
    expect(itemsIn({ from: 56, to: 84 }, 28, 5000)).toEqual({ from: 2, to: 3 });
  });

  it('end with the last item', () => {
    expect(itemsIn({ from: 0, to: 900 }, 28, 10)).toEqual({ from: 0, to: 10 });
  });

  it('are the last ones where the stretch begins beyond them, so that a list that grew shorter still draws something', () => {
    expect(itemsIn({ from: 28_000, to: 29_204 }, 28, 10)).toEqual({ from: 0, to: 10 });
    expect(itemsIn({ from: 28_000, to: 29_204 }, 28, 500)).toEqual({ from: 457, to: 500 });
  });

  it('are none of no items, and none of items without a length', () => {
    expect(itemsIn({ from: 0, to: 900 }, 28, 0)).toEqual({ from: 0, to: 0 });
    expect(itemsIn({ from: 0, to: 900 }, 0, 10)).toEqual({ from: 0, to: 0 });
  });

  it('begin at the first one for a stretch that begins before the list', () => {
    expect(itemsIn({ from: -26, to: 874 }, 28, 5000)).toEqual({ from: 0, to: 32 });
  });

  it('are found among items of different lengths by where each begins', () => {
    const starts = [0, 40, 100, 130];
    expect(itemsAmong({ from: 50, to: 120 }, starts, 200)).toEqual({ from: 1, to: 3 });
    expect(itemsAmong({ from: 0, to: 40 }, starts, 200)).toEqual({ from: 0, to: 1 });
    expect(itemsAmong({ from: 0, to: 1000 }, starts, 200)).toEqual({ from: 0, to: 4 });
    expect(itemsAmong({ from: 199, to: 260 }, starts, 200)).toEqual({ from: 3, to: 4 });
    expect(itemsAmong({ from: 200, to: 300 }, starts, 200)).toEqual({ from: 4, to: 4 });
    expect(itemsAmong({ from: 0, to: 100 }, [], 0)).toEqual({ from: 0, to: 0 });
  });
});

describe('the columns of a width', () => {
  it('are as many as fit at their least width, and one at the least', () => {
    expect(columnsIn(320, 129)).toBe(2);
    expect(columnsIn(520, 129)).toBe(4);
    expect(columnsIn(100, 129)).toBe(1);
    expect(columnsIn(0, 129)).toBe(1);
  });
});

describe('where a key takes the keyboard', () => {
  it('is the next or the one before in a list, and never beyond its ends', () => {
    expect(landing('ArrowDown', 0, 3, 1, 10)).toBe(1);
    expect(landing('ArrowUp', 0, 3, 1, 10)).toBe(0);
    expect(landing('ArrowDown', 2, 3, 1, 10)).toBe(2);
    expect(landing('ArrowRight', 1, 3, 1, 10)).toBe(2);
    expect(landing('ArrowLeft', 1, 3, 1, 10)).toBe(0);
  });

  it('is a row away with the arrows up and down among columns, and the last where the row beneath is short', () => {
    expect(landing('ArrowDown', 1, 10, 4, 3)).toBe(5);
    expect(landing('ArrowUp', 5, 10, 4, 3)).toBe(1);
    expect(landing('ArrowDown', 7, 10, 4, 3)).toBe(9);
    expect(landing('ArrowRight', 9, 10, 4, 3)).toBe(9);
  });

  it('is the first with Home, the last with End, and a view away with Page Up and Page Down', () => {
    expect(landing('Home', 4000, 5000, 1, 20)).toBe(0);
    expect(landing('End', 0, 5000, 1, 20)).toBe(4999);
    expect(landing('PageDown', 0, 5000, 1, 20)).toBe(20);
    expect(landing('PageUp', 30, 5000, 1, 20)).toBe(10);
    expect(landing('PageDown', 1, 5000, 4, 3)).toBe(13);
    expect(landing('PageUp', 5, 5000, 4, 3)).toBe(0);
  });

  it('is nowhere for any other key, and where there is nothing', () => {
    expect(landing('a', 0, 3, 1, 10)).toBeNull();
    expect(landing('Enter', 0, 3, 1, 10)).toBeNull();
    expect(landing('ArrowDown', 0, 0, 1, 10)).toBeNull();
  });
});
