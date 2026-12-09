/**
 * The actions of sound of the AI tools (spec of the video AI round, §15.5, §15.6, §17.1, §17.5, §17.6): the AI Audio Assistant
 * (Timeline > AI Tools, Reference Manual 20, p. 3889), the Dialogue Matcher (pp. 982–983, 3806) and the Voiceover of Breeze TTS 2,
 * each of which opens its dialog through the context (`ctx.openWindow`), and the Track Category of a track of sound (p. 3890), which the items
 * of its header's menu set as one step (`set_track_ai {category}`, `null` taking it away). What an action cannot work on it says
 * through `ctx.onProblem`, in the words of `messages/soundAi.ts`; the menus that call them are `ai/menus.ts`.
 */
import { storedLanguage, wordsFor } from '../../../app/locale';
import type { SoundAiSentence } from '../../../messages/soundAi';
import type { ClipTrack, Timeline } from '../../engine';
import { clipLocations } from '../../timeline/selection';
import type { TrackCategory } from '../../videoAiModel';
import { applyAi, type AiContext } from '../context';

/** Say a sentence of the sound pages through the context, in the words of the catalogue in use: an action is no part of the page. */
function tell(ctx: AiContext, sentence: SoundAiSentence): void {
  ctx.onProblem(wordsFor(storedLanguage()).hint.studio.soundAi[sentence]);
}

/** A timeline of the project, by its id. */
function timelineOf(ctx: AiContext, id: string): Timeline | undefined {
  return ctx.project.timelines.find(each => each.id === id);
}

/** The tracks of sound of a timeline. */
function soundTracks(timeline: Timeline): ClipTrack[] {
  return timeline.tracks.filter((track): track is ClipTrack => track.kind === 'audio');
}

/** Whether a timeline has a clip of sound to work on: a clip on one of its tracks of sound. */
function hasSound(timeline: Timeline | undefined): timeline is Timeline {
  return timeline !== undefined && soundTracks(timeline).some(track => track.clips.length > 0);
}

/**
 * AI Audio Assistant (Timeline > AI Tools > Audio Assistant, p. 3889): its dialog, on a timeline, where the Delivery Standard is chosen
 * and Auto Mix asks the job `audio_assistant` (spec §15.6). A timeline with no clip of sound has nothing to mix, and says so.
 */
export function audioAssistant(ctx: AiContext, timeline: string): void {
  if (!hasSound(timelineOf(ctx, timeline))) {
    tell(ctx, 'This timeline has no sound to mix.');
    return;
  }
  ctx.openWindow('audio_assistant', { timeline });
}

/**
 * Dialogue Matcher (AI Tools > Dialogue Matcher, pp. 982–983, 3806): its dialog, on a timeline and the clips of sound chosen on it (in
 * the order chosen, each once), where a dialogue profile is captured from a clip and applied to others (spec §15.5). A timeline with
 * no clip of sound says so.
 */
export function dialogueMatcher(ctx: AiContext, timeline: string, clips: string[]): void {
  const shown = timelineOf(ctx, timeline);
  if (!hasSound(shown)) {
    tell(ctx, 'This timeline has no clips of sound.');
    return;
  }
  const locations = clipLocations(shown);
  const chosen = [...new Set(clips)].filter(id => locations.get(id)?.track.kind === 'audio');
  ctx.openWindow('dialogue_matcher', { timeline, clips: chosen });
}

/**
 * Voiceover (AI Tools > Voiceover… of the Fairlight page): its dialog, on a timeline and the track of sound that a take is placed on
 * by default (none: a new track), where a text is spoken by Breeze TTS 2. A timeline without sound has a place for it all the same.
 */
export function voiceover(ctx: AiContext, timeline: string, track: string | null = null): void {
  ctx.openWindow('voiceover', { timeline, ...(track === null ? {} : { track }) });
}

/**
 * Track Category (the menu of the header of a track of sound, p. 3890): the category of the track set by hand, which the AI Audio
 * Assistant reads before the classes of its clips (spec §15.6), or taken away (`null`), as one step. Nothing is sent where the track
 * is so already (the engine would refuse a change of nothing as `empty`); a track that is not of sound has none, and says so.
 */
export function setTrackCategory(ctx: AiContext, timeline: string, track: string, category: TrackCategory | null): void {
  const shown = timelineOf(ctx, timeline);
  const found = shown === undefined ? undefined : soundTracks(shown).find(each => each.id === track);
  if (found === undefined) {
    tell(ctx, 'Only a track of sound has a Track Category.');
    return;
  }
  if ((found.category ?? null) === category) return;
  void applyAi(ctx, [{ op: 'set_track_ai', timeline, track, category }]);
}
