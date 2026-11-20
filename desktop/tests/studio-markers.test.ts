/**
 * The markers of a timeline and of its clips as the pages draw and edit them
 * (`src/studio/timeline/markers.ts`, `src/studio/markers/list.ts`): where a marker of a clip is
 * shown, held to the cases that the engine's own tests hold `Clip::marker_frame` to
 * (`engine/crates/model/src/marker.rs`), the place that a frame of a clip shows, the keys, the
 * operations, and the list.
 */
import { describe, expect, it } from 'vitest';
import type { Clip, Marker, Retime, Timeline } from '../src/studio/engine';
import { listed, sortedBy, WHOLE_LIST } from '../src/studio/markers/list';
import {
  colorName, frameShowing, markedClips, markerAction, markerFrame, markerKey, markerOps, markersOf, neighbour, placeAt, placed, shownMarkers, shownOnClip, taken,
} from '../src/studio/timeline/markers';
import { ownName } from '../src/studio/timeline/RenameClip';
import { snapCandidates } from '../src/studio/timeline/snap';
import { clip as fixtureClip, timeline as fixtureTimeline } from './timeline-fixture';

const RATE = { num: 25, den: 1 };
/** The tick of the media at which its frame `frame` begins, at 25 frames a second and 15360 ticks a second: as the engine's tests count it. */
const tick = (frame: number) => Math.floor(frame * 15360 / 25);
/** A clip of media that counts ticks of 1/15360 of a second: from `seconds` into it, at frame 100 of the timeline, for 50 frames. */
const of = (seconds: number, fields: Partial<Clip> = {}): Clip =>
  fixtureClip('c9', 100, 50, { source: { kind: 'media', media: 'm1', in: { ticks: seconds * 15360, scale: 15360 } }, ...fields });
const beginning = (frame: number): Clip['source'] => ({ kind: 'media', media: 'm1', in: { ticks: tick(frame), scale: 15360 } });
const marker = (id: string, at: number, fields: Partial<Marker> = {}): Marker => ({ id, at, length: 0, color: 'blue', name: '', note: '', ...fields });
const key = (name: string, held: Partial<{ shift: boolean; ctrl: boolean; alt: boolean; meta: boolean; repeat: boolean; composing: boolean; code: string }> = {}) =>
  ({ key: name, shift: false, ctrl: false, alt: false, meta: false, repeat: false, composing: false, ...held });

