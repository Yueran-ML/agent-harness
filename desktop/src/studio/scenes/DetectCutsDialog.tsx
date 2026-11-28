import type { AiWindowProps } from '../ai/context';

/** What the windows of the AI tools give the dialog of Detect Scene Cuts: the timeline whose clips are cut (media kept for the props' shape). */
export type DetectCutsDialogProps = AiWindowProps & { media?: string; timeline?: string };

/**
 * The dialog of Detect Scene Cuts (spec of the video AI round, §17.6): a place kept for it in the windows of the AI tools
 * (`ai/windows.tsx`, by the name `detect_cuts`), which its threshold and method take. V3-03 rewrites this file whole, keeping these
 * props, which the windows give it.
 */
export function DetectCutsDialog({ timeline }: DetectCutsDialogProps) {
  return <div className="ai-window" data-timeline={timeline} data-test="detect-cuts-dialog" />;
}
