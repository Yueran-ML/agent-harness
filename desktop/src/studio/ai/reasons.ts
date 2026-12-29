/**
 * The words of the video jobs (spec of the video AI round, §17.4): the name of each kind of job, of each stage and of each outcome,
 * the time that is left, and the sentence of each reason that a job or a refusal gives, by their English as `messages/videoAi.ts`
 * keys them (`label.studio.videoAi` and `hint.studio.videoAi` of the catalogues). A reason that it does not know is said as a
 * failure; a stage that it does not know, as the model running.
 */
import type { Messages } from '../../messages/en';
import { VIDEO_AI_KINDS, VIDEO_AI_REASONS, VIDEO_AI_STAGES, type VideoAiLabel, type VideoAiSentence } from '../../messages/videoAi';
import { EngineError } from '../engine';
import { VIDEO_JOB_KINDS, type VideoJobKind, type VideoJobOutcome } from '../videoAiEngine';

/** The labels of the words of video jobs, and their sentences. */
export type VideoAiLabels = Messages['label']['studio']['videoAi'];
export type VideoAiHints = Messages['hint']['studio']['videoAi'];

/** The name of each outcome. */
const OUTCOMES: Readonly<Record<VideoJobOutcome, VideoAiLabel>> = { done: 'Done', cancelled: 'Canceled', failed: 'Failed' };

/** Whether a kind is one of the kinds of video jobs. */
export function isVideoJobKind(kind: string | null): kind is VideoJobKind {
  return kind !== null && (VIDEO_JOB_KINDS as readonly string[]).includes(kind);
}

/** The name of a kind of video job, or null where it is not one of spec §7.2. */
export function jobKindLabel(kind: string | null): VideoAiLabel | null {
  return isVideoJobKind(kind) ? VIDEO_AI_KINDS[kind] : null;
}

/** The name of a stage that a job tells (`queued` first): its own, or Running the model for a stage of another name. */
export function jobStageLabel(stage: string): VideoAiLabel {
  return Object.hasOwn(VIDEO_AI_STAGES, stage) ? VIDEO_AI_STAGES[stage as keyof typeof VIDEO_AI_STAGES] : 'Running the model';
}

/** The name of how a job ended. */
export function outcomeLabel(outcome: VideoJobOutcome): VideoAiLabel {
  return OUTCOMES[outcome];
}

/** The sentence of a reason: its own, or that it failed. */
export function reasonHint(reason: string | null | undefined): VideoAiSentence {
  return typeof reason === 'string' && Object.hasOwn(VIDEO_AI_REASONS, reason)
    ? VIDEO_AI_REASONS[reason as keyof typeof VIDEO_AI_REASONS] : VIDEO_AI_REASONS.failed;
}

/** The reason that the engine gave for a refusal (`data.reason`), or null where it gave none. */
export function reasonOf(failure: unknown): string | null {
  if (!(failure instanceof EngineError) || failure.data === null || typeof failure.data !== 'object') return null;
  const reason = (failure.data as { reason?: unknown }).reason;
  return typeof reason === 'string' ? reason : null;
}

/** The sentence of a refusal of the engine, by its reason, in the words of a catalogue. */
export function refusalSentence(failure: unknown, hints: VideoAiHints): string {
  const reason = reasonOf(failure);
  const label = hints[reasonHint(reason)];
  return failure instanceof Error && (!reason || !Object.hasOwn(VIDEO_AI_REASONS, reason)) && failure.message
    ? `${label} ${failure.message}` : label;
}

/**
 * The time that a job has left by its estimate in seconds, in the words of a catalogue: less than a minute, or about so many
 * minutes (rounded, one at the least). Null where there is no estimate.
 */
export function timeLeft(eta: number | undefined, labels: VideoAiLabels): string | null {
  if (eta === undefined || !Number.isFinite(eta) || eta < 0) return null;
  if (eta < 60) return labels['Less than a minute left'];
  return labels['About {n} min left'].replace('{n}', String(Math.max(1, Math.round(eta / 60))));
}
