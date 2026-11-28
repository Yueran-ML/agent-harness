/**
 * The actions of speech of the AI tools (spec of the video AI round, §17.1 and §17.6): what the items of the menus of AI Tools and the
 * buttons of the pages do for transcription, speakers, the Transcription window, subtitles, IntelliScript, Remove Silence and AI
 * Checkerboard to New Tracks. The frame made them with these signatures (V1-12): each asks the job or opens the window that it
 * names, with no more; V3-02 rewrites this file whole, keeping the signatures, which the menus call. Create Subtitles from Audio and
 * the Checkerboard take the page's In and Out points too where it has them (`marks`), for their In to Out only.
 */
import type { Media } from '../../engine';
import type { Marks } from '../../timeline/snap';
import { applyAi, type AiContext } from '../context';

/** Whether media has a transcript. */
const transcribed = (media: Media) => media.ai?.transcript !== undefined;

/** The In and Out points of a timeline as the frames from In to the one after Out (`from`, `to`), none where it has no such range. */
function rangeOf(marks: Marks | null | undefined): { from: number; to: number } | Record<string, never> {
  return marks === null || marks === undefined || marks.in === null || marks.out === null || !(marks.out > marks.in) ? {} : { from: marks.in, to: marks.out };
}

/** Transcribe: a job of transcription of each media of `media` that the project has. */
export function transcribe(ctx: AiContext, media: string[]): void {
  for (const id of media) {
    if (ctx.project.media.some(each => each.id === id)) void ctx.jobs.ask({ kind: 'transcribe', media: id });
  }
}

/** Transcribe Missing Clips: a job of transcription of each media of sound that the clips of a timeline are cut from, which has none. */
export function transcribeMissing(ctx: AiContext, timeline: string): void {
  const shown = ctx.project.timelines.find(each => each.id === timeline);
  if (shown === undefined) return;
  const used = new Set<string>();
  for (const track of shown.tracks) {
    if (track.kind === 'subtitle') continue;
    for (const clip of track.clips) if (clip.source.kind === 'media') used.add(clip.source.media);
  }
  transcribe(ctx, ctx.project.media.filter(each => used.has(each.id) && Boolean(each.facts.audio) && !transcribed(each)).map(each => each.id));
}

/** Clear Transcription: the transcript of each media of `media` that has one taken away, as one step. */
export function clearTranscription(ctx: AiContext, media: string[]): void {
  const chosen = new Set(media);
  void applyAi(ctx, ctx.project.media.filter(each => chosen.has(each.id) && transcribed(each)).map(each => ({ op: 'set_media_ai' as const, id: each.id, transcript: null })));
}

/** Speaker Detection: the speakers of the transcripts of `media` found and given (the job `speakers`). */
export function detectSpeakers(ctx: AiContext, media: string[]): void {
  if (media.length > 0) void ctx.jobs.ask({ kind: 'speakers', media: [...media] });
}

/** Open Transcription: the Transcription window, on media (its Clips panel) or on a timeline. */
export function openTranscript(ctx: AiContext, subject: { media: string[] } | { timeline: string }): void {
  ctx.openWindow('transcript', { subject });
}

/** Create Subtitles from Audio: its dialog, on a timeline, and on its In to Out where the page gives its In and Out points. */
export function createSubtitles(ctx: AiContext, timeline: string, marks?: Marks | null): void {
  ctx.openWindow('subtitles', { timeline, ...rangeOf(marks) });
}

/** Import Subtitles: its dialog, on a timeline. */
export function importSubtitles(ctx: AiContext, timeline: string): void {
  ctx.openWindow('import_subtitles', { timeline });
}

/** Create New Timeline Using IntelliScript: its dialog, on the media chosen. */
export function intelliScript(ctx: AiContext, media: string[]): void {
  ctx.openWindow('intelliscript', { media: [...media] });
}

/** Remove Silence (IntelliCut): its dialog, on the clips chosen of a timeline. */
export function removeSilence(ctx: AiContext, timeline: string, clips: string[]): void {
  ctx.openWindow('remove_silence', { timeline, clips: [...clips] });
}

/** AI Checkerboard to New Tracks: its dialog, on the clips chosen of a timeline, and on its In to Out where the page gives them. */
export function checkerboard(ctx: AiContext, timeline: string, clips: string[], marks?: Marks | null): void {
  ctx.openWindow('checkerboard', { timeline, clips: [...clips], ...rangeOf(marks) });
}
