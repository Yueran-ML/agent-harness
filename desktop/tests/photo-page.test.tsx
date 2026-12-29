// @vitest-environment jsdom
/**
 * The Photo page (P5 of the photo plan, the Photo page of DaVinci Resolve 21): its place among the pages; the album tree, its
 * nesting and the operations that make, rename, delete and move albums; the stills that go into an album and the photos that
 * are imported; the filmstrip and how photos are chosen; the LightBox and its filters; the viewer, which shows the still of the
 * media and asks the engine for nothing of a viewer; the tabs of the inspector and what File tells and sets; the keys; and the
 * words of the page in the three languages. And, apart from the page, what it works out (`photo/library.ts`). Of the photo tiers:
 * the layers beside the albums, the tool bar and options beside the view, a tool bound by its key and the keys that the page yields
 * to it, the pixels that the engine cannot read, and the jobs beneath the viewer.
 */
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { HOVER_MS } from '../src/studio/photo/PresetsPanel';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { keyOf } from '../src/app/keys';
import { Words } from '../src/app/locale';
import type { EngineBridge } from '../src/bridge';
import { en, type Messages } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import {
  applyOp, newLook, newPhoto, ProjectCopy, type EngineAnswer, type EngineEvent, type Media, type MediaMetadata, type Op,
  type Photo, type PhotoAlbum, type PhotoImported, type Project,
} from '../src/studio/engine';
import { MediaPool } from '../src/studio/MediaPool';
import {
  addKeywordsOps, addStillsOps, albumDrop, albumMove, albumRows, apertureText, cameraText, clockOf, clockOfExif, dropIntoAlbum, exposureText,
  fileSize, focalText, keywordsOf, lookKey, mediaUse, moveWithin, NO_FILTER, OFFSETS, offsetText, parsedKeywords, passes, photoKey, photoSize,
  pictureOf, placeOf, placeText, removeKeywordOps, settingOps, takenText, timeOf, timeText, toggledLabel,
} from '../src/studio/photo/library';
import { Studio, studioPages } from '../src/studio/Studio';
import { createMockEngine } from '../src/mock';
import type { AiModels } from '../src/studio/photoEngine';
import { likeABrowser } from './mounted';

let frames: FrameRequestCallback[];
// Enough turns of the queue of promises for an answer of the engine, a copy fetched again, and a picture drawn or its fallback.
const settle = () => act(async () => { for (let i = 0; i < 40; i++) await Promise.resolve(); });
beforeEach(() => {
  likeABrowser();
  frames = [];
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { frames.push(callback); return frames.length; });
  vi.stubGlobal('cancelAnimationFrame', () => {});
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); delete document.body.dataset.overlay; delete (window as { clavilux?: unknown }).clavilux; });

/** A still of the media pool, `size` bytes (3 MB where not said). */
const still = (id: string, name: string, width = 6000, height = 4000, size = 3 * 1024 * 1024): Media => ({
  id, name, bin: null, mark_in: null, mark_out: null, path: `C:\\photos\\${name}`,
  identity: { size, modified_us: 0, digest: '0'.repeat(64) },
  facts: { duration: { ticks: 1, scale: 25 }, video: { still: true, width, height, rate: { num: 25, den: 1 }, codec: 'mjpeg', bits: 8, rotation: 0 }, audio: null },
});
/** A film, which is no still and so never a photo. */
const film = (id: string): Media => ({
  ...still(id, `${id}.mp4`),
  facts: { duration: { ticks: 250, scale: 25 }, video: { width: 1920, height: 1080, rate: { num: 25, den: 1 }, codec: 'h264', bits: 8, rotation: 0 }, audio: null },
});
const photo = (id: string, media: string, given: Partial<Photo> = {}): Photo => ({ ...newPhoto(media), id, ...given });
/**
 * Four stills and a film; photos of three of the stills, the fourth (m4, night.png) not yet a photo: p1 of three stars, picked and
 * orange, p2 of five, p3 rejected and teal. The albums, in the order of their tree: Trip (p1, p2) holds Day 1 (p1), which holds
 * Evening (p3); Work (p2) is at the top level beside Trip.
 */
const MEDIA = [still('m1', 'beach.jpg'), still('m2', 'dunes.jpg'), still('m3', 'harbour.jpg'), still('m4', 'night.png', 4000, 6000), film('m9')];
const PHOTOS = [photo('p1', 'm1', { rating: 3, flag: 'pick', label: 'orange' }), photo('p2', 'm2', { rating: 5 }), photo('p3', 'm3', { flag: 'reject', label: 'teal' })];
const ALBUMS: PhotoAlbum[] = [
  { id: 'l5', name: 'Trip', photos: ['p1', 'p2'] },
  { id: 'l6', name: 'Day 1', parent: 'l5', photos: ['p1'] },
  { id: 'l7', name: 'Evening', parent: 'l6', photos: ['p3'] },
  { id: 'l8', name: 'Work', photos: ['p2'] },
];
const projectOf = (given: Partial<Project> = {}): Project => ({
  schema: 6, next_id: 20, bins: [], groups: [], timelines: [], media: MEDIA, photos: PHOTOS, albums: ALBUMS, ...given,
});

/** What `media.metadata` answers of a file without EXIF. */
const NO_EXIF: Omit<MediaMetadata, 'id'> = {
  exif: false, orientation: null, taken: null, make: null, model: null, lens: null, iso: null, exposure: null, aperture: null,
  focal_length: null, gps: null,
};

/** What the EXIF of beach.jpg (m1) says: taken at 21:30:05.25 at UTC+08:00 on 2026-11-18, with a place below the sea. */
const BEACH_EXIF: Omit<MediaMetadata, 'id'> = {
  exif: true, orientation: 1, taken: { date: '2026-11-18T21:30:05.25', offset: 480, utc: 1_795_008_605 },
  make: 'Clavilux Optics', model: 'Model One', lens: '35mm F1.4', iso: 400, exposure: [1, 250], aperture: 2.8, focal_length: 35,
  gps: { latitude: 31.24, longitude: 121.471667, altitude: -12.5 },
};

/**
 * An engine that keeps a project, applies the operations of a transaction as the copy does, gives a photo or an album added
 * without an id the next one as the real engine does, takes a transaction back by the project as it was before it, refuses what
 * a test tells it to, and imports the media that a test gives it. It draws the stills as `<media>-<height>`, and says of the
 * EXIF of each file what `metadata` gives it (none where it gives nothing, and that it cannot be read where it says `fail`). It
 * shows a photo on the timeline monitor (`viewer.photo`), uncropped (its canvas then the size of its still, turned) or compared as
 * it is asked, and says it again when it is asked what it shows, with what a test tells it to add (`tells`: a draft, missing LUTs);
 * and draws its thumbnail as `<photo>-v<version>-<height>`, but those that a test says it cannot draw (`drawsNot`), whose picture
 * cannot be read. It binds a tool asked for with the next number (`photo.tool`), and answers the rest of what it is asked of tools
 * and selections with nothing.
 */
function fakeEngine(given: Project, metadata: Readonly<Record<string, Omit<MediaMetadata, 'id'> | 'fail'>> = {}) {
  let project = given;
  let bound = 0;
  let undrawn = new Set<string>();
  let shownNow: Record<string, unknown> | null = null;
  let added: Record<string, unknown> = {};
  const unread = (photo: string) => ({ code: -32002, message: `the picture of ${photo} cannot be read`, data: { reason: 'not_found' } });
  const versionOf = (photo: string) => (project.photos ?? []).find(each => each.id === photo)?.version ?? 0;
  let revision = 0;
  let jobs = 0;
  let refusal: Record<string, unknown> | null = null;
  let importing: Media[] = [];
  const past: Project[] = [];
  const future: Project[] = [];
  const listeners = new Set<(event: EngineEvent) => void>();
  const tell = (method: string, params: unknown) => listeners.forEach(listener => listener({ kind: 'notification', session: 1, method, params }));
  const named = (op: Op): Op => {
    const next = () => { const id = project.next_id; project = { ...project, next_id: id + 1 }; return id; };
    if (op.op === 'add_photos') return { ...op, photos: op.photos.map(placed => (placed.photo.id === '' ? { ...placed, photo: { ...placed.photo, id: `p${next()}` } } : placed)) };
    if (op.op === 'add_album' && op.album.id === '') return { ...op, album: { ...op.album, id: `l${next()}` } };
    return op;
  };
  const state = { timeline: null, frame: null, shown: null, last: null, speed: 1, playing: false, proxies: true, exact: true, sound: 'off', source: null, late: 0 };
  const changed = (done: Op[], base?: number) => {
    revision++;
    tell('project.changed', { revision, ...(base === undefined ? {} : { base }), made_by: 'desktop', by: 'desktop', next_id: project.next_id, done });
  };
  const bridge = {
    open: vi.fn(async () => {
      const opened = { session: 1, project: 'F:/photos/.clavilux/studio', owned: true, pid: 9, revision };
      listeners.forEach(listener => listener({ kind: 'opened', ...opened }));
      return opened;
    }),
    call: vi.fn(async (method: string, params?: Record<string, unknown>) => {
      if (method === 'project.get') return { ok: true, result: { project, revision, next_id: project.next_id } };
      if (method === 'media.thumbnail') return { ok: true, result: { width: 160, height: params?.height, png: `${String(params?.media)}-${String(params?.height)}` } };
      if (method === 'view.viewport' && params?.operation === 'prepare') {
        return { ok: true, result: { monitor: 'timeline', instance: 1, mode: 'fit', buttons: [], geometry: { surface: [960, 540], picture: [6000, 4000] } } };
      }
      if (method === 'viewer.photo') {
        const photo = params?.photo;
        if (photo === undefined) return { ok: true, result: shownNow === null ? { monitor: 'timeline', photo: null } : { ...shownNow, ...added } };
        if (photo === null) { shownNow = null; return { ok: true, result: { monitor: 'timeline', photo: null } }; }
        if (undrawn.has(String(photo))) return { ok: false, error: unread(String(photo)) };
        const shown = (project.photos ?? []).find(each => each.id === photo);
        const look = shown?.versions[shown.version];
        const turned = params?.uncropped === true && (look?.frame.turns ?? 0) % 2 === 1;
        shownNow = {
          monitor: 'timeline', photo, version: versionOf(String(photo)), width: turned ? 4000 : 6000, height: turned ? 6000 : 4000, scale: 1,
          ...(params?.uncropped === true ? { uncropped: true } : {}), ...(params?.compare ? { compare: params.compare } : {}),
        };
        return { ok: true, result: shownNow };
      }
      if (method === 'photo.thumbnail') {
        const height = Number(params?.height ?? 90);
        return { ok: true, result: { thumbnails: (params!.photos as string[]).map(photo => (undrawn.has(photo) ? { photo, error: unread(photo) }
          : { photo, version: versionOf(photo), width: 135, height, png: `${photo}-v${versionOf(photo)}-${height}` })) } };
      }
      if (method === 'media.metadata') {
        const id = String(params?.id);
        const said = metadata[id] ?? NO_EXIF;
        if (said === 'fail') return { ok: false, error: { code: -32002, message: 'a file cannot be read', data: { path: `C:\\photos\\${id}`, reason: 'not_found', message: 'gone' } } };
        return { ok: true, result: { id, ...said } };
      }
      if (method === 'transport.state') return { ok: true, result: params?.monitor === 'timeline' ? { ...state, monitor: 'timeline' } : { ...state, monitor: 'source', media: null } };
      if (method === 'photo.job') return { ok: true, result: { job: `pj${++jobs}` } };
      if (method === 'ai.models') {
        const listed: AiModels = {
          runtime: { available: false, device: null, wanted: 'cpu', loaded: null, cpu: null, gpu: { installed: false, version: null }, memory: { models: 0 } },
          runtimes: [], models: [],
        };
        return { ok: true, result: listed };
      }
      if (method === 'photo.tool') {
        const tool = params?.tool as { kind: string } | null | undefined;
        return { ok: true, result: tool ? { binding: ++bound, kind: tool.kind } : { binding: null, kind: null } };
      }
      if (method === 'transaction.apply') {
        if (refusal) return { ok: false, error: { code: -32001, message: 'refused', data: refusal } };
        const before = project;
        const done = (params!.ops as Op[]).map(named);
        // An edit is worked out by the engine; this one keeps it as it was sent and changes nothing of it.
        for (const op of done) if ('op' in op) project = applyOp(project, op);
        past.push(before);
        future.length = 0;
        changed(done);
        return { ok: true, result: { done, names: {}, revision, next_id: project.next_id, clamped: [] } };
      }
      if (method === 'history.undo' || method === 'history.redo') {
        const [from, to] = method === 'history.undo' ? [past, future] : [future, past];
        const back = from.pop();
        if (back === undefined) return { ok: true, result: { revision, done: null } };
        to.push(project);
        project = { ...back, next_id: Math.max(back.next_id, project.next_id) };
        // Told as a change that the copy cannot apply to its own, so that it fetches the project again.
        changed([], -1);
        return { ok: true, result: { revision, done: [] } };
      }
      return { ok: true, result: {} };
    }),
    importFiles: vi.fn(async () => {
      if (importing.length === 0) return { ok: true, result: null };
      // The engine adds the media of the files and tells of it before it answers.
      const done = importing.map((media): Op => ({ op: 'add_media', media }));
      for (const op of done) project = applyOp(project, op);
      changed(done);
      return { ok: true, result: { revision, added: importing.map(media => media.id), next_id: project.next_id } };
    }),
    viewRect: vi.fn(async () => {}), viewShow: vi.fn(async () => {}), close: vi.fn(async () => {}),
    onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  } as unknown as EngineBridge & { call: ReturnType<typeof vi.fn>; importFiles: ReturnType<typeof vi.fn>; viewShow: ReturnType<typeof vi.fn> };
  return {
    bridge, copy: new ProjectCopy(bridge),
    project: () => project,
    refuse: (data: Record<string, unknown> | null) => { refusal = data; },
    willImport: (media: Media[]) => { importing = media; },
    /** The photos whose pictures cannot be read from now on: neither shown nor drawn small. */
    drawsNot: (photos: string[]) => { undrawn = new Set(photos); },
    /** What the engine adds to what it says it shows, when it is asked: a draft, LUTs that it cannot read. */
    tells: (more: Record<string, unknown>) => { added = more; },
    /** The shell tells the page an event of the engine. */
    event: (event: EngineEvent) => act(() => { listeners.forEach(listener => listener(event)); }),
  };
}

/** The studio on its engine, on the Photo page, in English or in the words given; with what the shell offers besides, where given. */
async function mount(project: Project = projectOf(), words: Messages = en, metadata: Parameters<typeof fakeEngine>[1] = {}, more: Partial<EngineBridge> = {}) {
  const engine = fakeEngine(project, metadata);
  Object.assign(engine.bridge, more);
  const studio = <Studio cwd="F:/photos" engine={{ ...engine, native: true }} language="en" onClose={() => {}} />;
  render(words === en ? studio : <Words.Provider value={words}>{studio}</Words.Provider>);
  await settle();
  const pages = screen.getByRole('tablist', { name: words.label.studio.pages });
  fireEvent.click(within(pages).getByRole('tab', { name: words.label.studio.page.photo }));
  await settle();
  return engine;
}

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const [found, ...more] = marked(name);
  if (!found || more.length > 0) throw new Error(`There is not exactly one "${name}" on the page.`);
  return found;
};
const button = (name: string) => one(name) as HTMLButtonElement;
type Bridge = { call: ReturnType<typeof vi.fn> };
const calls = (bridge: Bridge, method: string) => bridge.call.mock.calls.filter(([each]) => each === method).map(([, params]) => params);
/** How the page asked the timeline monitor to show photos, leaving out its asking what it shows (`{}`). */
const showings = (bridge: Bridge) => calls(bridge, 'viewer.photo').filter(params => params !== undefined && Object.keys(params as object).length > 0);
/** The operations of each transaction sent, in order. */
const applied = (bridge: Bridge) => calls(bridge, 'transaction.apply').map(params => (params as { ops: Op[] }).ops);
const last = (bridge: Bridge) => applied(bridge).at(-1);
const press = (key: string, init: KeyboardEventInit = {}, target: Element = document.body) => act(() => { fireEvent.keyDown(target, { key, ...init }); });
/** The row of an album in the tree, by its name. */
const row = (name: string) => {
  const found = marked('album-row').find(each => each.querySelector('[data-test="album-name"]')?.textContent === name);
  if (!found) throw new Error(`There is no album "${name}" in the tree.`);
  return found;
};
/** The albums of the tree as it shows them: each name and how far down it is. */
const tree = () => marked('album-row').map(each => [each.querySelector('[data-test="album-name"]')!.textContent, each.getAttribute('aria-level')]);
const names = () => tree().map(([name]) => name);
/** The photos of the filmstrip, or of the LightBox, in order. */
const shown = (where: 'filmstrip' | 'lightbox' = 'filmstrip') =>
  marked('photo-thumb').filter(each => each.closest(`[data-test="${where}"]`)).map(each => each.dataset.photo);
const chosen = (where: 'filmstrip' | 'lightbox' = 'filmstrip') =>
  marked('photo-thumb').filter(each => each.closest(`[data-test="${where}"]`) && each.getAttribute('aria-selected') === 'true').map(each => each.dataset.photo);
