import type { Clip, Media, Timeline } from '../engine';
import { clockOf, timecode } from '../timecode';

export function clipLabel(timeline: Timeline, clip: Clip, media: readonly Media[]): string {
  const source = clip.source;
  const name = clip.name || (source.kind === 'media' ? media.find(each => each.id === source.media)?.name
    : source.kind === 'title' ? source.text : undefined);
  return (name || timeline.name) + ' · ' + timecode(clip.start, clockOf(timeline));
}
