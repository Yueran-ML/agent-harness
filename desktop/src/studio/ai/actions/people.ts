/**
 * The actions of people and of the classes of sound of the AI Tools menus (spec of the video AI round, §13.2, §13.4, §17.1 and
 * §17.6; Reference Manual 20, pp. 413–417), which the menus of `ai/menus.ts` call with the AI context of the moment:
 *
 * - Analyze clips for people asks the job `people` of the selected media, only when asked (research Q5), and once it is done opens
 *   the People Management window on what it found, as DaVinci Resolve does ("Afterwards, the People Management window appears").
 * - People opens the People Management window (Workspace > People).
 * - Audio Classification > Analyze asks the job `classify_sound` of the selected media; a class set by hand is kept by it.
 * - Audio Classification > Clear Classification asks first (Remove or Cancel), then takes the class of the sound of each media chosen
 *   that has one away, `set_media_ai {sound: null}`, as one step, which Undo brings back.
 */
import { applyAi, type AiContext } from '../context';
import type { VideoJobFinished } from '../../videoAiEngine';
import { askToClear } from '../../people/asks';
import { classifiedOf, clearOps } from '../../people/sound';

/**
 * Do `then` once the job asked ends done, whatever order its id and its end are heard in: the end of a job can be told before the
 * answer that names it is read. `asked` gives the id of the job, or null where the ask was refused (which the jobs said).
 */
function onceDone(ctx: AiContext, asked: Promise<string | null>, then: () => void): void {
  const ended = new Map<string, VideoJobFinished>();
  let id: string | null | undefined;
  const stop = ctx.jobs.onFinished((finished) => {
    if (id === undefined) {
      ended.set(finished.job, finished);
      return;
    }
    if (finished.job !== id) return;
    stop();
    if (finished.outcome === 'done') then();
  });
  void asked.then((job) => {
    id = job;
    const early = job === null ? undefined : ended.get(job);
    ended.clear();
    if (job === null || early !== undefined) stop();
    if (early?.outcome === 'done') then();
  }, () => { stop(); });
}

/** Analyze clips for people: the job `people` of the selected media; the People Management window once it is done. */
export function analyzePeople(ctx: AiContext, media: string[]): void {
  if (media.length === 0) return;
  onceDone(ctx, ctx.jobs.ask({ kind: 'people', media: [...media] }), () => ctx.openWindow('people'));
}

/** People: the People Management window. */
export function openPeople(ctx: AiContext): void {
  ctx.openWindow('people');
}

/** Audio Classification > Analyze: the job `classify_sound` of the selected media. */
export function classifySound(ctx: AiContext, media: string[]): void {
  if (media.length > 0) void ctx.jobs.ask({ kind: 'classify_sound', media: [...media] });
}

/**
 * Audio Classification > Clear Classification: the question first, then the class of the sound of each media chosen that has one
 * taken away, as one step, at the revision of the moment Remove is clicked. Nothing where none of them has a class.
 */
export function clearClassification(ctx: AiContext, media: string[]): void {
  const ids = classifiedOf(ctx.project, media).map(each => each.id);
  if (ids.length === 0) return;
  askToClear({ count: ids.length, remove: (now) => { void applyAi(now, clearOps(now.project, ids)); } });
}