describe('where a marker of a clip is shown, as the engine shows it', () => {
  it('is the frame that shows its place', () => {
    const clip = of(2);
    // The clip begins 50 frames into its media: frame 60 of the media is its frame 10.
    expect(frameShowing(clip, tick(60), RATE)).toBe(10);
    expect(markerFrame(clip, marker('r1', tick(60)), RATE)).toBe(110);
    // A place within a frame is on show in that frame.
    expect(frameShowing(clip, tick(60) + 300, RATE)).toBe(10);
    // Its first frame and its last show their places; what is before or after is not shown.
    expect(frameShowing(clip, tick(50), RATE)).toBe(0);
    expect(frameShowing(clip, tick(99), RATE)).toBe(49);
    expect(frameShowing(clip, tick(50) - 1, RATE)).toBeNull();
    expect(frameShowing(clip, tick(100), RATE)).toBeNull();
    expect(frameShowing(clip, Number.MIN_SAFE_INTEGER, RATE)).toBeNull();
    expect(frameShowing(clip, -(2 ** 63), RATE)).toBeNull();
  });

  it('stays on its moment where the clip is moved, trimmed or slipped', () => {
    const one = marker('r1', tick(60));
    expect(markerFrame(of(2, { start: 400 }), one, RATE)).toBe(410);
    // Trimmed at its head by 5 frames: it begins 5 frames later in its media.
    expect(markerFrame(of(2, { start: 105, length: 45, source: beginning(55) }), one, RATE)).toBe(110);
    // Trimmed past it, it is not shown.
    expect(markerFrame(of(2, { start: 105, length: 45, source: beginning(70) }), one, RATE)).toBeNull();
    // Slipped 10 frames later in its media, the moment is shown 10 frames sooner.
    expect(markerFrame(of(2, { source: beginning(60) }), one, RATE)).toBe(100);
  });

  it('follows the speed and the direction of its clip', () => {
    const one = marker('r1', tick(60));
    // Ten frames of the media into the clip are five frames of the timeline at twice the speed.
    expect(markerFrame(of(2, { speed: { num: 2, den: 1 } }), one, RATE)).toBe(105);
    expect(markerFrame(of(2, { speed: { num: 1, den: 2 } }), one, RATE)).toBe(120);
    // Backward, the clip shows frames 99 down to 50 of its media: frame 60 at its frame 39.
    expect(markerFrame(of(2, { reverse: true }), one, RATE)).toBe(139);
    // Along speed points: 20 frames at the speed of the source, then a freeze.
    const retime: Retime = { points: [{ frame: 0, speed: { num: 1, den: 1 } }, { frame: 20, speed: { num: 0, den: 1 } }] };
    const frozen = of(2, { retime });
    expect(markerFrame(frozen, one, RATE)).toBe(110);
    // The freeze holds frame 70 of the media, which the clip first shows at its frame 20.
    expect(markerFrame(frozen, marker('r2', tick(70)), RATE)).toBe(120);
    expect(markerFrame(frozen, marker('r3', tick(80)), RATE)).toBeNull();
  });

  it('counts the frames of a title or a colour, which have no source', () => {
    const colour = fixtureClip('c9', 100, 50, { source: { kind: 'color', color: '#000000' } });
    expect(markerFrame(colour, marker('r1', 0), RATE)).toBe(100);
    expect(markerFrame(colour, marker('r1', 49), RATE)).toBe(149);
    expect(markerFrame(colour, marker('r1', 50), RATE)).toBeNull();
    expect(markerFrame(colour, marker('r1', -1), RATE)).toBeNull();
  });

  it('gives the markers that the clips show in the order of their frames, after those of the timeline', () => {
    // Backward, the later moment comes first; the one before the clip is not shown.
    const backward = of(2, { reverse: true, markers: [marker('r1', tick(20)), marker('r2', tick(60)), marker('r3', tick(90))] });
    const timeline: Timeline = { ...fixtureTimeline([backward]), markers: [marker('r7', 139), marker('r8', 3)] };
    expect(shownMarkers(timeline).map(each => [each.key, each.frame])).toEqual([['/r8', 3], ['c9/r3', 109], ['/r7', 139], ['c9/r2', 139]]);
    expect(shownMarkers(timeline, false).map(each => each.key)).toEqual(['/r8', '/r7']);
    expect(shownMarkers(timeline)[1]).toMatchObject({ clip: 'c9', track: 'v1', from: 109, span: 0 });
    expect(markerKey(null, 'r8')).toBe('/r8');
    expect(markersOf(timeline, null).map(each => each.id)).toEqual(['r7', 'r8']);
    expect(markersOf(timeline, 'c9').map(each => each.id)).toEqual(['r1', 'r2', 'r3']);
    expect(markersOf(timeline, 'nothing')).toEqual([]);
  });

  it('draws a marker that lasts over the frames that show it, and to the end of what its clip shows', () => {
    const clip = of(2);
    // Ten frames of the media from its frame 60: frames 110 to 120 of the timeline.
    expect(shownOnClip(clip, 'v1', marker('r1', tick(60), { length: tick(70) - tick(60) }), RATE)).toMatchObject({ frame: 110, from: 110, span: 10 });
    // One that goes on past what the clip shows ends with the clip.
    expect(shownOnClip(clip, 'v1', marker('r1', tick(95), { length: tick(40) }), RATE)).toMatchObject({ frame: 145, from: 145, span: 5 });
    // At twice the speed it is half as long.
    expect(shownOnClip(of(2, { speed: { num: 2, den: 1 } }), 'v1', marker('r1', tick(60), { length: tick(70) - tick(60) }), RATE)).toMatchObject({ from: 105, span: 5 });
    // One that the clip does not show is not drawn.
    expect(shownOnClip(clip, 'v1', marker('r1', tick(20), { length: tick(40) }), RATE)).toBeNull();
  });
});

