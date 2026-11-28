import type { AiClipProps } from '../../ai/context';

/**
 * The AI Music Editor of a clip of music, in the inspector's Audio tab (spec of the video AI round, §17.6 and §15.7): a place kept for
 * it on the one clip of sound chosen whose media's sound is music, or whose track's Track Category is, which Target Length, Adjust,
 * the four options and Live Trim take. V4-06 rewrites this file whole, keeping these props, which the inspector gives it.
 */
export function MusicEditorSection({ clip }: AiClipProps) {
  return <section className="inspector-ai" data-clip={clip.id} data-test="music-editor-section" />;
}
