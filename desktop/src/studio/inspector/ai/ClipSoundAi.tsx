import type { AiClipProps } from '../../ai/context';

/**
 * The sound by models of a clip, in the inspector's Audio tab (spec of the video AI round, §17.6 and §15.3): a place kept for it on
 * the one clip of sound chosen, which Voice Isolation, the Dialogue Leveler, the Dialogue Separator and the Music Remixer of the clip
 * take, over those of its track. V3-11 rewrites this file whole, keeping these props, which the inspector gives it.
 */
export function ClipSoundAi({ clip }: AiClipProps) {
  return <section className="inspector-ai" data-clip={clip.id} data-test="clip-sound-ai" />;
}
