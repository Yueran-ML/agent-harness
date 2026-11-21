/**
 * Large timelines and media pools for the tests of performance and for those that count what is
 * drawn. Nothing here mounts anything: what does is in large-project-stage.tsx.
 *
 * `bigTimeline()`, of nothing said, is what it always was: six video tracks and four audio tracks
 * of a hundred clips each, a thousand in all, laid out evenly. Of a shape with a seed it is a
 * timeline of that shape whose clips differ in length and have gaps between some of them, the same
 * on every machine and each time it is made: `M_TIMELINE` and `L_TIMELINE` are the main timelines
 * of the benchmark projects of phase 6 (a film of 8000 clips is the one that must stay fluent).
 * `bigPool(n)` is a project whose media pool holds `n` media, some of them in bins.
 *
 * The sound of every clip has a waveform that is ready: it is answered at once, as the engine
 * answers one that it has already worked out. Every clip is cut from the one medium of
 * timeline-fixture.ts, so one waveform serves them all.
 */
import { vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { emptyGrade, type Bin, type Clip, type ClipTrack, type Media, type Project, type Rate, type Timeline, type Transition } from '../src/studio/engine';
import { clip, media } from './timeline-fixture';

export const VIDEO_TRACKS = 6;
export const AUDIO_TRACKS = 4;
export const PER_TRACK = 100;
/** Peaks a second, in the waveform that the engine gives. */
const PEAK_RATE = 20;
/** How long a transition of a timeline made here is, in frames: half a second of a film. */
const TRANSITION_FRAMES = 12;
/** Of a track laid out from a seed, each clip whose place in it leaves this over when divided by `GAP_EVERY` has a gap before it. */
const GAP_EVERY = 4;

/**
 * Numbers from 0 up to 1, not reaching it, that follow from a seed alone (mulberry32): the same on
 * every machine, so that what is counted of a timeline made from them is the same everywhere.
 */
export function seeded(seed: number): () => number {
  let state = seed | 0;
  return () => {
    state = (state + 0x6D2B79F5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

/** What a timeline made here holds. */
export interface TimelineShape {
  videoTracks: number;
  audioTracks: number;
  /** The clips of all the video tracks together: shared out evenly, the first tracks taking what is left over. */
  videoClips: number;
  /** The clips of all the audio tracks together, shared out as those of the video tracks. */
  audioClips: number;
  /** The transitions of all the tracks together, each on a cut between two clips that touch; only a shape with a seed has such cuts. */
  transitions: number;
  /** How long the timeline is, in frames. A track laid out from a seed ends there; one laid out evenly, a gap before. */
  frames: number;
  rate: Rate;
  /**
   * Null for clips laid out evenly: each track's frames cut into as many slots as it has clips, a
   * clip filling nine tenths of its slot. A number for clips whose lengths differ, up to four
   * times, with a gap before one clip in `GAP_EVERY`, as they follow from that seed.
   */
  seed: number | null;
}

/** The timeline of a thousand clips that `bigTimeline()` makes where nothing is said. */
export const THOUSAND: TimelineShape = {
  videoTracks: VIDEO_TRACKS, audioTracks: AUDIO_TRACKS, videoClips: VIDEO_TRACKS * PER_TRACK, audioClips: AUDIO_TRACKS * PER_TRACK,
  transitions: 0, frames: PER_TRACK * 200, rate: { num: 25, den: 1 }, seed: null,
};
/** The main timeline of the benchmark project M: 2000 clips on 12 tracks, 30 minutes at 24 frames a second. */
export const M_TIMELINE: TimelineShape = {
  videoTracks: 4, audioTracks: 8, videoClips: 800, audioClips: 1200, transitions: 80, frames: 30 * 60 * 24, rate: { num: 24, den: 1 }, seed: 2,
};
/**
 * The main timeline of the benchmark project L, a film: 8000 clips, 3000 of picture on 8 tracks and
 * 5000 of sound on 24, two and a half hours at 24 frames a second (216000 frames), 300 transitions.
 * A slot of a video track is 144 frames or more, one of an audio track 258 or more (a clip's share
 * of its track is at least a quarter of an even one), which bounds how many clips a window holds.
 */
export const L_TIMELINE: TimelineShape = {
  videoTracks: 8, audioTracks: 24, videoClips: 3000, audioClips: 5000, transitions: 300, frames: 150 * 60 * 24, rate: { num: 24, den: 1 }, seed: 6,
};

/** How many of `total` clips the track `row` of `tracks` takes. */
const share = (total: number, tracks: number, row: number) => Math.floor(total / tracks) + (row < total % tracks ? 1 : 0);

/** The clips of a track laid out evenly: `frames` cut into a slot for each, of which a clip fills nine tenths. */
function evenClips(prefix: string, count: number, frames: number, link: (at: number) => string | null): Clip[] {
  const slot = Math.floor(frames / count);
  return Array.from({ length: count }, (_, i) => clip(`${prefix}_${i}`, i * slot, slot - Math.floor(slot / 10), { link: link(i) }));
}

/**
 * The clips of a track laid out from a seed: `frames` cut into slots whose lengths differ, up to
 * four times, a clip filling its slot but for one in `GAP_EVERY`, which leaves a gap of a tenth to
 * a half of its slot before it. The other clips touch the one before, and the last ends at `frames`.
 */
function variedClips(prefix: string, count: number, frames: number, random: () => number): Clip[] {
  const weights = Array.from({ length: count }, () => 1 + 3 * random());
  const whole = weights.reduce((sum, weight) => sum + weight, 0);
  const clips: Clip[] = [];
  let before = 0;
  let edge = 0;
  for (let i = 0; i < count; i++) {
    before += weights[i];
    const next = i === count - 1 ? frames : Math.round(frames * before / whole);
    const slot = next - edge;
    if (slot < 2) throw new Error(`${frames} frames are too few for the ${count} clips of track ${prefix}`);
    const gap = i % GAP_EVERY === GAP_EVERY - 1 ? Math.floor(slot * (0.1 + 0.4 * random())) : 0;
    // Each is cut from another place of the one medium, which lasts 4000 seconds: its waveform is its own.
    clips.push(clip(`${prefix}_${i}`, edge + gap, slot - gap, { source: { kind: 'media', media: 'm1', in: { ticks: Math.floor(random() * 75000), scale: 25 } } }));
    edge = next;
  }
  return clips;
}

/** Put `count` transitions on the cuts of the tracks between clips that touch, spread evenly over those cuts in the order of the tracks. */
function addTransitions(tracks: readonly ClipTrack[], count: number): void {
  const cuts: { track: ClipTrack; at: number }[] = [];
  for (const track of tracks) {
    for (let at = 1; at < track.clips.length; at++) {
      const left = track.clips[at - 1];
      if (left.start + left.length === track.clips[at].start) cuts.push({ track, at });
    }
  }
  if (cuts.length < count) throw new Error(`a timeline with ${cuts.length} cuts between clips that touch cannot hold ${count} transitions`);
  for (let n = 0; n < count; n++) {
    const { track, at } = cuts[Math.floor(n * cuts.length / count)];
    track.transitions.push({
      id: `x${n}`, kind: track.kind === 'video' ? 'dissolve' : 'crossfade', left: track.clips[at - 1].id, right: track.clips[at].id,
      length: TRANSITION_FRAMES, align: 'center',
    });
  }
}

/**
 * A large timeline: of nothing said, the thousand clips of `THOUSAND`; else of the shape given,
 * what is left out of it being as `THOUSAND` has it (`bigTimeline(L_TIMELINE)` is the film).
 */
export function bigTimeline(given: Partial<TimelineShape> = {}): Timeline {
  const shape: TimelineShape = { ...THOUSAND, ...given };
  const random = shape.seed === null ? null : seeded(shape.seed);
  const track = (kind: 'video' | 'audio', row: number): ClipTrack => {
    const prefix = `${kind[0]}${row}`;
    const count = kind === 'video' ? share(shape.videoClips, shape.videoTracks, row) : share(shape.audioClips, shape.audioTracks, row);
    return {
      id: prefix, kind, name: `${kind === 'video' ? 'V' : 'A'}${row + 1}`, enabled: true, locked: false, transitions: [],
      // Laid out evenly, the clips at one place of a video track and of an audio track are linked, as picture and its sound.
      clips: random === null ? evenClips(prefix, count, shape.frames, i => (shape.audioTracks > 0 ? `l${row % shape.audioTracks}_${i}` : null))
        : variedClips(prefix, count, shape.frames, random),
    };
  };
  const tracks = [
    ...Array.from({ length: shape.videoTracks }, (_, row) => track('video', row)),
    ...Array.from({ length: shape.audioTracks }, (_, row) => track('audio', row)),
  ];
  addTransitions(tracks, shape.transitions);
  return {
    id: 't1', name: 'Main', rate: { ...shape.rate }, width: 1920, height: 1080, sample_rate: 48000,
    tracks,
    grade: emptyGrade(),
  } as Timeline;
}

/**
 * The shape of a timeline as long as a film: how many tracks of picture and of sound it has, how
 * many clips lie on them, how many frames it lasts, and how many transitions, subtitles and
 * markers of clips it has.
 */
export interface FilmShape { video: number; audio: number; videoClips: number; audioClips: number; frames: number; transitions: number; cues: number; markers: number }
/** A feature film: 8000 clips on 32 tracks, two and a half hours at 24 frames a second (the size that must be fluent). */
export const FILM_L: FilmShape = { video: 8, audio: 24, videoClips: 3000, audioClips: 5000, frames: 216000, transitions: 300, cues: 2000, markers: 200 };
/** The limit: 20 000 clips on 60 tracks, three and a half hours (the size that must still open and be edited). */
export const FILM_XL: FilmShape = { video: 20, audio: 40, videoClips: 8000, audioClips: 12000, frames: 302400, transitions: 800, cues: 4000, markers: 500 };

/** Numbers between 0 and 1 that are the same at every run for the same seed (SplitMix32). */
function numbers(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x9e3779b9) >>> 0;
    let mixed = state;
    mixed = Math.imul(mixed ^ (mixed >>> 16), 0x85ebca6b);
    mixed = Math.imul(mixed ^ (mixed >>> 13), 0xc2b2ae35);
    return ((mixed ^ (mixed >>> 16)) >>> 0) / 0x100000000;
  };
}

/** How `count` clips are shared among `tracks` tracks: the first track has the most, each after it three quarters of the one before, as the tracks of a film have. */
function shares(count: number, tracks: number): number[] {
  const weights = Array.from({ length: tracks }, (_, row) => 0.75 ** row);
  const whole = weights.reduce((sum, weight) => sum + weight, 0);
  const each = weights.map(weight => Math.floor(count * weight / whole));
  each[0] += count - each.reduce((sum, part) => sum + part, 0);
  return each;
}

/**
 * A timeline of the shape given, the same at every run for the same seed. Each track has its
 * share of the clips, laid from the start to the end of the film in the order of their starts,
 * none over another: most of them meet the next, some leave a gap, and their lengths differ by up
 * to four times. The first track of picture has the transitions, at cuts where two clips meet;
 * every `markers`th clip or so of it has a marker; one track of subtitles has the subtitles.
 */
export function filmTimeline(shape: FilmShape = FILM_L, seed = 1): Timeline {
  const next = numbers(seed);
  const lane = (kind: 'video' | 'audio', row: number, count: number) => {
    // Each clip has a part of the film in proportion to a weight; of that part it takes all, or leaves a gap after it.
    const weights = Array.from({ length: count }, () => 0.5 + 1.5 * next());
    const whole = weights.reduce((sum, weight) => sum + weight, 0);
    const clips: Clip[] = [];
    let at = 0;
    let spent = 0;
    for (let i = 0; i < count; i++) {
      spent += weights[i];
      const end = Math.max(at + 1, Math.round(shape.frames * spent / whole));
      const length = next() < 0.8 ? end - at : Math.max(1, Math.round((end - at) * (0.3 + 0.6 * next())));
      clips.push(clip(`${kind[0]}${row}_${i}`, at, length));
      at = end;
    }
    return { id: `${kind[0]}${row}`, kind, name: `${kind === 'video' ? 'V' : 'A'}${row + 1}`, enabled: true, locked: false, transitions: [] as Transition[], clips };
  };
  const video = shares(shape.videoClips, shape.video).map((count, row) => lane('video', row, count));
  const audio = shares(shape.audioClips, shape.audio).map((count, row) => lane('audio', row, count));
  const first = video[0];
  for (let i = 1; i < first.clips.length && first.transitions.length < shape.transitions; i++) {
    const left = first.clips[i - 1];
    const right = first.clips[i];
    if (left.start + left.length === right.start && left.length > 24 && right.length > 24) first.transitions.push({ id: `x${i}`, left: left.id, right: right.id, length: 12, kind: 'dissolve', align: 'center' });
  }
  const every = Math.max(1, Math.floor(first.clips.length / Math.max(1, shape.markers)));
  for (let i = 0, made = 0; i < first.clips.length && made < shape.markers; i += every, made++) {
    first.clips[i] = { ...first.clips[i], markers: [{ id: `k${i}`, at: 0, length: 0, color: 'blue', name: '', note: '' }] };
  }
  const span = Math.max(2, Math.floor(shape.frames / Math.max(1, shape.cues)));
  const cues = Array.from({ length: shape.cues }, (_, i) => ({ id: `q${i}`, start: i * span, length: Math.max(1, Math.floor(span * 0.8)), text: `Line ${i + 1}` }));
  return {
    id: 't1', name: 'Film', rate: { num: 24, den: 1 }, width: 1920, height: 1080, sample_rate: 48000,
    tracks: [...video, ...audio, ...(shape.cues > 0 ? [{ id: 's0', kind: 'subtitle' as const, name: 'Subtitles', enabled: true, locked: false, language: 'en', cues }] : [])],
    grade: emptyGrade(),
  } as Timeline;
}

/** How many clips a timeline has on its tracks of picture and sound. */
export const clipCount = (timeline: Timeline): number => timeline.tracks.reduce((sum, track) => sum + (track.kind === 'subtitle' ? 0 : track.clips.length), 0);


/** How many media the pools of the benchmark projects M and L hold. */
export const M_MEDIA = 1000;
export const L_MEDIA = 5000;

const padded = (value: number, digits: number) => String(value).padStart(digits, '0');
const SUFFIX = 'ABCDEFGHJKLMNPQRSTUVWXYZ';

/**
 * A medium of a pool, named as the files of a shoot are: of each twenty, sixteen takes of a camera
 * with their sound, three recordings of sound alone and, the last of them, a still without sound.
 */
function poolMedium(at: number, bin: string | null, random: () => number): Media {
  const day = Math.floor(at / 250) + 1;
  const folder = `D:\\Film\\Day ${padded(day, 2)}`;
  const kept = { id: `m${at + 1}`, bin, mark_in: null, mark_out: null, identity: { size: 1_000_000 + Math.floor(random() * 4_000_000_000), modified_us: 0, digest: padded(at, 64) } };
  if (at % 20 === 19) {
    const name = `DSC_${padded(at + 1, 5)}.jpg`;
    return { ...kept, name, path: `${folder}\\Stills\\${name}`,
      facts: { duration: { ticks: 1, scale: 25 }, video: { still: true, width: 6000, height: 4000, rate: { num: 25, den: 1 }, codec: 'mjpeg', bits: 8, rotation: 0 }, audio: null } };
  }
  const seconds = 8 + Math.floor(random() * 240);
  if (at % 5 === 4) {
    const recording = Math.floor(at / 5);
    const name = `S${padded(Math.floor(recording / 8) + 1, 3)}_T${padded(recording % 8 + 1, 2)}.wav`;
    return { ...kept, name, path: `${folder}\\Sound\\${name}`,
      facts: { duration: { ticks: seconds * 48000, scale: 48000 }, video: null, audio: { rate: 48000, channels: 2, codec: 'pcm_s24le' } } };
  }
  const roll = Math.floor(at / 40) + 1;
  const letters = SUFFIX[Math.floor(random() * SUFFIX.length)] + SUFFIX[Math.floor(random() * SUFFIX.length)];
  const name = `${'AB'[roll % 2]}${padded(roll, 3)}_C${padded(at % 40 + 1, 3)}_09${padded(day % 28 + 1, 2)}${letters}.mov`;
  const large = random() < 0.5;
  return { ...kept, name, path: `${folder}\\Camera\\${name}`,
    facts: {
      duration: { ticks: seconds * 24, scale: 24 },
      video: { width: large ? 3840 : 1920, height: large ? 2160 : 1080, rate: { num: 24, den: 1 }, codec: large ? 'prores' : 'h264', bits: large ? 10 : 8, rotation: 0 },
      audio: { rate: 48000, channels: 2, codec: 'pcm_s24le' },
    } };
}

/**
 * A project whose media pool holds `count` media and no timeline: the last `binned` of them (a
 * fifth, where it is not said) in `bins` bins (ten), each fourth of which lies in the bin before
 * it; the others loose, in the master bin, which is the one that the pool shows as it opens. The
 * same each time it is made of the same `seed`.
 */
export function bigPool(count: number, given: { binned?: number; bins?: number; seed?: number } = {}): Project {
  const shape = { binned: Math.floor(count / 5), bins: 10, seed: 6, ...given };
  const random = seeded(shape.seed);
  const bins: Bin[] = Array.from({ length: shape.bins }, (_, at) => (at % 4 === 3
    ? { id: `b${at + 1}`, name: `Selects ${padded(Math.floor(at / 4) + 1, 2)}`, parent: `b${at}` }
    : { id: `b${at + 1}`, name: `Day ${padded(at + 1, 2)}`, parent: null }));
  const loose = bins.length > 0 ? count - Math.min(count, shape.binned) : count;
  return {
    schema: 6, next_id: count + bins.length + 1, bins,
    media: Array.from({ length: count }, (_, at) => poolMedium(at, at < loose ? null : bins[at % bins.length].id, random)),
    timelines: [], groups: [],
  };
}

/** Peaks for the whole of `media`: two channels, a wave whose height changes along it. */
function peaks(item: Media): string {
  const seconds = item.facts.duration.ticks / item.facts.duration.scale;
  const bins = Math.ceil(seconds * PEAK_RATE);
  const bytes = new Uint8Array(bins * 4);
  for (let bin = 0; bin < bins; bin++) {
    const height = Math.round(Math.abs(Math.sin(bin / 7)) * 120);
    for (let channel = 0; channel < 2; channel++) {
      bytes[(bin * 2 + channel) * 2] = (256 - height) & 255;
      bytes[(bin * 2 + channel) * 2 + 1] = height;
    }
  }
  let text = '';
  for (let at = 0; at < bytes.length; at += 0x8000) text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  return btoa(text);
}

/** A bridge whose waveforms are ready: the answer comes at once. */
export function readyBridge(): Pick<EngineBridge, 'call' | 'onEvent'> {
  const encoded = peaks(media);
  return {
    call: vi.fn(async (method: string) => method === 'media.waveform'
      ? { ok: true, result: { rate: PEAK_RATE, channels: 2, peaks: encoded } }
      : { ok: true, result: null }),
    onEvent: () => () => {},
  } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
}

/** The middle of a list of times, its 95th percentile and its largest. */
export function spread(times: readonly number[]): { p50: number; p95: number; max: number } {
  const sorted = [...times].sort((a, b) => a - b);
  const at = (part: number) => sorted[Math.min(sorted.length - 1, Math.ceil(part * sorted.length) - 1)];
  return { p50: at(0.5), p95: at(0.95), max: sorted[sorted.length - 1] };
}
