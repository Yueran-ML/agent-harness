import type { EngineBridge } from '../../bridge';
import { callEngine, EngineError, type ChannelSource, type Clip, type Media, type Rate } from '../engine';
import { retimeCourse } from '../retime';

/** What the drawing of a waveform reads: the least and greatest peak of a channel between two bins of the source. */
export interface Peaks {
  readonly rate: number;
  readonly channels: number;
  readonly bytes: number;
  extent(from: number, to: number, channel: number, out: [number, number] | Int16Array): void;
}

/** Min/max pyramid: zoomed-out pixels retain peaks without scanning the whole source on every scroll. */
export class PeakData implements Peaks {
  readonly levels: Int8Array[];
  readonly bins: number;
  get bytes(): number { return this.levels.reduce((sum, level) => sum + level.byteLength, 0); }
  constructor(readonly rate: number, readonly channels: number, encoded: string) {
    const bytes = Int8Array.from(atob(encoded), char => char.charCodeAt(0));
    if (rate <= 0 || channels <= 0 || bytes.length % (channels * 2) !== 0) throw new Error('Invalid waveform dimensions.');
    this.bins = bytes.length / (channels * 2);
    this.levels = [bytes];
    let previous = bytes;
    let count = this.bins;
    while (count > 1) {
      const nextCount = Math.ceil(count / 2);
      const next = new Int8Array(nextCount * channels * 2);
      for (let bin = 0; bin < nextCount; bin++) for (let channel = 0; channel < channels; channel++) {
        const a = (bin * 2 * channels + channel) * 2;
        const b = ((Math.min(bin * 2 + 1, count - 1)) * channels + channel) * 2;
        const into = (bin * channels + channel) * 2;
        next[into] = Math.min(previous[a], previous[b]);
        next[into + 1] = Math.max(previous[a + 1], previous[b + 1]);
      }
      this.levels.push(next);
      previous = next;
      count = nextCount;
    }
  }
  range(from: number, to: number, channel: number): [number, number] {
    const out: [number, number] = [0, 0];
    this.extent(from, to, channel, out);
    return out;
  }
  /** The least and the greatest peak between two bins, written into `out`; [0, 0] where there are none. */
  extent(from: number, to: number, channel: number, out: [number, number] | Int16Array): void {
    let first = Math.max(0, Math.floor(from));
    const end = Math.min(this.bins, Math.ceil(to));
    if (first >= end) { out[0] = 0; out[1] = 0; return; }
    let min = 127;
    let max = -128;
    while (first < end) {
      let level = 31 - Math.clz32(end - first);
      while (level > 0 && (first & ((1 << level) - 1)) !== 0) level--;
      const offset = ((first >> level) * this.channels + channel) * 2;
      const values = this.levels[level];
      if (values[offset] < min) min = values[offset];
      if (values[offset + 1] > max) max = values[offset + 1];
      first += 1 << level;
    }
    out[0] = min;
    out[1] = max;
  }
}

/**
 * A display interval maps to the continuous source interval, in seconds; reverse swaps its ends.
 * A clip with speed points reads its source along their path: the interval is from the lowest
 * place of the path over those frames to the highest, which it may come to anywhere among them.
 */
export function sourceInterval(clip: Pick<Clip, 'start' | 'length' | 'source' | 'speed' | 'reverse' | 'retime'>, rate: Rate, from: number, to: number): [number, number] {
  const start = clip.source.kind === 'media' ? clip.source.in.ticks / clip.source.in.scale : 0;
  const course = retimeCourse(clip);
  if (course) {
    const first = Math.max(0, from - clip.start);
    const last = Math.max(first, Math.min(clip.length, to - clip.start));
    // The path goes one way along a segment: it is lowest and highest at the ends of the interval or at a speed point between them.
    const places = [course.along(first), course.along(last), ...course.parts().filter(part => part.from > first && part.from < last).map(part => part.at)];
    const frame = rate.den / rate.num;
    return [start + Math.min(...places) * frame, start + Math.max(...places) * frame];
  }
  const step = rate.den / rate.num * clip.speed.num / clip.speed.den;
  const a = Math.max(0, from - clip.start);
  const b = Math.min(clip.length, to - clip.start);
  return clip.reverse ? [start + (clip.length - b) * step, start + (clip.length - a) * step] : [start + a * step, start + b * step];
}

