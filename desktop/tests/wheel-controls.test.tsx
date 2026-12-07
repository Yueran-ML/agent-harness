// @vitest-environment jsdom
/**
 * The controls that the wheel moves by steps, as a Mac tells the wheel and as Windows does (`src/studio/wheel.ts`): the fader,
 * the knob, the Q of a band of the EQ and the Radius of the Blur palette. On macOS a trackpad tells a swipe by tens of events of
 * a few pixels, which add up to a step for each detent of 40 pixels, so that thirty events of 4 pixels move a control as far as
 * three notches of a mouse do on Windows; there a turn with Shift held is told sideways, and makes the fine steps that Shift
 * makes on Windows. On Windows each event is a step, as it was.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { EqPanel } from '../src/studio/audio/EqPanel';
import { Fader } from '../src/studio/audio/Fader';
import { Knob } from '../src/studio/audio/Knob';
import { defaultEq } from '../src/studio/audio/processorModel';
import { fullCorrector } from '../src/studio/color/corrector';
import { Palettes } from '../src/studio/color/Palettes';
import type { EditedNode } from '../src/studio/color/useNodeEdit';
import type { Timeline } from '../src/studio/engine';
import { likeABrowser } from './mounted';
import { timeline } from './timeline-fixture';

beforeEach(() => {
  likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
});
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });

const on = (platform: string) => vi.stubGlobal('columbina', { platform });
/** Turns of the wheel over an element, one event each; whether each was kept from the page beneath (its default prevented). */
const turn = (element: Element, turns: readonly WheelEventInit[]) => turns.map(init => !fireEvent.wheel(element, init));
/** A swipe of a trackpad, or the notches of a mouse: `count` events that turn `deltaY` each. */
const swipe = (count: number, deltaY: number): WheelEventInit[] => Array.from({ length: count }, () => ({ deltaY }));

function fader() {
  const change = vi.fn<(value: number) => void>(), start = vi.fn(() => true), end = vi.fn();
  render(<Fader label="Gain" value={0} onStart={start} onChange={change} onEnd={end} onCancel={() => {}} onCommit={change} />);
  return { cap: screen.getByRole('slider', { name: 'Gain' }), start, end, values: () => change.mock.calls.map(([value]) => value) };
}

describe('the wheel over a fader', () => {
  it('moves it on macOS by a step of 0.5 dB for each detent that a swipe adds up to, as three notches move it on Windows', () => {
    on('darwin');
    const mac = fader();
    // Every event of the swipe is kept from the page beneath, whether it makes a step or not.
    expect(turn(mac.cap, swipe(30, -4))).toEqual(Array.from({ length: 30 }, () => true));
    expect(mac.values()).toEqual([0.5, 1, 1.5]);
    cleanup(); on('win32');
    const windows = fader();
    turn(windows.cap, swipe(3, -100));
    expect(windows.values()).toEqual(mac.values());
  });

  it('keeps a slow swipe on macOS one gesture while its events come, and ends it once the wheel rests', () => {
    vi.useFakeTimers(); on('darwin');
    const mac = fader();
    // Twenty events a tenth of a second apart: a step at the tenth and at the twentieth, nine events without a step between.
    for (let at = 0; at < 20; at++) { fireEvent.wheel(mac.cap, { deltaY: -4 }); act(() => { vi.advanceTimersByTime(100); }); }
    expect(mac.values()).toEqual([0.5, 1]);
    expect(mac.start).toHaveBeenCalledTimes(1);
    expect(mac.end).not.toHaveBeenCalled();
    act(() => { vi.advanceTimersByTime(500); });
    expect(mac.end).toHaveBeenCalledTimes(1);
  });

  it('takes every event for a step on Windows, however small, as it did', () => {
    on('win32');
    const windows = fader();
    turn(windows.cap, swipe(3, -4));
    expect(windows.values()).toEqual([0.5, 1, 1.5]);
    turn(windows.cap, [{ deltaY: 400 }]);
    expect(windows.values().at(-1)).toBe(1);
  });

  it('makes fine steps of 0.1 dB on macOS for a turn with Shift held, which macOS tells sideways', () => {
    on('darwin');
    const mac = fader();
    // A detent of 40 pixels is one fine step down; a turn of 100 pixels is two, and keeps the rest of a detent.
    expect(turn(mac.cap, [{ deltaX: 40, deltaY: 0, shiftKey: true }])).toEqual([true]);
    expect(mac.values()).toEqual([-0.1]);
    expect(turn(mac.cap, [{ deltaX: 100, deltaY: 0, shiftKey: true }])).toEqual([true]);
    expect(mac.values()[1]).toBeCloseTo(-0.3);
    // Without Shift a sideways swipe is no turn of the fader, and the page beneath scrolls.
    expect(turn(mac.cap, [{ deltaX: 40, deltaY: 0 }])).toEqual([false]);
    expect(mac.values()).toHaveLength(2);
  });

  it('leaves a sideways turn with Shift held to the page on Windows, as it did', () => {
    on('win32');
    const windows = fader();
    expect(turn(windows.cap, [{ deltaX: 100, deltaY: 0, shiftKey: true }])).toEqual([false]);
    expect(windows.values()).toEqual([]);
    // Windows tells the wheel with Shift held up and down, a fine step for each event.
    turn(windows.cap, [{ deltaY: 100, shiftKey: true }]);
    expect(windows.values()).toEqual([-0.1]);
  });
});

function knob() {
  const change = vi.fn<(value: number) => void>(), start = vi.fn(() => true);
  render(<Knob label="Ratio" value={1} min={0} max={10} fallback={1} onStart={start} onChange={change} onEnd={() => {}} onCancel={() => {}} onCommit={change} />);
  return { cap: screen.getByRole('slider', { name: 'Ratio' }), start, values: () => change.mock.calls.map(([value]) => value) };
}

