import { onMac } from '../../app/system';
import type { Media, Rate, Timeline } from '../engine';
import type { Edit, Targets, Transaction } from './commands';

/** Same integer tick bounds as model::span::frames_for_span and edit::place::longest, at speed 1. */
export function materialLength(media: Media, rate: Rate): number {
  if (media.facts.video?.still && !media.mark_out) return Math.floor(5 * rate.num / rate.den);
  const { ticks, scale } = media.facts.duration;
  const from = media.mark_in?.ticks ?? 0;
  const to = media.mark_out?.ticks ?? ticks;
  const frames = (span: number) => span < 0 ? 0n : ((BigInt(span) + 1n) * BigInt(rate.num) - 1n) / (BigInt(rate.den) * BigInt(scale));
  const marked = frames(to - from);
  const bounded = frames(ticks - from - 1) + 1n;
  const source = frames(ticks - from);
  return Number([marked, bounded, source, BigInt(Number.MAX_SAFE_INTEGER)].reduce((a, b) => a < b ? a : b));
}

/** How media is dropped from the pool: inserted or overwriting, with its picture, its sound, or both. */
export interface DropMode { insert: boolean; picture: boolean; sound: boolean }
/**
 * The mode of a drop by the keys held as it is let go, as DaVinci Resolve has them (Reference
 * Manual 20, p. 748): Ctrl+Shift inserts; Shift places only the sound, Alt only the picture; else
 * it overwrites, with both.
 */
export function dropMode(keys: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }): DropMode {
  const control = keys.ctrlKey || keys.metaKey;
  if (control && keys.shiftKey) return { insert: true, picture: true, sound: true };
  return { insert: false, picture: !keys.shiftKey, sound: !keys.altKey || keys.shiftKey };
}

/**
 * The effect that a drag over a track asks for, by what the drag allows (its `effectAllowed`). A Mac lets a drag do only what the
 * keys held allow, a link with Control, a copy with Option and a move with ⌘, and it refuses a drop that asks for another; so there
 * a drag asks for a copy where it allows one, and else for a move or a link, the keys of the drop being read as it is let go. Elsewhere
 * a drag asks for a copy, whatever is held.
 */
export function dropEffectOf(allowed: string): 'copy' | 'move' | 'link' {
  if (!onMac() || !allowed || /copy|all|uninitialized/i.test(allowed)) return 'copy';
  if (/move/i.test(allowed)) return 'move';
  return /link/i.test(allowed) ? 'link' : 'copy';
}

/**
 * Batch the pool's ordered selection so the whole drop is one shared undo step. Dropped on a video
 * track, the picture goes there and the sound to the targeted audio track; dropped on an audio
 * track, the sound goes there and the picture to the targeted video track, so that media with both
 * keeps both (none where the video target is off). A drop of only the sound or only the picture
 * leaves the other out.
 */
export function dropMedia(timeline: Timeline, revision: number, media: readonly Media[], ids: readonly string[], track: string, targets: Targets, at: number,
  mode: DropMode = { insert: false, picture: true, sound: true }, nested: string | null = null): Transaction | null {
  const destination = timeline.tracks.find(item => item.id === track);
  if (!destination || destination.locked || destination.kind === 'subtitle' || (!ids.length && !nested)) return null;
  const both = destination.kind === 'video' ? { video_track: track, audio_track: targets.audio_track ?? null } : { video_track: targets.video_track ?? null, audio_track: track };
  const routing = { video_track: mode.picture ? both.video_track : null, audio_track: mode.sound ? both.audio_track : null };
  if (routing.video_track === null && routing.audio_track === null) return null;
  if (nested) {
    if (timeline.id === nested || timeline.multicam) return null;
    return { revision, ops: [{ edit: mode.insert ? 'insert' : 'overwrite', timeline: timeline.id, source: { kind: 'nested', timeline: nested }, at, ...routing }] };
  }
  const ops: Edit[] = [];
  for (const id of ids) {
    const item = media.find(item => item.id === id);
    if (!item) return null;
    ops.push({ edit: mode.insert ? 'insert' : 'overwrite', timeline: timeline.id, source: { kind: 'media', media: id }, at, ...routing });
    at += materialLength(item, timeline.rate);
  }
  return { revision, ops };
}
