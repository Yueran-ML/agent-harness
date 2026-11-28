import type { AiClipDrawingProps } from '../../ai/context';

/**
 * The bands of what models have made of a clip of picture (spec of the video AI round, §17.6): a place kept for them in the clip on the
 * timeline (`ClipView.tsx`), which the runs of Speed Warp, UltraNR, Depth Map and Magic Mask held (`video.series`) take. A clip of
 * picture is not given its pixels a frame (`pixelsPerFrame` is 0): the bands are laid out in shares of the clip. V3-06 rewrites this
 * file whole, keeping these props, which the clip gives it.
 */
export function AiBands({ clip }: AiClipDrawingProps) {
  return <span className="timeline-clip-ai" data-clip={clip.id} data-test="ai-bands" />;
}