/** The bins of a second of a waveform, always (PROTOCOL.md, "Thumbnails and waveforms"). */
export const WAVE_RATE = 100;
/** The bins of a chunk of a waveform: 300 seconds of its source (PROTOCOL.md, "Bins of a waveform, in chunks"). */
export const CHUNK_BINS = 30000;
/** How far beyond a view its chunks are asked for, at least: 30 seconds of the source on either side (else half the view). */
const AHEAD_BINS = 3000;
/** The most chunks that one view asks for, from where it begins: 8 hours of its source. */
export const MOST_WANTED = 96;
/** A chunk that no view shows is let go when it is further than this many chunks from every chunk that a view shows. */
export const NEAR_CHUNKS = 2;
/** The most chunks of one waveform kept that no view shows (the nearest to what is shown, or the last made where nothing is). */
export const MOST_IDLE = 8;

/** Bins of the source that a drawing shows: `from` to before `to`. */
export interface WaveView { from: number; to: number }

/** The bins of the waveform of media, as the engine counts them (the last partial bin too); none where its duration is not known. */
export function binsOf(media: Pick<Media, 'facts'> | undefined): number | undefined {
  const duration = media?.facts.duration;
  return duration && duration.scale > 0 && duration.ticks >= 0 ? Math.ceil(duration.ticks * WAVE_RATE / duration.scale) : undefined;
}

/** The bins of the source that a clip shows between two frames of its timeline, whole bins. */
export function viewOf(clip: Parameters<typeof sourceInterval>[0], rate: Rate, from: number, to: number): WaveView {
  const [low, high] = sourceInterval(clip, rate, from, to);
  const first = Math.max(0, Math.floor(low * WAVE_RATE));
  return { from: first, to: Math.max(first + 1, Math.ceil(high * WAVE_RATE)) };
}

/**
 * The chunks that a view asks for: those that hold its bins and a little beyond them (half the view
 * or 30 s, whichever is more, on either side), none past the end of the source where that is known,
 * and at most MOST_WANTED of them.
 */
export function chunksOfView(view: WaveView, total: number | undefined): number[] {
  const margin = Math.max(AHEAD_BINS, (view.to - view.from) / 2);
  const low = Math.max(0, Math.floor(view.from - margin));
  const high = total === undefined ? Math.ceil(view.to + margin) : Math.min(total, Math.ceil(view.to + margin));
  if (high <= low) return [];
  const first = Math.floor(low / CHUNK_BINS);
  const end = Math.min(Math.ceil(high / CHUNK_BINS), first + MOST_WANTED);
  const chunks: number[] = [];
  for (let chunk = first; chunk < end; chunk++) chunks.push(chunk);
  return chunks;
}

/**
 * The peaks of the chunks of a waveform that are held, read as one waveform of the whole source by
 * the bins of the source: a bin of a chunk that is not held reads as nothing.
 */
export class ChunkedPeaks implements Peaks {
  readonly bytes: number;
  /** One after the greatest chunk held. */
  private readonly end: number;
  private readonly scratch = new Int16Array(2);
  constructor(readonly rate: number, readonly channels: number, readonly chunks: ReadonlyMap<number, PeakData>) {
    let bytes = 0;
    let end = 0;
    for (const [chunk, data] of chunks) { bytes += data.bytes; end = Math.max(end, chunk + 1); }
    this.bytes = bytes;
    this.end = end;
  }
  range(from: number, to: number, channel: number): [number, number] {
    const out: [number, number] = [0, 0];
    this.extent(from, to, channel, out);
    return out;
  }
  /**
   * The chunks that the bins from `from` to before `to` are read from, in order, up to the last
   * chunk held: `null` for one not held. A drawing of those bins is the same while these are.
   */
  readers(from: number, to: number): (PeakData | null)[] {
    const readers: (PeakData | null)[] = [];
    const last = Math.min(this.end, Math.ceil(Math.max(from, to) / CHUNK_BINS));
    for (let chunk = Math.floor(Math.max(0, from) / CHUNK_BINS); chunk < last; chunk++) readers.push(this.chunks.get(chunk) ?? null);
    return readers;
  }
  extent(from: number, to: number, channel: number, out: [number, number] | Int16Array): void {
    const first = Math.max(0, Math.floor(from));
    const end = Math.ceil(to);
    let min = 127;
    let max = -128;
    let any = false;
    const last = Math.min(this.end, Math.ceil(end / CHUNK_BINS));
    for (let chunk = Math.floor(first / CHUNK_BINS); chunk < last; chunk++) {
      const data = this.chunks.get(chunk);
      if (!data) continue;
      const base = chunk * CHUNK_BINS;
      const a = Math.max(first, base) - base;
      const b = Math.min(end - base, data.bins, CHUNK_BINS);
      if (a >= b) continue;
      data.extent(a, b, channel, this.scratch);
      if (this.scratch[0] < min) min = this.scratch[0];
      if (this.scratch[1] > max) max = this.scratch[1];
      any = true;
    }
    out[0] = any ? min : 0;
    out[1] = any ? max : 0;
  }
}

