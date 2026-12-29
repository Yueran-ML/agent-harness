// @vitest-environment jsdom
/**
 * The media pool of a large project: a bin of 5000 media, and one of 20 000, of which only the rows
 * in and near the view are drawn; what is chosen among them, drawn or not, and what a drag, Delete
 * and the menu take of it; the keys; the search, its scopes and its filters; and the pictures, asked
 * for the rows that are drawn alone. The DOM of the tests lays nothing out: the list is taken to be
 * 320 by 600 pixels there (`UNMEASURED`), a row of the List view 28 pixels high under 26 of heads.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useState } from 'react';
import { Words } from '../src/app/locale';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import type { Messages } from '../src/messages/en';
import { MediaPool } from '../src/studio/MediaPool';
import { applyOp, type Bin, type EngineAnswer, type EngineEvent, type Media, type Op, type Project } from '../src/studio/engine';
import { kindOf } from '../src/studio/media/columns';
import { MEDIA_DRAG } from '../src/studio/media/drag';
import { largeBin } from '../src/studio/media/largeBin';
import { SEARCH_DELAY_MS } from '../src/studio/media/search';
import { likeABrowser } from './mounted';
import { expectRendererRequest } from './rendererRequests';

const ROW = 28;
const HEADS = 26;
const VIEW = 600;
/** The furthest that a list of `count` rows scrolls. */
const end = (count: number) => HEADS + count * ROW - VIEW;

function pool(items: Media[], bins: Bin[] = [], given: { grid?: boolean; words?: Messages } = {}) {
  const call = vi.fn<(...args: any[]) => Promise<EngineAnswer>>();
  // The pictures asked for and not yet answered: each is answered when the test says so.
  const pictures: (() => void)[] = [];
  const listeners = new Set<(event: EngineEvent) => void>();
  const onEvent = (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; };
  function Harness() {
    const [project, setProject] = useState<Project>({ schema: 6, groups: [], next_id: 100_000, media: items, bins, timelines: [] });
    call.mockImplementation(async (method, params) => {
      if (method === 'transaction.apply') {
        const done: Op[] = params.ops;
        setProject(old => done.reduce(applyOp, old));
        return { ok: true, result: { revision: 1, next_id: 100_000, done, names: {}, clamped: [] } };
      }
      if (method === 'media.refresh') return { ok: true, result: { revision: 1, refreshed: [], failed: [] } };
      if (method === 'media.thumbnail') return new Promise<EngineAnswer>((resolve) => { pictures.push(() => resolve({ ok: true, result: { width: 160, height: 90, png: 'aGVsbG8=' } })); });
      // Whatever else the pool asks (the waveforms of a file, the LUTs of a menu) there is none of here, as in studio-media.test.tsx.
      throw new Error(method);
    });
    const drawn = <MediaPool media={project.media} bins={project.bins} timelines={project.timelines} proxies={{}} loaded={null}
      bridge={{ call, onEvent }} session={1} onImport={() => {}} onLoad={() => {}} onMakeAgain={() => {}} initialGrid={given.grid} />;
    return given.words ? <Words.Provider value={given.words}>{drawn}</Words.Provider> : drawn;
  }
  render(<Harness />);
  return { call, pictures, tell: (event: EngineEvent) => act(() => { for (const listener of listeners) listener(event); }) };
}

const rows = () => [...document.querySelectorAll<HTMLElement>('[data-test="pool-item"]')];
const drawn = () => rows().map(each => each.dataset.media);
const row = (id: string) => document.querySelector<HTMLElement>(`[data-test="pool-item"][data-media="${id}"]`)!;
const chosen = () => rows().filter(each => each.getAttribute('aria-selected') === 'true').map(each => each.dataset.media);
const bin = (id: string) => document.querySelector<HTMLElement>(`[data-bin="${id}"]`)!;
const list = () => document.querySelector<HTMLElement>('[data-test="pool-list"]')!;
const scroller = () => document.querySelector<HTMLElement>('[data-test="pool-scroll"]')!;
const scrollTo = (top: number) => { scroller().scrollTop = top; fireEvent.scroll(scroller()); };
const said = (name: string) => document.querySelector(`[data-test="${name}"]`)?.textContent ?? null;
const settle = () => act(async () => { for (let at = 0; at < 5; at += 1) await Promise.resolve(); });
const opsOf = (call: ReturnType<typeof pool>['call']): Op[] => call.mock.calls.filter(([method]) => method === 'transaction.apply').at(-1)![1].ops;

