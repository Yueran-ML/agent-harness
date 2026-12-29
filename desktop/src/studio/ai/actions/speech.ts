/**
 * The speech actions of the AI Tools menus (spec of 2026-11-28 §17.1, §17.5, §17.6): Transcribe, Transcribe Missing Clips, Clear
 * Transcription, Speaker Detection, Open Transcription, Create Subtitles from Audio, Import Subtitles, Create New Timeline Using
 * IntelliScript, Remove Silence and AI Checkerboard to New Tracks. Each asks its jobs through `ctx.jobs` (§7.2) or opens its window
 * through `ctx.openWindow`; what it cannot work on it says through `ctx.onProblem`, in the words of `messages/subtitles.ts`.
 *
 * Beside them, what the dialogs of speech share: which media have sound and which a transcript of the file as it is now, the clips
 * of sound among those chosen, the Subtitles and Transcription settings of the project with their defaults (§3.8), the languages
 * that the models transcribe, the models that a feature needs (§17.2), the fields of each job, and a hook that follows the one
 * job that a dialog asked, by its id, among the jobs of the project that `ctx.jobs` holds (§7.1, §17.1).
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { storedLanguage, useWords, wordsFor } from '../../../app/locale';
import type { Messages } from '../../../messages/en';
import type { SubtitlesSentence } from '../../../messages/subtitles';
import { sourceMediaIds } from '../../timeline/NestedSound';
import { callEngine, type Clip, type ClipTrack, type Media, type Project, type Timeline } from '../../engine';
import { refusalText } from '../../inspector/refusal';
import type { AiModels } from '../../photoEngine';
import type { Marks } from '../../timeline/snap';
import type { VideoJobAsk } from '../../videoAiEngine';
import type { TranscriptRef } from '../../videoAiModel';
import type { AiContext } from '../context';
import type { VideoJob } from '../useVideoJobs';

// --- Media, clips and timelines.

/** Whether media holds sound. */
export function hasSound(media: Media): boolean {
  return media.facts.audio !== undefined && media.facts.audio !== null;
}

/** Whether media has a transcript, of its file as it is now or of another one. */
export function hasTranscript(media: Media): boolean {
  const transcript = media.ai?.transcript;
  return transcript !== undefined && transcript !== null;
}

/** The transcript of media where it is of its file as it is now (§3.2 `of`), else null: one of another file is stale. */
export function currentTranscript(media: Media): TranscriptRef | null {
  const transcript = media.ai?.transcript;
  if (transcript === undefined || transcript === null) return null;
  return transcript.of === media.identity.digest ? transcript : null;
}

/** The media of `ids` that the project holds, in the order given, each once. */
export function mediaOf(project: Project | null, ids: readonly string[]): Media[] {
  if (project === null) return [];
  const byId = new Map(project.media.map(each => [each.id, each]));
  const found: Media[] = [];
  for (const id of new Set(ids)) {
    const media = byId.get(id);
    if (media !== undefined) found.push(media);
  }
  return found;
}

/** The media of `ids` that hold sound, in the order given. */
export function soundMedia(project: Project | null, ids: readonly string[]): Media[] {
  return mediaOf(project, ids).filter(hasSound);
}

/** The media of `ids` that have a transcript of their file as it is now. */
export function transcribedMedia(project: Project | null, ids: readonly string[]): Media[] {
  return mediaOf(project, ids).filter(each => currentTranscript(each) !== null);
}

/** The timeline of `id`, or null where the project has none of it. */
export function timelineOf(project: Project | null, id: string | undefined): Timeline | null {
  if (project === null || id === undefined) return null;
  return project.timelines.find(each => each.id === id) ?? null;
}

/** The audio tracks of a timeline. */
function audioTracks(timeline: Timeline): ClipTrack[] {
  return timeline.tracks.filter((track): track is ClipTrack => track.kind === 'audio');
}

/** The audio track of a timeline of `id`, or null where it has no audio track of that id. */
export function audioTrackOf(timeline: Timeline | null, id: string | undefined): ClipTrack | null {
  if (timeline === null || id === undefined) return null;
  return audioTracks(timeline).find(track => track.id === id) ?? null;
}

