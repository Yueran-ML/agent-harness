/**
 * What decides whether a clip on the timeline mounts what the AI features draw in it (spec of the video AI round, §17.1): a few looks
 * at the clip's own settings, so that an ordinary clip mounts nothing for them and is drawn as before.
 */
import type { Clip, Media } from '../engine';

/** The kinds of nodes of a composition whose planes models make. */
const AI_FUSION_KINDS: ReadonlySet<string> = new Set(['magic_mask', 'depth_map', 'relight', 'object_removal']);

/**
 * Whether models may make something of a clip of picture that the bands on it show: a clip whose speed changes (Speed Warp, of its
 * own Motion Estimation or of the project's Frame Interpolation), one that sets something of the AI features, a corrector of its
 * grade with Motion Effects (UltraNR), Magic Mask or an effect of a node, or a node of its composition whose planes models make.
 */
export function mayShowAiBands(clip: Clip): boolean {
  if (clip.ai !== undefined || clip.retime !== undefined || clip.reverse || clip.speed.num !== clip.speed.den) return true;
  const graded = clip.grade.nodes.some(node => node.kind === 'corrector'
    && (node.params.motion !== undefined || node.params.magic_mask !== undefined || node.params.effect !== undefined));
  return graded || clip.fusion?.nodes.some(node => AI_FUSION_KINDS.has(node.kind)) === true;
}

/** Whether the media of a clip of sound has beats to draw on it (Detect Music Beats made them). */
export function hasBeats(media: Media): boolean {
  return media.ai?.beats !== undefined;
}
