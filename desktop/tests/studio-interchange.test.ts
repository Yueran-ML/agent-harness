import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import {
  applyOp, CopyMismatch, LONGEST_MARKER_NAME, LONGEST_MARKER_NOTE, MARKER_COLORS, MOST_MARKERS,
  type Clip, type ClipTrack, type Marker, type Op, type Project,
} from '../src/studio/engine';
import { createMockEngine } from '../src/mock';
import { clipName, dropsFrames, hourTimecode, startTimecode } from '../src/studio/timecode';

interface Example { name: string; before: Project; after: Project; op: Op; done: Op; inverse: Op }
const examples: Example[] = JSON.parse(readFileSync(new URL('../../engine/crates/model/tests/data/ops-examples.json', import.meta.url), 'utf8'));
const at = (name: string) => {
  const found = examples.find(example => example.name === name);
  if (!found) throw new Error(`the engine has no example "${name}"`);
  return structuredClone(found);
};
const clipOf = (project: Project, id: string): Clip => project.timelines.flatMap(timeline => timeline.tracks)
  .flatMap(track => (track.kind === 'subtitle' ? [] : (track as ClipTrack).clips)).find(clip => clip.id === id)!;
/** The lines of the engine's source between a line that holds `from` and the next that is `to`. */
const sourceBetween = (file: string, from: string, to: string): string => {
  const text = readFileSync(new URL(`../../engine/crates/model/src/${file}`, import.meta.url), 'utf8');
  const start = text.indexOf(from);
  if (start < 0) throw new Error(`${file} has no "${from}"`);
  return text.slice(start, text.indexOf(to, start));
};

