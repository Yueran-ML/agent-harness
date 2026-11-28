import type { AiWindowProps } from '../../ai/context';

/** What the windows of the AI tools give the dialog of the Dialogue Matcher: the timeline, and the clips of sound chosen on it. */
export type DialogueMatcherDialogProps = AiWindowProps & { timeline: string; clips?: string[] };

/**
 * The dialog of the Dialogue Matcher (spec of the video AI round, §17.6 and §15.5): a place kept for it in the windows of the AI tools
 * (`ai/windows.tsx`, by the name `dialogue_matcher`), which Capture, Apply and Remove take. V4-06 rewrites this file whole, keeping
 * these props, which the windows give it.
 */
export function DialogueMatcherDialog({ timeline, clips }: DialogueMatcherDialogProps) {
  return <div className="ai-window" data-timeline={timeline} data-clips={clips?.join(' ')} data-test="dialogue-matcher-dialog" />;
}
