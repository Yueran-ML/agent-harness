// @vitest-environment jsdom
/**
 * The tools of the Photo page (spec of 2026-11-27 §7.7 and §7.8): what `photo/tools/tools.ts` works out apart from the page (the
 * options that each tool starts from, the layer, target and name that it is bound with, its cursor and its keys), and the tool of
 * the page (`usePhotoTool`) on a bridge of the test's: bound on the photo shown, bound again on a new view, let go as the viewer
 * stops showing the photo and as the page is left, put away where the engine lets it go, and the keys of a tool bound.
 *
 * Every number checked is worked out exactly; none is a guessed bound.
 */
import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Key } from '../src/app/keys';
import { photoToolsLabelsEn } from '../src/messages/photoTools';
import type { EngineEvent, Op, PhotoLayer } from '../src/studio/engine';
import { photoKey } from '../src/studio/photo/library';
import {
  bindOf, changedOptions, chosenTool, cursorOf, DEFAULT_OPTIONS, defaultColours, defaultOptions, hardened, layerOf, MASK_HARDNESS, MOST_SIZE,
  needsLayer, nudged, resized, retargeted, takesTarget, TOOL_KINDS, TOOL_NAMES, toolKey, withOptions, type ChosenLayer,
} from '../src/studio/photo/tools/tools';
import { chosenLayerOf, usePhotoTool } from '../src/studio/photo/tools/usePhotoTool';

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); document.body.innerHTML = ''; });

const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });

/** A key as the page is told of it. */
const key = (given: Partial<Key> & { key: string }): Key => ({ shift: false, ctrl: false, alt: false, meta: false, repeat: false, composing: false, ...given });
/** A letter pressed, by where it lies. */
const letter = (name: string, given: Partial<Key> = {}): Key => key({ key: name, code: `Key${name.toUpperCase()}`, ...given });

const HASH = 'a'.repeat(64);
/**
 * A layer of a version as the model writes it: the grade layer, a pixel layer of a set (locked where said), or a layer of another
 * kind, which the tools take by its kind alone (the test builds no grade of an adjustment layer).
 */
const stackLayer = (id: string, kind: string, locked = false) => ({
  id, content: kind === 'pixel' ? { kind, pixels: HASH } : { kind }, ...(locked ? { locked: true } : {}),
}) as unknown as PhotoLayer;
/** The stack of the tests, from the bottom: a pixel layer, an adjustment layer, the grade layer, a locked pixel layer above it. */
const LAYERS: readonly PhotoLayer[] = [stackLayer('y1', 'pixel'), stackLayer('y2', 'adjust'), stackLayer('grade', 'grade'), stackLayer('y3', 'pixel', true)];
const chosen = (id: string): ChosenLayer => chosenLayerOf(LAYERS, id)!;
/** The layer that `photo.selection.copy` answers. */
const COPIED = stackLayer('', 'pixel');
const WORDS = { Retouch: 'Retouch', Liquify: 'Liquify', Beauty: 'Beauty' };

