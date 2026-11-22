// @vitest-environment jsdom
/**
 * What one clip of a lane drawn as elements mounts at the width it has (`clipDetail`, `ClipView`):
 * everything at the zoom that a timeline opens at; at half an hour in the view, its block and what
 * can be seen at its width. The nodes of a clip are counted and held under what was worked out by
 * reading (`NODES`), which the first run is to confirm. A narrow clip is chosen, and called by its
 * name, as a wide one is.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { emptyGrade, type Clip, type Timeline as TimelineModel } from '../src/studio/engine';
import { CLIP_DETAIL, clipDetail } from '../src/studio/timeline/clipDetail';
import { HEADER_WIDTH } from '../src/studio/timeline/geometry';
import { aBrowser, Shown, show } from './timeline-coarse-fixture';
import { clip } from './timeline-fixture';
import { readyBridge } from './timeline-perf-fixture';

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

/**
 * The nodes of one clip element, itself and everything in it, each worked out by reading and an
 * upper bound until the first run counts it.
 */
const NODES = {
  /**
   * A clip of sound of 400 frames at 4 px a frame (1600 px, all of it in the window): its block; its name; the box of its
   * waveform and four tiles of two channels, an svg and two paths each; and the gain line with the fades, twelve: an svg,
   * the group of the line, one segment (a group and two paths), the group of the fades, and at each end a group, a
   * handle and its title. As many as before: at this width all of it can be seen and taken hold of.
   */
  soundAtUsualZoom: 1 + 1 + 1 + 4 * 3 + 12, // 27, from reading
  /** The same clip at 0.04 px a frame, half an hour in the view (16 px): its block and its waveform of one tile. It mounted 18 before: its name and the gain line with the fades as well. */
  soundAtHalfAnHour: 1 + 1 + 3, // 5, from reading
  /** A clip of sound of 1000 frames at 0.04 px a frame (40 px): its block, its name and its waveform of one tile. 18 before. */
  longerSoundAtHalfAnHour: 1 + 1 + 1 + 3, // 6, from reading
  /** A clip of picture wide enough for its name: its block and its name, as before. */
  picture: 2,
} as const;

const WIDTH = 1200;
/** The row of the one track of these timelines, under the ruler. */
const ROW_Y = 60;
const sound = (clips: Clip[]): TimelineModel => ({
  id: 't1', name: 'Main', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, grade: emptyGrade(),
  tracks: [{ id: 'a1', kind: 'audio', name: 'A1', enabled: true, locked: false, clips, transitions: [] }],
});
const picture = (clips: Clip[]): TimelineModel => ({ ...sound(clips), tracks: [{ id: 'v1', kind: 'video', name: 'V1', enabled: true, locked: false, clips, transitions: [] }] });

/** A timeline at `scale` px a frame, its waveforms ready. */
async function mount(model: TimelineModel, scale: number) {
  aBrowser(WIDTH, 400);
  const onSelection = vi.fn();
  const bridge = readyBridge();
  render(<Shown timeline={model} start={{ scale }} call={bridge.call as EngineBridge['call']} onSelection={onSelection} />);
  await settle();
  return { onSelection };
}
/** The waveforms come from the engine at once, and are drawn once they have come and the deferred draw has run. */
const settle = () => act(async () => { for (let at = 0; at < 5; at++) await new Promise(resolve => setTimeout(resolve, 0)); });
const clipOf = (id: string) => document.querySelector<HTMLElement>(`[data-clip="${id}"]`)!;
/** The nodes of a clip element: itself and every element in it. */
const nodesOf = (id: string) => 1 + clipOf(id).querySelectorAll('*').length;
/** What of a clip is mounted: its name, its waveform, and its gain line with the fades. */
const partsOf = (id: string) => ({
  name: clipOf(id).querySelector('.timeline-clip-name') !== null,
  wave: clipOf(id).querySelector('.timeline-wave-tiles, .timeline-wave-status') !== null,
  overlay: clipOf(id).querySelector(`[data-testid="audio-overlay-${id}"]`) !== null,
});

