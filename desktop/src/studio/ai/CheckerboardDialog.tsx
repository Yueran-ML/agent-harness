import type { AiWindowProps } from './context';

/**
 * What the windows of the AI tools give the dialog of AI Checkerboard to New Tracks: the timeline and the clips of sound chosen on it,
 * or a track whose clips of a range are worked on, the range being the In to Out of the page (`from`, and the frame after the Out as
 * `to`) where it gave them (spec of the video AI round, §17.1; `clips`, `from` and `to` beside the props that the spec names).
 */
export type CheckerboardDialogProps = AiWindowProps & {
  media?: string[]; timeline?: string; track?: string; clips?: string[]; from?: number; to?: number;
};

/**
 * The dialog of AI Checkerboard to New Tracks (spec of the video AI round, §17.6; Reference Manual 20, pp. 3792–3793): a place kept
 * for it in the windows of the AI tools (`ai/windows.tsx`, by the name `checkerboard`), which the progress of the transcription that
 * it needs ("Transcribing Audio") takes. V3-02 rewrites this file whole, keeping these props, which the windows give it.
 */
export function CheckerboardDialog({ timeline, clips }: CheckerboardDialogProps) {
  return <div className="ai-window" data-timeline={timeline} data-clips={clips?.join(' ')} data-test="checkerboard-dialog" />;
}
