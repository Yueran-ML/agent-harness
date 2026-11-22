// @vitest-environment jsdom
/**
 * The strips that scroll across and draw only what can be seen (`strip.tsx`): the thumbnail
 * timeline of the Color page, its strip of photos, and the filmstrip of the Photo page; and the
 * grid of the LightBox, which draws the rows that can be seen. A strip of
 * a thousand holds a window of them and the current one; spaces stand for the rest, so that what
 * is drawn lies where it would lie; the current one is drawn and scrolled to wherever it is, a key
 * reaches a photo outside the window, and what is chosen is shown as such when it comes into view.
 *
 * The DOM of the tests lays nothing out: a strip is taken to be 320 px wide (`UNMEASURED`), so its
 * window is 640 px, five or six items of 120 px. The bound of what is drawn (`MOST_DRAWN`) is from
 * reading.
 */
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { newPhoto, type ClipTrack, type Media, type Photo } from '../src/studio/engine';
import type { ColorClip } from '../src/studio/color/clips';
import { PHOTO_STRIP, PhotoStrip } from '../src/studio/color/PhotoStrip';
import { THUMB_STRIP, ThumbnailTimeline } from '../src/studio/color/ThumbnailTimeline';
import { FILMSTRIP, Filmstrip } from '../src/studio/photo/Filmstrip';
import { NO_FILTER } from '../src/studio/photo/library';
import { gridShape, LIGHTBOX_GRID, LightBox } from '../src/studio/photo/LightBox';
import { PhotoThumbnails } from '../src/studio/photo/PhotoPicture';
import { stripPieces, type StripPiece } from '../src/studio/strip';
import { likeABrowser } from './mounted';
import { clip, media as film } from './timeline-fixture';

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });

/** At most what a strip draws of a thousand: the items of its window of 640 px, one more for a part, and the current one. From reading. */
const MOST_DRAWN = 8;
const THOUSAND = 1000;

/** The width that the pieces of a strip take with the gaps between them, of items `pitch - gap` wide. */
const widthOf = (pieces: readonly StripPiece[], pitch: number, gap: number) =>
  pieces.reduce((sum, piece) => sum + (piece.kind === 'space' ? piece.width : pitch - gap), 0) + gap * (pieces.length - 1);

describe('the pieces of a strip', () => {
  it('are the items of the window and the one kept, in order, with a space for each run of the others', () => {
    expect(stripPieces(100, { from: 10, to: 14 }, [50], 120, 8)).toEqual([
      { kind: 'space', width: 10 * 120 - 8, key: 'space-0' },
      { kind: 'item', at: 10 }, { kind: 'item', at: 11 }, { kind: 'item', at: 12 }, { kind: 'item', at: 13 },
      { kind: 'space', width: 36 * 120 - 8, key: 'space-14' },
      { kind: 'item', at: 50 },
      { kind: 'space', width: 49 * 120 - 8, key: 'space-51' },
    ]);
    // An item kept that is in the window is drawn once; a strip whose window holds it all has no space.
    expect(stripPieces(3, { from: 0, to: 3 }, [1, 7, -1], 120, 8)).toEqual([{ kind: 'item', at: 0 }, { kind: 'item', at: 1 }, { kind: 'item', at: 2 }]);
    expect(stripPieces(0, { from: 0, to: 0 }, [], 120, 8)).toEqual([]);
  });

  it('take as much room as all the items with their gaps, wherever the window is and whatever is kept', () => {
    for (const [from, to, kept] of [[0, 6, []], [10, 16, [3]], [994, 1000, [0]], [500, 506, [500, 999]]] as [number, number, number[]][]) {
      const pieces = stripPieces(THOUSAND, { from, to }, kept, 120, 8);
      expect(widthOf(pieces, 120, 8)).toBe(THOUSAND * 120 - 8);
      expect(pieces.filter(piece => piece.kind === 'item').length).toBeLessThanOrEqual(to - from + kept.length);
    }
  });
});

