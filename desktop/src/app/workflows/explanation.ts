import type { Messages } from '../../messages/en';
import type { WorkflowRun } from '../../protocol';

type Hints = Messages['hint']['workflows'];
const causes = {
  user: 'Stopped by the user.',
  process: 'The program exited.',
  failure: 'An error stopped this run.',
  crash: 'The service stopped unexpectedly.',
  spend: 'The run reached its spending limit.',
} as const;

/** Legacy records have prose only. Preserve arbitrary script and provider diagnostics. */
export function workflowExplanation(text: string, hints: Hints, cause?: WorkflowRun['cause']): string {
  if (text === 'The user stopped this run.') return hints[causes.user];
  if (text === 'The program ended.') return hints[causes.process];
  if (text === 'finishing agent cleanup') return hints['Finishing agent cleanup.'];
  if (/^the agent was cancel(?:l)?ed\.?$/i.test(text)) return hints['The agent was canceled.'];
  if (text === 'Workflow progress could not be saved.') return hints[text];
  if (cause && Object.hasOwn(causes, cause)) return hints[causes[cause]] + ' ' + text;
  return text;
}
