import type { AiWindowProps } from './context';

/**
 * What the windows of the AI tools give the dialog of Remove Silence (IntelliCut): the timeline and the clips of sound chosen on it
 * (spec of the video AI round, §17.1; `clips` beside the props that the spec names, as Remove Silence works on the clips chosen).
 */
export type RemoveSilenceDialogProps = AiWindowProps & { media?: string[]; timeline?: string; track?: string; clips?: string[] };

/**
 * The dialog of Remove Silence (spec of the video AI round, §17.6; Reference Manual 20, pp. 3791–3792): a place kept for it in the
 * windows of the AI tools (`ai/windows.tsx`, by the name `remove_silence`), which Threshold, Pre Head, Post Tail, Minimum to Strip,
 * Fade Head and Tail, by level or by speech, and Ripple take. V3-02 rewrites this file whole, keeping these props, which the windows
 * give it.
 */
export function RemoveSilenceDialog({ timeline, clips }: RemoveSilenceDialogProps) {
  return <div className="ai-window" data-timeline={timeline} data-clips={clips?.join(' ')} data-test="remove-silence-dialog" />;
}
