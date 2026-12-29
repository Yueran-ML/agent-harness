/**
 * What every AI part of the pages is given (spec of the video AI round, §17.1): the AI context of the studio, which holds the engine,
 * the session, the revision and the project, says a problem, opens a window of the AI tools or a panel of the Project Settings, and
 * holds the video jobs of the project; and the props of the windows and of the sections that the inspector and the other places of
 * the pages mount. `Studio.tsx` makes the context and gives it to everything it mounts (`AiContextOf`). What is drawn often and kept
 * as it is (the rows of the media pool, the clips of a timeline) reads the part that changes with the session alone (`AiShellOf`),
 * so that it is not drawn again at every revision.
 */
import { createContext, useContext } from 'react';
import { storedLanguage, wordsFor } from '../../app/locale';
import { refusalText } from '../inspector/refusal';
import type { EngineBridge } from '../../bridge';
import type { NodeEdit } from '../color/useNodeEdit';
import { callEngine, type Clip, type Media, type Op, type Project, type Rate, type Timeline } from '../engine';
import type { VideoJobsHandle } from './useVideoJobs';

/** What the AI parts reach the engine by, and the text files, the downloads and the voice of Breeze TTS 2 of the shell where it has them. */
export type AiBridge = Pick<EngineBridge, 'call' | 'onEvent'> & Partial<Pick<EngineBridge, 'chooseTextFile' | 'saveTextFile' | 'downloadModel' | 'voice'>>;

/** The windows and dialogs of the AI tools, by the names that `windows.tsx` hosts them by (spec §17.1). */
export const AI_WINDOWS = [
  'transcript', 'subtitles', 'import_subtitles', 'intelliscript', 'remove_silence', 'checkerboard', 'scene_detect', 'detect_cuts',
  'people', 'smart_switch', 'audio_assistant', 'dialogue_matcher', 'voiceover',
] as const;
/** A window or dialog of the AI tools. */
export type AiWindow = typeof AI_WINDOWS[number];

/**
 * The AI context of the studio, as every AI part of a page is given it: the engine (`bridge`) of the session open, the revision
 * and the project as the page's copy has them; `onProblem`, which says what went wrong (a sentence in the page's words, or the
 * engine's message) under the studio's sentence that an edit could not be completed; `openWindow`, which opens a window or a dialog
 * of the AI tools by its name with what it is opened on (ids, as the actions give them; one of a name at a time, opened again on
 * what is given); `openSettings`, which opens the Project Settings on a panel (`ai` for the AI models, `subtitles`, `master`), the AI
 * models panel shown at a model where one is named; and
 * the video jobs of the project (`jobs`), which every window, palette and section reads its own from.
 */
export interface AiContext {
  chosenTimeline?: string | null;
  bridge: AiBridge;
  session: number;
  revision: number;
  project: Project;
  onProblem(problem: string): void;
  openWindow(name: AiWindow, params?: Record<string, unknown>): void;
  openSettings(panel: string, model?: string): void;
  jobs: VideoJobsHandle;
}

/** What every window and dialog of the AI tools is given: the AI context, and what closes it. */
export interface AiWindowProps { ctx: AiContext; onClose(): void }

/**
 * What a section of the inspector of the Edit and Cut pages is given about the one clip chosen (Smart Reframe, Motion Estimation,
 * Super Scale, the sound by models of a clip, the Music Editor): the engine, the session, the revision and the project, the timeline
 * and the clip as the copy has them, what sends operations as one transaction (whether it was done), and what says a problem.
 */
export interface AiClipProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  project: Project;
  timeline: Timeline;
  clip: Clip;
  onApply(ops: Op[]): Promise<boolean>;
  onProblem(problem: string): void;
}

/**
 * What the Project Settings give a panel of the AI features (Subtitles and Transcription, Master Settings): the engine, the session,
 * the revision and the project, and what says a problem at the top of the window.
 */
export interface AiSettingsPanelProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  project: Project;
  onProblem(problem: string): void;
}

/**
 * What a clip on the timeline gives what the AI features draw in it (the beat lines of a clip of sound, the bands of what models made
 * of a clip of picture): the clip, its media, the pixels of a frame (0 for a clip of picture, which is not drawn again at a zoom), the
 * rate of its timeline, and the engine of the session, which changes with the session alone.
 */
export interface AiClipDrawingProps {
  clip: Clip;
  media: Media;
  pixelsPerFrame: number;
  rate: Rate;
  bridge: AiBridge;
  session: number;
}

/** What the palettes of the Color page give a palette of the AI features: the current node's editing, and the engine of the session. */
export interface AiPaletteProps {
  edit: NodeEdit;
  bridge: AiBridge;
  session: number;
}

/** The part of the AI context that changes with the session alone: the engine, the session, and the context of the moment, read when it is used. */
export interface AiShell { bridge: AiBridge; session: number; now(): AiContext | null }

/** The AI context of the studio: none outside it (a page that a test mounts alone), where nothing of the AI tools is offered. */
export const AiContextOf = createContext<AiContext | null>(null);
/** The part of it that changes with the session alone. */
export const AiShellOf = createContext<AiShell | null>(null);

/** The AI context of the studio, or none. */
export function useAiContext(): AiContext | null {
  return useContext(AiContextOf);
}

/** The part of the AI context that changes with the session alone, or none. */
export function useAiShell(): AiShell | null {
  return useContext(AiShellOf);
}

/** What a failure says of itself: its message, or what it is. */
export function problemOf(failure: unknown): string {
  return refusalText(failure, wordsFor(storedLanguage()).hint.studio);
}

/**
 * Send operations as one transaction of the revision given, in the session given: whether the engine took it. A refusal is said by
 * `onProblem`, in the engine's words; nothing is sent where there is nothing to send.
 */
export async function applyWith(
  bridge: Pick<EngineBridge, 'call'>, session: number, revision: number, ops: readonly Op[], onProblem: (problem: string) => void,
): Promise<boolean> {
  if (ops.length === 0) return false;
  try {
    await callEngine(bridge, 'transaction.apply', { revision, ops: [...ops] }, { expectedSession: session });
    return true;
  } catch (failure) {
    onProblem(problemOf(failure));
    return false;
  }
}

/** Send operations as one transaction at the revision of the AI context: whether the engine took it. */
export function applyAi(ctx: AiContext, ops: readonly Op[]): Promise<boolean> {
  return applyWith(ctx.bridge, ctx.session, ctx.revision, ops, problem => ctx.onProblem(problem));
}
