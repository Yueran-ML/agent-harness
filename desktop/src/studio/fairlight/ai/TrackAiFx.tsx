import type { ClipTrack, Op, Timeline } from '../../engine';
import type { AiBridge } from '../../ai/context';

/** What a channel strip of the mixer gives the sound by models of its track, in its Track FX row. */
export interface TrackAiFxProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  /** The timeline as the copy has it, and the track of sound of the strip. */
  timeline: Timeline;
  track: ClipTrack;
  /** Send operations as one transaction: whether the engine took it. */
  onApply(ops: Op[]): Promise<boolean>;
  onProblem(problem: string): void;
}

/**
 * The Track FX of models of a track of sound (spec of the video AI round, §17.6 and §15.3): a place kept for them in the Track FX row
 * of its channel strip, beside the Ducker, which Voice Isolation, the Dialogue Leveler, the Dialogue Separator and the Music Remixer
 * of the track and its "analysing" state take. V3-11 rewrites this file whole, keeping these props, which the strip gives it.
 */
export function TrackAiFx({ track }: TrackAiFxProps) {
  return <span className="track-ai-fx" data-track={track.id} data-test="track-ai-fx" />;
}