/** Whether a clip shows any frame of a range of the timeline (all of it where there is no range). */
function clipIn(clip: Clip, range: InOutRange | null): boolean {
  return range === null || (clip.start < range.to && clip.start + clip.length > range.from);
}

/**
 * The media of the clips that a timeline plays the sound of: those on its audio tracks that are turned on, as the words of a
 * timeline are read (§12.4), within a range of it where one is given, each media once, in the order of the tracks and then of
 * the clips.
 */
export function mediaOfTimeline(project: Project | null, timeline: Timeline, range: InOutRange | null = null): Media[] {
  const ids = audioTracks(timeline).filter(track => track.enabled)
    .flatMap(track => track.clips.filter(clip => clipIn(clip, range)).flatMap(clip => sourceMediaIds(project, clip, timeline.rate, range)));
  return soundMedia(project, ids);
}

/**
 * The media of the clips of sound of a timeline (within a range of it where one is given) that have no transcript of their file
 * as it is now: "Transcription Pending".
 */
export function missingTranscripts(project: Project | null, timeline: Timeline, range: InOutRange | null = null): Media[] {
  return mediaOfTimeline(project, timeline, range).filter(each => currentTranscript(each) === null);
}

/**
 * The clips of sound among those chosen: each chosen on an audio track that is not locked, and, of a clip of picture chosen, the
 * clips of sound linked to it, as a selection of the Edit page holds both or the picture alone. In the order of the tracks, once each.
 */
export function soundClips(timeline: Timeline | null, chosen: readonly string[]): Clip[] {
  if (timeline === null) return [];
  const wanted = new Set(chosen);
  const links = new Set(timeline.tracks.flatMap(track => (track.kind === 'subtitle' ? [] : track.clips))
    .filter(clip => wanted.has(clip.id) && clip.link !== null).map(clip => clip.link));
  return audioTracks(timeline).filter(track => !track.locked)
    .flatMap(track => track.clips.filter(clip => (clip.source.kind === 'media' || clip.source.kind === 'nested') && (wanted.has(clip.id) || (clip.link !== null && links.has(clip.link)))));
}

/** The audio track that holds every one of `clips`, where one does; else null. */
export function trackOfClips(timeline: Timeline | null, clips: readonly Clip[]): ClipTrack | null {
  if (timeline === null || clips.length === 0) return null;
  const ids = new Set(clips.map(clip => clip.id));
  const holding = audioTracks(timeline).filter(track => track.clips.some(clip => ids.has(clip.id)));
  return holding.length === 1 ? holding[0] : null;
}

/** The media of some clips, in the order of the clips, each once. */
export function mediaOfClips(project: Project | null, clips: readonly Clip[]): Media[] {
  return mediaOf(project, clips.flatMap(clip => sourceMediaIds(project, clip)));
}

/** A range of frames of a timeline: `from` is in it, `to` is the frame after it. */
export interface InOutRange { from: number; to: number }

/** The range between the In and Out points of a timeline (`out` is the frame after the Out frame), or null where it has none. */
export function rangeOf(marks: Marks | null | undefined): InOutRange | null {
  if (marks === null || marks === undefined || marks.in === null || marks.out === null || !(marks.out > marks.in)) return null;
  return { from: marks.in, to: marks.out };
}

/** The range that a window was opened with (its `from` and `to`), where it is one. */
export function givenRange(from: number | undefined, to: number | undefined): InOutRange | null {
  if (from === undefined || to === undefined || !Number.isFinite(from) || !Number.isFinite(to) || !(to > from)) return null;
  return { from, to };
}

// --- The Subtitles and Transcription settings of the project (§3.8).

/** The settings of Project Settings > Subtitles and Transcription, every one of them given. */
export interface SubtitleSetup {
  /** Max Characters per Line, 1 to 200. */
  max_line: number;
  /** Minimum Caption Duration in milliseconds, 0 to 60000. */
  min_duration_ms: number;
  /** Maximum Characters per Second, 1 to 100. */
  max_per_second: number;
  /** Lines: one or two. */
  lines: 1 | 2;
  /** Gap Between Subtitles in frames, 0 to 100. */
  gap_frames: number;
  /** Transcription Language: a short BCP 47 tag, or empty for Auto. */
  language: string;
}

