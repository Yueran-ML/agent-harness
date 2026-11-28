import type { AiClipProps } from '../../ai/context';

/**
 * Super Scale of the media of a clip, in the inspector's Video tab as Clip Attributes > Video has it (spec of the video AI round, §17.6
 * and §10.4): a place kept for it on the one clip of picture chosen, which 2x, 3x and 4x, Enhanced, Sharpness and Noise Reduction,
 * the job's progress and the warning of the processor take. V3-06 rewrites this file whole, keeping these props, which the inspector
 * gives it.
 */
export function SuperScaleSection({ clip }: AiClipProps) {
  return <section className="inspector-ai" data-clip={clip.id} data-test="super-scale-section" />;
}
