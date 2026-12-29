/**
 * The voice of Breeze TTS 2 as the page sees it: what `clavilux voice status` says of the install (read here field by field, as the
 * program is another process whose answers the page does not take on trust), the saved voices, how a job goes, and the words of a
 * transcript said in a part of a clip, which the Voiceover dialog fills the transcript of a recording with.
 *
 * The program owns Breeze; the page reaches it through the shell (`EngineBridge.voice`, `electron/voice.cjs`), which names a clip by
 * its media and a take by a word of its own, never a path.
 */
import type { Media, Time } from './engine';
import type { Word } from './videoAiModel';

/** Where Breeze runs: in WSL on Windows, on Linux itself, or nowhere (macOS has no CUDA). */
export type VoicePlatform = 'wsl' | 'linux' | 'unsupported';
/** A reason that Breeze cannot be installed or run now, by its code, with the program's own sentence. */
export interface VoiceProblem { code: string; message: string }
/** What `status` says: the platform, the distribution of WSL, the server, the install, the graphics card and the settings. */
export interface VoiceStatus {
  platform: VoicePlatform;
  reason?: string;
  /** The distributions of WSL, where there are several to choose from, and the one in use. */
  distros?: string[];
  distro?: string;
  /** The address of the server: the user's own where `external`, else that of the one that Clavilux starts. */
  url: string;
  external: boolean;
  installed: boolean;
  install?: { code: string; weights: string; finished: string };
  running: boolean;
  gpu?: { name: string; total_mib: number; free_mib: number };
  /** When the licence of the weights was accepted (ISO 8601); absent while it is not. */
  licence_accepted?: string;
  idle_minutes: number;
  port: number;
  problems: VoiceProblem[];
}
/** An error of the voice: the program's code (`licence`, `clone_unconfirmed`, `no_wsl`, …) or the shell's (`cancelled`, `timeout`, `running`, `program`). */
export interface VoiceError { code: string; message: string }
/** What a command of the voice answers: its result, or its error. */
export type VoiceAnswer<T = unknown> = { ok: true; result: T } | { ok: false; error: VoiceError };
/** The jobs of the voice, which say how far they have come as they run. */
export type VoiceJob = 'install' | 'start' | 'say';
/** The steps of an install, the start of the server, and the speaking of a text. */
export type VoiceStep = 'check' | 'uv' | 'code' | 'python' | 'packages' | 'weights' | 'launcher' | 'start' | 'say';
/** How far a job has come: bytes of a download (`done` of `total`), or the sentence spoken and the seconds of speech made so far. */
export interface VoiceProgress {
  step: VoiceStep;
  message?: string;
  done?: number;
  total?: number;
  sentence?: number;
  sentences?: number;
  seconds?: number;
}
/** What the shell tells of a job: how far it has come, or how it ended. */
export type VoiceEvent =
  | { job: VoiceJob; state: 'running'; progress: VoiceProgress }
  | { job: VoiceJob; state: 'done' | 'cancelled' }
  | { job: VoiceJob; state: 'failed'; error: VoiceError };
/** A job that runs, with how far it said last that it has come. */
export interface VoiceJobRunning { job: VoiceJob; progress: VoiceProgress | null }
/** A saved voice: made from a description (`design`), or cut from a recording (`recording`, a clone, confirmed at every use). */
export interface SavedVoice { name: string; kind: 'design' | 'recording'; instruction?: string; transcript?: string; seconds?: number }
/** The settings that the page changes; an empty `url` takes the user's own server away. */
export interface VoiceSettingsChange { distro?: string | null; url?: string; port?: number; idle_minutes?: number; licence_accepted?: boolean }
/** A part of a clip of the project that a voice is cloned from: its media, its seconds (both or neither), and what is said in it. */
export interface VoiceReference { media: string; start?: number; end?: number; transcript: string }
/** What a take is made of: the text, and a saved voice, a description or a recording; `confirmed_clone` only where the user ticked it now. */
export interface VoiceSayAsked { text: string; voice?: string; instruction?: string; reference?: VoiceReference; seed?: number; confirmed_clone?: boolean }
/** A voice to save: its name, and a description with its seed or a recording. */
export interface VoiceSaveAsked { name: string; replace?: boolean; instruction?: string; seed?: number; reference?: VoiceReference; confirmed_clone?: boolean }
/** A take that the shell wrote: the word that names it, the name of its file, and its seconds where the program said them. */
export interface VoiceTake { take: string; name: string; seconds: number | null }
/** A take placed at a frame of a timeline, on a audio track or on a new one (`track: null`, named `name`). */
export interface VoicePlaceAsked { take: string; timeline: string; track: string | null; at: number; revision?: number; name?: string }

