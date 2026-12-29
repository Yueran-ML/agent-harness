import { describe, expect, it } from 'vitest';
import {
  emptyRuns, grouped, heldKey, isLive, liveRunsOf, moneyText, nameOfScript, rowsShown,
  runsOfCalls, stateKey, statusKey, withDone, withListed, withUpdate,
} from '../src/app/workflows/runs';
import type {
  RpcMessage, SessionEvent, WorkflowAgent, WorkflowAgentState, WorkflowDetail,
  WorkflowDone, WorkflowHeld, WorkflowRun, WorkflowStatus, WorkflowUpdate,
} from '../src/protocol';
import { createReplayService } from '../src/replay.shared.js';
import { workflowsHintsEn, workflowsLabelsEn } from '../src/messages/workflows';

const usage = { input_tokens: 0, output_tokens: 0, cache_read_tokens: 0, cache_write_tokens: 0 };
function run(id: string, given: Partial<WorkflowRun> = {}): WorkflowRun {
  return {
    run_id: id, session_id: 'parent', call_id: null, name: 'review', description: 'Review changes',
    status: 'running', held: null, detail: null, started_at: 1000, ended_at: null,
    phases: [], counts: { queued: 0, running: 0, waiting: 0, held: 0, done: 0, failed: 0, skipped: 0, stopped: 0, cached: 0, interrupted: 0 },
    agents: 0, usage, spent: {}, unpriced: [], caps: { USD: 20 },
    chain_spent: {}, task_spent: {}, task_caps: { USD: 20 },
    fallback: { limit: 1000000, chain_used: 0, task_used: 0, unknown: false },
    budget: { total: null, spent: 0 }, log: [], here: true,
    resumed_from: null, resumed_by: null, script: 'run/script.py', ...given,
  };
}
function row(state: WorkflowAgentState, phase: string | null = null): WorkflowAgent {
  return {
    key: state, index: 1, label: state, phase, state, model: null, session_id: null, cwd: null,
    worktree: null, steps: 0, calls: 0, tool: null, doing: null, queued_at: 1000,
    started_at: null, ended_at: null, usage, spent: {}, result: null, why: null,
  };
}
const done = (run_id: string): WorkflowDone => ({ run_id, session_id: 'parent', name: 'review', status: 'completed', detail: null });

describe('the project run list', () => {
  it('keeps listed rows and drops runs no longer listed without mutating earlier state', () => {
    const before = withUpdate(withUpdate(emptyRuns, { run: run('one'), agents: [row('done')] }),
      { run: run('two'), agents: [row('running')] });
    const next = withListed(before, [run('three'), run('one', { status: 'completed' })]);
    expect(next.order).toEqual(['three', 'one']);
    expect(Object.keys(next.runs)).toEqual(['three', 'one']);
    expect(next.rows).toEqual({ one: [row('done')] });
    expect(before.order).toEqual(['two', 'one']);
    expect(before.runs.one.status).toBe('running');
    expect(withListed(next, [])).toEqual(emptyRuns);
  });

  it('inserts a new run first, keeps known order and distinguishes missing from empty rows', () => {
    const first = withUpdate(emptyRuns, { run: run('one'), agents: [row('queued')] });
    const second = withUpdate(first, { run: run('two') });
    const updated = withUpdate(second, { run: run('one', { status: 'paused' }) });
    expect(updated.order).toEqual(['two', 'one']);
    expect(updated.rows.one).toEqual([row('queued')]);
    expect(withUpdate(updated, { run: run('one'), agents: [] }).rows.one).toEqual([]);
    expect(first.runs.one.status).toBe('running');
    expect(emptyRuns).toEqual({ runs: {}, rows: {}, order: [] });
  });

  it('uses a done notice without inventing counts or timestamps and ignores an unknown run', () => {
    const before = withUpdate(emptyRuns, { run: run('one') });
    expect(withDone(before, done('absent'))).toBe(before);
    const next = withDone(before, { ...done('one'), detail: 'Finished' });
    expect(next.runs.one.status).toBe('completed');
    expect(next.runs.one.detail).toBe('Finished');
    expect(next.runs.one.ended_at).toBeNull();
    expect(next.runs.one.counts).toBe(before.runs.one.counts);
  });

  it('finds live runs only for the specified conversation in list order', () => {
    const state = withListed(emptyRuns, [run('a'), run('b', { session_id: 'other' }), run('c', { status: 'completed' }), run('d', { status: 'held' })]);
    expect(liveRunsOf(state, 'parent').map(value => value.run_id)).toEqual(['a', 'd']);
    const live: WorkflowStatus[] = ['starting', 'running', 'paused', 'held', 'stopping'];
    const ended: WorkflowStatus[] = ['completed', 'completed-with-failures', 'failed', 'stopped', 'interrupted'];
    expect(live.every(status => isLive(run('a', { status })))).toBe(true);
    expect(ended.some(status => isLive(run('a', { status })))).toBe(false);
    for (const status of [...live, ...ended]) expect(workflowsLabelsEn[statusKey(status)]).toBeTruthy();
  });

  it('finds workflow call links only in valid started events, including arbitrary call ids', () => {
    const events: SessionEvent[] = [
      { seq: 0, time: 0, type: 'tool/call', data: { call_id: 'wrong', run_id: 'wrong' } },
      { seq: 1, time: 1, type: 'workflow/started', data: { call_id: 'call-1', run_id: 'one' } },
      { seq: 2, time: 2, type: 'workflow/started', data: { call_id: null, run_id: 'one' } },
      { seq: 3, time: 3, type: 'workflow/started', data: { call_id: 'call-2' } },
      { seq: 4, time: 4, type: 'workflow/started', data: { call_id: '__proto__', run_id: 'two' } },
    ];
    const found = runsOfCalls(events);
    expect(Object.entries(found)).toEqual([['call-1', 'one'], ['__proto__', 'two']]);
  });
});

