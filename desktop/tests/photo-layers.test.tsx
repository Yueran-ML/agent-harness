// @vitest-environment jsdom
/**
 * The layers of a version of a photo on the pages (photo plan P17; spec of 2026-11-27 §5.7, §17.5, §17.6): the Layers panel of the
 * Photo page, which shows the stack from the top down and changes it, each change one transaction (a layer made from an empty set of
 * the pixel store, deleted, moved, its opacity dragged in one gesture, its mask made to show all, merged down and flattened by the
 * jobs of the page, pasted from a photo of another size without its masks and fields); the Photo tab on the node of an adjustment
 * layer; the Color page grading an adjustment layer, whose operations name it, and saying where the grade layer of a photo sits; the
 * studio opening the Project Settings on the panel that the Photo page asks for; and, apart from the pages, the rules they work from
 * (`photo/layers/layers.ts`, `photo/layers/clipboard.ts`). Every number that the tests hold is worked out, none is a guessed bound.
 *
 * In the studio of these tests the Photo page stands in for itself with three buttons (Open in Color page of a photo and of its
 * adjustment layer, and Project Settings on the AI models), and the Project Settings say the panel that they were opened on.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import {
  emptyGrade, newPhoto, newPhotoBasic, sortLinks, type Grade, type GradeNode, type Media, type Op, type Photo, type PhotoLayer, type Project,
} from '../src/studio/engine';
import { Studio } from '../src/studio/Studio';
import { copiedLayersOf, keepCopiedLayers, layersCopied, samePicture } from '../src/studio/photo/layers/clipboard';
import {
  canFlatten, canMergeDown, copyName, draggedLayer, dropIndex, filled, gradePlace, keptName, LAYER_DRAG, layerRefusals, newLayerIndex,
  numberedName, pasteOps, rowsOf, stepIndex, thumbnailsOf,
} from '../src/studio/photo/layers/layers';
import { LayersPanel, type LayersPanelProps } from '../src/studio/photo/layers/LayersPanel';
import { PhotoTab } from '../src/studio/photo/PhotoTab';
import type { PhotoJobs } from '../src/studio/photo/jobs/useJobs';
import type { PhotoTool } from '../src/studio/photo/tools/usePhotoTool';
import { calls, corrector, fakeEngine, projectOf, sent, settle } from './colorEngine';
import { composing } from './composing';
import { likeABrowser } from './mounted';
import { media } from './timeline-fixture';

// The Photo page stands in for itself: the studio's Open in Color page and Project Settings on a panel, as three buttons.
vi.mock('../src/studio/pages/PhotoPage', async (importOriginal) => {
  const real = await importOriginal<typeof import('../src/studio/pages/PhotoPage')>();
  const { createElement } = await import('react');
  type Given = { onOpenInColor?: (photo: string, album: string | null, layer?: string) => void; onOpenSettings?: (panel: string) => void };
  return {
    ...real,
    PhotoPage: ({ onOpenInColor, onOpenSettings }: Given) => createElement('div', { 'data-test': 'photo-page-stand-in' },
      createElement('button', { type: 'button', 'data-test': 'open-layer-in-color', onClick: () => onOpenInColor?.('p1', null, 'y5') }, 'layer'),
      createElement('button', { type: 'button', 'data-test': 'open-photo-in-color', onClick: () => onOpenInColor?.('p1', null) }, 'photo'),
      createElement('button', { type: 'button', 'data-test': 'open-ai-settings', onClick: () => onOpenSettings?.('ai') }, 'ai')),
  };
});
// The Project Settings say the panel that they were opened on.
vi.mock('../src/studio/settings/ProjectSettings', async () => {
  const { createElement } = await import('react');
  return {
    ProjectSettings: ({ initialPanel }: { initialPanel?: string }) => createElement('div', { 'data-test': 'project-settings', 'data-panel': initialPanel ?? '' }),
  };
});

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
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); localStorage.clear(); });

/** A hash of the pixel store: 64 of one hexadecimal digit. */
const HASH = (digit: string) => digit.repeat(64);
const link = (from: string, to: string) => ({ from, to, kind: 'rgb' as const, input: 0 });
/** A grade of the nodes given, one after another from the source to the output. */
function chain(...nodes: GradeNode[]): Grade {
  const ids = ['source', ...nodes.map(node => node.id), 'output'];
  return { nodes, links: sortLinks(ids.slice(1).map((to, at) => link(ids[at], to))) };
}
/** The node of the Photo tab, its Exposure at `exposure`. */
const photoNode = (id: string, exposure: number): GradeNode => ({ id, kind: 'photo', label: '', enabled: true, params: { ...newPhotoBasic(), exposure } }) as GradeNode;
const GRADE: PhotoLayer = { id: 'grade', content: { kind: 'grade' } };
const pixel = (id: string, more: Partial<PhotoLayer> = {}): PhotoLayer => ({ id, name: `Paint ${id}`, content: { kind: 'pixel', pixels: HASH('a') }, ...more });
const MASK = { pixels: HASH('b') };
/** The adjustment layer Warm: the node of the Photo tab n1 at half a stop, then the corrector n2. */
const WARM: PhotoLayer = { id: 'y5', name: 'Warm', content: { kind: 'adjust', grade: chain(photoNode('n1', 0.5), corrector('n2')) } };
/** A stack: a masked pixel layer, Warm, the grade layer, and a pixel layer above it. */
const STACK: PhotoLayer[] = [pixel('y4', { mask: MASK }), WARM, GRADE, pixel('y6')];
const LIQUIFY: PhotoLayer = { id: 'y3', name: 'Liquify 1', content: { kind: 'liquify', field: HASH('c') } };

