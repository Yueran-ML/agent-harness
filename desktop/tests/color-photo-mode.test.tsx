// @vitest-environment jsdom
/**
 * The Color page as it grades photos (the photo plan's M1, the Color page of DaVinci Resolve 21): its subject switched from the
 * clips of the timeline to the photos of an album, or opened on a photo by the Photo page; the strip of photos, the viewer that
 * shows the photo graded (`viewer.photo`) and gives the timeline back; the node of the Photo tab, which the Color page does not
 * change, and the default node after it; what is not offered for a photo (keyframes, tracking, the levels, wipes, the
 * mini-timeline), and the windows bound on the photo shown; and the Gallery, which grabs the photo and applies stills to photos. And,
 * apart from the page, the rules it works from (`photoSubject.ts`, `nodeEdits.ts`).
 */
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import {
  newPhoto, newPhotoBasic, sortLinks, type Grade, type GradeNode, type Media, type Photo, type PhotoAlbum, type Project, type Still,
} from '../src/studio/engine';
import { Studio } from '../src/studio/Studio';
import { albumChoices, pickPhotos, photosShown, stepPhoto } from '../src/studio/color/photoSubject';
import { defaultNodeOf, reset, sparingPhotoNode, toggleAll, withDefaultNode } from '../src/studio/color/nodeEdits';
import { calls, corrector, fakeEngine, projectOf, sent, settle } from './colorEngine';
import { media } from './timeline-fixture';
import { likeABrowser } from './mounted';

const rect = (left: number, top: number, w: number, h: number) => ({ left, top, width: w, height: h, right: left + w, bottom: top + h, x: left, y: top, toJSON() {} });
beforeEach(() => {
  likeABrowser();
  localStorage.clear();
  vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
  vi.stubGlobal('cancelAnimationFrame', () => {});
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    if (this.classList.contains('color-page')) return rect(0, 0, 1600, 900);
    if (this.dataset.test === 'viewer-box') return rect(300, 100, 960, 540);
    return rect(0, 0, 600, 300);
  });
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(600);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); delete (window as { clavilux?: unknown }).clavilux; localStorage.clear(); });

const link = (from: string, to: string) => ({ from, to, kind: 'rgb' as const, input: 0 });
/** The node of the Photo tab, its Exposure at half a stop. */
const photoNode = (id: string): GradeNode => ({ id, kind: 'photo', label: '', enabled: true, params: { ...newPhotoBasic(), exposure: 0.5 } });
/** A photo's grade: the node of the Photo tab `n1`, then the corrector `n2` where `corrected`. */
const photoGradeOf = (corrected: boolean): Grade => (corrected
  ? { nodes: [photoNode('n1'), corrector('n2')], links: [link('source', 'n1'), link('n1', 'n2'), link('n2', 'output')] }
  : { nodes: [photoNode('n1')], links: sortLinks([link('source', 'n1'), link('n1', 'output')]) });
const still = (id: string, name: string): Media => ({
  ...media, id, name, path: `C:\\photos\\${name}`,
  facts: { duration: { ticks: 1, scale: 25 }, video: { still: true, width: 6000, height: 4000, rate: { num: 25, den: 1 }, codec: 'mjpeg', bits: 8, rotation: 0 }, audio: null },
});
const photo = (id: string, mediaId: string, grade?: Grade): Photo => {
  const made = { ...newPhoto(mediaId), id };
  return grade === undefined ? made : { ...made, versions: [{ ...made.versions[0], grade }] };
};
/** p1 graded on both pages, p2 not graded, p3 adjusted on the Photo page alone; Trip holds p2 and p3, Day inside it p3. */
const PHOTOS = [photo('p1', 'm5', photoGradeOf(true)), photo('p2', 'm6'), photo('p3', 'm7', photoGradeOf(false))];
const ALBUMS: PhotoAlbum[] = [{ id: 'l1', name: 'Trip', photos: ['p2', 'p3'] }, { id: 'l2', name: 'Day', parent: 'l1', photos: ['p3'] }];
const photoProject = (): Project => {
  const kept = projectOf();
  return { ...kept, media: [...kept.media, still('m5', 'lake.jpg'), still('m6', 'dunes.jpg'), still('m7', 'harbour.png')], photos: PHOTOS, albums: ALBUMS };
};
const gallery = (): Still => ({
  id: 's1', album: 'a1', name: '1.1.1', label: 'Teal', created: '2026-11-19T12:00:00Z', image: { file: 's1.png', format: 'png', width: 1920, height: 1080 },
  level: 'clip', grades: { clip: true, timeline: false },
  source: { timeline: { id: 't1', name: 'Main', rate: { num: 25, den: 1 } }, frame: 12, record_timecode: '00:00:00:12', clip: { id: 'c1' } },
});

