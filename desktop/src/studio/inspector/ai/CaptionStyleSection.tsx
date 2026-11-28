import type { Op, SubtitleTrack, Timeline } from '../../engine';
import type { AiBridge } from '../../ai/context';

/** What the inspector of a subtitle gives the style of the captions of its track. */
export interface CaptionStyleSectionProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  /** The timeline as the copy has it, and the subtitle track of the subtitle chosen. */
  timeline: Timeline;
  track: SubtitleTrack;
  /** Send operations as one transaction: whether the engine took it. */
  onApply(ops: Op[]): Promise<boolean>;
  onProblem(problem: string): void;
}

/**
 * The Style of the captions of a subtitle track (spec of the video AI round, §17.6 and §16.3): a place kept for it in the track's part
 * of the subtitle's inspector (`CuePanel.tsx`), which the font, size, colours, highlight, outline, box, position, alignment, Animation
 * and the presets take. V4-05 rewrites this file whole, keeping these props, which the inspector gives it.
 */
export function CaptionStyleSection({ track }: CaptionStyleSectionProps) {
  return <section className="inspector-ai" data-track={track.id} data-test="caption-style-section" />;
}