describe('the wheel over a knob', () => {
  it('turns it on macOS by a step for each detent that a swipe adds up to, as three notches turn it on Windows', () => {
    on('darwin');
    const mac = knob();
    turn(mac.cap, swipe(30, -4));
    expect(mac.values()).toHaveLength(3);
    expect(mac.values()[2]).toBeCloseTo(1.3);
    cleanup(); on('win32');
    const windows = knob();
    turn(windows.cap, swipe(3, -100));
    expect(windows.values()).toEqual(mac.values());
    // On Windows each event is a step, however small.
    cleanup();
    const small = knob();
    turn(small.cap, swipe(3, -4));
    expect(small.values()).toEqual(mac.values());
  });

  it('makes fine steps on macOS for a turn with Shift held, told sideways, and leaves it to the page on Windows', () => {
    on('darwin');
    const mac = knob();
    expect(turn(mac.cap, [{ deltaX: 40, deltaY: 0, shiftKey: true }])).toEqual([true]);
    expect(mac.values()).toHaveLength(1);
    expect(mac.values()[0]).toBeCloseTo(0.99);
    cleanup(); on('win32');
    const windows = knob();
    expect(turn(windows.cap, [{ deltaX: 40, deltaY: 0, shiftKey: true }])).toEqual([false]);
    expect(windows.values()).toEqual([]);
  });
});

/** The EQ of a track, with an engine that applies what it is sent, as the panel's tests have it. */
function eq() {
  let model: Timeline = { ...timeline([]), tracks: [{ id: 'a', name: 'Voice', kind: 'audio', enabled: true, locked: false, clips: [], transitions: [],
    strip: { eq: defaultEq() } as never }] };
  let revision = 4;
  function Host() {
    const [state, set] = useState({ timeline: model, revision });
    const bridge = { call: async (method: string, params: { frequencies?: number[]; ops?: { patch: { strip: Record<string, unknown> } }[] }) => {
      if (method === 'audio.eq_response') return { ok: true, result: { revision, sample_rate: 48000, frequencies: params.frequencies, gain_db: params.frequencies!.map(() => 0) } };
      if (method === 'transaction.apply') {
        model = structuredClone(model);
        const strip = (model.tracks[0] as unknown as { strip: Record<string, unknown> }).strip;
        const merge = (into: Record<string, unknown>, patch: Record<string, unknown>) => {
          for (const [key, value] of Object.entries(patch)) {
            if (value && typeof value === 'object' && !Array.isArray(value)) merge((into[key] ??= {}) as Record<string, unknown>, value as Record<string, unknown>);
            else into[key] = value;
          }
        };
        for (const op of params.ops!) merge(strip, op.patch.strip);
        revision++; set({ timeline: { ...model, tracks: [...model.tracks] }, revision });
        return { ok: true, result: { revision, done: [] } };
      }
      throw new Error(method);
    } } as unknown as Pick<EngineBridge, 'call'>;
    return <EqPanel bridge={bridge} session={1} {...state} target={{ track: 'a' }} />;
  }
  render(<Host />);
  return { q: () => (model.tracks[0] as unknown as { strip: { eq: { bands: { q: number }[] } } }).strip.eq.bands[1].q };
}

describe('the wheel over a band of the EQ', () => {
  it('changes its Q on macOS by a step for each detent that a swipe adds up to, as three notches change it on Windows', async () => {
    on('darwin');
    const mac = eq(); await settle();
    turn(screen.getByRole('slider', { name: 'EQ band 2' }), swipe(30, -4)); await settle();
    // Taken before the panel goes, which cancels the gesture of the wheel that is not over.
    const turned = mac.q();
    expect(turned).toBeCloseTo(1.331);
    cleanup(); on('win32');
    const windows = eq(); await settle();
    turn(screen.getByRole('slider', { name: 'EQ band 2' }), swipe(3, -100)); await settle();
    expect(windows.q()).toBe(turned);
  });
});

/** The Blur palette of a corrector, with an engine that holds every answer, as the palette's tests have it. */
function blur() {
  const call = vi.fn(() => new Promise<never>(() => {}));
  const edited: EditedNode = { bridge: { call }, session: 1, revision: 10, target: { level: 'clip', timeline: 't1', clip: 'c1' },
    clip: 'c1', clock: 'source-clock', timelineFrame: 0, playing: false,
    node: { id: 'n1', kind: 'corrector', label: '', enabled: true, params: fullCorrector({}) }, frame: 0, onFailure: vi.fn() };
  render(<Palettes merged={false} left="primaries" center="blur" last="center" right="scopes" onLeft={() => {}} onCenter={() => {}} onRight={() => {}} edited={edited} />);
  return {
    bar: document.querySelector('[data-test="blur-radius-r"]')!,
    radius: () => document.querySelector<HTMLInputElement>('[data-field="blur.radius.g"] input')!.value,
  };
}

describe('the wheel over Radius of the Blur palette', () => {
  it('moves it on macOS by 0.01 for each detent that a swipe adds up to, as three notches move it on Windows', () => {
    on('darwin');
    const mac = blur();
    expect(turn(mac.bar, swipe(30, -4)).every(Boolean)).toBe(true);
    expect(mac.radius()).toBe('0.53');
    cleanup(); on('win32');
    const windows = blur();
    turn(windows.bar, swipe(3, -100));
    expect(windows.radius()).toBe('0.53');
    // On Windows each event is a notch, however small.
    cleanup();
    const small = blur();
    turn(small.bar, swipe(3, -4));
    expect(small.radius()).toBe('0.53');
  });
});
