import { backwardAt } from '../../retime';
import type { Clip } from '../../engine';
import type { TrackDirection } from '../../videoAiEngine';

export function sourceDirection(clip: Clip, frame: number, direction: TrackDirection): TrackDirection {
  if (!backwardAt(clip, frame - clip.start)) return direction;
  switch (direction) {
    case 'forward': return 'reverse';
    case 'reverse': return 'forward';
    case 'one_forward': return 'one_reverse';
    case 'one_reverse': return 'one_forward';
    default: return direction;
  }
}
