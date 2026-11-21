// @vitest-environment jsdom
/**
 * A clip that is cut from a track of another timeline (a stored `source` of the kind `nested`):
 * the copy of the project trims it as the engine does, and the timeline and the Inspector name it
 * by the other timeline.
 */
import { cleanup, render } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { applyOp, type Clip, type Project } from '../src/studio/engine';
import { ClipView, shownKind, shownName } from '../src/studio/timeline/ClipView';
import { NestedTimelines, nestedName, nestedPlace, timelineNames } from '../src/studio/timeline/nested';
import { Waveforms } from '../src/studio/timeline/waveforms';
import { clip, media, timeline } from './timeline-fixture';

afterEach(cleanup);

const SCALE = 15360;
/** A clip of `t1` that is cut from the track `v1` of the timeline `t2`, from its second second. */
const nested = (fields: Partial<Clip> = {}): Clip => clip('c9', 20, 50, { source: { kind: 'nested', timeline: 't2', track: 'v1', in: { ticks: SCALE, scale: SCALE } }, ...fields });
/** Two timelines: `t1` (Main) holds the clip, and `t2` (Angles) is what it is cut from. */
const project = (): Project => ({
  schema: 6, groups: [], bins: [], next_id: 10, media: [media],
  timelines: [timeline([clip('c1', 0, 10), nested()]), { ...timeline([clip('c2', 0, 200)]), id: 't2', name: 'Angles' }],
});
const clipsOf = (of: Project) => {
  const track = of.timelines[0].tracks[0];
  return track.kind === 'subtitle' ? [] : track.clips;
};
const waves = () => new Waveforms({ call: vi.fn(), onEvent: () => () => {} } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>, 1);

describe('the copy of the project', () => {
  it('moves the place that a nested clip begins at when it is trimmed, as the engine does', () => {
    const begins = { ticks: 3 * SCALE, scale: SCALE };
    const after = applyOp(project(), { op: 'trim_clip', timeline: 't1', id: 'c9', source_in: begins, start: 30, length: 40 });
    expect(clipsOf(after).find(each => each.id === 'c9')).toEqual(nested({ start: 30, length: 40, source: { kind: 'nested', timeline: 't2', track: 'v1', in: begins } }));
  });

  it('keeps the place that a nested clip begins at when a trim gives none', () => {
    const after = applyOp(project(), { op: 'trim_clip', timeline: 't1', id: 'c9', start: 25, length: 45 });
    expect(clipsOf(after).find(each => each.id === 'c9')).toEqual(nested({ start: 25, length: 45 }));
  });

  it('gives a nested clip another track of the same timeline with set_clip, and keeps the rest of it', () => {
    const source = { kind: 'nested' as const, timeline: 't2', track: 'v2', in: { ticks: SCALE, scale: SCALE } };
    const after = applyOp(project(), { op: 'set_clip', timeline: 't1', id: 'c9', source });
    expect(clipsOf(after).find(each => each.id === 'c9')).toEqual(nested({ source }));
  });

  it('puts a nested clip on a track with its source as it was given', () => {
    const put = nested({ id: 'c10', start: 100 });
    const after = applyOp(project(), { op: 'insert_clip', timeline: 't1', track: 'v1', clip: put });
    expect(clipsOf(after).map(each => each.id)).toEqual(['c1', 'c9', 'c10']);
    expect(clipsOf(after)[2].source).toEqual(put.source);
  });
});

describe('the name of a nested clip', () => {
  const names = timelineNames(project().timelines);

  it('is that of the other timeline, and its own where it has one', () => {
    expect(shownName(nested(), undefined, 'Solid color', names)).toBe('Angles');
    expect(shownName(nested({ name: 'Wide' }), undefined, 'Solid color', names)).toBe('Wide');
  });

  it('is the id of the other timeline where the project has none such', () => {
    expect(shownName(nested(), undefined, 'Solid color', new Map())).toBe('t2');
    expect(nestedName({ kind: 'nested', timeline: 't7', track: 'v1', in: { ticks: 0, scale: SCALE } }, names)).toBe('t7');
  });

  it('says the timeline and the track in the Inspector, each by its id where it is not there', () => {
    expect(nestedPlace({ kind: 'nested', timeline: 't2', track: 'v1', in: { ticks: 0, scale: SCALE } }, names)).toBe('Angles · V1');
    expect(nestedPlace({ kind: 'nested', timeline: 't2', track: 'v5', in: { ticks: 0, scale: SCALE } }, names)).toBe('Angles · v5');
    expect(nestedPlace({ kind: 'nested', timeline: 't7', track: 'v1', in: { ticks: 0, scale: SCALE } }, names)).toBe('t7 · v1');
  });
});

describe('a nested clip on the timeline', () => {
  it('is drawn with the name of the other timeline and a kind of its own', () => {
    const view = render(<NestedTimelines.Provider value={timelineNames(project().timelines)}>
      <ClipView clip={nested()} kind="video" media={undefined} rate={{ num: 25, den: 1 }} from={0} to={200} waves={waves()} />
    </NestedTimelines.Provider>);
    const drawn = view.container.querySelector<HTMLElement>('[data-clip="c9"]');
    expect(drawn?.dataset.kind).toBe('nested');
    expect(drawn?.querySelector('.timeline-clip-name')?.textContent).toBe('Angles');
    expect(drawn?.title.startsWith('Angles · ')).toBe(true);
  });

  it('is drawn without a waveform on a track of sound, as it has no media to take one from', () => {
    const view = render(<NestedTimelines.Provider value={timelineNames(project().timelines)}>
      <ClipView clip={nested()} kind="audio" media={undefined} rate={{ num: 25, den: 1 }} scale={2} from={0} to={200} waves={waves()} />
    </NestedTimelines.Provider>);
    expect(view.container.querySelector('[data-clip="c9"] canvas')).toBeNull();
    expect(shownKind(nested(), 'audio')).toBe('nested');
  });
});
