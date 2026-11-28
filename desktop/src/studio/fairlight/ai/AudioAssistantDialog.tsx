import type { AiWindowProps } from '../../ai/context';

/** What the windows of the AI tools give the dialog of the AI Audio Assistant: the timeline it mixes, and the clips chosen on it. */
export type AudioAssistantDialogProps = AiWindowProps & { timeline: string; clips?: string[] };

/**
 * The dialog of the AI Audio Assistant (spec of the video AI round, §17.6 and §15.6): a place kept for it in the windows of the AI
 * tools (`ai/windows.tsx`, by the name `audio_assistant`), which its Delivery Standard and Auto Mix take. V4-06 rewrites this file
 * whole, keeping these props, which the windows give it.
 */
export function AudioAssistantDialog({ timeline }: AudioAssistantDialogProps) {
  return <div className="ai-window" data-timeline={timeline} data-test="audio-assistant-dialog" />;
}
