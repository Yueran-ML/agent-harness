/** Pure projections of workflow notifications; no component or connection owns this state. */
import type {
  RpcId, SessionEvent, WorkflowAgent, WorkflowAgentState, WorkflowDetail, WorkflowDone,
  WorkflowHeld, WorkflowPhase, WorkflowRun, WorkflowStatus, WorkflowUpdate,
} from '../../protocol';
import type { WorkflowsLabel, WorkflowsSentence } from '../../messages/workflows';
import type { PendingApproval } from '../../useWorkspace';

export const liveStatuses: ReadonlySet<WorkflowStatus> = new Set([
  'starting', 'running', 'paused', 'held', 'stopping',
]);
export function isLive(run: WorkflowRun): boolean { return liveStatuses.has(run.status); }

export interface RunsState {
  runs: Record<string, WorkflowRun>;
  rows: Record<string, WorkflowAgent[]>;
  order: string[];
}
export const emptyRuns: RunsState = { runs: {}, rows: {}, order: [] };

/** Replace the listing; rows remain only while their run is still listed. */
export function withListed(state: RunsState, listed: WorkflowRun[]): RunsState {
  return {
    runs: Object.fromEntries(listed.map(run => [run.run_id, run])),
    rows: Object.fromEntries(listed.filter(run => Object.hasOwn(state.rows, run.run_id))
      .map(run => [run.run_id, state.rows[run.run_id]])),
    order: listed.map(run => run.run_id),
  };
}

/** Missing agents means no row update; an explicit empty array clears the rows. */
export function withUpdate(state: RunsState, update: WorkflowUpdate): RunsState {
  const id = update.run.run_id;
  return {
    runs: { ...state.runs, [id]: update.run },
    rows: update.agents === undefined ? state.rows : { ...state.rows, [id]: update.agents },
    order: Object.hasOwn(state.runs, id) ? state.order : [id, ...state.order],
  };
}

/** The notification carries no finish timestamp or counts; the next listing supplies them. */
export function withDone(state: RunsState, done: WorkflowDone): RunsState {
  if (!Object.hasOwn(state.runs, done.run_id)) return state;
  const run = state.runs[done.run_id];
  return withUpdate(state, { run: { ...run, status: done.status, detail: done.detail } });
}

export function runsOfCalls(events: SessionEvent[]): Record<string, string> {
  return Object.fromEntries(events.filter(event => event.type === 'workflow/started'
    && typeof event.data.call_id === 'string' && typeof event.data.run_id === 'string')
    .map(event => [event.data.call_id as string, event.data.run_id as string]));
}

export function liveRunsOf(state: RunsState, sessionId: string): WorkflowRun[] {
  return state.order.map(id => state.runs[id]).filter(run => run.session_id === sessionId && isLive(run));
}

export type RowFilter = 'all' | 'running' | 'failed' | 'waiting';
export function rowsShown(rows: WorkflowAgent[], filter: RowFilter): WorkflowAgent[] {
  if (filter === 'all') return rows;
  if (filter === 'running') return rows.filter(row => row.state === 'running' || row.state === 'starting');
  if (filter === 'waiting') return rows.filter(row => row.state === 'waiting' || row.state === 'held');
  return rows.filter(row => row.state === 'failed' || row.state === 'interrupted');
}

export function grouped(run: WorkflowRun, rows: WorkflowAgent[]): { phase: WorkflowPhase; rows: WorkflowAgent[] }[] {
  // The server declares META phases first, dynamic phases next and unphased Agents last.
  return run.phases.map(phase => ({ phase, rows: rows.filter(row => (row.phase ?? 'Agents') === phase.title) }));
}