/**
 * The studio on an engine that keeps the project as the copy does (`colorEngine`), shows a photo on the timeline monitor in place
 * of its timeline (`viewer.photo`), draws the thumbnails of photos, keeps a Gallery of one still, and answers what the page asks of
 * the view; on the page named (the Color page where none is).
 */
async function mountPhotos({ page = 'Color', words, project = photoProject() }: { page?: string; words?: typeof zhCN; project?: Project } = {}) {
  const engine = fakeEngine(project);
  const base = engine.bridge.call.getMockImplementation()!;
  let shown: string | null = null;
  engine.bridge.call.mockImplementation(async (method: string, params?: Record<string, any>) => {
    const ok = (result: unknown) => ({ ok: true, result });
    switch (method) {
      case 'viewer.photo':
        if (params?.photo === undefined) return ok({ monitor: 'timeline', photo: shown, ...(shown === null ? {} : { version: 0, width: 6000, height: 4000, scale: 1 }) });
        shown = params.photo;
        return ok(shown === null ? { monitor: 'timeline', photo: null } : { monitor: 'timeline', photo: shown, version: 0, width: 6000, height: 4000, scale: 1 });
      case 'photo.thumbnail':
        return ok({ thumbnails: (params!.photos as string[]).map(each => ({ photo: each, version: 0, width: 135, height: 90, png: 'iVBORw0KGgo=' })) });
      case 'gallery.list': return ok({ albums: [{ id: 'a1', name: 'Stills 1', kind: 'stills', stills: [gallery()] }], memories: null });
      case 'gallery.thumbnail': return ok({ width: 160, height: params!.height, png: 'iVBORw0KGgo=' });
      case 'still.grab': return ok({ ...gallery(), id: 's2', name: '', source: { timeline: null, frame: null, record_timecode: null, photo: params!.photo } });
      case 'still.apply': return ok({ done: [], revision: 1, next_id: 10, names: {}, clamped: [] });
      case 'view.viewport': return ok({ mode: params?.mode ?? 'fit', instance: 1 });
      case 'scopes.subscribe': return ok({ scope_id: 1, view: 'timeline', settings: params!.settings });
      case 'viewer.highlight': return ok({ mode: params!.mode });
      case 'viewer.preview': return ok({ monitor: 'timeline', preview: params!.on === false ? null : params });
      case 'luts.preview': {
        const on = params!.photo as { photo: string } | undefined;
        return ok({ previews: (params!.luts as string[]).map(lut => ({ lut, width: 16, height: 9, png: on ? `photo:${lut}@${on.photo}` : `test:${lut}` })) });
      }
      case 'media.metadata': return { ok: false, error: { code: -32602, message: 'no EXIF here', data: { reason: 'not_still' } } };
      default: return base(method, params);
    }
  });
  const tree = <Studio cwd="F:/film" engine={{ ...engine, native: true }} language="en" onClose={() => {}} />;
  const view = render(words ? <Words.Provider value={words}>{tree}</Words.Provider> : tree);
  await settle();
  fireEvent.click(screen.getByRole('tab', { name: page }));
  await settle();
  return { ...engine, ...view };
}

const subjectPicker = () => document.querySelector<HTMLSelectElement>('[data-test="color-subject"]')!;
const gradePhotos = async () => { fireEvent.change(subjectPicker(), { target: { value: 'photos' } }); await settle(); };
const stripIds = () => [...document.querySelectorAll<HTMLElement>('[data-test="color-photo-strip"] [data-photo]')].map(each => each.dataset.photo);
const card = (id: string) => document.querySelector<HTMLElement>(`[data-test="color-photo-strip"] [data-photo="${id}"]`)!;
const nodeOf = (id: string) => document.querySelector<SVGElement>(`[data-test="grade-graph"] [data-node="${id}"]`)!;
const currentNode = () => document.querySelector<SVGElement>('[data-test="grade-graph"] [data-current]')?.dataset.node ?? null;
const canvas = () => document.querySelector<HTMLElement>('[data-test="node-canvas"]')!;
const problem = () => document.querySelector('[data-test="node-problem"]')?.textContent ?? null;
const key = (value: string, fields: Record<string, unknown> = {}) => act(() => { fireEvent.keyDown(document.body, { key: value, ...fields }); });
const letter = (value: string, fields: Record<string, unknown> = {}) => key(value, { code: `Key${value.toUpperCase()}`, ...fields });
const press = (element: Element) => {
  fireEvent.pointerDown(element, { button: 0, clientX: 1, clientY: 1 });
  fireEvent.pointerUp(canvas(), { button: 0, clientX: 1, clientY: 1 });
};
const lastPhotoShown = (bridge: Parameters<typeof calls>[0]) => calls(bridge, 'viewer.photo').filter(each => (each as { photo?: unknown }).photo !== undefined).at(-1);

