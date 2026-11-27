/**
 * The words of the jobs on photos and of the tools that are refused or let go (spec of 2026-11-27 §17.3): the name of each kind of
 * job, of each stage and of each outcome, and the sentence of each reason, by their English as `messages/photoJobs.ts` keys them
 * (`label.studio.photoJobs` and `hint.studio.photoJobs` of the catalogues). A reason that it does not know is said as a failure.
 */
import type { Messages } from '../../../messages/en';
import type { PhotoJobKind, PhotoJobOutcome } from '../../photoEngine';

/** A label of the words of the jobs, and a sentence of them. */
export type JobLabel = keyof Messages['label']['studio']['photoJobs'];
export type JobHint = keyof Messages['hint']['studio']['photoJobs'];

/** The name of each kind of job (spec §11). */
const KINDS: Readonly<Record<PhotoJobKind, JobLabel>> = {
  merge: 'Merge down', flatten: 'Flatten', fill: 'Content-Aware Fill', subject: 'Select Subject', people: 'Select People',
  object: 'Select Object', sky: 'Select Sky', remove: 'Remove', upscale: 'Super Resolution', analyze: 'Detect faces',
  beauty: 'One-click beauty', skin: 'Skin smoothing', blemishes: 'Find blemishes', upright: 'Upright',
};

/**
 * The name of each stage that a job tells (`photo.job.progress` `stage`): queued first, then reading the picture, running a model,
 * the faces, the people and the parts of an analysis, filling and writing. A stage of another name is shown without one.
 */
const STAGES: Readonly<Partial<Record<string, JobLabel>>> = {
  queued: 'Queued', reading: 'Reading the picture', model: 'Running the model', faces: 'Faces', people: 'People', parts: 'Parts',
  filling: 'Filling', writing: 'Writing',
};

/** The name of each outcome. */
const OUTCOMES: Readonly<Record<PhotoJobOutcome, JobLabel>> = { done: 'Done', cancelled: 'Cancelled', failed: 'Failed' };

/**
 * The sentence of each reason of a job that failed or of a tool that was refused or let go (spec §5.5, §7, §11 and §12), by the
 * reason that the engine gives.
 */
export const REASON_HINTS: Readonly<Partial<Record<string, JobHint>>> = {
  stale: 'The photo changed while this ran, so nothing was applied.',
  model: 'A model that this needs is not installed.',
  cancelled: 'It was cancelled.',
  missing_pixels: 'Some pixels that this names are not in the project.',
  pixels_format: "A layer's pixels are not of the kind that their place needs.",
  pixels_size: 'A mask, a selection or a field is not of the size of the photo.',
  layer_locked: 'The layer is locked.',
  layer_media: 'A version with layers or a selection keeps the picture that it starts from.',
  too_large: 'The result would be larger than 16384 pixels on a side.',
  not_yet: 'This is not built yet.',
  pointer: 'The tool was let go: another took the pointer.',
  photo: 'The tool was let go: another photo is shown.',
  licence_missing: 'The licence of this model is not with it.',
};
/** The sentence of a reason that has none of its own. */
export const OTHER_REASON: JobHint = 'It failed.';

/** The name of a kind of job, or null where it is not one of §11. */
export function jobKindLabel(kind: string | null): JobLabel | null {
  return kind !== null && Object.hasOwn(KINDS, kind) ? KINDS[kind as PhotoJobKind] : null;
}

/** The name of a stage of a job, or null where it has none. */
export function jobStageLabel(stage: string): JobLabel | null {
  return Object.hasOwn(STAGES, stage) ? STAGES[stage] ?? null : null;
}

/** The name of how a job ended. */
export function outcomeLabel(outcome: PhotoJobOutcome): JobLabel {
  return OUTCOMES[outcome];
}

/** The sentence of a reason: its own, or that it failed. */
export function reasonHint(reason: string | null | undefined): JobHint {
  return typeof reason === 'string' && Object.hasOwn(REASON_HINTS, reason) ? REASON_HINTS[reason] ?? OTHER_REASON : OTHER_REASON;
}
