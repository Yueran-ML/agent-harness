/**
 * What the tests of the coarse drawing and of the window of tracks share: a page that stands as
 * the style sheet would lay it out (the DOM of the tests lays nothing out), canvases that write
 * down what is painted into them, the colours that the styles would give, and a timeline whose
 * zoom and scroll a test sets.
 */
import { useState, type ComponentProps, type Dispatch, type SetStateAction } from 'react';
import { act } from '@testing-library/react';
import { vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { Clip, ClipTrack, Timeline as TimelineModel } from '../src/studio/engine';
import { HEADER_WIDTH, RULER_HEIGHT } from '../src/studio/timeline/geometry';
import { forgetLaneColors } from '../src/studio/timeline/laneColors';
import { Timeline, type TimelineViewport } from '../src/studio/timeline/Timeline';
import { clip, media } from './timeline-fixture';
import { likeABrowser } from './mounted';

export const rect = (left: number, top: number, width: number, height: number): DOMRect => ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON() {} });

/** What a canvas was asked to fill since it was last cleared. */
export interface Filled { x: number; y: number; wide: number; high: number; color: string; alpha: number }
const brushes = new WeakMap<HTMLCanvasElement, { filled: Filled[]; paintings: number }>();
/** What was painted into a canvas, and how many times it was painted. */
export const painted = (canvas: HTMLCanvasElement) => brushes.get(canvas) ?? { filled: [], paintings: 0 };

/** The colours that the style sheet gives the lanes, as a canvas reads them. */
export const COLORS: Record<string, string> = {
  '--clip-video': 'video', '--clip-video-edge': 'video-edge', '--clip-audio': 'audio', '--clip-audio-edge': 'audio-edge',
  '--clip-title': 'title', '--clip-title-edge': 'title-edge', '--clip-cue': 'cue', '--clip-cue-edge': 'cue-edge',
  '--clip-chosen': 'chosen', '--clip-mark': 'mark', '--accent': 'accent',
};
/** How many times the styles of a timeline were read for the colours of its lanes. */
export const styleReads = { count: 0 };

/** The top of a track or of a gap in the content that scrolls: the ruler, and every track and gap before it, as the style sheet stacks them. */
function topOf(element: Element): number {
  let top = RULER_HEIGHT;
  for (let before = element.previousElementSibling; before; before = before.previousElementSibling) {
    if (before.matches('.timeline-track, .timeline-track-gap')) top += Number.parseFloat((before as HTMLElement).style.height);
  }
  return top;
}

/**
 * A browser as far as the timeline asks one: a view `width` pixels wide beside the headers and
 * `height` high, in which every track, clip and canvas stands where the style sheet would put
 * it, scrolled as the timeline is; canvases that can be painted; and the colours of the lanes.
 * `frames` are the draws asked for, which a test runs with `draw`.
 */