describe('the Color page grading photos', () => {
  it('shows the photos of an album in place of the clips, the current one on the viewer, and gives the timeline back', async () => {
    const { bridge } = await mountPhotos();
    expect(subjectPicker().value).toBe('clips');
    expect(document.querySelector('[data-test="color-photo-strip"]')).toBeNull();
    await gradePhotos();
    expect(document.querySelector('[data-test="color-page"]')!.getAttribute('data-subject')).toBe('photos');
    // All Photos, in the order of the project; the first is current and shown in place of the timeline.
    expect(stripIds()).toEqual(['p1', 'p2', 'p3']);
    expect(card('p1').dataset.current).toBeDefined();
    expect(lastPhotoShown(bridge)).toEqual({ photo: 'p1', ants: false });
    expect(calls(bridge, 'photo.thumbnail').flatMap(each => (each as { photos: string[] }).photos).sort()).toEqual(['p1', 'p2', 'p3']);
    expect(calls(bridge, 'photo.thumbnail').every(each => (each as { height: number }).height === 90)).toBe(true);
    expect(document.querySelector('[data-test="color-photo-size"]')!.textContent).toBe('6000 × 4000');
    // A photo has no timeline, no frames, and one grade: those controls make way.
    expect(document.querySelector('[data-test="timeline-picker"]')).toBeNull();
    expect(document.querySelector('[data-test="head-timecode"]')).toBeNull();
    expect(document.querySelector('[data-test="clip-filter"]')).toBeNull();
    expect(document.querySelector('[data-test="mini-timeline"], .color-mini-area')).toBeNull();
    const mini = document.querySelector<HTMLButtonElement>('[data-test="toggle-mini"]')!;
    expect(mini.disabled).toBe(true);
    expect(mini.title).toBe('A photo has no timeline.');
    expect(document.querySelector('[data-test="node-level"]')).toBeNull();
    const level = document.querySelector<HTMLElement>('[data-test="node-level-note"]')!;
    expect([level.textContent, level.title]).toEqual(['Photo', 'A photo has its own grade alone, with no group or timeline grade.']);
    // The node editor shows the photo's grade, the corrector after the Photo tab's node current.
    expect(nodeOf('n1').dataset.owned).toBeDefined();
    expect(nodeOf('n1').dataset.locked).toBeDefined();
    expect(nodeOf('n1').querySelector('title')!.textContent).toContain('Adjusted on the Photo page');
    expect(currentNode()).toBe('n2');

    // An album: its photos, the first current.
    fireEvent.change(document.querySelector('[data-test="photo-album-picker"]')!, { target: { value: 'l1' } });
    await settle();
    expect([...document.querySelectorAll<HTMLOptionElement>('[data-test="photo-album-picker"] option')].map(each => each.textContent))
      .toEqual(['All Photos', 'Trip', '\u2003Day']);
    expect(stripIds()).toEqual(['p2', 'p3']);
    expect(lastPhotoShown(bridge)).toEqual({ photo: 'p2', ants: false });
    fireEvent.click(card('p3'));
    await settle();
    expect(lastPhotoShown(bridge)).toEqual({ photo: 'p3', ants: false });
    expect(card('p3').dataset.current).toBeDefined();

    // The clips again: the timeline monitor shows its timeline, and the page is as it was.
    fireEvent.change(subjectPicker(), { target: { value: 'clips' } });
    await settle();
    expect(lastPhotoShown(bridge)).toEqual({ photo: null });
    expect(document.querySelector('[data-test="timeline-picker"]')).not.toBeNull();
    expect(document.querySelector('[data-test="color-photo-strip"]')).toBeNull();
    expect(document.querySelector('[data-test="clip-filter"]')).not.toBeNull();
    expect(document.querySelector<HTMLButtonElement>('[data-test="toggle-mini"]')!.disabled).toBe(false);
    // As it comes back to photos, the album and the photo are those it left.
    await gradePhotos();
    expect(stripIds()).toEqual(['p2', 'p3']);
    expect(lastPhotoShown(bridge)).toEqual({ photo: 'p3', ants: false });
  });

  it('is opened on a photo by the Photo page, and keeps grading photos from page to page', async () => {
    const { bridge } = await mountPhotos({ page: 'Photo' });
    const open = document.querySelector<HTMLButtonElement>('[data-test="open-in-color"]')!;
    expect(open.textContent).toBe('Open in Color page');
    fireEvent.click(document.querySelector('[data-photo="p2"]')!);
    await settle();
    fireEvent.click(open);
    await settle();
    expect(screen.getByRole('tab', { name: 'Color' }).getAttribute('aria-selected')).toBe('true');
    expect(subjectPicker().value).toBe('photos');
    expect(card('p2').dataset.current).toBeDefined();
    expect(lastPhotoShown(bridge)).toEqual({ photo: 'p2', ants: false });
    // Left for the Edit page, the timeline is shown again; back on the Color page, the photo is graded again.
    fireEvent.click(screen.getByRole('tab', { name: 'Edit' }));
    await settle();
    expect(lastPhotoShown(bridge)).toEqual({ photo: null });
    fireEvent.click(screen.getByRole('tab', { name: 'Color' }));
    await settle();
    expect(subjectPicker().value).toBe('photos');
    expect(lastPhotoShown(bridge)).toEqual({ photo: 'p2', ants: false });
  });

  it('goes from photo to photo with Up and Down and the arrows of the strip, and copies whole grades between them', async () => {
    const { bridge } = await mountPhotos();
    await gradePhotos();
    await key('ArrowDown'); await settle();
    expect(lastPhotoShown(bridge)).toEqual({ photo: 'p2', ants: false });
    await key('ArrowUp'); await settle();
    expect(lastPhotoShown(bridge)).toEqual({ photo: 'p1', ants: false });
    const strip = document.querySelector<HTMLElement>('[data-test="color-photo-strip"]')!;
    fireEvent.keyDown(strip, { key: 'End' }); await settle();
    expect(card('p3').dataset.current).toBeDefined();
    fireEvent.keyDown(strip, { key: 'Home' }); await settle();
    expect(card('p1').dataset.current).toBeDefined();
    // Ctrl+C where the strip has the focus copies the current photo's grade; Ctrl+V pastes it onto those chosen.
    fireEvent.pointerDown(card('p1'));
    await letter('c', { ctrlKey: true });
    fireEvent.click(card('p2'));
    fireEvent.click(card('p3'), { ctrlKey: true });
    await settle();
    bridge.call.mockClear();
    fireEvent.pointerDown(card('p2'));
    await letter('v', { ctrlKey: true }); await settle();
    // Each photo keeps its own node of the Photo tab: the Color page does not change the Photo page's sliders.
    expect(sent(bridge)).toEqual([[{
      edit: 'copy_grade', from: { level: 'photo', photo: 'p1' }, to: [{ level: 'photo', photo: 'p2' }, { level: 'photo', photo: 'p3' }], keep_photo_node: true,
    }]]);
  });

  it('goes along the strip by an arrow with ⌘ on a Mac, which holds it in the place of Ctrl, as Ctrl with an arrow goes', async () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    await mountPhotos();
    await gradePhotos();
    const strip = document.querySelector<HTMLElement>('[data-test="color-photo-strip"]')!;
    fireEvent.keyDown(strip, { key: 'Home' }); await settle();
    fireEvent.keyDown(strip, { key: 'ArrowRight', metaKey: true }); await settle();
    expect(card('p2').dataset.current).toBeDefined();
    fireEvent.keyDown(strip, { key: 'ArrowLeft', ctrlKey: true }); await settle();
    expect(card('p1').dataset.current).toBeDefined();
  });

  it('takes no arrow of the strip with the Windows key held on Windows, with Ctrl or without', async () => {
    vi.stubGlobal('clavilux', { platform: 'win32' });
    await mountPhotos();
    await gradePhotos();
    const strip = document.querySelector<HTMLElement>('[data-test="color-photo-strip"]')!;
    fireEvent.keyDown(strip, { key: 'Home' }); await settle();
    fireEvent.keyDown(strip, { key: 'ArrowRight', metaKey: true }); await settle();
    fireEvent.keyDown(strip, { key: 'End', ctrlKey: true, metaKey: true }); await settle();
    expect(card('p1').dataset.current).toBeDefined();
    fireEvent.keyDown(strip, { key: 'ArrowRight', ctrlKey: true }); await settle();
    expect(card('p2').dataset.current).toBeDefined();
  });
});