/** The settings of a project that sets none: those of Resolve (p. 161). */
export const SUBTITLE_DEFAULTS: Readonly<SubtitleSetup> = {
  max_line: 60, min_duration_ms: 3000, max_per_second: 30, lines: 1, gap_frames: 0, language: '',
};

/** The bounds of each number of the settings, as the engine checks them (`subtitle_settings`). */
export const SUBTITLE_BOUNDS: Readonly<Record<'max_line' | 'min_duration_ms' | 'max_per_second' | 'gap_frames', readonly [number, number]>> = {
  max_line: [1, 200], min_duration_ms: [0, 60_000], max_per_second: [1, 100], gap_frames: [0, 100],
};

/**
 * The number typed in a field, where it is one within its bounds (a whole one where `whole`), a comma taken for the point; else
 * null, and null for nothing typed.
 */
export function typedNumber(text: string, [least, most]: readonly [number, number], whole = true): number | null {
  const trimmed = text.trim().replace(',', '.');
  if (trimmed === '') return null;
  const value = Number(trimmed);
  if (!Number.isFinite(value) || value < least || value > most || (whole && !Number.isInteger(value))) return null;
  return value;
}

/** The settings of the project as they are read, the defaults filled in where it sets none. */
export function subtitleSetupOf(project: Project | null): SubtitleSetup {
  const set = project?.ai?.subtitles;
  if (set === undefined || set === null) return { ...SUBTITLE_DEFAULTS };
  return {
    max_line: set.max_line ?? SUBTITLE_DEFAULTS.max_line,
    min_duration_ms: set.min_duration_ms ?? SUBTITLE_DEFAULTS.min_duration_ms,
    max_per_second: set.max_per_second ?? SUBTITLE_DEFAULTS.max_per_second,
    lines: set.lines === 2 ? 2 : 1,
    gap_frames: set.gap_frames ?? SUBTITLE_DEFAULTS.gap_frames,
    language: set.language ?? '',
  };
}

/** The settings as `set_project_ai` sends them, as the engine writes them: the language left out where it is Auto. */
export function writtenSubtitleSetup(setup: SubtitleSetup): Record<string, number | string> {
  const { language, ...numbers } = setup;
  return language === '' ? { ...numbers } : { ...numbers, language };
}

/** Whether two settings are the same. */
export function sameSubtitleSetup(a: SubtitleSetup, b: SubtitleSetup): boolean {
  return a.max_line === b.max_line && a.min_duration_ms === b.min_duration_ms && a.max_per_second === b.max_per_second
    && a.lines === b.lines && a.gap_frames === b.gap_frames && a.language === b.language;
}

// --- Languages.

/**
 * The languages that the models of transcription take (§12.1), as short tags of BCP 47: the eleven of the aligner of Qwen3 first
 * (`qwen3_aligner::LANGUAGES`), then those that Whisper takes of the lists of the manual (pp. 856, 1092).
 */
export const TRANSCRIPTION_LANGUAGES: readonly string[] = [
  'zh', 'en', 'yue', 'fr', 'de', 'it', 'ja', 'ko', 'pt', 'ru', 'es',
  'af', 'ar', 'hy', 'az', 'be', 'bs', 'bg', 'ca', 'hr', 'cs', 'da', 'nl', 'et', 'fi', 'gl', 'el', 'he', 'hi', 'hu', 'is', 'id', 'kn',
  'kk', 'lv', 'lt', 'mk', 'ms', 'mr', 'mi', 'ne', 'no', 'fa', 'pl', 'ro', 'sr', 'sk', 'sl', 'sw', 'sv', 'tl', 'ta', 'th', 'tr', 'uk',
  'ur', 'vi', 'cy',
];

/** The languages offered beside a value: the list, and the value too where it is another (set by the agent, say). */
export function languagesWith(value: string): string[] {
  return value === '' || TRANSCRIPTION_LANGUAGES.includes(value) ? [...TRANSCRIPTION_LANGUAGES] : [value, ...TRANSCRIPTION_LANGUAGES];
}

/** The locale of the page, as the shell sets it on the document (`timeline/SubtitleTrack.tsx` reads it so too). */
export function pageLocale(): string {
  return document.documentElement.lang || 'en';
}