export function aBrowser(width: number, height: number, contentHeight = 0): { draw: () => void } {
  likeABrowser();
  forgetLaneColors();
  styleReads.count = 0;
  let frames: FrameRequestCallback[] = [];
  vi.stubGlobal('requestAnimationFrame', (frame: FrameRequestCallback) => { frames.push(frame); return frames.length; });
  vi.stubGlobal('cancelAnimationFrame', () => { frames = []; });
  vi.stubGlobal('PointerEvent', MouseEvent);
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(width + HEADER_WIDTH);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(height);
  vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(contentHeight);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function standing(this: HTMLElement) {
    const scroll = this.closest<HTMLElement>('.timeline-scroll');
    const scale = Number(this.closest<HTMLElement>('.timeline')?.dataset.scale ?? 4);
    const left = scroll?.scrollLeft ?? 0;
    const down = scroll?.scrollTop ?? 0;
    if (this.dataset.track) return rect(0, topOf(this) - down, width + HEADER_WIDTH, Number.parseFloat(this.style.height));
    const row = this.closest<HTMLElement>('[data-track]');
    if (row && this.dataset.clip) {
      return rect(HEADER_WIDTH + Number(this.style.getPropertyValue('--start')) * scale - left, topOf(row) - down + 4, Number(this.style.getPropertyValue('--length')) * scale, Number.parseFloat(row.style.height) - 8);
    }
    if (row && this instanceof HTMLCanvasElement) return rect(HEADER_WIDTH + Number.parseFloat(this.style.left) - left, topOf(row) - down, Number.parseFloat(this.style.width), Number.parseFloat(this.style.height));
    return rect(0, 0, width + HEADER_WIDTH, height);
  });
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function context(this: HTMLCanvasElement) {
    let kept = brushes.get(this);
    if (!kept) { kept = { filled: [], paintings: 0 }; brushes.set(this, kept); }
    const record = kept;
    const brush = {
      fillStyle: '', globalAlpha: 1,
      clearRect() { record.filled.length = 0; record.paintings++; },
      fillRect(x: number, y: number, wide: number, high: number) { record.filled.push({ x, y, wide, high, color: brush.fillStyle, alpha: brush.globalAlpha }); },
    };
    return brush as unknown as CanvasRenderingContext2D;
  } as unknown as HTMLCanvasElement['getContext']);
  const styles = window.getComputedStyle.bind(window);
  vi.spyOn(window, 'getComputedStyle').mockImplementation((element: Element, pseudo?: string | null) => {
    const real = styles(element, pseudo);
    if (!(element instanceof HTMLElement) || !element.classList.contains('timeline')) return real;
    return new Proxy(real, {
      get(target, key) {
        // The colour of what is chosen is read once each time the colours of the lanes are read: that is what is counted.
        if (key === 'getPropertyValue') return (name: string) => { if (name === '--clip-chosen') styleReads.count++; return COLORS[name] ?? target.getPropertyValue(name); };
        const value = Reflect.get(target, key) as unknown;
        return typeof value === 'function' ? (value as (...given: unknown[]) => unknown).bind(target) : value;
      },
    });
  });
  return { draw: () => act(() => { const pending = frames; frames = []; for (const frame of pending) frame(0); }) };
}

/** A track of picture or sound with `count` clips of `length` frames, one after another from `from` on, `gap` frames between them. */
export function laneOf(id: string, kind: 'video' | 'audio', count: number, length: number, given: { from?: number; gap?: number; locked?: boolean; fields?: (at: number) => Partial<Clip> } = {}): ClipTrack {
  return {
    id, kind, name: id.toUpperCase(), enabled: true, locked: given.locked ?? false, transitions: [],
    clips: Array.from({ length: count }, (_, at) => clip(`${id}_${at}`, (given.from ?? 0) + at * (length + (given.gap ?? 0)), length, given.fields?.(at))),
  };
}

/** Sets the zoom and the scroll of the timeline that `Shown` shows. */
export const view: { set: Dispatch<SetStateAction<TimelineViewport>> } = { set: () => {} };
type Given = Omit<ComponentProps<typeof Timeline>, 'viewport' | 'media' | 'bridge' | 'session' | 'revision' | 'playing' | 'onSeek' | 'timeline' | 'frame'>;

/** A timeline whose zoom and scroll are the page's, as Fairlight keeps them: a test puts it where it wants it with `view.set`. */
export function Shown({ timeline, start, call, frame = 0, ...given }: Given & { timeline: TimelineModel; start: Partial<TimelineViewport>; call?: EngineBridge['call']; frame?: number }) {
  const [value, update] = useState<TimelineViewport>({ scale: 4, left: 0, top: 0, heights: {}, ...start });
  view.set = update;
  const [bridge] = useState(() => ({ call: call ?? vi.fn().mockResolvedValue({ ok: true, result: {} }), onEvent: () => () => {} }) as Pick<EngineBridge, 'call' | 'onEvent'>);
  return <Timeline {...given} timeline={timeline} media={[media]} bridge={bridge} session={1} revision={0} frame={frame} playing={false} onSeek={noSeek} viewport={{ value, update }} />;
}
const noSeek = () => {};

/** Put the timeline at a zoom and a scroll, as a wheel or a scroll bar would. */
export const show = (to: Partial<TimelineViewport>) => act(() => view.set(old => ({ ...old, ...to })));
