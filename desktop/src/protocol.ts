/** Protocol v1. Unknown event types and additional fields are intentionally accepted. */
export type RpcId = string | number;
export type JsonRecord = Record<string, unknown>;

export interface RpcRequest {
  jsonrpc: '2.0';
  id: RpcId;
  method: string;
  params?: JsonRecord;
}

export interface RpcNotification {
  jsonrpc: '2.0';
  method: string;
  params?: JsonRecord;
}

export interface RpcSuccess {
  jsonrpc: '2.0';
  id: RpcId;
  result: unknown;
}

export interface RpcFailure {
  jsonrpc: '2.0';
  id: RpcId | null;
  error: { code: number; message: string; data?: unknown };
}

export type RpcMessage = RpcRequest | RpcNotification | RpcSuccess | RpcFailure;

export interface Usage {
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
}

export interface ContentBlock {
  type: string;
  text?: string;
  call_id?: string;
  name?: string;
  arguments?: string;
  replay_state?: unknown;
  [field: string]: unknown;
}

export interface Message {
  role: string;
  content: ContentBlock[];
  call_id?: string;
  is_error?: boolean;
  [field: string]: unknown;
}

export interface SessionEvent {
  type: string;
  seq: number;
  time: number;
  data: JsonRecord;
  ignorable?: boolean;
  surface_op?: 'append' | { op: string; start_seq: number; end_seq: number };
  source_event_seqs?: number[];
  [field: string]: unknown;
}

export interface ToolDeclaration {
  name: string;
  description: string;
  parameters: JsonRecord;
  [field: string]: unknown;
}

export interface InboxEntry {
  message: Message;
  source: string;
}

/** The service refuses to change a stored task that is open, here or in another window. */
export const SESSION_BUSY = 1009;
/** What was to be taken back or reworded waits no longer: it was taken, or taken back. */
export const NOT_QUEUED = 1010;

export interface Hello {
  features?: string[];
  protocol: number;
  server: { name: string; version: string };
  cwd: string;
  commands: { name: string; summary: string }[];
}

/** A skill of the session that is open, as `session/skills` lists it. */
export interface SkillSummary {
  name: string;
  /** What it is for, on one line. */
  description: string;
  /** Whether a person may hand it to the agent, with `/skill NAME`. */
  user_invocable: boolean;
  /** Whether the model loads it by itself when a task calls for it. */
  model_invocable: boolean;
}

export interface SessionSummary {
  id: string;
  modified_ms: number;
  first_input: string | null;
  /** The name that the user gave the task, or null where it has none. An older program says nothing of it. */
  title?: string | null;
  /** Whether the task stands first in the list. An older program says nothing of it. */
  pinned?: boolean;
  /** Whether the task is put away, and listed only where all are asked for. An older program says nothing of it. */
  archived?: boolean;
}

/** What `session/rename`, `session/pin` and `session/archive` answer: how the task stands now. */
export interface SessionMarks {
  session_id: string;
  title: string | null;
  pinned: boolean;
  archived: boolean;
}

export interface SessionStatus {
  grants?: { tool: string; target: string | null }[];
  concurrent_sessions?: string[];
  session_id: string;
  status: string;
  detail: string | null;
  /**
   * The model in use. A program that knows levels of effort says the one in use and those that
   * the service offers. An older one says neither.
   */
  model: {
    provider: string; model: string; context_window: number | null; effort?: string; efforts?: string[];
  };
  sandbox: { mode: string; strength: string } | null;
  approval: string | null;
  /**
   * What the requests of the session have cost, in each currency, by the prices that the program
   * knows; empty where none is known. An older program says nothing of it.
   */
  spent?: Record<string, number> | null;
  /**
   * The models of the session's requests whose price the program does not know, as
   * `provider/model`; empty where it knows every one, and null where it knows no prices at all.
   * An older program says nothing of it.
   */
  unpriced?: string[] | null;
  /** Whether the session is in plan mode. An older program says nothing of it. */
  plan?: boolean;
}

/** A task that runs at set times has run, or could not. */
export interface ScheduleDone {
  id: string;
  name: string;
  session_id: string | null;
  end: string;
}