/** The names of languages in a locale, or null where the system has none for it. */
function displayNames(locale: string): Intl.DisplayNames | null {
  try {
    return new Intl.DisplayNames([locale], { type: 'language' });
  } catch {
    return null;
  }
}

/** What names languages in the language of the page: a language by its name, or by its tag where the system has no name for it. */
export function languageNames(locale: string): (tag: string) => string {
  const names = displayNames(locale);
  return (tag) => {
    try {
      return names?.of(tag) ?? tag;
    } catch {
      return tag;
    }
  };
}

// --- The models that a feature needs (§17.2).

/** What a feature needs of the models: any one of these lists, each installed whole. */
export type ModelNeed = readonly (readonly string[])[];
/** Speech to text: Qwen3-ASR with its aligner, or Whisper turbo (§12.1, D11). */
export const NEEDS_ASR: ModelNeed = [['qwen3_asr_06b', 'qwen3_aligner_06b'], ['whisper_large_v3_turbo']];
/** Where speech is: Silero VAD. */
export const NEEDS_VAD: ModelNeed = [['silero_vad']];
/** Who speaks: CAM++ (§12.2). */
export const NEEDS_SPEAKERS: ModelNeed = [['campplus_zh_en']];

/** The states of a model that is in place and can be run. */
const PRESENT: ReadonlySet<string> = new Set(['installed', 'imported']);

/** Whether the model of `id` is installed, by what `ai.models` answered. */
export function modelInstalled(listed: AiModels, id: string): boolean {
  const entry = listed.models.find(each => each.id === id);
  return entry !== undefined && PRESENT.has(entry.state);
}

/** The needs that the models installed do not meet; none where nothing is known of them yet. */
export function unmetNeeds(listed: AiModels | null, needs: readonly ModelNeed[]): ModelNeed[] {
  if (listed === null) return [];
  return needs.filter(need => !need.some(option => option.every(id => modelInstalled(listed, id))));
}

/** The titles of the models of a need, option by option, as the registry names them (the id where it does not know the model). */
export function needTitles(listed: AiModels | null, need: ModelNeed): string[][] {
  return need.map(option => option.map(id => listed?.models.find(each => each.id === id)?.title ?? id));
}

/**
 * What `ai.models` answers, asked once while a window is open (§17.2), and again each time the engine says that what is installed
 * changed (`ai.changed`: a model downloaded or imported in the AI models panel); null before it answers or where it was refused.
 */
export function useModels(ctx: AiContext): AiModels | null {
  const [listed, setListed] = useState<AiModels | null>(null);
  const [changes, setChanges] = useState(0);
  useEffect(() => {
    const refresh = () => setChanges(count => count + 1);
    window.addEventListener('studio-models-updated', refresh);
    return () => window.removeEventListener('studio-models-updated', refresh);
  }, []);
  const { bridge, session } = ctx;
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind === 'notification' && event.session === session && event.method === 'ai.changed') setChanges(count => count + 1);
  }), [bridge, session]);
  useEffect(() => {
    let live = true;
    callEngine(bridge, 'ai.models', {}, { expectedSession: session })
      .then((answer) => { if (live) setListed(answer); }, () => { if (live) setListed(null); });
    return () => { live = false; };
  }, [bridge, session, changes]);
  return listed;
}

// --- The jobs of speech (§7.2).

/** The fields of Create Subtitles from Audio as its dialog sets them. */
export interface SubtitlesChoice {
  /** A short tag, or empty for what the project sets (Auto where it sets none). */
  language: string;
  maxLine: number;
  lines: 1 | 2;
  gapFrames: number;
  /** The In to Out range of the timeline, or null for all of it. */
  range: InOutRange | null;
}

/** The job `subtitles` of a timeline (§12.5): into the highest subtitle track, or a new one. */
export function subtitlesJob(timeline: string, choice: SubtitlesChoice): VideoJobAsk {
  return {
    kind: 'subtitles', timeline, max_line: choice.maxLine, lines: choice.lines, gap_frames: choice.gapFrames,
    ...(choice.language === '' ? {} : { language: choice.language }),
    ...(choice.range === null ? {} : { from: choice.range.from, to: choice.range.to }),
  };
}