/** The address of the licence of the weights, as the Settings show it (the shell opens it itself). */
export const VOICE_LICENCE_URL = 'https://huggingface.co/BreezeBlue/Breeze-TTS-2/blob/main/LICENSE';
/** The bytes of the weights that an install downloads, as the program counts them. */
export const VOICE_WEIGHT_BYTES = 7.69e9;
/** The longest part of a recording that a voice is cloned from, in seconds. */
export const REFERENCE_SECONDS_MOST = 15;

const PLATFORMS: readonly VoicePlatform[] = ['wsl', 'linux', 'unsupported'];
const STEPS: readonly VoiceStep[] = ['check', 'uv', 'code', 'python', 'packages', 'weights', 'launcher', 'start', 'say'];
const JOBS: readonly VoiceJob[] = ['install', 'start', 'say'];

const isRecord = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === 'object' && !Array.isArray(value);
const text = (value: unknown): string | undefined => (typeof value === 'string' ? value : undefined);
const count = (value: unknown): number | undefined => (typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : undefined);

/** What `status` and `settings` answer, read field by field; null where it is no status. */
export function voiceStatusOf(value: unknown): VoiceStatus | null {
  if (!isRecord(value)) return null;
  const platform = PLATFORMS.find(each => each === value.platform);
  if (platform === undefined) return null;
  const named = value.distros;
  const distros = Array.isArray(named) ? named.filter((each): each is string => typeof each === 'string' && each !== '') : undefined;
  const installed = value.install;
  const install = isRecord(installed)
    ? { code: text(installed.code) ?? '', weights: text(installed.weights) ?? '', finished: text(installed.finished) ?? '' } : undefined;
  const card = value.gpu;
  const total = isRecord(card) ? count(card.total_mib) : undefined;
  const free = isRecord(card) ? count(card.free_mib) : undefined;
  const gpu = isRecord(card) && typeof card.name === 'string' && total !== undefined && free !== undefined
    ? { name: card.name, total_mib: total, free_mib: free } : undefined;
  const told = value.problems;
  const problems = (Array.isArray(told) ? told as unknown[] : []).filter(isRecord).flatMap((each): VoiceProblem[] => (
    typeof each.code === 'string' && each.code !== '' ? [{ code: each.code, message: text(each.message) ?? '' }] : []));
  const reason = text(value.reason);
  const distro = text(value.distro);
  const licence = text(value.licence_accepted);
  return {
    platform,
    ...(reason === undefined || reason === '' ? {} : { reason }),
    ...(distros === undefined ? {} : { distros }),
    ...(distro === undefined || distro === '' ? {} : { distro }),
    url: text(value.url) ?? '',
    external: value.external === true,
    installed: value.installed === true,
    ...(install === undefined ? {} : { install }),
    running: value.running === true,
    ...(gpu === undefined ? {} : { gpu }),
    ...(licence === undefined || licence === '' ? {} : { licence_accepted: licence }),
    idle_minutes: typeof value.idle_minutes === 'number' && Number.isSafeInteger(value.idle_minutes) ? value.idle_minutes : 5,
    port: typeof value.port === 'number' && Number.isSafeInteger(value.port) ? value.port : 7860,
    problems,
  };
}

