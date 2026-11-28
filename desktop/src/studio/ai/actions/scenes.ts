/**
 * The actions of scene cuts of the AI tools (spec of the video AI round, §13.1, §17.1 and §17.6), which the menus call: Detect Scene
 * Cuts of a timeline (the Edit page's Timeline > AI Tools, the Cut page's Timeline Actions), which opens its dialog, and the Scene
 * Cut Detector of the Media page (the media pool's AI Tools, the button above the viewer), which opens the Scene Detect window on
 * media. Each says plainly, through the context, why it opens nothing where it has nothing to work on.
 */
import { storedLanguage, wordsFor } from '../../../app/locale';
import type { ScenesSentence } from '../../../messages/scenes';
import { frameCount, hasMovingPicture } from '../../scenes/model';
import { sceneWordsOf } from '../../scenes/words';
import type { Marks } from '../../timeline/snap';
import type { AiContext } from '../context';

/** Say a sentence of the windows of scene cuts through the context, in the words of the catalogue in use. */
function tell(ctx: AiContext, sentence: ScenesSentence): void {
  ctx.onProblem(sceneWordsOf(wordsFor(storedLanguage())).hints[sentence]);
}

/** The In to Out of the page's marks (`out` is the frame after the Out frame), where both are set and hold a frame. */
function rangeOfMarks(marks: Marks | null | undefined): { from: number; to: number } | null {
  if (marks === null || marks === undefined || marks.in === null || marks.out === null || !(marks.out > marks.in)) return null;
  return { from: marks.in, to: marks.out };
}

/**
 * Detect Scene Cuts (p. 458): its dialog (threshold, method, the tracks of picture), on a timeline, given the page's In and Out
 * points where it has them, so that only that range is cut. A timeline that is not in the project, or that has no clip of media with
 * a moving picture, is said so.
 */
export function detectSceneCuts(ctx: AiContext, timeline: string, marks?: Marks | null): void {
  const shown = ctx.project.timelines.find(each => each.id === timeline);
  if (shown === undefined) { tell(ctx, 'This timeline is not in the project.'); return; }
  const moving = shown.tracks.some(track => track.kind === 'video' && track.clips.some((clip) => {
    if (clip.source.kind !== 'media') return false;
    const id = clip.source.media;
    const media = ctx.project.media.find(each => each.id === id);
    return media !== undefined && hasMovingPicture(media);
  }));
  if (!moving) { tell(ctx, 'This timeline has no clips with moving pictures to cut.'); return; }
  const range = rangeOfMarks(marks);
  ctx.openWindow('detect_cuts', { timeline, ...(range === null ? {} : range) });
}

/**
 * Scene Cut Detector (pp. 459–464): the Scene Detect window, on media with a moving picture. Media that is not in the project, or
 * that has no moving picture (sound alone, a still), is said so.
 */
export function openSceneDetector(ctx: AiContext, media: string): void {
  const found = ctx.project.media.find(each => each.id === media);
  if (found === undefined) { tell(ctx, 'This media is not in the project.'); return; }
  if (frameCount(found) <= 0) { tell(ctx, 'Media with moving pictures is needed to find scene cuts.'); return; }
  ctx.openWindow('scene_detect', { media });
}
