import type { AiWindowProps } from '../ai/context';

/**
 * What the windows of the AI tools give the dialog of Create Subtitles from Audio: the timeline it makes subtitles of, and its In to
 * Out (`from`, the frame after the Out as `to`) where the page gave its In and Out points.
 */
export type SubtitlesDialogProps = AiWindowProps & { timeline: string; from?: number; to?: number };

/**
 * The dialog of Create Subtitles from Audio (spec of the video AI round, §17.6): a place kept for it in the windows of the AI tools
 * (`ai/windows.tsx`, by the name `subtitles`), which its language, Max Characters per Line, Lines, Gap between subtitles and In–Out
 * only take. V3-02 rewrites this file whole, keeping these props, which the windows give it.
 */
export function SubtitlesDialog({ timeline }: SubtitlesDialogProps) {
  return <div className="ai-window" data-timeline={timeline} data-test="subtitles-dialog" />;
}
