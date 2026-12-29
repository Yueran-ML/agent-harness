// @vitest-environment jsdom
import { readFileSync } from 'node:fs';
import { URL as FileURL } from 'node:url';
import { runInNewContext } from 'node:vm';
import { act, cleanup, fireEvent, render, renderHook, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/app/App';
import { EffortPicker, WorkflowsAvailable } from '../src/app/EffortPicker';
import { Words } from '../src/app/locale';
import { openingStorageKey } from '../src/app/opening';
import { consentOf, objectOf, toolKind, verbOf } from '../src/app/tell';
import { emptyRuns, withListed } from '../src/app/workflows/runs';
import { messagesFor } from '../src/i18n';
import type { ApprovalRequest, RpcId, SessionEvent, WorkflowAgent, WorkflowDetail, WorkflowRun } from '../src/protocol';
import { useWorkspace, type Workspace } from '../src/useWorkspace';
import type { ClaviluxBridge } from '../src/bridge';
import { begin, call, end, gitHubWith, likeABrowser, log, reply, result, statusOf, user, workspaceWith } from './mounted';

const heldPage = vi.hoisted(() => ({ workspace: null as Workspace | null }));
vi.mock('../src/useWorkspace', async original => {
  const actual = await original<typeof import('../src/useWorkspace')>();
  return { ...actual, useWorkspace: () => heldPage.workspace ?? actual.useWorkspace() };
});
vi.mock('../src/useGitHub', async original => ({
  ...await original<object>(), useGitHub: () => gitHubWith(),
}));
vi.mock('../src/useUpdates', () => ({ useUpdates: () => ({ about: null, found: null, asking: false, checkNow: vi.fn() }) }));
vi.mock('../src/useAssistant', async () => {
  const { noAssistant } = await import('./assistantAside');
  return { useAssistant: () => noAssistant };
});
vi.mock('../src/BackgroundMusic', () => ({
  useBackgroundMusic: () => ({ hasTrack: false, muted: false, setMuted: vi.fn() }),
  MusicTitlebar: () => null, MusicSettings: () => null,
}));
vi.mock('../src/StartupVideo', () => ({ StartupVideo: () => null }));

beforeEach(() => {
  likeABrowser();
  heldPage.workspace = null;
  localStorage.clear();
  localStorage.setItem(openingStorageKey, 'seen');
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  localStorage.clear();
});

const usage = { input_tokens: 10, output_tokens: 5, cache_read_tokens: 0, cache_write_tokens: 0 };
const run = (given: Partial<WorkflowRun> = {}): WorkflowRun => ({
  run_id: 'wr-1', session_id: 's-1', call_id: 'workflow-call', name: 'Review changes', description: 'Read the parser',
  status: 'running', held: null, detail: null, started_at: 7000, ended_at: null,
  phases: [{ title: 'Agents', detail: '', total: 1, done: 0, running: 1, failed: 0, queued: 0 }],
  counts: { queued: 0, running: 1, waiting: 0, held: 0, done: 0, failed: 0, skipped: 0, stopped: 0, cached: 0, interrupted: 0 },
  agents: 1, usage, spent: { USD: 1 }, unpriced: [], chain_spent: { USD: 1 }, task_spent: { USD: 1 },
  task_caps: { USD: 40 }, fallback: { limit: 1000000, chain_used: 5, task_used: 5, unknown: false },
  caps: { USD: 20 }, budget: { total: 5000, spent: 5 }, log: ['Starting review', ...Array.from({ length: 8 }, (_, index) => `Step ${index + 1}`)], here: true,
  resumed_from: null, resumed_by: null, script: 'script.py', ...given,
});
const agent = (given: Partial<WorkflowAgent> = {}): WorkflowAgent => ({
  key: 'agent-1', index: 0, label: 'Read parser', phase: null, state: 'running', model: 'local-model',
  session_id: 'child', cwd: '/repo', worktree: null, steps: 1, calls: 1, tool: 'read', doing: 'parser.py',
  queued_at: 7000, started_at: 7100, ended_at: null, usage, spent: { USD: 1 }, result: null, why: null, ...given,
});
const detail = (value: WorkflowRun): WorkflowDetail => ({ run: value, agents: [agent()], log: ['All log lines'], script: 'return "done"', args: {} });
const hello = { protocol: 1, server: { name: 'clavilux', version: '0.1.0' }, cwd: 'F:\\work', commands: [], features: ['workflows'] };
const question = (given: Partial<ApprovalRequest> = {}): ApprovalRequest => ({
  session_id: 'child', call_id: 'child-call', tool: 'powershell', summary: 'Run a check', reason: '', target: 'check', standing: null,
  run_id: 'wr-1', run_name: 'Review changes', parent_session_id: 's-1',
  agent: { key: 'agent-1', label: 'Read parser', phase: null }, run_standing: 'this check', ...given,
});
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}
type Params = Record<string, unknown>;
type Handler = (params: Params) => unknown;

/** A typed RPC peer. A test holds individual answers to exercise actual asynchronous entry points. */
class Service {
  readonly asked: { id: RpcId; method: string; params: Params }[] = [];
  readonly answered: { id: RpcId; result: unknown }[] = [];
  runs = [run()];
  events: SessionEvent[] = log(begin(1), user('Review the parser'), reply('Working on it'), end(1));
  greeting: Omit<typeof hello, 'features'> & { features?: string[] } = hello;
  readonly lines = new Set<(line: string) => void>();
  readonly closes = new Set<(reason: string) => void>();
  readonly shutdowns = new Set<() => void>();
  readonly handlers = new Map<string, Handler>([
    ['initialize', () => this.greeting],
    ['session/open', params => {
      this.tell('session.status', statusOf({ session_id: String(params.session_id ?? 's-1') }));
      return { session_id: params.session_id ?? 's-1', events: this.events.length };
    }],
    ['session/events', () => ({ events: this.events, next: null })],
    ['session/list', () => ({ sessions: [{ id: 's-1', modified_ms: 8000, first_input: 'Review the parser' }] })],
    ['session/skills', () => ({ skills: [] })],
    ['workflow/list', () => ({ runs: this.runs })],
    ['workflow/get', params => detail(this.runs.find(run => run.run_id === params.run_id) ?? run({ run_id: String(params.run_id) }))],
    ['workflow/watch', () => ({})],
    ['workflow/stop', () => ({})],
    ['workflow/pause', () => ({})],
    ['workflow/continue', () => ({})],
    ['workflow/skip', () => ({})],
    ['workflow/steer', () => ({})],
    ['workflow/reprompt', () => ({})],
    ['workflow/agent_events', () => ({ events: [], next: null })],
    ['workflow/resume', () => ({ run_id: 'wr-new' })],
    ['workflow/saved', () => ({ workflows: [] })],
    ['workflow/save', () => ({ path: 'F:/work/.clavilux/workflows/kept.md' })],
    ['session/cancel', () => ({})],
    ['session/command', () => ({ text: '' })],
    ['shutdown', () => ({})],
  ]);
  readonly bridge = {
    platform: 'win32',
    start: vi.fn(async ({ cwd }: { cwd: string }) => ({ mode: 'service' as const, cwd })),
    startChat: vi.fn(async () => ({ mode: 'service' as const, cwd: 'F:\\chat' })),
    stop: vi.fn(async () => {}), keepOpen: vi.fn(async () => {}),
    closeAfterRuns: vi.fn(async () => { this.shutdown(); }),
    toTray: vi.fn(async () => {}),
    send: (line: string) => this.receive(line),
    onLine: (callback: (line: string) => void) => { this.lines.add(callback); return () => { this.lines.delete(callback); }; },
    onClose: (callback: (reason: string) => void) => { this.closes.add(callback); return () => { this.closes.delete(callback); }; },
    onShutdown: (callback: () => void) => { this.shutdowns.add(callback); return () => { this.shutdowns.delete(callback); }; },
    recentProjects: vi.fn(async () => [{ path: 'F:\\next', name: 'next' }]),
    selectFolder: vi.fn(async () => 'F:\\next'), openRecent: vi.fn(async (path: string) => path),
    services: vi.fn(async () => null), serviceTail: vi.fn(async () => []),
    setTheme: vi.fn(async () => {}), setLanguage: vi.fn(async () => {}), notify: vi.fn(async (_message: { title: string; body: string }) => {}),
    themes: { list: vi.fn(async () => ({ themes: [] })), onChanged: () => () => {} },
    listModels: vi.fn(async () => ({ models: [] })),
  };
  of(method: string) { return this.asked.filter(one => one.method === method).map(one => one.params); }
  say(value: unknown) { for (const line of this.lines) line(JSON.stringify(value)); }
  tell(method: string, params: object) { this.say({ jsonrpc: '2.0', method, params }); }
  ask(id: RpcId, params = question()) { this.say({ jsonrpc: '2.0', id, method: 'approval/ask', params }); }
  shutdown() { for (const callback of this.shutdowns) callback(); }
  ended(reason: string) { for (const callback of [...this.closes]) callback(reason); }
  private receive(line: string) {
    const message = JSON.parse(line) as { id: RpcId; method?: string; params?: Params; result?: unknown };
    if (message.method === undefined) { this.answered.push({ id: message.id, result: message.result }); return; }
    const asked = { id: message.id, method: message.method, params: message.params ?? {} };
    this.asked.push(asked);
    const handler = this.handlers.get(asked.method);
    void Promise.resolve().then(() => {
      if (!handler) throw new Error(`Unexpected request ${asked.method}`);
      return handler(asked.params);
    }).then(result => this.say({ jsonrpc: '2.0', id: asked.id, result }), (error: Error) =>
      this.say({ jsonrpc: '2.0', id: asked.id, error: { code: -32000, message: error.message } }));
  }
}
const settled = () => act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); });
async function started(service = new Service()) {
  vi.stubGlobal('clavilux', service.bridge);
  const hook = renderHook(() => useWorkspace());
  await act(async () => { await hook.result.current.openFolder('F:\\work'); });
  return { service, now: () => hook.result.current, unmount: hook.unmount };
}
async function openedApp(service = new Service()) {
  vi.stubGlobal('clavilux', service.bridge);
  render(<App />);
  await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Open a project' })); });
  await settled();
  service.bridge.stop.mockClear();
  return service;
}
const marked = (name: string) => {
  const node = document.querySelector<HTMLElement>(`[data-test="${name}"]`);
  if (!node) throw new Error(`There is no ${name} on the page`);
  return node;
};

