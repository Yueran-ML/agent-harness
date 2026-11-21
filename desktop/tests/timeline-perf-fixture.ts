/**
 * A large timeline for the performance tests: six video tracks and four audio tracks of a hundred
 * clips each, a thousand in all, whose sound has a waveform that is ready. The waveform is answered
 * at once, as the engine answers one that it has already worked out.
 */
import { vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { emptyGrade, type Clip, type Media, type Timeline, type Transition } from '../src/studio/engine';
import { clip, media } from './timeline-fixture';

export const VIDEO_TRACKS = 6;
export const AUDIO_TRACKS = 4;
export const PER_TRACK = 100;
/** Peaks a second, in the waveform that the engine gives. */
const PEAK_RATE = 20;

export function bigTimeline(): Timeline {
  const track = (kind: 'video' | 'audio', row: number) => ({
    id: `${kind[0]}${row}`, kind, name: `${kind === 'video' ? 'V' : 'A'}${row + 1}`, enabled: true, locked: false, transitions: [],
    clips: Array.from({ length: PER_TRACK }, (_, i) => clip(`${kind[0]}${row}_${i}`, i * 200, 180, { link: `l${row % AUDIO_TRACKS}_${i}` })),
  });
  return {
    id: 't1', name: 'Main', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000,
    tracks: [
      ...Array.from({ length: VIDEO_TRACKS }, (_, row) => track('video', row)),
      ...Array.from({ length: AUDIO_TRACKS }, (_, row) => track('audio', row)),
    ],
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
