/**
 * The calls of the engine that the Transcription window makes (spec of 2026-11-28 §12.1–§12.5, §13.1, §19), each with what it
 * answers as the window reads it. They name media, timelines, clips and words by their ids and places, and no file: a file of
 * subtitles or of text is read and written by the main process (`chooseTextFile`, `saveTextFile`, §17.1), and only its text is given.
 */
import type { EngineBridge } from '../../bridge';
import { EngineError, type Applied, type Monitor, type PageMethod, type TransportState } from '../engine';
import type { AiModels } from '../photoEngine';
import type { MediaTranscript, SubtitleBreaks, TextEditWord, TimelineTranscript, TranscriptChange } from './model';

type Calling = Pick<EngineBridge, 'call'>;

/** A method of the engine, called for the session that the window is of; its result as the window reads it. */
async function asked<T>(bridge: Calling, session: number, method: PageMethod, params: Record<string, unknown>): Promise<T> {
  const answer = await bridge.call(method, params, { expectedSession: session });
  if (!answer.ok) throw new EngineError(answer.error);
  return answer.result as T;
}

/** What a change of a transcript answers (`transcript.edit`, `transcript.import`): the revision of its step and the new digest. */
export interface TranscriptEdited { revision: number; digest: string }
/** What a cut of words of a timeline answers (`timeline.text_edit`): the revision of its step and the frames taken out. */
export interface WordsCut { revision: number; removed: number }
/** What is exported: a media's transcript, or a timeline's. */
export type ExportOf = { media: string } | { timeline: string };

/** The transcript that the project names for media (`media.transcript`). */
export function transcriptOfMedia(bridge: Calling, session: number, media: string): Promise<MediaTranscript> {
  return asked<MediaTranscript>(bridge, session, 'media.transcript', { media });
}

/** The words that a timeline plays and the clips of it not transcribed (`timeline.transcript`). */
export function transcriptOfTimeline(bridge: Calling, session: number, timeline: string): Promise<TimelineTranscript> {
  return asked<TimelineTranscript>(bridge, session, 'timeline.transcript', { timeline });
}

/** Changes of a media's transcript, one step (`transcript.edit`). */
export function editTranscript(bridge: Calling, session: number, media: string, changes: readonly TranscriptChange[], revision: number): Promise<TranscriptEdited> {
  return asked<TranscriptEdited>(bridge, session, 'transcript.edit', { media, changes, revision });
}

/** Words of a timeline cut out of it, the timeline rippled (`timeline.text_edit`), one step; `revision` that the words were read at. */
export function cutWords(bridge: Calling, session: number, timeline: string, words: readonly TextEditWord[], revision: number): Promise<WordsCut> {
  return asked<WordsCut>(bridge, session, 'timeline.text_edit', { timeline, words, action: 'delete', revision });
}

/** The text of a transcript (Export, p. 850): per sentence, its timecode, its speaker where `speakers`, and its words. */
export function exportText(bridge: Calling, session: number, of: ExportOf, speakers: boolean): Promise<{ text: string }> {
  return asked<{ text: string }>(bridge, session, 'transcript.export', { ...of, format: 'text', speakers, timecodes: true });
}

/** A transcript as subtitles in SRT (Export Subtitles, p. 862), broken by `breaks`; deleted words left out. */
export function exportSubtitles(bridge: Calling, session: number, of: ExportOf, breaks: SubtitleBreaks): Promise<{ text: string }> {
  return asked<{ text: string }>(bridge, session, 'transcript.export', {
    ...of, format: 'srt', max_line: breaks.max_line, lines: breaks.lines, gap_frames: breaks.gap_frames,
  });
}

/** A file of subtitles made the media's transcript (Import Subtitles, p. 862), one step (`transcript.import`). */
export function importTranscript(bridge: Calling, session: number, media: string, text: string, name: string, revision: number): Promise<TranscriptEdited> {
  return asked<TranscriptEdited>(bridge, session, 'transcript.import', { media, text, name, revision });
}

/** Operations and edits of the project as one step (`transaction.apply`). */
export function applyChanges(bridge: Calling, session: number, ops: readonly object[], revision: number): Promise<Applied> {
  return asked<Applied>(bridge, session, 'transaction.apply', { ops, revision });
}

/**
 * A media of the frames `from` to before `to` of media (Create Subclip, p. 858): made by the engine as it makes the shots of Add Cuts
 * to Media Pool (`scene.add_to_pool`, spec §13.1: the same file, identity and facts, its marks the shot), as the page adds no media
 * itself; in the bin of the media.
 */
export function addSubclip(bridge: Calling, session: number, media: string, span: { from: number; to: number }, bin: string | null, revision: number): Promise<{ revision: number }> {
  return asked<{ revision: number }>(bridge, session, 'scene.add_to_pool', { media, cuts: [span.from, span.to], ...(bin === null ? {} : { bin }), revision });
}

/** What a monitor shows now (`transport.state`). */
export function transportState(bridge: Calling, session: number, monitor: Monitor): Promise<TransportState> {
  return asked<TransportState>(bridge, session, 'transport.state', { monitor });
}

/** Media loaded into the source monitor, or a timeline into the timeline monitor (`transport.load`). */
export function loadMonitor(bridge: Calling, session: number, monitor: Monitor, item: string): Promise<TransportState> {
  return asked<TransportState>(bridge, session, 'transport.load', monitor === 'source' ? { monitor, media: item } : { monitor, timeline: item });
}

/** A monitor sent to a frame (`transport.seek`). */
export function seekMonitor(bridge: Calling, session: number, monitor: Monitor, frame: number): Promise<unknown> {
  return asked<unknown>(bridge, session, 'transport.seek', { monitor, frame });
}

/** The video jobs that wait or run (`video.jobs`), as the engine writes them; read by `useTranscribing`. */
export function videoJobs(bridge: Calling, session: number): Promise<unknown> {
  return asked<unknown>(bridge, session, 'video.jobs', {});
}

/** What is installed of the AI models (`ai.models`). */
export function aiModels(bridge: Calling, session: number): Promise<AiModels> {
  return asked<AiModels>(bridge, session, 'ai.models', {});
}