describe('what the tools work out', () => {
  it('start each tool from the options of §7.7, the brush and the eraser softer on a mask, each named in the words of the tools', () => {
    expect(defaultOptions('brush')).toEqual({
      size: 40, hardness: 0.8, opacity: 1, flow: 1, spacing: 0.25, pressure_size: true, pressure_opacity: false, colour: [0, 0, 0], smoothing: 0.1,
    });
    expect(defaultOptions('brush', 'mask').hardness).toBe(MASK_HARDNESS);
    expect(defaultOptions('eraser', 'mask').hardness).toBe(MASK_HARDNESS);
    expect(Object.keys(defaultOptions('eraser'))).not.toContain('colour');
    expect(defaultOptions('fill', 'mask')).toEqual(DEFAULT_OPTIONS.fill);
    expect(defaultOptions('spot_heal')).toEqual({ size: 30, hardness: 0.5, kind: 'content_aware' });
    expect(defaultOptions('liquify')).toEqual({ brush: 'forward', size: 100, density: 0.5, pressure: 0.5, rate: 0.8, show_freeze: true });
    expect(defaultOptions('ai_select')).toEqual({ what: 'object', mode: 'replace' });
    expect(TOOL_KINDS).toHaveLength(19);
    for (const kind of TOOL_KINDS) {
      expect(DEFAULT_OPTIONS[kind], kind).toBeDefined();
      expect(Object.keys(photoToolsLabelsEn), kind).toContain(TOOL_NAMES[kind]);
    }
  });

  it('give a copy of the options that a tool starts from, so that changing it leaves them as they are', () => {
    const options = defaultOptions('brush');
    options.colour[0] = 1;
    expect(DEFAULT_OPTIONS.brush.colour).toEqual([0, 0, 0]);
  });

  it('bind a tool that works on a layer only with a layer that it can work on, and name the layer that a tool makes', () => {
    const options = DEFAULT_OPTIONS.brush;
    expect(bindOf('brush', null, options, WORDS)).toBeNull();
    expect(bindOf('brush', chosen('y1'), options, WORDS)).toEqual({ kind: 'brush', layer: 'y1', target: 'pixels', options });
    // A locked layer, an adjustment layer and the grade layer have no pixels to paint.
    expect(bindOf('brush', chosen('y3'), options, WORDS)).toBeNull();
    expect(bindOf('brush', chosen('y2'), options, WORDS)).toBeNull();
    // Any layer that is not locked has a mask to paint, but the grade layer.
    expect(bindOf('brush', chosen('y2'), options, WORDS, 'mask')).toEqual({ kind: 'brush', layer: 'y2', target: 'mask', options });
    expect(bindOf('brush', chosen('grade'), options, WORDS, 'mask')).toBeNull();
    expect(bindOf('move', chosen('y1'), {}, WORDS)).toEqual({ kind: 'move', layer: 'y1', options: {} });
    expect(bindOf('transform', chosen('y2'), DEFAULT_OPTIONS.transform, WORDS)).toBeNull();
    // The retouching tools take the layer chosen where it is a pixel layer, and the engine finds or makes the Retouch layer else.
    expect(bindOf('heal', chosen('y1'), DEFAULT_OPTIONS.heal, WORDS)).toEqual({ kind: 'heal', layer: 'y1', name: 'Retouch', options: DEFAULT_OPTIONS.heal });
    expect(bindOf('clone', chosen('y2'), DEFAULT_OPTIONS.clone, WORDS)).toEqual({ kind: 'clone', name: 'Retouch', options: DEFAULT_OPTIONS.clone });
    expect(bindOf('liquify', chosen('y1'), DEFAULT_OPTIONS.liquify, WORDS)).toEqual({ kind: 'liquify', name: 'Liquify', options: DEFAULT_OPTIONS.liquify });
    expect(bindOf('blemish', null, DEFAULT_OPTIONS.blemish, WORDS)).toEqual({ kind: 'blemish', name: 'Beauty', options: DEFAULT_OPTIONS.blemish });
    expect(bindOf('marquee', chosen('y1'), DEFAULT_OPTIONS.marquee, WORDS)).toEqual({ kind: 'marquee', options: DEFAULT_OPTIONS.marquee });
    // The magic wand reads the pixels of a pixel layer, locked or not; the faces tool takes nothing.
    expect(layerOf('wand', chosen('y3'), 'pixels')).toBe('y3');
    expect(bindOf('faces', chosen('y1'), {}, WORDS)).toEqual({ kind: 'faces', options: {} });
    // A target is a tool's that paints into pixels or a mask, and no other's.
    expect(bindOf('marquee', null, DEFAULT_OPTIONS.marquee, WORDS, 'mask')).toEqual({ kind: 'marquee', options: DEFAULT_OPTIONS.marquee });
    expect(TOOL_KINDS.filter(takesTarget)).toEqual(['brush', 'eraser', 'fill', 'gradient']);
    expect(TOOL_KINDS.filter(needsLayer)).toEqual(['brush', 'eraser', 'fill', 'gradient', 'move', 'transform']);
  });

  it('show no cursor where the engine draws a ring, a cross to select, arrows to move, and the arrow on the faces', () => {
    expect((['brush', 'eraser', 'heal', 'spot_heal', 'clone', 'remove', 'liquify', 'blemish'] as const).map(each => cursorOf(each))).toEqual(Array(8).fill('none'));
    expect((['marquee', 'lasso', 'wand', 'ai_select', 'fill', 'gradient', 'patch', 'red_eye'] as const).map(each => cursorOf(each))).toEqual(Array(8).fill('crosshair'));
    expect([cursorOf('move'), cursorOf('transform'), cursorOf('faces')]).toEqual(['move', 'move', 'arrow']);
  });

  it('make a size a tenth larger or smaller by a pixel at least within its bounds, and a hardness a quarter within 0 and 1', () => {
    expect([resized(40, 1), resized(40, -1), resized(2, 1), resized(5, -1), resized(1, -1), resized(MOST_SIZE, 1)]).toEqual([44, 36, 3, 4, 1, MOST_SIZE]);
    expect([hardened(0.8, 1), hardened(0.8, -1), hardened(0.1, -1), hardened(0.5, 1)]).toEqual([1, 0.55, 0, 0.75]);
  });

  it('choose a tool with the options it had and those given, on pixels where it takes no target, and soften it on a mask', () => {
    const kept = { ...DEFAULT_OPTIONS.brush, size: 120 };
    expect(chosenTool('brush', { options: { opacity: 0.5 } }, kept)).toEqual({ kind: 'brush', target: 'pixels', options: { ...kept, opacity: 0.5 } });
    expect(chosenTool('marquee', { target: 'mask' }).target).toBe('pixels');
    const brush = chosenTool('brush', {});
    expect(retargeted(brush, 'mask')).toEqual({ ...brush, target: 'mask', options: { ...brush.options, hardness: MASK_HARDNESS } });
    // A hardness set by hand is kept.
    const set = withOptions(brush, { hardness: 0.7 });
    expect(set.options).toEqual({ ...DEFAULT_OPTIONS.brush, hardness: 0.7 });
    expect(retargeted(set, 'mask').options).toEqual(set.options);
    expect(retargeted(brush, 'pixels')).toBe(brush);
  });

  it('tell only the options that change, and the colours that D gives back', () => {
    expect(changedOptions(DEFAULT_OPTIONS.brush, { size: 40, opacity: 0.5 })).toEqual({ opacity: 0.5 });
    expect(changedOptions(DEFAULT_OPTIONS.brush, { size: 40, colour: [0, 0, 0] })).toBeNull();
    expect(defaultColours('brush')).toEqual({ colour: [0, 0, 0] });
    expect(defaultColours('gradient')).toEqual({ from: [0, 0, 0], to: [1, 1, 1] });
    expect(defaultColours('marquee')).toBeNull();
  });

  it('move the transform of a pixel layer by pixels of the picture, from the identity where it has none', () => {
    expect(nudged(undefined, 1, 0)).toEqual([1, 0, 0, 1, 1, 0]);
    expect(nudged([2, 0, 0, 2, 10, 20], -10, 1)).toEqual([2, 0, 0, 2, 0, 21]);
  });

  it('read the keys of Photoshop: a letter chooses a tool, and the keys of a tool bound are taken only while one is', () => {
    const none = { bound: null, clipboard: false };
    expect(['v', 'm', 'l', 'w', 'b', 'e', 'j', 's'].map(each => toolKey(letter(each), none))).toEqual(
      ['move', 'marquee', 'lasso', 'wand', 'brush', 'eraser', 'spot_heal', 'clone'].map(tool => ({ kind: 'tool', tool })));
    expect(toolKey(letter('j', { shift: true }), none)).toEqual({ kind: 'tool', tool: 'heal' });
    expect(toolKey(letter('t', { ctrl: true }), none)).toEqual({ kind: 'tool', tool: 'transform' });
    expect(toolKey(letter('x', { ctrl: true, shift: true }), none)).toEqual({ kind: 'tool', tool: 'liquify' });
    // The Photo page's own letters and digits are not the tools'.
    for (const each of ['g', 'x', 'u', 'p', 'r']) expect(toolKey(letter(each), none)).toBeNull();
    expect(toolKey(key({ key: '3' }), none)).toBeNull();
    // A selection survives unbinding the tool. Deselect and copy still apply.
    expect(toolKey(letter('d', { ctrl: true }), none)).toEqual({ kind: 'select', shape: 'none' });
    expect(toolKey(letter('j', { ctrl: true }), none)).toEqual({ kind: 'copy', how: 'copy' });
    for (const each of [key({ key: ']' }), key({ key: 'Escape' }), key({ key: 'Enter' })]) {
      expect(toolKey(each, none)).toBeNull();
    }
    const brush = { bound: 'brush' as const, clipboard: false };
    expect(toolKey(key({ key: ']', code: 'BracketRight' }), brush)).toEqual({ kind: 'size', by: 1 });
    expect(toolKey(key({ key: '[', code: 'BracketLeft', repeat: true }), brush)).toEqual({ kind: 'size', by: -1 });
    // With Shift, `[` and `]` type braces on many layouts: they are read by where they lie.
    expect(toolKey(key({ key: '}', code: 'BracketRight', shift: true }), brush)).toEqual({ kind: 'hardness', by: 1 });
    expect(toolKey(key({ key: 'Escape' }), brush)).toEqual({ kind: 'cancel' });
    expect(toolKey(key({ key: 'Enter' }), brush)).toEqual({ kind: 'commit' });
    expect(toolKey(letter('d'), brush)).toEqual({ kind: 'colours' });
    expect(toolKey(letter('d', { ctrl: true }), brush)).toEqual({ kind: 'select', shape: 'none' });
    expect(toolKey(letter('i', { ctrl: true, shift: true }), brush)).toEqual({ kind: 'select', shape: 'invert' });
    expect(toolKey(letter('j', { ctrl: true }), brush)).toEqual({ kind: 'copy', how: 'copy' });
    expect(toolKey(letter('j', { ctrl: true, shift: true }), brush)).toEqual({ kind: 'copy', how: 'cut' });
    expect(toolKey(letter('e', { ctrl: true }), brush)).toEqual({ kind: 'merge' });
    // Ctrl+A selects all with a tool that selects; Copy Merged needs a clipboard of layers; the arrows move the layer of the move tool.
    expect(toolKey(letter('a', { ctrl: true }), brush)).toBeNull();
    expect(toolKey(letter('a', { ctrl: true }), { bound: 'marquee', clipboard: false })).toEqual({ kind: 'select', shape: 'all' });
    expect(toolKey(letter('c', { ctrl: true, shift: true }), brush)).toBeNull();
    expect(toolKey(letter('c', { ctrl: true, alt: true, shift: true }), { bound: 'brush', clipboard: true })).toEqual({ kind: 'copy', how: 'merged' });
    expect(toolKey(key({ key: 'ArrowLeft' }), brush)).toBeNull();
    expect(toolKey(key({ key: 'ArrowLeft', shift: true }), { bound: 'move', clipboard: false })).toEqual({ kind: 'nudge', by: [-10, 0] });
    expect(toolKey(key({ key: 'ArrowDown' }), { bound: 'move', clipboard: false })).toEqual({ kind: 'nudge', by: [0, 1] });
    // The marquee has no size; D is a key of a tool with colours; an input method's key and Alt are their own.
    expect(toolKey(key({ key: ']' }), { bound: 'marquee', clipboard: false })).toBeNull();
    expect(toolKey(letter('d'), { bound: 'marquee', clipboard: false })).toBeNull();
    expect(toolKey(letter('b', { composing: true }), none)).toBeNull();
    expect(toolKey(letter('b', { alt: true }), none)).toBeNull();
    expect(toolKey(letter('b', { repeat: true }), none)).toBeNull();
  });

  it('take ⌘ for Ctrl on a Mac, as Photoshop there holds it, and leave the keys of the system to the window', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    const none = { bound: null, clipboard: false };
    const marquee = { bound: 'marquee' as const, clipboard: true };
    expect(toolKey(letter('t', { meta: true }), none)).toEqual({ kind: 'tool', tool: 'transform' });
    expect(toolKey(letter('x', { meta: true, shift: true }), none)).toEqual({ kind: 'tool', tool: 'liquify' });
    expect(toolKey(letter('d', { meta: true }), marquee)).toEqual({ kind: 'select', shape: 'none' });
    expect(toolKey(letter('i', { meta: true, shift: true }), marquee)).toEqual({ kind: 'select', shape: 'invert' });
    expect(toolKey(letter('a', { meta: true }), marquee)).toEqual({ kind: 'select', shape: 'all' });
    expect(toolKey(letter('j', { meta: true }), marquee)).toEqual({ kind: 'copy', how: 'copy' });
    expect(toolKey(letter('j', { meta: true, shift: true }), marquee)).toEqual({ kind: 'copy', how: 'cut' });
    expect(toolKey(letter('c', { meta: true, alt: true, shift: true }), marquee)).toEqual({ kind: 'copy', how: 'merged' });
    expect(toolKey(letter('e', { meta: true }), marquee)).toEqual({ kind: 'merge' });
    // ⌘ with the letter of a tool chooses none, and ⌘ with an arrow does not move the layer.
    for (const each of ['v', 'm', 'b', 'h', 'w', 'q']) expect(toolKey(letter(each, { meta: true }), marquee)).toBeNull();
    expect(toolKey(key({ key: 'ArrowLeft', meta: true }), { bound: 'move', clipboard: false })).toBeNull();
    // The page yields ⌘A to the tool as it does Ctrl+A.
    expect(photoKey(letter('a', { meta: true }), each => toolKey(each, marquee) !== null)).toBeNull();
  });

  it('take no key with the Windows key held on Windows, with Ctrl, with Shift or alone, and the page takes none either', () => {
    vi.stubGlobal('clavilux', { platform: 'win32' });
    const none = { bound: null, clipboard: false };
    const marquee = { bound: 'marquee' as const, clipboard: true };
    for (const fields of [{ meta: true }, { meta: true, ctrl: true }, { meta: true, shift: true }, { meta: true, ctrl: true, shift: true }]) {
      for (const each of ['t', 'x', 'd', 'i', 'a', 'j', 'c', 'e', 'v', 'm', 'b']) {
        expect(toolKey(letter(each, fields), none)).toBeNull();
        expect(toolKey(letter(each, fields), marquee)).toBeNull();
        expect(photoKey(letter(each, fields), item => toolKey(item, marquee) !== null)).toBeNull();
      }
    }
    expect(toolKey(key({ key: 'ArrowLeft', meta: true }), { bound: 'move', clipboard: false })).toBeNull();
    expect(toolKey(letter('t', { ctrl: true }), none)).toEqual({ kind: 'tool', tool: 'transform' });
  });

  it('let the keys of the Photo page yield to those that a tool takes', () => {
    expect(photoKey(letter('a', { ctrl: true }))).toEqual({ kind: 'all' });
    expect(photoKey(letter('a', { ctrl: true }), () => true)).toBeNull();
    expect(photoKey(key({ key: 'Escape' }), each => each.key === 'Escape')).toBeNull();
    expect(photoKey(key({ key: '4' }), each => each.key === 'Escape')).toEqual({ kind: 'rating', rating: 4 });
  });
});