const identity = { size: 1, modified_us: 0, digest: '0'.repeat(64) };
/** A film of the tests, named as the test says, `seconds` long. */
const film = (id: string, name: string, seconds = 10): Media => ({
  id, name, bin: null, mark_in: null, mark_out: null, path: `C:/media/${id}.mov`, identity,
  facts: { duration: { ticks: seconds * 25, scale: 25 }, video: { width: 1920, height: 1080, rate: { num: 25, den: 1 }, codec: 'prores', bits: 10, rotation: 0 }, audio: null },
});
const few = () => [film('m1', 'Harbour', 40), film('m2', 'Street', 10), film('m3', 'Harbour night', 30), film('m4', 'Theme', 20)];

// The search: its button, its field, and typing into it with the moment that the pool waits before it searches.
const openSearch = (name = 'Search') => fireEvent.click(screen.getByRole('button', { name }));
const field = () => document.querySelector<HTMLInputElement>('[data-test="pool-search-field"]')!;
const type = (text: string) => {
  fireEvent.change(field(), { target: { value: text } });
  act(() => { vi.advanceTimersByTime(SEARCH_DELAY_MS); });
};

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

describe('the rows of a large bin', () => {
  it('keeps a shared icon for each media type when a search replaces the visible rows', () => {
    vi.useFakeTimers();
    const media = largeBin({ count: 5000 });
    pool(media);
    const defs = scroller().querySelector('defs')!;
    const check = () => {
      expect(rows().length).toBeGreaterThan(0);
      for (const item of rows()) {
        const source = media.find(each => each.id === item.dataset.media)!;
        const kind = source.facts.video?.still ? 'still' : source.facts.video ? 'video' : 'audio';
        const href = item.querySelector('.pool-cell-name > svg > use')!.getAttribute('href')!;
        expect(href.endsWith(`-${kind}`)).toBe(true);
        expect(defs.contains(document.getElementById(href.slice(1)))).toBe(true);
      }
    };
    check();
    openSearch();
    type(media[3000].name);
    expect(row(media[3000].id)).not.toBeNull();
    check();
  });

  it.each([5000, 20_000])('are drawn only in and near the view, of a bin of %i media, as a list and as cards', (count) => {
    pool(largeBin({ count }));
    expect(rows().length).toBeGreaterThan(0);
    expect(rows().length).toBeLessThanOrEqual(50);
    // The list is as high as all its rows, drawn or not: the bar of the scroll tells how many there are.
    expect(list().style.height).toBe(`${count * ROW}px`);
    fireEvent.click(screen.getByRole('button', { name: 'Thumbnail view' }));
    expect(rows().length).toBeGreaterThan(0);
    expect(rows().length).toBeLessThanOrEqual(50);
    expect(drawn()[0]).toBe('m1');
  });

  it('are those that a scroll brings into view, each at the place that its number gives it, wherever the scroll is', () => {
    pool(largeBin({ count: 20_000 }));
    expect(drawn().slice(0, 3)).toEqual(['m1', 'm2', 'm3']);
    for (const first of [3000, 9000, 15_000]) {
      scrollTo(first * ROW);
      expect(rows().length).toBeLessThanOrEqual(50);
      expect(row(`m${first + 1}`).style.top).toBe(`${first * ROW}px`);
      expect(row(`m${first + 1}`).style.height).toBe(`${ROW}px`);
      expect(row(`m${first + 20}`)).not.toBeNull();
      expect(row(`m${first - 1000}`)).toBeNull();
    }
    scrollTo(end(20_000));
    expect(row('m20000').style.top).toBe(`${19_999 * ROW}px`);
    expect(rows().length).toBeLessThanOrEqual(50);
  });

  it('keeps the category control anchored as metadata columns scroll into view', () => {
    pool(largeBin({ count: 5000 }));
    const category = row('m1').querySelector('[data-column="sound"]')!;
    const last = () => row('m1').querySelector('[data-column="file"]');
    expect(category).not.toBeNull();
    expect(last()).toBeNull();
    const scroll = scroller();
    scroll.scrollLeft = Number.parseInt(scroll.style.getPropertyValue('--pool-table'), 10) - VIEW / 2;
    fireEvent.scroll(scroll);
    expect(last()).not.toBeNull();
    expect(row('m1').querySelector('[data-column="sound"]')).toBe(category);
    scroll.scrollLeft = 0;
    fireEvent.scroll(scroll);
    expect(last()).toBeNull();
    expect(row('m1').querySelector('[data-column="duration"]')).not.toBeNull();
  });

  it('tell where each stands among all, for a reader that sees only those drawn', () => {
    pool(largeBin({ count: 5000 }));
    scrollTo(3000 * ROW);
    expect(row('m3001').getAttribute('aria-posinset')).toBe('3001');
    expect(row('m3001').getAttribute('aria-setsize')).toBe('5000');
  });

  it('are drawn at the end of a list that grew shorter under a scroll that has not followed it', async () => {
    const { call } = pool(largeBin({ count: 5000 }));
    fireEvent.click(row('m2'));
    scrollTo(end(5000));
    fireEvent.click(row('m5000'), { shiftKey: true });
    expect(said('pool-selected')).toBe('4999 selected');
    fireEvent.keyDown(row('m5000'), { key: 'Delete' });
    await settle();
    // Everything chosen was removed as one transaction, the rows that were not drawn with the others.
    expect(opsOf(call)).toHaveLength(4999);
    expect(opsOf(call)[0]).toEqual({ op: 'remove_media', id: 'm2' });
    expect(opsOf(call)[4998]).toEqual({ op: 'remove_media', id: 'm5000' });
    expect(drawn()).toEqual(['m1']);
  });
});

