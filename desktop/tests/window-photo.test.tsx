// @vitest-environment jsdom
/**
 * The Window controls of the Color page on photos (the photo tiers' L5): the palette binds the windows of a photo's grade, of its
 * current version or of an adjustment layer of it, by the photo that the viewer shows and no timeline; and the viewer takes the
 * pointer on a frame of that photo alone, as it takes it on a frame of its timeline.
 */
import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { circularWindow, photoOf, useWindows } from '../src/studio/color/WindowPalette';
import { useViewerInput } from '../src/studio/color/useViewerInput';
import { newCorrectorNode } from '../src/studio/color/nodeEdits';
import type { Comparison } from '../src/studio/color/useComparison';
import type { EngineEvent, GradeNode, PowerWindow, Target, ViewPointer } from '../src/studio/engine';
import { settle } from './colorEngine';

afterEach(cleanup);

const node = (windows: PowerWindow[]): GradeNode => ({ ...newCorrectorNode('n2'), params: { ...newCorrectorNode('n2').params, windows } } as GradeNode);
const photoGrade: Target = { level: 'photo', photo: 'p1' };
// The grade of an adjustment layer of the photo (`Target::Layer`), as the Color page grades it where its subject names the layer.
const layerGrade = { level: 'layer', photo: 'p1', layer: 'y30' } as unknown as Target;

/** The palette's windows of `target`, a corrector with one Circular window, while the viewer shows `photo`. */
function windowsOf(target: Target, photo: string | null, timeline: string | null = null) {
  const corrected = node([circularWindow('w1')]);
  return renderHook(() => useWindows({ session: 1, revision: 4, timeline, photo, target, clip: null, node: corrected, realNode: corrected,
    complete: true, editing: { run: vi.fn(), step: vi.fn(), problem: null, setProblem: vi.fn() }, tool: 'window', frame: 0, clock: 'clip' })).result.current;
}

describe('the windows of a photo in the palette', () => {
  it('names the photo of a grade, of its version or of an adjustment layer of it, and nothing of any other grade', () => {
    expect(photoOf(photoGrade)).toBe('p1');
    expect(photoOf(layerGrade)).toBe('p1');
    expect(photoOf({ level: 'clip', timeline: 't1', clip: 'c1' })).toBeNull();
    expect(photoOf({ level: 'timeline', timeline: 't1' })).toBeNull();
    expect(photoOf(null)).toBeNull();
  });

  it.each([['its version', photoGrade], ['an adjustment layer of it', layerGrade]] as const)(
    'binds the windows of the grade of %s by the photo shown and no timeline', (_, target) => {
      const { selection, enabled } = windowsOf(target, 'p1');
      expect(enabled).toBe(true);
      expect(selection).toEqual({ monitor: 'timeline', revision: 4, photo: 'p1', target, node: 'n2', selected: 'w1', visible: true, outline: true,
        tool: 'window' });
      expect(selection).not.toHaveProperty('timeline');
      expect(selection).not.toHaveProperty('clip');
    });

  it('binds nothing of a photo that the viewer does not show, and edits its windows by their numbers still', () => {
    for (const shown of ['p2', null]) {
      const { selection, enabled, selected } = windowsOf(photoGrade, shown);
      expect(selection).toBeNull();
      expect(enabled).toBe(true);
      expect(selected?.id).toBe('w1');
    }
    // A timeline that the page names beside it changes nothing: the photo's grade is bound by the photo alone.
    expect(windowsOf(photoGrade, 'p1', 't1').selection).toMatchObject({ photo: 'p1' });
    expect(windowsOf(photoGrade, 'p1', 't1').selection).not.toHaveProperty('timeline');
  });

  it('binds the windows of a clip by its timeline, as before', () => {
    const { selection } = windowsOf({ level: 'clip', timeline: 't1', clip: 'c1' }, null, 't1');
    expect(selection).toMatchObject({ monitor: 'timeline', timeline: 't1', target: { level: 'clip', timeline: 't1', clip: 'c1' } });
    expect(selection).not.toHaveProperty('photo');
  });
});

