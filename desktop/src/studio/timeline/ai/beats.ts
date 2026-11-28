/**
 * The beats of the media of clips of sound on a timeline (spec of the video AI round, §13.5 and §17.6; PROTOCOL.md, "Smart bins,
 * sound classes and beats"): what `media.beats` answers of media, asked once for a session, a media and the digest of its analysis;
 * where they fall on the frames of a clip, through its speed, its direction and its speed points; which of them are drawn at a zoom;
 * and the beat lines drawn on the timeline, which snapping takes as targets (`snap.ts`).
 *
 * Beats are in media time, microseconds from the media's origin, as `source.in` of a clip counts (spec §2). A beat lies on the
 * nearest edge of a frame of the timeline: what is dragged onto it snaps to a frame, as every edit is.
 */
import type { EngineBridge } from '../../../bridge';
import { callEngine, type Clip, type Rate, type Timeline } from '../../engine';
import { clipCourse } from '../../retime';
import type { MediaBeats } from '../../videoAiEngine';
import { clipLocations } from '../selection';

/** A beat on a clip: the frame of the timeline that it lies on, and whether it is a downbeat (the first of a bar). */
export interface ClipBeat { frame: number; down: boolean }
/** No beats. */
export const NO_BEATS: readonly ClipBeat[] = [];

/**
 * The beats of media that lie on the frames of a clip, in the order of the timeline and each frame once (a downbeat kept where a
 * beat and a downbeat fall on one frame): each at the frame of the clip whose place in its media it is, through the clip's course
 * (`clipCourse`: its speed and its direction, or its speed points, where a beat may be heard more than once), rounded to the
 * nearest edge of a frame. A beat that the clip does not play is left out; a clip of no media, or of no frame, has none.
 */
export function clipBeats(clip: Clip, rate: Rate, beats: MediaBeats): ClipBeat[] {
  if (clip.source.kind !== 'media' || clip.length <= 0 || rate.num <= 0 || rate.den <= 0 || clip.source.in.scale <= 0) return [];
  const course = clipCourse(clip);
  if (course === null) return [];
  const begins = clip.source.in.ticks / clip.source.in.scale;
  const frames = rate.num / rate.den;
  const downs = new Set(beats.downbeats);
  const found: ClipBeat[] = [];
  beats.beats_us.forEach((at, index) => {
    if (!Number.isFinite(at)) return;
    // Its place along the clip's path: in frames of the source at the rate of the timeline, above where the clip begins in its media.
    const place = (at / 1e6 - begins) * frames;
    for (const frame of course.framesAt(place)) {
      if (frame >= 0 && frame < clip.length) found.push({ frame: clip.start + Math.round(frame), down: downs.has(index) });
    }
  });
  found.sort((a, b) => a.frame - b.frame || Number(b.down) - Number(a.down));
  return found.filter((each, at) => at === 0 || found[at - 1].frame !== each.frame);
}

/** The least pixels between two lines drawn: beats closer at a zoom are drawn on their downbeats alone, and closer still not at all. */
export const LEAST_GAP_PX = 4;
/** Which beats of a clip are drawn at a zoom: all of them, the downbeats alone, or none. */
export type BeatDensity = 'all' | 'downbeats' | 'none';

/** The median distance of beats from the one before, in frames; none for fewer than two. */
function spacing(beats: readonly ClipBeat[]): number {
  if (beats.length < 2) return Infinity;
  const gaps = beats.slice(1).map((beat, at) => beat.frame - beats[at].frame).sort((a, b) => a - b);
  return gaps[Math.floor(gaps.length / 2)];
}

/**
 * Which beats are drawn where a frame is `pixelsPerFrame` pixels wide: all, where they are at least `LEAST_GAP_PX` apart (by the
 * median); else the downbeats, where there are some and they are; else none. A clip of no width draws none.
 */
export function densityOf(beats: readonly ClipBeat[], pixelsPerFrame: number): BeatDensity {
  if (beats.length === 0 || !(pixelsPerFrame > 0)) return 'none';
  if (spacing(beats) * pixelsPerFrame >= LEAST_GAP_PX) return 'all';
  const downs = beats.filter(beat => beat.down);
  return downs.length > 0 && spacing(downs) * pixelsPerFrame >= LEAST_GAP_PX ? 'downbeats' : 'none';
}

/** The beats drawn at a density. */
export function beatsShown(beats: readonly ClipBeat[], density: BeatDensity): readonly ClipBeat[] {
  if (density === 'all') return beats;
  return density === 'downbeats' ? beats.filter(beat => beat.down) : NO_BEATS;
}

/**
 * The lines of beats as two paths of an SVG laid over a clip whose box is its frames across and 1 down: one through the beats, one
 * through the downbeats, each a stroke from the top to the bottom at the frame of each, counted from the clip's first frame.
 */
export function beatPaths(beats: readonly ClipBeat[], start: number): { beats: string; downbeats: string } {
  let plain = '';
  let downs = '';
  for (const beat of beats) {
    const line = `M${beat.frame - start} 0V1`;
    if (beat.down) downs += line;
    else plain += line;
  }
  return { beats: plain, downbeats: downs };
}