describe('the viewer of a photo', () => {
  it('is zoomed, highlighted at the current node and measured, with no timeline loaded, and says where it cannot be drawn', async () => {
    const { bridge } = await mountPhotos({ project: { ...photoProject(), timelines: [] } });
    expect(document.querySelector<HTMLSelectElement>('[data-test="viewer-zoom"]')!.disabled).toBe(true);
    await gradePhotos();
    // The scopes are of the timeline monitor, which measures the photo shown in place of its timeline.
    expect(calls(bridge, 'scopes.subscribe').every(each => (each as { view: string }).view === 'timeline')).toBe(true);
    expect(document.querySelector<HTMLSelectElement>('[data-test="viewer-zoom"]')!.disabled).toBe(false);
    expect(document.querySelector<HTMLButtonElement>('[data-test="bypass-color"]')!.disabled).toBe(false);
    await key('H', { code: 'KeyH', shiftKey: true }); await settle();
    expect(calls(bridge, 'viewer.highlight').at(-1)).toEqual({ mode: 'highlight', grade: { level: 'photo', photo: 'p1' }, node: 'n2' });
    // Of a photo that the engine cannot draw, the page says so.
    bridge.call.mockImplementationOnce(async () => ({ ok: false, error: { code: -32002, message: 'the picture of p2 cannot be read', data: { reason: 'not_found' } } }));
    await key('ArrowDown'); await settle();
    const note = document.querySelector<HTMLElement>('[data-test="color-photo-note"]')!;
    expect([note.textContent, note.title]).toEqual(['The viewer cannot show this photo. · the picture of p2 cannot be readRetry', 'the picture of p2 cannot be read']);
  });
});

