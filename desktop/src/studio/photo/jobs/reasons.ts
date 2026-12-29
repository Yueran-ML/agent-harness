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
const OUTCOMES: Readonly<Record<PhotoJobOutcome, JobLabel>> = { done: 'Done', cancelled: 'Canceled', failed: 'Failed' };

/**
 * The sentence of each reason of a job that failed or of a tool that was refused or let go (spec §5.5, §7, §11 and §12), by the
 * reason that the engine gives.
 */
export const REASON_HINTS: Readonly<Partial<Record<string, JobHint>>> = {
  source: 'Hold {key} and click the photo to set a sample source first.',
  selection: 'Make a selection before filling.',
  empty: 'Select the area to remove first.',
  red_eye: 'No red pupil found. Draw a box around the red pupil.',
  picture: 'The source picture could not be read.',
  missing: 'The selected photo or layer no longer exists.',
  no_skin: 'No skin was detected in this photo.',
  layer_kind: 'This operation requires a different type of layer.',
  refused: 'The photo cannot be edited with the current settings.',
  pixels: 'Unable to read or write the layer pixels.',
  layer: 'Choose an available layer.',
  options: 'Check the tool settings and try again.',
  target: 'Choose an editable layer or mask.',
  draw: 'The photo could not be drawn.',
  apply: 'The edit could not be applied.',
  params: 'Check the tool settings and try again.',
  stale: 'The photo changed while this ran, so nothing was applied.',
  model_memory: 'Not enough memory to run this model. Close other applications or use a smaller model.',
  model_runtime: 'The inference runtime could not load. Check its installation and version.',
  model_invalid: 'The model file is invalid. Import a valid model file.',
  model_corrupt: 'The model file is damaged. Replace it with a verified copy.',
  model_unpinned: 'This model cannot be downloaded yet. Import the original files manually.',
  model_io: 'Unable to read or write the model files. Check access and disk space.',
  model_run: 'The model failed during inference. Check the error details.',
  model: 'A model that this needs is not installed.',
  cancelled: 'It was canceled.',
  missing_pixels: 'Some image data is missing. Undo the last change and retry.',
  pixels_format: "The layer has an incompatible pixel format. Undo the last change and retry.",
  pixels_size: 'A mask, a selection or a field is not of the size of the photo.',
  no_subject: 'No matching region was detected.',
  no_lines: 'No lines found. Manual settings are unchanged.',
  unreadable: 'The source picture could not be read.',
  disk_space: 'Free up disk space before enlarging the picture.',
  write: 'Cannot save the picture. Check storage space and permissions.',
  layer_hidden: 'Show the layer before editing it.',
  layer_locked: 'The layer is locked.',
  layer_media: 'A version with layers or a selection keeps the picture that it starts from.',
  too_large: 'The result would be larger than 16384 pixels on a side.',
  not_yet: 'This feature is unavailable in this version.',
  pointer: 'Another tool took control of the pointer. Select your tool and try again.',
  photo: 'The tool was let go: another photo is shown.',
  licence_missing: 'The license of this model is not with it.',
};
/** The sentence of a reason that has none of its own. */
export const OTHER_REASON: JobHint = 'Try again. If the problem persists, check the log for details.';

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