describe('rows and words', () => {
  const states: WorkflowAgentState[] = ['queued', 'starting', 'running', 'waiting', 'held', 'done', 'failed', 'skipped', 'stopped', 'cached', 'interrupted'];
  const rows = states.map(state => row(state));
  it('filters running, questions and failures while keeping display order', () => {
    expect(rowsShown(rows, 'all')).toBe(rows);
    expect(rowsShown(rows, 'running').map(value => value.state)).toEqual(['starting', 'running']);
    expect(rowsShown(rows, 'waiting').map(value => value.state)).toEqual(['waiting', 'held']);
    expect(rowsShown(rows, 'failed').map(value => value.state)).toEqual(['failed', 'interrupted']);
    for (const state of states) expect(workflowsLabelsEn[stateKey(state)]).toBeTruthy();
  });

  it('keeps the server phase order, empty declared phases and unphased Agents', () => {
    const phases = ['Find', 'Verify', 'Agents'].map(title => ({ title, detail: title, total: 1, done: 0, running: 1, failed: 0, queued: 0 }));
    const given = [row('running', 'Find'), row('done')];
    expect(grouped(run('one', { phases }), given)).toEqual([
      { phase: phases[0], rows: [given[0]] }, { phase: phases[1], rows: [] },
      { phase: phases[2], rows: [given[1]] },
    ]);
  });

  it('says money in the same currency order and precision as the Python view', () => {
    expect(moneyText({ USD: 1.234, CNY: 4.5, EUR: 3, GBP: 0 })).toBe('CNY 4.50 + €3.00 + 0.00 GBP + $1.23');
    expect(moneyText({})).toBe('');
  });

  it('distinguishes credit, usage, rate and spend holds', () => {
    const held: WorkflowHeld = { why: 'limit', code: 'QUOTA', service: 'test', said: '', resets_at: null };
    expect(heldKey(held)).toContain('no credit');
    expect(heldKey({ ...held, code: 'USAGE_LIMIT' })).toContain('usage limit');
    expect(heldKey({ ...held, code: null })).toContain('usage limit');
    expect(heldKey({ ...held, why: 'rate' })).toContain('too many');
    expect(heldKey({ ...held, why: 'spend' })).toContain('spent its cap');
    for (const why of ['limit', 'rate', 'spend'] as const) expect(workflowsHintsEn[heldKey({ ...held, why })]).toBeTruthy();
  });

  it('reads only a bounded unescaped double-quoted preview name', () => {
    expect(nameOfScript('META = {"name": "review"}')).toBe('review');
    expect(nameOfScript(`{"name": "${'a'.repeat(64)}"}`)).toHaveLength(64);
    expect(nameOfScript(`{"name": "${'a'.repeat(65)}"}`)).toBeNull();
    expect(nameOfScript('{"name": "a\\b"}')).toBeNull();
    expect(nameOfScript("{'name': 'review'}")).toBeNull();
    expect(nameOfScript(null)).toBeNull();
    expect(nameOfScript({ name: 'review' })).toBeNull();
  });
});