// --- The beats of media, as `media.beats` answers them.

/** The most media whose beats are held: the first asked of is let go first. */
export const MOST_HELD = 64;
/** What is asked of the engine, by session, media and digest: what it answers, or none where it refuses. */
const asked = new Map<string, Promise<MediaBeats | null>>();
/** What has been answered, by the same key, for a clip that is drawn again to find at once. */
const answered = new Map<string, MediaBeats | null>();

/** The key of the beats of media in a session, of the analysis of a digest. */
export function beatsKey(session: number, media: string, digest: string): string {
  return JSON.stringify([session, media, digest]);
}

/** What the engine answered, its times and indices kept where they are numbers, or none where it is not an answer of beats. */
function readBeats(answer: MediaBeats | null | undefined): MediaBeats | null {
  if (answer === null || answer === undefined || !Array.isArray(answer.beats_us)) return null;
  const downbeats = Array.isArray(answer.downbeats) ? answer.downbeats.filter(index => Number.isInteger(index) && index >= 0) : [];
  return {
    beats_us: answer.beats_us.filter(at => typeof at === 'number' && Number.isFinite(at)), downbeats,
    bpm: typeof answer.bpm === 'number' ? answer.bpm : 0, meter: typeof answer.meter === 'number' ? answer.meter : 0,
  };
}

/** The beats of media held for a key, as `{ beats }` (none where the engine refused them), or nothing where they are not held yet. */
export function heldBeats(key: string): { beats: MediaBeats | null } | null {
  return answered.has(key) ? { beats: answered.get(key) ?? null } : null;
}

/**
 * The beats of media whose analysis has a digest, as the engine of a session answers `media.beats`: asked once for each, and kept
 * for as long as `MOST_HELD` allow. A refusal (media of no beats, an analysis missing from the store, the replay) is kept as none,
 * so that the clips of the media do not ask again until the digest or the session changes.
 */
export function beatsOf(bridge: Pick<EngineBridge, 'call'>, session: number, media: string, digest: string): Promise<MediaBeats | null> {
  const key = beatsKey(session, media, digest);
  const kept = asked.get(key);
  if (kept !== undefined) return kept;
  const asking = callEngine(bridge, 'media.beats', { media }, { expectedSession: session }).then(readBeats, () => null).then((beats) => {
    if (asked.has(key)) answered.set(key, beats);
    return beats;
  });
  if (asked.size >= MOST_HELD) {
    const first = asked.keys().next().value!;
    asked.delete(first);
    answered.delete(first);
  }
  asked.set(key, asking);
  return asking;
}

/** Let go of every beat held and every line drawn: for the tests, which begin each with nothing. */
export function forgetBeats(): void {
  asked.clear();
  answered.clear();
  drawn.clear();
}

// --- The beat lines drawn, which snapping takes as targets.

/** A clip whose beat lines are drawn: the clip as it was drawn, and the frames of the timeline that its lines are at. */
interface Drawn { clip: Clip; frames: readonly number[] }
/** The beat lines drawn, by the id of their clip: one for each place that draws the clip (the two timelines of the Cut page). */
const drawn = new Map<string, Drawn[]>();

/** Say that the beat lines of a clip are drawn at frames of its timeline; what is given back says that they are drawn no more. */
export function drawBeats(clip: Clip, frames: readonly number[]): () => void {
  const entry: Drawn = { clip, frames };
  drawn.set(clip.id, [...drawn.get(clip.id) ?? [], entry]);
  return () => {
    const left = (drawn.get(clip.id) ?? []).filter(each => each !== entry);
    if (left.length > 0) drawn.set(clip.id, left);
    else drawn.delete(clip.id);
  };
}

/**
 * The frames of the beat lines drawn on the clips of a timeline, in order and each once, but those of the clips `excluded` (what is
 * dragged takes its own beats with it): of each clip that lies on the timeline as it was drawn, so that a line drawn of a clip that
 * has moved or changed since is no target.
 */
export function beatTargets(timeline: Timeline, excluded: readonly string[]): number[] {
  if (drawn.size === 0) return [];
  const locations = clipLocations(timeline);
  const skipped = new Set(excluded);
  const frames: number[] = [];
  for (const [id, entries] of drawn) {
    if (skipped.has(id)) continue;
    const clip = locations.get(id)?.clip;
    for (const entry of entries) if (entry.clip === clip) for (const frame of entry.frames) frames.push(frame);
  }
  frames.sort((a, b) => a - b);
  return frames.filter((frame, at) => at === 0 || frames[at - 1] !== frame);
}

/** Two lists of frames in order, as one in order, each frame once. */
export function withBeats(frames: readonly number[], beats: readonly number[]): number[] {
  const all: number[] = [];
  const put = (frame: number) => { if (all.length === 0 || all[all.length - 1] !== frame) all.push(frame); };
  let i = 0;
  let j = 0;
  while (i < frames.length || j < beats.length) {
    if (j >= beats.length || (i < frames.length && frames[i] <= beats[j])) put(frames[i++]);
    else put(beats[j++]);
  }
  return all;
}
