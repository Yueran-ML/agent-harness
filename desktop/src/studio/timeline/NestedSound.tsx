import { createContext, useContext } from 'react';
import type { Clip, Project, Rate } from '../engine';
import { Waveform } from './Waveform';
import { binsOf, type Waveforms } from './waveforms';

export const SoundProject = createContext<Project | null>(null);

/** Keep the complete inner clip so its in point and speed curve apply even to a trimmed angle.
 * The visible portion is clipped to the outer clip by the same window used for speech requests. */
function parts(project: Project, clip: Clip, rate: Rate, from: number, to: number) {
  const source = clip.source;
  if (source.kind !== 'nested') return [];
  const inner = project.timelines.find(t => t.id === source.timeline);
  const track = inner?.tracks.find(t => t.id === source.track);
  if (!inner || !track || track.kind !== 'audio' || !track.enabled) return [];
  const first = source.in.ticks / source.in.scale * inner.rate.num / inner.rate.den;
  const ratio = rate.num / rate.den * inner.rate.den / inner.rate.num * clip.speed.den / clip.speed.num;
  const low = Math.max(from, clip.start);
  const high = Math.min(to, clip.start + clip.length);
  return track.clips.flatMap(child => {
    if (child.source.kind !== 'media') return [];
    const width = child.length * ratio;
    const offset = (child.start - first) * ratio;
    const start = clip.start + (clip.reverse ? clip.length - offset - width : offset);
    const a = Math.max(low, start);
    const b = Math.min(high, start + width);
    if (b <= a) return [];
    const at = (frame: number) => child.start + (clip.reverse ? start + width - frame : frame - start) / ratio;
    return [{ child, id: child.source.media, rate: inner.rate, ratio, start, width,
      from: at(clip.reverse ? b : a), to: at(clip.reverse ? a : b) }];
  });
}

export function sourceMediaIds(project: Project | null, clip: Clip, clock?: Rate, range?: { from: number; to: number } | null): string[] {
  if (clip.source.kind === 'media') return [clip.source.media];
  if (!project || clip.source.kind !== 'nested') return [];
  const rate = clock ?? project.timelines.find(t => t.tracks.some(track => track.kind === 'audio'
    && track.clips.some(candidate => candidate.id === clip.id)))?.rate;
  if (!rate) return [];
  return parts(project, clip, rate, range?.from ?? clip.start, range?.to ?? clip.start + clip.length).map(part => part.id);
}

export function NestedSound({ clip, rate, from, to, scale, waves, channel, gain }: {
  clip: Clip; rate: Rate; from: number; to: number; scale: number; waves: Waveforms; channel?: number; gain?: number;
}) {
  const project = useContext(SoundProject);
  if (!project) return null;
  return <>{parts(project, clip, rate, from, to).map(part => {
    const media = project.media.find(m => m.id === part.id);
    if (!media?.facts.audio) return null;
    return <div key={part.child.id} style={{ position: 'absolute', top: 0, bottom: 0,
      left: (part.start - clip.start) * scale, width: part.width * scale, pointerEvents: 'none',
      transform: clip.reverse ? 'scaleX(-1)' : undefined }}>
      <Waveform cache={waves} media={part.id} clip={part.child} rate={part.rate} scale={scale * part.ratio}
        from={part.from} to={part.to} length={binsOf(media)} channel={channel} gain={gain} />
    </div>;
  })}</>;
}