describe('Live Preview of a LUT on a photo', () => {
  it('shows the LUT on the current node of the photo, in the viewer and its thumbnail, at no frame however it is scrubbed', async () => {
    const { bridge } = await mountPhotos();
    await gradePhotos();
    fireEvent.click(screen.getByRole('button', { name: 'LUTs' }));
    await settle();
    fireEvent.click(screen.getByRole('button', { name: 'LUT browser options' }));
    fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Live Preview' }));
    await settle();
    fireEvent.click(screen.getByRole('button', { name: 'LUT browser options' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'Hover Scrub Preview' }));
    fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Thumbnail and Viewer' }));
    await settle();
    const picture = document.querySelector<HTMLElement>('[data-test="lut"][data-lut="shaper.cube"] [data-test="lut-picture"]')!;
    fireEvent.pointerEnter(picture, { clientX: 25 });
    await settle();
    fireEvent.pointerMove(picture, { clientX: 75 });
    await settle();
    const grade = { level: 'photo', photo: 'p1' };
    expect(calls(bridge, 'viewer.preview')).toEqual([{ grade, node: 'n2', lut: 'shaper.cube' }]);
    expect(calls(bridge, 'luts.preview').at(-1)).toEqual({ luts: ['shaper.cube'], height: 96, photo: { photo: 'p1', node: 'n2' } });
    expect(document.querySelector('[data-test="lut"][data-lut="shaper.cube"] [data-test="lut-thumbnail"]')!.getAttribute('src'))
      .toBe('data:image/png;base64,photo:shaper.cube@p1');
  });
});