/** A bridge of the test's: it binds a tool with the next number, answers what it is asked of the tools, and tells what the test tells. */
function fakeBridge() {
  const listeners = new Set<(event: EngineEvent) => void>();
  let bound = 0;
  const call = vi.fn(async (method: string, params?: Record<string, unknown>) => {
    if (method === 'photo.tool') {
      const tool = params?.tool as { kind: string } | null;
      return { ok: true as const, result: tool === null ? { binding: null, kind: null } : { binding: ++bound, kind: tool.kind } };
    }
    if (method === 'photo.tool.action') return { ok: true as const, result: { phase: 'idle' } };
    if (method === 'photo.select') return { ok: true as const, result: { revision: 2, empty: false, bounds: null } };
    if (method === 'photo.selection.copy') return { ok: true as const, result: { layer: COPIED } };
    return { ok: true as const, result: {} };
  });
  const bridge = { call, onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; } };
  const tell = (event: EngineEvent) => act(() => { for (const listener of [...listeners]) listener(event); });
  return { bridge, call, tell };
}

interface Given {
  photo: string | null;
  enabled: boolean;
  layer: string | null;
  onCopied?: (layer: PhotoLayer, photo: string) => void;
}

/** The tool of the page on photo p1 shown as it is, of the layers of the tests, with what the test gives besides. */
function mount(given: Partial<Given> = {}) {
  const { bridge, call, tell } = fakeBridge();
  const jobs = { start: vi.fn(async (_photo: string, _job: unknown) => 'pj1'), adopt: vi.fn((_job: string) => {}) };
  const applied: Op[][] = [];
  const failures: unknown[] = [];
  const hook = renderHook((props: Given) => usePhotoTool({
    bridge, session: 1, layers: LAYERS, words: photoToolsLabelsEn, jobs, ...props,
    onApply: async (ops) => { applied.push(ops); return true; }, onFailure: failure => { failures.push(failure); },
  }), { initialProps: { photo: 'p1', enabled: true, layer: null, ...given } });
  return { bridge, call, tell, hook, jobs, applied, failures };
}