describe('the detail of a clip by its width', () => {
  it('is its block alone under twelve pixels, its waveform from twelve, its name from twenty and its gain line from sixty-four', () => {
    expect([0, 11.9, 12, 19.9, 20, 63.9, 64, 4000].map(clipDetail)).toEqual([0, 0, 1, 1, 2, 2, 3, 3]);
    expect(CLIP_DETAIL).toEqual({ wavePx: 12, namePx: 20, overlayPx: 64 });
  });
});

describe('a clip of a lane drawn as elements', () => {
  it('mounts everything of a clip of sound at the zoom that a timeline opens at, in no more nodes than were counted of it', async () => {
    await mount(sound([clip('c1', 0, 400)]), 4);
    expect(partsOf('c1')).toEqual({ name: true, wave: true, overlay: true });
    expect(clipOf('c1').querySelectorAll('[data-waveform][data-tile]').length).toBeGreaterThan(0);
    expect(nodesOf('c1')).toBeLessThanOrEqual(NODES.soundAtUsualZoom);
  });

  it('mounts of a clip of sound sixteen pixels wide its block and its waveform only, and is called by its name all the same', async () => {
    await mount(sound([clip('c1', 0, 400)]), 0.04);
    expect(partsOf('c1')).toEqual({ name: false, wave: true, overlay: false });
    expect(nodesOf('c1')).toBeLessThanOrEqual(NODES.soundAtHalfAnHour);
    // Its name is its label, and its tooltip says it and where it lies, as that of a wide clip.
    expect(screen.getByRole('option', { name: 'Interview' })).toBe(clipOf('c1'));
    expect(clipOf('c1').title).toBe('Interview · 00:00:00:00 – 00:00:16:00');
  });

  it('mounts the name of a clip of sound forty pixels wide, and not its gain line nor its fades', async () => {
    await mount(sound([clip('c1', 0, 1000)]), 0.04);
    expect(partsOf('c1')).toEqual({ name: true, wave: true, overlay: false });
    expect(clipOf('c1').hasAttribute('aria-label')).toBe(false);
    expect(nodesOf('c1')).toBeLessThanOrEqual(NODES.longerSoundAtHalfAnHour);
  });

  it('mounts what can be seen at each width as the view is zoomed, and takes it away again as it is zoomed out', async () => {
    // A clip of a hundred frames: 10, 15, 30 and 70 pixels wide, and back to 10.
    await mount(sound([clip('c1', 0, 100)]), 0.1);
    const seen = [partsOf('c1')];
    for (const scale of [0.15, 0.3, 0.7, 0.1]) {
      await show({ scale });
      await settle();
      seen.push(partsOf('c1'));
    }
    expect(seen).toEqual([
      { name: false, wave: false, overlay: false },
      { name: false, wave: true, overlay: false },
      { name: true, wave: true, overlay: false },
      { name: true, wave: true, overlay: true },
      { name: false, wave: false, overlay: false },
    ]);
  });

  it('draws a clip of picture as its block and its name where the name can be read, and as its block alone, named by its label, below', async () => {
    await mount(picture([clip('c1', 0, 400)]), 4);
    expect(nodesOf('c1')).toBe(NODES.picture);
    await show({ scale: 0.04 });
    expect(nodesOf('c1')).toBeLessThanOrEqual(NODES.picture);
    await show({ scale: 0.01 });
    expect(nodesOf('c1')).toBe(1);
    expect(screen.getByRole('option', { name: 'Interview' })).toBe(clipOf('c1'));
  });

  it('chooses a narrow clip that is pressed, as a wide one, and says it is chosen', async () => {
    const { onSelection } = await mount(sound([clip('c1', 0, 100), clip('c2', 100, 100)]), 0.1);
    // C2 is ten pixels wide, from the tenth pixel of the lane: pressed in its middle.
    const at = { button: 0, clientX: HEADER_WIDTH + 15, clientY: ROW_Y };
    fireEvent.pointerDown(clipOf('c2'), at);
    fireEvent.pointerUp(screen.getByRole('region', { name: 'Timeline' }), at);
    expect(onSelection).toHaveBeenLastCalledWith(['c2']);
    expect(clipOf('c2').getAttribute('aria-selected')).toBe('true');
    expect(partsOf('c2')).toEqual({ name: false, wave: false, overlay: false });
  });
});