export type WaveState = { state: 'loading' | 'pending' } | { state: 'ready'; data: Peaks } | { state: 'failed'; message: string };
/** A chunk of a waveform: asked (`asking`), being made (`pending`, until its notification), held, or refused. */
interface Chunk { state: 'asking' | 'pending' | 'ready' | 'failed'; data?: PeakData; message?: string; again: boolean }
interface Entry {
  media: string; stream?: number; mix?: ChannelSource[]; remix?: number; value: WaveState; listeners: Set<() => void>; running: boolean; again: boolean;
  /**
   * How the waveform is asked for: whole, as it always was; or by chunks of bins. Not chosen while
   * the length of the source is known but no view says what it shows.
   */
  mode: 'whole' | 'chunks' | null;
  /** The bins of the source, where known: from the media's duration, or from what the engine answered. */
  total?: number;
  /** What each drawing of it shows, by the drawing. */
  views: Map<object, WaveView>;
  chunks: Map<number, Chunk>;
}
const waveformKey = (media: string, stream?: number, mix?: readonly ChannelSource[], remix?: number) => JSON.stringify([media, stream ?? null, mix?.map(source => [source.stream, source.channel]) ?? null, remix ?? null]);
/** The reason that the engine gave for refusing, and the bins of the source where it said them. */
const refusal = (error: unknown) => {
  const data = error instanceof EngineError && typeof error.data === 'object' && error.data !== null ? error.data as { reason?: unknown; bins?: unknown } : {};
  return { reason: typeof data.reason === 'string' ? data.reason : null, bins: typeof data.bins === 'number' ? data.bins : null };
};
const messageOf = (error: unknown) => error instanceof Error ? error.message : String(error);
/** Whether two sets of chunks held are the same chunks, of the same peaks. */
const sameChunks = (a: ReadonlyMap<number, PeakData>, b: ReadonlyMap<number, PeakData>) => a.size === b.size && [...a].every(([chunk, data]) => b.get(chunk) === data);

/**
 * One cache per project session. Completion notifications can precede the pending response.
 *
 * A waveform whose drawings say what they show (`show`) and whose source's length is given
 * (`subscribe`'s `length`) is asked for by chunks of CHUNK_BINS bins: those that the views need,
 * a little ahead of them, each once; a chunk that is being made is asked for again when the
 * notification of bins that overlap it comes. Where the views need every chunk of the source, it is
 * asked for whole, as before, which is one job and one message for the same decoding. A whole
 * waveform that the engine refuses as `too_large` is asked for by chunks after that.
 *
 * Memory: the chunks that a view needs are kept; of the others, those further than NEAR_CHUNKS from
 * every chunk shown are let go, and at most MOST_IDLE are kept for each waveform (about 2 MB of a
 * stereo source: a chunk is 120 KB of peaks and as much again of its pyramid); waveforms that no
 * drawing shows are let go beyond 32 of them or 32 MiB, as whole waveforms are.
 */