const card = (id: string, where: 'filmstrip' | 'lightbox' = 'filmstrip') => document.querySelector<HTMLElement>(`[data-test="${where}"] [data-photo="${id}"]`)!;
const stillRow = (media: string) => document.querySelector<HTMLElement>(`[data-test="still"][data-media="${media}"]`)!;
/** What a drag carries, as a page reads it. */
function carrier() {
  const data: Record<string, string> = {};
  return {
    get types() { return Object.keys(data); },
    setData: (type: string, value: string) => { data[type] = value; },
    getData: (type: string) => data[type] ?? '',
    dropEffect: 'none', effectAllowed: 'all',
  };
}
const drag = (from: Element, to: Element) => {
  const dataTransfer = carrier();
  fireEvent.dragStart(from, { dataTransfer });
  fireEvent.dragOver(to, { dataTransfer });
  fireEvent.drop(to, { dataTransfer });
};
/** A key as the page is told of it. */
const key = (given: Partial<ReturnType<typeof keyOf>> & { key: string }) => ({ shift: false, ctrl: false, alt: false, meta: false, repeat: false, composing: false, ...given });

describe('what the Photo page works out', () => {
  it('lays the albums out as a tree, in the order of the model, leaving out what is inside an album that is collapsed', () => {
    // Written out of the order of their tree, those beside one another in their order: Trip before Work.
    const scrambled = [ALBUMS[2], ALBUMS[0], ALBUMS[1], ALBUMS[3]];
    expect(albumRows(scrambled, new Set()).map(each => [each.album.name, each.level, each.children, each.position, each.siblings])).toEqual([
      ['Trip', 1, 1, 1, 2], ['Day 1', 2, 1, 1, 1], ['Evening', 3, 0, 1, 1], ['Work', 1, 0, 2, 2],
    ]);
    expect(albumRows(ALBUMS, new Set(['l6'])).map(each => each.album.name)).toEqual(['Trip', 'Day 1', 'Work']);
    expect(albumRows(ALBUMS, new Set(['l5'])).map(each => each.album.name)).toEqual(['Trip', 'Work']);
  });

  it('moves an album only where it can go', () => {
    expect(albumMove(ALBUMS, 'l5', 'up')).toBeNull();
    expect(albumMove(ALBUMS, 'l5', 'down')).toEqual({ op: 'move_album', id: 'l5', index: 1 });
    expect(albumMove(ALBUMS, 'l8', 'in')).toEqual({ op: 'move_album', id: 'l8', parent: 'l5', index: 1 });
    expect(albumMove(ALBUMS, 'l5', 'out')).toBeNull();
    expect(albumMove(ALBUMS, 'l7', 'out')).toEqual({ op: 'move_album', id: 'l7', parent: 'l5', index: 1 });
    expect(albumMove(ALBUMS, 'l6', 'out')).toEqual({ op: 'move_album', id: 'l6', parent: null, index: 1 });
    // Not into itself or an album inside it, nor to where it is already.
    expect(albumDrop(ALBUMS, 'l5', 'l7')).toBeNull();
    expect(albumDrop(ALBUMS, 'l5', 'l5')).toBeNull();
    expect(albumDrop(ALBUMS, 'l8', null)).toBeNull();
    expect(albumDrop(ALBUMS, 'l8', 'l6')).toEqual({ op: 'move_album', id: 'l8', parent: 'l6', index: 1 });
    expect(albumDrop(ALBUMS, 'l7', null)).toEqual({ op: 'move_album', id: 'l7', parent: null, index: 2 });
    // Sixteen levels at the most, with the albums inside it.
    const deep: PhotoAlbum[] = Array.from({ length: 16 }, (_, at) => ({ id: `d${at}`, name: `D${at}`, ...(at === 0 ? {} : { parent: `d${at - 1}` }), photos: [] }));
    const two: PhotoAlbum[] = [...deep, { id: 'x', name: 'X', photos: [] }, { id: 'y', name: 'Y', parent: 'x', photos: [] }];
    expect(albumDrop(two, 'x', 'd14')).toBeNull();
    expect(albumDrop(two, 'y', 'd14')).toEqual({ op: 'move_album', id: 'y', parent: 'd14', index: 1 });
  });

  it('puts stills into an album: a photo of each that has none, the photo of each that has one, and nothing twice', () => {
    expect(addStillsOps(['m4', 'm1', 'm2'], PHOTOS, ALBUMS, 'l8')).toEqual([
      { op: 'add_photos', photos: [{ photo: newPhoto('m4'), albums: [{ album: 'l8' }] }] },
      { op: 'put_photos', album: 'l8', photos: ['p1'] },
    ]);
    expect(addStillsOps(['m4', 'm4'], PHOTOS, ALBUMS, null)).toEqual([{ op: 'add_photos', photos: [{ photo: newPhoto('m4') }] }]);
    expect(addStillsOps(['m1', 'm2'], PHOTOS, ALBUMS, null)).toEqual([]);
    expect(addStillsOps(['m2'], PHOTOS, ALBUMS, 'l5')).toEqual([]);
    expect(addStillsOps(['m4'], PHOTOS, ALBUMS, 'gone')).toEqual([]);
  });

  it('filters by a rating of at least so many stars, a flag and a label', () => {
    const through = (filter: Partial<typeof NO_FILTER>) => PHOTOS.filter(each => passes(each, { ...NO_FILTER, ...filter })).map(each => each.id);
    expect(through({})).toEqual(['p1', 'p2', 'p3']);
    expect(through({ rating: 3 })).toEqual(['p1', 'p2']);
    expect(through({ flag: 'none' })).toEqual(['p2']);
    expect(through({ label: 'none' })).toEqual(['p2']);
    expect(through({ label: 'teal', flag: 'reject' })).toEqual(['p3']);
  });

  it('sets only what changes, and takes a label off where every photo has it', () => {
    expect(settingOps(PHOTOS, { rating: 5 })).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', rating: 5 }, { id: 'p3', rating: 5 }] }]);
    expect(settingOps([PHOTOS[1]], { rating: 5 })).toEqual([]);
    expect(toggledLabel([PHOTOS[0]], 'orange')).toBeNull();
    expect(toggledLabel(PHOTOS, 'orange')).toBe('orange');
  });

  it('reads the keys of Lightroom, and no key of the timeline or the conversation', () => {
    expect(photoKey(key({ key: '3' }))).toEqual({ kind: 'rating', rating: 3 });
    expect(photoKey(key({ key: '0', code: 'Numpad0' }))).toEqual({ kind: 'rating', rating: 0 });
    // A layout that types a digit with Shift.
    expect(photoKey(key({ key: '2', shift: true, code: 'Digit2' }))).toEqual({ kind: 'rating', rating: 2 });
    expect(photoKey(key({ key: '"', shift: true, code: 'Digit2' }))).toBeNull();
    expect(photoKey(key({ key: '&', code: 'Digit1' }))).toEqual({ kind: 'rating', rating: 1 });
    expect(['6', '7', '8', '9'].map(each => photoKey(key({ key: each })))).toEqual(['orange', 'yellow', 'green', 'blue'].map(label => ({ kind: 'label', label })));
    expect(['p', 'x', 'u'].map(each => photoKey(key({ key: each, code: `Key${each.toUpperCase()}` })))).toEqual(
      ['pick', 'reject', 'none'].map(flag => ({ kind: 'flag', flag })));
    expect(photoKey(key({ key: 'ArrowLeft', shift: true }))).toEqual({ kind: 'step', by: -1, extend: true });
    expect(photoKey(key({ key: 'End' }))).toEqual({ kind: 'end', last: true, extend: false });
    expect(photoKey(key({ key: 'z', ctrl: true, shift: true }))).toEqual({ kind: 'history', method: 'history.redo' });
    expect(photoKey(key({ key: 'y', ctrl: true, code: 'KeyY' }))).toEqual({ kind: 'history', method: 'history.redo' });
    expect(photoKey(key({ key: 'a', ctrl: true }))).toEqual({ kind: 'all' });
    expect(photoKey(key({ key: 'g' }))).toEqual({ kind: 'lightbox' });
    // Ctrl+B, Ctrl+N and Ctrl+K are the window's; a key held down rates once; an input method's key is its own.
    for (const each of ['b', 'n', 'k', 'j']) expect(photoKey(key({ key: each, ctrl: true }))).toBeNull();
    expect(photoKey(key({ key: '4', repeat: true }))).toBeNull();
    expect(photoKey(key({ key: '4', composing: true }))).toBeNull();
    expect(photoKey(key({ key: 'p', alt: true }))).toBeNull();
  });

  it('takes ⌘ for Ctrl on a Mac, which holds it in its place, and leaves ⌘B, ⌘N, ⌘K and the keys of the system to the window', () => {
    (window as { clavilux?: unknown }).clavilux = { platform: 'darwin' };
    expect(photoKey(key({ key: 'z', meta: true, code: 'KeyZ' }))).toEqual({ kind: 'history', method: 'history.undo' });
    expect(photoKey(key({ key: 'z', meta: true, shift: true, code: 'KeyZ' }))).toEqual({ kind: 'history', method: 'history.redo' });
    expect(photoKey(key({ key: 'a', meta: true, code: 'KeyA' }))).toEqual({ kind: 'all' });
    expect(['c', 'v', 's', 'e'].map(each => photoKey(key({ key: each, meta: true, shift: true, code: `Key${each.toUpperCase()}` })))).toEqual(
      ['copySettings', 'pasteSettings', 'syncSettings', 'export'].map(kind => ({ kind })));
    // ⌘Y does not redo on a Mac; ⌘ with a letter of Lightroom's or a digit is no flag and no rating.
    for (const each of ['b', 'n', 'k', 'j', 'y', 'p', 'x', 'h', 'm', 'w', 'q']) expect(photoKey(key({ key: each, meta: true, code: `Key${each.toUpperCase()}` }))).toBeNull();
    expect(photoKey(key({ key: '3', meta: true, code: 'Digit3' }))).toBeNull();
    expect(photoKey(key({ key: 'Backspace', meta: true }))).toBeNull();
    // A tool that takes ⌘A takes it before the page.
    expect(photoKey(key({ key: 'a', meta: true, code: 'KeyA' }), each => each.meta && each.key === 'a')).toBeNull();
  });

  it('takes no key with the Windows key held on Windows, with Ctrl, with Shift or alone, as no tool is asked about it', () => {
    (window as { clavilux?: unknown }).clavilux = { platform: 'win32' };
    const asked = vi.fn(() => false);
    for (const fields of [{ meta: true }, { meta: true, ctrl: true }, { meta: true, shift: true }, { meta: true, ctrl: true, shift: true }]) {
      for (const each of ['z', 'y', 'a', 'c', 'v', 's', 'e', 'p', 'x', 'u', 'g', '3', '0', 'Backspace', 'Delete', 'ArrowLeft']) {
        expect(photoKey(key({ key: each, ...fields }), asked)).toBeNull();
      }
    }
    expect(asked).not.toHaveBeenCalled();
    expect(photoKey(key({ key: 'z', ctrl: true, code: 'KeyZ' }))).toEqual({ kind: 'history', method: 'history.undo' });
    expect(photoKey(key({ key: 'y', ctrl: true, code: 'KeyY' }))).toEqual({ kind: 'history', method: 'history.redo' });
  });

  it('measures a photo as its frame has it, and a file as Windows does', () => {
    expect(photoSize(PHOTOS[0], MEDIA[0])).toEqual({ width: 6000, height: 4000 });
    const turned = { ...PHOTOS[0], versions: [{ ...newLook('Version 1'), frame: { ...newLook('').frame, turns: 1 } }] };
    expect(photoSize(turned, MEDIA[0])).toEqual({ width: 4000, height: 6000 });
    const cropped = { ...PHOTOS[0], versions: [{ ...newLook('Version 1'), frame: { ...newLook('').frame, crop: { x: 10, y: 10, width: 1999.6, height: 1000.4 } } }] };
    expect(photoSize(cropped, MEDIA[0])).toEqual({ width: 2000, height: 1000 });
    expect([512, 2048, 3 * 1024 * 1024, 5 * 1024 ** 3].map(fileSize)).toEqual(['512 B', '2.0 KB', '3.0 MB', '5.0 GB']);
    (window as { clavilux?: unknown }).clavilux = { platform: 'win32' };
    expect([1000, 5_000_000].map(fileSize)).toEqual(['1000 B', '4.8 MB']);
  });

  it('measures a file on a Mac as the Finder does, in units of 1000', () => {
    (window as { clavilux?: unknown }).clavilux = { platform: 'darwin' };
    expect([512, 999, 1000, 2048, 5_000_000, 3 * 1024 * 1024, 5 * 1024 ** 3].map(fileSize))
      .toEqual(['512 B', '999 B', '1.0 KB', '2.0 KB', '5.0 MB', '3.1 MB', '5.4 GB']);
  });
});

describe('the Photo page among the pages', () => {
  it('lies after Color in the bar of pages, with an icon, on Windows and macOS only, and is mounted only while it is shown', async () => {
    const engine = fakeEngine(projectOf());
    render(<Studio cwd="F:/photos" engine={{ ...engine, native: true }} language="en" onClose={() => {}} />);
    await settle();
    const tabs = [...document.querySelectorAll<HTMLElement>('.studio-pages [role="tab"]')];
    expect(tabs.map(each => each.textContent)).toEqual(['Media', 'Cut', 'Edit', 'Fusion', 'Color', 'Photo', 'Fairlight', 'Deliver']);
    expect(tabs[5].querySelector('svg')).not.toBeNull();
    expect(marked('photo-page')).toEqual([]);
    fireEvent.click(tabs[5]);
    await settle();
    // The bar, the albums and the stills, the viewer, the inspector and the filmstrip, in the order of the grid of the page.
    expect([...one('photo-page').children].map(each => each.className)).toEqual(['photo-bar', 'photo-side', 'photo-center', 'photo-inspector', 'photo-strip']);
    fireEvent.click(tabs[0]);
    expect(marked('photo-page')).toEqual([]);
    (window as { clavilux?: unknown }).clavilux = { platform: 'darwin' };
    expect(studioPages()).toContain('photo');
    (window as { clavilux?: unknown }).clavilux = { platform: 'linux' };
    expect(studioPages()).not.toContain('photo');
  });
});