export function moneyText(spent: Record<string, number>): string {
  const symbols: Record<string, string> = { USD: '$', CNY: 'CNY ', EUR: '€' };
  return Object.keys(spent).sort().map(currency => {
    const amount = spent[currency];
    const number = amount !== 0 && Math.abs(amount) < 0.01 ? String(Number(amount.toPrecision(3))) : amount.toFixed(2);
    return Object.hasOwn(symbols, currency) ? `${symbols[currency]}${number}` : `${number} ${currency}`;
  }).join(' + ');
}

const statuses: Record<WorkflowStatus, WorkflowsLabel> = {
  starting: 'Starting', running: 'Running', paused: 'Paused', held: 'Held', stopping: 'Stopping',
  completed: 'Completed', 'completed-with-failures': 'Completed with failures', failed: 'Failed',
  stopped: 'Stopped', interrupted: 'Interrupted',
};
const states: Record<WorkflowAgentState, WorkflowsLabel> = {
  queued: 'Queued', starting: 'Starting', running: 'Running', waiting: 'Waiting for you',
  held: 'Held', done: 'Done', failed: 'Failed', skipped: 'Skipped', stopped: 'Stopped',
  cached: 'Taken from an earlier run', interrupted: 'Interrupted',
};
export function statusKey(status: WorkflowStatus): WorkflowsLabel { return statuses[status]; }
export function stateKey(state: WorkflowAgentState): WorkflowsLabel { return states[state]; }
export function heldKey(held: WorkflowHeld): WorkflowsSentence {
  if (held.code === 'SPEND_RECORDS') return 'Restore the usage records, then stop and resume this run.';
  if (held.code === 'SPEND_UNKNOWN') return 'Some requests have no usage report. Continuing may exceed the budget for this task.';
  if (held.code === 'SPEND_TOKENS') return 'The token ceiling was reached. Raise it to continue.';
  if (held.why === 'spend') return 'The run has spent its cap. Continue it with a higher cap, or stop it.';
  if (held.why === 'rate') return 'The model service keeps refusing requests as too many. The run goes on when you continue it.';
  return held.code === 'QUOTA'
    ? 'The account at the model service has no credit left. Add credit, then continue the run.'
    : 'The model service says that its usage limit is reached. The run goes on when the limit is reset, or when you continue it.';
}
export function nameOfScript(script: unknown): string | null {
  return typeof script === 'string' ? /"name"\s*:\s*"([^"\\]{1,64})"/.exec(script)?.[1] ?? null : null;
}

export type PendingRunQuestion = PendingApproval & { run_id: string };
export interface RunActions {
  onStop(id: string): void;
  onPause(id: string): void;
  onContinue(id: string, caps?: Record<string, number>, options?: { fallback_tokens?: number; acknowledge_unknown?: boolean }): void;
  onResume(id: string): void;
  onSkip(id: string, key: string): void;
}
export interface RunCardProps {
  run: WorkflowRun; onOpen(id: string): void;
  onStop(id: string): void; onContinue(id: string): void;
}
export interface RunTreeProps { run: WorkflowRun; rows: WorkflowAgent[]; onSkip(id: string, key: string): void }
export interface RunQuestionsProps {
  questions: PendingRunQuestion[];
  onAnswer(id: RpcId, outcome: 'allowed-once' | 'rejected', forRun: boolean): void;
  onSkip(runId: string, key: string): void;
}
export interface WorkflowsViewProps extends RunActions {
  pendingRun?: string | null;
  state: RunsState; detail: WorkflowDetail | null; questions: PendingRunQuestion[];
  tasks: Readonly<Record<string, string>>; onOpen(id: string): void;
  onAnswer(id: RpcId, outcome: 'allowed-once' | 'rejected', forRun: boolean): void;
}
export interface CloseRunsProps {
  work?: { agent: boolean; jobs?: string[]; exports: string[]; unsent: boolean; schedules: string[]; saveFailed: boolean } | null;
  runs: WorkflowRun[]; reason: 'close' | 'project' | 'chat' | 'restart';
  stopping?: boolean; error?: string | null;
  onCancel(): void; onStopAndContinue(): void;
}