describe('workflow RPC state in the workspace', () => {
  it('lists only when the greeting offers workflows and leaves an older service alone', async () => {
    const old = new Service();
    old.greeting = { ...hello, features: undefined };
    const page = await started(old);
    await act(async () => {
      await page.now().listRuns(); await page.now().getRun('wr-1'); await page.now().watchRuns(['wr-1']);
      await page.now().stopRun('wr-1'); await page.now().pauseRun('wr-1'); await page.now().continueRun('wr-1');
      await page.now().skipAgent('wr-1', 'agent'); await page.now().resumeRun('wr-1');
      await page.now().steerAgent('wr-1', 'agent', 'Look.'); await page.now().repromptAgent('wr-1', 'agent', 'Other.');
      expect(await page.now().agentEvents('wr-1', 'agent', 0)).toBeNull();
    });
    expect(old.asked.some(one => one.method.startsWith('workflow/'))).toBe(false);
    expect(page.now().runs).toEqual(emptyRuns);
    page.unmount();
    const modern = await started();
    expect(modern.service.of('workflow/list')).toEqual([{ archived: true }]);
    expect(modern.now().runs.order).toEqual(['wr-1']);
  });

  it('takes agent updates, preserves omitted rows, and refreshes the list after an end', async () => {
    const page = await started();
    act(() => page.service.tell('workflow.update', { run: run(), agents: [agent()] }));
    act(() => page.service.tell('workflow.update', { run: run({ status: 'paused' }) }));
    expect(page.now().runs.rows['wr-1']).toEqual([agent()]);
    act(() => page.service.tell('workflow.update', { run: run(), agents: [] }));
    expect(page.now().runs.rows['wr-1']).toEqual([]);
    page.service.runs = [run({ status: 'completed', ended_at: 9000 })];
    await act(async () => page.service.tell('workflow.done', {
      run_id: 'wr-1', session_id: 's-1', name: 'Review changes', status: 'completed', detail: 'Done',
    }));
    expect(page.service.of('workflow/list')).toHaveLength(2);
    expect(page.now().runs.runs['wr-1'].status).toBe('completed');
    expect(page.now().events).toEqual(page.service.events);
    expect(page.service.of('session/prompt')).toEqual([]);
  });

  it('keeps updates that arrive while a list is in flight and lets only the newest list answer', async () => {
    const page = await started();
    const first = deferred<{ runs: WorkflowRun[] }>();
    const second = deferred<{ runs: WorkflowRun[] }>();
    page.service.handlers.set('workflow/list', () => first.promise);
    let firstAsk!: Promise<void>;
    act(() => { firstAsk = page.now().listRuns(); });
    await settled();
    act(() => page.service.tell('workflow.update', { run: run({ status: 'paused' }), agents: [agent()] }));
    await act(async () => { first.resolve({ runs: [run()] }); await firstAsk; });
    expect(page.now().runs.runs['wr-1'].status).toBe('paused');
    expect(page.now().runs.rows['wr-1']).toEqual([agent()]);
    page.service.handlers.set('workflow/list', () => second.promise);
    let secondAsk!: Promise<void>;
    act(() => { secondAsk = page.now().listRuns(); });
    await settled();
    page.service.handlers.set('workflow/list', () => ({ runs: [run({ run_id: 'latest' })] }));
    await act(async () => { await page.now().listRuns(); second.resolve({ runs: [run()] }); await secondAsk; });
    expect(page.now().runs.order).toEqual(['latest']);
  });

  it('selects the id returned by Resume and sends each action with its exact fields', async () => {
    const page = await started();
    await act(async () => {
      await page.now().getRun('wr-1'); await page.now().watchRuns(['wr-1']);
      await page.now().pauseRun('wr-1'); await page.now().continueRun('wr-1');
      await page.now().continueRun('wr-1', { USD: 30 }); await page.now().skipAgent('wr-1', 'agent-1');
      await page.now().stopRun('wr-1'); await page.now().resumeRun('wr-1');
    });
    expect(page.now().runDetail?.run.run_id).toBe('wr-new');
    expect(page.service.of('workflow/get')).toEqual([{ run_id: 'wr-1' }, { run_id: 'wr-new' }]);
    expect(page.service.of('workflow/watch')).toEqual([{ run_ids: ['wr-1'] }]);
    expect(page.service.of('workflow/pause')).toEqual([{ run_id: 'wr-1' }]);
    expect(page.service.of('workflow/continue')).toEqual([{ run_id: 'wr-1' }, { run_id: 'wr-1', caps: { USD: 30 } }]);
    expect(page.service.of('workflow/skip')).toEqual([{ run_id: 'wr-1', key: 'agent-1' }]);
    expect(page.service.of('workflow/stop')).toEqual([{ run_id: 'wr-1' }]);
    expect(page.service.of('workflow/resume')).toEqual([{ run_id: 'wr-1' }]);
  });

  it('steers, prompts anew, reads an agent and resumes reusing all, each with its exact fields', async () => {
    const page = await started();
    const events = log(begin(1), user('Read the docs.'));
    page.service.handlers.set('workflow/agent_events', () => ({ events, next: null }));
    let read: Awaited<ReturnType<Workspace['agentEvents']>> = null;
    await act(async () => {
      await page.now().steerAgent('wr-1', 'agent-1', 'Look at the tests.');
      await page.now().repromptAgent('wr-1', 'agent-2', 'Review only the docs.');
      read = await page.now().agentEvents('wr-1', 'agent-1', 3);
      await page.now().resumeRun('wr-1', true);
    });
    expect(page.service.of('workflow/steer')).toEqual([{ run_id: 'wr-1', key: 'agent-1', text: 'Look at the tests.' }]);
    expect(page.service.of('workflow/reprompt')).toEqual([{ run_id: 'wr-1', key: 'agent-2', prompt: 'Review only the docs.' }]);
    expect(page.service.of('workflow/agent_events')).toEqual([{ run_id: 'wr-1', key: 'agent-1', from: 3 }]);
    expect(read).toEqual({ events, next: null });
    expect(page.service.of('workflow/resume')).toEqual([{ run_id: 'wr-1', reuse: 'all' }]);
    expect(page.now().runDetail?.run.run_id).toBe('wr-new');
    page.service.handlers.set('workflow/agent_events', () => { throw new Error('The session cannot be read.'); });
    await act(async () => {
      await expect(page.now().agentEvents('wr-1', 'agent-1', 0)).rejects.toThrow('cannot be read');
    });
  });

  it('does not replace a newer selection with an earlier detail answer', async () => {
    const page = await started();
    const first = deferred<WorkflowDetail>();
    page.service.handlers.set('workflow/get', params => params.run_id === 'first' ? first.promise : detail(run({ run_id: 'second' })));
    let waiting!: Promise<void>;
    act(() => { waiting = page.now().getRun('first'); });
    await act(async () => { await page.now().getRun('second'); first.resolve(detail(run({ run_id: 'first' }))); await waiting; });
    expect(page.now().runDetail?.run.run_id).toBe('second');
  });

  it('reports current list and detail errors but ignores a superseded detail error', async () => {
    const page = await started();
    page.service.handlers.set('workflow/list', () => { throw new Error('cannot list'); });
    await act(async () => { await expect(page.now().listRuns()).rejects.toThrow('cannot list'); });
    page.service.handlers.set('workflow/get', () => { throw new Error('cannot read'); });
    await act(async () => { await expect(page.now().getRun('wr-1')).rejects.toThrow('cannot read'); });
    const earlier = deferred<WorkflowDetail>();
    page.service.handlers.set('workflow/get', params => params.run_id === 'earlier' ? earlier.promise : detail(run()));
    let waiting!: Promise<void>;
    act(() => { waiting = page.now().getRun('earlier'); });
    await act(async () => { await page.now().getRun('wr-1'); earlier.reject(new Error('old error')); await waiting; });
    expect(page.now().runDetail?.run.run_id).toBe('wr-1');
  });

  it.each([false, true])('refreshes old detail rows while preserving newer notifications with row updates=%s', async updatedRows => {
    const page = await started();
    act(() => page.service.tell('workflow.update', { run: run(), agents: [agent()] }));
    const pending = deferred<WorkflowDetail>();
    page.service.handlers.set('workflow/get', () => pending.promise);
    let reading!: Promise<void>;
    act(() => { reading = page.now().getRun('wr-1'); });
    const latest = agent({ state: 'waiting', doing: 'Waiting for consent' });
    act(() => page.service.tell('workflow.update', {
      run: run({ status: 'held' }), ...(updatedRows ? { agents: [latest] } : {}),
    }));
    const fromDetail = agent({ state: 'done', result: 'Read the parser' });
    await act(async () => { pending.resolve({ ...detail(run()), agents: [fromDetail] }); await reading; });
    expect(page.now().runs.runs['wr-1'].status).toBe('held');
    expect(page.now().runs.rows['wr-1']).toEqual([updatedRows ? latest : fromDetail]);
  });

  it('does not read a resumed run in a new project when its list refresh outlives the old connection', async () => {
    const service = new Service();
    service.runs = [run({ status: 'stopped' })];
    const page = await started(service);
    const listing = deferred<{ runs: WorkflowRun[] }>();
    service.handlers.set('workflow/list', () => listing.promise);
    let resuming!: Promise<void>;
    act(() => { resuming = page.now().resumeRun('wr-1'); });
    await settled();
    service.handlers.set('workflow/list', () => ({ runs: [] }));
    await act(async () => { await page.now().openFolder('F:\\next'); listing.resolve({ runs: [run({ run_id: 'wr-new' })] }); await resuming; });
    expect(service.of('workflow/get')).toEqual([]);
    expect(page.now().runs.order).toEqual([]);
  });

  it('lists and saves the saved workflows, and runs one through the conversation', async () => {
    const old = new Service();
    old.greeting = { ...hello, features: undefined };
    const before = await started(old);
    await act(async () => { await before.now().listSaved(); });
    // Nothing is there to write the file, so the save fails and is never taken as done.
    await act(async () => {
      await expect(before.now().saveRun('wr-1', 'kept', false, false)).rejects.toThrow('No service of workflows');
    });
    expect(old.asked.some(one => one.method.startsWith('workflow/'))).toBe(false);
    before.unmount();
    const page = await started();
    const saved = [{ name: 'review', description: 'Review.', when_to_use: null, place: 'builtin' as const }];
    page.service.handlers.set('workflow/saved', () => ({ workflows: saved }));
    page.service.handlers.set('session/prompt', () => ({}));
    await act(async () => { await page.now().listSaved(); });
    expect(page.now().savedWorkflows).toEqual(saved);
    await act(async () => { await page.now().saveRun('wr-1', 'kept', true, false); });
    expect(page.service.of('workflow/save')).toEqual([{ run_id: 'wr-1', name: 'kept', home: true, replace: false }]);
    expect(page.service.of('workflow/saved')).toHaveLength(2);
    page.service.handlers.set('workflow/save', () => { throw new Error('A saved workflow kept is there already.'); });
    await expect(page.now().saveRun('wr-1', 'kept', false, false)).rejects.toThrow('is there already');
    expect(page.service.of('workflow/saved')).toHaveLength(2);
    await act(async () => { await page.now().runSaved('builtin:review'); });
    expect(page.service.of('session/prompt')).toEqual([{ text: 'Run the saved workflow builtin:review' }]);
  });

  it('leaves the state intact when Resume is refused', async () => {
    const page = await started();
    page.service.handlers.set('workflow/resume', () => { throw new Error('Run is held elsewhere'); });
    await act(async () => { await expect(page.now().resumeRun('wr-1')).rejects.toThrow('Run is held elsewhere'); });
    expect(page.now().runs.order).toEqual(['wr-1']);
    expect(page.now().runDetail).toBeNull();
  });

  it('keeps workflow questions separate, ordered and alive across conversation changes', async () => {
    const page = await started();
    act(() => {
      page.service.ask(4);
      page.service.ask('4', question({ call_id: 'another' }));
      page.service.ask(8, question({ run_id: undefined, session_id: 's-1' }));
    });
    expect(page.now().runQuestions.map(one => one.requestId)).toEqual([4, '4']);
    expect(page.now().approval?.requestId).toBe(8);
    await act(async () => { await page.now().openSession('s-2'); });
    expect(page.now().runQuestions.map(one => one.requestId)).toEqual([4, '4']);
    expect(page.now().approval).toBeNull();
  });

  it('withdraws exactly one numeric or string question and ignores stale answers immediately', async () => {
    const page = await started();
    act(() => { page.service.ask(4); page.service.ask('4'); });
    const answer = page.now().answerRunQuestion;
    act(() => {
      page.service.tell('approval.withdrawn', { request_id: 4 });
      answer(4, 'allowed-once', true);
      answer('4', 'allowed-once', true);
      answer('4', 'allowed-once', true);
    });
    expect(page.service.answered).toEqual([{ id: '4', result: { outcome: 'allowed-once', remember: 'run' } }]);
    expect(page.now().runQuestions).toEqual([]);
    act(() => {
      page.service.ask(8, question({ run_id: undefined, session_id: 's-1' }));
      page.service.tell('approval.withdrawn', { request_id: '8' });
    });
    expect(page.now().approval?.requestId).toBe(8);
    act(() => {
      page.service.tell('approval.withdrawn', { request_id: 8 });
      page.now().answer(8, 'allowed-once');
    });
    expect(page.now().approval).toBeNull();
    expect(page.service.answered).toHaveLength(1);
  });

  it('can still answer the visible conversation question if opening another task fails', async () => {
    const page = await started();
    act(() => page.service.ask(8, question({ run_id: undefined, session_id: 's-1' })));
    page.service.handlers.set('session/open', () => { throw new Error('cannot open'); });
    await act(async () => { await page.now().openSession('missing'); });
    expect(page.now().approval?.requestId).toBe(8);
    act(() => page.now().answer(8, 'allowed-once', true));
    expect(page.service.answered).toEqual([{ id: 8, result: { outcome: 'allowed-once', remember: true } }]);
    act(() => {
      page.service.tell('approval.withdrawn', { request_id: 8 });
      page.now().answer(8, 'allowed-once');
    });
    expect(page.service.answered).toHaveLength(1);
  });

  it('answers once or rejects without remembering and only remembers an offered run scope', async () => {
    const page = await started();
    act(() => {
      page.service.ask(1); page.service.ask(2); page.service.ask(3, question({ run_standing: null }));
      page.now().answerRunQuestion(1, 'allowed-once', false);
      page.now().answerRunQuestion(2, 'rejected', false);
      page.now().answerRunQuestion(3, 'allowed-once', true);
    });
    expect(page.service.answered).toEqual([
      { id: 1, result: { outcome: 'allowed-once' } }, { id: 2, result: { outcome: 'rejected' } },
      { id: 3, result: { outcome: 'allowed-once' } },
    ]);
  });

  it('removes questions on their decision and run end, and interrupts local runs on disconnect', async () => {
    const page = await started();
    act(() => {
      page.service.ask(1); page.service.ask(2, question({ call_id: 'later' }));
      page.service.tell('session.event', { session_id: 'child', event: { seq: 0, type: 'approval/decided', time: 1, data: { call_id: 'child-call' } } });
    });
    expect(page.now().runQuestions.map(one => one.requestId)).toEqual([2]);
    page.service.runs = [run({ status: 'stopped' })];
    await act(async () => page.service.tell('workflow.done', { run_id: 'wr-1', session_id: 's-1', name: 'Review changes', status: 'stopped', detail: null }));
    expect(page.now().runQuestions).toEqual([]);
    act(() => {
      page.service.tell('workflow.update', { run: run() });
      page.service.tell('workflow.update', { run: run({ run_id: 'remote', here: false }) });
      page.service.ask(3);
      page.service.ended('gone');
    });
    expect(page.now().runs.runs['wr-1'].status).toBe('interrupted');
    expect(page.now().runs.runs.remote.status).toBe('running');
    expect(page.now().runQuestions).toEqual([]);
    await act(async () => { await page.now().openFolder('F:\\next'); });
    expect(page.service.bridge.start).toHaveBeenLastCalledWith({ cwd: 'F:\\next' });
  });
});

