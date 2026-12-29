/**
 * The class of the sound of media as the page sets it (spec of the video AI round, §13.4 and §17.6; Reference Manual 20,
 * pp. 413–415): the five categories in the order that DaVinci Resolve names them, a category set by hand (its labels kept, what
 * told it `manual`, which a later Audio Classification leaves as it is), and Clear Classification of the selected media
 * (`set_media_ai {sound: null}` of each, one step).
 */
import type { Media, Op, Project } from '../engine';
import type { SoundCategory, SoundClass } from '../videoAiModel';

/** The categories of sound, in the order that the manual names them (p. 413): Dialogue, Effect, Music, Silence and Uncategorized. */
export const SOUND_CATEGORIES: readonly SoundCategory[] = ['dialogue', 'effect', 'music', 'silence', 'uncategorized'];

/** What told a class that a person set by hand (`sound_class::MANUAL`). */
export const BY_HAND = 'manual';

/** Whether something is one of the categories of sound, as the project writes them. */
export function isSoundCategory(value: unknown): value is SoundCategory {
  return typeof value === 'string' && (SOUND_CATEGORIES as readonly string[]).includes(value);
}

/** Where a category stands among the categories, from 1; 0 for media of no class, which sorts first. */
export function soundRank(media: Media): number {
  const sound = media.ai?.sound;
  return sound === undefined ? 0 : SOUND_CATEGORIES.indexOf(sound.category) + 1;
}

/** Whether media has sound that can be given a class: a recording, or a picture with sound. */
export function hasSound(media: Media): boolean {
  return Boolean(media.facts.audio);
}

/** The class of a sound given a category by hand: the labels that it had kept (none written where it had none), told by `manual`. */
export function classByHand(sound: SoundClass | undefined, category: SoundCategory): SoundClass {
  const labels = sound?.labels ?? [];
  return labels.length === 0 ? { category, model: BY_HAND } : { category, labels: [...labels], model: BY_HAND };
}

/**
 * The operation that sets the category of the sound of media by hand (the pool's Audio Category, p. 413: "modify or change any
 * metadata … in case the computer had miscategorized it"); none for media of no sound, or of that category already.
 */
export function soundByHand(media: Media, category: SoundCategory): Op | null {
  if (!hasSound(media)) return null;
  const sound = media.ai?.sound;
  if (sound?.category === category) return null;
  return { op: 'set_media_ai', id: media.id, sound: classByHand(sound, category) };
}

/** The media of the project among those named whose sound has a class, in the order of the project, each once. */
export function classifiedOf(project: Project, ids: readonly string[]): Media[] {
  const named = new Set(ids);
  return project.media.filter(each => named.has(each.id) && each.ai?.sound !== undefined);
}

/** Clear Classification of the media named: `set_media_ai {sound: null}` of each that has a class, in the order of the project. */
export function clearOps(project: Project, ids: readonly string[]): Op[] {
  return classifiedOf(project, ids).map((media): Op => ({ op: 'set_media_ai', id: media.id, sound: null }));
}
