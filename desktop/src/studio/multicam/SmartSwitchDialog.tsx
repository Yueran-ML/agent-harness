import type { AiWindowProps } from '../ai/context';

/** What the windows of the AI tools give the dialog of Multicam SmartSwitch: the timeline, and the clip of a multicam clip on it. */
export type SmartSwitchDialogProps = AiWindowProps & { timeline: string; clip: string };

/**
 * The dialog of Multicam SmartSwitch (spec of the video AI round, §17.6 and §13.7): a place kept for it in the windows of the AI tools
 * (`ai/windows.tsx`, by the name `smart_switch`), which its settings and Analyze take. V3-05 rewrites this file whole, keeping these
 * props, which the windows give it.
 */
export function SmartSwitchDialog({ timeline, clip }: SmartSwitchDialogProps) {
  return <div className="ai-window" data-timeline={timeline} data-clip={clip} data-test="smart-switch-dialog" />;
}