/** The job `intelliscript` of media and the text of a script (§12.6), named where a name is given. */
export function intelliScriptJob(media: readonly string[], script: string, name: string): VideoJobAsk {
  const named = name.trim();
  return { kind: 'intelliscript', media: [...media], script, ...(named === '' ? {} : { name: named }) };
}

/** How Remove Silence finds silence: by the level of the sound, or where no one speaks. */
export type SilenceBy = 'level' | 'speech';

/** The fields of Remove Silence as its dialog sets them (§7.2 `remove_silence`, pp. 3791–3792). */
export interface SilenceChoice {
  by: SilenceBy;
  /** Threshold: the level below which sound is silence, in dB (by level only). */
  thresholdDb: number;
  /** Pre Head: what is kept of a silence before the sound that follows it, in milliseconds. */
  preHeadMs: number;
  /** Post Tail: what is kept of a silence after the sound before it, in milliseconds. */
  postTailMs: number;
  /** Minimum to Strip: the shortest silence that is taken out, in milliseconds. */
  minimumMs: number;
  /** Fade Head and Tail: each piece left fades in over Pre Head and out over Post Tail. */
  fades: boolean;
  /** Ripple: the gaps are closed (off, as the manual's Remove Silence leaves them). */
  ripple: boolean;
}

/** What the dialog of Remove Silence starts from: the defaults of the job (§7.2). */
export const SILENCE_DEFAULTS: Readonly<SilenceChoice> = {
  by: 'level', thresholdDb: -40, preHeadMs: 100, postTailMs: 100, minimumMs: 500, fades: true, ripple: false,
};

/** The bounds of the numbers of Remove Silence that its dialog takes (the spec gives the defaults alone: these are the dialog's). */
export const SILENCE_BOUNDS: Readonly<Record<'thresholdDb' | 'preHeadMs' | 'postTailMs' | 'minimumMs', readonly [number, number]>> = {
  thresholdDb: [-96, 0], preHeadMs: [0, 10_000], postTailMs: [0, 10_000], minimumMs: [10, 60_000],
};

/** The job `remove_silence` of clips of a timeline (§12.7): the threshold is sent where silence is found by the level. */
export function removeSilenceJob(timeline: string, clips: readonly string[], choice: SilenceChoice): VideoJobAsk {
  return {
    kind: 'remove_silence', timeline, clips: [...clips], by: choice.by,
    ...(choice.by === 'level' ? { threshold_db: choice.thresholdDb } : {}),
    pre_head_ms: choice.preHeadMs, post_tail_ms: choice.postTailMs, minimum_ms: choice.minimumMs, fades: choice.fades,
    ripple: choice.ripple,
  };
}

/** What AI Checkerboard to New Tracks works on: clips, or a range of a track. */
export type CheckerboardTarget = { clips: readonly string[] } | { track: string; range: InOutRange };

/** The job `checkerboard` of a timeline (§12.7). */
export function checkerboardJob(timeline: string, target: CheckerboardTarget): VideoJobAsk {
  const speaker_label = wordsNow().label.studio.transcript.Speaker;
  if ('clips' in target) return { kind: 'checkerboard', timeline, speaker_label, clips: [...target.clips] };
  return { kind: 'checkerboard', timeline, speaker_label, track: target.track, from: target.range.from, to: target.range.to };
}

/** The one job that a dialog asked (see {@link useSpeechJob}). */
export interface SpeechJob {
  /** Its id, once the engine named it; null before, and where it was refused. */
  id: string | null;
  /**
   * How it stands, as the jobs of the project told it last (`ctx.jobs`); null before they know of it, while it is taken to be
   * queued. Once it has ended it stays as it ended, after the jobs of the project have let it go.
   */
  job: VideoJob | null;
  /** Asked, and not answered yet. */
  asking: boolean;
  /** Asked and not ended. */
  running: boolean;
  /** Ask for it through `ctx.jobs`, which shows it in the job bar too: its id, or null where it was refused (and said so). */
  ask: (job: VideoJobAsk) => Promise<string | null>;
  /** Stop it (`video.job.cancel` through `ctx.jobs`): it ends as cancelled. */
  cancel: () => void;
}