describe('the place that a frame of a clip shows', () => {
  it('is the tick of its media, or its own frame for a clip without a source', () => {
    expect(placeAt(of(2), 110, RATE)).toBe(tick(60));
    expect(placeAt(of(2, { speed: { num: 2, den: 1 } }), 105, RATE)).toBe(tick(60));
    expect(placeAt(fixtureClip('c9', 100, 50, { source: { kind: 'color', color: '#000000' } }), 112, RATE)).toBe(12);
  });

  it('is shown at that frame again, whatever the speed and the direction of the clip', () => {
    const clips: [string, Clip][] = [
      ['as its source is', of(2)], ['twice as fast', of(2, { speed: { num: 2, den: 1 } })], ['half as fast', of(1, { speed: { num: 1, den: 2 } })],
      ['backward', of(2, { reverse: true })], ['three halves as fast, backward', of(1, { speed: { num: 3, den: 2 }, reverse: true })],
    ];
    for (const [name, clip] of clips) {
      for (let frame = clip.start; frame < clip.start + clip.length; frame++) {
        const place = placeAt(clip, frame, RATE);
        expect(place, `${name}, frame ${frame}`).not.toBeNull();
        expect(markerFrame(clip, { at: place! }, RATE), `${name}, frame ${frame}`).toBe(frame);
      }
    }
  });

  it('is where a marker is put, and as much of the source as the frames that it covers show', () => {
    const timeline: Timeline = { ...fixtureTimeline([of(2)]), markers: [marker('r1', 5)] };
    // Of the timeline: its frames, whole.
    expect(placed(timeline, null, 12.4, 3)).toEqual({ at: 12, length: 3 });
    expect(placed(timeline, null, -4, -1)).toEqual({ at: 0, length: 0 });
    // Of a clip: the place that it shows there.
    expect(placed(timeline, 'c9', 110, 0)).toEqual({ at: tick(60), length: 0 });
    expect(placed(timeline, 'c9', 110, 10)).toEqual({ at: tick(60), length: tick(70) - tick(60) });
    // What goes on past the clip ends with it.
    expect(placed(timeline, 'c9', 145, 10)).toEqual({ at: tick(95), length: tick(100) - tick(95) });
    // A frame that the clip does not show has no place in it.
    expect(placed(timeline, 'c9', 99, 0)).toBeNull();
    expect(placed(timeline, 'c9', 150, 0)).toBeNull();
    expect(placed(timeline, 'nothing', 110, 0)).toBeNull();
    // Backward, the marker begins where the stretch ends on the timeline.
    const backward: Timeline = fixtureTimeline([of(2, { reverse: true })]);
    const span = placed(backward, 'c9', 110, 10)!;
    expect(span.length).toBe(tick(10));
    expect(shownOnClip(of(2, { reverse: true }), 'v1', marker('r1', span.at, { length: span.length }), RATE)).toMatchObject({ from: 110, span: 10 });
  });

  it('holds one marker', () => {
    const timeline: Timeline = { ...fixtureTimeline([of(2, { markers: [marker('r2', tick(60))] })]), markers: [marker('r1', 5)] };
    expect(taken(timeline, null, 5)).toBe(true);
    expect(taken(timeline, null, 5, 'r1')).toBe(false);
    expect(taken(timeline, null, 6)).toBe(false);
    expect(taken(timeline, 'c9', tick(60))).toBe(true);
    expect(taken(timeline, 'c9', 5)).toBe(false);
  });
});

