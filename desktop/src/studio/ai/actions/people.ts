/**
 * The actions of people and of sound classes of the AI tools (spec of the video AI round, §17.1 and §17.6): Analyze clips for
 * people, the People Management window, and Audio Classification's Analyze and Clear Classification. The frame made them with these
 * signatures (V1-12): each asks the job, opens the window or sends the one operation that it names, with no more (Clear
 * Classification without the confirmation that it is to have); V3-04 rewrites this file whole, keeping the signatures, which the
 * menus call.
 */
import { applyAi, type AiContext } from '../context';

/** Analyze clips for people: the job `people` of the media chosen. */
export function analyzePeople(ctx: AiContext, media: string[]): void {
  if (media.length > 0) void ctx.jobs.ask({ kind: 'people', media: [...media] });
}

/** People: the People Management window. */
export function openPeople(ctx: AiContext): void {
  ctx.openWindow('people');
}

/** Audio Classification > Analyze: the job `classify_sound` of the media chosen. */
export function classifySound(ctx: AiContext, media: string[]): void {
  if (media.length > 0) void ctx.jobs.ask({ kind: 'classify_sound', media: [...media] });
}

/** Audio Classification > Clear Classification: the class of the sound of each media chosen that has one taken away, as one step. */
export function clearClassification(ctx: AiContext, media: string[]): void {
  const chosen = new Set(media);
  void applyAi(ctx, ctx.project.media.filter(each => chosen.has(each.id) && each.ai?.sound !== undefined)
    .map(each => ({ op: 'set_media_ai' as const, id: each.id, sound: null })));
}
