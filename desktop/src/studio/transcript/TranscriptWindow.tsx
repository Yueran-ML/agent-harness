import type { AiWindowProps } from '../ai/context';

/**
 * What the Transcription window is opened on: the media chosen in the media pool (its Clips panel shows a thumbnail of each,
 * Reference Manual 20, p. 850), or a timeline.
 */
export type TranscriptSubject = { media: string[] } | { timeline: string };

/** What the windows of the AI tools give the Transcription window. */
export type TranscriptWindowProps = AiWindowProps & { subject: TranscriptSubject };

/**
 * The Transcription window (spec of the video AI round, §17.6): a place kept for it in the windows of the AI tools (`ai/windows.tsx`,
 * by the name `transcript`), which the words of media or of a timeline, its selection, search and edits take. V3-01 rewrites this
 * file whole, keeping these props, which the windows give it.
 */
export function TranscriptWindow({ subject }: TranscriptWindowProps) {
  return <div className="ai-window" data-test="transcript-window"
    data-media={'media' in subject ? subject.media.join(' ') : undefined} data-timeline={'timeline' in subject ? subject.timeline : undefined} />;
}