describe('the keys of markers', () => {
  it('are M, Shift+M, Alt+M, and Shift with Up and Down', () => {
    expect(markerAction(key('m'))).toBe('mark');
    expect(markerAction(key('M', { shift: true }))).toBe('modify');
    expect(markerAction(key('m', { alt: true }))).toBe('remove');
    // With Alt the key types another sign on some keyboards: it is known by where it lies.
    expect(markerAction(key('µ', { alt: true, code: 'KeyM' }))).toBe('remove');
    expect(markerAction(key('ArrowUp', { shift: true }))).toBe('previous');
    expect(markerAction(key('ArrowDown', { shift: true }))).toBe('next');
    // A key held down goes on through the markers, and puts no second marker.
    expect(markerAction(key('ArrowDown', { shift: true, repeat: true }))).toBe('next');
    expect(markerAction(key('m', { repeat: true }))).toBeNull();
  });

  it('are no others: Ctrl+M is left to the page, and the arrows alone to the edit points', () => {
    for (const other of [key('m', { ctrl: true }), key('m', { meta: true }), key('m', { composing: true }), key('M', { shift: true, alt: true }), key('ArrowUp'), key('ArrowDown'),
      key('ArrowUp', { shift: true, alt: true }), key('ArrowLeft', { shift: true }), key('n'), key('µ', { code: 'KeyM' })]) expect(markerAction(other), JSON.stringify(other)).toBeNull();
  });

  it('go to the nearest marker before the playhead, and after it', () => {
    const frames = [40, 10, 25, 25];
    expect(neighbour(frames, 25, -1)).toBe(10);
    expect(neighbour(frames, 25, 1)).toBe(40);
    expect(neighbour(frames, 26, -1)).toBe(25);
    expect(neighbour(frames, 10, -1)).toBeNull();
    expect(neighbour(frames, 40, 1)).toBeNull();
    expect(neighbour([], 0, 1)).toBeNull();
  });

  it('mark the clips chosen that the playhead is on', () => {
    const timeline: Timeline = fixtureTimeline([fixtureClip('c1', 0, 50), fixtureClip('c2', 50, 50)]);
    expect(markedClips(timeline, new Set(['c1', 'c2']), 20).map(clip => clip.id)).toEqual(['c1']);
    expect(markedClips(timeline, new Set(['c1', 'c2']), 50).map(clip => clip.id)).toEqual(['c2']);
    expect(markedClips(timeline, new Set(['c2']), 20)).toEqual([]);
    expect(markedClips(timeline, new Set(), 20)).toEqual([]);
  });
});

describe('what the page asks of the engine for a marker', () => {
  it('is an operation on a marker of the timeline, or of a clip', () => {
    expect(markerOps.add('t1', null, { id: '', at: 3, color: 'red' })).toEqual({ op: 'add_marker', timeline: 't1', marker: { id: '', at: 3, color: 'red' } });
    expect(markerOps.add('t1', 'c1', { id: '', at: 3 })).toEqual({ op: 'add_marker', timeline: 't1', clip: 'c1', marker: { id: '', at: 3 } });
    expect(markerOps.remove('t1', null, 'r1')).toEqual({ op: 'remove_marker', timeline: 't1', id: 'r1' });
    expect(markerOps.remove('t1', 'c1', 'r1')).toEqual({ op: 'remove_marker', timeline: 't1', clip: 'c1', id: 'r1' });
    expect(markerOps.set('t1', 'c1', 'r1', { at: 9, name: 'Scene 2' })).toEqual({ op: 'set_marker', timeline: 't1', clip: 'c1', id: 'r1', at: 9, name: 'Scene 2' });
    expect(markerOps.setAll('t1', null, [])).toEqual({ op: 'set_markers', timeline: 't1', markers: [] });
  });

  it('names the colours as the words do', () => {
    expect(colorName('blue')).toBe('Blue');
    expect(colorName('fuchsia')).toBe('Fuchsia');
  });

  it('has the markers of the timeline among what a clip dragged snaps to', () => {
    const timeline: Timeline = { ...fixtureTimeline([fixtureClip('c1', 10, 60)]), markers: [marker('r1', 33), marker('r2', 70)] };
    expect(snapCandidates(timeline, [], 25, { in: null, out: null })).toEqual([0, 10, 25, 33, 70]);
    expect(snapCandidates(fixtureTimeline([fixtureClip('c1', 10, 60)]), [], 25, { in: null, out: null })).toEqual([0, 10, 25, 70]);
  });

  it('gives a clip a name of its own, or none for nothing written and for the name of its media', () => {
    expect(ownName(' Interview, take 2 ', 'Interview')).toBe('Interview, take 2');
    expect(ownName('', 'Interview')).toBeNull();
    expect(ownName('   ', 'Interview')).toBeNull();
    expect(ownName('Interview', 'Interview')).toBeNull();
  });
});