export interface ApprovalRequest {
  risks?: ('delete' | 'network' | 'outside_workspace')[];
  arguments?: string | null;
  session_id: string;
  call_id: string;
  tool: string;
  summary: string;
  reason: string;
  target: string | null;
  standing: string | null;
  run_id?: string;
  run_name?: string;
  parent_session_id?: string;
  agent?: { key: string; label: string; phase: string | null };
  run_standing?: string | null;
}

export interface StreamChunk {
  type: string;
  index?: number;
  kind?: string;
  call_id?: string | null;
  name?: string | null;
  text?: string;
  arguments?: string;
  usage?: Usage;
  reason?: string | null;
  failure?: JsonRecord | null;
  replay_state?: unknown;
  [field: string]: unknown;
}

export interface StreamNotification {
  session_id: string;
  turn: number;
  step: number;
  chunk: StreamChunk;
}

export type WorkflowStatus = 'starting' | 'running' | 'paused' | 'held' | 'stopping' | 'completed'
  | 'completed-with-failures' | 'failed' | 'stopped' | 'interrupted';
export type WorkflowAgentState = 'queued' | 'starting' | 'running' | 'waiting' | 'held' | 'done'
  | 'failed' | 'skipped' | 'stopped' | 'cached' | 'interrupted';
export interface WorkflowPhase { title: string; detail: string; total: number; done: number; running: number; failed: number; queued: number; stopped?: number; interrupted?: number }
export interface WorkflowCounts { queued: number; running: number; waiting: number; held: number; done: number; failed: number; skipped: number; stopped: number; cached: number; interrupted: number }
export interface WorkflowHeld { why: 'limit' | 'spend' | 'rate'; service: string | null; said: string; resets_at: number | null; code: string | null }
export interface WorkflowRun {
  cause?: 'user' | 'process' | 'spend' | 'failure' | 'crash' | null;
  archived?: boolean;
  run_id: string; session_id: string; call_id: string | null; name: string; description: string;
  status: WorkflowStatus; held: WorkflowHeld | null; detail: string | null;
  started_at: number; ended_at: number | null; phases: WorkflowPhase[]; counts: WorkflowCounts;
  agents: number; usage: Usage; spent: Record<string, number>; unpriced: string[];
  chain_spent: Record<string, number>; task_spent: Record<string, number>; task_caps: Record<string, number>;
  fallback: { limit: number; chain_used: number; task_used: number; unknown: boolean };
  caps: Record<string, number>; budget: { total: number | null; spent: number }; log: string[];
  here: boolean; resumed_from: string | null; resumed_by: string | null; script: string;
}
export interface WorkflowAgent {
  key: string; index: number; label: string; phase: string | null; state: WorkflowAgentState;
  model: string | null; session_id: string | null; cwd: string | null; worktree: string | null;
  steps: number; calls: number; tool: string | null; doing: string | null;
  queued_at: number; started_at: number | null; ended_at: number | null;
  usage: Usage; spent: Record<string, number>; result: string | null; why: string | null;
}
export interface WorkflowUpdate { run: WorkflowRun; agents?: WorkflowAgent[] }
export interface WorkflowDone { run_id: string; session_id: string; name: string; status: WorkflowStatus; detail: string | null }
export interface WorkflowDetail { run: WorkflowRun; agents: WorkflowAgent[]; log: string[]; script: string; args: unknown; result_preview?: string | null }
/** A page of the events of one agent of a run, read only; `next` is where the next page begins. */
export interface WorkflowAgentEvents { events: SessionEvent[]; next: number | null }
/** Where a saved workflow lies: the project, the user's own directory, or the program. */
export type SavedWorkflowPlace = 'project' | 'home' | 'builtin';
/** A saved workflow; `shadowed` where one of the same name in an earlier place is run instead. */
export interface SavedWorkflow {
  name: string; description: string; when_to_use: string | null; place: SavedWorkflowPlace; shadowed?: boolean;
}
export interface ApprovalWithdrawn { request_id: RpcId }
