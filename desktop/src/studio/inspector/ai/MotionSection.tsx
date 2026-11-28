import type { AiClipProps } from '../../ai/context';

/**
 * Motion Estimation and Motion Range of a clip, in Retime and Scaling of the inspector's Video tab (spec of the video AI round, §17.6
 * and §10.2): a place kept for them on the one clip of picture chosen, which Speed Warp's Faster and Better among the estimations take.
 * V3-06 rewrites this file whole, keeping these props, which the inspector gives it.
 */
export function MotionSection({ clip }: AiClipProps) {
  return <section className="inspector-ai" data-clip={clip.id} data-test="motion-section" />;
}