describe('the replay peer workflow protocol', () => {
  it('serves list, details, watch and controls before a conversation is opened', async () => {
    const received: RpcMessage[] = [];
    const peer = createReplayService((message: RpcMessage) => received.push(message), { delayMs: 0 });
    let nextId = 0;
    async function ask<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
      const id = ++nextId;
      await peer.receive({ jsonrpc: '2.0', id, method, params });
      const answer = received.find(message => 'id' in message && message.id === id);
      if (!answer || !('result' in answer)) throw new Error(`No result for ${method}`);
      return answer.result as T;
    }
    try {
      expect((await ask<{ features: string[] }>('initialize', { protocol: 1 })).features).toEqual(['workflows']);
      const listed = await ask<{ runs: WorkflowRun[] }>('workflow/list');
      expect(listed.runs.map(value => value.status)).toEqual(['running', 'completed']);
      for (const sample of listed.runs) {
        const detail = await ask<WorkflowDetail>('workflow/get', { run_id: sample.run_id });
        expect(detail.run).toEqual(sample);
        expect(detail.agents).toHaveLength(1);
        expect(detail.run.fallback).toEqual({ limit: 1000000, chain_used: 0, task_used: 0, unknown: false });
        expect(nameOfScript(detail.script)).toBe('demo-review');
        expect(detail.args).toBeNull();
      }
      await ask('workflow/watch', { run_ids: [] });
      expect(received.filter(message => 'method' in message && message.method === 'workflow.update')).toEqual([]);
      await ask('workflow/watch', { run_ids: [listed.runs[0].run_id] });
      const update = received.find(message => 'method' in message && message.method === 'workflow.update');
      expect(update && 'params' in update ? update.params as unknown as WorkflowUpdate : null)
        .toMatchObject({ run: listed.runs[0], agents: [{ state: 'running' }] });
      for (const method of ['stop', 'pause', 'continue', 'skip']) {
        expect(await ask(`workflow/${method}`, { run_id: listed.runs[0].run_id })).toEqual({});
      }
      const resumed = await ask<{ run_id: string }>('workflow/resume', { run_id: listed.runs[1].run_id });
      expect(resumed.run_id).toMatch(/^wr-\d{8}T\d{6}-[a-f0-9]{8}$/);
      expect(resumed.run_id).not.toBe(listed.runs[1].run_id);
      const id = ++nextId;
      await peer.receive({ jsonrpc: '2.0', id, method: 'workflow/get', params: { run_id: 'missing' } });
      expect(received.find(message => 'id' in message && message.id === id)).toMatchObject({ error: { code: 1006 } });
    } finally { peer.close(); }
  });

  it('takes words and a new prompt for an agent of its running run and gives an agent no events, as the service does', async () => {
    const received: RpcMessage[] = [];
    const peer = createReplayService((message: RpcMessage) => received.push(message), { delayMs: 0 });
    let nextId = 0;
    async function answer(method: string, params: Record<string, unknown> = {}): Promise<RpcMessage | undefined> {
      const id = ++nextId;
      await peer.receive({ jsonrpc: '2.0', id, method, params });
      return received.find(message => 'id' in message && message.id === id);
    }
    try {
      await answer('initialize', { protocol: 1 });
      // A conversation is open in the app, so a method the peer did not know would be refused as unknown.
      await answer('session/open', { session_id: 'recorded-deepseek-fix' });
      const listed = await answer('workflow/list');
      const runs = (listed && 'result' in listed ? listed.result : { runs: [] }) as { runs: WorkflowRun[] };
      const running = runs.runs[0];
      expect(running).toMatchObject({ status: 'running', here: true });
      const got = await answer('workflow/get', { run_id: running.run_id });
      const key = (got && 'result' in got ? got.result as WorkflowDetail : null)?.agents[0].key;
      expect(key).toBe('v1:demo#1');
      expect(await answer('workflow/steer', { run_id: running.run_id, key, text: 'Look at the tests too.' }))
        .toEqual({ jsonrpc: '2.0', id: nextId, result: {} });
      expect(await answer('workflow/reprompt', { run_id: running.run_id, key, prompt: 'Review only the parser.' }))
        .toEqual({ jsonrpc: '2.0', id: nextId, result: {} });
      expect(await answer('workflow/agent_events', { run_id: running.run_id, key, from: 0 }))
        .toEqual({ jsonrpc: '2.0', id: nextId, result: { events: [], next: null } });
      // What the service refuses, the peer refuses too.
      expect(await answer('workflow/steer', { run_id: running.run_id, key, text: '  ' })).toMatchObject({ error: { code: -32602 } });
      expect(await answer('workflow/reprompt', { run_id: running.run_id, key })).toMatchObject({ error: { code: -32602 } });
      expect(await answer('workflow/agent_events', { run_id: 'missing', key, from: 0 })).toMatchObject({ error: { code: 1006 } });
      expect(await answer('workflow/agent_events', { run_id: running.run_id, key, from: -1 })).toMatchObject({ error: { code: -32602 } });
      expect(received.some(message => 'error' in message && /There is no workflow\//.test(message.error.message))).toBe(false);
    } finally { peer.close(); }
  });
});
