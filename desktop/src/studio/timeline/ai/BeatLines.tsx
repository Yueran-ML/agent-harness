import type { AiClipDrawingProps } from '../../ai/context';

/**
 * The beats and downbeats of the media of a clip of sound, drawn on the clip (spec of the video AI round, §17.6 and §13.5): a place
 * kept for them in the clip on the timeline (`ClipView.tsx`), mounted only for a clip whose media has beats, which `media.beats` and
 * the snapping to them take. V3-05 rewrites this file whole, keeping these props, which the clip gives it.
 */
export function BeatLines({ clip }: AiClipDrawingProps) {
  return <span className="timeline-clip-ai" data-clip={clip.id} data-test="beat-lines" />;
}