describe('the node of the Photo tab on the Color page', () => {
  it('is drawn locked and offers nodes after it alone', async () => {
    await mountPhotos();
    await gradePhotos();
    fireEvent.contextMenu(nodeOf('n1'), { clientX: 200, clientY: 60 });
    const menu = screen.getByRole('menu', { name: 'Node menu' });
    const items = within(menu).getAllByRole('menuitem');
    expect(items.map(each => [each.getAttribute('aria-label') ?? each.textContent, (each as HTMLButtonElement).disabled]))
      .toEqual([['Adjusted on the Photo page', true], ['Add Node', false]]);
    fireEvent.click(within(menu).getByRole('menuitem', { name: 'Add Node' }));
    expect(within(screen.getByRole('menu', { name: 'Add Node' })).getAllByRole('menuitem').map(each => each.getAttribute('aria-label')))
      .toEqual(['Add Serial', 'Add Serial Node + CPW', 'Add Serial Node + LPW', 'Add Serial Node + PPW', 'Add Serial Node + PCW']);
  });

  it('is not changed by the node editor: deleted, turned off, reset, labelled or locked, and nodes are added after it', async () => {
    const { bridge } = await mountPhotos();
    await gradePhotos();
    press(nodeOf('n1'));
    expect(currentNode()).toBe('n1');
    bridge.call.mockClear();
    await key('Delete'); await settle();
    await letter('d', { ctrlKey: true }); await settle();
    await key('Home', { shiftKey: true }); await settle();
    await letter('e'); await settle();
    expect(sent(bridge)).toEqual([]);
    expect(problem()).toBe('This node holds the sliders of the Photo tab. Change them on the Photo page.');
    // Alt+D turns every node off but it.
    const photoTarget = { level: 'photo', photo: 'p1' };
    await letter('d', { altKey: true }); await settle();
    expect(sent(bridge)).toEqual([[{ op: 'set_node', grade: photoTarget, id: 'n2', enabled: false }]]);
    // Reset All Grades and Nodes leaves it alone in the grade (nodes chosen with it are deleted without it: see the rules below).
    bridge.call.mockClear();
    await key('Home', { ctrlKey: true }); await settle();
    expect(sent(bridge)).toEqual([
      [{ op: 'set_grade', grade: photoTarget, value: { nodes: [photoNode('n1')], links: sortLinks([link('source', 'n1'), link('n1', 'output')]) } }],
    ]);
    // Alt+S adds a node after it: alone in the grade, it is shown with a default node after it, which is made first.
    bridge.call.mockClear();
    await letter('s', { altKey: true }); await settle();
    expect(sent(bridge)).toEqual([[{ edit: 'add_serial', grade: photoTarget, node: 'n1' }, { edit: 'add_serial', grade: photoTarget, node: 'n1' }]]);
  });

  it('is shown with a default node after it where it is alone, made by the first change, after it', async () => {
    const { bridge } = await mountPhotos();
    await gradePhotos();
    fireEvent.click(card('p3'));
    await settle();
    expect(nodeOf('n1').dataset.owned).toBeDefined();
    expect(nodeOf('n10').dataset.default).toBeDefined();
    expect(currentNode()).toBe('n10');
    bridge.call.mockClear();
    press(nodeOf('n10'));
    await letter('d', { ctrlKey: true }); await settle();
    const photoTarget = { level: 'photo', photo: 'p3' };
    expect(sent(bridge)).toEqual([[{ edit: 'add_serial', grade: photoTarget, node: 'n1' }, { op: 'set_node', grade: photoTarget, id: 'n10', enabled: false }]]);
  });
});

describe('what the Color page does not offer for a photo', () => {
  it('says quietly why a photo has no keyframes and no tracking, and binds the windows of its grade on the photo shown', async () => {
    const { bridge } = await mountPhotos();
    await gradePhotos();
    fireEvent.click(screen.getByRole('tab', { name: 'Keyframes' }));
    expect(document.querySelector('[data-test="photo-no-keyframes"]')!.textContent).toBe('A photo has no frames, so its grade has no keyframes.');
    fireEvent.click(screen.getByRole('tab', { name: 'Tracker' }));
    expect(document.querySelector('[data-test="photo-no-tracking"]')!.textContent).toBe('A photo has no frames, so its windows are not tracked.');
    fireEvent.click(screen.getByRole('tab', { name: 'Window' }));
    await settle();
    // In place of the keys and the clock of a window: a photo has no frames.
    expect(document.querySelector('[data-test="window-photo-note"]')!.textContent).toBe('A photo has no frames, so its grade has no keyframes.');
    bridge.call.mockClear();
    fireEvent.click(screen.getByRole('button', { name: 'Add Circular Window' }));
    await settle();
    const [ops] = sent(bridge) as Record<string, unknown>[][];
    expect(ops).toHaveLength(1);
    expect(ops[0]).toMatchObject({ op: 'set_node', grade: { level: 'photo', photo: 'p1' }, id: 'n2' });
    // The window is bound on the photo that the viewer shows, by the photo and no timeline: the engine draws its controls over it.
    await settle(); await settle();
    const bound = calls(bridge, 'window.bind').at(-1);
    expect(bound).toMatchObject({ monitor: 'timeline', photo: 'p1', target: { level: 'photo', photo: 'p1' }, node: 'n2', selected: 'w1', visible: true,
      outline: true, tool: 'window' });
    expect(bound).not.toHaveProperty('timeline');
    expect(bound).not.toHaveProperty('clip');
    // The Track keys track nothing.
    await letter('t', { ctrlKey: true }); await settle();
    expect(calls(bridge, 'track.start')).toEqual([]);
    // The on-screen controls of windows are to be chosen; the Image Wipe is not.
    const osc = document.querySelector<HTMLSelectElement>('[data-test="viewer-osc"]')!;
    expect([...osc.options].map(option => [option.value, option.disabled])).toEqual([['none', false], ['qualifier', false], ['window', false], ['image_wipe', true]]);
  });

  it('wipes and splits nothing, and its menu grabs a still', async () => {
    const { bridge } = await mountPhotos();
    await gradePhotos();
    bridge.call.mockClear();
    await letter('w', { ctrlKey: true }); await settle();
    await letter('w', { ctrlKey: true, altKey: true }); await settle();
    expect(calls(bridge, 'viewer.wipe')).toEqual([]);
    expect(calls(bridge, 'viewer.split')).toEqual([]);
    expect(document.querySelector('[data-test="viewer-modes"]')).toBeNull();
    fireEvent.contextMenu(document.querySelector('[data-test="viewer-box"]')!, { clientX: 400, clientY: 200 });
    const menu = screen.getByRole('menu', { name: 'Viewer menu' });
    expect(within(menu).getAllByRole('menuitem').map(each => each.getAttribute('aria-label'))).toEqual(['Grab Still']);
  });
});