export class Waveforms {
  private readonly entries = new Map<string, Entry>();
  private off: (() => void) | null = null;
  private epoch = 0;
  private active = true;
  constructor(private readonly bridge: Pick<EngineBridge, 'call' | 'onEvent'>, private readonly session: number) {}
  connect(): void {
    if (this.off) return;
    this.active = true;
    this.off = this.bridge.onEvent(event => {
      if (event.kind !== 'notification' || event.session !== this.session || event.method !== 'media.waveform') return;
      const { media: id, stream, mix, remix, from, to } = event.params as { media?: string; stream?: number; mix?: ChannelSource[]; remix?: number; from?: number; to?: number };
      const entry = id ? this.entries.get(waveformKey(id, stream, mix, remix)) : null;
      if (!id || !entry) return;
      if (entry.mode === 'chunks') { this.told(entry, from, to); return; }
      // Nothing was asked for yet of a waveform whose views have not said what they show.
      if (entry.mode !== 'whole') return;
      if (entry.running) entry.again = true;
      else this.fetch(entry);
    });
    for (const entry of this.entries.values()) {
      if (!entry.listeners.size) continue;
      if (entry.mode === 'chunks' || entry.mode === null && entry.total !== undefined) this.ask(entry);
      else if (!entry.running && entry.value.state !== 'ready') this.fetch(entry);
    }
  }
  disconnect(): void {
    this.off?.(); this.off = null; this.active = false; this.epoch++;
    for (const entry of this.entries.values()) {
      entry.running = false;
      // What was asked, or is being made, is asked again on the next connection: its answer or notification is lost.
      for (const [chunk, held] of entry.chunks) if (held.state === 'asking' || held.state === 'pending') entry.chunks.delete(chunk);
    }
  }
  private entry(id: string, stream?: number, mix?: readonly ChannelSource[], remix?: number): Entry {
    const key = waveformKey(id, stream, mix, remix);
    let entry = this.entries.get(key);
    if (!entry) {
      entry = { media: id, stream, remix, ...(mix ? { mix: mix.map(source => ({ ...source })) } : {}), value: { state: 'loading' }, listeners: new Set(), running: false, again: false,
        mode: null, views: new Map(), chunks: new Map() };
      this.entries.set(key, entry);
    }
    return entry;
  }
  get(id: string, stream?: number, mix?: readonly ChannelSource[], remix?: number): WaveState { return this.entry(id, stream, mix, remix).value; }
  /**
   * Listens to a waveform. With `length`, the bins of its source, it is asked for as the views of
   * `show` need it; without, it is asked for whole at once, as before.
   */
  subscribe(id: string, listener: () => void, stream?: number, mix?: readonly ChannelSource[], remix?: number, length?: number): () => void {
    const entry = this.entry(id, stream, mix, remix);
    if (length !== undefined && entry.total === undefined) entry.total = length;
    entry.listeners.add(listener);
    if (entry.mode === 'chunks' || entry.mode === null && entry.total !== undefined) {
      // A chunk that failed is asked for again by a new drawing, as a whole waveform that failed is.
      for (const [chunk, held] of entry.chunks) if (held.state === 'failed') entry.chunks.delete(chunk);
      this.ask(entry);
      this.settle(entry);
    } else if (entry.value.state === 'loading' || entry.value.state === 'failed') this.fetch(entry);
    return () => {
      entry.listeners.delete(listener);
      this.trim();
    };
  }
  /**
   * Says which bins of the source a drawing (`owner`) shows, or that it shows none any more
   * (`null`): the chunks that the views need are asked for, and those far from all of them let go.
   */
  show(owner: object, id: string, view: WaveView | null, stream?: number, mix?: readonly ChannelSource[], remix?: number): void {
    const key = waveformKey(id, stream, mix, remix);
    if (view === null) {
      const entry = this.entries.get(key);
      if (!entry || !entry.views.delete(owner)) return;
      if (entry.mode === 'chunks') this.settle(entry);
      this.trim();
      return;
    }
    const entry = this.entry(id, stream, mix, remix);
    const before = entry.views.get(owner);
    if (before && before.from === view.from && before.to === view.to) return;
    entry.views.set(owner, { from: view.from, to: view.to });
    this.ask(entry);
    if (entry.mode === 'chunks') this.settle(entry);
  }
  /** The chunks that the views of a waveform need; with none, a waveform asked for by chunks shows its whole source (its first chunk while its length is not known). */
  private wanted(entry: Entry): Set<number> {
    const wanted = new Set<number>();
    const views: WaveView[] = entry.views.size ? [...entry.views.values()] : entry.mode === 'chunks' && entry.listeners.size ? [{ from: 0, to: entry.total ?? CHUNK_BINS }] : [];
    for (const view of views) for (const chunk of chunksOfView(view, entry.total)) wanted.add(chunk);
    return wanted;
  }
  /** Asks for what the views of a waveform need that is not held or asked for already. */
  private ask(entry: Entry): void {
    if (!this.active) return;
    if (entry.mode === null) {
      if (entry.total === undefined) entry.mode = 'whole';
      else {
        const wanted = this.wanted(entry);
        if (!wanted.size) return;
        // Every chunk of the source is needed: the whole waveform is the same decoding, in one job and one message.
        entry.mode = wanted.size >= Math.ceil(entry.total / CHUNK_BINS) ? 'whole' : 'chunks';
      }
    }
    if (entry.mode === 'whole') {
      if (entry.value.state === 'loading' || entry.value.state === 'failed') this.fetch(entry);
      return;
    }
    for (const chunk of this.wanted(entry)) {
      if (entry.chunks.has(chunk)) continue;
      const held: Chunk = { state: 'asking', again: false };
      entry.chunks.set(chunk, held);
      this.fetchChunk(entry, chunk, held);
    }
  }
  /** A notification of bins `from`–`to` (or of the whole waveform): the chunks being made that it overlaps are asked for again. */
  private told(entry: Entry, from?: number, to?: number): void {
    for (const [chunk, held] of entry.chunks) {
      if (held.state === 'ready' || held.state === 'failed') continue;
      const first = chunk * CHUNK_BINS;
      if (from !== undefined && to !== undefined && (to <= first || from >= first + CHUNK_BINS)) continue;
      if (held.state === 'asking') held.again = true;
      else this.fetchChunk(entry, chunk, held);
    }
  }
  private params(entry: Entry): Record<string, unknown> {
    return { media: entry.media, ...(entry.stream === undefined ? {} : { stream: entry.stream }), ...(entry.mix ? { mix: entry.mix } : {}), ...(entry.remix === undefined ? {} : { remix: entry.remix }) };
  }
  private fetchChunk(entry: Entry, chunk: number, held: Chunk): void {
    if (!this.active) return;
    held.state = 'asking';
    held.again = false;
    const epoch = this.epoch;
    const from = chunk * CHUNK_BINS;
    const to = entry.total === undefined ? from + CHUNK_BINS : Math.min(from + CHUNK_BINS, entry.total);
    void callEngine(this.bridge, 'media.waveform', { ...this.params(entry), from, to }, { expectedSession: this.session }).then(answer => {
      if (epoch !== this.epoch || entry.chunks.get(chunk) !== held) return;
      if ('pending' in answer) { held.state = 'pending'; return; }
      const data = new PeakData(answer.rate, answer.channels, answer.peaks);
      const end = answer.to ?? (answer.from ?? from) + data.bins;
      // The last chunk ends where the source does.
      if (end < from + CHUNK_BINS) entry.total = end;
      // Chunks of another layout of channels are of a waveform made before: they are let go.
      for (const [other, kept] of entry.chunks) if (kept.data && kept.data.channels !== data.channels) entry.chunks.delete(other);
      held.state = 'ready';
      held.data = data;
    }).catch(error => {
      if (epoch !== this.epoch || entry.chunks.get(chunk) !== held) return;
      const { reason, bins } = refusal(error);
      // A chunk past the end of the source: the engine says where the source ends, and the chunk is not there.
      if (reason === 'range' && bins !== null) { entry.total = bins; entry.chunks.delete(chunk); return; }
      held.state = 'failed';
      held.message = messageOf(error);
    }).finally(() => {
      if (epoch !== this.epoch) return;
      this.settle(entry);
      // Its notification came before the answer that it is being made.
      if (entry.chunks.get(chunk) === held && held.state === 'pending' && held.again) this.fetchChunk(entry, chunk, held);
    });
  }
  /** What a waveform asked for by chunks is now, from its chunks; its listeners are told where that changed. */
  private settle(entry: Entry): void {
    if (entry.mode !== 'chunks') return;
    this.letGo(entry);
    const ready = new Map<number, PeakData>();
    let message: string | null = null;
    let pending = false;
    for (const [chunk, held] of entry.chunks) {
      if (held.state === 'ready' && held.data) ready.set(chunk, held.data);
      else if (held.state === 'failed') message ??= held.message ?? '';
      else pending = true;
    }
    const before = entry.value;
    let value: WaveState;
    const first = ready.values().next().value;
    if (first) value = before.state === 'ready' && before.data instanceof ChunkedPeaks && sameChunks(before.data.chunks, ready) ? before : { state: 'ready', data: new ChunkedPeaks(first.rate, first.channels, ready) };
    else if (message !== null) value = before.state === 'failed' && before.message === message ? before : { state: 'failed', message };
    else {
      const state = pending ? 'pending' : 'loading';
      value = before.state === state ? before : { state };
    }
    if (value === before) return;
    entry.value = value;
    for (const listener of entry.listeners) listener();
    this.trim();
  }
  /** Lets go of the chunks that no view needs and that are far from those it does, and of the oldest beyond MOST_IDLE. */
  private letGo(entry: Entry): void {
    const wanted = this.wanted(entry);
    const idle = [...entry.chunks.keys()].filter(chunk => !wanted.has(chunk) && entry.chunks.get(chunk)!.state !== 'asking');
    if (!idle.length) return;
    if (!wanted.size) {
      // Nothing is shown: the last made are kept, at most MOST_IDLE (a Map is in the order its chunks were asked for).
      for (const chunk of idle.slice(0, Math.max(0, idle.length - MOST_IDLE))) entry.chunks.delete(chunk);
      return;
    }
    const distance = (chunk: number) => Math.min(...[...wanted].map(other => Math.abs(other - chunk)));
    const near = idle.map(chunk => ({ chunk, distance: distance(chunk) })).sort((a, b) => a.distance - b.distance);
    near.forEach(({ chunk, distance }, index) => { if (distance > NEAR_CHUNKS || index >= MOST_IDLE) entry.chunks.delete(chunk); });
  }
  private trim(): void {
    let bytes = [...this.entries.values()].reduce((sum, entry) => sum + (entry.value.state === 'ready' ? entry.value.data.bytes : 0), 0);
    // Visible waveforms remain resident; old, offscreen analyses do not accumulate after a fast scroll.
    for (const [id, entry] of this.entries) {
      if (this.entries.size <= 32 && bytes <= 32 * 1024 * 1024) break;
      if (entry.listeners.size === 0 && entry.views.size === 0 && !entry.running && ![...entry.chunks.values()].some(held => held.state === 'asking')) {
        if (entry.value.state === 'ready') bytes -= entry.value.data.bytes;
        this.entries.delete(id);
      }
    }
  }
  private fetch(entry: Entry): void {
    if (!this.active || entry.running) return;
    entry.mode ??= 'whole';
    entry.running = true;
    entry.again = false;
    const epoch = this.epoch;
    void callEngine(this.bridge, 'media.waveform', this.params(entry), { expectedSession: this.session }).then(answer => {
      if (epoch !== this.epoch) return;
      entry.value = 'pending' in answer ? { state: 'pending' } : { state: 'ready', data: new PeakData(answer.rate, answer.channels, answer.peaks) };
    }).catch(error => {
      if (epoch !== this.epoch) return;
      // A whole waveform larger than one message is shown a part at a time.
      if (refusal(error).reason === 'too_large') { entry.mode = 'chunks'; entry.value = { state: 'loading' }; return; }
      entry.value = { state: 'failed', message: messageOf(error) };
    }).finally(() => {
      if (epoch !== this.epoch) return;
      entry.running = false;
      if (entry.mode === 'chunks') {
        this.ask(entry);
        this.settle(entry);
        for (const listener of entry.listeners) listener();
        return;
      }
      for (const listener of entry.listeners) listener();
      if (entry.again) this.fetch(entry);
      this.trim();
    });
  }
}