/** A photo of `media` whose current version has `layers`, graded by the node of the Photo tab n7 at a stop. */
function photoOf(id: string, mediaId: string, layers: PhotoLayer[] = []): Photo {
  const made = { ...newPhoto(mediaId), id };
  return { ...made, versions: [{ ...made.versions[0], grade: chain(photoNode('n7', 1)), ...(layers.length === 0 ? {} : { layers }) }] };
}
/** A still of the media pool, of `width` by `height` as its pixels are stored. */
const still = (id: string, name: string, width = 6000, height = 4000): Media => ({
  ...media, id, name, path: `C:\\photos\\${name}`,
  facts: { duration: { ticks: 1, scale: 25 }, video: { still: true, width, height, rate: { num: 25, den: 1 }, codec: 'mjpeg', bits: 8, rotation: 0 }, audio: null },
});
const P1 = photoOf('p1', 'm5', STACK);
const P2 = photoOf('p2', 'm6');

const all = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const found = all(name);
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const row = (layer: string) => document.querySelector<HTMLElement>(`[data-test="layer-row"][data-layer="${layer}"]`)!;
const inRow = (layer: string, name: string) => row(layer).querySelector<HTMLElement>(`[data-test="${name}"]`)!;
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

/**
 * The Layers panel of `photo`, on an engine that answers `photo.empty` with a set of `e` (an `r8` filled with 255 of `f`, with 0
 * of `0`), applies every transaction, and draws no thumbnail of a layer; the panel's operations go to `onApply`, its jobs to the
 * page's `start`, its tool to the page's `pick`.
 */
