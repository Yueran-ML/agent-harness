import { memo, useCallback, useDeferredValue, useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { useWords } from '../../app/locale';
import type { ChannelSource, Clip, Rate } from '../engine';
import { retimeCourse } from '../retime';
import { ChunkedPeaks, sourceInterval, viewOf, type Peaks, type Waveforms } from './waveforms';

export type WaveClip = Pick<Clip, 'start' | 'length' | 'source' | 'speed' | 'reverse' | 'retime'>;

/** How wide a tile of a waveform is, in CSS pixels. */
export const TILE = 512;

/** A number of pixels as a path writes it, to a tenth. */
const tenth = (value: number) => Math.round(value * 10) / 10;

function paths(data: Peaks, clip: WaveClip, rate: Rate, from: number, to: number, width: number): string[] {
  const columns = Math.max(1, Math.ceil(width / 2));
  const shapes = Array.from({ length: data.channels }, () => '');
  const half = 30 / data.channels;
  const extent = new Int16Array(2);
  // A column of pixels is a span of frames of the clip, and so a span of the source, in bins of peaks.
  const begins = clip.source.kind === 'media' ? clip.source.in.ticks / clip.source.in.scale : 0;
  const step = rate.den / rate.num * clip.speed.num / clip.speed.den;
  const bin = (frame: number) => {
    const into = Math.max(0, Math.min(clip.length, frame - clip.start));
    return (clip.reverse ? begins + (clip.length - into) * step : begins + into * step) * data.rate;
  };
  // A clip with speed points sounds along their path, a piece for each segment that plays: a column
  // of pixels shows what those of its frames read that are of such a segment, and nothing where the
  // clip holds one picture, which is silent.
  const parts = retimeCourse(clip)?.parts();
  if (parts) {
    const seconds = rate.den / rate.num;
    const lows = new Array<number>(data.channels);
    const highs = new Array<number>(data.channels);
    for (let column = 0; column < columns; column++) {
      const first = Math.max(0, Math.min(clip.length, from + (to - from) * column / columns - clip.start));
      const last = Math.max(0, Math.min(clip.length, from + (to - from) * (column + 1) / columns - clip.start));
      let sounds = false;
      for (const part of parts) {
        const starts = Math.max(first, part.from);
        const ends = Math.min(last, part.to);
        if (part.step === 0 || ends <= starts) continue;
        let a = (begins + (part.at + part.step * (starts - part.from)) * seconds) * data.rate;
        let b = (begins + (part.at + part.step * (ends - part.from)) * seconds) * data.rate;
        if (a > b) [a, b] = [b, a];
        for (let channel = 0; channel < data.channels; channel++) {
          data.extent(a, b, channel, extent);
          lows[channel] = sounds ? Math.min(lows[channel], extent[0]) : extent[0];
          highs[channel] = sounds ? Math.max(highs[channel], extent[1]) : extent[1];
        }
        sounds = true;
      }
      if (!sounds) continue;
      const x = tenth((column + 0.5) * width / columns);
      for (let channel = 0; channel < data.channels; channel++) {
        const center = (channel + 0.5) * 60 / data.channels + 2;
        shapes[channel] += `M${x},${tenth(center - highs[channel] / 127 * half)}V${tenth(center - lows[channel] / 127 * half)}`;
      }
    }
    return shapes;
  }
  for (let column = 0; column < columns; column++) {
    let a = bin(from + (to - from) * column / columns);
    let b = bin(from + (to - from) * (column + 1) / columns);
    if (a > b) [a, b] = [b, a];
    const x = tenth((column + 0.5) * width / columns);
    for (let channel = 0; channel < data.channels; channel++) {
      data.extent(a, b, channel, extent);
      const center = (channel + 0.5) * 60 / data.channels + 2;
      shapes[channel] += `M${x},${tenth(center - extent[1] / 127 * half)}V${tenth(center - extent[0] / 127 * half)}`;
    }
  }
  return shapes;
}

/** A number for each object that a tile is drawn from, for the keys of the tiles kept. */
const numbers = new WeakMap<object, number>();
let counted = 0;
const numberOf = (thing: object) => {
  let number = numbers.get(thing);
  if (number === undefined) numbers.set(thing, number = ++counted);
  return number;
};
/**
 * What a tile of `from`–`to` (frames) is drawn from: its peaks; of a waveform held in chunks, the
 * chunks that it reads, so that a chunk made or let go elsewhere in the source does not draw it again.
 */
function peaksKey(data: Peaks, clip: WaveClip, rate: Rate, from: number, to: number): string {
  if (!(data instanceof ChunkedPeaks)) return String(numberOf(data));
  const [low, high] = sourceInterval(clip, rate, from, to);
  return data.readers(low * data.rate, high * data.rate).map(each => each ? numberOf(each) : '-').join(',');
}
/** How many tiles are kept, at most: some megabytes of paths. */
const KEPT = 512;
/** The shapes of tiles drawn, the last drawn last: a zoom back, or a scroll back, finds them here. */
const kept = new Map<string, string[]>();
function tileShapes(data: Peaks, clip: WaveClip, rate: Rate, scale: number, index: number, width: number): string[] {
  const left = index * TILE;
  // Repeated edits can share the same waveform. A simple clip reads exactly the
  // same source interval after a move or a copy. A speed curve has its own path.
  const source = clip.source.kind === 'media' ? clip.source.in : null;
  const mapping = clip.retime ? numberOf(clip)
    : [source?.ticks ?? 0, source?.scale ?? 1, clip.speed.num, clip.speed.den, clip.reverse, clip.length].join('/');
  const key = `${peaksKey(data, clip, rate, clip.start + left / scale, clip.start + (left + width) / scale)}:${mapping}:${rate.num}/${rate.den}:${scale}:${index}`;
  let shapes = kept.get(key);
  if (shapes) kept.delete(key);
  else {
    shapes = paths(data, clip, rate, clip.start + left / scale, clip.start + (left + width) / scale, width);
    if (kept.size >= KEPT) kept.delete(kept.keys().next().value!);
  }
  kept.set(key, shapes);
  return shapes;
}

/**
 * One tile of a waveform: the `index`th TILE pixels of the clip, at a zoom. Its shape is worked out
 * once for its peaks, clip and zoom, and kept a while: a tile already drawn stays as the window
 * moves past it, and is found again at a zoom that it was drawn at before.
 */
const WaveTile = memo(function WaveTile({ data, media, clip, rate, scale, index, channel, gain = 1 }: {
  data: Peaks; media: string; clip: WaveClip; rate: Rate; scale: number; index: number;
  channel?: number; gain?: number;
}) {
  const left = index * TILE;
  const width = Math.max(1, Math.min(TILE, clip.length * scale - left));
  const drawn = useMemo(() => tileShapes(data, clip, rate, scale, index, width), [data, clip, rate, scale, index, width]);
  const y = channel === undefined ? 0 : channel * 60 / data.channels + 2;
  const height = channel === undefined ? 64 : 60 / data.channels;
  return <svg className="timeline-waveform" viewBox={`0 ${y} ${width} ${height}`} preserveAspectRatio="none" aria-hidden="true"
    style={{ left, width }} data-waveform={media} data-tile={index}>
    {drawn.map((path, at) => channel !== undefined && at !== channel ? null : <path key={at} d={path} transform={`translate(0,${(at + .5) * 60 / data.channels + 2}) scale(1,${gain}) translate(0,${-((at + .5) * 60 / data.channels + 2)})`} />)}
  </svg>;
});

/** What a waveform shows before its first tiles: none. */
const NOTHING = { from: 0, to: 0, scale: 1 };

/**
 * The waveform of a clip of sound, where it lies in the window `from`–`to` (frames): fixed tiles of
 * the clip, those the window covers. Scrolling mounts only the tiles that come into the window.
 *
 * New tiles are worked out after the scroll or the zoom has been drawn (a deferred value): until
 * then the tiles drawn before stay, stretched to the new zoom, so that neither waits for them.
 *
 * With `length`, the bins of the media's waveform, the cache is told which bins of the source the
 * window shows, and asks for the chunks of them (a long source is never asked for whole); the
 * tiles read the chunks held, and a chunk not yet made draws as nothing until it is.
 */
export const Waveform = memo(function Waveform({ cache, media, clip, rate, from, to, scale, channel, gain, stream, mix, remix, length }: {
  cache: Waveforms; media: string; clip: WaveClip; rate: Rate; from: number; to: number; scale: number;
  channel?: number; gain?: number; stream?: number; mix?: readonly ChannelSource[]; remix?: number; length?: number;
}) {
  const words = useWords().label.studio.timeline;
  const subscribe = useCallback((listener: () => void) => cache.subscribe(media, listener, stream, mix, remix, length), [cache, media, stream, mix, remix, length]);
  const snapshot = useCallback(() => cache.get(media, stream, mix, remix), [cache, media, stream, mix, remix]);
  const state = useSyncExternalStore(subscribe, snapshot, snapshot);
  // This drawing, as the cache knows what each drawing of a waveform shows.
  const [owner] = useState(() => ({}));
  const view = viewOf(clip, rate, from, to);
  useEffect(() => { cache.show(owner, media, { from: view.from, to: view.to }, stream, mix, remix); }, [cache, owner, media, view.from, view.to, stream, mix, remix]);
  useEffect(() => () => cache.show(owner, media, null, stream, mix, remix), [cache, owner, media, stream, mix, remix]);
  const wanted = useMemo(() => ({ from, to, scale }), [from, to, scale]);
  // A clip that comes into the window draws its tiles after it is drawn itself.
  const shown = useDeferredValue(wanted, NOTHING);
  if (state.state !== 'ready') return <span className="timeline-wave-status" title={state.state === 'failed' ? state.message : undefined}>
    {state.state === 'failed' ? words.waveFailed : words.wavePending}
  </span>;
  const total = clip.length * shown.scale;
  // (Nothing is shown before the first tiles are worked out: no tile lies between 0 and 0.)
  const first = Math.max(0, Math.floor((shown.from - clip.start) * shown.scale / TILE));
  const last = Math.min(Math.ceil(total / TILE), Math.ceil((shown.to - clip.start) * shown.scale / TILE));
  const tiles = [];
  for (let index = first; index < last; index++) tiles.push(index);
  const stretch = shown === NOTHING ? 1 : scale / shown.scale;
  return <div className="timeline-wave-tiles" style={stretch === 1 ? undefined : { transform: `scaleX(${stretch})` }}>
    {tiles.map(index => <WaveTile key={index} data={state.data} media={media} clip={clip} rate={rate} scale={shown.scale} index={index} channel={channel} gain={gain} />)}
  </div>;
});
