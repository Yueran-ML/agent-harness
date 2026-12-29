/**
 * The calls of the engine that the Transcription window makes (spec of 2026-11-28 §12.1–§12.5, §13.1, §19), each with what it
 * answers as `PageMethods` says. They name media, timelines, clips and words by their ids and places, and no file: a file of
 * subtitles or of text is read and written by the main process (`chooseTextFile`, `saveTextFile`, §17.1), and only its text is given.
 */
import type { EngineBridge } from '../../bridge';
import { callEngine, type Monitor, type PageMethods } from '../engine';
import type { Change } from '../timeline/commands';
import type { TranscriptChange } from '../videoAiModel';
import type { SubtitleBreaks, TextEditWord } from './model';

type Calling = Pick<EngineBridge, 'call'>;

/** What is exported: a media's transcript, or a timeline's. */
export type ExportOf = { media: string } | { timeline: string };

/** The transcript that the project names for media (`media.transcript`). */
export function transcriptOfMedia(bridge: Calling, session: number, media: string): Promise<PageMethods['media.transcript']> {
  return callEngine(bridge, 'media.transcript', { media }, { expectedSession: session });
}

/** The words that a timeline plays and the clips of it not transcribed (`timeline.transcript`). */
export function transcriptOfTimeline(bridge: Calling, session: number, timeline: string): Promise<PageMethods['timeline.transcript']> {
  return callEngine(bridge, 'timeline.transcript', { timeline }, { expectedSession: session });
}

/** Changes of a media's transcript, one step (`transcript.edit`). */
export function editTranscript(
  bridge: Calling, session: number, media: string, changes: readonly TranscriptChange[], revision: number,
): Promise<PageMethods['transcript.edit']> {
  return callEngine(bridge, 'transcript.edit', { media, changes: [...changes], revision }, { expectedSession: session });
}

/** Words of a timeline cut out of it, the timeline rippled (`timeline.text_edit`), one step; `revision` that the words were read at. */
export function cutWords(
  bridge: Calling, session: number, timeline: string, words: readonly TextEditWord[], revision: number,
): Promise<PageMethods['timeline.text_edit']> {
  return callEngine(bridge, 'timeline.text_edit', { timeline, words: [...words], action: 'delete', revision }, { expectedSession: session });
}

/** The text of a transcript (Export, p. 850): per sentence, its timecode, its speaker where `speakers`, and its words not deleted. */
export function exportText(bridge: Calling, session: number, of: ExportOf, speakers: boolean, speaker_label = 'Speaker'): Promise<PageMethods['transcript.export']> {
  return callEngine(bridge, 'transcript.export', { ...of, format: 'text', speakers, timecodes: true, speaker_label }, { expectedSession: session });
}

/** A transcript as subtitles in SRT (Export Subtitles, p. 862), broken by `breaks`; deleted words left out. */
export function exportSubtitles(bridge: Calling, session: number, of: ExportOf, breaks: SubtitleBreaks): Promise<PageMethods['transcript.export']> {
  return callEngine(bridge, 'transcript.export', {
    ...of, format: 'srt', max_line: breaks.max_line, lines: breaks.lines, gap_frames: breaks.gap_frames,
  }, { expectedSession: session });
}

/** A file of subtitles made the media's transcript (Import Subtitles, p. 862), one step (`transcript.import`). */
export function importTranscript(
  bridge: Calling, session: number, media: string, text: string, name: string, revision: number,
): Promise<PageMethods['transcript.import']> {
  return callEngine(bridge, 'transcript.import', { media, text, name, revision }, { expectedSession: session });
}

/** Operations and edits of the project as one step (`transaction.apply`). */
export function applyChanges(bridge: Calling, session: number, ops: readonly Change[], revision: number): Promise<PageMethods['transaction.apply']> {
  return callEngine(bridge, 'transaction.apply', { ops: [...ops], revision }, { expectedSession: session });
}

/**
 * Media of the shots of media cut at source frames (`scene.add_to_pool`, spec §13.1: a media of each shot, of the same file, its marks
 * the shot, in the bin of the media): what Create Subclip makes its subclip by (p. 858), as the page adds no media itself.
 */
export function addShots(bridge: Calling, session: number, media: string, cuts: readonly number[], revision: number, subclip?: { from: number; name: string }): Promise<PageMethods['scene.add_to_pool']> {
  return callEngine(bridge, 'scene.add_to_pool', { media, cuts: [...cuts], revision, subclip }, { expectedSession: session });
}

/** What a monitor shows now (`transport.state`). */
export function transportState(bridge: Calling, session: number, monitor: Monitor): Promise<PageMethods['transport.state']> {
  return callEngine(bridge, 'transport.state', { monitor }, { expectedSession: session });
}

/** Media loaded into the source monitor, or a timeline into the timeline monitor (`transport.load`). */
export function loadMonitor(bridge: Calling, session: number, monitor: Monitor, item: string): Promise<PageMethods['transport.load']> {
  return callEngine(bridge, 'transport.load', monitor === 'source' ? { monitor, media: item } : { monitor, timeline: item }, { expectedSession: session });
}

/** A monitor sent to a frame (`transport.seek`). */
export function seekMonitor(bridge: Calling, session: number, monitor: Monitor, frame: number): Promise<PageMethods['transport.seek']> {
  return callEngine(bridge, 'transport.seek', { monitor, frame }, { expectedSession: session });
}

/** What is installed of the AI models (`ai.models`). */
export function aiModels(bridge: Calling, session: number): Promise<PageMethods['ai.models']> {
  return callEngine(bridge, 'ai.models', {}, { expectedSession: session });
}
