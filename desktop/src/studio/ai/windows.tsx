/**
 * The host of the windows and dialogs of the AI tools (spec of the video AI round, §17.1), mounted once in the studio: each is opened
 * by its name (`AiContext.openWindow`) with what it is opened on, one of a name at a time (opened again, it is opened anew on what is
 * given), and each is closed by itself (`onClose`). Another session of the engine closes them all. What a window is opened on is read
 * from its params as its props want it: a window whose params lack what it needs is not shown.
 */
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { PeopleWindow } from '../people/PeopleWindow';
import { DetectCutsDialog } from '../scenes/DetectCutsDialog';
import { SceneDetectWindow } from '../scenes/SceneDetectWindow';
import { ImportSubtitles } from '../subtitles/ImportSubtitles';
import { SubtitlesDialog } from '../subtitles/SubtitlesDialog';
import { TranscriptWindow, type TranscriptSubject } from '../transcript/TranscriptWindow';
import { SmartSwitchDialog } from '../multicam/SmartSwitchDialog';
import { AudioAssistantDialog } from '../fairlight/ai/AudioAssistantDialog';
import { DialogueMatcherDialog } from '../fairlight/ai/DialogueMatcherDialog';
import { VoiceoverDialog } from '../fairlight/ai/VoiceoverDialog';
import { CheckerboardDialog } from './CheckerboardDialog';
import { IntelliScriptDialog } from './IntelliScriptDialog';
import { RemoveSilenceDialog } from './RemoveSilenceDialog';
import type { AiContext, AiWindow } from './context';

/** A window of the AI tools that is open: its name, what it was opened on, and the number of its opening, which tells one from the next. */
export interface OpenAiWindow { name: AiWindow; params: Readonly<Record<string, unknown>>; opened: number }

/** The windows of the AI tools that are open, and what opens and closes them. */
export interface AiWindowsHandle {
  open: readonly OpenAiWindow[];
  openWindow(name: AiWindow, params?: Record<string, unknown>): void;
  close(name: AiWindow): void;
}

/** The windows of the AI tools of the studio, in the order they were opened: none at first, and none again in another session. */
export function useAiWindows(session: number): AiWindowsHandle {
  const [open, setOpen] = useState<OpenAiWindow[]>([]);
  const openings = useRef(0);
  useEffect(() => { setOpen(old => (old.length === 0 ? old : [])); }, [session]);
  const openWindow = useCallback((name: AiWindow, params: Record<string, unknown> = {}) => {
    openings.current += 1;
    const opened = openings.current;
    setOpen(old => [...old.filter(each => each.name !== name), { name, params: { ...params }, opened }]);
  }, []);
  const close = useCallback((name: AiWindow) => {
    setOpen(old => (old.some(each => each.name === name) ? old.filter(each => each.name !== name) : old));
  }, []);
  return useMemo(() => ({ open, openWindow, close }), [open, openWindow, close]);
}

/** A param that names one thing: a string that is not empty, else none. */
function oneOf(value: unknown): string | undefined {
  return typeof value === 'string' && value !== '' ? value : undefined;
}

/** A param that is a frame: a whole number, else none. */
function frameOf(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isInteger(value) ? value : undefined;
}

/** A param that names several things: a list of strings that are not empty, else none. */
function manyOf(value: unknown): string[] | undefined {
  return Array.isArray(value) && value.every(each => typeof each === 'string' && each !== '') ? [...value as string[]] : undefined;
}

/** What the Transcription window is opened on: media (one at the least) or a timeline, else none. */
export function transcriptSubjectOf(value: unknown): TranscriptSubject | undefined {
  if (value === null || typeof value !== 'object') return undefined;
  const media = manyOf((value as { media?: unknown }).media);
  if (media !== undefined && media.length > 0) return { media };
  const timeline = oneOf((value as { timeline?: unknown }).timeline);
  return timeline === undefined ? undefined : { timeline };
}

/** The window of an opening, given its props from what it was opened on; none where its params lack what it needs. */
function windowOf(ctx: AiContext, shown: OpenAiWindow, onClose: () => void): ReactNode {
  const { params } = shown;
  const timeline = oneOf(params.timeline);
  const media = oneOf(params.media);
  const many = manyOf(params.media);
  const clips = manyOf(params.clips);
  const track = oneOf(params.track);
  const clip = oneOf(params.clip);
  // The In to Out of the timeline that a dialog works on, where the page gave it: both frames, or neither.
  const from = frameOf(params.from);
  const to = frameOf(params.to);
  const range = from !== undefined && to !== undefined && to > from ? { from, to } : {};
  switch (shown.name) {
    case 'transcript': {
      const subject = transcriptSubjectOf(params.subject);
      return subject === undefined ? null : <TranscriptWindow ctx={ctx} onClose={onClose} subject={subject} />;
    }
    case 'subtitles':
      return timeline === undefined ? null : <SubtitlesDialog ctx={ctx} onClose={onClose} timeline={timeline} {...range} />;
    case 'import_subtitles':
      return timeline === undefined ? null : <ImportSubtitles ctx={ctx} onClose={onClose} timeline={timeline} />;
    case 'intelliscript':
      return many === undefined ? null : <IntelliScriptDialog ctx={ctx} onClose={onClose} media={many} timeline={timeline} track={track} />;
    case 'remove_silence':
      return timeline === undefined ? null : <RemoveSilenceDialog ctx={ctx} onClose={onClose} media={many} timeline={timeline} track={track} clips={clips} />;
    case 'checkerboard':
      return timeline === undefined ? null : <CheckerboardDialog ctx={ctx} onClose={onClose} media={many} timeline={timeline} track={track} clips={clips} {...range} />;
    case 'scene_detect':
      return media === undefined && timeline === undefined ? null : <SceneDetectWindow ctx={ctx} onClose={onClose} media={media} timeline={timeline} />;
    case 'detect_cuts':
      return media === undefined && timeline === undefined ? null : <DetectCutsDialog ctx={ctx} onClose={onClose} media={media} timeline={timeline} {...range} />;
    case 'people':
      return <PeopleWindow ctx={ctx} onClose={onClose} />;
    case 'smart_switch':
      return timeline === undefined || clip === undefined ? null : <SmartSwitchDialog ctx={ctx} onClose={onClose} timeline={timeline} clip={clip} />;
    case 'audio_assistant':
      return timeline === undefined ? null : <AudioAssistantDialog ctx={ctx} onClose={onClose} timeline={timeline} clips={clips} />;
    case 'dialogue_matcher':
      return timeline === undefined ? null : <DialogueMatcherDialog ctx={ctx} onClose={onClose} timeline={timeline} clips={clips} />;
    case 'voiceover':
      return timeline === undefined ? null : <VoiceoverDialog ctx={ctx} onClose={onClose} timeline={timeline} track={track} />;
    default:
      return null;
  }
}

/** One window that is open, which closes itself by its name. */
function HostedWindow({ ctx, shown, onClose }: { ctx: AiContext; shown: OpenAiWindow; onClose: (name: AiWindow) => void }) {
  const close = useCallback(() => onClose(shown.name), [onClose, shown.name]);
  return <>{windowOf(ctx, shown, close)}</>;
}

/** The windows of the AI tools that are open, each anew at each opening. */
export function AiWindows({ ctx, windows }: { ctx: AiContext; windows: AiWindowsHandle }) {
  return <div className="ai-windows" data-test="ai-windows">
    {windows.open.map(each => <HostedWindow key={`${each.name}:${each.opened}`} ctx={ctx} shown={each} onClose={windows.close} />)}
  </div>;
}