/**
 * The job that a dialog of speech asks, and how it goes and ends, read among the jobs of the project that `ctx.jobs` follows from
 * the notifications told to every connection (§7.1, §17.1): a job that ends before the engine's answer names it is found there as
 * it ended. `onEnded` is told once of how the job asked last ended.
 */
export function useSpeechJob(ctx: AiContext, onEnded?: (job: VideoJob) => void): SpeechJob {
  const words = useWords();
  const [id, setId] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const kept = useRef<VideoJob | null>(null);
  const ended = useRef<string | null>(null);
  const now = useRef({ ctx, onEnded, words });
  now.current = { ctx, onEnded, words };
  const listed = id === null ? null : ctx.jobs.jobs.find(each => each.job === id) ?? null;
  const job = listed ?? (kept.current !== null && kept.current.job === id ? kept.current : null);

  // What the jobs of the project told last of it is kept: they let a job that ended go after a few seconds.
  useEffect(() => {
    if (listed !== null) kept.current = listed;
  }, [listed]);

  // The jobs of another session are not this window's.
  const { session } = ctx;
  useEffect(() => {
    kept.current = null;
    ended.current = null;
    setId(null);
    setAsking(false);
  }, [session]);

  useEffect(() => {
    if (job === null || job.outcome === null || ended.current === job.job) return;
    ended.current = job.job;
    now.current.onEnded?.(job);
  }, [job]);

  const ask = useCallback(async (wanted: VideoJobAsk): Promise<string | null> => {
    const at = now.current;
    kept.current = null;
    setId(null);
    setAsking(true);
    let named: string | null = null;
    try {
      named = await at.ctx.jobs.ask(wanted);
    } catch (failure) {
      at.ctx.onProblem(refusalText(failure, at.words.hint.studio));
    }
    setAsking(false);
    // An answer of the engine of a session that is no longer open names no job of this one.
    if (now.current.ctx.session !== at.ctx.session) return null;
    setId(named);
    return named;
  }, []);

  const cancel = useCallback(() => {
    if (id !== null) now.current.ctx.jobs.cancel(id);
  }, [id]);

  const running = asking || (id !== null && (job === null || job.outcome === null));
  return { id, job, asking, running, ask, cancel };
}

// --- The actions of the menus (§17.1).

/** The words of the catalogue in use, for an action, which is no part of the page: as the page has them (`app/App.tsx`). */
function wordsNow(): Messages {
  return wordsFor(storedLanguage());
}

/** Say a sentence of the speech pages through the context. */
function tell(ctx: AiContext, sentence: SubtitlesSentence): void {
  ctx.onProblem(wordsNow().hint.studio.subtitles[sentence]);
}

/** Ask a job through the context, where a refusal that it does not say itself is said. */
function askJob(ctx: AiContext, job: VideoJobAsk): void {
  void Promise.resolve(ctx.jobs.ask(job)).catch((error: unknown) => ctx.onProblem(refusalText(error, wordsNow().hint.studio)));
}

/**
 * Transcribe (AI Tools > Audio Transcription > Transcribe, and the Transcribe Audio button of the media pool, pp. 848–850): a job
 * `transcribe` of each media chosen that holds sound and has no transcript of its file as it is now, in the language of the
 * project and with its Speaker Detection (the job's defaults). Media transcribed already is not transcribed again (Clear
 * Transcription first does that): where every media chosen is, the Transcription window opens on it, as Transcribe Audio opens
 * it on clips that have been transcribed (p. 850).
 */
export function transcribe(ctx: AiContext, media: string[]): void {
  const found = soundMedia(ctx.project, media);
  if (found.length === 0) { tell(ctx, 'None of the selected media has sound to transcribe.'); return; }
  const missing = found.filter(each => currentTranscript(each) === null);
  if (missing.length === 0) { openTranscript(ctx, { media: found.map(each => each.id) }); return; }
  for (const each of missing) askJob(ctx, { kind: 'transcribe', media: each.id });
}

/** Transcribe Missing Clips in Timeline (p. 850): a job `transcribe` of the media of each clip of sound that has none. */
export function transcribeMissing(ctx: AiContext, timeline: string): void {
  const shown = timelineOf(ctx.project, timeline);
  if (shown === null) { tell(ctx, 'This timeline is not in the project.'); return; }
  const missing = missingTranscripts(ctx.project, shown);
  if (missing.length === 0) { tell(ctx, 'Every clip of this timeline is transcribed already.'); return; }
  for (const each of missing) askJob(ctx, { kind: 'transcribe', media: each.id });
}