describe('leaving a workspace with live workflows', () => {
  it('can explicitly cancel an unanswered initialize even after a native close started waiting', async () => {
    const service = new Service();
    const greeting = deferred<typeof hello>();
    service.handlers.set('initialize', () => greeting.promise);
    vi.stubGlobal('clavilux', service.bridge);
    const hook = renderHook(() => useWorkspace());
    let opening!: Promise<void>;
    act(() => { opening = hook.result.current.openFolder('F:\\work'); });
    await settled();
    act(() => service.shutdown());
    expect(service.bridge.keepOpen).not.toHaveBeenCalled();
    expect(service.bridge.stop).toHaveBeenCalled();
    await act(async () => { await hook.result.current.cancelStart(); await opening; });
    await act(async () => { greeting.resolve(hello); });
    expect(hook.result.current.hasProject).toBe(false);
    expect(hook.result.current.connected).toBe(false);
    expect(hook.result.current.error).toBeNull();
    expect(service.of('workflow/list')).toEqual([]);
    expect(service.of('session/open')).toEqual([]);
    expect(service.bridge.closeAfterRuns).not.toHaveBeenCalled();
  });

  it('protects live runs when cancelling a startup whose workflows are already negotiated', async () => {
    const service = new Service();
    const inventory = deferred<{ runs: WorkflowRun[] }>();
    const session = deferred<{ session_id: string; events: number }>();
    service.handlers.set('workflow/list', () => inventory.promise);
    service.handlers.set('session/open', () => session.promise);
    vi.stubGlobal('clavilux', service.bridge);
    const hook = renderHook(() => useWorkspace());
    let opening!: Promise<void>;
    act(() => { opening = hook.result.current.openFolder('F:\\work'); });
    await settled();
    service.bridge.stop.mockClear();
    let cancelling!: Promise<void>;
    act(() => { cancelling = hook.result.current.cancelStart(); });
    await settled();
    expect(service.bridge.stop).not.toHaveBeenCalled();
    await act(async () => { inventory.resolve({ runs: [run()] }); await cancelling; });
    expect(hook.result.current.askingToClose).toBe('project');
    expect(service.bridge.stop).not.toHaveBeenCalled();
    await act(async () => { await hook.result.current.stopAndContinue(); await opening; });
    expect(service.of('workflow/stop')).toEqual([{ run_id: 'wr-1' }]);
    expect(hook.result.current.hasProject).toBe(false);
    expect(hook.result.current.error).toBeNull();
  });

  it.each(['project', 'chat'] as const)('waits for the initial run inventory before %s navigation', async reason => {
    const service = new Service();
    const inventory = deferred<{ runs: WorkflowRun[] }>();
    service.handlers.set('workflow/list', () => inventory.promise);
    const page = await started(service);
    service.bridge.stop.mockClear();
    expect(page.now().runs.order).toEqual([]);
    let leaving!: Promise<void>;
    act(() => { leaving = reason === 'project' ? page.now().openFolder('F:\\next') : page.now().openChat(); });
    await settled();
    expect(service.bridge.stop).not.toHaveBeenCalled();
    expect(page.now().folder).toBe('F:\\work');
    expect(page.now().chat).toBe(false);
    await act(async () => { inventory.resolve({ runs: [run()] }); await leaving; });
    expect(page.now().askingToClose).toBe(reason);
    expect(service.bridge.stop).not.toHaveBeenCalled();
    expect(service.of('workflow/stop')).toEqual([]);
  });

  it('keeps the project when its initial inventory fails and retries the inventory on the next navigation', async () => {
    const service = new Service();
    const inventory = deferred<{ runs: WorkflowRun[] }>();
    service.handlers.set('workflow/list', () => inventory.promise);
    const page = await started(service);
    service.bridge.stop.mockClear();
    let leaving!: Promise<void>;
    act(() => { leaving = page.now().openChat(); });
    await act(async () => { inventory.reject(new Error('Could not read the run inventory')); await leaving; });
    expect(page.now().error).toBe('Could not read the run inventory');
    expect(page.now().folder).toBe('F:\\work');
    expect(service.bridge.stop).not.toHaveBeenCalled();
    service.handlers.set('workflow/list', () => ({ runs: [run()] }));
    await act(async () => { await page.now().openChat(); });
    expect(service.of('workflow/list')).toHaveLength(2);
    expect(page.now().askingToClose).toBe('chat');
    expect(service.bridge.stop).not.toHaveBeenCalled();
  });

  it('keeps a native close waiting for the first list after initialization before asking about live runs', async () => {
    const service = new Service();
    const greeting = deferred<typeof hello>();
    const inventory = deferred<{ runs: WorkflowRun[] }>();
    service.handlers.set('initialize', () => greeting.promise);
    service.handlers.set('workflow/list', () => inventory.promise);
    vi.stubGlobal('clavilux', service.bridge);
    const hook = renderHook(() => useWorkspace());
    let opening!: Promise<void>;
    act(() => { opening = hook.result.current.openFolder('F:\\work'); });
    await settled();
    await act(async () => { greeting.resolve(hello); await opening; });
    service.bridge.stop.mockClear();
    act(() => service.shutdown());
    expect(service.bridge.keepOpen).toHaveBeenCalledOnce();
    expect(service.of('shutdown')).toEqual([]);
    expect(service.of('workflow/list')).toEqual([{ archived: true }]);
    expect(service.bridge.stop).not.toHaveBeenCalled();
    await act(async () => { inventory.resolve({ runs: [run()] }); });
    expect(hook.result.current.askingToClose).toBe('close');
    expect(service.bridge.closeAfterRuns).not.toHaveBeenCalled();
    expect(service.bridge.stop).not.toHaveBeenCalled();
  });

  it('reports a failed close inventory and can retry then cancel without stopping the service', async () => {
    const service = new Service();
    const inventory = deferred<{ runs: WorkflowRun[] }>();
    service.handlers.set('workflow/list', () => inventory.promise);
    const page = await started(service);
    service.bridge.stop.mockClear();
    act(() => service.shutdown());
    await act(async () => { inventory.reject(new Error('Cannot list runs before closing')); });
    expect(page.now().error).toBe('Cannot list runs before closing');
    expect(page.now().askingToClose).toBeNull();
    expect(service.bridge.closeAfterRuns).not.toHaveBeenCalled();
    expect(service.bridge.stop).not.toHaveBeenCalled();
    service.handlers.set('workflow/list', () => ({ runs: [run()] }));
    await act(async () => service.shutdown());
    expect(service.of('workflow/list')).toHaveLength(2);
    expect(page.now().askingToClose).toBe('close');
    act(() => page.now().cancelClosing());
    await act(async () => { await page.now().stopAndContinue(); });
    expect(page.now().askingToClose).toBeNull();
    expect(service.bridge.closeAfterRuns).not.toHaveBeenCalled();
    expect(service.bridge.stop).not.toHaveBeenCalled();
  });

  it('retries native close normally once the pending inventory proves there are no live runs', async () => {
    const service = new Service();
    const inventory = deferred<{ runs: WorkflowRun[] }>();
    service.handlers.set('workflow/list', () => inventory.promise);
    const page = await started(service);
    service.bridge.stop.mockClear();
    act(() => service.shutdown());
    expect(service.bridge.keepOpen).toHaveBeenCalledOnce();
    expect(service.bridge.stop).not.toHaveBeenCalled();
    await act(async () => { inventory.resolve({ runs: [] }); });
    expect(page.now().askingToClose).toBeNull();
    expect(service.bridge.closeAfterRuns).toHaveBeenCalledOnce();
    expect(service.of('shutdown')).toEqual([{}]);
    expect(service.bridge.stop).toHaveBeenCalledOnce();
  });

  it('can reconnect when the service closes before its first inventory arrives', async () => {
    const service = new Service();
    const inventory = deferred<{ runs: WorkflowRun[] }>();
    service.handlers.set('workflow/list', () => inventory.promise);
    const page = await started(service);
    await act(async () => service.ended('Service ended before listing'));
    service.handlers.set('workflow/list', () => ({ runs: [] }));
    await act(async () => { await page.now().reconnect(); });
    expect(service.bridge.start).toHaveBeenCalledTimes(2);
    expect(page.now().connected).toBe(true);
    expect(page.now().error).toBeNull();
  });

  it('lists a running schedule and export together before leaving the project', async () => {
    const service = new Service();
    service.runs = [];
    const listeners = new Set<(event: object) => void>();
    Object.assign(service.bridge, { engine: {
      onEvent: (listener: (event: object) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    } });
    const page = await started(service);
    await act(async () => {
      service.tell('schedule.started', { id: 'task', name: 'Nightly', session_id: 'scheduled' });
      for (const listener of listeners) listener({ kind: 'notification', method: 'render.queue.progress',
        params: { job: 'job-1', state: 'running', path: 'out.mp4' } });
      await page.now().openFolder('F:\\next');
    });
    expect(page.now().leavingWork).toMatchObject({ schedules: ['Nightly'], exports: ['out.mp4'] });
    act(() => page.now().cancelClosing());
    await act(async () => { await page.now().openChat(); });
    expect(page.now().leavingWork).toMatchObject({ schedules: ['Nightly'], exports: [] });
  });

  it.each(['project', 'chat', 'close'] as const)('asks before %s during a turn without any workflows', async reason => {
    const service = new Service();
    service.runs = [];
    const page = await started(service);
    service.bridge.stop.mockClear();
    act(() => service.tell('session.status', statusOf({ status: 'running' })));
    await act(async () => {
      if (reason === 'project') await page.now().openFolder('F:\\next');
      else if (reason === 'chat') await page.now().openChat();
      else service.shutdown();
    });
    expect(page.now().askingToClose).toBe(reason);
    expect(page.now().leavingWork?.agent).toBe(true);
    expect(service.bridge.stop).not.toHaveBeenCalled();
    if (reason === 'close') expect(service.bridge.keepOpen).toHaveBeenCalledOnce();
    act(() => page.now().cancelClosing());
    expect(page.now().status?.status).toBe('running');
    expect(service.of('shutdown')).toEqual([]);
  });

  it.each(['project', 'chat'] as const)('keeps the service and visible state until %s navigation is confirmed', async reason => {
    const page = await started();
    page.service.bridge.stop.mockClear();
    const before = { folder: page.now().folder, chat: page.now().chat, session: page.now().sessionId, events: page.now().events };
    await act(async () => {
      if (reason === 'project') await page.now().openFolder('F:\\next'); else await page.now().openChat();
    });
    expect(page.now().askingToClose).toBe(reason);
    expect(page.service.bridge.stop).not.toHaveBeenCalled();
    expect({ folder: page.now().folder, chat: page.now().chat, session: page.now().sessionId, events: page.now().events }).toEqual(before);
    act(() => page.now().cancelClosing());
    expect(page.now().askingToClose).toBeNull();
    await act(async () => { await page.now().stopAndContinue(); });
    expect(page.service.of('workflow/stop')).toEqual([]);
    expect(page.service.bridge.stop).not.toHaveBeenCalled();
    expect(page.now().folder).toBe(before.folder);
  });

  it('waits for every local cleanup including runs that started during confirmation and leaves remote runs alone', async () => {
    const page = await started();
    const first = deferred<object>();
    const next = deferred<object>();
    page.service.handlers.set('workflow/stop', params => params.run_id === 'wr-1' ? first.promise : next.promise);
    act(() => page.service.tell('workflow.update', { run: run({ run_id: 'remote', here: false }) }));
    page.service.bridge.stop.mockClear();
    await act(async () => { await page.now().openFolder('F:\\next'); });
    let leaving!: Promise<void>;
    act(() => { leaving = page.now().stopAndContinue(); });
    await settled();
    expect(page.service.of('workflow/stop')).toEqual([{ run_id: 'wr-1' }]);
    act(() => page.service.tell('workflow.update', { run: run({ run_id: 'new-local' }) }));
    await act(async () => { first.resolve({}); });
    await settled();
    expect(page.service.of('workflow/stop')).toEqual([{ run_id: 'wr-1' }, { run_id: 'new-local' }]);
    expect(page.service.bridge.stop).not.toHaveBeenCalled();
    expect(page.now().folder).toBe('F:\\work');
    await act(async () => { next.resolve({}); await leaving; });
    expect(page.service.bridge.start).toHaveBeenLastCalledWith({ cwd: 'F:\\next' });
    expect(page.now().folder).toBe('F:\\next');
    expect(page.now().askingToClose).toBeNull();
  });

  it('does not queue another destination or duplicate stop calls while a confirmation is pending', async () => {
    const page = await started();
    const stopped = deferred<object>();
    page.service.handlers.set('workflow/stop', () => stopped.promise);
    await act(async () => { await page.now().openChat(); await page.now().openFolder('F:\\unwanted'); });
    let leaving!: Promise<void>;
    act(() => { leaving = page.now().stopAndContinue(); });
    await act(async () => { await page.now().stopAndContinue(); await page.now().openFolder('F:\\also-unwanted'); });
    expect(page.service.of('workflow/stop')).toEqual([{ run_id: 'wr-1' }]);
    await act(async () => { stopped.resolve({}); await leaving; });
    expect(page.now().chat).toBe(true);
    expect(page.service.bridge.startChat).toHaveBeenCalledOnce();
    expect(page.service.bridge.start).toHaveBeenCalledTimes(1);
  });

  it('cancels the deferred destination even while cleanup is in flight', async () => {
    const page = await started();
    const stopped = deferred<object>();
    page.service.handlers.set('workflow/stop', () => stopped.promise);
    page.service.bridge.stop.mockClear();
    await act(async () => { await page.now().openChat(); });
    let leaving!: Promise<void>;
    act(() => { leaving = page.now().stopAndContinue(); });
    act(() => page.now().cancelClosing());
    await act(async () => { await page.now().openFolder('F:\\unwanted'); });
    await act(async () => { stopped.resolve({}); await leaving; });
    expect(page.service.bridge.startChat).not.toHaveBeenCalled();
    expect(page.service.bridge.stop).not.toHaveBeenCalled();
    expect(page.now().chat).toBe(false);
    expect(page.service.bridge.start).toHaveBeenCalledTimes(1);
  });

  it('keeps a failed stop retryable and reports the reason without stopping the bridge', async () => {
    const page = await started();
    page.service.handlers.set('workflow/stop', () => { throw new Error('cleanup failed'); });
    page.service.bridge.stop.mockClear();
    await act(async () => { await page.now().openChat(); await page.now().stopAndContinue(); });
    expect(page.now().error).toBe('cleanup failed');
    expect(page.now().askingToClose).toBe('chat');
    expect(page.service.bridge.stop).not.toHaveBeenCalled();
    page.service.handlers.set('workflow/stop', () => ({}));
    await act(async () => { await page.now().stopAndContinue(); });
    expect(page.now().chat).toBe(true);
  });

  it('waits for other cleanups after one stop fails and does not issue another batch in the meantime', async () => {
    const page = await started();
    const other = deferred<object>();
    act(() => page.service.tell('workflow.update', { run: run({ run_id: 'other' }) }));
    page.service.handlers.set('workflow/stop', params => {
      if (params.run_id === 'wr-1') throw new Error('first cleanup failed');
      return other.promise;
    });
    await act(async () => { await page.now().openChat(); });
    let stopping!: Promise<void>;
    act(() => { stopping = page.now().stopAndContinue(); });
    await settled();
    await act(async () => { await page.now().stopAndContinue(); });
    expect(page.service.of('workflow/stop')).toHaveLength(2);
    expect(page.now().error).toBeNull();
    expect(page.service.bridge.startChat).not.toHaveBeenCalled();
    await act(async () => { other.resolve({}); await stopping; });
    expect(page.now().error).toBe('first cleanup failed');
    expect(page.now().askingToClose).toBe('chat');
  });

  it('does not navigate after its page unmounts while cleanup is pending', async () => {
    const page = await started();
    const stopped = deferred<object>();
    page.service.handlers.set('workflow/stop', () => stopped.promise);
    await act(async () => { await page.now().openChat(); });
    let stopping!: Promise<void>;
    act(() => { stopping = page.now().stopAndContinue(); });
    await settled();
    page.unmount();
    await act(async () => { stopped.resolve({}); await stopping; });
    expect(page.service.bridge.startChat).not.toHaveBeenCalled();
  });

  it('continues a pending navigation when every run has ended naturally', async () => {
    const page = await started();
    await act(async () => { await page.now().openChat(); });
    page.service.runs = [run({ status: 'completed' })];
    await act(async () => page.service.tell('workflow.update', { run: page.service.runs[0] }));
    await settled();
    expect(page.now().chat).toBe(true);
    expect(page.service.of('workflow/stop')).toEqual([]);
  });

  it('never stops a run that ended before confirmation and still stops the remaining one', async () => {
    const page = await started();
    act(() => page.service.tell('workflow.update', { run: run({ run_id: 'other' }) }));
    await act(async () => { await page.now().openChat(); });
    act(() => page.service.tell('workflow.update', { run: run({ status: 'completed' }) }));
    await act(async () => { await page.now().stopAndContinue(); });
    expect(page.service.of('workflow/stop')).toEqual([{ run_id: 'other' }]);
  });

  it('needs no guard for ended or remote runs', async () => {
    const service = new Service();
    service.runs = [run({ status: 'stopped' }), run({ run_id: 'remote', here: false })];
    const page = await started(service);
    await act(async () => { await page.now().openChat(); });
    expect(page.now().askingToClose).toBeNull();
    expect(service.bridge.startChat).toHaveBeenCalledOnce();
    expect(service.of('workflow/stop')).toEqual([]);
  });

  it('guards reconnection before discarding its current run state', async () => {
    const page = await started();
    page.service.bridge.stop.mockClear();
    await act(async () => { await page.now().reconnect(); });
    expect(page.now().askingToClose).toBe('restart');
    expect(page.now().runs.order).toEqual(['wr-1']);
    expect(page.service.bridge.stop).not.toHaveBeenCalled();
    await act(async () => { await page.now().stopAndContinue(); });
    expect(page.service.bridge.start).toHaveBeenCalledTimes(2);
  });

  it('keeps the window open, cancels safely, then closes through a second shutdown after cleanup', async () => {
    const page = await started();
    page.service.bridge.stop.mockClear();
    act(() => page.service.shutdown());
    expect(page.now().askingToClose).toBe('close');
    expect(page.service.bridge.keepOpen).toHaveBeenCalledOnce();
    expect(page.service.of('shutdown')).toEqual([]);
    expect(page.service.bridge.stop).not.toHaveBeenCalled();
    act(() => page.now().cancelClosing());
    act(() => page.service.shutdown());
    const stopped = deferred<object>();
    page.service.handlers.set('workflow/stop', () => stopped.promise);
    let closing!: Promise<void>;
    act(() => { closing = page.now().stopAndContinue(); });
    await settled();
    expect(page.service.bridge.closeAfterRuns).not.toHaveBeenCalled();
    await act(async () => { stopped.resolve({}); await closing; });
    expect(page.service.bridge.closeAfterRuns).toHaveBeenCalledOnce();
    expect(page.service.of('shutdown')).toEqual([{}]);
    expect(page.service.bridge.stop).toHaveBeenCalledOnce();
  });

  it('keeps a project destination when a native close arrives during its confirmation', async () => {
    const page = await started();
    await act(async () => { await page.now().openFolder('F:\\next'); });
    act(() => page.service.shutdown());
    expect(page.now().askingToClose).toBe('project');
    expect(page.service.bridge.keepOpen).toHaveBeenCalledOnce();
    await act(async () => { await page.now().stopAndContinue(); });
    expect(page.service.bridge.closeAfterRuns).not.toHaveBeenCalled();
    expect(page.now().folder).toBe('F:\\next');
  });

  it('discards late detail and list responses when another connection takes their place', async () => {
    const page = await started();
    act(() => page.service.tell('workflow.update', { run: run({ status: 'completed' }) }));
    const waiting = deferred<WorkflowDetail>();
    page.service.handlers.set('workflow/get', () => waiting.promise);
    let old!: Promise<void>;
    act(() => { old = page.now().getRun('old').catch(page.now().fail); });
    await settled();
    await act(async () => { await page.now().openFolder('F:\\next'); waiting.resolve(detail(run({ run_id: 'old' }))); await old; });
    expect(page.now().runDetail).toBeNull();
    expect(page.now().error).toBeNull();
  });

  it('does not report old watch or action failures in the next project', async () => {
    const service = new Service();
    service.runs = [run({ status: 'completed' })];
    const page = await started(service);
    const watched = deferred<object>();
    const paused = deferred<object>();
    service.handlers.set('workflow/watch', () => watched.promise);
    service.handlers.set('workflow/pause', () => paused.promise);
    let watch!: Promise<void>;
    let pause!: Promise<void>;
    act(() => {
      watch = page.now().watchRuns(['wr-1']).catch(page.now().fail);
      pause = page.now().pauseRun('wr-1').catch(page.now().fail);
    });
    await settled();
    await act(async () => { await page.now().openFolder('F:\\next'); await Promise.all([watch, pause]); });
    expect(page.now().error).toBeNull();
    expect(page.now().folder).toBe('F:\\next');
  });
});

describe('workflow controls through the actual page', () => {
  it.each(['project', 'chat'] as const)('opens the workflow sheet from the %s button before stopping the service', async reason => {
    const service = await openedApp();
    await act(async () => fireEvent.click(marked(reason === 'project' ? 'open-project' : 'open-chat')));
    await settled();
    const sheet = screen.getByRole('dialog');
    expect(sheet.textContent).toContain(reason === 'project' ? 'Switching projects stops' : 'Opening chat stops');
    expect(service.bridge.stop).not.toHaveBeenCalled();
    fireEvent.click(within(sheet).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(service.bridge.stop).not.toHaveBeenCalled();
    await act(async () => fireEvent.click(marked(reason === 'project' ? 'open-project' : 'open-chat')));
    await settled();
    await act(async () => fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Stop them and continue' })));
    await settled();
    expect(service.of('workflow/stop')).toEqual([{ run_id: 'wr-1' }]);
    expect(service.bridge.stop).toHaveBeenCalled();
    if (reason === 'chat') expect(service.bridge.startChat).toHaveBeenCalledOnce();
    else expect(service.bridge.start).toHaveBeenLastCalledWith({ cwd: 'F:\\next' });
  });

  it('shows the native close sheet, keeps the bridge on cancel and awaits cleanup before confirmed close', async () => {
    const service = await openedApp();
    act(() => service.shutdown());
    expect(screen.getByRole('dialog').textContent).toContain('Closing Clavilux stops');
    fireEvent.click(screen.getByRole('button', { name: 'Keep Clavilux open' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(service.bridge.stop).not.toHaveBeenCalled();
    act(() => service.shutdown());
    const stopping = deferred<object>();
    service.handlers.set('workflow/stop', () => stopping.promise);
    fireEvent.click(screen.getByRole('button', { name: 'Stop them and close' }));
    await settled();
    expect(service.bridge.closeAfterRuns).not.toHaveBeenCalled();
    await act(async () => { stopping.resolve({}); });
    await settled();
    expect(service.bridge.closeAfterRuns).toHaveBeenCalledOnce();
    expect(service.of('shutdown')).toEqual([{}]);
  });

  it('keeps the runs going in the tray from the close sheet, and asks again when Clavilux is quit from the tray', async () => {
    const service = await openedApp();
    act(() => service.shutdown());
    expect(service.bridge.keepOpen).toHaveBeenCalledOnce();
    await act(async () => fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Keep running in the tray' })));
    expect(service.bridge.toTray).toHaveBeenCalledOnce();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(service.of('workflow/stop')).toEqual([]);
    expect(service.bridge.stop).not.toHaveBeenCalled();
    expect(service.bridge.closeAfterRuns).not.toHaveBeenCalled();
    // Quit from the tray: the shell shows the window again through keepOpen, and the sheet asks.
    act(() => service.shutdown());
    expect(service.bridge.keepOpen).toHaveBeenCalledTimes(2);
    expect(screen.getByRole('dialog').textContent).toContain('Closing Clavilux stops');
    fireEvent.click(screen.getByRole('button', { name: 'Keep Clavilux open' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    // A later close of the window asks once more, and closes only once the runs have stopped.
    act(() => service.shutdown());
    expect(service.bridge.keepOpen).toHaveBeenCalledTimes(3);
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Stop them and close' })));
    await settled();
    expect(service.of('workflow/stop')).toEqual([{ run_id: 'wr-1' }]);
    expect(service.bridge.closeAfterRuns).toHaveBeenCalledOnce();
    expect(service.bridge.toTray).toHaveBeenCalledOnce();
  });

  it('opens the third view by its button and shortcut, watches the selected run and follows a resume', async () => {
    const service = await openedApp();
    fireEvent.click(marked('view-workflows'));
    expect(marked('view-workflows').getAttribute('aria-pressed')).toBe('true');
    // The run that is under way is chosen by itself, where none was.
    await settled();
    expect(service.of('workflow/get')).toEqual([{ run_id: 'wr-1' }]);
    expect(service.of('workflow/watch').at(-1)).toEqual({ run_ids: ['wr-1'] });
    expect(screen.getByText('Read parser')).toBeDefined();
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Show up to 200 lines' })));
    expect(screen.getByText('All log lines')).toBeDefined();
    expect(screen.queryByRole('button', { name: 'Show up to 200 lines' })).toBeNull();
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Pause' })));
    expect(service.of('workflow/pause')).toEqual([{ run_id: 'wr-1' }]);
    act(() => service.tell('workflow.update', { run: run({ status: 'paused' }) }));
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Continue' })));
    expect(service.of('workflow/continue')).toEqual([{ run_id: 'wr-1' }]);
    act(() => service.tell('workflow.update', { run: run({ status: 'stopped', here: false }) }));
    service.runs = [run({ run_id: 'wr-new', name: 'Resumed review', resumed_from: 'wr-1' })];
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Resume' })));
    await settled();
    expect(marked('workflow-detail').textContent).toContain('Resumed review');
    expect(service.of('workflow/watch').at(-1)).toEqual({ run_ids: ['wr-new'] });
    fireEvent.keyDown(window, { key: 'J', ctrlKey: true, shiftKey: true });
    await settled();
    expect(marked('view-workflows').getAttribute('aria-pressed')).toBe('false');
    expect(service.of('workflow/watch').at(-1)).toEqual({ run_ids: [] });
    fireEvent.keyDown(window, { key: 'J', metaKey: true, shiftKey: true });
    expect(marked('view-workflows').getAttribute('aria-pressed')).toBe('true');
  });

  it('offers workflows in an empty task, and neither the view nor its key to an old service', async () => {
    const service = new Service();
    service.events = [];
    service.runs = [];
    await openedApp(service);
    fireEvent.click(marked('view-workflows'));
    expect(screen.getByText('No workflow has run in this project yet.')).toBeDefined();
    fireEvent.keyDown(window, { key: 'j', ctrlKey: true, shiftKey: true, repeat: true });
    expect(marked('view-workflows').getAttribute('aria-pressed')).toBe('true');
    fireEvent.keyDown(window, { key: 'j', ctrlKey: true, shiftKey: true, altKey: true });
    expect(marked('view-workflows').getAttribute('aria-pressed')).toBe('true');
    cleanup();
    const old = new Service();
    old.events = [];
    old.greeting = { ...hello, features: [] };
    await openedApp(old);
    expect(document.querySelector('[data-test="view-workflows"]')).toBeNull();
    fireEvent.keyDown(window, { key: 'j', ctrlKey: true, shiftKey: true });
    expect(screen.queryByText('No workflow has run in this project yet.')).toBeNull();
    expect(old.asked.some(one => one.method.startsWith('workflow/'))).toBe(false);
  });

  it('reopens finished agents from fresh details instead of keeping the last running rows', async () => {
    const service = await openedApp();
    act(() => service.tell('workflow.update', { run: run(), agents: [agent()] }));
    fireEvent.click(marked('view-workflows'));
    await act(async () => fireEvent.click(screen.getByRole('button', { name: /Review changes\s*Running/ })));
    expect(marked('workflow-agent').getAttribute('data-state')).toBe('running');
    const finished = run({ status: 'completed', ended_at: 9000 });
    service.runs = [finished];
    service.handlers.set('workflow/get', () => ({
      ...detail(finished), agents: [agent({ state: 'done', result: 'Parser review finished', ended_at: 9000 })],
    }));
    await act(async () => service.tell('workflow.done', {
      run_id: finished.run_id, session_id: finished.session_id, name: finished.name, status: finished.status, detail: null,
    }));
    await act(async () => fireEvent.click(screen.getByRole('button', { name: /Review changes\s*Completed/ })));
    fireEvent.click(within(marked('workflow-tree')).getByRole('button', { name: 'Agents' }));
    expect(marked('workflow-agent').getAttribute('data-state')).toBe('done');
    expect(marked('workflow-agent').textContent).toContain('Parser review finished');
  });

  it('opens spend caps from a conversation card and sends the increased caps from details', async () => {
    const service = new Service();
    service.runs = [run({ status: 'held', held: { why: 'spend', service: null, said: 'At cap', resets_at: null, code: null } })];
    service.events = log(begin(1), user('Review the parser'),
      call('workflow-call', 'workflow', { script: 'META = {"name": "Parser review"}' }),
      ['workflow/started', { call_id: 'workflow-call', run_id: 'wr-1' }], result('workflow-call', 'Started'));
    await openedApp(service);
    expect(screen.getByText('Run a workflow')).toBeDefined();
    expect(screen.getByText('Parser review')).toBeDefined();
    expect(screen.getByRole('img', { name: 'A workflow runs in this task' })).toBeDefined();
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Continue' })));
    await settled();
    expect(service.of('workflow/continue')).toEqual([]);
    fireEvent.change(screen.getByRole('spinbutton', { name: /New spend cap/ }), { target: { value: '45' } });
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Continue with this cap' })));
    expect(service.of('workflow/continue')).toEqual([{ run_id: 'wr-1', caps: { USD: 45 } }]);
  });

  it('keeps workflow result text folded and does not create a second foreground result from done', async () => {
    const service = new Service();
    service.events = log(begin(1), user('Review the parser'), call('workflow-call', 'workflow', { resume: 'old-run' }),
      result('workflow-call', 'The only foreground result'), reply('The review is complete'), end(1),
      user('A background workflow result', 'workflow'));
    await openedApp(service);
    const summary = screen.getByText('Result of a workflow');
    expect(summary.closest('details')?.open).toBe(false);
    fireEvent.click(marked('steps-toggle'));
    expect(screen.getByText('old-run')).toBeDefined();
    service.runs = [run({ status: 'completed' })];
    await act(async () => service.tell('workflow.done', { run_id: 'wr-1', session_id: 's-1', name: 'Review changes', status: 'completed', detail: null }));
    expect(screen.getAllByText('A background workflow result')).toHaveLength(1);
    expect(screen.getAllByText('The only foreground result')).toHaveLength(1);
    expect(service.of('session/prompt')).toEqual([]);
  });

  it('isolates workflow approval keys from the ordinary approval and removes a withdrawn card', async () => {
    vi.useFakeTimers();
    const state = withListed(emptyRuns, [run()]);
    const answer = vi.fn();
    const answerRun = vi.fn();
    const skip = vi.fn(async () => {});
    const workspace = workspaceWith({
      hello, runs: state, runDetail: detail(run()),
      events: log(begin(1), user('Review the parser')),
      approval: { ...question({ run_id: undefined, session_id: 's-1' }), requestId: 9 },
      runQuestions: [{ ...question(), run_id: 'wr-1', requestId: '9' }], answer, answerRunQuestion: answerRun, skipAgent: skip,
    });
    heldPage.workspace = workspace;
    const page = render(<App />);
    fireEvent.click(marked('view-workflows'));
    // Opening the view asks for the saved workflows of the workspace that the tests make.
    expect(workspace.listSaved).toHaveBeenCalled();
    await act(async () => { vi.advanceTimersByTime(501); });
    fireEvent.keyDown(window, { key: 'Enter', ctrlKey: true });
    expect(answer).not.toHaveBeenCalled();
    expect(answerRun).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Allow for this run' }));
    expect(answerRun).toHaveBeenCalledWith('9', 'allowed-once', true);
    heldPage.workspace = { ...workspace, runQuestions: [] };
    page.rerender(<App />);
    expect(screen.queryByRole('button', { name: 'Allow for this run' })).toBeNull();
    fireEvent.keyDown(window, { key: 'Enter', ctrlKey: true });
    expect(answer).toHaveBeenCalledWith(9, 'allowed-once', false);
    expect(workspace.cancel).not.toHaveBeenCalled();
  });

  it('routes Skip from a run question to its agent rather than the conversation turn', async () => {
    const service = await openedApp();
    fireEvent.click(marked('view-workflows'));
    await act(async () => fireEvent.click(screen.getByRole('button', { name: /Review changes\s*Running/ })));
    act(() => service.ask('run-question'));
    const questionCard = document.querySelector<HTMLElement>('.workflow-question');
    expect(questionCard).not.toBeNull();
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(true);
    await act(async () => fireEvent.click(within(questionCard!).getByRole('button', { name: 'Skip' })));
    confirm.mockRestore();
    expect(service.of('workflow/skip')).toEqual([{ run_id: 'wr-1', key: 'agent-1' }]);
    expect(service.of('session/cancel')).toEqual([]);
  });

  it('notifies background transitions and new questions once while the foreground stays quiet', async () => {
    const service = await openedApp();
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    act(() => service.tell('workflow.update', { run: run({ status: 'held' }) }));
    expect(service.bridge.notify).toHaveBeenLastCalledWith({ target: 'workflows', id: 'wr-1', title: 'A workflow waits for you', body: 'Review changes' });
    act(() => service.tell('workflow.update', { run: run({ status: 'held' }) }));
    expect(service.bridge.notify).toHaveBeenCalledTimes(1);
    act(() => { service.ask(4); service.ask('4', question({ target: null, summary: 'Read config' })); });
    expect(service.bridge.notify.mock.calls.slice(1)).toEqual([
      [{ target: 'workflows', id: 'wr-1', title: 'A workflow agent needs your consent', body: 'check' }],
      [{ target: 'workflows', id: 'wr-1', title: 'A workflow agent needs your consent', body: 'Read config' }],
    ]);
    service.runs = [run({ status: 'completed' })];
    await act(async () => service.tell('workflow.done', { run_id: 'wr-1', session_id: 's-1', name: 'Review changes', status: 'completed', detail: null }));
    expect(service.bridge.notify).toHaveBeenLastCalledWith({ target: 'workflows', id: 'wr-1', title: 'A workflow has finished', body: 'Review changes' });
    const count = service.bridge.notify.mock.calls.length;
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    act(() => { service.tell('workflow.update', { run: run() }); service.ask('foreground'); });
    act(() => service.tell('workflow.update', { run: run({ status: 'held' }) }));
    expect(service.bridge.notify).toHaveBeenCalledTimes(count);
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    service.runs = [run({ run_id: 'stopped-run', status: 'stopped' })];
    await act(async () => service.tell('workflow.done', { run_id: 'stopped-run', session_id: 's-1', name: 'Review changes', status: 'stopped', detail: null }));
    expect(service.bridge.notify).toHaveBeenLastCalledWith({ target: 'workflows', id: 'stopped-run', title: 'A workflow has stopped', body: 'Review changes' });
  });

  it('announces a run that starts and ends in one render batch once and never announces an initial historical run', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const service = new Service();
    service.runs = [run({ status: 'completed' })];
    await openedApp(service);
    expect(service.bridge.notify).not.toHaveBeenCalled();
    const done = { run_id: 'quick', session_id: 's-1', name: 'Quick review', status: 'completed', detail: null };
    await act(async () => {
      service.tell('workflow.update', { run: run({ run_id: 'quick', name: 'Quick review' }) });
      service.tell('workflow.done', done);
      service.tell('workflow.done', done);
    });
    expect(service.bridge.notify).toHaveBeenCalledExactlyOnceWith({ target: 'workflows', id: 'quick', title: 'A workflow has finished', body: 'Quick review' });
    await act(async () => service.tell('workflow.done', done));
    expect(service.bridge.notify).toHaveBeenCalledOnce();
  });

  it('consumes only acknowledged notices and clears pending notices on task and project changes', async () => {
    const service = new Service();
    service.runs = [];
    const page = await started(service);
    act(() => {
      service.tell('workflow.done', { run_id: 'one', session_id: 's-1', name: 'First', status: 'completed', detail: null });
      service.tell('workflow.done', { run_id: 'two', session_id: 's-1', name: 'Second', status: 'stopped', detail: null });
    });
    const first = page.now().runNotices[0];
    act(() => page.now().consumeRunNotices(first.id));
    expect(page.now().runNotices.map(notice => notice.name)).toEqual(['Second']);
    await act(async () => { await page.now().openSession('s-2'); });
    expect(page.now().runNotices).toEqual([]);
    act(() => service.tell('workflow.done', { run_id: 'one', session_id: 's-1', name: 'First', status: 'completed', detail: null }));
    expect(page.now().runNotices).toHaveLength(1);
    await act(async () => { await page.now().openFolder('F:\\next'); });
    expect(page.now().runNotices).toEqual([]);
  });

  it('honours the notification setting and does not announce historical completed runs', async () => {
    localStorage.setItem('clavilux-tell-me', 'false');
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const service = await openedApp();
    act(() => { service.ask(1); service.tell('workflow.update', { run: run({ status: 'held' }) }); });
    expect(service.bridge.notify).not.toHaveBeenCalled();
  });

  it('takes a failed action to the existing error banner', async () => {
    const service = await openedApp();
    service.handlers.set('workflow/pause', () => { throw new Error('Cannot pause now'); });
    fireEvent.click(marked('view-workflows'));
    await act(async () => fireEvent.click(screen.getByRole('button', { name: /Review changes\s*Running/ })));
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Pause' })));
    expect(marked('banner-error').textContent).toContain('Cannot pause now');
  });
});

describe('workflow words at the existing tool and effort entry points', () => {
  it.each(['en', 'zh', 'ja'] as const)('uses the %s catalogue for tool verbs, consent and both Ultra descriptions', language => {
    const words = messagesFor(language);
    expect(toolKind('workflow')).toBe('workflow');
    expect(verbOf(words, 'workflow')).toBe(words.label.workflows['Run a workflow']);
    expect(consentOf(words, 'workflow')).toBe(words.hint.workflows['Clavilux wants to run a workflow, in which many agents work on this task at once.']);
    const page = render(<Words.Provider value={words}><WorkflowsAvailable.Provider value>
      <EffortPicker effort="default" efforts={['default', 'max', 'ultra']} choice="free" placement="up" onChoose={vi.fn()} />
    </WorkflowsAvailable.Provider></Words.Provider>);
    fireEvent.click(marked('effort-button'));
    expect(screen.getByText(words.hint.workflows['Ultracode: the most thinking, and a workflow for every task that is more than a question. The slowest and most expensive, and only for this run.'])).toBeDefined();
    page.rerender(<Words.Provider value={words}><WorkflowsAvailable.Provider value>
      <EffortPicker effort="default" efforts={['default', 'ultra']} choice="free" placement="up" onChoose={vi.fn()} />
    </WorkflowsAvailable.Provider></Words.Provider>);
    expect(screen.getByText(words.hint.workflows['Ultracode: a workflow for every task that is more than a question. The service is not asked to think harder. Only for this run.'])).toBeDefined();
  });

  it('leaves Ultra descriptions unchanged when workflows are absent', () => {
    const words = messagesFor('en');
    const page = render(<EffortPicker effort="default" efforts={['default', 'ultra']} choice="free" placement="up" onChoose={vi.fn()} />);
    fireEvent.click(marked('effort-button'));
    expect(screen.getByText(words.hint.effort.notes.ultraTeam)).toBeDefined();
    page.rerender(<EffortPicker effort="default" efforts={['default', 'max', 'ultra']} choice="free" placement="up" onChoose={vi.fn()} />);
    expect(screen.getByText(words.hint.effort.notes.ultra)).toBeDefined();
  });

  it('names an inline script, a file or an explicit resume without inventing a name', () => {
    expect(objectOf({ script: 'META = {"name": "Read changes"}' }, 'workflow')).toBe('Read changes');
    expect(objectOf({ file: 'workflow.py' }, 'workflow')).toBe('workflow.py');
    expect(objectOf({ resume: 'wr-old' }, 'workflow')).toBe('wr-old');
    expect(objectOf({ script: 'return 1' }, 'workflow')).toBe('');
    expect(objectOf(null, 'workflow')).toBe('');
  });
});

const mainSource = readFileSync(new FileURL('../electron/main.cjs', import.meta.url), 'utf8');
/** Evaluate the actual close handlers and their functions, with Electron and timers held by the test. */
function closeShell() {
  const block = (start: string, end: string) => {
    const from = mainSource.indexOf(start);
    const to = mainSource.indexOf(end, from);
    if (from < 0 || to < 0) throw new Error(`Missing shell block ${start}`);
    return mainSource.slice(from, to + end.length);
  };
  const handlers = new Map<string, (event: object) => void | Promise<void>>();
  let nativeClose!: (event: { preventDefault(): void }) => void;
  const frame = { url: 'file:///app/index.html' };
  let destroyed = false;
  let hidden = true;
  const nativeWindow = {
    webContents: { mainFrame: frame, setAudioMuted: vi.fn() },
    isDestroyed: () => destroyed, isMinimized: () => true, restore: vi.fn(),
    show: vi.fn(() => { hidden = false; }), focus: vi.fn(),
    destroy: vi.fn(() => { destroyed = true; }),
    close: () => {
      let prevented = false;
      nativeClose({ preventDefault: () => { prevented = true; } });
      if (!prevented) destroyed = true;
    },
    on: (_name: string, listener: typeof nativeClose) => { nativeClose = listener; },
  };
  const sent: string[] = [];
  const quit = vi.fn();
  const toTray = vi.fn(() => { hidden = true; });
  const stopService = vi.fn(async () => {});
  const stopAssistants = vi.fn(async () => {});
  const context = {
    process: { platform: 'win32' }, window: nativeWindow, indexUrl: frame.url, service: true, pendingServiceOperations: 0, studio: false,
    ipcMain: { handle: (name: string, handler: (event: object) => void | Promise<void>) => { handlers.set(name, handler); } },
    setTimeout, clearTimeout, tell: (channel: string) => { sent.push(channel); },
    anyAssistant: () => true, toTray, stopService, stopAssistants, closeStudio: vi.fn(),
    inStudioTurn: vi.fn(async () => {}), enqueueService: (operation: () => Promise<void>) => operation(),
    app: { quit },
    inspect: (() => ({})) as () => { exiting: boolean; quitting: boolean },
    quitFromTray: (() => {}) as () => void,
  };
  const functions = ['checkSender', 'showWindow', 'quitFromTray', 'finishWindowClose', 'requestWindowClose']
    .map(name => block(`function ${name}(`, '\n}')).join('\n');
  const registration = ['stop', 'keep-open', 'close-after-runs', 'to-tray']
    .map(name => block(`  ipcMain.handle('clavilux:${name}',`, '\n  });')).join('\n');
  runInNewContext(`let pendingTrayHide = null; let exiting = false; let quitting = false; let closeTimer; let wanted = false;\n${functions}\n${registration}\n${block("  window.on('close', (event)", '\n  });')}\ninspect = () => ({ exiting, quitting });`, context);
  const sender = { sender: nativeWindow.webContents, senderFrame: frame };
  const invoke = async (method: string, event: object = sender) => {
    const handler = handlers.get(`clavilux:${method}`);
    if (!handler) throw new Error(`No handler for ${method}`);
    await handler(event);
  };
  return { context, nativeWindow, sent, quit, toTray, stopService, stopAssistants, invoke, hidden: () => hidden, destroyed: () => destroyed };
}

describe('the actual Electron close and preload handlers', () => {
  it('restores a hidden tray window, cancels the close timer and quits after the confirmed second shutdown', async () => {
    vi.useFakeTimers();
    const shell = closeShell();
    expect(shell.hidden()).toBe(true);
    shell.context.quitFromTray();
    expect(shell.sent).toEqual(['clavilux:shutdown']);
    expect(shell.context.inspect()).toEqual({ exiting: true, quitting: true });
    await shell.invoke('keep-open');
    expect(shell.context.inspect()).toEqual({ exiting: false, quitting: false });
    expect(shell.hidden()).toBe(false);
    expect(shell.nativeWindow.restore).toHaveBeenCalledOnce();
    expect(shell.nativeWindow.focus).toHaveBeenCalledOnce();
    expect(shell.nativeWindow.webContents.setAudioMuted).toHaveBeenCalledWith(false);
    await vi.advanceTimersByTimeAsync(2000);
    expect(shell.stopService).not.toHaveBeenCalled();
    expect(shell.destroyed()).toBe(false);
    await shell.invoke('close-after-runs');
    expect(shell.sent).toEqual(['clavilux:shutdown', 'clavilux:shutdown']);
    expect(shell.toTray).not.toHaveBeenCalled();
    await shell.invoke('stop');
    expect(shell.destroyed()).toBe(true);
    expect(shell.stopService).toHaveBeenCalledOnce();
    expect(shell.stopAssistants).toHaveBeenCalledOnce();
    // With an assistant at work, the shell quits once the assistants have been given their time to stop.
    await vi.waitFor(() => expect(shell.quit).toHaveBeenCalledOnce());
    await vi.advanceTimersByTimeAsync(2000);
    expect(shell.stopService).toHaveBeenCalledOnce();
  });

  it.each(['keep-open', 'close-after-runs', 'to-tray'])('refuses %s from another sender or frame without changing close state', async method => {
    vi.useFakeTimers();
    const shell = closeShell();
    await expect(shell.invoke(method, { sender: {}, senderFrame: { url: 'file:///app/index.html' } })).rejects.toThrow('IPC sender');
    await expect(shell.invoke(method, { sender: shell.nativeWindow.webContents, senderFrame: { url: 'file:///app/index.html' } })).rejects.toThrow('IPC sender');
    shell.nativeWindow.webContents.mainFrame.url = 'https://elsewhere.test/';
    await expect(shell.invoke(method)).rejects.toThrow('IPC sender');
    expect(shell.context.inspect()).toEqual({ exiting: false, quitting: false });
    expect(shell.sent).toEqual([]);
    expect(shell.hidden()).toBe(true);
  });

  it('retains ordinary hide-to-tray behaviour after a close is cancelled', async () => {
    vi.useFakeTimers();
    const shell = closeShell();
    shell.context.quitFromTray();
    await shell.invoke('keep-open');
    shell.nativeWindow.close();
    expect(shell.toTray).toHaveBeenCalledOnce();
    expect(shell.destroyed()).toBe(false);
    expect(shell.sent).toHaveLength(1);
  });

  it('keeps runs going in the tray, then shows the window and asks again when quit from the tray', async () => {
    vi.useFakeTimers();
    const shell = closeShell();
    shell.context.anyAssistant = () => false;
    shell.context.quitFromTray();
    await shell.invoke('keep-open');
    expect(shell.hidden()).toBe(false);
    await shell.invoke('to-tray');
    expect(shell.toTray).toHaveBeenCalledOnce();
    expect(shell.hidden()).toBe(true);
    expect(shell.context.inspect()).toEqual({ exiting: false, quitting: false });
    await vi.advanceTimersByTimeAsync(2000);
    expect(shell.stopService).not.toHaveBeenCalled();
    expect(shell.destroyed()).toBe(false);
    // Quitting from the tray never ends a hidden window silently: the page is asked, and shows it.
    shell.context.quitFromTray();
    expect(shell.sent).toEqual(['clavilux:shutdown', 'clavilux:shutdown']);
    expect(shell.context.inspect()).toEqual({ exiting: true, quitting: true });
    expect(shell.destroyed()).toBe(false);
    await shell.invoke('keep-open');
    expect(shell.hidden()).toBe(false);
    expect(shell.context.inspect()).toEqual({ exiting: false, quitting: false });
    // Cancelled there, a normal close of the window asks the page again, as it did before.
    shell.nativeWindow.close();
    expect(shell.sent).toEqual(['clavilux:shutdown', 'clavilux:shutdown', 'clavilux:shutdown']);
    expect(shell.toTray).toHaveBeenCalledOnce();
    expect(shell.destroyed()).toBe(false);
    await vi.advanceTimersByTimeAsync(1800);
    expect(shell.destroyed()).toBe(true);
    expect(shell.stopService).toHaveBeenCalledOnce();
  });

  it('calls off a close that waits when the page puts the window away in the tray', async () => {
    vi.useFakeTimers();
    const shell = closeShell();
    shell.context.quitFromTray();
    expect(shell.context.inspect()).toEqual({ exiting: true, quitting: true });
    await shell.invoke('to-tray');
    expect(shell.context.inspect()).toEqual({ exiting: false, quitting: false });
    await vi.advanceTimersByTimeAsync(2000);
    expect(shell.stopService).not.toHaveBeenCalled();
    expect(shell.destroyed()).toBe(false);
    expect(shell.toTray).toHaveBeenCalledOnce();
  });

  it('keeps the original fallback for an unresponsive renderer', async () => {
    vi.useFakeTimers();
    const shell = closeShell();
    shell.context.quitFromTray();
    await vi.advanceTimersByTimeAsync(1800);
    expect(shell.destroyed()).toBe(true);
    expect(shell.stopService).toHaveBeenCalledOnce();
  });

  it('exposes the new close calls alongside unchanged Studio, Photo and Video routes', async () => {
    const invoked: unknown[][] = [];
    let exposed!: ClaviluxBridge;
    const electron = {
      contextBridge: { exposeInMainWorld: (name: string, value: ClaviluxBridge) => { expect(name).toBe('clavilux'); exposed = value; } },
      ipcRenderer: { invoke: (...args: unknown[]) => { invoked.push(args); return Promise.resolve(); }, on: vi.fn(), removeListener: vi.fn() },
      webUtils: {},
    };
    runInNewContext(readFileSync(new FileURL('../electron/preload.cjs', import.meta.url), 'utf8'), {
      require: (name: string) => { expect(name).toBe('electron'); return electron; }, process: { platform: 'win32' },
    });
    await exposed.keepOpen();
    await exposed.closeAfterRuns();
    await exposed.toTray();
    await exposed.engine.open('F:\\project');
    await exposed.engine.call('photo.analysis', { photo: 'photo' });
    await exposed.engine.importStills({ language: 'zh', album: 'album' });
    expect(exposed.engine.importPhotoFolder).toBeTypeOf('function');
    await exposed.engine.importPhotoFolder!({ language: 'ja', albums: true });
    await exposed.engine.call('video.jobs', {});
    expect(invoked).toEqual([
      ['clavilux:keep-open'], ['clavilux:close-after-runs'], ['clavilux:to-tray'],
      ['clavilux:engine-open', { cwd: 'F:\\project' }],
      ['clavilux:engine-call', { method: 'photo.analysis', params: { photo: 'photo' } }],
      ['clavilux:engine-still-import', { language: 'zh', album: 'album' }],
      ['clavilux:engine-import-photo-folder', { language: 'ja', albums: true }],
      ['clavilux:engine-call', { method: 'video.jobs', params: {} }],
    ]);
  });
});