/** A frame of the view (`snapshot` of `view.pointer`): of the photo or of the timeline that `of` names, showing binding 10's controls. */
const frame = (of: { photo?: string; timeline?: string }) => ({ revision: 1, ...of, frame: 0, canvas: [128, 72], ready: true, editable: true,
  comparison: 'off', window: { binding: 10, selected: 'w1' } }) as unknown as ViewPointer['snapshot'];
const down = (event: number, snapshot: ViewPointer['snapshot']): ViewPointer => ({ monitor: 'timeline', instance: 1, event,
  presentation: { serial: 1, tag: 1, map: { surface: [256, 144], picture: [128, 72], dest: [0, 0, 256, 144] } }, snapshot,
  kind: 'down', button: 'left', buttons: ['left'], x: 64, y: 36, inside: true, window: { x: 128, y: 72 }, shift: false, ctrl: false, alt: false });

/** The viewer's input on the photo `p1` shown in place of the timeline, with the windows of its grade bound (binding 10). */
function mountPhoto() {
  const listeners = new Set<(event: EngineEvent) => void>();
  let nextBinding = 10;
  const call = vi.fn((method: string, _params: unknown, _context?: unknown) => {
    if (method === 'view.viewport') {
      return Promise.resolve({ ok: true as const, result: { monitor: 'timeline', mode: 'fit', instance: 1, geometry: { surface: [256, 144], picture: [128, 72] } } });
    }
    if (method === 'window.bind') {
      const binding = nextBinding++;
      return Promise.resolve({ ok: true as const, result: { binding, sequence: (binding - 9) * 10 } });
    }
    if (method === 'window.input' || method === 'window.unbind') return new Promise<never>(() => {});
    return Promise.resolve({ ok: true as const, result: {} });
  });
  const element = document.createElement('section'); element.tabIndex = -1; document.body.append(element);
  const props: Parameters<typeof useViewerInput>[0] = {
    bridge: { call, onEvent: listener => { listeners.add(listener); return () => { listeners.delete(listener); }; } },
    session: 1, native: true, loaded: true, timeline: null, photo: 'p1', tool: 'window', intention: 0,
    selection: { monitor: 'timeline', revision: 1, photo: 'p1', target: photoGrade, node: 'n2', selected: 'w1', visible: true, outline: true,
      tool: 'window' },
    comparison: { splitting: false, pointerCursor: null, handlePointer: vi.fn(), resetPointer: vi.fn() } as unknown as Comparison,
    viewer: { current: element }, onMenu: vi.fn(), onWindowState: vi.fn(),
  };
  renderHook(at => useViewerInput(at), { initialProps: props });
  const notify = (pointer: ViewPointer) => act(() => listeners.forEach(listener => listener({ kind: 'notification', session: 1, method: 'view.pointer',
    params: pointer })));
  return { call, notify, inputs: () => call.mock.calls.filter(([method]) => method === 'window.input').map(([, params]) => params) };
}

describe('the viewer on a photo', () => {
  it('binds the windows of the photo by the photo, and captures a down on a frame of that photo', async () => {
    const h = mountPhoto(); await settle();
    const binds = h.call.mock.calls.filter(([method]) => method === 'window.bind').map(([, params]) => params);
    expect(binds).toEqual([{ monitor: 'timeline', revision: 1, photo: 'p1', target: photoGrade, node: 'n2', selected: 'w1', visible: true,
      outline: true, tool: 'window' }]);
    h.notify(down(20, frame({ photo: 'p1' }))); await settle();
    expect(h.inputs()).toEqual([{ binding: 10, kind: 'down', event: 20 }]);
  });

  it.each([['another photo', { photo: 'p2' }], ['the timeline', { timeline: 't1' }]] as const)(
    'takes no down on a frame of %s', async (_, of) => {
      const h = mountPhoto(); await settle();
      h.notify(down(20, frame(of))); await settle();
      expect(h.inputs()).toEqual([]);
      // Nor is a later down on the photo's own frame held up by it.
      h.notify(down(21, frame({ photo: 'p1' }))); await settle();
      expect(h.inputs()).toEqual([{ binding: 10, kind: 'down', event: 21 }]);
    });
});