describe('the list of markers', () => {
  const clips = [fixtureClip('c1', 0, 50, { markers: [marker('r3', 10, { color: 'red', name: 'Wide shot' }), marker('r4', 400)] }), fixtureClip('c2', 50, 50, { name: 'Answer', markers: [marker('r5', 5, { color: 'green', note: 'Cut the cough' })] })];
  const timeline: Timeline = {
    ...fixtureTimeline(clips),
    markers: [marker('r1', 30, { color: 'red', name: 'scene 10', length: 12 }), marker('r2', 5, { name: 'Scene 2', note: 'Tighten' })],
  };
  const NAMES: Record<string, string> = { c1: 'Interview', c2: 'Answer' };
  const names = (id: string) => NAMES[id] ?? id;
  const keys = (view: Partial<typeof WHOLE_LIST>) => listed(timeline, { ...WHOLE_LIST, ...view }, names).map(each => each.key);

  it('has the markers of the timeline and those that the clips show, in the order of the timeline', () => {
    // r4 is at a place that its clip does not show: it is not listed.
    expect(keys({})).toEqual(['/r2', 'c1/r3', '/r1', 'c2/r5']);
    expect(keys({ clips: false })).toEqual(['/r2', '/r1']);
  });

  it('is narrowed to a colour, and to what holds a text in its name or its note', () => {
    expect(keys({ color: 'red' })).toEqual(['c1/r3', '/r1']);
    expect(keys({ query: 'SCENE' })).toEqual(['/r2', '/r1']);
    expect(keys({ query: ' cough ' })).toEqual(['c2/r5']);
    expect(keys({ query: 'scene', color: 'red' })).toEqual(['/r1']);
    expect(keys({ query: 'nothing of the kind' })).toEqual([]);
  });

  it('is sorted by a column, the other way round where its head is pressed again, and keeps the order of the timeline among equals', () => {
    expect(keys({ sort: 'color' })).toEqual(['/r2', 'c2/r5', 'c1/r3', '/r1']);
    expect(keys({ sort: 'duration', descending: true })).toEqual(['/r1', '/r2', 'c1/r3', 'c2/r5']);
    // Names are put in order as words and numbers are: Scene 2 before scene 10.
    expect(keys({ sort: 'name' })).toEqual(['c2/r5', '/r2', '/r1', 'c1/r3']);
    // The markers of the timeline come before those of any clip.
    expect(keys({ sort: 'clip' })).toEqual(['/r2', '/r1', 'c2/r5', 'c1/r3']);
    expect(keys({ sort: 'time', descending: true })).toEqual(['c2/r5', '/r1', 'c1/r3', '/r2']);
    expect(sortedBy(WHOLE_LIST, 'name')).toMatchObject({ sort: 'name', descending: false });
    expect(sortedBy(sortedBy(WHOLE_LIST, 'name'), 'name')).toMatchObject({ sort: 'name', descending: true });
    expect(sortedBy({ ...WHOLE_LIST, sort: 'name', descending: true }, 'time')).toMatchObject({ sort: 'time', descending: false });
  });
});
