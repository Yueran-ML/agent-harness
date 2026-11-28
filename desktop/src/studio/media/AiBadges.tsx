import type { Media } from '../engine';

/** What the media pool gives the badges of a medium: the medium, on its thumbnail and on its row of the list. */
export interface AiBadgesProps { media: Media }

/**
 * The badges that the AI features put on a medium of the media pool (spec of the video AI round, §17.6): a place kept for them on its
 * thumbnail and its row of the list, which the speech balloon of a transcribed medium (Reference Manual 20, p. 848) and the class
 * of its sound take. The pool mounts them only for media that hold something of the AI features (`ai`). V3-04 rewrites this file
 * whole, keeping these props, which the pool gives it.
 */
export function AiBadges({ media }: AiBadgesProps) {
  return <span className="ai-badges" data-media={media.id} data-test="ai-badges" />;
}