describe('the Gallery of a photo', () => {
  it('grabs the photo graded, and applies a still to the photos chosen', async () => {
    const { bridge } = await mountPhotos();
    await gradePhotos();
    await letter('g', { ctrlKey: true, altKey: true }); await settle();
    expect(calls(bridge, 'still.grab').at(-1)).toEqual({ view: 'timeline', album: 'a1', photo: 'p1' });
    fireEvent.click(card('p3'), { ctrlKey: true });
    await settle();
    fireEvent.contextMenu(document.querySelector('[data-still="s1"]')!, { clientX: 20, clientY: 20 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Apply Grade' }));
    await settle();
    // Each photo keeps its own node of the Photo tab, the still's grade after it.
    expect(calls(bridge, 'still.apply').at(-1)).toEqual({
      still: 's1', to: [{ level: 'photo', photo: 'p1' }, { level: 'photo', photo: 'p3' }], mode: 'apply', keyframes: 'none', keep_photo_node: true,
      revision: expect.any(Number),
    });
    // Appended, a still never brings a node of the Photo tab: nothing more is said.
    fireEvent.contextMenu(document.querySelector('[data-still="s1"]')!, { clientX: 20, clientY: 20 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Append Node Graph' }));
    await settle();
    expect(calls(bridge, 'still.apply').at(-1)).toEqual({
      still: 's1', to: [{ level: 'photo', photo: 'p1' }, { level: 'photo', photo: 'p3' }], mode: 'append', keyframes: 'none', revision: expect.any(Number),
    });
  });
});

describe('the words of the Color page grading photos', () => {
  it('are said in Chinese and Japanese too', async () => {
    await mountPhotos({ words: zhCN, page: '调色' });
    await gradePhotos();
    expect(document.querySelector('[data-test="node-level-note"]')!.textContent).toBe('照片');
    expect([...subjectPicker().options].map(option => option.textContent)).toEqual(['时间线片段', '照片']);
    cleanup();
    await mountPhotos({ words: ja as unknown as typeof zhCN, page: 'カラー' });
    await gradePhotos();
    expect([...subjectPicker().options].map(option => option.textContent)).toEqual(['タイムラインのクリップ', '写真']);
  });
});

describe('the rules of grading photos', () => {
  it('show the album as it is, its first photo where the one made current is not in it', () => {
    expect(photosShown(PHOTOS, ALBUMS, { album: 'l1', photo: 'p3' }).current?.id).toBe('p3');
    expect(photosShown(PHOTOS, ALBUMS, { album: 'l1', photo: 'p1' }).current?.id).toBe('p2');
    const gone = photosShown(PHOTOS, ALBUMS, { album: 'l9', photo: null });
    expect([gone.album, gone.photos.map(each => each.id), gone.current?.id]).toEqual([null, ['p1', 'p2', 'p3'], 'p1']);
    expect(photosShown(PHOTOS, [{ id: 'l3', name: 'Empty', photos: [] }], { album: 'l3', photo: 'p1' }).current).toBeNull();
    expect(albumChoices(ALBUMS)).toEqual([{ id: 'l1', name: 'Trip', level: 1 }, { id: 'l2', name: 'Day', level: 2 }]);
  });

  it('step and choose photos along the strip', () => {
    expect(stepPhoto(PHOTOS, 'p2', 1)?.id).toBe('p3');
    expect(stepPhoto(PHOTOS, 'p3', 1)).toBeNull();
    expect(stepPhoto(PHOTOS, null, -1)?.id).toBe('p3');
    expect([...pickPhotos(PHOTOS, new Set(['p1']), 'p1', 'p3', { ctrl: false, shift: true })]).toEqual(['p1', 'p2', 'p3']);
    expect([...pickPhotos(PHOTOS, new Set(['p1', 'p2']), 'p1', 'p2', { ctrl: true, shift: false })]).toEqual(['p1']);
    expect([...pickPhotos(PHOTOS, new Set(['p1', 'p2']), 'p1', 'p3', { ctrl: false, shift: false })]).toEqual(['p3']);
  });

  it('spare the node of the Photo tab and show a default node after it', () => {
    const target = { level: 'photo', photo: 'p1' } as const;
    const grade = photoGradeOf(true);
    expect(sparingPhotoNode([{ op: 'set_node', grade: target, id: 'n1', pos: { x: 10, y: 20 } }], grade, target))
      .toEqual([{ op: 'set_node', grade: target, id: 'n1', pos: { x: 10, y: 20 } }]);
    for (const touching of [
      [{ op: 'set_node', grade: target, id: 'n1', params: { exposure: 1 } }],
      [{ op: 'set_node', grade: target, id: 'n1', label: 'Mine' }],
      [{ op: 'set_node', grade: target, id: 'n1', locked: true }],
      [{ op: 'disconnect', grade: target, to: 'n1', kind: 'rgb', input: 0 }],
      [{ edit: 'add_serial_before', grade: target, node: 'n1' }],
      [{ edit: 'extract_node', grade: target, node: 'n1' }],
      [{ edit: 'paste_node', from: target, from_node: 'n2', to: target, to_node: 'n1' }],
      [{ op: 'set_grade', grade: target, value: { nodes: [corrector('n2')], links: [link('source', 'n2'), link('n2', 'output')] } }],
      [{ op: 'remove_node', grade: target, id: 'n1' }],
    ] as const) expect(sparingPhotoNode([...touching] as never, grade, target)).toEqual({ refused: 'photo_node' });
    expect(sparingPhotoNode([{ op: 'remove_node', grade: target, id: 'n1' }, { op: 'remove_node', grade: target, id: 'n2' }], grade, target))
      .toEqual([{ op: 'remove_node', grade: target, id: 'n2' }]);
    // The grade of another photo, and a grade without the node, keep the command as it is.
    const other = { level: 'photo', photo: 'p2' } as const;
    expect(sparingPhotoNode([{ op: 'remove_node', grade: other, id: 'n1' }], grade, target)).toEqual([{ op: 'remove_node', grade: other, id: 'n1' }]);
    expect(sparingPhotoNode([{ op: 'remove_node', grade: target, id: 'n2' }], { nodes: [corrector('n2')], links: [] }, target))
      .toEqual([{ op: 'remove_node', grade: target, id: 'n2' }]);
    expect(toggleAll(target, grade)).toEqual([{ op: 'set_node', grade: target, id: 'n2', enabled: false }]);
    expect(reset('keepNodes', target, grade, null)).toEqual([{ edit: 'reset_node', grade: target, node: 'n2' }]);
    expect(reset('all', target, photoGradeOf(false), null)).toBeNull();
    // A default node after the node of the Photo tab where it is alone; none where another node is there.
    const alone = photoGradeOf(false);
    expect(defaultNodeOf(alone, target, 12)).toEqual({ target, id: 'n12', after: 'n1' });
    expect(defaultNodeOf(grade, target, 12)).toBeNull();
    const shown = withDefaultNode(alone, 'n12');
    expect(shown.nodes.map(node => [node.id, node.kind])).toEqual([['n1', 'photo'], ['n12', 'corrector']]);
    expect(shown.links).toEqual(sortLinks([link('source', 'n1'), link('n1', 'n12'), link('n12', 'output')]));
  });
});
