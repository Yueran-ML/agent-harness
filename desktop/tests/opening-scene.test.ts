/**
 * The scene of the opening, apart from the page: where the prism and its light stand in windows of
 * every shape, how the beam comes to rest, and that every frame can be drawn.
 */
import { describe, expect, it } from 'vitest';
import {
  drawOpening, hitPrism, layoutFor, OPENING_SECONDS, REVEAL_SECONDS, sceneAt, spectrumAt, SPECTRUM, type Point,
} from '../src/app/opening-scene';

const sizes: [number, number][] = [[1280, 800], [800, 560], [1920, 1080], [600, 1000], [2560, 900]];
const within = ([x, y]: Point, width: number, height: number) => x > 0 && x < width && y > 0 && y < height;

describe('the scene in time', () => {
  it('begins in the dark, and ends with the light come to rest and the fan open', () => {
    const start = sceneAt(0);
    expect(start.ground).toBe(0);
    expect(start.beamLight).toBe(0);
    expect(start.fanLight).toBe(0);
    const end = sceneAt(OPENING_SECONDS);
    expect(end.ground).toBe(1);
    expect(end.beamSweep).toBe(0);
    expect(end.glass).toBeCloseTo(1);
    expect(end.within).toBe(1);
    expect(end.fanOpen).toBe(1);
    expect(end.fanReach).toBe(1);
    expect(end.fanLight).toBeGreaterThan(0.8);
    // Past its end it stands at its last frame.
    expect(sceneAt(OPENING_SECONDS + 10)).toEqual(end);
    expect(sceneAt(-1)).toEqual(start);
  });

  it('sweeps the beam down onto the glass before the light goes through it, and opens the fan after', () => {
    let previous = sceneAt(0).beamSweep;
    for (let t = 0.1; t <= OPENING_SECONDS; t += 0.1) {
      const state = sceneAt(t);
      // From above, only ever downward, never past where it rests.
      expect(state.beamSweep).toBeGreaterThanOrEqual(previous - 1e-9);
      expect(state.beamSweep).toBeLessThanOrEqual(0);
      previous = state.beamSweep;
      if (state.within > 0) expect(Math.abs(state.beamSweep)).toBeLessThan(0.01);
      if (state.fanOpen > 0) expect(state.within).toBeGreaterThan(0);
    }
    expect(REVEAL_SECONDS).toBeLessThan(OPENING_SECONDS);
    expect(sceneAt(REVEAL_SECONDS).fanOpen).toBeGreaterThan(0.5);
  });
});

describe('the scene in a window', () => {
  it.each(sizes)('stands the prism and its light inside a window of %i by %i, above the name', (width, height) => {
    const layout = layoutFor(width, height);
    for (const corner of layout.prism) {
      expect(within(corner, width, height)).toBe(true);
      // The name comes up at two thirds of the height.
      expect(corner[1]).toBeLessThan(height * 0.64);
    }
    expect(within(layout.entry, width, height)).toBe(true);
    expect(within(layout.exit, width, height)).toBe(true);
    // The beam comes from the left, and the fan leaves to the right and rises.
    expect(Math.cos(layout.beamBack)).toBeLessThan(0);
    for (const angle of layout.fan) {
      expect(Math.cos(angle)).toBeGreaterThan(0);
      expect(Math.sin(angle)).toBeLessThan(0);
    }
    // Violet, turned most, rises above red.
    expect(Math.sin(layout.fan[1])).toBeLessThan(Math.sin(layout.fan[0]));
  });

  it('lets the beam at rest meet the glass where the light goes in', () => {
    const layout = layoutFor(1280, 800);
    const from: Point = [layout.entry[0] + Math.cos(layout.beamBack) * 600, layout.entry[1] + Math.sin(layout.beamBack) * 600];
    const hit = hitPrism(from, layout.beamBack + Math.PI, layout.prism);
    expect(hit).toBeCloseTo(600, 3);
    // And a beam that goes above it meets nothing.
    expect(hitPrism(from, layout.beamBack + Math.PI - 0.5, layout.prism)).toBeNull();
  });

  it('runs the spectrum from red to violet', () => {
    expect(spectrumAt(0)).toEqual([...SPECTRUM[0][1]]);
    expect(spectrumAt(1)).toEqual([...SPECTRUM[SPECTRUM.length - 1][1]]);
    expect(spectrumAt(-3)).toEqual(spectrumAt(0));
    expect(spectrumAt(0.33)).toEqual([255, 214, 90]);
  });
});

describe('drawing the scene', () => {
  /** A context that takes every call, as a canvas would; its canvas has no fan to be drawn on. */
  function context(width: number, height: number) {
    const calls: string[] = [];
    const gradient = { addColorStop: (offset: number) => { if (!(offset >= 0 && offset <= 1)) throw new Error(`offset ${offset}`); } };
    const fake = new Proxy({}, {
      get: (_target, name) => name === 'canvas' ? { width, height } : (...args: number[]) => {
        calls.push(String(name));
        if (args.some(arg => typeof arg === 'number' && !Number.isFinite(arg))) throw new Error(`${String(name)}(${args.join(', ')})`);
        return String(name).startsWith('create') ? gradient : undefined;
      },
      set: () => true,
    });
    return { fake: fake as unknown as CanvasRenderingContext2D, calls };
  }

  it.each(sizes)('draws every frame in a window of %i by %i, with nothing that is not a number', (width, height) => {
    for (let t = 0; t <= OPENING_SECONDS + 0.5; t += 0.05) {
      const { fake, calls } = context(width * 2, height * 2);
      drawOpening(fake, width, height, t, 2);
      expect(calls[0]).toBe('save');
      expect(calls.at(-1)).toBe('restore');
    }
  });
});