describe('what a project is exchanged with other editors by, in the copy, is what the engine writes', () => {
  it('has an example of every operation on markers, on the timecode of a timeline and of media, and on the name of a clip', () => {
    const kinds = [...new Set(examples.map(example => example.op.op))];
    for (const kind of ['add_marker', 'remove_marker', 'set_marker', 'set_markers', 'set_media_timecode']) expect(kinds, kind).toContain(kind);
    // The examples that the copy is held to by studio-schema.test.ts name these fields, so that it cannot pass by leaving them out.
    expect(at('set_clip of a name of its own').done).toMatchObject({ op: 'set_clip', name: 'Interview, take 2' });
    expect(at('set_clip of no name, for the name of its media').done).toMatchObject({ op: 'set_clip', name: null });
    expect(at('set_timeline of the timecode that it starts at').done).toMatchObject({ op: 'set_timeline', start_timecode: { frame: 90000, drop_frame: false } });
  });

  it('names the colours of a marker as the engine does, in its order', () => {
    const example = at('set_markers of a marker of each colour');
    const markers = (example.done as Extract<Op, { op: 'set_markers' }>).markers;
    expect(markers.map(marker => marker.color)).toEqual([...MARKER_COLORS]);
    expect(MARKER_COLORS).toHaveLength(16);
    // Each as DaVinci Resolve names it, in lower case.
    expect(markers.map(marker => marker.name!.toLowerCase())).toEqual([...MARKER_COLORS]);
  });

  it('has the bounds of a marker that the engine checks', () => {
    const bounds = sourceBetween('marker.rs', 'pub const MOST_MARKERS', '/// The colour of a marker');
    expect(bounds).toContain(`pub const MOST_MARKERS: usize = ${MOST_MARKERS};`);
    expect(bounds).toContain('pub const LONGEST_NAME: usize = LONGEST_LABEL;');
    expect(bounds).toContain(`pub const LONGEST_NOTE: usize = ${LONGEST_MARKER_NOTE};`);
    const label = readFileSync(new URL('../../engine/crates/model/src/grade.rs', import.meta.url), 'utf8');
    expect(label).toContain(`pub const LONGEST_LABEL: usize = ${LONGEST_MARKER_NAME};`);
  });

  it('writes a marker whole, and a timeline or a clip without markers once it has none', () => {
    const added = at('add_marker to a timeline');
    const marker = (added.done as Extract<Op, { op: 'add_marker' }>).marker;
    expect(Object.keys(marker).sort()).toEqual(['at', 'color', 'id', 'length', 'name', 'note']);
    expect(added.after.timelines[0].markers).toEqual([marker]);
    expect('markers' in added.before.timelines[0]).toBe(false);
    // What a client leaves out of a marker is what the engine reads it as.
    const sparse = applyOp(added.before, { op: 'add_marker', timeline: 't1', marker: { id: marker.id, at: marker.at, color: marker.color, name: marker.name, note: marker.note } });
    expect(sparse.timelines[0].markers).toEqual([marker]);
    const taken = applyOp(added.after, { op: 'remove_marker', timeline: 't1', id: marker.id });
    expect('markers' in taken.timelines[0]).toBe(false);
    const cleared = at('set_markers of a clip, of none, which takes them all away');
    expect(clipOf(cleared.before, 'c1').markers).toHaveLength(2);
    expect('markers' in clipOf(cleared.after, 'c1')).toBe(false);
    expect('markers' in clipOf(applyOp(cleared.before, cleared.done), 'c1')).toBe(false);
  });

  it('keeps the markers of a timeline and of a clip in the order of their places', () => {
    const moved = at('set_marker that moves a marker of a clip past another');
    expect(clipOf(moved.before, 'c2').markers!.map(marker => marker.id)).toEqual(['r1', 'r2']);
    expect(clipOf(applyOp(moved.before, moved.done), 'c2').markers!.map(marker => marker.id)).toEqual(['r2', 'r1']);
    const whole = at('set_markers, which gives its markers their ids and puts them in order');
    const given = (whole.done as Extract<Op, { op: 'set_markers' }>).markers as Marker[];
    // Given out of their order, they are put in it, as the engine puts them.
    const shuffled = applyOp(whole.before, { op: 'set_markers', timeline: 't1', markers: [...given].reverse() });
    expect(shuffled.timelines[0].markers).toEqual(given);
    expect(given.map(marker => marker.at)).toEqual([...given.map(marker => marker.at)].sort((a, b) => a - b));
    // And so are those of a clip and of a timeline that are added whole.
    const inserted = at('insert_clip of a clip with a name of its own and markers');
    const clip = (inserted.done as Extract<Op, { op: 'insert_clip' }>).clip;
    const places = clip.markers!.map(marker => marker.at);
    expect(places).toEqual([...places].sort((a, b) => a - b));
    const unordered = applyOp(inserted.before, { ...(inserted.done as Extract<Op, { op: 'insert_clip' }>), clip: { ...clip, markers: [...clip.markers!].reverse() } });
    expect(unordered).toStrictEqual({ ...inserted.after, next_id: inserted.before.next_id });
  });

  it('writes the timecode that a timeline starts at only where it is not 00:00:00:00', () => {
    const set = at('set_timeline of the timecode that it starts at');
    expect('start_timecode' in set.before.timelines[0]).toBe(false);
    expect(set.after.timelines[0].start_timecode).toEqual({ frame: 90000, drop_frame: false });
    // A client may leave `drop_frame` out; the copy writes it, as the engine does.
    expect(applyOp(set.before, { op: 'set_timeline', id: 't1', start_timecode: { frame: 90000 } })).toStrictEqual({ ...set.after });
    const back = at('set_timeline back to 00:00:00:00, which a timeline is written without');
    expect(back.before.timelines[0].start_timecode).toEqual({ frame: 90000, drop_frame: false });
    expect('start_timecode' in back.after.timelines[0]).toBe(false);
    // Drop-frame at 00:00:00;00 is not that: it is written.
    const dropped = at('set_timeline of a rate with a timecode that drops frames');
    const zero = applyOp(dropped.after, { op: 'set_timeline', id: 't1', start_timecode: { frame: 0, drop_frame: true } });
    expect(zero.timelines[0].start_timecode).toEqual({ frame: 0, drop_frame: true });
    // A timeline added with one keeps it, and one added with 00:00:00:00 is written without.
    const added = at('add_timeline that starts at one hour, with markers');
    const timeline = (added.done as Extract<Op, { op: 'add_timeline' }>).timeline;
    expect(timeline.start_timecode).toEqual(hourTimecode(timeline.rate));
    const plain = applyOp(added.before, { op: 'add_timeline', timeline: { ...timeline, start_timecode: { frame: 0 } } });
    expect('start_timecode' in plain.timelines.at(-1)!).toBe(false);
  });

  it('starts a new timeline at one hour of its rate, as the engine counts it', () => {
    // The numbers of `Timecode::hour` (engine/crates/model/src/timecode.rs, a_new_timeline_starts_at_one_hour_at_its_rate).
    expect(hourTimecode({ num: 24, den: 1 })).toEqual({ frame: 86400, drop_frame: false });
    expect(hourTimecode({ num: 25, den: 1 })).toEqual({ frame: 90000, drop_frame: false });
    expect(hourTimecode({ num: 30000, den: 1001 })).toEqual({ frame: 108000, drop_frame: false });
    expect(hourTimecode({ num: 24000, den: 1001 })).toEqual({ frame: 86400, drop_frame: false });
    expect(hourTimecode({ num: 60000, den: 1001 })).toEqual({ frame: 216000, drop_frame: false });
    // A timeline written before it could start elsewhere starts at 00:00:00:00, without drop-frame.
    expect(startTimecode({})).toEqual({ frame: 0, drop_frame: false });
    expect(startTimecode({ start_timecode: { frame: 107892, drop_frame: true } })).toEqual({ frame: 107892, drop_frame: true });
    expect(startTimecode({ start_timecode: { frame: 90000 } })).toEqual({ frame: 90000, drop_frame: false });
    // Only 29.97 frames a second and its whole multiples drop frames (only_29_97_and_its_whole_multiples_drop_frames).
    for (const rate of [{ num: 30000, den: 1001 }, { num: 60000, den: 1001 }, { num: 120000, den: 1001 }, { num: 60000, den: 2002 }]) expect(dropsFrames(rate)).toBe(true);
    for (const rate of [{ num: 24000, den: 1001 }, { num: 25, den: 1 }, { num: 30, den: 1 }, { num: 60, den: 1 }, { num: 48000, den: 1001 }, { num: 15000, den: 1001 }, { num: 0, den: 1 }]) {
      expect(dropsFrames(rate)).toBe(false);
    }
  });

  it('shows a clip by its own name, or by that of its media', () => {
    const named = at('set_clip of a name of its own');
    const media = named.after.media;
    expect('name' in clipOf(named.before, 'c1')).toBe(false);
    expect(clipName(clipOf(named.before, 'c1'), media)).toBe('talk.mp4');
    expect(clipName(clipOf(named.after, 'c1'), media)).toBe('Interview, take 2');
    // The other clip of the media, and the media itself, are named as they were.
    expect(clipName(clipOf(named.after, 'c2'), media)).toBe('talk.mp4');
    expect(media[0].name).toBe('talk.mp4');
    // Taken away, it is written no more.
    const cleared = at('set_clip of no name, for the name of its media');
    expect(clipOf(cleared.before, 'c1').name).toBe('Wide');
    expect('name' in clipOf(applyOp(cleared.before, cleared.done), 'c1')).toBe(false);
    // A title has no media to be named by.
    const title = named.after.timelines.flatMap(timeline => timeline.tracks).flatMap(track => (track.kind === 'subtitle' ? [] : track.clips))
      .find(clip => clip.source.kind === 'title')!;
    expect(clipName(title, media)).toBeNull();
    expect(clipName({ ...title, name: 'Opening' }, media)).toBe('Opening');
  });

  it('writes the timecode and the reel of media only where its file says them', () => {
    const set = at('set_media_timecode');
    expect(Object.keys(set.before.media[0].facts).sort()).toEqual(['audio', 'duration', 'video']);
    expect(set.after.media[0].facts).toMatchObject({ timecode: { frame: 90000, drop_frame: false }, reel: 'A001' });
    const none = at('set_media_timecode of a file that says none');
    expect(Object.keys(none.after.media[0].facts).sort()).toEqual(['audio', 'duration', 'video']);
    // Both are set, whole: one that is left out is taken away, null or not.
    const reel = applyOp(set.after, { op: 'set_media_timecode', id: 'm1', timecode: null, reel: 'B002' });
    expect(Object.keys(reel.media[0].facts).sort()).toEqual(['audio', 'duration', 'reel', 'video']);
    const timed = applyOp(set.after, { op: 'set_media_timecode', id: 'm1', timecode: { frame: 0 } });
    expect(timed.media[0].facts.timecode).toEqual({ frame: 0, drop_frame: false });
    expect('reel' in timed.media[0].facts).toBe(false);
  });

  it('writes the time reference of media of sound alone only where its file says it', () => {
    const set = at('set_media_timecode of the time reference of sound alone');
    expect(set.before.media[1].facts.video).toBeNull();
    expect('time_reference' in set.before.media[1].facts).toBe(false);
    expect(set.done).toMatchObject({ op: 'set_media_timecode', id: 'm9', time_reference: { ticks: 172800000, scale: 48000 } });
    const read = applyOp(set.before, set.done);
    expect(read).toEqual(set.after);
    expect(read.media[1].facts.time_reference).toEqual({ ticks: 172800000, scale: 48000 });
    // The inverse says none, and is written without it: applied, the media is as it was.
    expect('time_reference' in set.inverse).toBe(false);
    expect(applyOp(read, set.inverse)).toEqual(set.before);
    const none = at('set_media_timecode of sound alone whose file says no time reference');
    const taken = applyOp(none.before, none.done);
    expect(taken).toEqual(none.after);
    expect('time_reference' in taken.media[1].facts).toBe(false);
    // All are set, whole: an operation that says a reel alone takes the time reference away.
    const reel = applyOp(set.after, { op: 'set_media_timecode', id: 'm9', reel: 'SOUND 12' });
    expect(Object.keys(reel.media[1].facts).sort()).toEqual(['audio', 'duration', 'reel', 'video']);
    const both = applyOp(set.after, { op: 'set_media_timecode', id: 'm9', reel: 'SOUND 12', time_reference: { ticks: 0, scale: 48000 } });
    expect(both.media[1].facts).toMatchObject({ reel: 'SOUND 12', time_reference: { ticks: 0, scale: 48000 } });
  });

  it('refuses what names a timeline, a clip or a marker that the copy does not hold', () => {
    const project = at('set_marker').before;
    for (const op of [
      { op: 'add_marker', timeline: 't9', marker: { id: 'r9', at: 1 } },
      { op: 'add_marker', timeline: 't1', clip: 'c99', marker: { id: 'r9', at: 1 } },
      { op: 'add_marker', timeline: 't1', marker: { id: 'r1', at: 1 } },
      { op: 'remove_marker', timeline: 't1', id: 'r9' },
      { op: 'remove_marker', timeline: 't1', clip: 'c1', id: 'r1' },
      { op: 'set_marker', timeline: 't1', id: 'r9', at: 4 },
      { op: 'set_markers', timeline: 't1', clip: 'c99', markers: [] },
      { op: 'set_media_timecode', id: 'm99' },
    ] as Op[]) expect(() => applyOp(project, op), JSON.stringify(op)).toThrow(CopyMismatch);
  });
});