function mountPanel(photo: Photo | null, given: { selected?: string | null; picture?: Media } = {}) {
  const call = vi.fn(async (method: string, params?: Record<string, unknown>): Promise<unknown> => {
    if (method === 'photo.empty') {
      const hash = params?.format === 'r8' ? HASH(params.fill === 255 ? 'f' : '0') : HASH('e');
      return { ok: true, result: { hash, width: 6000, height: 4000, cell: params?.cell ?? 1 } };
    }
    if (method === 'transaction.apply') return { ok: true, result: { revision: 5, done: [], names: {}, next_id: 30, clamped: [] } };
    if (method === 'photo.layer_thumbnails') return { ok: false, error: { code: -32601, message: 'not built yet', data: { reason: 'not_yet' } } };
    return { ok: true, result: {} };
  });
  const bridge = { call, onEvent: () => () => {} } as unknown as LayersPanelProps['bridge'];
  const onApply = vi.fn(async (_ops: Op[]) => true);
  const onSelected = vi.fn();
  const onProblem = vi.fn();
  const pick = vi.fn();
  const start = vi.fn(async () => 'pj1');
  const tool = { pick, available: true } as unknown as PhotoTool;
  const jobs = { jobs: [], start, adopt: vi.fn(), cancel: vi.fn(), dismiss: vi.fn() } as unknown as PhotoJobs;
  const tree = (shown: Photo | null, selected: string | null, picture: Media | undefined) => <Words.Provider value={en}>
    <LayersPanel bridge={bridge} session={1} revision={4} photo={shown} look={shown === null ? null : JSON.stringify(shown.versions)} media={picture}
      selected={selected} onSelected={onSelected} onEdit={() => {}} onApply={onApply} onProblem={onProblem} tool={tool} jobs={jobs} />
  </Words.Provider>;
  const picture = given.picture ?? still('m5', 'lake.jpg');
  const view = render(tree(photo, given.selected ?? null, picture));
  const calledWith = (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
  return {
    ...view, bridge, call, calledWith, onApply, onSelected, onProblem, pick, start,
    /** The panel shown again, of another photo, layer chosen or still. */
    show: (shown: Photo | null, selected: string | null = null, shownPicture: Media | undefined = picture) => act(() => {
      view.rerender(tree(shown, selected, shownPicture));
    }),
  };
}

describe('the Layers panel', () => {
  it('shows the layers from the top down, the grade layer as Grade with the name of its version, and the icons of their kinds', async () => {
    mountPanel(P1);
    await settle();
    expect(all('layer-row').map(each => each.dataset.layer)).toEqual(['y6', 'grade', 'y5', 'y4']);
    expect(all('layer-name').map(each => each.textContent)).toEqual(['Paint y6', 'Grade', 'Warm', 'Paint y4']);
    expect(inRow('grade', 'layer-kind').textContent).toBe('Version 1');
    expect(inRow('y5', 'layer-kind').textContent).toBe('Adjustment layer');
    // The engine draws no thumbnail of a layer yet: each row shows the icon of its kind; the masked layer shows its mask.
    expect(all('layer-thumb').filter(each => each.dataset.drawn !== undefined)).toEqual([]);
    expect(all('layer-mask').map(each => each.closest<HTMLElement>('[data-test="layer-row"]')!.dataset.layer)).toEqual(['y4']);
    // The grade layer is never locked and has no menu.
    expect(row('grade').querySelector('[data-test="layer-lock"]')).toBeNull();
    expect(row('grade').querySelector('[data-test="layer-menu"]')).toBeNull();
  });

  it('says to choose a photo where there is none, and shows a version without layers with its grade layer alone', async () => {
    const panel = mountPanel(null);
    expect(one('layers-empty').textContent).toBe(en.hint.studio.photoLayers['Choose a photo to see its layers.']);
    panel.show(P2, null, still('m6', 'dunes.jpg'));
    await settle();
    expect(all('layer-row').map(each => each.dataset.layer)).toEqual(['grade']);
    expect((inRow('grade', 'layer-eye') as HTMLButtonElement).disabled).toBe(true);
    expect(one('layers-none').textContent).toBe(en.hint.studio.photoLayers['This version has no layers yet.']);
  });

  it('adds a pixel layer of an empty set right above the layer chosen, numbered as Photoshop names them, and chooses it once it is there', async () => {
    const panel = mountPanel(P1, { selected: 'y4' });
    fireEvent.click(one('layers-new-pixel'));
    await settle();
    expect(panel.calledWith('photo.empty')).toEqual([{ photo: 'p1', format: 'rgba16f' }]);
    expect(panel.onApply).toHaveBeenLastCalledWith([
      { op: 'add_layer', photo: 'p1', layer: { id: '', name: 'Layer 1', content: { kind: 'pixel', pixels: HASH('e') } }, index: 1 },
    ]);
    // The copy has the layer that the engine named: it is the one chosen.
    const made = pixel('y9', { name: 'Layer 1', content: { kind: 'pixel', pixels: HASH('e') } });
    panel.show(photoOf('p1', 'm5', [STACK[0], made, ...STACK.slice(1)]), 'y4');
    await settle();
    expect(panel.onSelected).toHaveBeenLastCalledWith('y9');
  });

  it('adds an adjustment layer of an empty grade, a smoothing layer of its defaults and a liquify layer of an empty field where the engine puts them', async () => {
    const panel = mountPanel(P1);
    fireEvent.click(one('layers-new-adjust'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'add_layer', photo: 'p1', layer: { id: '', name: 'Adjustment 1', content: { kind: 'adjust', grade: emptyGrade() } } }]);
    fireEvent.click(one('layers-new-smooth'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{
      op: 'add_layer', photo: 'p1', layer: { id: '', name: 'Smoothing 1', content: { kind: 'smooth', strength: 0.35, texture: 1, radius: 20 } },
    }]);
    fireEvent.click(one('layers-new-liquify'));
    await settle();
    expect(panel.calledWith('photo.empty')).toEqual([{ photo: 'p1', format: 'rg16f', cell: 4 }]);
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'add_layer', photo: 'p1', layer: { id: '', name: 'Liquify 1', content: { kind: 'liquify', field: HASH('e') } } }]);
  });

  it('deletes the layer chosen, and never the grade layer or a layer that is locked', async () => {
    const panel = mountPanel(P1, { selected: 'y6' });
    fireEvent.click(one('layers-delete'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'remove_layer', photo: 'p1', layer: 'y6' }]);
    panel.show(P1, 'grade');
    expect((one('layers-delete') as HTMLButtonElement).disabled).toBe(true);
    panel.show(photoOf('p1', 'm5', [STACK[0], WARM, GRADE, pixel('y6', { locked: true })]), 'y6');
    expect((one('layers-delete') as HTMLButtonElement).disabled).toBe(true);
  });

  it('moves a layer dropped above another, and moves none where only pixel layers would not lie above the grade layer', async () => {
    const panel = mountPanel(P1);
    const dropped = (from: string, onto: string) => {
      const dataTransfer = carrier();
      fireEvent.dragStart(row(from), { dataTransfer });
      fireEvent.dragOver(row(onto), { dataTransfer, clientY: 10 });
      fireEvent.drop(row(onto), { dataTransfer, clientY: 10 });
    };
    // The pointer in the upper half of the grade layer's row: the masked pixel layer goes right above the grade layer.
    dropped('y4', 'grade');
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'move_layer', photo: 'p1', layer: 'y4', index: 2 }]);
    panel.onApply.mockClear();
    // An adjustment layer above the grade layer would not hold: nothing is sent.
    dropped('y5', 'y6');
    await settle();
    expect(panel.onApply).not.toHaveBeenCalled();
    // Alt and the up arrow move the layer chosen a place up.
    panel.show(P1, 'y4');
    fireEvent.keyDown(one('layers-list'), { key: 'ArrowUp', altKey: true });
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'move_layer', photo: 'p1', layer: 'y4', index: 1 }]);
  });

  it('tells a screen reader how to move a layer by the keys, as the system names them: ⌥ on macOS, Alt elsewhere', async () => {
    for (const [platform, held] of [['darwin', '⌥'], ['win32', 'Alt']]) {
      cleanup();
      vi.stubGlobal('clavilux', { platform });
      mountPanel(P1);
      await settle();
      const hint = document.getElementById(one('layers-list').getAttribute('aria-describedby')!);
      expect(hint?.textContent, platform).toBe(`Drag a layer to move it, or hold ${held} and press the up or down arrow. Double-click a name to rename it.`);
    }
  });

  it('writes the key that deletes the layer chosen as the system does: ⌫ on macOS, where Backspace deletes it too, and Delete elsewhere', async () => {
    for (const [platform, written, pressed] of [['darwin', '⌫', 'Backspace'], ['win32', 'Delete', 'Delete'], ['linux', 'Delete', 'Delete']]) {
      cleanup();
      vi.stubGlobal('clavilux', { platform });
      const panel = mountPanel(P1, { selected: 'y6' });
      await settle();
      expect(one('layers-delete').title, platform).toBe(`Delete layer (${written})`);
      fireEvent.keyDown(one('layers-list'), { key: pressed });
      await settle();
      expect(panel.onApply, platform).toHaveBeenLastCalledWith([{ op: 'remove_layer', photo: 'p1', layer: 'y6' }]);
    }
  });

  it('sends a drag of the opacity of the layer chosen as one gesture of set_layer, one step', async () => {
    const panel = mountPanel(P1, { selected: 'y6' });
    const slider = one('layer-opacity') as HTMLInputElement;
    expect(one('layer-opacity-value').textContent).toBe('100%');
    fireEvent.pointerDown(slider);
    fireEvent.change(slider, { target: { value: '40' } });
    await settle();
    fireEvent.change(slider, { target: { value: '25' } });
    fireEvent.pointerUp(slider);
    await settle();
    expect(one('layer-opacity-value').textContent).toBe('25%');
    const sentNow = panel.calledWith('transaction.apply') as { ops: unknown[]; gesture: { id: string; end?: boolean }; revision: number }[];
    expect(sentNow.length).toBeGreaterThanOrEqual(2);
    expect(new Set(sentNow.map(each => each.gesture.id)).size).toBe(1);
    expect(sentNow.at(-1)).toEqual({ revision: 4, ops: [{ op: 'set_layer', photo: 'p1', layer: 'y6', opacity: 0.25 }], gesture: { id: sentNow[0].gesture.id, end: true } });
    // The grade layer has no opacity of its own.
    panel.show(P1, 'grade');
    expect((one('layer-opacity') as HTMLInputElement).disabled).toBe(true);
  });

  it('gives the layer chosen a mask that shows all of it, of an empty set filled with 255, and one that hides it all', async () => {
    const panel = mountPanel(P1, { selected: 'y6' });
    fireEvent.click(one('layers-mask'));
    fireEvent.click(one('menu-mask-reveal'));
    await settle();
    expect(panel.calledWith('photo.empty')).toEqual([{ photo: 'p1', format: 'r8', fill: 255 }]);
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y6', mask: { pixels: HASH('f') } }]);
    fireEvent.click(one('layers-mask'));
    fireEvent.click(one('menu-mask-hide'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y6', mask: { pixels: HASH('0') } }]);
    // A layer that has a mask is given none more; its menu turns the mask off, and deletes it.
    panel.show(P1, 'y4');
    expect((one('layers-mask') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(inRow('y4', 'layer-menu'));
    fireEvent.click(one('menu-mask-enable'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y4', mask: { pixels: HASH('b'), enabled: false } }]);
    fireEvent.click(inRow('y4', 'layer-menu'));
    fireEvent.click(one('menu-mask-delete'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y4', mask: null }]);
  });

  it('paints the mask of the layer chosen with the brush of the page bound on it, and shows and hides layers with their eyes', async () => {
    const panel = mountPanel(P1, { selected: 'y5' });
    fireEvent.click(one('layers-paint-mask'));
    expect(panel.onSelected).toHaveBeenLastCalledWith('y5');
    expect(panel.pick).toHaveBeenLastCalledWith('brush', { target: 'mask', options: { colour: [0, 0, 0] } });
    fireEvent.click(inRow('y6', 'layer-eye'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y6', visible: false }]);
    // The grade layer's eye shows or hides the grade of the version.
    fireEvent.click(inRow('grade', 'layer-eye'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'grade', visible: false }]);
  });

  it('renames a layer whose name is double-clicked, and duplicates one right above it as its copy', async () => {
    const panel = mountPanel(P1, { selected: 'y5' });
    fireEvent.doubleClick(row('y5'));
    const field = one('layer-name-field') as HTMLInputElement;
    expect(field.value).toBe('Warm');
    fireEvent.change(field, { target: { value: '  Cool  ' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y5', name: 'Cool' }]);
    fireEvent.click(one('layers-duplicate'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'add_layer', photo: 'p1', layer: { ...WARM, id: '', name: 'Warm copy' }, index: 2 }]);
  });

  it('leaves Enter and Escape in the name of a layer to an input method that is putting it together', async () => {
    const panel = mountPanel(P1, { selected: 'y5' });
    fireEvent.doubleClick(row('y5'));
    const field = () => document.querySelector<HTMLInputElement>('[data-test="layer-name-field"]');
    fireEvent.change(field()!, { target: { value: '暖色' } });
    fireEvent.keyDown(field()!, composing('Enter'));
    await settle();
    expect(panel.onApply).not.toHaveBeenCalled();
    fireEvent.keyDown(field()!, composing('Escape'));
    await settle();
    expect(field()?.value).toBe('暖色');
    fireEvent.keyDown(field()!, { key: 'Enter' });
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'set_layer', photo: 'p1', layer: 'y5', name: '暖色' }]);
  });

  it('merges the layer chosen down and flattens the layers below the grade layer with the jobs of the page', async () => {
    const panel = mountPanel(P1, { selected: 'y5' });
    fireEvent.click(one('layers-merge'));
    expect(panel.start).toHaveBeenLastCalledWith('p1', { kind: 'merge', layer: 'y5' });
    fireEvent.click(one('layers-flatten'));
    expect(panel.start).toHaveBeenLastCalledWith('p1', { kind: 'flatten' }, { name: 'Flattened' });
    // The layer right above the grade layer has none below it to merge into.
    panel.show(P1, 'y6');
    expect((one('layers-merge') as HTMLButtonElement).disabled).toBe(true);
  });

  it('pastes the layers copied from a photo into another of a picture of another size in one step, without their masks and liquify layers', async () => {
    const source = photoOf('p3', 'm5', [LIQUIFY, ...STACK.filter(each => each.id !== 'y5')]);
    const panel = mountPanel(source);
    fireEvent.click(one('layers-copy'));
    expect((one('layers-paste') as HTMLButtonElement).disabled).toBe(false);
    // Into p2, of a still of 4000 by 3000 with no layers: the pixel layers go, the one above the grade layer on top.
    panel.show(P2, null, still('m6', 'dunes.jpg', 4000, 3000));
    fireEvent.click(one('layers-paste'));
    await settle();
    expect(panel.onApply).toHaveBeenLastCalledWith([
      { op: 'add_layer', photo: 'p2', layer: { id: '', name: 'Paint y4', content: { kind: 'pixel', pixels: HASH('a') } } },
      { op: 'add_layer', photo: 'p2', layer: { id: '', name: 'Paint y6', content: { kind: 'pixel', pixels: HASH('a') } }, index: 2 },
    ]);
    expect(one('layers-note').textContent).toBe(en.hint.studio.photoLayers['Some layers or masks were left out, as they cannot go into this photo.']);
  });

  it('loads the selection from the mask of a layer, and makes a layer of what is selected of a pixel layer right above it', async () => {
    const panel = mountPanel(P1);
    panel.call.mockImplementation(async (method: string) => {
      if (method === 'photo.selection.copy') return { ok: true, result: { layer: { id: '', content: { kind: 'pixel', pixels: HASH('d') } } } };
      return { ok: true, result: {} };
    });
    fireEvent.click(inRow('y4', 'layer-menu'));
    fireEvent.click(one('menu-layer-load-selection'));
    fireEvent.click(one('menu-selection-mask'));
    await settle();
    expect(panel.calledWith('photo.select')).toEqual([{ photo: 'p1', shape: { kind: 'layer', layer: 'y4', of: 'mask' } }]);
    fireEvent.click(inRow('y4', 'layer-menu'));
    fireEvent.click(one('menu-layer-via-copy'));
    await settle();
    expect(panel.calledWith('photo.selection.copy')).toEqual([{ photo: 'p1', layer: 'y4' }]);
    expect(panel.onApply).toHaveBeenLastCalledWith([{ op: 'add_layer', photo: 'p1', layer: { id: '', name: 'Layer 1', content: { kind: 'pixel', pixels: HASH('d') } }, index: 1 }]);
  });
});

describe('the rules of the Layers panel', () => {
  it('give the rows from the top down and where the grade layer sits', () => {
    expect(rowsOf(STACK).map(each => [each.layer.id, each.index, each.above, each.virtual])).toEqual([
      ['y6', 3, true, false], ['grade', 2, false, false], ['y5', 1, false, false], ['y4', 0, false, false],
    ]);
    expect(rowsOf([])).toEqual([{ layer: GRADE, index: 0, above: false, virtual: true }]);
    expect(gradePlace(STACK)).toEqual({ below: 2, above: 1 });
    expect(gradePlace([])).toEqual({ below: 0, above: 0 });
  });

  it('put a new layer right above the one chosen where it may lie there, else where the engine puts its kind', () => {
    const pixels = { kind: 'pixel', pixels: HASH('e') } as const;
    const adjust = { kind: 'adjust', grade: emptyGrade() } as const;
    expect(newLayerIndex(STACK, pixels, 'y4')).toBe(1);
    expect(newLayerIndex(STACK, pixels, 'y6')).toBe(4);
    expect(newLayerIndex(STACK, adjust, 'y6')).toBeUndefined();
    expect(newLayerIndex(STACK, pixels, 'grade')).toBeUndefined();
    expect(newLayerIndex(STACK, pixels, null)).toBeUndefined();
  });

  it('move a layer dropped or stepped where the stack holds, the grade layer too', () => {
    expect(dropIndex(STACK, 'y4', 'grade', true)).toBe(2);
    expect(dropIndex(STACK, 'y4', 'y5', false)).toBeNull();
    expect(dropIndex(STACK, 'y5', 'y6', true)).toBeNull();
    expect(dropIndex(STACK, 'y6', 'y4', false)).toBe(0);
    expect(dropIndex(STACK, 'grade', 'y6', true)).toBe(3);
    expect(stepIndex(STACK, 'y4', 1)).toBe(1);
    expect(stepIndex(STACK, 'y5', 1)).toBeNull();
    expect(stepIndex(STACK, 'y6', 1)).toBeNull();
    expect(stepIndex(STACK, 'y4', -1)).toBeNull();
  });

  it('merge down into an unlocked pixel layer on the same side of the grade layer, and flatten what is shown below it', () => {
    expect(canMergeDown(STACK, 'y5')).toBe(true);
    expect(canMergeDown(STACK, 'y6')).toBe(false);
    expect(canMergeDown(STACK, 'y4')).toBe(false);
    expect(canMergeDown([pixel('y4', { locked: true }), WARM, GRADE], 'y5')).toBe(false);
    expect(canFlatten(STACK)).toBe(true);
    expect(canFlatten([GRADE, pixel('y6')])).toBe(false);
    expect(canFlatten([pixel('y4', { visible: false }), GRADE])).toBe(false);
  });

  it('name new layers and copies as Photoshop does, in every language, held to the longest name', () => {
    expect(numberedName('Layer', new Set(['Layer 1', 'Layer 3']))).toBe('Layer 2');
    expect(numberedName('图层', new Set())).toBe('图层 1');
    expect(copyName('Warm', '{name} copy', new Set(['Warm copy']))).toBe('Warm copy 2');
    expect(copyName('图层 1', '{name}拷贝', new Set())).toBe('图层 1 拷贝');
    expect(copyName('照片', '{name}拷贝', new Set())).toBe('照片拷贝');
    expect(keptName('  Sky  ')).toBe('Sky');
    expect([...keptName('a'.repeat(150))]).toHaveLength(100);
    expect(filled('下方图层：{below}，上方图层：{above}', { below: 2, above: 1 })).toBe('下方图层：2，上方图层：1');
    expect(filled('{name}のコピー', { name: 'Layer 1' })).toBe('Layer 1 のコピー');
  });

  it('paste the layers of a picture of the same size whole, a beauty or reshape layer without what was of the other picture', () => {
    const copied = [{ layer: STACK[0], above: false }, { layer: WARM, above: false }, { layer: STACK[3], above: true }];
    expect(pasteOps('p2', [], copied, true)).toEqual({ left: 0, ops: [
      { op: 'add_layer', photo: 'p2', layer: { ...STACK[0], id: '' } },
      { op: 'add_layer', photo: 'p2', layer: { ...WARM, id: '' } },
      { op: 'add_layer', photo: 'p2', layer: { ...STACK[3], id: '' }, index: 3 },
    ] });
    const reshape: PhotoLayer = {
      id: 'y8', content: { kind: 'reshape', analysis: HASH('c'), eyes: 0.2, face: 0.2, chin: 0, body: 0, legs: 0.5, person: 'b1', band: [10, 20], faces: [{ face: 'f1', eyes: 0.3 }] },
    };
    const beauty: PhotoLayer = { id: 'y7', content: { kind: 'beauty', smoothing: 0.35, texture: 1, brighten: 0.15, eyes: 0.25, teeth: 0.3, blemishes: 'red' } };
    // The version pasted into has a beauty layer: one more is left out; the reshape layer goes without its analysis, band, person and faces.
    expect(pasteOps('p1', [beauty, GRADE], [{ layer: beauty, above: false }, { layer: reshape, above: false }], true)).toEqual({ left: 1, ops: [
      { op: 'add_layer', photo: 'p1', layer: { id: '', content: { kind: 'reshape', eyes: 0.2, face: 0.2, chin: 0, body: 0, legs: 0.5 } } },
    ] });
  });

  it('read the thumbnails that the engine draws, the mask alone of a layer of no pixels of its own, and nothing of what is not one', () => {
    const drawn = thumbnailsOf({ photo: 'p1', version: 0, layers: [
      { layer: 'y4', width: 72, height: 48, png: 'AAA', mask: 'BBB' }, { layer: 'y5', width: 72, height: 48, png: '', mask: 'CCC' }, { layer: 'y6', png: '' }, 'junk',
    ] });
    expect([...drawn]).toEqual([['y4', { png: 'AAA', mask: 'BBB' }], ['y5', { mask: 'CCC' }]]);
    expect(thumbnailsOf({}).size).toBe(0);
    expect(thumbnailsOf(null).size).toBe(0);
  });

  it('take a drag of a layer of this session and photo only', () => {
    const data = carrier();
    data.setData(LAYER_DRAG, JSON.stringify({ session: 1, photo: 'p1', layer: 'y4' }));
    expect(draggedLayer(data, 1, 'p1')).toBe('y4');
    expect(draggedLayer(data, 2, 'p1')).toBeNull();
    expect(draggedLayer(data, 1, 'p2')).toBeNull();
    expect(draggedLayer(carrier(), 1, 'p1')).toBeNull();
  });

  it('keep the layers copied for each engine and its session, and tell a picture of the same size by its still or its size', () => {
    const bridge = {};
    const copied = layersCopied(P1, still('m5', 'lake.jpg'), null, 1)!;
    keepCopiedLayers(bridge, copied);
    expect(copiedLayersOf(bridge, 1)?.layers.map(each => [each.layer.id, each.above])).toEqual([['y4', false], ['y5', false], ['y6', true]]);
    expect(copiedLayersOf(bridge, 2)).toBeNull();
    expect(copiedLayersOf({}, 1)).toBeNull();
    expect(layersCopied(P1, still('m5', 'lake.jpg'), ['y5'], 1)?.layers).toEqual([{ layer: WARM, above: false }]);
    expect(layersCopied(P2, still('m6', 'dunes.jpg'), null, 1)).toBeNull();
    expect(samePicture(copied, still('m5', 'lake.jpg'))).toBe(true);
    expect(samePicture(copied, still('m8', 'other.jpg', 6000, 4000))).toBe(true);
    expect(samePicture(copied, still('m6', 'dunes.jpg', 4000, 3000))).toBe(false);
  });

  it('say the refusals of a change of the layers in the words of the page', () => {
    const said = layerRefusals(en);
    expect(said['out_of_range:layer_locked']).toBe(en.hint.studio.photoJobs['The layer is locked.']);
    expect(said['out_of_range:layer_above_grade']).toBe(en.hint.studio.photoLayers['Only pixel layers can lie above the grade layer.']);
    expect(said['pixels_size']).toBe(en.hint.studio.photoJobs['A mask, a selection or a field is not of the size of the photo.']);
  });
});

describe('the Photo tab on an adjustment layer', () => {
  /** An engine that applies every transaction (revision 4 on) and measures no photo. */
  function tabEngine() {
    let revision = 3;
    const call = vi.fn(async (method: string, _params?: Record<string, unknown>) => {
      if (method === 'transaction.apply') return { ok: true, result: { revision: ++revision, done: [], names: {}, next_id: 30, clamped: [] } };
      if (method === 'scopes.statistics') return { ok: false, error: { code: -32601, message: 'no picture', data: null } };
      return { ok: true, result: {} };
    });
    return { call, calls: (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params as Record<string, unknown>) };
  }
  const tab = (engine: ReturnType<typeof tabEngine>, layer: string | null, onOpenInColor = vi.fn()) => render(<Words.Provider value={en}>
    <PhotoTab bridge={{ call: engine.call } as never} session={1} revision={3} photo={P1} look="p1-look" chosen={[P1, P2]} onApply={vi.fn(async () => true)}
      onProblem={vi.fn()} layer={layer} onOpenInColor={onOpenInColor} />
  </Words.Provider>);

  it('moves the sliders of the node of the Photo tab of the layer chosen, of its photo alone, under a line that names it', async () => {
    const engine = tabEngine();
    const onOpenInColor = vi.fn();
    tab(engine, 'y5', onOpenInColor);
    await settle();
    expect(one('basic-layer').querySelector('p')!.textContent).toBe('These sliders change the adjustment layer “Warm”.');
    expect((one('basic-value-exposure') as HTMLInputElement).value).toBe('+0.50');
    expect(all('basic-chosen')).toEqual([]);
    const field = one('basic-value-exposure') as HTMLInputElement;
    field.focus();
    fireEvent.change(field, { target: { value: '1.25' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await settle();
    expect(engine.calls('transaction.apply').at(-1)).toMatchObject({
      ops: [{ edit: 'set_photo_basic', photo: 'p1', settings: { exposure: 1.25 }, layer: 'y5' }], gesture: { end: true },
    });
    // Open in Color page opens the Color page on the layer's grade, among the photos of the album that the page shows.
    fireEvent.click(one('basic-layer-color'));
    expect(onOpenInColor).toHaveBeenCalledWith('p1', null, 'y5');
  });

  it('moves the sliders of the photo where the layer chosen is no adjustment layer', async () => {
    tab(tabEngine(), 'y6');
    await settle();
    expect(all('basic-layer')).toEqual([]);
    expect((one('basic-value-exposure') as HTMLInputElement).value).toBe('+1.00');
    expect(one('basic-chosen').textContent).toBe(en.label.studio.media.selected(2));
  });
});

/**
 * The studio on an engine that keeps the project as the copy does (`colorEngine`) and shows a photo on the timeline monitor in place
 * of its timeline (`viewer.photo`), with the photos p1 (of the stack of these tests) and p2; on the Media page.
 */
async function mountStudio(first: Photo = P1, words: typeof en = en) {
  const kept = projectOf();
  const project: Project = { ...kept, media: [...kept.media, still('m5', 'lake.jpg'), still('m6', 'dunes.jpg')], photos: [first, P2], albums: [] };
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
      case 'gallery.list': return ok({ albums: [{ id: 'a1', name: 'Stills 1', kind: 'stills', stills: [] }], memories: null });
      case 'view.viewport': return ok({ mode: params?.mode ?? 'fit', instance: 1 });
      case 'scopes.subscribe': return ok({ scope_id: 1, view: 'timeline', settings: params!.settings });
      case 'viewer.highlight': return ok({ mode: params!.mode });
      default: return base(method, params);
    }
  });
  render(<Words.Provider value={words}><Studio cwd="F:/film" engine={{ ...engine, native: true }} language="en" onClose={() => {}} /></Words.Provider>);
  await settle();
  return engine;
}
const nodeOf = (id: string) => document.querySelector<SVGElement>(`[data-test="grade-graph"] [data-node="${id}"]`);
const canvas = () => document.querySelector<HTMLElement>('[data-test="node-canvas"]')!;
const press = (element: Element) => {
  fireEvent.pointerDown(element, { button: 0, clientX: 1, clientY: 1 });
  fireEvent.pointerUp(canvas(), { button: 0, clientX: 1, clientY: 1 });
};
const key = (value: string, fields: Record<string, unknown> = {}) => act(() => { fireEvent.keyDown(document.body, { key: value, ...fields }); });

describe('the Color page on an adjustment layer', () => {
  it('grades the layer that the Photo tab opened it on, its operations naming the layer, with Highlight off and a way back to the photo', async () => {
    const { bridge } = await mountStudio();
    fireEvent.click(screen.getByRole('tab', { name: 'Photo' }));
    await settle();
    fireEvent.click(one('open-layer-in-color'));
    await settle();
    expect(screen.getByRole('tab', { name: 'Color' }).getAttribute('aria-selected')).toBe('true');
    // The line above the node editor names the layer; the levels say it is an adjustment layer.
    expect(one('color-layer-line').querySelector('span')!.textContent).toBe('Grade of the adjustment layer “Warm”');
    const level = one('node-level-note');
    expect([level.textContent, level.title]).toEqual(['Adjustment layer', 'An adjustment layer has a grade of its own, done to the layers below it.']);
    // The node editor shows the layer's grade, not the photo's.
    expect(nodeOf('n2')).not.toBeNull();
    expect(nodeOf('n7')).toBeNull();
    bridge.call.mockClear();
    press(nodeOf('n2')!);
    await key('d', { code: 'KeyD', ctrlKey: true });
    await settle();
    expect(sent(bridge)).toEqual([[{ op: 'set_node', grade: { level: 'layer', photo: 'p1', layer: 'y5' }, id: 'n2', enabled: false }]]);
    // Highlight is off and says why; Shift+H shows no key of the layer's grade.
    const highlight = one('highlight') as HTMLButtonElement;
    expect(highlight.disabled).toBe(true);
    expect(highlight.title).toBe(en.hint.studio.photoLayers['Highlight, Live Preview and the pickers work on the grade of a photo, not on that of an adjustment layer.']);
    await key('H', { code: 'KeyH', shiftKey: true });
    await settle();
    expect(calls(bridge, 'viewer.highlight').filter(each => (each as { mode: string }).mode !== 'off')).toEqual([]);
    // Back to the photo's grade: its node editor, and where its grade layer sits among its layers.
    fireEvent.click(one('color-layer-back'));
    await settle();
    expect(all('color-layer-line')).toEqual([]);
    expect(nodeOf('n7')).not.toBeNull();
    const photoLevel = one('node-level-note');
    expect(photoLevel.textContent).toBe('Photo · Layers below: 2, above: 1');
    expect(photoLevel.title).toBe(`${en.hint.studio.colorPage.photos.level} ${en.hint.studio.photoLayers['The grade layer is where the grade of this version is done: the layers below it are graded, and those above it are not.']}`);
  });

  it.each([en, zhCN, ja])('says that the windows of a layer below a liquify layer are edited in the palette, not on the picture', async (words) => {
    // Liquify between Warm and the grade layer warps what Warm draws (photo gap G8): the engine draws no controls of its windows on
    // the picture and refuses a down there (`warped`); the Window palette says so, and edits them.
    const warped = photoOf('p1', 'm5', [pixel('y4'), WARM, LIQUIFY, GRADE, pixel('y6')]);
    const openWindows = async (photo: Photo) => {
      await mountStudio(photo, words);
      fireEvent.click(screen.getByRole('tab', { name: words.label.studio.page.photo }));
      await settle();
      fireEvent.click(one('open-layer-in-color'));
      await settle();
      expect(one('color-layer-line')).toBeTruthy();
      fireEvent.click(screen.getByRole('tab', { name: words.label.studio.colorPage.palette.window }));
      await settle();
    };
    await openWindows(warped);
    expect(one('window-warped').textContent).toBe(words.hint.studio.colorPage.windowControls.warped);
    cleanup();
    // Hidden, or below the layer, the liquify layer warps nothing that Warm draws: no note.
    for (const layers of [[pixel('y4'), WARM, { ...LIQUIFY, visible: false }, GRADE], [LIQUIFY, WARM, GRADE]]) {
      await openWindows(photoOf('p1', 'm5', layers));
      expect(all('window-warped')).toEqual([]);
      cleanup();
    }
  });

  it('grades the photo where the Photo page opens it on the photo alone', async () => {
    await mountStudio();
    fireEvent.click(screen.getByRole('tab', { name: 'Photo' }));
    await settle();
    fireEvent.click(one('open-photo-in-color'));
    await settle();
    expect(all('color-layer-line')).toEqual([]);
    expect(nodeOf('n7')).not.toBeNull();
    expect((one('highlight') as HTMLButtonElement).disabled).toBe(false);
  });
});

describe('the Project Settings from the Photo page', () => {
  it('open on the panel that the Photo page asks for, and on their own from the gear', async () => {
    await mountStudio();
    fireEvent.click(screen.getByRole('tab', { name: 'Photo' }));
    await settle();
    fireEvent.click(one('open-ai-settings'));
    await settle();
    expect(one('project-settings').dataset.panel).toBe('ai');
    cleanup();
    await mountStudio();
    fireEvent.click(one('project-settings-open'));
    await settle();
    expect(one('project-settings').dataset.panel).toBe('');
  });
});