describe('the keyboard in a large bin', () => {
  it('stays on its row while the row is scrolled away, and goes on from it', () => {
    pool(largeBin({ count: 5000 }));
    fireEvent.click(row('m3'));
    row('m3').focus();
    scrollTo(3000 * ROW);
    // The row is far from the view, and is kept for the keyboard.
    expect(row('m3001')).not.toBeNull();
    expect(document.activeElement).toBe(row('m3'));
    expect(row('m3').tabIndex).toBe(0);
    expect(rows().filter(each => each.tabIndex === 0)).toHaveLength(1);
    fireEvent.keyDown(row('m3'), { key: 'ArrowDown' });
    // The list comes back to the row that the key went to.
    expect(document.activeElement).toBe(row('m4'));
    expect(chosen()).toEqual(['m4']);
    expect(scroller().scrollTop).toBe(3 * ROW);
    expect(drawn().slice(0, 5)).toEqual(['m1', 'm2', 'm3', 'm4', 'm5']);
    expect(row('m3001')).toBeNull();
  });

  it('goes to the last with End, to the first with Home and by a view with Page Down, drawing the rows there', () => {
    pool(largeBin({ count: 5000 }));
    fireEvent.click(row('m1'));
    row('m1').focus();
    fireEvent.keyDown(row('m1'), { key: 'End' });
    expect(document.activeElement).toBe(row('m5000'));
    expect(scroller().scrollTop).toBe(end(5000));
    expect(rows().length).toBeLessThanOrEqual(50);
    fireEvent.keyDown(row('m5000'), { key: 'Home' });
    expect(document.activeElement).toBe(row('m1'));
    expect(scroller().scrollTop).toBe(0);
    // A view of 600 pixels shows twenty whole rows under the heads.
    fireEvent.keyDown(row('m1'), { key: 'PageDown' });
    expect(document.activeElement).toBe(row('m21'));
    expect(chosen()).toEqual(['m21']);
    fireEvent.keyDown(row('m21'), { key: 'PageDown', shiftKey: true });
    expect(document.activeElement).toBe(row('m41'));
    expect(said('pool-selected')).toBe('21 selected');
    fireEvent.keyDown(row('m41'), { key: 'ArrowUp', shiftKey: true });
    expect(said('pool-selected')).toBe('20 selected');
  });

  it('goes by rows of cards in the Thumbnail view, as many to a row as the width holds', () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(520);
    pool(largeBin({ count: 5000 }), [], { grid: true });
    // Four cards of at least 129 pixels to a row of 520: each a quarter wide, 62 pixels of picture over 84 of words.
    expect([row('m6').style.left, row('m6').style.width, row('m6').style.top, row('m6').style.height]).toEqual(['25%', '25%', '146px', '146px']);
    fireEvent.click(row('m1'));
    row('m1').focus();
    fireEvent.keyDown(row('m1'), { key: 'ArrowDown' });
    expect(document.activeElement).toBe(row('m5'));
    fireEvent.keyDown(row('m5'), { key: 'ArrowRight' });
    expect(document.activeElement).toBe(row('m6'));
    fireEvent.keyDown(row('m6'), { key: 'ArrowUp', shiftKey: true });
    expect(chosen()).toEqual(['m2', 'm3', 'm4', 'm5', 'm6']);
    fireEvent.keyDown(row('m2'), { key: 'End' });
    expect(document.activeElement).toBe(row('m5000'));
    expect(rows().length).toBeLessThanOrEqual(50);
  });
});