describe('the replay in a browser', () => {
  it('gives a marker that is added without an id one, as the engine does', async () => {
    // The replay has photos and no timeline: an operation on the markers of one is refused, as any that names what is not there.
    const engine = createMockEngine();
    await engine.open('C:\\work');
    const refused = await engine.call('transaction.apply', { ops: [{ op: 'add_marker', timeline: 't1', marker: { id: '', at: 10 } }] });
    expect(refused).toMatchObject({ ok: false, error: { data: { reason: 'invalid_op' } } });
    const made = await engine.call('transaction.apply', { ops: [{ op: 'add_timeline', timeline: {
      id: 't1', name: 'Cut', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, tracks: [], grade: { nodes: [], links: [] },
      start_timecode: hourTimecode({ num: 25, den: 1 }),
    } }] });
    expect(made.ok).toBe(true);
    const added = await engine.call('transaction.apply', { ops: [
      { op: 'add_marker', timeline: 't1', marker: { id: '', at: 50, color: 'red' } },
      { op: 'set_markers', timeline: 't1', markers: [{ id: '', at: 20 }, { id: 'mine', at: 5 }] },
    ] });
    expect(added.ok).toBe(true);
    const got = await engine.call('project.get');
    const project = (got as { ok: true; result: { project: Project } }).result.project;
    const timeline = project.timelines[0];
    expect(timeline.start_timecode).toEqual({ frame: 90000, drop_frame: false });
    expect(timeline.markers!.map(marker => [marker.id, marker.at])).toEqual([['mine', 5], [expect.stringMatching(/^r\d+$/), 20]]);
  });
});
