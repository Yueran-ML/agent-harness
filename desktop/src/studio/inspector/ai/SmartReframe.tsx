import type { AiClipProps } from '../../ai/context';

/**
 * Smart Reframe in the Video tab of the inspector (spec of the video AI round, §17.6 and §13.6): a place kept for it after Retime and
 * Scaling, on the one clip of picture chosen, which its Object of Interest (Auto, or a Reference Point drawn on the viewer) and
 * Reframe take. V3-05 rewrites this file whole, keeping these props, which the inspector gives it.
 */
export function SmartReframe({ clip }: AiClipProps) {
  return <section className="inspector-ai" data-clip={clip.id} data-test="smart-reframe" />;
}