describe('what is chosen in a large bin', () => {
  it('is a range of twenty thousand at a Shift-click, less one at a Ctrl-click, one at a click and all again with Ctrl+A', () => {
    pool(largeBin({ count: 20_000 }));
    fireEvent.click(row('m1'));
    expect(said('pool-selected')).toBe('1 selected');
    scrollTo(end(20_000));
    fireEvent.click(row('m20000'), { shiftKey: true });
    expect(said('pool-selected')).toBe('20000 selected');
    expect(rows().every(each => each.getAttribute('aria-selected') === 'true')).toBe(true);
    fireEvent.click(row('m19990'), { ctrlKey: true });
    expect(said('pool-selected')).toBe('19999 selected');
    expect(row('m19990').getAttribute('aria-selected')).toBe('false');
    expect(row('m19991').getAttribute('aria-selected')).toBe('true');
    fireEvent.click(row('m19990'), { metaKey: true });
    expect(said('pool-selected')).toBe('20000 selected');
    fireEvent.click(row('m19995'));
    expect(said('pool-selected')).toBe('1 selected');
    expect(chosen()).toEqual(['m19995']);
    fireEvent.keyDown(row('m19995'), { key: 'a', ctrlKey: true });
    expect(said('pool-selected')).toBe('20000 selected');
    // The range of Shift is taken from the last one chosen without it, up the list as well.
    fireEvent.click(row('m19995'));
    fireEvent.click(row('m19985'), { shiftKey: true });
    expect(said('pool-selected')).toBe('11 selected');
    fireEvent.click(row('m19980'), { ctrlKey: true, shiftKey: true });
    expect(said('pool-selected')).toBe('16 selected');
  });

  it('is dragged whole, the rows that are not drawn with the others, and moved into a bin as one transaction', async () => {
    const { call } = pool(largeBin({ count: 5000 }), [{ id: 'b1', name: 'Selects', parent: null }]);
    fireEvent.keyDown(row('m1'), { key: 'a', ctrlKey: true });
    expect(said('pool-selected')).toBe('5000 selected');
    const values = new Map<string, string>();
    const dataTransfer = { setData: (key: string, value: string) => values.set(key, value), getData: (key: string) => values.get(key) ?? '', types: [MEDIA_DRAG], effectAllowed: '', dropEffect: '' };
    fireEvent.dragStart(row('m2'), { dataTransfer });
    const dragged: { session: number; media: string[] } = JSON.parse(values.get(MEDIA_DRAG)!);
    expect(dragged.session).toBe(1);
    expect(dragged.media).toHaveLength(5000);
    expect([dragged.media[0], dragged.media[1], dragged.media[4999]]).toEqual(['m1', 'm2', 'm5000']);
    fireEvent.drop(bin('b1'), { dataTransfer });
    await settle();
    expect(opsOf(call)).toHaveLength(5000);
    expect(opsOf(call)[4999]).toEqual({ op: 'set_media', id: 'm5000', bin: 'b1' });
    expect(rows()).toHaveLength(0);
    expect(said('pool-none')).toBe('This bin is empty.');
    fireEvent.click(bin('b1'));
    expect(list().style.height).toBe(`${5000 * ROW}px`);
  });

  it('is left for the one row that is dragged where that row is not chosen', () => {
    pool(largeBin({ count: 5000 }));
    fireEvent.click(row('m1'));
    fireEvent.click(row('m2'), { ctrlKey: true });
    const values = new Map<string, string>();
    fireEvent.dragStart(row('m7'), { dataTransfer: { setData: (key: string, value: string) => values.set(key, value), effectAllowed: '' } });
    expect(JSON.parse(values.get(MEDIA_DRAG)!)).toEqual({ session: 1, media: ['m7'] });
    expect(chosen()).toEqual(['m7']);
  });

  it('is what the menu acts on, the rows that are not drawn with the others', async () => {
    const { call } = pool(largeBin({ count: 5000 }));
    fireEvent.keyDown(row('m1'), { key: 'a', ctrlKey: true });
    fireEvent.contextMenu(row('m3'), { clientX: 40, clientY: 40 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Refresh Media Info' }));
    await settle();
    const asked: string[] = call.mock.calls.find(([method]) => method === 'media.refresh')![1].ids;
    expect(asked).toHaveLength(5000);
    expect([asked[0], asked[4999]]).toEqual(['m1', 'm5000']);
  });

  it('tells in the pane beneath of the one that has the keyboard, drawn or not', () => {
    pool(largeBin({ count: 5000 }));
    fireEvent.click(row('m3'));
    const name = row('m3').querySelector('[data-test="pool-name"]')!.textContent!;
    scrollTo(3000 * ROW);
    fireEvent.click(row('m3010'), { ctrlKey: true });
    fireEvent.click(row('m3010'), { ctrlKey: true });
    // The one taken away again has the keyboard and is not chosen: the pane tells of the first of those chosen.
    expect(said('pool-selected')).toBe('1 selected');
    expect(screen.getByRole('region', { name: 'Media details' }).querySelector('h3')!.textContent).toBe(name);
  });
});

describe('what is chosen, through a search and a sort', () => {
  it('stays chosen where a search hides it, is counted and removed only where it is shown, and comes back with it', async () => {
    vi.useFakeTimers();
    const { call } = pool(few());
    fireEvent.click(row('m1'));
    fireEvent.click(row('m2'), { ctrlKey: true });
    fireEvent.click(row('m3'), { ctrlKey: true });
    expect(said('pool-selected')).toBe('3 selected');
    openSearch();
    type('harbour');
    expect(drawn()).toEqual(['m1', 'm3']);
    expect(said('pool-selected')).toBe('2 selected');
    fireEvent.click(document.querySelector('[data-test="pool-search-clear"]')!);
    expect(drawn()).toEqual(['m1', 'm2', 'm3', 'm4']);
    expect(said('pool-selected')).toBe('3 selected');
    type('harbour');
    fireEvent.keyDown(row('m3'), { key: 'Delete' });
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(opsOf(call)).toEqual([{ op: 'remove_media', id: 'm1' }, { op: 'remove_media', id: 'm3' }]);
    fireEvent.keyDown(field(), { key: 'Escape' });
    expect(drawn()).toEqual(['m2', 'm4']);
    expect(chosen()).toEqual(['m2']);
  });

  it('takes a range of Shift over what a search shows, and not over what it hides', () => {
    vi.useFakeTimers();
    pool(few());
    openSearch();
    type('harbour');
    fireEvent.click(row('m1'));
    fireEvent.click(row('m3'), { shiftKey: true });
    expect(said('pool-selected')).toBe('2 selected');
    fireEvent.keyDown(field(), { key: 'Escape' });
    expect(chosen()).toEqual(['m1', 'm3']);
  });

  it('is the same media in another order, and the next range of Shift goes by the order shown', () => {
    pool(few());
    fireEvent.click(row('m1'));
    fireEvent.click(row('m4'), { ctrlKey: true });
    const head = (column: string) => document.querySelector<HTMLElement>(`[data-test="pool-columns"] [data-column="${column}"]`)!;
    fireEvent.click(head('name'));
    // By name: Harbour, Harbour night, Street, Theme.
    expect(drawn()).toEqual(['m1', 'm3', 'm2', 'm4']);
    expect(chosen()).toEqual(['m1', 'm4']);
    expect(head('name').getAttribute('aria-pressed')).toBe('true');
    expect(head('name').title).toBe('Clip Name · Ascending');
    fireEvent.click(head('name'));
    expect(drawn()).toEqual(['m4', 'm2', 'm3', 'm1']);
    expect(chosen()).toEqual(['m4', 'm1']);
    expect(head('name').title).toBe('Clip Name · Descending');
    // By how long each lasts: Street 10 s, Theme 20 s, Harbour night 30 s, Harbour 40 s.
    fireEvent.click(head('duration'));
    expect(drawn()).toEqual(['m2', 'm4', 'm3', 'm1']);
    expect(head('name').getAttribute('aria-pressed')).toBe('false');
    fireEvent.click(row('m2'));
    fireEvent.click(row('m3'), { shiftKey: true });
    expect(chosen()).toEqual(['m2', 'm4', 'm3']);
  });

  it('is sorted from the search as from the heads of the columns, and back into the order of the project', () => {
    pool(few());
    openSearch();
    const by = screen.getByLabelText('Sort by', { selector: 'select' });
    fireEvent.change(by, { target: { value: 'duration' } });
    expect(drawn()).toEqual(['m2', 'm4', 'm3', 'm1']);
    fireEvent.click(document.querySelector('[data-test="pool-sort-way"]')!);
    expect(drawn()).toEqual(['m1', 'm3', 'm4', 'm2']);
    fireEvent.change(by, { target: { value: '' } });
    expect(drawn()).toEqual(['m1', 'm2', 'm3', 'm4']);
  });
});

describe('the search of the media pool', () => {
  it('opens under the magnifying glass with the keyboard in its field, and Escape leaves it and gives the keyboard back', () => {
    pool(few());
    expect(screen.queryByRole('search')).toBeNull();
    openSearch();
    expect(screen.getByRole('search')).not.toBeNull();
    expect(document.activeElement).toBe(field());
    expect(screen.getByRole('button', { name: 'Search' }).getAttribute('aria-pressed')).toBe('true');
    fireEvent.keyDown(field(), { key: 'Escape' });
    expect(screen.queryByRole('search')).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Search' }));
  });

  it('shows, a moment after a letter is typed, only the media that match, and says how many of how many', () => {
    vi.useFakeTimers();
    const media = largeBin({ count: 5000 });
    const interviews = media.filter(each => each.name.includes('インタビュー'));
    expect(interviews.length).toBeGreaterThan(20);
    pool(media);
    openSearch();
    expect(said('pool-matches')).toBeNull();
    fireEvent.change(field(), { target: { value: 'インタビュー' } });
    // The typing has not rested yet: the bin is shown as it was.
    expect(list().style.height).toBe(`${5000 * ROW}px`);
    act(() => { vi.advanceTimersByTime(SEARCH_DELAY_MS); });
    expect(said('pool-matches')).toBe(`${interviews.length} / 5000`);
    expect(list().style.height).toBe(`${interviews.length * ROW}px`);
    expect(drawn()).toEqual(interviews.slice(0, drawn().length).map(each => each.id));
    expect(rows().length).toBeLessThanOrEqual(50);
    // Typed in the narrow kana, and in capitals where there are any, it finds the same.
    type('ｲﾝﾀﾋﾞｭｰ');
    expect(said('pool-matches')).toBe(`${interviews.length} / 5000`);
    const sound = media.filter(each => each.name.startsWith('SND_'));
    type('snd_');
    expect(said('pool-matches')).toBe(`${sound.length} / 5000`);
  });

  it('wants every term typed, and says so where nothing matches', () => {
    vi.useFakeTimers();
    pool(few());
    openSearch();
    type('harbour night');
    expect(drawn()).toEqual(['m3']);
    expect(said('pool-matches')).toBe('1 / 4');
    type('night street');
    expect(drawn()).toEqual([]);
    expect(said('pool-matches')).toBe('0 / 4');
    expect(said('pool-none')).toBe('No media matches the search');
  });

  it('shows the bin again at once when its field is emptied by the cross, the keyboard staying in the field', () => {
    vi.useFakeTimers();
    pool(few());
    openSearch();
    type('theme');
    expect(drawn()).toEqual(['m4']);
    fireEvent.click(document.querySelector('[data-test="pool-search-clear"]')!);
    expect(field().value).toBe('');
    expect(drawn()).toEqual(['m1', 'm2', 'm3', 'm4']);
    expect(said('pool-matches')).toBeNull();
    expect(document.activeElement).toBe(field());
    expect(document.querySelector('[data-test="pool-search-clear"]')).toBeNull();
  });

  it('begins the list at its top for what it finds', () => {
    vi.useFakeTimers();
    pool(largeBin({ count: 5000 }));
    scrollTo(3000 * ROW);
    openSearch();
    type('snd_');
    expect(scroller().scrollTop).toBe(0);
    expect(rows().length).toBeGreaterThan(0);
  });

  it('looks in the bin that is open, or in all bins where it is set to, and shows the open bin when nothing is typed', () => {
    vi.useFakeTimers();
    const master = largeBin({ count: 2500, seed: 1 });
    const inner = largeBin({ count: 2500, seed: 2, bin: 'b1', first: 2501 });
    const sound = (media: Media[]) => media.filter(each => kindOf(each) === 'audio').length;
    pool([...master, ...inner], [{ id: 'b1', name: 'Day 2', parent: null }]);
    openSearch();
    type('snd_');
    expect(said('pool-matches')).toBe(`${sound(master)} / 2500`);
    fireEvent.change(screen.getByLabelText('Search in'), { target: { value: 'all' } });
    expect(said('pool-matches')).toBe(`${sound(master) + sound(inner)} / 5000`);
    fireEvent.click(bin('b1'));
    expect(said('pool-matches')).toBe(`${sound(master) + sound(inner)} / 5000`);
    fireEvent.change(screen.getByLabelText('Search in'), { target: { value: 'bin' } });
    expect(said('pool-matches')).toBe(`${sound(inner)} / 2500`);
    // With nothing typed, all bins or not, the open bin is shown.
    fireEvent.change(screen.getByLabelText('Search in'), { target: { value: 'all' } });
    type('');
    expect(said('pool-matches')).toBeNull();
    expect(list().style.height).toBe(`${2500 * ROW}px`);
    expect(drawn()[0]).toBe('m2501');
  });

  it('shows one kind of media alone, with the number of them, and looks in one column where it is set to', () => {
    vi.useFakeTimers();
    const media = largeBin({ count: 5000 });
    const count = (kind: string) => media.filter(each => kindOf(each) === kind).length;
    pool(media);
    openSearch();
    for (const kind of ['video', 'audio', 'still']) {
      fireEvent.change(screen.getByLabelText('Media type'), { target: { value: kind } });
      expect(said('pool-matches')).toBe(`${count(kind)} / 5000`);
    }
    fireEvent.change(screen.getByLabelText('Media type'), { target: { value: 'all' } });
    expect(said('pool-matches')).toBeNull();
    // A reel is in the name of the clips of its camera and in the names of their files: in the column of the reel alone it is the reel.
    const reel = media.find(each => each.facts.reel !== undefined)!.facts.reel!;
    const ofReel = media.filter(each => each.facts.reel === reel).length;
    fireEvent.change(screen.getByLabelText('Filter by'), { target: { value: 'reel' } });
    type(reel.toLowerCase());
    expect(said('pool-matches')).toBe(`${ofReel} / 5000`);
    fireEvent.change(screen.getByLabelText('Filter by'), { target: { value: 'codec' } });
    expect(said('pool-matches')).toBe('0 / 5000');
  });

  it('leaves the search with every kind, the open bin and all the columns, and keeps the order', () => {
    vi.useFakeTimers();
    pool(few());
    openSearch();
    fireEvent.change(screen.getByLabelText('Sort by', { selector: 'select' }), { target: { value: 'name' } });
    fireEvent.change(screen.getByLabelText('Media type'), { target: { value: 'audio' } });
    expect(drawn()).toEqual([]);
    fireEvent.click(screen.getByRole('button', { name: 'Search' }));
    expect(screen.queryByRole('search')).toBeNull();
    expect(drawn()).toEqual(['m1', 'm3', 'm2', 'm4']);
    openSearch();
    expect((screen.getByLabelText('Media type') as HTMLSelectElement).value).toBe('all');
    expect((screen.getByLabelText('Sort by', { selector: 'select' }) as HTMLSelectElement).value).toBe('name');
  });

  it.each([
    ['Chinese', zhCN, '搜索', '搜索素材', '所有素材箱', '视频'],
    ['Japanese', ja, '検索', 'メディアを検索', 'すべてのビン', 'ビデオ'],
  ] as const)('is said in %s, and finds the kind of media by its word there', (_name, words, search, label, allBins, video) => {
    vi.useFakeTimers();
    const media = largeBin({ count: 500 });
    pool(media, [], { words });
    openSearch(search);
    expect(field().getAttribute('aria-label')).toBe(label);
    expect([...document.querySelectorAll('[data-test="pool-search"] option')].map(option => option.textContent)).toContain(allBins);
    type(video);
    expect(said('pool-matches')).toBe(`${media.filter(each => kindOf(each) === 'video').length} / 500`);
  });
});

describe('the pictures of a large bin', () => {
  it('are asked for the cards that are drawn alone, four at a time, and not for those that a scroll took away before their turn', async () => {
    const { call, pictures } = pool(largeBin({ count: 5000 }), [], { grid: true });
    const asked = (): string[] => call.mock.calls.filter(([method]) => method === 'media.thumbnail').map(([, params]) => params.media);
    const first = asked();
    expect(first.length).toBeGreaterThan(0);
    expect(first.length).toBeLessThanOrEqual(4);
    expect(first.every(id => drawn().includes(id))).toBe(true);
    const left = drawn().filter(id => id !== 'm1' && !first.includes(id!));
    // The cards scroll away: those whose pictures were not yet asked for are never asked for.
    scrollTo(163 * 1000);
    expect(asked().length).toBeLessThanOrEqual(4);
    await act(async () => { for (const answer of pictures.splice(0)) answer(); for (let at = 0; at < 10; at += 1) await Promise.resolve(); });
    const next = asked().slice(first.length);
    expect(next.some(id => left.includes(id))).toBe(false);
    expect(next.length).toBeGreaterThan(0);
    expect(next.length).toBeLessThanOrEqual(4);
    expect(next.every(id => drawn().includes(id))).toBe(true);
    expect(next.some(id => first.includes(id))).toBe(false);
  });

  it('do not change the height of a card when they come', async () => {
    const { pictures } = pool(largeBin({ count: 5000 }), [], { grid: true });
    const heights = () => rows().map(each => each.style.height);
    const before = heights();
    expect(new Set(before).size).toBe(1);
    await act(async () => { for (const answer of pictures.splice(0)) answer(); for (let at = 0; at < 10; at += 1) await Promise.resolve(); });
    expect(document.querySelectorAll('[data-test="pool-item"] img').length).toBeGreaterThan(0);
    expect(heights().slice(0, before.length)).toEqual(before);
    expect(list().style.height).toBe(`${2500 * 163}px`);
  });
});

describe.each([
  { label: 'make-multicam', rpc: 'multicam.create', start: 'multicam-create', kind: 'multicam', cancel: 'multicam-sync-cancel' },
  { label: 'auto-sync-audio', rpc: 'media.auto_sync_audio', start: 'auto-sync-run', kind: 'auto-sync', cancel: 'auto-sync-cancel' },
])('syncing from the media pool ($rpc)', ({ label, rpc, start, kind, cancel }) => {
  const button = (name: string) => document.querySelector<HTMLButtonElement>('[data-test="' + name + '"]')!;
  const open = () => {
    const state = pool(few());
    fireEvent.keyDown(row('m1'), { key: 'a', ctrlKey: true });
    fireEvent.contextMenu(row('m1'), { clientX: 20, clientY: 20 });
    fireEvent.click(button('menu-' + label));
    return state;
  };
  it('reports unsynced sources by name and reason', async () => {
    const { call } = open();
    if (kind === 'multicam') fireEvent.click(screen.getByRole('checkbox', { name: 'Match camera' }));
    call.mockResolvedValueOnce({ ok: true, result: { synced: [], unsynced: [{ media: 'm2', reason: 'no_timecode' }] } });
    fireEvent.click(button(start));
    await settle();
    const params = call.mock.calls.find(([method]) => method === rpc)![1];
    expectRendererRequest(rpc, params);
    expect(params).toMatchObject({ media: expect.arrayContaining(['m1', 'm2', 'm3', 'm4']),
      ...(kind === 'multicam' ? { sync: 'timecode', angle_names: 'sequential', name: 'Multicam 1', bin: null } : { by: 'timecode', audio: 'append' }) });
    expect(button(kind + '-unsynced').textContent).toContain('Street');
    expect(button(kind + '-unsynced').textContent).toContain('No timecode');
    fireEvent.click(button(kind + '-done'));
    expect(button(kind + '-unsynced')).toBeNull();
  });
  it('leaves the dialog editable after a refusal', async () => {
    const { call } = open();
    call.mockResolvedValueOnce({ ok: false, error: { code: -32001, message: 'Unreadable recording', data: null } });
    fireEvent.click(button(start));
    await settle();
    expect(button(kind + '-refused').textContent).toContain('Unreadable recording');
    expect(button(start).disabled).toBe(false);
  });
  it('keeps the action disabled until the engine acknowledges cancellation', async () => {
    const { call, tell } = open();
    fireEvent.change(button(kind === 'multicam' ? 'multicam-sync' : 'auto-sync-by'), { target: { value: kind === 'multicam' ? 'sound' : 'waveform' } });
    call.mockResolvedValueOnce({ ok: true, result: { job: 'job-7' } });
    fireEvent.click(button(start));
    await settle();
    expect(button(start).disabled).toBe(true);
    call.mockResolvedValueOnce({ ok: true, result: {} });
    fireEvent.click(button(cancel));
    expect(call).toHaveBeenCalledWith('sync.cancel', { job: 'job-7' }, { expectedSession: 1 });
    expect(button(start).disabled).toBe(true);
    tell({ kind: 'notification', session: 1, method: 'sync.analysis', params: { job: 'job-7', state: 'cancelled' } });
    await settle();
    expect(button(start).disabled).toBe(false);
    expect(button(cancel)).toBeNull();
  });
});