/** A thousand clips of a video track as the Color page lists them, numbered from 1. */
function colorClips(): ColorClip[] {
  const clips = Array.from({ length: THOUSAND }, (_, at) => clip(`c${at}`, at * 100, 100));
  const track: ClipTrack = { id: 'v1', kind: 'video', name: 'V1', enabled: true, locked: false, clips, transitions: [] };
  return clips.map((each, at) => ({ clip: each, number: at + 1, track, trackNumber: 1 }));
}
const mediaOf: ReadonlyMap<string, Media> = new Map([[film.id, film]]);
const drawnIn = (test: string, attribute: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${test}"] [${attribute}]`)];

describe('the thumbnail timeline of the Color page', () => {
  const mount = (current: string | null, selected: ReadonlySet<string> = new Set()) => {
    const onPick = vi.fn();
    const props = { clips: colorClips(), media: mediaOf, rate: { num: 25, den: 1 }, cache: null, selected, onPick, pictures: {}, onPicture: vi.fn(), hint: '' };
    const view = render(<ThumbnailTimeline {...props} current={current} />);
    return { ...view, props, onPick, list: screen.getByRole('listbox') };
  };

  it('holds of a thousand clips only a window of thumbnails and the current one, each where it would lie', () => {
    const { list } = mount('c900');
    const drawn = drawnIn('thumbnails', 'data-clip');
    expect(drawn.length).toBeGreaterThan(0);
    expect(drawn.length).toBeLessThanOrEqual(MOST_DRAWN);
    // The current one is drawn, has the keyboard, and was scrolled to: the window is around it.
    const current = list.querySelector<HTMLElement>('[data-clip="c900"]')!;
    expect([current.tabIndex, current.getAttribute('aria-current')]).toEqual([0, 'true']);
    const right = THUMB_STRIP.pad + 901 * (THUMB_STRIP.item + THUMB_STRIP.gap) - THUMB_STRIP.gap;
    expect(list.scrollLeft).toBe(right - 320);
    expect(drawn.map(each => each.dataset.clip)).toContain('c899');
    // Spaces stand for the rest, read by nothing.
    const spaces = [...list.children].filter(each => each.hasAttribute('data-strip-space'));
    expect(spaces.length).toBeGreaterThan(0);
    for (const space of spaces) expect([space.getAttribute('role'), space.getAttribute('aria-hidden')]).toEqual(['presentation', 'true']);
    expect(screen.getAllByRole('option').length).toBe(drawn.length);
  });

  it('draws the thumbnails that a scroll comes to, chosen as they are, and goes on drawing the current one', () => {
    const { list, onPick } = mount('c0', new Set(['c500', 'c501']));
    expect(drawnIn('thumbnails', 'data-clip').map(each => each.dataset.clip)).not.toContain('c500');
    list.scrollLeft = 500 * 120;
    fireEvent.scroll(list);
    const drawn = drawnIn('thumbnails', 'data-clip');
    expect(drawn.length).toBeLessThanOrEqual(MOST_DRAWN);
    expect(drawn.map(each => each.dataset.clip)).toEqual(expect.arrayContaining(['c0', 'c500', 'c501']));
    expect(list.querySelector('[data-clip="c500"]')!.getAttribute('aria-selected')).toBe('true');
    // A click on one that came into view chooses it, as on any.
    const frame = list.querySelector('[data-clip="c502"] .color-thumb-frame')!;
    fireEvent.pointerDown(frame, { button: 0, clientX: 10, pointerId: 1 });
    fireEvent.pointerUp(frame, { clientX: 10, pointerId: 1 });
    expect(onPick).toHaveBeenLastCalledWith('c502', { ctrl: false, shift: false });
  });

  it('scrolls to the current clip as the playhead goes to one outside the window, and draws it', () => {
    const { list, rerender, props } = mount('c0');
    rerender(<ThumbnailTimeline {...props} current="c999" />);
    expect(list.querySelector('[data-clip="c999"]')!.getAttribute('aria-current')).toBe('true');
    expect(list.scrollLeft).toBe(THUMB_STRIP.pad + THOUSAND * (THUMB_STRIP.item + THUMB_STRIP.gap) - THUMB_STRIP.gap - 320);
    expect(list.querySelector('[data-clip="c0"]')).toBeNull();
  });
});

/** A thousand photos, each of a still of its own. */
const photos: Photo[] = Array.from({ length: THOUSAND }, (_, at) => ({ ...newPhoto(`m${at}`), id: `p${at}` }));
const stills: ReadonlyMap<string, Media> = new Map(photos.map(photo => [photo.media, { ...film, id: photo.media, name: `${photo.id}.jpg` }]));
/** Pictures that are asked for and never come: what is drawn is what is counted. */
const pictures = () => new PhotoThumbnails({ call: vi.fn(() => new Promise<never>(() => {})) } as Pick<EngineBridge, 'call'>, 100, () => new Promise<string>(() => {}));

describe('the filmstrip of the Photo page', () => {
  const mount = (current: string | null) => {
    const props = { photos, media: stills, thumbnails: pictures(), chosen: new Set<string>(), session: 1, dragged: (photo: string) => [photo], onPick: vi.fn(), onOpen: vi.fn() };
    const view = render(<Filmstrip {...props} current={current} />);
    return { ...view, props, list: screen.getByRole('listbox') };
  };

  it('holds of a thousand photos only a window and the current one, and scrolls to the current one wherever it goes', () => {
    const { list, rerender, props } = mount('p0');
    expect(drawnIn('filmstrip', 'data-photo').length).toBeGreaterThan(0);
    expect(drawnIn('filmstrip', 'data-photo').length).toBeLessThanOrEqual(MOST_DRAWN);
    rerender(<Filmstrip {...props} current="p700" />);
    const shown = drawnIn('filmstrip', 'data-photo').map(each => each.dataset.photo);
    expect(shown).toContain('p700');
    expect(shown).not.toContain('p0');
    expect(shown.length).toBeLessThanOrEqual(MOST_DRAWN);
    expect(list.scrollLeft).toBe(FILMSTRIP.pad + 701 * (FILMSTRIP.item + FILMSTRIP.gap) - FILMSTRIP.gap - 320);
    // The keyboard is given to the current photo by the page: it is there to be given it.
    const card = list.querySelector<HTMLElement>('[data-photo="p700"]')!;
    card.focus();
    expect(document.activeElement).toBe(card);
  });

  it('chooses a photo that a scroll brought into view by a click, as any', () => {
    const { list, props } = mount('p0');
    list.scrollLeft = 300 * 128;
    fireEvent.scroll(list);
    fireEvent.click(list.querySelector('[data-photo="p301"]')!, { shiftKey: true });
    expect(props.onPick).toHaveBeenLastCalledWith('p301', { ctrl: false, shift: true });
  });
});

describe('the strip of photos of the Color page', () => {
  it('holds a window of a thousand, and gives the keyboard to the last photo that End goes to, outside the window', () => {
    const onPick = vi.fn();
    const props = { photos, media: stills, thumbnails: pictures(), chosen: new Set<string>(), session: 1, onPick, hint: '' };
    const { rerender } = render(<PhotoStrip {...props} current="p0" />);
    const list = screen.getByRole('listbox');
    expect(drawnIn('color-photo-strip', 'data-photo').length).toBeLessThanOrEqual(MOST_DRAWN);
    const first = list.querySelector<HTMLElement>('[data-photo="p0"]')!;
    first.focus();
    fireEvent.keyDown(first, { key: 'End' });
    expect(onPick).toHaveBeenLastCalledWith('p999', { ctrl: false, shift: false });
    // The page makes it the current one; the strip draws it, scrolls to it, and gives it the keyboard.
    rerender(<PhotoStrip {...props} current="p999" />);
    const last = list.querySelector<HTMLElement>('[data-photo="p999"]')!;
    expect(document.activeElement).toBe(last);
    expect(list.scrollLeft).toBe(PHOTO_STRIP.pad + THOUSAND * (PHOTO_STRIP.item + PHOTO_STRIP.gap) - PHOTO_STRIP.gap - 320);
    expect(drawnIn('color-photo-strip', 'data-photo').length).toBeLessThanOrEqual(MOST_DRAWN);
  });
});

describe('the LightBox of the Photo page', () => {
  it('lays out as many columns as the width holds of 150 px, and rows as high as a picture of 3:2 in its card', () => {
    // 320 px less the padding is 304: one column; 1000 less it is 984, six of 150 with their gaps.
    const narrow = gridShape(320, 10);
    const wide = gridShape(1000, 10);
    expect([narrow.columns, narrow.rows, wide.columns, wide.rows]).toEqual([1, 10, 6, 2]);
    expect(narrow.rowHeight).toBeCloseTo((304 - 8) * 2 / 3 + 27, 9);
    expect(wide.rowHeight).toBeCloseTo(((984 - 5 * 8) / 6 - 8) * 2 / 3 + 27, 9);
  });

  it('holds of a thousand photos only the rows that can be seen and the row of the current one, and spaces as high as the rest', () => {
    // The DOM of the tests is taken to be 320 px wide and 600 high: one column, and a window of 1200 px, six rows.
    const props = { photos, total: THOUSAND, empty: '', media: stills, thumbnails: pictures(), chosen: new Set(['p500']), session: 1,
      filter: NO_FILTER, onFilter: vi.fn(), dragged: (photo: string) => [photo], onPick: vi.fn(), onOpen: vi.fn() };
    render(<LightBox {...props} current="p900" />);
    const grid = document.querySelector<HTMLElement>('[data-test="lightbox-grid"]')!;
    const drawn = () => [...grid.querySelectorAll<HTMLElement>('[data-photo]')].map(each => each.dataset.photo);
    expect(drawn().length).toBeLessThanOrEqual(MOST_DRAWN);
    expect(drawn()).toEqual(expect.arrayContaining(['p0', 'p900']));
    // Scrolled down to the five hundredth row: the photos there are drawn, the one chosen as chosen, and the current one stays.
    const pitch = gridShape(320, THOUSAND).rowHeight + LIGHTBOX_GRID.gap;
    grid.scrollTop = LIGHTBOX_GRID.pad + 500 * pitch;
    fireEvent.scroll(grid);
    expect(drawn().length).toBeLessThanOrEqual(MOST_DRAWN);
    expect(drawn()).toEqual(expect.arrayContaining(['p500', 'p900']));
    expect(drawn()).not.toContain('p0');
    expect(grid.querySelector('[data-photo="p500"]')!.getAttribute('aria-selected')).toBe('true');
    // The first space stands for the rows above the window, 498 of them, and is read by nothing.
    const space = [...grid.children].find(each => each.hasAttribute('data-strip-space')) as HTMLElement;
    expect(Number.parseFloat(space.style.height)).toBeCloseTo(498 * pitch - LIGHTBOX_GRID.gap, 3);
    expect(space.getAttribute('aria-hidden')).toBe('true');
    // A click on a photo drawn there chooses it, as on any.
    fireEvent.click(grid.querySelector('[data-photo="p501"]')!, { ctrlKey: true });
    expect(props.onPick).toHaveBeenLastCalledWith('p501', { ctrl: true, shift: false });
  });
});
