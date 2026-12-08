// @vitest-environment jsdom
/**
 * The opening as it is on the screen: drawn frame by frame, the name that comes up and is the way
 * in, every key and click that leaves it, the window that is not shown yet, less motion, and a
 * canvas that cannot be drawn on.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { OPENING_SECONDS, REVEAL_SECONDS } from '../src/app/opening-scene';
import { StartupVideo } from '../src/StartupVideo';

/** A context of a canvas that takes every call and keeps how many there were of each. */
function fakeContext(canvas: HTMLCanvasElement, calls: Map<string, number>) {
  const gradient = { addColorStop: () => {} };
  return new Proxy({}, {
    get: (_target, name) => {
      if (name === 'canvas') return canvas;
      return (..._args: unknown[]) => {
        calls.set(String(name), (calls.get(String(name)) ?? 0) + 1);
        return String(name).startsWith('create') ? gradient : undefined;
      };
    },
    set: () => true,
  });
}

let calls: Map<string, number>;
let frames: { id: number; step: FrameRequestCallback }[];
let now: number;
let reduced: boolean;
let hidden: boolean;
let drawable: boolean;

beforeEach(() => {
  calls = new Map();
  frames = [];
  now = 1000;
  reduced = false;
  hidden = false;
  drawable = true;
  let next = 1;
  vi.stubGlobal('requestAnimationFrame', (step: FrameRequestCallback) => {
    frames.push({ id: next, step });
    return next++;
  });
  vi.stubGlobal('cancelAnimationFrame', (id: number) => { frames = frames.filter(frame => frame.id !== id); });
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: query.includes('reduce') && reduced, media: query, addEventListener: () => {}, removeEventListener: () => {},
  }));
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => (hidden ? 'hidden' : 'visible'));
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function (this: HTMLCanvasElement) {
    return drawable ? fakeContext(this, calls) as unknown as CanvasRenderingContext2D : null;
  } as typeof HTMLCanvasElement.prototype.getContext);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** Let the frames come, `count` of them, `ms` apart. */
function advance(count: number, ms = 1000 / 60) {
  for (let i = 0; i < count; i++) {
    const due = frames;
    frames = [];
    now += ms;
    act(() => { for (const frame of due) frame.step(now); });
  }
}
/** Play through `seconds` of the scene, at sixty frames a second. */
const playFor = (seconds: number) => advance(Math.ceil(seconds * 60) + 1);

function open() {
  const onComplete = vi.fn();
  const onMutedChange = vi.fn();
  render(<StartupVideo onComplete={onComplete} hasBackgroundMusic muted={false} onMutedChange={onMutedChange} />);
  const opening = screen.getByRole('dialog', { name: 'Opening' });
  return { onComplete, onMutedChange, opening, playback: () => opening.getAttribute('data-playback') };
}

describe('the opening, drawn as it plays', () => {
  it('plays at once, brings up the name while the light settles, and stands still at its end', () => {
    const { opening, playback } = open();
    expect(playback()).toBe('playing');
    expect(opening.querySelector('canvas')).not.toBeNull();
    expect(opening.querySelector('video')).toBeNull();
    expect(screen.getByRole('button', { name: /Skip/ })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Clavilux' })).toBeNull();

    playFor(REVEAL_SECONDS - 0.2);
    expect(playback()).toBe('playing');
    expect(calls.get('fillRect')).toBeGreaterThan(REVEAL_SECONDS * 50);
    playFor(0.3);
    expect(playback()).toBe('revealing');
    expect(screen.getByRole('button', { name: 'Clavilux' })).toBeTruthy();

    playFor(OPENING_SECONDS - REVEAL_SECONDS);
    expect(playback()).toBe('finished');
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Clavilux' }));
    // Nothing more is drawn once it stands still.
    expect(frames).toHaveLength(0);
  });

  it('does not skip what it was in the middle of when the window was away', () => {
    const { playback } = open();
    advance(2);
    // Ten seconds without a frame are a quarter of a second of the scene.
    advance(1, 10_000);
    expect(playback()).toBe('playing');
  });

  it('plays again from its start when asked to', () => {
    const { playback } = open();
    playFor(OPENING_SECONDS + 0.1);
    expect(playback()).toBe('finished');
    fireEvent.click(screen.getByRole('button', { name: /Play it again/ }));
    expect(playback()).toBe('playing');
    expect(screen.queryByRole('button', { name: 'Clavilux' })).toBeNull();
    playFor(OPENING_SECONDS + 0.1);
    expect(playback()).toBe('finished');
  });
});

describe('leaving the opening', () => {
  it('leaves with any key while it plays, once', () => {
    const { onComplete } = open();
    advance(10);
    fireEvent.keyDown(window, { key: 'a' });
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(onComplete).toHaveBeenCalledTimes(1);
  });

  it('leaves with a key or with the name at its end', () => {
    const first = open();
    playFor(OPENING_SECONDS + 0.1);
    fireEvent.keyDown(window, { key: 'x' });
    expect(first.onComplete).toHaveBeenCalledTimes(1);
    cleanup();

    const second = open();
    playFor(OPENING_SECONDS + 0.1);
    fireEvent.click(screen.getByRole('button', { name: 'Clavilux' }));
    expect(second.onComplete).toHaveBeenCalledTimes(1);
  });

  it('leaves with a click on the scene, and not with one on its controls', () => {
    const { onComplete, onMutedChange, opening } = open();
    fireEvent.click(screen.getByRole('button', { name: /sound/i }));
    expect(onMutedChange).toHaveBeenCalledWith(true);
    expect(onComplete).not.toHaveBeenCalled();
    fireEvent.click(opening.querySelector('canvas')!);
    expect(onComplete).toHaveBeenCalledTimes(1);
  });

  it('leaves a key alone that is pressed with Ctrl', () => {
    const { onComplete } = open();
    fireEvent.keyDown(window, { key: 'r', ctrlKey: true });
    expect(onComplete).not.toHaveBeenCalled();
  });
});

describe('an opening that does not play at once', () => {
  it('shows its last frame and does not move where less motion is asked for', () => {
    reduced = true;
    const { playback } = open();
    expect(playback()).toBe('finished');
    expect(frames).toHaveLength(0);
    // The last frame is drawn, the fan of light in it.
    expect(calls.get('createConicGradient')).toBeGreaterThan(0);
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Clavilux' }));
  });

  it('waits for a window that is not on the screen, and plays when it comes or with Enter', () => {
    hidden = true;
    const first = open();
    expect(first.playback()).toBe('waiting');
    expect(frames).toHaveLength(0);
    expect(screen.getByRole('button', { name: /Play the opening/ })).toBeTruthy();
    hidden = false;
    act(() => { document.dispatchEvent(new Event('visibilitychange')); });
    expect(first.playback()).toBe('playing');
    cleanup();

    hidden = true;
    const second = open();
    fireEvent.keyDown(window, { key: 'Enter' });
    expect(second.playback()).toBe('playing');
    expect(second.onComplete).not.toHaveBeenCalled();
  });

  it('says so where the canvas cannot be drawn on, and still lets one in', () => {
    drawable = false;
    const { onComplete, playback } = open();
    advance(1);
    expect(playback()).toBe('failed');
    expect(screen.getByRole('status').textContent).toBe('The opening cannot be played.');
    expect(screen.queryByRole('button', { name: /Play it again/ })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Clavilux' }));
    expect(onComplete).toHaveBeenCalledTimes(1);
  });
});