const calls = (call: ReturnType<typeof fakeBridge>['call'], method: string) => call.mock.calls.filter(([each]) => each === method).map(([, params]) => params);
const attached = (): EngineEvent => ({ kind: 'attached', session: 1, monitor: 'timeline', adapter: null, backend: null });
const toolState = (params: Record<string, unknown>): EngineEvent => ({ kind: 'notification', session: 1, method: 'photo.tool.state', params });
/** A key pressed where the page has the keyboard. */
function press(init: KeyboardEventInit) {
  const event = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });
  act(() => { document.body.dispatchEvent(event); });
  return event;
}

describe('the tool of the Photo page', () => {
  it('binds the tool chosen on the photo shown with its options whole, and sends an option changed to the tool bound', async () => {
    const given = mount();
    act(() => { given.hook.result.current.pick('marquee'); });
    await settle();
    expect(calls(given.call, 'photo.tool')).toEqual([{ photo: 'p1', tool: { kind: 'marquee', options: DEFAULT_OPTIONS.marquee } }]);
    expect(given.hook.result.current.binding).toBe(1);
    act(() => { given.hook.result.current.setOptions({ feather: 4 }); });
    await settle();
    expect(calls(given.call, 'photo.tool.set')).toEqual([{ binding: 1, options: { feather: 4 } }]);
    expect(given.hook.result.current.chosen?.options).toEqual({ ...DEFAULT_OPTIONS.marquee, feather: 4 });
    // An option set to what it is sends nothing; the tool chosen again as it is is not bound again.
    act(() => { given.hook.result.current.setOptions({ feather: 4 }); });
    act(() => { given.hook.result.current.pick('marquee'); });
    await settle();
    expect(calls(given.call, 'photo.tool.set')).toHaveLength(1);
    expect(calls(given.call, 'photo.tool')).toHaveLength(1);
  });

  it('binds a tool that works on a layer only with the layer chosen, and the Pixels or Mask of it', async () => {
    const given = mount();
    act(() => { given.hook.result.current.pick('brush'); });
    await settle();
    expect(calls(given.call, 'photo.tool')).toEqual([]);
    expect(given.hook.result.current.needsLayer).toBe(true);
    given.hook.rerender({ photo: 'p1', enabled: true, layer: 'y1' });
    await settle();
    expect(calls(given.call, 'photo.tool')).toEqual([{ photo: 'p1', tool: { kind: 'brush', layer: 'y1', target: 'pixels', options: DEFAULT_OPTIONS.brush } }]);
    act(() => { given.hook.result.current.setTarget('mask'); });
    await settle();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({
      photo: 'p1', tool: { kind: 'brush', layer: 'y1', target: 'mask', options: { ...DEFAULT_OPTIONS.brush, hardness: MASK_HARDNESS } },
    });
    expect(given.hook.result.current.binding).toBe(2);
  });

  it('binds the tool again on a new view, and lets it go as the viewer stops showing the photo and as the page is left', async () => {
    const given = mount();
    act(() => { given.hook.result.current.pick('wand'); });
    await settle();
    given.tell(attached());
    await settle();
    expect(calls(given.call, 'photo.tool')).toHaveLength(2);
    expect(given.hook.result.current.binding).toBe(2);
    // The LightBox, the crop tool or a comparison: nothing is bound, and the tool comes back as the photo is shown again.
    given.hook.rerender({ photo: 'p1', enabled: false, layer: null });
    await settle();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: null });
    expect(given.hook.result.current.binding).toBeNull();
    given.hook.rerender({ photo: 'p1', enabled: true, layer: null });
    await settle();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: { kind: 'wand', options: DEFAULT_OPTIONS.wand } });
    given.hook.unmount();
    await settle();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: null });
  });

  it('puts the tool away where the engine lets it go, and binds the one let go for the pointer again on the next view', async () => {
    const given = mount();
    act(() => { given.hook.result.current.pick('lasso'); });
    await settle();
    given.tell(toolState({ binding: 1, photo: 'p1', kind: 'lasso', phase: 'ended', reason: 'pointer' }));
    await settle();
    expect(given.hook.result.current.chosen).toBeNull();
    expect(given.hook.result.current.binding).toBeNull();
    expect(given.hook.result.current.stopped).toEqual({ phase: 'ended', reason: 'pointer' });
    // The engine let it go: nothing is sent.
    expect(calls(given.call, 'photo.tool')).toHaveLength(1);
    given.tell(attached());
    await settle();
    expect(given.hook.result.current.chosen?.kind).toBe('lasso');
    expect(given.hook.result.current.stopped).toBeNull();
    expect(calls(given.call, 'photo.tool')).toHaveLength(2);
    // Another photo shown: it is put away, and a new view does not bring it back.
    given.tell(toolState({ binding: 2, photo: 'p1', kind: 'lasso', phase: 'ended', reason: 'photo' }));
    await settle();
    given.tell(attached());
    await settle();
    expect(given.hook.result.current.chosen).toBeNull();
    expect(calls(given.call, 'photo.tool')).toHaveLength(2);
  });

  it('takes no word of a binding that was let go, keeps a refusal until the next stroke, and hands a job that a tool started to the jobs', async () => {
    const given = mount();
    act(() => { given.hook.result.current.pick('marquee'); });
    await settle();
    act(() => { given.hook.result.current.pick('lasso'); });
    await settle();
    expect(given.hook.result.current.binding).toBe(2);
    given.tell(toolState({ binding: 1, photo: 'p1', kind: 'marquee', phase: 'ended', reason: 'photo' }));
    await settle();
    expect(given.hook.result.current.chosen?.kind).toBe('lasso');
    given.tell(toolState({ binding: 2, photo: 'p1', kind: 'lasso', phase: 'refused', reason: 'stale' }));
    given.tell(toolState({ binding: 2, photo: 'p1', kind: 'lasso', phase: 'idle' }));
    await settle();
    expect(given.hook.result.current.stopped).toEqual({ phase: 'refused', reason: 'stale' });
    given.tell(toolState({ binding: 2, photo: 'p1', kind: 'lasso', phase: 'stroke' }));
    await settle();
    expect(given.hook.result.current.stopped).toBeNull();
    given.tell(toolState({ binding: 2, photo: 'p1', kind: 'lasso', phase: 'done', job: 'pj7' }));
    await settle();
    expect(given.jobs.adopt.mock.calls).toEqual([['pj7']]);
    expect(given.hook.result.current.state?.phase).toBe('done');
  });

  it('changes the size and the hardness with the brackets, cancels or puts the tool away with Esc, and applies with Enter', async () => {
    const given = mount({ layer: 'y1' });
    act(() => { given.hook.result.current.pick('brush'); });
    await settle();
    expect(press({ key: ']', code: 'BracketRight' }).defaultPrevented).toBe(true);
    press({ key: '[', code: 'BracketLeft' });
    press({ key: '}', code: 'BracketRight', shiftKey: true });
    press({ key: 'd', code: 'KeyD' });
    await settle();
    expect(calls(given.call, 'photo.tool.set')).toEqual([
      { binding: 1, options: { size: 44 } }, { binding: 1, options: { size: 40 } }, { binding: 1, options: { hardness: 1 } },
    ]);
    // The colours are black already: D changes nothing.
    press({ key: 'Enter' });
    given.tell(toolState({ binding: 1, photo: 'p1', kind: 'brush', phase: 'stroke' }));
    await settle();
    press({ key: 'Escape' });
    await settle();
    expect(calls(given.call, 'photo.tool.action')).toEqual([{ binding: 1, action: 'commit' }, { binding: 1, action: 'cancel' }]);
    given.tell(toolState({ binding: 1, photo: 'p1', kind: 'brush', phase: 'idle' }));
    await settle();
    // With no stroke under way, Esc puts the tool away.
    press({ key: 'Escape' });
    await settle();
    expect(given.hook.result.current.chosen).toBeNull();
    expect(calls(given.call, 'photo.tool').at(-1)).toEqual({ photo: 'p1', tool: null });
  });

  it('chooses a tool by its letter, and takes no key while no tool can be bound', async () => {
    const given = mount();
    press({ key: 'w', code: 'KeyW' });
    await settle();
    expect(given.hook.result.current.chosen?.kind).toBe('wand');
    given.hook.rerender({ photo: 'p1', enabled: false, layer: null });
    await settle();
    expect(press({ key: 'b', code: 'KeyB' }).defaultPrevented).toBe(false);
    expect(given.hook.result.current.chosen?.kind).toBe('wand');
    expect(given.hook.result.current.keys).toBeNull();
  });

  it('deselects, inverts and, with a tool that selects, selects all, and the page yields those keys to it', async () => {
    const given = mount({ layer: 'y1' });
    act(() => { given.hook.result.current.pick('brush'); });
    await settle();
    press({ key: 'd', code: 'KeyD', ctrlKey: true });
    press({ key: 'I', code: 'KeyI', ctrlKey: true, shiftKey: true });
    const all = press({ key: 'a', code: 'KeyA', ctrlKey: true });
    await settle();
    expect(calls(given.call, 'photo.select')).toEqual([{ photo: 'p1', shape: { kind: 'none' } }, { photo: 'p1', shape: { kind: 'invert' } }]);
    // Ctrl+A with the brush is the page's: it chooses every photo.
    expect(all.defaultPrevented).toBe(false);
    expect(given.hook.result.current.takes(document.body, letter('a', { ctrl: true }))).toBe(false);
    act(() => { given.hook.result.current.pick('marquee'); });
    await settle();
    expect(given.hook.result.current.takes(document.body, letter('a', { ctrl: true }))).toBe(true);
    expect(press({ key: 'a', code: 'KeyA', ctrlKey: true }).defaultPrevented).toBe(true);
    await settle();
    expect(calls(given.call, 'photo.select').at(-1)).toEqual({ photo: 'p1', shape: { kind: 'all' } });
  });

  it('makes a layer of the selection by copying or cutting the layer chosen, above it, copies it merged only where there is a clipboard, and merges down', async () => {
    const given = mount({ layer: 'y1' });
    act(() => { given.hook.result.current.pick('marquee'); });
    await settle();
    press({ key: 'j', code: 'KeyJ', ctrlKey: true });
    await settle();
    press({ key: 'J', code: 'KeyJ', ctrlKey: true, shiftKey: true });
    await settle();
    expect(calls(given.call, 'photo.selection.copy')).toEqual([{ photo: 'p1', layer: 'y1' }, { photo: 'p1', layer: 'y1', cut: true, add_layer: true }]);
    expect(given.applied).toEqual([
      // The engine commits the cut and the inserted layer atomically.
      [{ op: 'add_layer', photo: 'p1', layer: COPIED, index: 1 }],
    ]);
    // Without a clipboard of layers, Ctrl+Shift+C is the page's Copy Settings.
    expect(press({ key: 'C', code: 'KeyC', ctrlKey: true, shiftKey: true }).defaultPrevented).toBe(false);
    press({ key: 'e', code: 'KeyE', ctrlKey: true });
    await settle();
    expect(given.jobs.start.mock.calls).toEqual([['p1', { kind: 'merge', layer: 'y1' }]]);
    given.hook.unmount();

    const merged: [PhotoLayer, string][] = [];
    const other = mount({ layer: 'y2', onCopied: (layer, photo) => { merged.push([layer, photo]); } });
    act(() => { other.hook.result.current.pick('lasso'); });
    await settle();
    press({ key: 'C', code: 'KeyC', ctrlKey: true, altKey: true, shiftKey: true });
    await settle();
    expect(calls(other.call, 'photo.selection.copy')).toEqual([{ photo: 'p1', merged: true }]);
    expect(merged).toEqual([[COPIED, 'p1']]);
    // An adjustment layer has no pixels to cut; a layer via copy of it is of the picture, placed where a pixel layer goes.
    expect(await other.hook.result.current.copy('cut')).toBe(false);
    let done = false;
    await act(async () => { done = await other.hook.result.current.copy('copy'); });
    expect(done).toBe(true);
    expect(other.applied).toEqual([[{ op: 'add_layer', photo: 'p1', layer: COPIED }]]);
  });

  it('moves the pixel layer of the move tool by a pixel with the arrows, ten with Shift, one step each', async () => {
    const given = mount({ layer: 'y1' });
    act(() => { given.hook.result.current.pick('move'); });
    await settle();
    expect(press({ key: 'ArrowRight' }).defaultPrevented).toBe(true);
    press({ key: 'ArrowUp', shiftKey: true });
    await settle();
    expect(given.applied).toEqual([
      [{ op: 'set_layer', photo: 'p1', layer: 'y1', content: { kind: 'pixel', pixels: HASH, transform: [1, 0, 0, 1, 1, 0] } }],
      [{ op: 'set_layer', photo: 'p1', layer: 'y1', content: { kind: 'pixel', pixels: HASH, transform: [1, 0, 0, 1, 0, -10] } }],
    ]);
    // In the filmstrip the arrows are the page's.
    const strip = document.createElement('div');
    strip.className = 'photo-strip';
    const card = document.createElement('button');
    strip.append(card);
    document.body.append(strip);
    expect(given.hook.result.current.takes(card, key({ key: 'ArrowRight' }))).toBe(false);
  });

  it('leaves to a widget the keys that it takes itself, but Esc and Enter to the tool while a stroke is under way', async () => {
    const given = mount({ layer: 'y1' });
    act(() => { given.hook.result.current.pick('brush'); });
    await settle();
    const menu = document.createElement('div');
    menu.setAttribute('role', 'menu');
    const item = document.createElement('button');
    item.setAttribute('role', 'menuitem');
    menu.append(item);
    const slider = document.createElement('div');
    slider.setAttribute('role', 'slider');
    const stills = document.createElement('ul');
    stills.className = 'photo-still-list';
    const still = document.createElement('li');
    stills.append(still);
    document.body.append(menu, slider, stills);
    const takes = (target: Element, pressed: Key) => given.hook.result.current.takes(target, pressed);
    // A menu closes with Esc, a slider puts back what is being dragged with it, and a button is pressed with Enter.
    expect([takes(item, key({ key: 'Escape' })), takes(slider, key({ key: 'Escape' })), takes(item, key({ key: 'Enter' }))]).toEqual([false, false, false]);
    expect([takes(document.body, key({ key: 'Escape' })), takes(slider, key({ key: ']' })), takes(still, key({ key: 'Enter' }))]).toEqual([true, true, false]);
    // In a stroke, Esc and Enter are the tool's wherever the keyboard is.
    given.tell(toolState({ binding: 1, photo: 'p1', kind: 'brush', phase: 'stroke' }));
    await settle();
    expect([takes(item, key({ key: 'Escape' })), takes(slider, key({ key: 'Escape' })), takes(item, key({ key: 'Enter' }))]).toEqual([true, true, true]);
    // The arrows of a slider are its own; Ctrl+A in the list of stills chooses every still.
    act(() => { given.hook.result.current.pick('move'); });
    await settle();
    expect([takes(slider, key({ key: 'ArrowLeft' })), takes(document.body, key({ key: 'ArrowLeft' }))]).toEqual([false, true]);
    act(() => { given.hook.result.current.pick('marquee'); });
    await settle();
    expect([takes(still, letter('a', { ctrl: true })), takes(document.body, letter('a', { ctrl: true }))]).toEqual([false, true]);
  });
});