describe('the albums', () => {
  it('lists All Photos and then the albums as a tree, nested as the model nests them, and shows the photos of the one chosen', async () => {
    await mount();
    expect(one('album-all').getAttribute('aria-selected')).toBe('true');
    expect(one('album-title').textContent).toBe('All Photos');
    expect(tree()).toEqual([['Trip', '1'], ['Day 1', '2'], ['Evening', '3'], ['Work', '1']]);
    expect(row('Trip').getAttribute('aria-expanded')).toBe('true');
    expect(row('Work').getAttribute('aria-expanded')).toBeNull();
    expect(shown()).toEqual(['p1', 'p2', 'p3']);
    fireEvent.click(row('Trip'));
    expect(shown()).toEqual(['p1', 'p2']);
    expect(one('album-title').textContent).toBe('Trip');
    fireEvent.click(row('Evening'));
    expect(shown()).toEqual(['p3']);
    // Collapsed, an album hides the albums inside it; the arrows of the keyboard open it again and go along the tree.
    fireEvent.click(row('Trip').querySelector('.photo-album-expand')!);
    expect(names()).toEqual(['Trip', 'Work']);
    expect(row('Trip').getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(row('Trip'));
    fireEvent.keyDown(row('Trip'), { key: 'ArrowRight' });
    expect(names()).toEqual(['Trip', 'Day 1', 'Evening', 'Work']);
    fireEvent.keyDown(row('Trip'), { key: 'ArrowDown' });
    expect(row('Day 1').getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(row('Day 1'));
    fireEvent.keyDown(row('Day 1'), { key: 'ArrowLeft' });
    expect(names()).toEqual(['Trip', 'Day 1', 'Work']);
    fireEvent.keyDown(row('Day 1'), { key: 'ArrowLeft' });
    expect(row('Trip').getAttribute('aria-selected')).toBe('true');
    fireEvent.keyDown(row('Trip'), { key: 'Home' });
    expect(one('album-all').getAttribute('aria-selected')).toBe('true');
    expect(shown()).toEqual(['p1', 'p2', 'p3']);
  });

  it('makes an album at the top level and inside the one chosen, renames it, and deletes it with the albums inside it once that is confirmed', async () => {
    const engine = await mount();
    fireEvent.click(one('album-new'));
    let field = within(one('album-new-field')).getByRole('textbox');
    fireEvent.change(field, { target: { value: 'Beach' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'add_album', album: { id: '', name: 'Beach', photos: [] } }]);
    // The album made is chosen: the engine gave it the next id.
    expect(row('Beach').dataset.album).toBe('l20');
    expect(row('Beach').getAttribute('aria-selected')).toBe('true');
    expect(tree()).toEqual([['Trip', '1'], ['Day 1', '2'], ['Evening', '3'], ['Work', '1'], ['Beach', '1']]);
    fireEvent.click(one('album-new-inside'));
    field = within(one('album-new-field')).getByRole('textbox');
    fireEvent.change(field, { target: { value: 'Shells' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'add_album', album: { id: '', name: 'Shells', parent: 'l20', photos: [] } }]);
    expect(tree().slice(-2)).toEqual([['Beach', '1'], ['Shells', '2']]);
    // F2 renames the album chosen.
    const shells = row('Shells');
    fireEvent.keyDown(shells, { key: 'F2' });
    field = within(shells).getByRole('textbox');
    fireEvent.change(field, { target: { value: 'Seashells' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_album', id: 'l21', name: 'Seashells' }]);
    // Deleting asks first; Cancel sends nothing.
    fireEvent.click(row('Beach'));
    fireEvent.click(one('album-delete'));
    expect(one('confirm-name').textContent).toBe('Beach');
    expect(one('confirm-words').textContent).toBe(en.hint.studio.photoPage.deleteAlbum);
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(marked('confirm-delete')).toEqual([]);
    expect(applied(engine.bridge)).toHaveLength(3);
    fireEvent.keyDown(row('Beach'), { key: 'Delete' });
    fireEvent.click(one('confirm-delete'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'remove_album', id: 'l20' }]);
    // The album that held it is chosen: here, All Photos.
    expect(names()).toEqual(['Trip', 'Day 1', 'Evening', 'Work']);
    expect(one('album-all').getAttribute('aria-selected')).toBe('true');
    // One undo brings it back with what was inside it.
    press('z', { ctrlKey: true });
    await settle();
    expect(calls(engine.bridge, 'history.undo')).toHaveLength(1);
    expect(tree().slice(-2)).toEqual([['Beach', '1'], ['Seashells', '2']]);
  });

  it('moves an album among those beside it, out of the album that it is in and into the album above it, by its buttons, by Alt and the arrows, and by a drag', async () => {
    const engine = await mount();
    fireEvent.click(row('Work'));
    expect([button('album-up').disabled, button('album-down').disabled, button('album-out').disabled, button('album-in').disabled]).toEqual([false, true, true, false]);
    fireEvent.click(one('album-up'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_album', id: 'l8', index: 0 }]);
    expect(names()).toEqual(['Work', 'Trip', 'Day 1', 'Evening']);
    // First now, it has no album above it to go into.
    expect(button('album-in').disabled).toBe(true);
    fireEvent.click(one('album-down'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_album', id: 'l8', index: 1 }]);
    fireEvent.keyDown(row('Work'), { key: 'ArrowRight', altKey: true });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_album', id: 'l8', parent: 'l5', index: 1 }]);
    expect(tree()).toEqual([['Trip', '1'], ['Day 1', '2'], ['Evening', '3'], ['Work', '2']]);
    fireEvent.keyDown(row('Work'), { key: 'ArrowLeft', altKey: true });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_album', id: 'l8', parent: null, index: 1 }]);
    fireEvent.click(row('Evening'));
    fireEvent.click(one('album-out'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_album', id: 'l7', parent: 'l5', index: 1 }]);
    expect(tree()).toEqual([['Trip', '1'], ['Day 1', '2'], ['Evening', '2'], ['Work', '1']]);
    // Dragged onto another album it goes into it at the end, onto All Photos to the top level; never into itself.
    drag(row('Work'), row('Day 1'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_album', id: 'l8', parent: 'l6', index: 0 }]);
    expect(tree()).toEqual([['Trip', '1'], ['Day 1', '2'], ['Work', '3'], ['Evening', '2']]);
    drag(row('Evening'), one('album-all'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_album', id: 'l7', parent: null, index: 1 }]);
    const sent = applied(engine.bridge).length;
    drag(row('Trip'), row('Work'));
    await settle();
    expect(applied(engine.bridge)).toHaveLength(sent);
  });

  it('says a refusal of the engine in the words of the page, and nothing of a change that changes nothing', async () => {
    const engine = await mount();
    engine.refuse({ reason: 'out_of_range', what: 'album_depth' });
    fireEvent.click(row('Work'));
    fireEvent.click(one('album-in'));
    await settle();
    expect(one('problem-said').textContent).toBe(en.hint.studio.photoPage.albumDepth);
    fireEvent.click(one('problem-close'));
    // Work's photo has five stars: four is a change, which the engine finds to change nothing.
    engine.refuse({ reason: 'empty' });
    press('4');
    await settle();
    expect(marked('problem-said')).toEqual([]);
  });
});

describe('the stills and the photos', () => {
  it('puts the stills chosen into the album chosen in one step, a photo of each that has none and the photo of each that has one', async () => {
    const engine = await mount();
    // Stills alone: the film is not one. Those that are photos already are marked.
    expect(marked('still').map(each => each.dataset.media)).toEqual(['m1', 'm2', 'm3', 'm4']);
    expect(marked('still-is-photo').map(each => each.closest<HTMLElement>('[data-media]')!.dataset.media)).toEqual(['m1', 'm2', 'm3']);
    expect(one('add-to-album').textContent).toBe('Add to photos');
    fireEvent.click(row('Work'));
    expect(one('add-to-album').textContent).toBe('Add to album');
    expect(button('add-to-album').disabled).toBe(true);
    fireEvent.click(stillRow('m4'));
    fireEvent.click(stillRow('m1'), { ctrlKey: true });
    fireEvent.click(one('add-to-album'));
    await settle();
    expect(last(engine.bridge)).toEqual([
      { op: 'add_photos', photos: [{ photo: newPhoto('m4'), albums: [{ album: 'l8' }] }] },
      { op: 'put_photos', album: 'l8', photos: ['p1'] },
    ]);
    expect(applied(engine.bridge)).toHaveLength(1);
    expect(shown()).toEqual(['p2', 'p20', 'p1']);
    // A double-click puts one still in; one that the album holds already sends nothing.
    fireEvent.click(row('Day 1'));
    fireEvent.doubleClick(stillRow('m2'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'put_photos', album: 'l6', photos: ['p2'] }]);
    fireEvent.doubleClick(stillRow('m2'));
    await settle();
    expect(applied(engine.bridge)).toHaveLength(2);
    // Dragged onto an album, stills go into it; photos of the filmstrip too.
    drag(stillRow('m3'), row('Trip'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'put_photos', album: 'l5', photos: ['p3'] }]);
    drag(card('p2'), row('Evening'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'put_photos', album: 'l7', photos: ['p2'] }]);
  });

  it('chooses every still by ⌘A on a Mac, which holds it in the place of Ctrl+A, and one more by a ⌘-click', async () => {
    (window as { clavilux?: unknown }).clavilux = { platform: 'darwin' };
    await mount();
    const chosen = () => marked('still').filter(each => each.getAttribute('aria-selected') === 'true').map(each => each.dataset.media);
    fireEvent.click(stillRow('m2'));
    fireEvent.click(stillRow('m4'), { metaKey: true });
    expect(chosen()).toEqual(['m2', 'm4']);
    expect(fireEvent.keyDown(stillRow('m4'), { key: 'a', code: 'KeyA', metaKey: true })).toBe(false);
    expect(chosen()).toEqual(['m1', 'm2', 'm3', 'm4']);
  });

  it('chooses no still by the Windows key and A on Windows, or by the Windows key and an arrow, but one more by a click with it as before', async () => {
    (window as { clavilux?: unknown }).clavilux = { platform: 'win32' };
    await mount();
    const chosen = () => marked('still').filter(each => each.getAttribute('aria-selected') === 'true').map(each => each.dataset.media);
    fireEvent.click(stillRow('m2'));
    fireEvent.click(stillRow('m4'), { metaKey: true });
    expect(chosen()).toEqual(['m2', 'm4']);
    expect(fireEvent.keyDown(stillRow('m4'), { key: 'a', code: 'KeyA', metaKey: true })).toBe(true);
    expect(fireEvent.keyDown(stillRow('m4'), { key: 'a', code: 'KeyA', ctrlKey: true, metaKey: true })).toBe(true);
    expect(fireEvent.keyDown(stillRow('m4'), { key: 'ArrowUp', code: 'ArrowUp', metaKey: true })).toBe(true);
    expect(chosen()).toEqual(['m2', 'm4']);
    expect(fireEvent.keyDown(stillRow('m4'), { key: 'a', code: 'KeyA', ctrlKey: true })).toBe(false);
    expect(chosen()).toEqual(['m1', 'm2', 'm3', 'm4']);
  });

  it('imports photos by the import of the media pool, and the stills among the files become photos of the album shown', async () => {
    const engine = await mount();
    fireEvent.click(row('Trip'));
    engine.willImport([still('m30', 'reef.jpg'), film('m31')]);
    fireEvent.click(one('import-photos'));
    await settle();
    // Raw files of cameras among them are taken in as stills.
    expect(engine.bridge.importFiles).toHaveBeenCalledWith({ language: 'en', stills: true });
    expect(last(engine.bridge)).toEqual([{ op: 'add_photos', photos: [{ photo: newPhoto('m30'), albums: [{ album: 'l5' }] }] }]);
    expect(shown()).toEqual(['p1', 'p2', 'p20']);
    // The film stays in the media pool, and the page says so.
    expect(one('photo-note').textContent).toBe(en.hint.studio.photoPage.notStills);
    expect(marked('still').map(each => each.dataset.media)).toEqual(['m1', 'm2', 'm3', 'm4', 'm30']);
    // Nothing chosen in the dialog: nothing is done.
    engine.willImport([]);
    fireEvent.click(one('import-photos'));
    await settle();
    expect(applied(engine.bridge)).toHaveLength(1);
  });

  it('shows the photos of the album in its order with their pictures and marks, and chooses them with a click, Ctrl and Shift', async () => {
    const engine = await mount();
    expect(shown()).toEqual(['p1', 'p2', 'p3']);
    // The pictures of the filmstrip are the photos as the engine draws them, asked for together.
    expect(calls(engine.bridge, 'photo.thumbnail')).toEqual([{ photos: ['p1', 'p2', 'p3'], height: 90 }]);
    expect(card('p1').querySelector('img')!.getAttribute('src')).toBe('data:image/png;base64,p1-v0-90');
    expect(card('p1').querySelector('[data-test="photo-rating"]')!.textContent).toBe('★★★');
    expect(card('p1').querySelector('[data-test="photo-flag"]')!.getAttribute('aria-label')).toBe('Picked');
    expect(card('p1').querySelector('[data-test="photo-label"]')!.getAttribute('aria-label')).toBe('Orange');
    expect(card('p3').querySelector('[data-test="photo-flag"]')!.getAttribute('aria-label')).toBe('Rejected');
    expect(card('p2').querySelector('[data-test="photo-flag"]')).toBeNull();
    expect(card('p2').querySelector('[data-test="photo-label"]')).toBeNull();
    // The first photo is current and chosen as the page opens.
    expect(card('p1').getAttribute('aria-current')).toBe('true');
    expect(chosen()).toEqual(['p1']);
    fireEvent.click(card('p3'));
    expect(chosen()).toEqual(['p3']);
    expect(card('p3').getAttribute('aria-current')).toBe('true');
    fireEvent.click(card('p1'), { ctrlKey: true });
    expect(chosen()).toEqual(['p1', 'p3']);
    expect(one('chosen-count').textContent).toBe('2 selected');
    fireEvent.click(card('p2'), { shiftKey: true });
    expect(chosen()).toEqual(['p1', 'p2']);
    expect(card('p2').getAttribute('aria-current')).toBe('true');
    fireEvent.click(card('p2'), { ctrlKey: true });
    expect(chosen()).toEqual(['p1']);
    expect(card('p1').getAttribute('aria-current')).toBe('true');
    expect(marked('chosen-count')).toEqual([]);
  });

  it('shows the LightBox in place of the viewer, narrowed by rating, flag and label, with the graded filter shown but not yet usable', async () => {
    const engine = await mount();
    expect(marked('photo-viewer')).toHaveLength(1);
    fireEvent.click(one('lightbox-toggle'));
    expect(button('lightbox-toggle').getAttribute('aria-pressed')).toBe('true');
    expect(marked('photo-viewer')).toEqual([]);
    expect(shown('lightbox')).toEqual(['p1', 'p2', 'p3']);
    // The pictures of the grid are asked for together, once what asks for them has settled.
    await settle();
    expect(calls(engine.bridge, 'photo.thumbnail')).toContainEqual({ photos: ['p1', 'p2', 'p3'], height: 180 });
    expect(card('p1', 'lightbox').querySelector('img')!.getAttribute('src')).toBe('data:image/png;base64,p1-v0-180');
    const filter = (name: string, value: string) => fireEvent.change(one(`filter-${name}`), { target: { value } });
    filter('rating', '4');
    expect(shown('lightbox')).toEqual(['p2']);
    expect(one('lightbox-count').textContent).toBe('1 / 3');
    filter('rating', '0');
    filter('flag', 'pick');
    expect(shown('lightbox')).toEqual(['p1']);
    filter('flag', 'reject');
    expect(shown('lightbox')).toEqual(['p3']);
    filter('flag', 'none');
    expect(shown('lightbox')).toEqual(['p2']);
    filter('flag', 'any');
    filter('label', 'teal');
    expect(shown('lightbox')).toEqual(['p3']);
    filter('label', 'none');
    expect(shown('lightbox')).toEqual(['p2']);
    filter('flag', 'pick');
    expect(shown('lightbox')).toEqual([]);
    expect(one('lightbox-empty').textContent).toBe(en.hint.studio.photoPage.noneShown);
    filter('flag', 'any');
    filter('label', 'any');
    filter('graded', 'true');
    expect(shown('lightbox')).toEqual([]);
    filter('graded', 'false');
    expect(shown('lightbox')).toEqual(['p1', 'p2', 'p3']);
    filter('graded', '');
    // The filmstrip keeps the album whole.
    expect(shown()).toEqual(['p1', 'p2', 'p3']);
    // G goes back to the viewer and to the LightBox again, Esc leaves it, and a double-click opens a photo in the viewer.
    press('g');
    expect(marked('lightbox')).toEqual([]);
    press('g');
    expect(marked('lightbox')).toHaveLength(1);
    press('Escape');
    expect(marked('lightbox')).toEqual([]);
    press('g');
    fireEvent.doubleClick(card('p3', 'lightbox'));
    expect(marked('lightbox')).toEqual([]);
    expect(card('p3').getAttribute('aria-current')).toBe('true');
  });

  it('shows the current photo on the timeline monitor in place of its timeline, fits it or shows it at 1:1, and gives the timeline back as the page is left', async () => {
    const engine = await mount(projectOf({ albums: [...ALBUMS, { id: 'l9', name: 'Later', photos: [] }] }));
    expect(showings(engine.bridge)).toEqual([{ photo: 'p1' }]);
    // The viewer is the engine's view, as the Color page hosts it.
    expect(marked('viewer')).toHaveLength(1);
    expect(one('photo-viewer').querySelector('img')).toBeNull();
    expect(one('viewer-size').textContent).toBe('6000 × 4000');
    fireEvent.click(card('p2'));
    await settle();
    expect(showings(engine.bridge)).toEqual([{ photo: 'p1' }, { photo: 'p2' }]);
    fireEvent.click(one('viewer-fit'));
    fireEvent.click(one('viewer-actual'));
    await settle();
    expect(calls(engine.bridge, 'view.viewport')).toEqual([
      { monitor: 'timeline', mode: 'fit' }, { monitor: 'timeline', mode: 'scale', scale: 1, center: { x: 0.5, y: 0.5 } },
    ]);
    await engine.event({ kind: 'notification', session: 1, method: 'view.pointer', params: {
      monitor: 'timeline', instance: 1, event: 1, kind: 'wheel', button: null, buttons: [], delta: 120,
      inside: true, window: { x: 75, y: 100 }, shift: false, ctrl: false, alt: false, presentation: null,
    } } as EngineEvent);
    await settle();
    expect(calls(engine.bridge, 'view.viewport').at(-1)).toEqual({
      monitor: 'timeline', instance: 1, operation: 'zoom', factor: 1.1, at: { x: 75.5, y: 100.5 },
    });
    // The LightBox lies over it, and the photo shown stays the one asked for.
    fireEvent.click(one('lightbox-toggle'));
    fireEvent.click(one('lightbox-toggle'));
    await settle();
    expect(showings(engine.bridge)).toHaveLength(2);
    // A photo that the engine cannot draw: the still of its file, and why.
    engine.drawsNot(['p3']);
    fireEvent.click(card('p3'));
    await settle();
    expect(one('viewer-note').textContent).toBe(en.hint.studio.photoPage.notDrawn);
    expect(one('photo-viewer').querySelector('img')!.getAttribute('src')).toBe('data:image/png;base64,m3-270');
    expect(one('photo-viewer').querySelector('img')!.getAttribute('alt')).toBe('harbour.jpg');
    fireEvent.click(row('Later'));
    expect(one('viewer-empty').textContent).toBe(en.hint.studio.photoPage.emptyAlbum);
    // Leaving the page gives the timeline monitor its timeline again.
    fireEvent.click(document.querySelector('.studio-pages [data-test="page-media"]')!);
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: null });
  });

  it('shows the presets beside the albums, tries one on the viewer as the pointer rests on it, and applies one clicked', async () => {
    const engine = await mount();
    const answer = engine.bridge.call.getMockImplementation()!;
    engine.bridge.call.mockImplementation(async (method: string, params?: Record<string, unknown>) => (method === 'photo_presets.list'
      ? { ok: true, result: { presets: [{ id: 'builtin:film_warm', name: 'Warm Film', builtin: true, category: 'film', look: { basic: { temperature: 10 } } }] } }
      : answer(method, params)));
    expect(one('side-tab-albums').getAttribute('aria-selected')).toBe('true');
    fireEvent.click(one('side-tab-presets'));
    await settle();
    expect(marked('photo-presets')).toHaveLength(1);
    expect(marked('album-row')).toHaveLength(0);
    const preset = one('preset-card');
    expect(preset.textContent).toContain('Warm Film');
    vi.useFakeTimers();
    try {
      fireEvent.mouseEnter(preset);
      await act(async () => { await vi.advanceTimersByTimeAsync(HOVER_MS); });
    } finally { vi.useRealTimers(); }
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', preset: { preset: 'builtin:film_warm' } });
    fireEvent.mouseLeave(preset);
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1' });
    fireEvent.click(preset);
    await settle();
    expect(calls(engine.bridge, 'photo_presets.apply')).toEqual([{ preset: 'builtin:film_warm', photos: ['p1'] }]);
    // The arrows go from one tab to the other.
    fireEvent.keyDown(one('side-tab-presets'), { key: 'ArrowLeft' });
    await settle();
    expect(marked('photo-presets')).toHaveLength(0);
    expect(marked('album-row').length).toBeGreaterThan(0);
  });

  it('says quietly that the picture shown is a draft and which LUTs it lacks, as the engine says when it is asked again', async () => {
    const engine = await mount();
    expect([marked('viewer-draft'), marked('viewer-missing-luts')]).toEqual([[], []]);
    engine.tells({ draft: true, missing_luts: [{ name: 'warm.cube', message: 'not found' }, { name: 'film.cube', message: 'unreadable' }] });
    // A change of the project: the page asks what is shown.
    press('3');
    await settle();
    expect(calls(engine.bridge, 'viewer.photo')).toContainEqual({});
    // The answer comes after the copy has heard of the change and asked: it is waited for.
    await waitFor(() => expect(marked('viewer-draft')).toHaveLength(1));
    expect(one('viewer-draft').textContent).toBe('Preview');
    expect(one('viewer-draft').getAttribute('title')).toBe(en.hint.studio.photoPage.draft);
    expect(one('viewer-missing-names').textContent).toBe('warm.cube, film.cube');
    engine.tells({});
    press('4');
    await settle();
    await waitFor(() => expect([marked('viewer-draft'), marked('viewer-missing-luts')]).toEqual([[], []]));
  });

  it('says that some pixels of the layers of the photo cannot be read while the engine says it draws them empty', async () => {
    const engine = await mount();
    expect(marked('viewer-missing-pixels')).toEqual([]);
    engine.tells({ missing_pixels: true });
    press('3');
    await settle();
    await waitFor(() => expect(marked('viewer-missing-pixels')).toHaveLength(1));
    expect(one('viewer-missing-pixels').textContent).toBe(en.hint.studio.photoTools["Some pixels of this photo's layers cannot be read: they are drawn empty."]);
    engine.tells({});
    press('4');
    await settle();
    await waitFor(() => expect(marked('viewer-missing-pixels')).toEqual([]));
  });

  it('shows the layers of the current photo beside the albums and the presets, which the arrows of the tabs reach too', async () => {
    await mount();
    fireEvent.click(one('side-tab-layers'));
    await settle();
    expect(one('side-tab-layers').getAttribute('aria-selected')).toBe('true');
    expect(one('layers-panel').dataset.photo).toBe('p1');
    expect(marked('album-row')).toHaveLength(0);
    // Another photo: the panel is of it.
    fireEvent.click(card('p2'));
    await settle();
    expect(one('layers-panel').dataset.photo).toBe('p2');
    fireEvent.keyDown(one('side-tab-layers'), { key: 'ArrowRight' });
    await settle();
    expect(one('side-tab-albums').getAttribute('aria-selected')).toBe('true');
    expect(marked('layers-panel')).toEqual([]);
    fireEvent.keyDown(one('side-tab-albums'), { key: 'ArrowLeft' });
    await settle();
    expect(marked('layers-panel')).toHaveLength(1);
  });
});

describe('the replay of the browser', () => {
  it('checks how a photo is to be shown as the engine does, and then draws none', async () => {
    const bridge = createMockEngine();
    const asked = (params: Record<string, unknown>) => bridge.call('viewer.photo', params);
    expect(await asked({})).toEqual({ ok: true, result: { monitor: 'timeline', photo: null } });
    for (const [params, reason] of [
      [{ uncropped: true }, 'photo'],
      [{ photo: null, compare: { before: 'original', layout: 'split' } }, 'photo'],
      [{ photo: 'p9', uncropped: true, compare: { before: 'original', layout: 'split' } }, 'compare'],
    ] as const) {
      const answer = await asked(params);
      expect(answer.ok).toBe(false);
      expect(!answer.ok && answer.error.data).toEqual({ reason });
    }
    const drawn = await asked({ photo: 'p9', uncropped: true });
    expect(drawn.ok).toBe(false);
  });

  it('binds no tool, and refuses the selections, jobs, analyses and AI models of photos as an engine without them would', async () => {
    const bridge = createMockEngine();
    expect(await bridge.call('photo.tool', { photo: 'p9', tool: { kind: 'brush' } })).toEqual({ ok: true, result: { binding: null, kind: null } });
    for (const method of [
      'photo.tool.set', 'photo.tool.action', 'photo.select', 'photo.selection.copy', 'photo.empty', 'photo.job', 'photo.job.cancel',
      'photo.analysis', 'photo.layer_thumbnails', 'ai.models', 'ai.configure', 'ai.remove', 'ai.verify',
    ] as const) {
      const answer = await bridge.call(method, {});
      expect(answer.ok, method).toBe(false);
      expect(!answer.ok && answer.error.data, method).toEqual({ reason: 'mock' });
    }
  });
});

describe('the thumbnails of photos', () => {
  it('are drawn again as the colour management of the project changes, which the engine draws them through', async () => {
    const engine = await mount();
    const before = calls(engine.bridge, 'photo.thumbnail').length;
    expect(before).toBeGreaterThan(0);
    await act(async () => {
      await engine.bridge.call('transaction.apply', { ops: [{ op: 'set_color_settings', settings: { separate_gamma: true } }] });
    });
    await settle();
    expect(calls(engine.bridge, 'photo.thumbnail').length).toBeGreaterThan(before);
  });
});

/** The view of the timeline monitor tells the page what the pointer does on the picture, in its pixels. */
function pointerOn(engine: ReturnType<typeof fakeEngine>, kind: 'down' | 'move' | 'up', x: number, y: number, held: { ctrl?: boolean; shift?: boolean } = {}) {
  pointed += 1;
  engine.event({
    kind: 'notification', session: 1, method: 'view.pointer', params: {
      monitor: 'timeline', instance: 1, event: pointed, kind, button: kind === 'move' ? null : 'left', buttons: kind === 'up' ? [] : ['left'], x, y,
      inside: true, window: { x: 0, y: 0 }, shift: held.shift ?? false, ctrl: held.ctrl ?? false, alt: false, presentation: null,
    },
  } as EngineEvent);
}
let pointed = 0;
/** The overlay that the page had the view draw last. */
const overlay = (bridge: Bridge) => (calls(bridge, 'view.overlay').at(-1) as { overlay: { canvas: number[]; lines: number[][][]; dots: { kind: string; at: number[][] }[]; shade: number[] } | null }).overlay;
/** The frame that the last operation set. */
const frameSet = (bridge: Bridge) => (last(bridge)![0] as Extract<Op, { op: 'set_photo_frame' }>).frame;

describe('the crop tool', () => {
  it('opens with R on the photo shown uncropped, crops by a corner dragged as one step to undo, and Enter keeps what it did', async () => {
    const engine = await mount();
    press('r');
    await settle();
    expect(one('crop-panel')).toBeTruthy();
    expect(button('crop-toggle').getAttribute('aria-pressed')).toBe('true');
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', uncropped: true });
    expect(calls(engine.bridge, 'view.pointer').at(-1)).toEqual({ monitor: 'timeline', on: true, cursor: 'arrow' });
    // The box is the whole canvas, nothing shaded, its eight handles.
    expect(overlay(engine.bridge)).toMatchObject({ canvas: [6000, 4000], shade: [0, 0, 6000, 4000], lines: [[[0, 0], [6000, 0], [6000, 4000], [0, 4000], [0, 0]]] });
    expect(overlay(engine.bridge)!.dots[0].at).toHaveLength(8);
    // Hovering over the right side says that it is dragged sideways.
    pointerOn(engine, 'move', 5996, 2000);
    await settle();
    expect(calls(engine.bridge, 'view.pointer').at(-1)).toEqual({ monitor: 'timeline', on: true, cursor: 'resize_ew' });
    pointerOn(engine, 'down', 5998, 3997);
    pointerOn(engine, 'move', 4500, 3500);
    await settle();
    pointerOn(engine, 'move', 3000, 2000);
    await settle();
    // While it is dragged, the thirds and the handle dragged.
    const dragged = overlay(engine.bridge)!;
    expect(dragged.lines).toHaveLength(5);
    expect(dragged.dots.at(-1)).toEqual({ kind: 'active', at: [[3000, 2000]] });
    expect(dragged.shade).toEqual([0, 0, 3000, 2000]);
    pointerOn(engine, 'up', 3000, 2000);
    await settle();
    const sent = calls(engine.bridge, 'transaction.apply') as { ops: Op[]; gesture?: { id: string; end?: boolean } }[];
    const gesture = sent[0].gesture!.id;
    expect(sent.every(each => each.gesture?.id === gesture)).toBe(true);
    expect(sent.at(-1)!.gesture!.end).toBe(true);
    expect(frameSet(engine.bridge)).toEqual({ crop: { x: 0, y: 0, width: 3000, height: 2000 }, angle: 0, turns: 0, flip_horizontal: false, flip_vertical: false });
    expect(overlay(engine.bridge)!.lines).toHaveLength(1);
    // Enter leaves the tool with the crop kept: the photo shown cropped again, nothing drawn over it, the pointer let go.
    press('Enter');
    await settle();
    expect(marked('crop-panel')).toEqual([]);
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1' });
    expect(calls(engine.bridge, 'view.overlay').at(-1)).toEqual({ monitor: 'timeline', overlay: null });
    expect(calls(engine.bridge, 'view.pointer').slice(-2)).toEqual([
      { monitor: 'timeline', on: false },
      { monitor: 'timeline', on: true, cursor: 'arrow' },
    ]);
    expect(engine.project().photos![0].versions[0].frame.crop).toEqual({ x: 0, y: 0, width: 3000, height: 2000 });
  });

  it('moves the box, holds it to an aspect, turns, flips and resets the frame, and Esc gives back the frame that it had', async () => {
    const engine = await mount();
    fireEvent.click(one('crop-toggle'));
    await settle();
    // 1:1 crops to the largest square of the picture, about its middle.
    fireEvent.change(one('crop-aspect'), { target: { value: '1:1' } });
    await settle();
    expect(frameSet(engine.bridge).crop).toEqual({ x: 1000, y: 0, width: 4000, height: 4000 });
    // Moved by a drag inside it.
    pointerOn(engine, 'down', 3000, 2000);
    pointerOn(engine, 'move', 2500, 2000);
    await settle();
    pointerOn(engine, 'up', 2500, 2000);
    await settle();
    expect(frameSet(engine.bridge).crop).toEqual({ x: 500, y: 0, width: 4000, height: 4000 });
    // A corner held to the square.
    pointerOn(engine, 'down', 4500, 4000);
    pointerOn(engine, 'move', 3500, 2500);
    await settle();
    pointerOn(engine, 'up', 3500, 2500);
    await settle();
    expect(frameSet(engine.bridge).crop).toEqual({ x: 500, y: 0, width: 3000, height: 3000 });
    // 4:5 on a square box is taken as it is named; swapped, it lies the other way.
    fireEvent.change(one('crop-aspect'), { target: { value: '4:5' } });
    await settle();
    expect(frameSet(engine.bridge).crop).toEqual({ x: 1400, y: 0, width: 3200, height: 4000 });
    fireEvent.click(one('crop-swap'));
    await settle();
    expect(frameSet(engine.bridge).crop).toEqual({ x: 500, y: 0, width: 5000, height: 4000 });
    fireEvent.click(one('crop-turn-right'));
    await settle();
    expect(frameSet(engine.bridge)).toEqual({ crop: { x: 0, y: 500, width: 4000, height: 5000 }, angle: 0, turns: 1, flip_horizontal: false, flip_vertical: false });
    // A quarter turn shows the photo again, on its turned canvas.
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', uncropped: true });
    expect(overlay(engine.bridge)!.canvas).toEqual([4000, 6000]);
    fireEvent.click(one('crop-flip-horizontal'));
    await settle();
    expect(frameSet(engine.bridge)).toMatchObject({ turns: 1, flip_horizontal: true });
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true);
    fireEvent.click(one('crop-reset'));
    await settle();
    expect(frameSet(engine.bridge)).toMatchObject({ turns: 1, flip_horizontal: true });
    fireEvent.click(one('crop-reset'));
    expect(confirm).toHaveBeenCalledTimes(2);
    await settle();
    expect(frameSet(engine.bridge)).toEqual({ crop: null, angle: 0, turns: 0, flip_horizontal: false, flip_vertical: false });
    fireEvent.click(one('crop-turn-left'));
    await settle();
    expect(frameSet(engine.bridge).turns).toBe(3);
    // Esc: the frame that the photo had as the tool was opened, in one step, and the tool left.
    const before = applied(engine.bridge).length;
    press('Escape');
    await settle();
    expect(applied(engine.bridge)).toHaveLength(before + 1);
    expect(frameSet(engine.bridge)).toEqual({ crop: null, angle: 0, turns: 0, flip_horizontal: false, flip_vertical: false });
    expect(marked('crop-panel')).toEqual([]);
    // Esc again leaves the LightBox, as it did: nothing else.
    press('Escape');
    await settle();
    expect(applied(engine.bridge)).toHaveLength(before + 1);
  });

  it('straightens by a line drawn along the horizon and by the angle, cropping inside the turned picture, and Esc takes a drag back', async () => {
    const engine = await mount();
    press('r');
    await settle();
    // Ctrl held as the button is pressed draws a line; let go, the photo is turned so that the line is level.
    pointerOn(engine, 'down', 1000, 1000, { ctrl: true });
    pointerOn(engine, 'move', 2000, 1100);
    await settle();
    expect(overlay(engine.bridge)!.lines.at(-1)).toEqual([[1000, 1000], [2000, 1100]]);
    pointerOn(engine, 'up', 2000, 1100);
    await settle();
    const levelled = frameSet(engine.bridge);
    expect(levelled.angle).toBe(-5.71);
    const crop = levelled.crop!;
    expect(crop.width / crop.height).toBeCloseTo(1.5, 3);
    expect(crop.x + crop.width / 2).toBeCloseTo(3000, 1);
    expect(crop.width).toBeLessThan(6000);
    // The angle dragged: one gesture, its last setting kept.
    const before = calls(engine.bridge, 'transaction.apply').length;
    fireEvent.change(one('crop-angle'), { target: { value: '3' } });
    fireEvent.change(one('crop-angle'), { target: { value: '4.5' } });
    fireEvent.pointerUp(one('crop-angle'));
    await settle();
    const slid = (calls(engine.bridge, 'transaction.apply') as { ops: Op[]; gesture?: { id: string; end?: boolean } }[]).slice(before);
    expect(new Set(slid.map(each => each.gesture?.id)).size).toBe(1);
    expect(slid.at(-1)!.gesture!.end).toBe(true);
    expect(frameSet(engine.bridge).angle).toBe(4.5);
    expect(one('crop-angle-value').textContent).toBe('4.5°');
    // The Straighten button draws a line without Ctrl; Esc during a drag takes it back alone.
    fireEvent.click(one('crop-straighten'));
    await settle();
    expect(calls(engine.bridge, 'view.pointer').at(-1)).toEqual({ monitor: 'timeline', on: true, cursor: 'crosshair' });
    fireEvent.click(one('crop-straighten'));
    await settle();
    const count = applied(engine.bridge).length;
    pointerOn(engine, 'down', 3000, 2000);
    pointerOn(engine, 'move', 3300, 2000);
    await settle();
    press('Escape');
    await settle();
    pointerOn(engine, 'move', 3600, 2000);
    pointerOn(engine, 'up', 3600, 2000);
    await settle();
    // The drag sent its moves as a gesture, which Esc put back, and the moves after it did nothing.
    expect(engine.project().photos![0].versions[0].frame.angle).toBe(4.5);
    expect(engine.project().photos![0].versions[0].frame.crop).toEqual(frameSet(engine.bridge).crop);
    expect(one('crop-panel')).toBeTruthy();
    expect(applied(engine.bridge).length).toBeGreaterThan(count);
  });

  it('is turned on by its button too, and is left as the LightBox is shown', async () => {
    const engine = await mount();
    fireEvent.click(one('crop-toggle'));
    await settle();
    expect(one('crop-panel')).toBeTruthy();
    fireEvent.click(one('lightbox-toggle'));
    await settle();
    expect(marked('crop-panel')).toEqual([]);
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1' });
    fireEvent.click(one('lightbox-toggle'));
    await settle();
    expect(marked('crop-panel')).toEqual([]);
    expect(button('crop-toggle').getAttribute('aria-pressed')).toBe('false');
  });
});

describe('before and after', () => {
  it('compares the photo with its file or another version, split or side by side, toggled with the backslash, and not while cropping', async () => {
    const two = photo('p1', 'm1', { versions: [newLook('Version 1'), newLook('Warm')], version: 1 });
    const engine = await mount(projectOf({ photos: [two, ...PHOTOS.slice(1)] }));
    press('\\');
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', compare: { before: 'original', layout: 'split' } });
    expect(calls(engine.bridge, 'view.viewport').at(-1)).toEqual({ monitor: 'timeline', mode: 'fit' });
    expect(button('compare-toggle').getAttribute('aria-pressed')).toBe('true');
    expect(button('viewer-actual').disabled).toBe(true);
    fireEvent.change(one('compare-layout'), { target: { value: 'side_by_side' } });
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', compare: { before: 'original', layout: 'side_by_side' } });
    expect([...one('compare-before').querySelectorAll('option')].map(each => each.textContent)).toEqual(['Original file', 'Version 1', 'Warm']);
    fireEvent.change(one('compare-before'), { target: { value: 'v0' } });
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', compare: { before: { version: 0 }, layout: 'side_by_side' } });
    // The crop tool shows the photo uncropped, not compared; the backslash does nothing meanwhile.
    press('r');
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', uncropped: true });
    expect(button('compare-toggle').disabled).toBe(true);
    press('\\');
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', uncropped: true });
    press('Enter');
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', compare: { before: { version: 0 }, layout: 'side_by_side' } });
    press('\\');
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1' });
    expect(marked('compare-layout')).toEqual([]);
  });

  it('compares with the file where the version compared with is gone', async () => {
    const two = photo('p1', 'm1', { versions: [newLook('Version 1'), newLook('Warm')], version: 0 });
    const engine = await mount(projectOf({ photos: [two, ...PHOTOS.slice(1)] }));
    fireEvent.click(one('compare-toggle'));
    await settle();
    fireEvent.change(one('compare-before'), { target: { value: 'v1' } });
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', compare: { before: { version: 1 }, layout: 'split' } });
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    fireEvent.click(marked('version-remove')[1]);
    await settle();
    expect(showings(engine.bridge).at(-1)).toEqual({ photo: 'p1', compare: { before: 'original', layout: 'split' } });
  });
});

describe('the tools of the Photo page', () => {
  it.each([en, zhCN, ja])('starts skin smoothing from the real page and shows its job in the selected language', async (words) => {
    const engine = await mount(projectOf(), words);
    press('m', { code: 'KeyM' });
    await settle();
    expect(one('ai-skin').textContent).toBe(words.label.studio.photoJobs['Skin smoothing']);
    fireEvent.click(one('ai-skin'));
    await settle();
    expect(calls(engine.bridge, 'photo.job').at(-1)).toEqual({ photo: 'p1', job: { kind: 'skin' }, name: words.label.studio.photoJobs['Skin smoothing'] });
    fireEvent.click(one('photo-menu'));
    fireEvent.click(screen.getByRole('menuitem', { name: words.label.studio.photoJobs['Skin smoothing'] }));
    await settle();
    expect(calls(engine.bridge, 'photo.job')).toHaveLength(2);
    await act(async () => { await engine.event({ kind: 'notification', session: 1, method: 'photo.job.progress', params: { job: 'pj1', photo: 'p1', kind: 'skin', stage: 'queued', share: 0 } }); });
    expect(marked('photo-job-kind').map(each => each.textContent)).toEqual(Array(2).fill(words.label.studio.photoJobs['Skin smoothing']));
    await act(async () => { await engine.event({ kind: 'notification', session: 1, method: 'photo.job.finished', params: { job: 'pj1', photo: 'p1', kind: 'skin', outcome: 'failed', reason: 'model' } }); });
    await settle();
    expect(calls(engine.bridge, 'ai.models')).toHaveLength(1);
    expect(marked('ai-runtime')).toHaveLength(1);
    expect(document.body.textContent).toContain(words.hint.studio.photoJobs['A model that this needs is not installed.']);
  });

  it('have their bar beside the view and their options above it while a photo is edited, none in the LightBox or while cropping', async () => {
    await mount();
    expect(one('photo-viewer').contains(one('photo-tool-bar'))).toBe(true);
    expect(one('photo-viewer').contains(one('photo-tool-options'))).toBe(true);
    expect(one('photo-tool-bar').dataset.disabled).toBeUndefined();
    fireEvent.click(one('lightbox-toggle'));
    await settle();
    expect([marked('photo-tool-bar'), marked('photo-tool-options')]).toEqual([[], []]);
    fireEvent.click(one('lightbox-toggle'));
    await settle();
    expect(marked('photo-tool-bar')).toHaveLength(1);
    press('r');
    await settle();
    expect([marked('photo-tool-bar'), marked('photo-tool-options')]).toEqual([[], []]);
    press('Escape');
    await settle();
    expect(marked('photo-tool-bar')).toHaveLength(1);
    // Compared, no tool can be bound: the bar is there, disabled.
    press('\\');
    await settle();
    expect(one('photo-tool-bar').dataset.disabled).toBe('true');
  });

  it('bind a tool chosen by its key on the photo shown, and the keys of the page yield to those of the tool bound', async () => {
    const engine = await mount();
    press('m', { code: 'KeyM' });
    await settle();
    expect(calls(engine.bridge, 'photo.tool')).toEqual([{ photo: 'p1', tool: { kind: 'marquee', options: { shape: 'rect', mode: 'replace', feather: 0, aspect: null } } }]);
    expect(one('photo-tool-bar').dataset.tool).toBe('marquee');
    // Ctrl+A selects all of the photo, and not every photo.
    press('a', { code: 'KeyA', ctrlKey: true });
    await settle();
    expect(calls(engine.bridge, 'photo.select')).toEqual([{ photo: 'p1', shape: { kind: 'all' } }]);
    expect(chosen()).toEqual(['p1']);
    // Esc puts the tool away, and Ctrl+A is the page's again.
    press('Escape');
    await settle();
    expect(calls(engine.bridge, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: null });
    press('a', { code: 'KeyA', ctrlKey: true });
    await settle();
    expect(chosen()).toEqual(['p1', 'p2', 'p3']);
    expect(calls(engine.bridge, 'photo.select')).toHaveLength(1);
  });

  it('say that a tool needs a layer where none is chosen, and show a job of the page beneath the viewer', async () => {
    const engine = await mount();
    press('b', { code: 'KeyB' });
    await settle();
    expect(calls(engine.bridge, 'photo.tool')).toEqual([]);
    expect(one('photo-tool-bar').dataset.tool).toBe('brush');
    expect(one('tool-note').textContent).toBe(en.label.studio.addPixelsFirst);
    await engine.event({ kind: 'notification', session: 1, method: 'photo.job.progress', params: { job: 'pj1', photo: 'p1', kind: 'flatten', stage: 'queued', share: 0 } });
    expect(one('photo-job').closest('.photo-center')).not.toBeNull();
    expect(one('photo-job-kind').textContent).toBe(en.label.studio.photoJobs.Flatten);
  });
});

describe('the inspector', () => {
  it('binds mask painting from both Beauty erase buttons through the real Photo page', async () => {
    const made = photo('p1', 'm1');
    made.versions[0].layers = [
      { id: 'y2', name: 'Beauty', content: { kind: 'beauty', style: 'natural', strength: 1, smoothing: 0.5, texture: 1, brighten: 0.15, eyes: 0.25, teeth: 0.3, blemishes: 'red' } },
      { id: 'y3', name: 'Reshape', content: { kind: 'reshape', style: 'natural', strength: 1, eyes: 0.2, face: 0.2, chin: 0, body: 0, legs: 0 } },
      { id: 'grade', content: { kind: 'grade' } },
    ];
    const engine = await mount(projectOf({ photos: [made] }));
    fireEvent.click(one('inspector-tab-beauty'));
    await settle();
    for (const [action, layer] of [['beauty-erase', 'y2'], ['beauty-erase-deformation', 'y3']]) {
      expect(button(action).disabled).toBe(false);
      fireEvent.click(one(action));
      await settle();
      expect(calls(engine.bridge, 'photo.tool').at(-1)).toMatchObject({ photo: 'p1', tool: { kind: 'brush', layer, target: 'mask', options: { colour: [0, 0, 0] } } });
      expect(one(action).getAttribute('aria-pressed')).toBe('true');
    }
    expect(calls(engine.bridge, 'transaction.apply')).toEqual([]);
  });

  it('has the tabs Raw, Photo, Beauty, Effects and File, Raw saying that a JPEG has nothing to develop, Photo its sliders, Beauty and Effects their own', async () => {
    await mount();
    const tabs = within(one('photo-inspector')).getAllByRole('tab');
    expect(tabs.map(each => [each.textContent, each.getAttribute('aria-selected')])).toEqual([
      ['Raw', 'false'], ['Photo', 'false'], ['Beauty', 'false'], ['Effects', 'false'], ['File', 'true'],
    ]);
    fireEvent.click(one('inspector-tab-photo'));
    expect(within(one('photo-tab')).getAllByRole('slider')).toHaveLength(13);
    fireEvent.click(one('inspector-tab-raw'));
    expect(one('raw-tab-not-raw').textContent).toBe(en.hint.studio.cameraRaw.photoNotRaw);
    // Beauty and Effects are tabs of their own, and none says that it comes later.
    fireEvent.click(one('inspector-tab-beauty'));
    expect(marked('beauty-tab')).toHaveLength(1);
    fireEvent.click(one('inspector-tab-effects'));
    expect(marked('effects-tab')).toHaveLength(1);
    expect(marked('inspector-later')).toEqual([]);
    // The arrows go from tab to tab, and the photo stays where it is.
    one('inspector-tab-effects').focus();
    fireEvent.keyDown(one('inspector-tab-effects'), { key: 'ArrowRight' });
    expect(one('inspector-tab-file').getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(one('inspector-tab-file'));
    expect(card('p1').getAttribute('aria-current')).toBe('true');
  });

  it('tells in File of the photo and its media, and sets the rating, the flag and the label of the photos chosen', async () => {
    const engine = await mount();
    expect(one('file-name').textContent).toBe('beach.jpg');
    expect(one('file-size-pixels').textContent).toBe('6000 × 4000');
    expect(one('file-source-size').textContent).toBe('6000 × 4000');
    expect(one('file-codec').textContent).toBe('mjpeg');
    expect(one('file-depth').textContent).toBe('8-bit');
    expect(one('file-bytes').textContent).toBe('3.0 MB');
    expect(one('file-path').textContent).toBe('C:\\photos\\beach.jpg');
    expect(one('rating-3').getAttribute('aria-pressed')).toBe('true');
    expect(one('flag-pick').getAttribute('aria-pressed')).toBe('true');
    expect((one('label-select') as HTMLSelectElement).value).toBe('orange');
    fireEvent.click(one('rating-5'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', rating: 5 }] }]);
    // Two photos chosen: what they share is shown, and a setting goes to both, as one step.
    fireEvent.click(card('p2'), { ctrlKey: true });
    expect(one('file-chosen').textContent).toBe('2 selected');
    expect(one('file-name').textContent).toBe('dunes.jpg');
    expect(one('rating-5').getAttribute('aria-pressed')).toBe('true');
    expect(['none', 'pick', 'reject'].map(flag => one(`flag-${flag}`).getAttribute('aria-pressed'))).toEqual(['false', 'false', 'false']);
    fireEvent.click(one('flag-reject'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', flag: 'reject' }, { id: 'p2', flag: 'reject' }] }]);
    fireEvent.change(one('label-select'), { target: { value: 'navy' } });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', label: 'navy' }, { id: 'p2', label: 'navy' }] }]);
    fireEvent.change(one('label-select'), { target: { value: 'none' } });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', label: null }, { id: 'p2', label: null }] }]);
    // A setting that every photo chosen has already sends nothing.
    const sent = applied(engine.bridge).length;
    fireEvent.click(one('rating-5'));
    await settle();
    expect(applied(engine.bridge)).toHaveLength(sent);
    expect(engine.project().photos!.map(each => [each.id, each.rating, each.flag, each.label])).toEqual([
      ['p1', 5, 'reject', null], ['p2', 5, 'reject', null], ['p3', 0, 'reject', 'teal'],
    ]);
  });

  it('lists the versions of the current photo in File, and uses, adds and removes them', async () => {
    const versioned = photo('p1', 'm1', { versions: [newLook('Version 1'), newLook('Warm')], version: 1 });
    const engine = await mount(projectOf({ photos: [versioned, ...PHOTOS.slice(1)] }));
    const versions = () => marked('version').map(each => [each.querySelector('[data-test="version-choose"]')!.textContent, each.getAttribute('aria-current')]);
    expect(versions()).toEqual([['Version 1', null], ['Warm', 'true']]);
    expect(card('p1').querySelector('[data-test="photo-versions"]')!.textContent).toBe('V2/2');
    expect(marked('version-remove').map(each => (each as HTMLButtonElement).disabled)).toEqual([false, true]);
    fireEvent.click(marked('version-choose')[0]);
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'choose_version', photo: 'p1', index: 0 }]);
    expect(versions()).toEqual([['Version 1', 'true'], ['Warm', null]]);
    fireEvent.click(one('version-add'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'add_version', photo: 'p1' }, { op: 'set_version', photo: 'p1', index: 2, name: 'Version 2' }]);
    expect(versions()).toEqual([['Version 1', 'true'], ['Warm', null], ['Version 2', null]]);
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    fireEvent.click(marked('version-remove')[1]);
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'remove_version', photo: 'p1', index: 1 }]);
    expect(versions()).toEqual([['Version 1', 'true'], ['Version 2', null]]);
  });
});

describe('the keys of the Photo page', () => {
  it('rate with 0 to 5, flag with P, X and U, and label with 6 to 9, each the photos chosen', async () => {
    const engine = await mount();
    const sent: Op[][] = [];
    const tap = async (name: string, init: KeyboardEventInit = {}) => {
      const before = applied(engine.bridge).length;
      press(name, init);
      await settle();
      const now = applied(engine.bridge);
      sent.push(now.length > before ? now.at(-1)! : []);
    };
    await tap('4');
    await tap('0');
    await tap('x', { code: 'KeyX' });
    await tap('u', { code: 'KeyU' });
    await tap('p', { code: 'KeyP' });
    await tap('7');
    await tap('7');
    await tap('6');
    expect(sent).toEqual([
      [{ op: 'set_photos', photos: [{ id: 'p1', rating: 4 }] }],
      [{ op: 'set_photos', photos: [{ id: 'p1', rating: 0 }] }],
      [{ op: 'set_photos', photos: [{ id: 'p1', flag: 'reject' }] }],
      [{ op: 'set_photos', photos: [{ id: 'p1', flag: 'none' }] }],
      [{ op: 'set_photos', photos: [{ id: 'p1', flag: 'pick' }] }],
      [{ op: 'set_photos', photos: [{ id: 'p1', label: 'yellow' }] }],
      // Pressed again, a label is taken off, as Lightroom does.
      [{ op: 'set_photos', photos: [{ id: 'p1', label: null }] }],
      [{ op: 'set_photos', photos: [{ id: 'p1', label: 'orange' }] }],
    ]);
    // Several photos chosen: one operation for all of them.
    fireEvent.click(card('p2'));
    fireEvent.click(card('p3'), { shiftKey: true });
    await tap('2');
    expect(sent.at(-1)).toEqual([{ op: 'set_photos', photos: [{ id: 'p2', rating: 2 }, { id: 'p3', rating: 2 }] }]);
  });

  it('go along the filmstrip with the arrows, Home and End, choose a range with Shift and every photo with Ctrl+A', async () => {
    await mount();
    press('ArrowRight');
    expect(chosen()).toEqual(['p2']);
    expect(card('p2').getAttribute('aria-current')).toBe('true');
    press('ArrowRight', { shiftKey: true });
    expect(chosen()).toEqual(['p2', 'p3']);
    press('Home');
    expect(chosen()).toEqual(['p1']);
    press('End');
    press('ArrowRight');
    expect(chosen()).toEqual(['p3']);
    press('ArrowLeft');
    expect(chosen()).toEqual(['p2']);
    press('a', { ctrlKey: true });
    expect(chosen()).toEqual(['p1', 'p2', 'p3']);
    // Where the keyboard is on a photo, it goes with the current one.
    card('p2').focus();
    press('ArrowRight', {}, card('p2'));
    expect(document.activeElement).toBe(card('p3'));
    // In the LightBox they go along the photos that it shows.
    fireEvent.click(one('lightbox-toggle'));
    fireEvent.change(one('filter-flag'), { target: { value: 'reject' } });
    press('Home');
    expect(chosen('lightbox')).toEqual(['p3']);
  });

  it('undo and redo with Ctrl+Z and Ctrl+Shift+Z, take the photos chosen out of the album with Delete, and ask before taking them out of the project', async () => {
    const engine = await mount();
    press('5');
    await settle();
    expect(card('p1').querySelector('[data-test="photo-rating"]')!.textContent).toBe('★★★★★');
    press('z', { ctrlKey: true });
    await settle();
    expect(calls(engine.bridge, 'history.undo')).toHaveLength(1);
    expect(card('p1').querySelector('[data-test="photo-rating"]')!.textContent).toBe('★★★');
    press('z', { ctrlKey: true, shiftKey: true });
    await settle();
    expect(calls(engine.bridge, 'history.redo')).toHaveLength(1);
    expect(card('p1').querySelector('[data-test="photo-rating"]')!.textContent).toBe('★★★★★');
    fireEvent.click(row('Trip'));
    const before = applied(engine.bridge).length;
    press('Delete');
    await settle();
    expect(applied(engine.bridge)).toHaveLength(before);
    press('Delete', {}, card('p1'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'take_photos', album: 'l5', photos: ['p1'] }]);
    expect(shown()).toEqual(['p2']);
    fireEvent.click(one('album-all'));
    const sent = applied(engine.bridge).length;
    press('Delete');
    expect(marked('confirm-remove-words')).toHaveLength(0);
    press('Delete', {}, card('p1'));
    expect(one('confirm-remove-words').textContent).toBe(`${en.hint.studio.photoPage.removePhotos} (1)`);
    expect(applied(engine.bridge)).toHaveLength(sent);
    // While the question is asked, the keys are not the page's.
    press('4');
    await settle();
    expect(applied(engine.bridge)).toHaveLength(sent);
    fireEvent.click(one('confirm-remove'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'remove_photos', photos: ['p1'] }]);
    expect(shown()).toEqual(['p2', 'p3']);
  });

  it('are written in the button that takes the photos out as the system writes them, ⌫ on a Mac, where Backspace takes them out too, and Delete on Windows', async () => {
    const labels = en.label.studio.photoPage;
    (window as { clavilux?: unknown }).clavilux = { platform: 'darwin' };
    const engine = await mount();
    expect(button('remove-photos').title).toBe(`${labels.removePhotos} (⌫)`);
    fireEvent.click(row('Trip'));
    expect(button('remove-photos').title).toBe(`${labels.removeFromAlbum} (⌫)`);
    press('Backspace', {}, card('p1'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'take_photos', album: 'l5', photos: ['p1'] }]);
    cleanup();
    (window as { clavilux?: unknown }).clavilux = { platform: 'win32' };
    await mount();
    expect(button('remove-photos').title).toBe(`${labels.removePhotos} (Delete)`);
    fireEvent.click(row('Trip'));
    expect(button('remove-photos').title).toBe(`${labels.removeFromAlbum} (Delete)`);
  });

  it('are not taken while a name is written, nor from a field', async () => {
    const engine = await mount();
    fireEvent.click(one('album-new'));
    const field = within(one('album-new-field')).getByRole('textbox');
    for (const name of ['5', 'p', 'ArrowRight', 'Delete']) press(name, {}, field);
    await settle();
    expect(applied(engine.bridge)).toEqual([]);
    expect(chosen()).toEqual(['p1']);
    fireEvent.click(one('lightbox-toggle'));
    press('3', {}, one('filter-rating'));
    await settle();
    expect(applied(engine.bridge)).toEqual([]);
  });
});

describe('the words of the Photo page', () => {
  /** Every string of a catalogue, at any depth. */
  const strings = (value: unknown): string[] => (typeof value === 'string' ? [value]
    : value !== null && typeof value === 'object' ? Object.values(value).flatMap(strings) : []);

  it('are in every language, each said in that language', () => {
    for (const words of [zhCN, ja]) {
      expect(Object.keys(words.label.studio.photoPage)).toEqual(Object.keys(en.label.studio.photoPage));
      expect(Object.keys(words.hint.studio.photoPage)).toEqual(Object.keys(en.hint.studio.photoPage));
      const said = [...strings(words.label.studio.photoPage), ...strings(words.hint.studio.photoPage), words.label.studio.page.photo];
      const english = new Set([...strings(en.label.studio.photoPage), ...strings(en.hint.studio.photoPage), en.label.studio.page.photo]);
      expect(said.filter(each => each.trim() === '' || english.has(each))).toEqual([]);
    }
  });

  it.each([['Chinese', zhCN], ['Japanese', ja]] as const)('are those of the language of the page, in %s', async (_language, words) => {
    await mount(projectOf(), words);
    const labels = words.label.studio.photoPage;
    expect(document.querySelector('.studio-pages [data-test="page-photo"]')!.textContent).toBe(words.label.studio.page.photo);
    expect(one('album-all').textContent).toBe(labels.allPhotos);
    expect(one('viewer-fit').textContent).toBe(labels.fit);
    expect(within(one('photo-inspector')).getAllByRole('tab').map(each => each.textContent)).toEqual(
      [labels.tabs.raw, labels.tabs.photo, words.label.studio.photoTools.Beauty, labels.tabs.effects, labels.tabs.file]);
    expect(one('side-tab-layers').textContent).toBe(words.label.studio.photoTools.Layers);
    expect(card('p1').querySelector('[data-test="photo-label"]')!.getAttribute('aria-label')).toBe(labels.colors.orange);
    fireEvent.click(one('inspector-tab-raw'));
    expect(one('raw-tab-not-raw').textContent).toBe(words.hint.studio.cameraRaw.photoNotRaw);
    fireEvent.click(one('inspector-tab-file'));
    fireEvent.click(one('lightbox-toggle'));
    // Nothing of the page is said in English.
    const text = one('photo-page').textContent ?? '';
    const english = [...strings(en.label.studio.photoPage), ...strings(en.hint.studio.photoPage)];
    expect(english.filter(each => text.includes(each))).toEqual([]);
  });
});
describe('what the File tab and the order of an album work out', () => {
  it('sets what photos do not have, a title, a caption, keywords, a time or a place not written being none', () => {
    const plain = PHOTOS[1];
    expect(settingOps([plain], { title: '' })).toEqual([]);
    expect(settingOps([plain], { caption: '' })).toEqual([]);
    expect(settingOps([plain], { time: null, place: null })).toEqual([]);
    expect(settingOps([plain], { keywords: [] })).toEqual([]);
    expect(settingOps([plain, { ...plain, id: 'p7', title: 'Dawn' }], { title: 'Dawn' })).toEqual([{ op: 'set_photos', photos: [{ id: 'p2', title: 'Dawn' }] }]);
    const timed = { ...plain, time: { utc: 1, offset: 60 } };
    expect(settingOps([timed], { time: null })).toEqual([{ op: 'set_photos', photos: [{ id: 'p2', time: null }] }]);
    expect(settingOps([timed], { time: { utc: 1, offset: 60 } })).toEqual([]);
  });

  it('reads keywords as they are written, puts them on each photo that lacks them, and takes one from each that has it', () => {
    expect(parsedKeywords(' Kyoto, morning；Kyoto,, 海边 ')).toEqual(['Kyoto', 'morning', '海边']);
    expect(parsedKeywords('Café')).toEqual(['Café']);
    const sea = { ...PHOTOS[0], keywords: ['Sea'] };
    const sun = { ...PHOTOS[1], keywords: ['Sea', 'Sun'] };
    expect(keywordsOf([sea, sun])).toEqual([{ keyword: 'Sea', every: true }, { keyword: 'Sun', every: false }]);
    expect(addKeywordsOps([sea, sun], ['Sun', 'Trip'])).toEqual([{ op: 'set_photos', photos: [
      { id: 'p1', keywords: ['Sea', 'Sun', 'Trip'] }, { id: 'p2', keywords: ['Sea', 'Sun', 'Trip'] },
    ] }]);
    expect(addKeywordsOps([sun], ['Sun'])).toEqual([]);
    expect(removeKeywordOps([sea, sun], 'Sun')).toEqual([{ op: 'set_photos', photos: [{ id: 'p2', keywords: ['Sea'] }] }]);
    expect(removeKeywordOps([sea], 'Sun')).toEqual([]);
  });

  it('moves photos within an album by a place or to an end, and drops them before a photo or at its end', () => {
    const album: PhotoAlbum = { id: 'l1', name: 'A', photos: ['a', 'b', 'c', 'd'] };
    expect(moveWithin(album, ['c'], 'earlier')).toEqual({ op: 'move_photos', album: 'l1', photos: ['c'], at: 1 });
    expect(moveWithin(album, ['b', 'c'], 'later')).toEqual({ op: 'move_photos', album: 'l1', photos: ['b', 'c'], at: 2 });
    expect(moveWithin(album, ['d', 'b'], 'first')).toEqual({ op: 'move_photos', album: 'l1', photos: ['b', 'd'], at: 0 });
    expect(moveWithin(album, ['a'], 'last')).toEqual({ op: 'move_photos', album: 'l1', photos: ['a'], at: 3 });
    // Nothing moves: the first earlier, the last later, those at the start to it, photos that the album does not hold.
    expect([moveWithin(album, ['a'], 'earlier'), moveWithin(album, ['d'], 'later'), moveWithin(album, ['a', 'b'], 'first'), moveWithin(album, ['x'], 'last')])
      .toEqual([null, null, null, null]);
    expect(dropIntoAlbum(album, ['d'], 'b')).toEqual([{ op: 'move_photos', album: 'l1', photos: ['d'], at: 1 }]);
    expect(dropIntoAlbum(album, ['a'], null)).toEqual([{ op: 'move_photos', album: 'l1', photos: ['a'], at: 3 }]);
    expect(dropIntoAlbum(album, ['x'], 'c')).toEqual([{ op: 'put_photos', album: 'l1', photos: ['x'], at: 2 }]);
    expect(dropIntoAlbum(album, ['b', 'x'], 'd')).toEqual([
      { op: 'move_photos', album: 'l1', photos: ['b'], at: 2 }, { op: 'put_photos', album: 'l1', photos: ['x'], at: 3 },
    ]);
    expect([dropIntoAlbum(album, ['b'], 'b'), dropIntoAlbum(album, ['b'], 'c')]).toEqual([[], []]);
  });

  it('tells which still a photo shows and how a photo uses media', () => {
    const edited = { ...PHOTOS[0], live_video: 'm9', versions: [newLook('Version 1'), { ...newLook('Edit'), media: 'm4', live_video: 'm8' }], version: 1 };
    expect(pictureOf(edited)).toBe('m4');
    expect(pictureOf({ ...edited, version: 0 })).toBe('m1');
    expect(['m1', 'm4', 'm9', 'm8', 'm2'].map(media => mediaUse(edited, media))).toEqual(['photo', 'version', 'live', 'live', null]);
  });

  it('writes what a file says as cameras write it, and a time and a place', () => {
    expect([[1, 250], [10, 3000], [2, 1], [3, 2]].map(each => exposureText(each as [number, number]))).toEqual(['1/250 s', '1/300 s', '2 s', '1.5 s']);
    expect([apertureText(2.8), apertureText(8), focalText(35), focalText(6.86)]).toEqual(['f/2.8', 'f/8', '35 mm', '6.9 mm']);
    expect([cameraText('Canon', 'Canon EOS R6'), cameraText('FUJIFILM', 'X-T5'), cameraText(null, 'X'), cameraText('Leica', null)])
      .toEqual(['Canon EOS R6', 'FUJIFILM X-T5', 'X', 'Leica']);
    expect([offsetText(480), offsetText(-330), offsetText(0)]).toEqual(['UTC+08:00', 'UTC-05:30', 'UTC+00:00']);
    expect(takenText({ date: '2026-11-18T21:30:05.25', offset: 480 })).toBe('2026-11-18 21:30:05 UTC+08:00');
    expect(takenText({ date: '2026-11-18T21:30:05', offset: null })).toBe('2026-11-18 21:30:05');
    expect(timeText({ utc: 1_795_008_605, offset: 480 })).toBe('2026-11-18 21:30:05 UTC+08:00');
    expect(timeText({ utc: 1_795_008_605 })).toBe('2026-11-18 13:30:05 UTC');
    expect(placeText({ latitude: 31.24, longitude: -121.5, altitude: -12.5 })).toBe('31.24000, -121.50000, -12.5 m');
    expect(placeText({ latitude: -10.5, longitude: 20 })).toBe('-10.50000, 20.00000');
  });

  it('reads Alt with the arrows, Home and End as moves within the album', () => {
    expect(['ArrowLeft', 'ArrowRight', 'Home', 'End'].map(name => photoKey(key({ key: name, alt: true })))).toEqual(
      ['earlier', 'later', 'first', 'last'].map(to => ({ kind: 'reorder', to })));
    expect(photoKey(key({ key: 'ArrowLeft', alt: true, shift: true }))).toBeNull();
    expect(photoKey(key({ key: 'ArrowLeft', alt: true, ctrl: true }))).toBeNull();
  });

  it('reads R as the crop tool and the backslash as the comparison, as Lightroom does', () => {
    expect(photoKey(key({ key: 'r', code: 'KeyR' }))).toEqual({ kind: 'crop' });
    // By where it lies, on a layout that types another letter there.
    expect(photoKey(key({ key: 'к', code: 'KeyR' }))).toEqual({ kind: 'crop' });
    expect(photoKey(key({ key: '\\', code: 'Backslash' }))).toEqual({ kind: 'compare' });
    expect(photoKey(key({ key: 'r', ctrl: true }))).toBeNull();
    expect(photoKey(key({ key: 'R', shift: true, code: 'KeyR' }))).toBeNull();
    expect(photoKey(key({ key: 'r', repeat: true }))).toBeNull();
  });

  it('reads a time set by hand from a date, a clock and its offset, and a place from its fields, each within its bounds', () => {
    expect(timeOf('2026-11-18T21:30:05', 480)).toEqual({ utc: 1_795_008_605, offset: 480 });
    expect(timeOf('2026-11-18T13:30', null)).toEqual({ utc: 1_795_008_600 });
    expect(timeOf('0001-01-01T00:00:00', null)).toEqual({ utc: -62_135_596_800 });
    expect(timeOf('9999-12-31T23:59:59', null)).toEqual({ utc: 253_402_300_799 });
    // An hour east of UTC, the first second of the year 1 is before the first that a photo takes.
    expect(timeOf('0001-01-01T00:00:00', 60)).toBeNull();
    for (const [clock, offset] of [['2026-02-30T10:00', null], ['2026-11-18', null], ['2026-11-18T10:00', 1081], ['2026-11-18T10:00', 7.5]] as const) {
      expect(timeOf(clock, offset)).toBeNull();
    }
    expect(clockOf({ utc: 1_795_008_605, offset: 480 })).toBe('2026-11-18T21:30:05');
    expect(clockOf({ utc: 1_795_008_605 })).toBe('2026-11-18T13:30:05');
    expect(clockOf({ utc: -62_135_596_800 })).toBe('0001-01-01T00:00:00');
    expect(clockOfExif('2026-11-18T21:30:05.25')).toBe('2026-11-18T21:30:05');
    expect(placeOf('48.8566', '2.3522', '')).toEqual({ latitude: 48.8566, longitude: 2.3522 });
    expect(placeOf(' -33,9 ', '151.2', '-12.5')).toEqual({ latitude: -33.9, longitude: 151.2, altitude: -12.5 });
    for (const [north, east, height] of [['91', '0', ''], ['0', '-180.5', ''], ['', '0', ''], ['0', '0', '1000001'], ['0', 'east', '']]) {
      expect(placeOf(north, east, height)).toBeNull();
    }
    expect([OFFSETS[0], OFFSETS.at(-1), OFFSETS.length, OFFSETS.includes(0), OFFSETS.includes(330)]).toEqual([-1080, 1080, 145, true, true]);
  });

  it('tells a look apart by the facts of the still that it shows and by the colour management of the project', () => {
    const shown = photo('p1', 'm1');
    const [beach] = MEDIA;
    const video = beach.facts.video!;
    const base = lookKey(shown, beach, 'yrgb');
    expect(lookKey(shown, beach, 'yrgb')).toBe(base);
    expect(lookKey(shown, beach, 'aces')).not.toBe(base);
    for (const other of [
      { ...beach, facts: { ...beach.facts, video: { ...video, rotation: 90 } } },
      { ...beach, facts: { ...beach.facts, video: { ...video, mirror: true } } },
      { ...beach, facts: { ...beach.facts, video: { ...video, width: 3000 } } },
      { ...beach, identity: { ...beach.identity, modified_us: 1 } },
    ]) expect(lookKey(shown, other, 'yrgb')).not.toBe(base);
  });
});

describe('the time and the place set by hand', () => {
  it('sets the time by a date, a clock and its offset, and the place by its numbers, from what the file says, refusing what is out of bounds', async () => {
    const engine = await mount(projectOf(), en, { m1: BEACH_EXIF });
    fireEvent.click(one('photo-time-set'));
    // A browser may write the seconds of the clock with their thousandths.
    expect((one('set-time-clock') as HTMLInputElement).value).toMatch(/^2026-11-18T21:30:05(\.000)?$/);
    expect((one('set-time-offset') as HTMLSelectElement).value).toBe('480');
    fireEvent.change(one('set-time-clock'), { target: { value: '2026-11-19T08:00:30' } });
    fireEvent.change(one('set-time-offset'), { target: { value: '-300' } });
    fireEvent.click(one('set-time-save'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', time: { utc: Date.UTC(2026, 10, 19, 13, 0, 30) / 1000, offset: -300 } }] }]);
    expect(marked('set-time')).toEqual([]);
    expect(one('photo-time').dataset.source).toBe('hand');
    // Now it starts from what is set by hand. A clock with no day is refused and sets nothing.
    fireEvent.click(one('photo-time-set'));
    expect((one('set-time-clock') as HTMLInputElement).value).toMatch(/^2026-11-19T08:00:30(\.000)?$/);
    expect((one('set-time-offset') as HTMLSelectElement).value).toBe('-300');
    fireEvent.change(one('set-time-clock'), { target: { value: '' } });
    const count = applied(engine.bridge).length;
    fireEvent.click(one('set-time-save'));
    expect(one('set-time-wrong').textContent).toBe(en.hint.studio.photoPage.timeInvalid);
    expect(applied(engine.bridge)).toHaveLength(count);
    fireEvent.keyDown(one('set-time-clock'), { key: 'Escape' });
    expect(marked('set-time')).toEqual([]);
    // The place, from the file's, within its bounds, set with Enter.
    fireEvent.click(one('photo-place-set'));
    expect(['set-place-latitude', 'set-place-longitude', 'set-place-altitude'].map(name => (one(name) as HTMLInputElement).value))
      .toEqual(['31.24', '121.471667', '-12.5']);
    fireEvent.change(one('set-place-latitude'), { target: { value: '91' } });
    fireEvent.click(one('set-place-save'));
    expect(one('set-place-wrong').textContent).toBe(en.hint.studio.photoPage.placeInvalid);
    expect(applied(engine.bridge)).toHaveLength(count);
    fireEvent.change(one('set-place-latitude'), { target: { value: '48.8566' } });
    fireEvent.change(one('set-place-longitude'), { target: { value: '2.3522' } });
    fireEvent.change(one('set-place-altitude'), { target: { value: '' } });
    fireEvent.keyDown(one('set-place-altitude'), { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', place: { latitude: 48.8566, longitude: 2.3522 } }] }]);
    expect(one('photo-place-value').textContent).toBe('48.85660, 2.35220');
    expect(marked('set-place')).toEqual([]);
  });

  it('starts empty where neither the photo nor its file says, with the offset not known', async () => {
    await mount();
    fireEvent.click(one('photo-time-set'));
    expect((one('set-time-clock') as HTMLInputElement).value).toBe('');
    expect((one('set-time-offset') as HTMLSelectElement).value).toBe('');
    fireEvent.click(one('set-time-cancel'));
    fireEvent.click(one('photo-place-set'));
    expect((one('set-place-latitude') as HTMLInputElement).value).toBe('');
  });
});

describe('the File tab and what the file says', () => {
  it('says what the EXIF of the file of the photo says, asks for each file once, and says where a file has none or cannot be read', async () => {
    const engine = await mount(projectOf(), en, { m1: BEACH_EXIF, m3: 'fail' });
    expect(calls(engine.bridge, 'media.metadata')).toEqual([{ id: 'm1' }]);
    const text = (name: string) => one(name).textContent;
    expect(['exif-camera', 'exif-lens', 'exif-exposure', 'exif-aperture', 'exif-focal', 'exif-iso'].map(text)).toEqual([
      'Clavilux Optics Model One', '35mm F1.4', '1/250 s', 'f/2.8', '35 mm', '400',
    ]);
    expect(one('photo-time').dataset.source).toBe('file');
    expect(text('photo-time-value')).toBe('2026-11-18 21:30:05 UTC+08:00');
    expect(text('photo-time-source')).toBe('From the file');
    expect(text('photo-place-value')).toBe('31.24000, 121.47167, -12.5 m');
    expect(marked('photo-time-reset')).toEqual([]);
    // A file without EXIF.
    fireEvent.click(card('p2'));
    await settle();
    expect(text('metadata-none')).toBe(en.hint.studio.photoPage.noExif);
    expect(one('photo-time').dataset.source).toBe('none');
    expect(text('photo-time-value')).toBe('—');
    // One that cannot be read.
    fireEvent.click(card('p3'));
    await settle();
    expect(text('metadata-failed')).toBe(en.hint.studio.photoPage.metadataFailed);
    // Back at the first, its file is not asked again.
    fireEvent.click(card('p1'));
    await settle();
    expect(calls(engine.bridge, 'media.metadata')).toEqual([{ id: 'm1' }, { id: 'm2' }, { id: 'm3' }]);
    expect(text('exif-iso')).toBe('400');
  });

  it('marks a time and a place set by hand, which win over the file, and gives the photo those of the file again', async () => {
    const set = photo('p1', 'm1', {
      rating: 3, flag: 'pick', label: 'orange', time: { utc: 1_795_000_000, offset: 60 }, place: { latitude: 48.85837, longitude: 2.29448 },
    });
    const engine = await mount(projectOf({ photos: [set, ...PHOTOS.slice(1)] }), en, { m1: BEACH_EXIF });
    expect(one('photo-time').dataset.source).toBe('hand');
    expect(one('photo-time-value').textContent).toBe(timeText({ utc: 1_795_000_000, offset: 60 }));
    expect(one('photo-time-source').textContent).toBe('Set by hand');
    expect(one('photo-time-file').textContent).toBe('2026-11-18 21:30:05 UTC+08:00');
    expect(one('photo-place-value').textContent).toBe('48.85837, 2.29448');
    expect(one('photo-place-file').textContent).toBe('31.24000, 121.47167, -12.5 m');
    fireEvent.click(one('photo-time-reset'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', time: null }] }]);
    expect(one('photo-time').dataset.source).toBe('file');
    expect(marked('photo-time-reset')).toEqual([]);
    fireEvent.click(one('photo-place-reset'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', place: null }] }]);
    expect(one('photo-place-value').textContent).toBe('31.24000, 121.47167, -12.5 m');
  });

  it('gives the photos chosen a title and a caption as they are written, and keywords as chips', async () => {
    const engine = await mount(projectOf({ photos: [PHOTOS[0], { ...PHOTOS[1], keywords: ['Sea'], title: 'Shore' }, PHOTOS[2]] }));
    const field = (name: string) => one(name) as HTMLInputElement;
    fireEvent.change(field('photo-title'), { target: { value: '  Dawn ' } });
    fireEvent.keyDown(field('photo-title'), { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', title: 'Dawn' }] }]);
    expect(field('photo-title').value).toBe('Dawn');
    // Esc puts back what it was, and a field left as it was sends nothing.
    fireEvent.change(field('photo-title'), { target: { value: 'Dusk' } });
    fireEvent.keyDown(field('photo-title'), { key: 'Escape' });
    expect(field('photo-title').value).toBe('Dawn');
    fireEvent.blur(field('photo-title'));
    expect(applied(engine.bridge)).toHaveLength(1);
    // A caption is given as the field is left: Enter is a new line there.
    expect(field('photo-caption').tagName).toBe('TEXTAREA');
    fireEvent.change(field('photo-caption'), { target: { value: 'Low tide.' } });
    fireEvent.keyDown(field('photo-caption'), { key: 'Enter' });
    expect(applied(engine.bridge)).toHaveLength(1);
    fireEvent.blur(field('photo-caption'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', caption: 'Low tide.' }] }]);
    // Keywords, several at once; the cross of a chip takes one away, Backspace in the empty field the last.
    fireEvent.change(field('keyword-input'), { target: { value: 'Kyoto, morning' } });
    fireEvent.keyDown(field('keyword-input'), { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', keywords: ['Kyoto', 'morning'] }] }]);
    const chips = () => marked('keyword').map(each => [each.querySelector('.photo-keyword-text')!.textContent, each.dataset.partial ?? null]);
    expect(chips()).toEqual([['Kyoto', null], ['morning', null]]);
    expect(field('keyword-input').value).toBe('');
    fireEvent.click(marked('keyword-remove')[0]);
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', keywords: ['morning'] }] }]);
    fireEvent.keyDown(field('keyword-input'), { key: 'Backspace' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', keywords: [] }] }]);
    expect(marked('keyword')).toEqual([]);
    // Two photos chosen: what only one has is marked, a keyword goes on each, a title written goes to both.
    fireEvent.click(card('p2'), { ctrlKey: true });
    expect(chips()).toEqual([['Sea', 'true']]);
    expect(field('photo-title').value).toBe('');
    expect(field('photo-title').placeholder).toBe('Mixed');
    fireEvent.change(field('keyword-input'), { target: { value: 'Trip' } });
    fireEvent.keyDown(field('keyword-input'), { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', keywords: ['Trip'] }, { id: 'p2', keywords: ['Sea', 'Trip'] }] }]);
    expect(chips()).toEqual([['Trip', null], ['Sea', 'true']]);
    fireEvent.change(field('photo-title'), { target: { value: 'Coast' } });
    fireEvent.keyDown(field('photo-title'), { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_photos', photos: [{ id: 'p1', title: 'Coast' }, { id: 'p2', title: 'Coast' }] }]);
    // What the engine refuses of them is said in the words of the page.
    engine.refuse({ reason: 'out_of_range', what: 'keywords' });
    fireEvent.change(field('keyword-input'), { target: { value: 'Again' } });
    fireEvent.keyDown(field('keyword-input'), { key: 'Enter' });
    await settle();
    expect(one('problem-said').textContent).toBe(en.hint.studio.photoPage.keywordsRefused);
  });

  it('renames versions, marks those that start from another file or play a video of their own, and shows the picture of the current one', async () => {
    const edited = photo('p1', 'm1', {
      live_video: 'm9', versions: [newLook('Version 1'), { ...newLook('Apple 编辑'), media: 'm4', live_video: 'm9' }], version: 1,
    });
    const engine = fakeEngine(projectOf({ photos: [edited, ...PHOTOS.slice(1)] }));
    // The engine cannot draw it: the still that its current version starts from is shown in its place.
    engine.drawsNot(['p1']);
    render(<Studio cwd="F:/photos" engine={{ ...engine, native: true }} language="en" onClose={() => {}} />);
    await settle();
    fireEvent.click(document.querySelector('.studio-pages [data-test="page-photo"]')!);
    await settle();
    const src = (element: Element) => element.querySelector('img')!.getAttribute('src');
    // The version starts from night.png: that is the picture shown, and the name is that of the photo's own file.
    expect(src(card('p1'))).toBe('data:image/png;base64,m4-90');
    expect(card('p1').getAttribute('aria-label')).toBe('beach.jpg');
    expect(src(one('photo-viewer'))).toBe('data:image/png;base64,m4-270');
    expect(one('file-name').textContent).toBe('beach.jpg');
    expect(one('file-size-pixels').textContent).toBe('4000 × 6000');
    expect(card('p1').querySelector('[data-test="photo-live"]')!.textContent).toBe('Live');
    expect(one('file-live').textContent).toBe('Live');
    expect(one('version-file').textContent).toBe('night.png');
    expect(one('version-live').textContent).toBe('Live');
    fireEvent.click(marked('version-rename')[0]);
    const name = within(marked('version')[0]).getByRole('textbox');
    fireEvent.change(name, { target: { value: 'Original' } });
    fireEvent.keyDown(name, { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'set_version', photo: 'p1', index: 0, name: 'Original' }]);
    expect(marked('version-choose').map(each => each.textContent)).toEqual(['Original', 'Apple 编辑']);
    // The own version of the photo shows its own picture again; drawn by the engine, its thumbnail is asked for again.
    fireEvent.click(marked('version-choose')[0]);
    await settle();
    expect(src(card('p1'))).toBe('data:image/png;base64,m1-90');
    engine.drawsNot([]);
    fireEvent.click(marked('version-choose')[1]);
    await settle();
    expect(src(card('p1'))).toBe('data:image/png;base64,p1-v1-90');
  });
});

describe('the order of the photos of an album', () => {
  const inOrder = () => projectOf({ albums: [{ ...ALBUMS[0], photos: ['p1', 'p2', 'p3'] }, ...ALBUMS.slice(1)] });

  it('moves the photos chosen a place earlier or later, or to an end, by Alt with the arrows and by the buttons of the bar', async () => {
    const engine = await mount(inOrder());
    // All Photos keeps the order of the project: nothing moves.
    expect([button('move-earlier').disabled, button('move-later').disabled]).toEqual([true, true]);
    press('ArrowRight', { altKey: true });
    await settle();
    expect(applied(engine.bridge)).toEqual([]);
    fireEvent.click(row('Trip'));
    expect([button('move-earlier').disabled, button('move-later').disabled]).toEqual([true, false]);
    press('ArrowRight', { altKey: true });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_photos', album: 'l5', photos: ['p1'], at: 1 }]);
    expect(shown()).toEqual(['p2', 'p1', 'p3']);
    expect(chosen()).toEqual(['p1']);
    press('End', { altKey: true });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_photos', album: 'l5', photos: ['p1'], at: 2 }]);
    expect(shown()).toEqual(['p2', 'p3', 'p1']);
    expect(button('move-later').disabled).toBe(true);
    fireEvent.click(one('move-earlier'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_photos', album: 'l5', photos: ['p1'], at: 1 }]);
    // Several chosen come together, in the order of the album.
    fireEvent.click(card('p3'));
    fireEvent.click(card('p2'), { ctrlKey: true });
    press('Home', { altKey: true });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_photos', album: 'l5', photos: ['p2', 'p3'], at: 0 }]);
    expect(shown()).toEqual(['p2', 'p3', 'p1']);
    // One undo takes a move back.
    press('z', { ctrlKey: true });
    await settle();
    expect(shown()).toEqual(['p2', 'p1', 'p3']);
  });

  it('writes the keys that move the photos as the system does, Alt+← on Windows and ⌥← on a Mac, in the buttons and in the list of keys', async () => {
    const labels = en.label.studio.photoPage;
    (window as { clavilux?: unknown }).clavilux = { platform: 'darwin' };
    await mount(inOrder());
    expect([button('move-earlier').title, button('move-later').title]).toEqual([`${labels.moveEarlier} (⌥←)`, `${labels.moveLater} (⌥→)`]);
    const keys = document.querySelector<HTMLElement>('.photo-keys')!.title;
    expect(keys).toContain('the arrow keys move along the filmstrip, ⌥ with the arrow keys moves the selected photos within the album');
    expect(keys).toContain('⇧⌘C copies its settings');
    expect(keys).not.toMatch(/Alt|Ctrl/);
    cleanup();
    (window as { clavilux?: unknown }).clavilux = { platform: 'win32' };
    await mount(inOrder());
    expect([button('move-earlier').title, button('move-later').title]).toEqual([`${labels.moveEarlier} (Alt+←)`, `${labels.moveLater} (Alt+→)`]);
    expect(document.querySelector<HTMLElement>('.photo-keys')!.title).toContain('Alt with the arrow keys moves the selected photos within the album');
    // Each language takes the key that is held as the system writes it.
    expect(zhCN.hint.studio.photoPage.keys('⌥', '⇧⌘C', '⇧⌘V', '⇧⌘S', '⇧⌘E')).toContain('，⌥ 加方向键在相册内移动选中的照片，');
    expect(ja.hint.studio.photoPage.keys('⌥', '⇧⌘C', '⇧⌘V', '⇧⌘S', '⇧⌘E')).toContain('、⌥ と矢印キーで選んだ写真をアルバム内で移動し、');
  });

  it('moves photos dragged on the filmstrip of an album before the photo that they are let go on, or to its end', async () => {
    const engine = await mount(inOrder());
    fireEvent.click(row('Trip'));
    drag(card('p3'), card('p1'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_photos', album: 'l5', photos: ['p3'], at: 0 }]);
    expect(shown()).toEqual(['p3', 'p1', 'p2']);
    // Beyond the last photo: at the end.
    const dataTransfer = carrier();
    fireEvent.dragStart(card('p3'), { dataTransfer });
    fireEvent.dragOver(one('filmstrip'), { dataTransfer });
    fireEvent.drop(one('filmstrip'), { dataTransfer });
    await settle();
    expect(last(engine.bridge)).toEqual([{ op: 'move_photos', album: 'l5', photos: ['p3'], at: 2 }]);
    expect(shown()).toEqual(['p1', 'p2', 'p3']);
    // Let go on itself, nothing; in All Photos the filmstrip takes no drop.
    const sent = applied(engine.bridge).length;
    drag(card('p3'), card('p3'));
    await settle();
    fireEvent.click(one('album-all'));
    drag(card('p2'), card('p1'));
    await settle();
    expect(applied(engine.bridge)).toHaveLength(sent);
  });
});

describe('media that a photo uses, in the media pool', () => {
  const edited = photo('p1', 'm1', { live_video: 'm9', versions: [newLook('Version 1'), { ...newLook('Edit'), media: 'm4' }] });

  it.each([
    ['m1', 'p1', en.hint.studio.mediaPhoto],
    ['m4', 'p1', en.hint.studio.mediaVersion],
    ['m9', 'p1', en.hint.studio.mediaLive],
    ['m2', 'c7', en.hint.studio.mediaUsed],
  ])('says why %s is kept when %s uses it', async (media, by, said) => {
    const call = vi.fn(async (): Promise<EngineAnswer> => ({
      ok: false, error: { code: -32001, message: `media ${media} is used by ${by}`, data: { reason: 'in_use', what: 'media', id: media, by } },
    }));
    render(<MediaPool media={MEDIA} bins={[]} timelines={[]} proxies={{}} loaded={null} bridge={{ call, onEvent: () => () => {} }} session={1}
      onImport={() => {}} onLoad={() => {}} onMakeAgain={() => {}} photos={[edited]} />);
    const item = document.querySelector<HTMLElement>(`[data-media="${media}"]`)!;
    fireEvent.click(item);
    fireEvent.keyDown(item, { key: 'Delete' });
    await settle();
    if (by === 'c7') expect(call).toHaveBeenCalledWith('transaction.apply', { ops: [{ op: 'remove_media', id: media }] }, { expectedSession: 1 });
    else expect(call).not.toHaveBeenCalled();
    expect(screen.getByRole('alert').textContent).toContain(said);
  });

  it('says it in every language', () => {
    for (const words of [zhCN, ja]) {
      for (const key of ['mediaPhoto', 'mediaVersion', 'mediaLive'] as const) {
        expect(words.hint.studio[key]).not.toBe(en.hint.studio[key]);
        expect(words.hint.studio[key].trim()).not.toBe('');
      }
    }
  });
});

/**
 * The studio on the Photo page with the imports of photos of a shell, in English or in the words given: each import answers when
 * the test says (`finish`).
 */
async function withImports(words: Messages = en) {
  const engine = fakeEngine(projectOf());
  let answer: (value: EngineAnswer<PhotoImported | null>) => void = () => {};
  const waiting = () => new Promise<EngineAnswer<PhotoImported | null>>((resolve) => { answer = resolve; });
  const importAppleLibrary = vi.fn(waiting);
  const importPhotoFolder = vi.fn(waiting);
  const cancelPhotoImport = vi.fn(async () => true);
  Object.assign(engine.bridge, { importAppleLibrary, importPhotoFolder, cancelPhotoImport });
  const studio = <Studio cwd="F:/photos" engine={{ ...engine, native: true }} language="en" onClose={() => {}} />;
  render(words === en ? studio : <Words.Provider value={words}>{studio}</Words.Provider>);
  await settle();
  fireEvent.click(document.querySelector('.studio-pages [data-test="page-photo"]')!);
  await settle();
  return {
    engine, importAppleLibrary, importPhotoFolder, cancelPhotoImport,
    finish: async (value: EngineAnswer<PhotoImported | null>) => {
      answer(value);
      await settle();
    },
  };
}

/** What a folder's import did: twelve photos added, and six left out, four of them listed. */
const IMPORTED: PhotoImported = {
  photos: 12, already: 3, videos: 2, albums: 4, steps: 2,
  left_out: [
    { name: 'IMG_0001.HEIC', reason: 'the original is in iCloud only', kind: 'icloud' },
    { name: 'clip.mov', reason: 'no still picture', kind: 'not_still' },
    { name: '/Users/me/Pictures/a.jpg', reason: 'kept on the Mac outside the library', kind: 'referenced' },
    { name: 'IMG_0002.HEIC', reason: 'the original is in iCloud only', kind: 'icloud' },
  ],
  left_out_count: 6, notes: ['2 bursts: the frames that Photos shows were taken'], notes_count: 1,
};

describe('the import of photos', () => {
  it('has no commands where the shell cannot import, as in a browser', async () => {
    await mount();
    expect(marked('photo-import')).toEqual([]);
    expect(marked('import-library')).toEqual([]);
  });

  it('imports an Apple Photos library with its options, says how far it has come, and stops it', async () => {
    const shell = await withImports();
    fireEvent.click(one('import-library'));
    expect(one('import-start').textContent).toBe('Choose library…');
    fireEvent.click(one('import-hidden'));
    fireEvent.click(one('import-people'));
    fireEvent.click(one('import-start'));
    await settle();
    expect(shell.importAppleLibrary).toHaveBeenCalledWith({ language: 'en', hidden: true, people: true });
    expect(one('import-phase').textContent).toBe('Choose the source in the file dialog…');
    expect([button('import-library').disabled, button('import-folder').disabled]).toEqual([true, true]);
    shell.engine.event({ kind: 'photo-import', session: 1, phase: 'photos', done: 3, total: 10 });
    expect(one('import-phase').textContent).toBe('Adding photos');
    expect(one('import-count').textContent).toBe('3 / 10');
    // What another engine's import says is not this one's.
    shell.engine.event({ kind: 'photo-import', session: 2, phase: 'order', done: 1, total: 1 });
    expect(one('import-phase').textContent).toBe('Adding photos');
    fireEvent.click(one('import-cancel'));
    expect(shell.cancelPhotoImport).toHaveBeenCalledOnce();
    await shell.finish({ ok: true, result: { cancelled: true } });
    expect(marked('import-progress')).toEqual([]);
    expect(one('import-cancelled').textContent).toBe(en.hint.studio.photoPage.photoImportStopped);
    fireEvent.click(one('import-close'));
    expect(marked('import-summary')).toEqual([]);
  });

  it('imports a folder, and says what it did: how many it added, and what it left out grouped by why', async () => {
    const shell = await withImports();
    fireEvent.click(one('import-folder'));
    expect((one('import-albums') as HTMLInputElement).checked).toBe(true);
    fireEvent.click(one('import-albums'));
    fireEvent.click(one('import-start'));
    await settle();
    expect(shell.importPhotoFolder).toHaveBeenCalledWith({ language: 'en', albums: false });
    await shell.finish({ ok: true, result: IMPORTED });
    expect(['imported-photos', 'imported-already', 'imported-videos', 'imported-albums', 'imported-left-out'].map(name => one(name).textContent))
      .toEqual(['12', '3', '2', '4', '6']);
    const groups = marked('left-out');
    // What the user can do something about comes first: originals in iCloud alone, then files elsewhere on the Mac.
    expect(groups.map(each => each.dataset.kind)).toEqual(['icloud', 'referenced', 'not_still']);
    const said = en.hint.studio.photoPage.leftOut;
    expect(groups.map(each => each.querySelector('[data-test="left-out-why"]')!.textContent)).toEqual([said.icloud, said.referenced, said.not_still]);
    expect(said.icloud).toMatch(/Download Originals to this Mac/);
    expect(said.referenced).toMatch(/Locate them/);
    expect(groups.map(each => each.querySelector('[data-test="left-out-count"]')!.textContent)).toEqual(['2', '1', '1']);
    expect([...groups[0].querySelectorAll('[data-test="left-out-name"]')].map(each => [each.textContent, each.getAttribute('title')])).toEqual([
      ['IMG_0001.HEIC', 'the original is in iCloud only'], ['IMG_0002.HEIC', 'the original is in iCloud only'],
    ]);
    expect(groups.map(each => (each as HTMLDetailsElement).open)).toEqual([true, true, false]);
    // Six were left out and four are listed.
    expect(one('left-out-more').textContent).toBe('+2');
    expect(one('import-notes').textContent).toContain('2 bursts');
  });

  it('says on a Mac what to do of what it left out there, with nothing copied to another computer', async () => {
    (window as { clavilux?: unknown }).clavilux = { platform: 'darwin' };
    const shell = await withImports();
    fireEvent.click(one('import-library'));
    fireEvent.click(one('import-start'));
    await settle();
    await shell.finish({ ok: true, result: IMPORTED });
    const said = en.hint.studio.photoPage;
    const why = marked('left-out').map(each => each.querySelector('[data-test="left-out-why"]')!.textContent);
    expect(why).toEqual([said.leftOutMac.icloud, said.leftOutMac.referenced, said.leftOut.not_still]);
    expect(said.leftOutMac.icloud).toMatch(/Download Originals to this Mac.*import the library again/);
    // A file kept outside the library is imported where it lies: one is left out only where it is not there, or where a folder
    // on the way to it cannot be read.
    expect(said.leftOutMac.referenced).toMatch(/not where it says they are or are in a folder that cannot be read.*get permission to read that folder, then import the library again, or locate them and import their folder/);
    expect(why.join(' ')).not.toMatch(/copy|this computer/);
  });

  it('keeps saying how far an import has come while another page is shown, and what it did or why it failed once the page is shown again', async () => {
    const shell = await withImports();
    const showPage = async (page: 'media' | 'photo') => {
      fireEvent.click(document.querySelector(`.studio-pages [data-test="page-${page}"]`)!);
      await settle();
    };
    fireEvent.click(one('import-folder'));
    fireEvent.click(one('import-start'));
    await settle();
    shell.engine.event({ kind: 'photo-import', session: 1, phase: 'photos', done: 2, total: 8 });
    expect(one('import-count').textContent).toBe('2 / 8');
    await showPage('media');
    expect(marked('photo-import')).toEqual([]);
    shell.engine.event({ kind: 'photo-import', session: 1, phase: 'videos', done: 5, total: 8 });
    await showPage('photo');
    expect(one('import-phase').textContent).toBe('Adding live videos');
    expect(one('import-count').textContent).toBe('5 / 8');
    expect(button('import-folder').disabled).toBe(true);
    // It ends while the page is away.
    await showPage('media');
    await shell.finish({ ok: true, result: IMPORTED });
    await showPage('photo');
    expect(one('imported-photos').textContent).toBe('12');
    fireEvent.click(one('import-close'));
    fireEvent.click(one('import-library'));
    fireEvent.click(one('import-start'));
    await settle();
    await showPage('media');
    await shell.finish({ ok: false, error: { code: null, message: 'Photos are being imported into this project already.', data: null } });
    await showPage('photo');
    expect(one('problem-said').textContent).toBe(en.hint.studio.photoPage.photoImportFailed);
    expect([marked('import-progress'), marked('import-summary')]).toEqual([[], []]);
  });

  it('says when the photos could not be imported, and nothing where nothing was chosen', async () => {
    const shell = await withImports();
    fireEvent.click(one('import-library'));
    fireEvent.click(one('import-start'));
    await shell.finish({ ok: true, result: null });
    expect([marked('import-progress'), marked('import-summary')]).toEqual([[], []]);
    expect(button('import-library').disabled).toBe(false);
    fireEvent.click(one('import-library'));
    fireEvent.click(one('import-start'));
    await shell.finish({ ok: false, error: { code: null, message: 'Photos are being imported into this project already.', data: null } });
    expect(one('problem-said').textContent).toBe(en.hint.studio.photoPage.photoImportFailed);
    expect(marked('import-progress')).toEqual([]);
  });

  it.each([['Chinese', zhCN], ['Japanese', ja]] as const)('says what it left out in the language of the page, in %s', async (_language, words) => {
    const shell = await withImports(words);
    expect(one('import-library').textContent).toBe(words.label.studio.photoPage.importLibrary);
    fireEvent.click(one('import-folder'));
    fireEvent.click(one('import-start'));
    await shell.finish({ ok: true, result: IMPORTED });
    expect(marked('left-out').map(each => each.querySelector('[data-test="left-out-why"]')!.textContent)).toEqual(
      (['icloud', 'referenced', 'not_still'] as const).map(kind => words.hint.studio.photoPage.leftOut[kind]));
    expect(words.hint.studio.photoPage.leftOut.icloud).not.toBe(en.hint.studio.photoPage.leftOut.icloud);
  });
});

describe('the Photo tab, the settings and the export of the page', () => {
  it('takes the keys of copying, pasting and syncing settings and of the export, with Ctrl and Shift', () => {
    expect(photoKey(key({ key: 'C', code: 'KeyC', ctrl: true, shift: true }))).toEqual({ kind: 'copySettings' });
    expect(photoKey(key({ key: 'V', code: 'KeyV', ctrl: true, shift: true }))).toEqual({ kind: 'pasteSettings' });
    expect(photoKey(key({ key: 'S', code: 'KeyS', ctrl: true, shift: true }))).toEqual({ kind: 'syncSettings' });
    expect(photoKey(key({ key: 'E', code: 'KeyE', ctrl: true, shift: true }))).toEqual({ kind: 'export' });
    // Without Shift they are none of these; held down, none either.
    expect(photoKey(key({ key: 'c', code: 'KeyC', ctrl: true }))).toBeNull();
    expect(photoKey(key({ key: 'V', code: 'KeyV', ctrl: true, shift: true, repeat: true }))).toBeNull();
  });

  it('moves a slider of the Photo tab of the photos chosen by set_photo_basic', async () => {
    const engine = await mount();
    fireEvent.click(card('p2'), { ctrlKey: true });
    fireEvent.click(one('inspector-tab-photo'));
    const field = one('basic-value-exposure') as HTMLInputElement;
    expect(field.value).toBe('0.00');
    field.focus();
    fireEvent.change(field, { target: { value: '0.75' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await settle();
    expect(last(engine.bridge)).toEqual([
      { edit: 'set_photo_basic', photo: 'p1', settings: { exposure: 0.75 } },
      { edit: 'set_photo_basic', photo: 'p2', settings: { exposure: 0.75 } },
    ]);
  });

  it('copies the settings of the current photo and pastes them onto the photos chosen as one edit', async () => {
    const engine = await mount();
    expect(button('settings-paste').disabled).toBe(true);
    press('C', { code: 'KeyC', ctrlKey: true, shiftKey: true });
    expect(one('settings-dialog').dataset.kind).toBe('copy');
    fireEvent.click(one('settings-rating'));
    fireEvent.click(one('settings-confirm'));
    await settle();
    expect(marked('settings-dialog')).toEqual([]);
    expect(one('photo-note').textContent).toBe(en.hint.studio.photoPage.settings.copied);
    const sent = applied(engine.bridge).length;
    fireEvent.click(card('p2'));
    fireEvent.click(card('p3'), { ctrlKey: true });
    press('V', { code: 'KeyV', ctrlKey: true, shiftKey: true });
    await settle();
    expect(applied(engine.bridge)).toHaveLength(sent + 1);
    const [paste] = last(engine.bridge)! as unknown as { edit: string; photos: string[]; settings: Record<string, unknown> }[];
    expect(paste.edit).toBe('paste_photo_settings');
    expect(paste.photos).toEqual(['p2', 'p3']);
    // What the dialog chooses at first (the camera raw, the lens corrections and the effects among it, none set), and the rating.
    expect(Object.keys(paste.settings)).toEqual(['basic', 'grade', 'raw', 'lens', 'effects', 'rating']);
    expect(paste.settings.rating).toBe(3);
    // The button pastes them too.
    fireEvent.click(button('settings-paste'));
    await settle();
    expect(applied(engine.bridge)).toHaveLength(sent + 2);
  });

  it('syncs the settings of the current photo onto the other photos chosen, and resets those of the photos chosen', async () => {
    const engine = await mount();
    expect(button('settings-sync').disabled).toBe(true);
    fireEvent.click(card('p3'), { ctrlKey: true });
    fireEvent.click(card('p2'), { ctrlKey: true });
    press('S', { code: 'KeyS', ctrlKey: true, shiftKey: true });
    expect(one('settings-dialog').dataset.kind).toBe('sync');
    fireEvent.click(one('settings-flag'));
    fireEvent.click(one('settings-confirm'));
    await settle();
    const [sync] = last(engine.bridge)! as unknown as { photos: string[]; settings: Record<string, unknown> }[];
    // From p2, the current photo, onto p1 and p3.
    expect(sync.photos).toEqual(['p1', 'p3']);
    expect(sync.settings.flag).toBe('none');
    fireEvent.click(button('settings-reset'));
    expect(one('settings-dialog').dataset.kind).toBe('reset');
    fireEvent.click(one('settings-none'));
    fireEvent.click(one('settings-label'));
    fireEvent.click(one('settings-confirm'));
    await settle();
    expect(last(engine.bridge)).toEqual([{ edit: 'paste_photo_settings', photos: ['p1', 'p2', 'p3'], settings: { label: null } }]);
  });

  it('exports where the shell offers it, by its button or Ctrl+Shift+E, and offers nothing in a browser', async () => {
    await mount();
    expect(marked('export-open')).toEqual([]);
    press('E', { code: 'KeyE', ctrlKey: true, shiftKey: true });
    expect(marked('export-dialog')).toEqual([]);
    cleanup();
    const exportPhotos = vi.fn(async () => ({ ok: true, result: { job: 'render-4' } }));
    await mount(projectOf(), en, {}, { exportPhotos, reveal: vi.fn(async () => true) } as Partial<EngineBridge>);
    press('E', { code: 'KeyE', ctrlKey: true, shiftKey: true });
    expect(marked('export-dialog')).toHaveLength(1);
    fireEvent.click(one('export-confirm'));
    await settle();
    expect(exportPhotos).toHaveBeenCalledWith(expect.objectContaining({ language: 'en', photos: ['p1'], format: 'jpeg' }));
    expect(marked('export-dialog')).toEqual([]);
    expect(one('export-status').dataset.state).toBe('running');
    expect(button('export-open').textContent).toBe(en.label.studio.photoPage.export.open);
  });

  it('offers no export in the replay of the browser', async () => {
    const bridge = createMockEngine();
    expect('exportPhotos' in bridge).toBe(false);
  });
});