/** The saved voices that `voices` answers, each read field by field; those that are no voice left out. */
export function savedVoicesOf(value: unknown): SavedVoice[] {
  const voices = isRecord(value) ? value.voices : undefined;
  const listed: unknown[] = Array.isArray(voices) ? voices : [];
  return listed.filter(isRecord).flatMap((each): SavedVoice[] => {
    const { name, kind } = each;
    if (typeof name !== 'string' || name === '' || (kind !== 'design' && kind !== 'recording')) return [];
    const instruction = text(each.instruction);
    const transcript = text(each.transcript);
    const seconds = count(each.seconds);
    return [{
      name, kind,
      ...(instruction === undefined ? {} : { instruction }), ...(transcript === undefined ? {} : { transcript }),
      ...(seconds === undefined ? {} : { seconds }),
    }];
  });
}

/** How far a job has come, as the shell tells it, read field by field; null for what is no such thing. */
export function voiceProgressOf(value: unknown): VoiceProgress | null {
  if (!isRecord(value)) return null;
  const step = STEPS.find(each => each === value.step);
  if (step === undefined) return null;
  const progress: VoiceProgress = { step };
  const message = text(value.message);
  if (message !== undefined) progress.message = message;
  for (const field of ['done', 'total', 'seconds', 'sentence', 'sentences'] as const) {
    const number = count(value[field]);
    if (number !== undefined) progress[field] = number;
  }
  return progress;
}

/** What the shell tells of a job, read field by field; null for anything else. */
export function voiceEventOf(value: unknown): VoiceEvent | null {
  if (!isRecord(value)) return null;
  const job = JOBS.find(each => each === value.job);
  if (job === undefined) return null;
  const { state } = value;
  if (state === 'running') {
    const progress = voiceProgressOf(value.progress);
    return progress === null ? null : { job, state, progress };
  }
  if (state === 'done' || state === 'cancelled') return { job, state };
  if (state === 'failed') {
    const told = value.error;
    const error: Record<string, unknown> = isRecord(told) ? told : {};
    return { job, state, error: { code: text(error.code) ?? 'program', message: text(error.message) ?? '' } };
  }
  return null;
}

/** A time of media in seconds. */
export function secondsOf(time: Time): number {
  return time.scale > 0 ? time.ticks / time.scale : 0;
}

/**
 * The part of media that the Voiceover dialog offers first to clone a voice from, in seconds: its In to Out where it has them, else
 * from its start; at most 15 seconds either way, and no further than its end.
 */
export function referenceRangeOf(media: Pick<Media, 'mark_in' | 'mark_out' | 'facts'>): { start: number; end: number } {
  const length = secondsOf(media.facts.duration);
  const start = Math.min(media.mark_in === null ? 0 : secondsOf(media.mark_in), length);
  const marked = media.mark_out === null ? length : Math.min(secondsOf(media.mark_out), length);
  const end = Math.min(marked > start ? marked : length, start + REFERENCE_SECONDS_MOST);
  return { start: roundTenth(start), end: roundTenth(end) };
}

/** A number of seconds to a tenth, as the dialog shows and takes them. */
export function roundTenth(seconds: number): number {
  return Math.round(seconds * 10) / 10;
}

/**
 * The words of a transcript said from `start` to `end` (seconds of the media), as one text: each word that lies within the range
 * (a tenth of a second spared at either side), without silences but including edits struck out of the transcript, as the audio is original, joined as the transcript writes them
 * (with a space, or none where a word is written joined to the one before it, as Chinese and punctuation are).
 */
export function wordsSaid(words: readonly Word[], start: number, end: number): string {
  const from = (start - 0.1) * 1e6;
  const to = (end + 0.1) * 1e6;
  let said = '';
  for (const word of words) {
    if (word.silence === true || word.start_us < from || word.end_us > to) continue;
    const shown = word.text.trim();
    if (shown === '') continue;
    said = said === '' || word.joined === true ? `${said}${shown}` : `${said} ${shown}`;
  }
  return said;
}