/**
 * Clear Transcription (p. 849): the transcript of each media chosen taken away, as one transaction that one undo takes back.
 * Media that has none is left out, as the engine refuses a change that changes nothing.
 */
export function clearTranscription(ctx: AiContext, media: string[]): void {
  const found = mediaOf(ctx.project, media).filter(hasTranscript);
  if (found.length === 0) { tell(ctx, 'None of the selected media has a transcription.'); return; }
  const ops = found.map(each => ({ op: 'set_media_ai', id: each.id, transcript: null }));
  callEngine(ctx.bridge, 'transaction.apply', { ops }, { expectedSession: ctx.session })
    .catch((error: unknown) => ctx.onProblem(refusalText(error, wordsNow().hint.studio)));
}

/** Speaker Detection of media (p. 853): one job `speakers` of the selected media that are transcribed (§12.2). */
export function detectSpeakers(ctx: AiContext, media: string[]): void {
  const found = transcribedMedia(ctx.project, media);
  if (found.length === 0) { tell(ctx, 'Transcribe the media first: speakers are found in its transcription.'); return; }
  if (found.some(item => item.ai?.transcript?.speakers)
      && !window.confirm(wordsNow().label.studio.videoAi['Replace existing speaker assignments on the selected media?'])) return;
  askJob(ctx, { kind: 'speakers', media: found.map(each => each.id) });
}

/** Open Transcription: the Transcription window of media or of a timeline (§17.6, V3-01's window). */
export function openTranscript(ctx: AiContext, subject: { media: string[] } | { timeline: string }): void {
  ctx.openWindow('transcript', { subject });
}

/**
 * Create Subtitles from Audio (Timeline > AI Tools, pp. 1090–1092): its dialog, given the In and Out points of the timeline where
 * the page has them (they exist only on the page), for its In to Out only.
 */
export function createSubtitles(ctx: AiContext, timeline: string, marks?: Marks | null): void {
  const range = rangeOf(marks);
  ctx.openWindow('subtitles', { timeline, ...(range === null ? {} : { from: range.from, to: range.to }) });
}

/** Import Subtitles: its dialog, which asks for an SRT or WebVTT file through the bridge and imports it into the timeline. */
export function importSubtitles(ctx: AiContext, timeline: string): void {
  ctx.openWindow('import_subtitles', { timeline });
}

/** Create New Timeline Using IntelliScript (pp. 856–857): its dialog, of the selected media that hold sound. */
export function intelliScript(ctx: AiContext, media: string[]): void {
  const found = soundMedia(ctx.project, media);
  if (found.length === 0) { tell(ctx, 'Choose media with sound in the media pool.'); return; }
  ctx.openWindow('intelliscript', { media: found.map(each => each.id) });
}

/** Remove Silence (IntelliCut, pp. 3791–3792): its dialog, on the clips of sound among those chosen. */
export function removeSilence(ctx: AiContext, timeline: string, clips: string[]): void {
  const found = soundClips(timelineOf(ctx.project, timeline), clips);
  if (found.length === 0) { tell(ctx, 'Choose one or more clips of sound on the timeline.'); return; }
  ctx.openWindow('remove_silence', { timeline, clips: found.map(clip => clip.id) });
}

/**
 * AI Checkerboard to New Tracks (pp. 3792–3793): its dialog, on the clips of sound among those chosen, or on the In to Out range of
 * their track where the page gives the In and Out points of the timeline.
 */
export function checkerboard(ctx: AiContext, timeline: string, clips: string[], marks?: Marks | null): void {
  const found = soundClips(timelineOf(ctx.project, timeline), clips);
  if (found.length === 0) { tell(ctx, 'Choose one or more clips of sound on the timeline.'); return; }
  const range = rangeOf(marks);
  ctx.openWindow('checkerboard', {
    timeline, clips: found.map(clip => clip.id), ...(range === null ? {} : { from: range.from, to: range.to }),
  });
}
