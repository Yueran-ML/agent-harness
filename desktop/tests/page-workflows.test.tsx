// @vitest-environment jsdom
import { readFileSync } from 'node:fs';
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { CloseRuns } from '../src/app/workflows/CloseRuns';
import { RunCard } from '../src/app/workflows/RunCard';
import { RunTree } from '../src/app/workflows/RunTree';
import { savedName, validSavedName, WorkflowsView } from '../src/app/workflows/WorkflowsView';
import { emptyRuns, stateKey, statusKey, withListed, type WorkflowsViewProps } from '../src/app/workflows/runs';
import { messagesFor } from '../src/i18n';
import type { SavedWorkflow, WorkflowAgent, WorkflowAgentState, WorkflowDetail, WorkflowRun, WorkflowStatus } from '../src/protocol';
import { begin, likeABrowser, log, user } from './mounted';
import { blockOf } from './stylesheet';

// Design bounds, not benchmark measurements: 1000 agents must keep fewer than
// 40 agent elements mounted in the unmeasured 600px viewport, including overscan.
const bounds = { agents: 1000, mounted: 40 } as const;
const usage = { input_tokens: 100, output_tokens: 20, cache_read_tokens: 0, cache_write_tokens: 0 };
const run = (given: Partial<WorkflowRun> = {}): WorkflowRun => ({
  run_id: 'run', session_id: 'parent', call_id: 'call', name: 'Review changes', description: 'Look at the parser',
  status: 'running', held: null, detail: null, started_at: 7000, ended_at: null,
  phases: [{ title: 'Review', detail: 'Read and check', total: 3, done: 1, running: 1, failed: 1, queued: 0 }],
  counts: { queued: 0, running: 1, waiting: 1, held: 0, done: 1, failed: 1, skipped: 0, stopped: 0, cached: 0, interrupted: 0 },
  agents: 3, usage, spent: { USD: 1.25 }, unpriced: [], chain_spent: { USD: 2 }, task_spent: { USD: 3 },
  task_caps: { USD: 40 }, fallback: { limit: 1000000, chain_used: 300, task_used: 400, unknown: false },
  caps: { USD: 20 }, budget: { total: 5000, spent: 120 }, log: ['A finding'], here: true,
  resumed_from: null, resumed_by: null, script: 'workflow/script.py', ...given,
});
const row = (state: WorkflowAgentState, given: Partial<WorkflowAgent> = {}): WorkflowAgent => ({
  key: state, index: 1, label: `Agent ${state}`, phase: 'Review', state,
  model: 'local-model', session_id: 'child', cwd: '/repo', worktree: null,
  steps: 2, calls: 3, tool: null, doing: null, queued_at: 6000,
  started_at: 8000, ended_at: null, usage, spent: { USD: 0.5 }, result: null, why: null, ...given,
});
const detail = (value: WorkflowRun, agents: WorkflowAgent[] = []): WorkflowDetail => ({
  run: value, agents, log: ['First log', ...value.log], script: 'return "actual script"', args: {},
});
const actions = () => ({ onOpen: vi.fn(), onStop: vi.fn(), onPause: vi.fn(), onContinue: vi.fn(), onResume: vi.fn(), onSkip: vi.fn(), onAnswer: vi.fn() });
const viewProps = (value = run(), given: Partial<WorkflowsViewProps> = {}): WorkflowsViewProps => ({
  state: withListed(emptyRuns, [value]), detail: detail(value, [row('running')]),
  questions: [], tasks: { parent: 'Review the parser' }, ...actions(), ...given,
});
const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string): HTMLElement => {
  const found = marked(name);
  if (found.length !== 1) throw new Error(`Expected one ${name}, got ${found.length}`);
  return found[0];
};
const labels = messagesFor('en').label.workflows;
beforeEach(() => { likeABrowser(); vi.useFakeTimers(); vi.setSystemTime(10000); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.unstubAllGlobals(); });

describe('a workflow card in a conversation', () => {
  it.each(['en', 'zh', 'ja'])('shows phase progress, counts, cost and elapsed time in %s', language => {
    const words = messagesFor(language);
    const calls = actions();
    render(<Words.Provider value={words}><RunCard run={run()} {...calls} /></Words.Provider>);
    const card = one('workflow-card');
    expect(card.textContent).toContain('Review changes');
    expect(card.textContent).toContain(`${words.label.workflows.Running} 1`);
    expect(card.textContent).toContain(`${words.label.workflows['Waiting for you']} 1`);
    expect(card.textContent).toContain(`${words.label.workflows.Failed} 1`);
    expect(card.textContent).toContain('$1.25');
    expect(card.textContent).toContain(words.duration(3));
    const progress = screen.getByRole('progressbar');
    expect(progress.getAttribute('aria-valuemax')).toBe('3');
    expect(progress.getAttribute('aria-valuenow')).toBe('1');
    expect(card.querySelector('.workflow-bar-running')?.getAttribute('style')).toContain('33.333');
    expect(card.querySelector('.workflow-bar-failed')?.getAttribute('style')).toContain('33.333');
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows.Open }));
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows.Stop }));
    expect(calls.onOpen).toHaveBeenCalledExactlyOnceWith('run');
    expect(calls.onStop).toHaveBeenCalledExactlyOnceWith('run');
  });

  it.each<WorkflowStatus>(['starting', 'running', 'paused', 'held', 'stopping', 'completed', 'completed-with-failures', 'failed', 'stopped', 'interrupted'])(
    'labels %s and only offers its applicable local controls', status => {
      render(<RunCard run={run({ status })} {...actions()} />);
      expect(one('workflow-card').querySelector('.workflow-status')?.textContent).toBe(labels[statusKey(status)]);
      expect(screen.queryByRole('button', { name: 'Stop' }) !== null).toBe(['starting', 'running', 'paused', 'held'].includes(status));
      expect(screen.queryByRole('button', { name: 'Continue' }) !== null).toBe(['paused', 'held'].includes(status));
    },
  );

  it('offers Continue on a local hold and only Open for a live run owned elsewhere', () => {
    const calls = actions();
    const value = run({ status: 'held', held: { why: 'limit', service: 'model', said: 'limit', resets_at: null, code: 'USAGE_LIMIT' } });
    const view = render(<RunCard run={value} {...calls} />);
    expect(screen.getByRole('status').textContent).toContain('usage limit');
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    expect(calls.onContinue).toHaveBeenCalledExactlyOnceWith('run');
    view.rerender(<RunCard run={{ ...value, here: false }} {...calls} />);
    expect(screen.getAllByRole('button').map(button => button.textContent)).toEqual(['Open']);
  });

  it('updates a live duration and stops its clock at the recorded end', () => {
    const calls = actions();
    const view = render(<RunCard run={run()} {...calls} />);
    act(() => vi.advanceTimersByTime(2000));
    expect(one('workflow-card').textContent).toContain('Took 5 s');
    view.rerender(<RunCard run={run({ status: 'completed', ended_at: 9000, spent: {}, phases: [] })} {...calls} />);
    act(() => vi.advanceTimersByTime(10000));
    expect(one('workflow-card').textContent).toContain('Took 2 s');
    expect(one('workflow-card').textContent).toContain('Cost —');
    expect(screen.queryByRole('progressbar')).toBeNull();
  });

  it('handles a phase with no agents without an invalid progress value', () => {
    render(<RunCard run={run({ phases: [{ title: 'Agents', detail: '', total: 0, done: 0, running: 0, failed: 0, queued: 0 }] })} {...actions()} />);
    expect(screen.getByRole('progressbar').getAttribute('aria-valuetext')).toBe('0/0');
    expect(document.querySelector('.workflow-bar-done')?.getAttribute('style')).toContain('0%');
  });
});

describe('the tree of a workflow', () => {
  it('shows row facts, results, reasons and the current action with a narrowly scoped Skip', () => {
    const skip = vi.fn();
    const rows = [row('running', { tool: 'read', doing: 'parser.py', worktree: '/repo/.clavilux/worktrees/one', result: 'Answer', why: 'Explanation' }), row('queued', { started_at: null, model: null, spent: {} }), row('failed', { ended_at: 9000, why: 'Could not read' })];
    render(<RunTree run={run()} rows={rows} onSkip={skip} />);
    const agents = marked('workflow-agent');
    expect(agents).toHaveLength(3);
    expect(agents[0].textContent).toContain('Model: local-model');
    expect(agents[0].textContent).toContain('Steps: 2');
    expect(agents[0].textContent).toContain('Calls: 3');
    expect(agents[0].textContent).toContain('100 in · 20 out');
    expect(agents[0].textContent).toContain('Cost: $0.50');
    expect(agents[0].textContent).toContain('read · parser.py');
    expect(agents[0].textContent).toContain('Worktree: /repo/.clavilux/worktrees/one');
    expect(agents[0].textContent).toContain('Result: Answer');
    expect(agents[0].textContent).toContain('Why: Explanation');
    expect(agents[1].textContent).toContain('Nothing is shown for this agent yet.');
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValue(true);
    fireEvent.click(within(agents[0]).getByRole('button', { name: 'Skip' }));
    expect(skip).not.toHaveBeenCalled();
    fireEvent.click(within(agents[0]).getByRole('button', { name: 'Skip' }));
    fireEvent.click(within(agents[1]).getByRole('button', { name: 'Skip' }));
    expect(skip.mock.calls).toEqual([['run', 'running'], ['run', 'queued']]);
    confirm.mockRestore();
    expect(within(agents[2]).queryByRole('button', { name: 'Skip' })).toBeNull();
  });

  it('counts what an agent read with what came from the cache and was written to it, as the trace of a conversation does', () => {
    render(<RunTree run={run()} rows={[row('running', { usage: { input_tokens: 100, output_tokens: 1500, cache_read_tokens: 2000, cache_write_tokens: 400 } })]}
      onSkip={vi.fn()} />);
    expect(one('workflow-agent').textContent).toContain('2.5K in · 1.5K out');
  });

  it.each(['en', 'zh', 'ja'])('filters running, failed and waiting agents and resets to all in %s', language => {
    const words = messagesFor(language);
    const rows = [row('running'), row('starting'), row('failed'), row('interrupted'), row('waiting'), row('held')];
    render(<Words.Provider value={words}><RunTree run={run()} rows={rows} onSkip={vi.fn()} /></Words.Provider>);
    const states = () => marked('workflow-agent').map(agent => agent.dataset.state);
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Only running'] }));
    expect(states()).toEqual(['running', 'starting']);
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Only failed'] }));
    expect(states()).toEqual(['failed', 'interrupted']);
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Only waiting for you'] }));
    expect(states()).toEqual(['waiting', 'held']);
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows.All }));
    expect(screen.getByRole('button', { name: words.label.workflows.All }).getAttribute('aria-pressed')).toBe('true');
    expect(states()).toContain('running');
  });

  it.each<WorkflowAgentState>(['queued', 'starting', 'running', 'waiting', 'held', 'done', 'failed', 'skipped', 'stopped', 'cached', 'interrupted'])(
    'labels %s and opens a finished phase only when asked', state => {
      render(<RunTree run={run()} rows={[row(state)]} onSkip={vi.fn()} />);
      const phase = screen.getByRole('button', { name: 'Review' });
      const finished = ['done', 'failed', 'skipped', 'stopped', 'cached', 'interrupted'].includes(state);
      expect(phase.getAttribute('aria-expanded')).toBe(String(!finished));
      if (finished) { expect(marked('workflow-agent')).toHaveLength(0); fireEvent.click(phase); }
      expect(one('workflow-agent').querySelector('.workflow-status')?.textContent).toBe(labels[stateKey(state)]);
      fireEvent.click(phase);
      expect(marked('workflow-agent')).toHaveLength(0);
    },
  );

  it('preserves phase order, includes unphased agents and hides empty filtered phases', () => {
    const value = run({ phases: [
      { title: 'Later', detail: '', total: 1, done: 0, running: 0, failed: 0, queued: 1 },
      { title: 'Agents', detail: '', total: 1, done: 0, running: 1, failed: 0, queued: 0 },
    ] });
    render(<RunTree run={value} rows={[row('running', { phase: null }), row('queued', { phase: 'Later' })]} onSkip={vi.fn()} />);
    expect(marked('workflow-phase').map(phase => phase.querySelector('strong')?.textContent)).toEqual(['Later', 'Agents']);
    expect(marked('workflow-agent').map(agent => agent.dataset.key)).toEqual(['queued', 'running']);
    fireEvent.click(screen.getByRole('button', { name: 'Only failed' }));
    expect(marked('workflow-phase')).toHaveLength(0);
    expect(marked('workflow-agent')).toHaveLength(0);
  });

  it('windowing keeps a thousand agents cheap and scrolling reaches the last agent', () => {
    const rows = Array.from({ length: bounds.agents }, (_, index) => row('running', { key: `key-${index}`, index, label: `Reader ${index}` }));
    const view = render(<RunTree run={run()} rows={rows} onSkip={vi.fn()} />);
    expect(marked('workflow-agent').length).toBeGreaterThan(0);
    expect(marked('workflow-agent').length).toBeLessThan(bounds.mounted);
    expect(screen.getByText('Reader 0')).toBeTruthy();
    const viewport = one('workflow-tree-window');
    fireEvent.scroll(viewport, { target: { scrollTop: parseFloat(viewport.querySelector<HTMLElement>('.workflow-tree-space')!.style.height) - 600 } });
    expect(screen.getByText('Reader 999')).toBeTruthy();
    expect(screen.queryByText('Reader 0')).toBeNull();
    expect(marked('workflow-agent').length).toBeLessThan(bounds.mounted);
    fireEvent.click(screen.getByRole('button', { name: 'Only failed' }));
    expect(viewport.scrollTop).toBe(0);
    expect(marked('workflow-agent')).toHaveLength(0);
    view.rerender(<RunTree run={run({ run_id: 'second' })} rows={[row('queued')]} onSkip={vi.fn()} />);
    expect(screen.getByRole('button', { name: 'All' }).getAttribute('aria-pressed')).toBe('true');
    expect(marked('workflow-agent')).toHaveLength(1);
  });

  it.each([{ here: false }, { status: 'completed' as const }, { status: 'stopping' as const }])(
    'does not skip agents without a live controllable run: %j', given => {
      render(<RunTree run={run(given)} rows={[row('running'), row('queued')]} onSkip={vi.fn()} />);
      expect(screen.queryByRole('button', { name: 'Skip' })).toBeNull();
    },
  );

  it('uses the run end for an interrupted agent that never received its own end event', () => {
    render(<RunTree run={run({ status: 'interrupted', ended_at: 9000 })}
      rows={[row('interrupted', { ended_at: null })]} onSkip={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: 'Review' }));
    expect(one('workflow-agent').textContent).toContain('Took: 1 s');
    act(() => vi.advanceTimersByTime(20000));
    expect(one('workflow-agent').textContent).toContain('Took: 1 s');
  });
});

describe('the workflows view', () => {
  it.each(['en', 'zh', 'ja'])('distinguishes an empty project from an unselected run in %s', language => {
    const words = messagesFor(language);
    const props = viewProps(run(), { state: emptyRuns, detail: null });
    const view = render(<Words.Provider value={words}><WorkflowsView {...props} /></Words.Provider>);
    expect(screen.getByText(words.hint.workflows['No workflow has run in this project yet.'])).toBeTruthy();
    // A run that has ended is not chosen by itself.
    const ended = run({ status: 'completed', ended_at: 9000 });
    view.rerender(<Words.Provider value={words}><WorkflowsView {...props} state={withListed(emptyRuns, [ended])} /></Words.Provider>);
    expect(screen.getByText(words.hint.workflows['Choose a run on the left to see its agents.'])).toBeTruthy();
    expect(props.onOpen).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: /Review changes/ }));
    expect(props.onOpen).toHaveBeenCalledExactlyOnceWith('run');
  });

  it('opens on the first run that is under way where none is chosen, once', () => {
    const values = [run({ run_id: 'done', name: 'Done', started_at: 9000, status: 'completed', ended_at: 9500 }),
      run({ run_id: 'live', name: 'Live', started_at: 8000 }), run({ run_id: 'older', name: 'Older', started_at: 1000 })];
    const props = viewProps(values[0], { state: withListed(emptyRuns, values), detail: null });
    const view = render(<WorkflowsView {...props} />);
    expect(vi.mocked(props.onOpen).mock.calls).toEqual([['live']]);
    view.rerender(<WorkflowsView {...props} state={withListed(emptyRuns, values.slice(2))} />);
    expect(props.onOpen).toHaveBeenCalledTimes(1);
    cleanup();
    // A run that is chosen already stays chosen.
    const chosen = viewProps(values[2], { state: withListed(emptyRuns, values), detail: detail(values[2]) });
    render(<WorkflowsView {...chosen} />);
    expect(chosen.onOpen).not.toHaveBeenCalled();
  });

  it('marks the runs that wait for the user: for a yes to one of their agents, or for more budget', () => {
    const values = [run({ run_id: 'asks', name: 'Asks', started_at: 9000 }),
      run({ run_id: 'spent', name: 'Spent', started_at: 8000, status: 'held', held: { why: 'spend', service: null, said: 'The budget is spent.', resets_at: null, code: null } }),
      run({ run_id: 'rate', name: 'Rate', started_at: 7000, status: 'held', held: { why: 'rate', service: 'deepseek', said: 'Too many requests.', resets_at: 20000, code: null } }),
      run({ run_id: 'calm', name: 'Calm', started_at: 6000 })];
    const asking = { requestId: 9, session_id: 'child', call_id: 'c-1', tool: 'bash', summary: 'Run a command.', reason: '', target: 'npm test', standing: null, run_id: 'asks' };
    render(<WorkflowsView {...viewProps(values[0], { state: withListed(emptyRuns, values), questions: [asking] })} />);
    const waiting = marked('workflow-task')[0].querySelectorAll('button');
    expect([...waiting].map(button => [button.querySelector('strong')?.textContent, button.hasAttribute('data-waiting')]))
      .toEqual([['Asks', true], ['Spent', true], ['Rate', true], ['Calm', false]]);
    expect(marked('run-waiting').map(mark => mark.textContent)).toEqual(Array(3).fill(labels['Waiting for you']));
  });

  it('groups runs under task titles newest first, with resume relations and known task fallbacks', () => {
    const values = [run({ run_id: 'old', name: 'Old', started_at: 1000, resumed_by: 'new' }),
      run({ run_id: 'other', session_id: 'missing', name: 'Other', started_at: 8000 }),
      run({ run_id: 'new', name: 'New', started_at: 9000, resumed_from: 'old' })];
    render(<WorkflowsView {...viewProps(values[0], { state: withListed(emptyRuns, values), detail: null })} />);
    expect(marked('workflow-task').map(task => task.querySelector('h3')?.textContent)).toEqual(['Review the parser', 'missing']);
    expect(marked('workflow-task')[0].querySelectorAll('button')[0].textContent).toContain('New');
    expect(screen.getByText('Resumed in another run')).toBeTruthy();
    expect(screen.getByText('Resumes an earlier run')).toBeTruthy();
  });

  it.each(['en', 'zh', 'ja'])('shows descriptions, cumulative spending, fallback and the script in %s', language => {
    const words = messagesFor(language);
    const value = run({ detail: 'Current detail', unpriced: ['unknown-model'], fallback: { limit: 900, chain_used: 300, task_used: 400, unknown: true } });
    const props = viewProps(value);
    render(<Words.Provider value={words}><WorkflowsView {...props} /></Words.Provider>);
    const part = one('workflow-detail');
    expect(part.textContent).toContain('Look at the parser');
    expect(part.textContent).toContain('Current detail');
    expect(part.textContent).toContain(`${words.label.workflows['Chain cost']}$2.00`);
    expect(part.textContent).toContain(`${words.label.workflows['Task cost']}$3.00`);
    expect(part.textContent).toContain(`${words.label.workflows['Task spend cap']}$40.00`);
    expect(part.textContent).toContain(`${words.label.workflows['Token ceiling']}900`);
    expect(part.textContent).toContain(`${words.label.workflows['Chain tokens']}300`);
    expect(part.textContent).toContain(`${words.label.workflows['Task tokens']}400`);
    expect(part.textContent).toContain('120 / 5K');
    expect(part.textContent).toContain('unknown-model');
    expect(part.textContent).toContain(words.hint.workflows['Some prices are unknown; the token ceiling applies, but dollar cost cannot be bounded.']);
    expect(screen.queryByText('return "actual script"')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Show the script'] }));
    expect(screen.getByText('return "actual script"').tagName).toBe('PRE');
    expect(screen.queryByText('workflow/script.py')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Hide the script'] }));
    expect(screen.queryByText('return "actual script"')).toBeNull();
  });

  it('uses current updates and removes a stale detail when the selected run disappears', () => {
    const original = run();
    const current = run({ status: 'paused', spent: { USD: 9 }, log: ['Newest'] });
    const state = { ...withListed(emptyRuns, [current]), rows: { run: [row('waiting')] } };
    const props = viewProps(original, { state });
    const view = render(<WorkflowsView {...props} />);
    expect(one('workflow-detail').textContent).toContain('$9.00');
    expect(one('workflow-detail').textContent).toContain('The run is paused');
    expect(one('workflow-agent').dataset.state).toBe('waiting');
    expect(screen.getByText('Newest')).toBeTruthy();
    const other = run({ run_id: 'other' });
    view.rerender(<WorkflowsView {...props} state={withListed(emptyRuns, [other])} />);
    expect(marked('workflow-detail')).toHaveLength(0);
    expect(marked('workflow-agent')).toHaveLength(0);
  });

  it('shows only the recent log until asked for all, refreshing that run without mixing another run', () => {
    const value = run({ log: Array.from({ length: 12 }, (_, index) => `Log ${index}`) });
    const props = viewProps(value);
    const view = render(<WorkflowsView {...props} />);
    expect(screen.getByRole('region', { name: 'Log' }).textContent).not.toContain('Log 0');
    expect(screen.getByRole('region', { name: 'Log' }).textContent).toContain('Log 11');
    fireEvent.click(screen.getByRole('button', { name: 'Show up to 200 lines' }));
    expect(props.onOpen).toHaveBeenCalledExactlyOnceWith('run');
    expect(screen.getByRole('region', { name: 'Log' }).textContent).toContain('First log');
    fireEvent.click(screen.getByRole('button', { name: 'Show the script' }));
    view.rerender(<WorkflowsView {...viewProps(run({ run_id: 'other', log: Array.from({ length: 9 }, (_, index) => `Other ${index}`) }))} />);
    expect(screen.getByRole('region', { name: 'Log' }).textContent).not.toContain('First log');
    expect(screen.queryByText('return "actual script"')).toBeNull();
    expect(screen.getByRole('button', { name: 'Show up to 200 lines' })).toBeTruthy();
    // A log of eight lines or fewer is shown whole already, and offers nothing more.
    for (const lines of [[], ['One'], Array.from({ length: 8 }, (_, index) => `Line ${index}`)]) {
      view.rerender(<WorkflowsView {...viewProps(run({ run_id: `short-${lines.length}`, log: lines }))} />);
      expect(screen.queryByRole('button', { name: 'Show up to 200 lines' }), String(lines.length)).toBeNull();
    }
    expect(screen.queryByRole('region', { name: 'Log' })).not.toBeNull();
  });

  it('routes Stop, Pause and Continue to the selected run and retains informational access elsewhere', () => {
    const calls = actions();
    const props = viewProps(run(), calls);
    const view = render(<WorkflowsView {...props} />);
    fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
    fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    expect(calls.onStop).toHaveBeenCalledExactlyOnceWith('run');
    expect(calls.onPause).toHaveBeenCalledExactlyOnceWith('run');
    view.rerender(<WorkflowsView {...viewProps(run({ status: 'paused' }), calls)} />);
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    expect(calls.onContinue).toHaveBeenCalledExactlyOnceWith('run');
    view.rerender(<WorkflowsView {...viewProps(run({ here: false }), calls)} />);
    expect(screen.queryByRole('button', { name: 'Stop' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Pause' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Skip' })).toBeNull();
    expect(screen.getByText('This run is held by another window of Clavilux.')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Show the script' })).toBeTruthy();
  });

  it.each<WorkflowStatus>(['completed', 'completed-with-failures', 'failed', 'stopped', 'interrupted'])(
    'resumes an ended disk run in %s even though it was not run by this process', status => {
      const props = viewProps(run({ status, here: false, ended_at: 9000 }));
      render(<WorkflowsView {...props} />);
      fireEvent.click(screen.getByRole('button', { name: 'Resume' }));
      expect(props.onResume).toHaveBeenCalledExactlyOnceWith('run');
      expect(screen.queryByText('This run is held by another window of Clavilux.')).toBeNull();
    },
  );

  it('opens predecessor and successor runs without offering a second resume', () => {
    const props = viewProps(run({ status: 'stopped', resumed_by: 'later', resumed_from: 'earlier' }));
    render(<WorkflowsView {...props} />);
    expect(screen.queryByRole('button', { name: 'Resume' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Resumed in another run' }));
    fireEvent.click(screen.getByRole('button', { name: 'Resumes an earlier run' }));
    expect(props.onOpen).toHaveBeenNthCalledWith(1, 'later');
    expect(props.onOpen).toHaveBeenNthCalledWith(2, 'earlier');
  });

  it.each(['limit', 'rate'] as const)('shows a %s hold with the provider words, reset and Continue', why => {
    const value = run({ status: 'held', held: { why, service: 'service-one', said: 'Account response', resets_at: 90000, code: 'QUOTA' } });
    const props = viewProps(value);
    render(<WorkflowsView {...props} />);
    expect(screen.getByRole('status').textContent).toContain('Account response');
    expect(screen.getByRole('status').textContent).toContain('service-one');
    expect(screen.getByRole('status').textContent).toContain('Resets at');
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    expect(props.onContinue).toHaveBeenCalledExactlyOnceWith('run');
  });

  it('requires a higher cap, respects task limits and permits unchanged currencies to be omitted', () => {
    const value = run({ status: 'held', caps: { USD: 20, CNY: 30 }, held: { why: 'spend', service: null, said: 'Cap reached', resets_at: null, code: null } });
    const props = viewProps(value);
    render(<WorkflowsView {...props} />);
    const submit = screen.getByRole('button', { name: 'Continue with this cap' }) as HTMLButtonElement;
    expect(screen.queryByRole('button', { name: 'Continue' })).toBeNull();
    expect(submit.disabled).toBe(true);
    const usd = screen.getByRole('spinbutton', { name: 'New spend cap (USD)' });
    const cny = screen.getByRole('spinbutton', { name: 'New spend cap (CNY)' });
    fireEvent.change(usd, { target: { value: '25' } });
    expect(submit.disabled).toBe(true);
    fireEvent.change(usd, { target: { value: '45' } });
    expect(submit.disabled).toBe(false);
    fireEvent.change(cny, { target: { value: '29' } });
    expect(submit.disabled).toBe(true);
    fireEvent.submit(submit.closest('form')!);
    expect(props.onContinue).not.toHaveBeenCalled();
    fireEvent.change(cny, { target: { value: '' } });
    expect(submit.disabled).toBe(false);
    fireEvent.change(cny, { target: { value: '30' } });
    fireEvent.submit(submit.closest('form')!);
    expect(props.onContinue).toHaveBeenCalledExactlyOnceWith('run', { USD: 45, CNY: 30 });
  });

  it('keeps absent budgets and prices legible and never edits a remote spend hold', () => {
    const value = run({ status: 'held', here: false, spent: {}, caps: {}, chain_spent: {}, task_spent: {}, task_caps: {},
      budget: { total: null, spent: 0 }, held: { why: 'spend', service: null, said: '', resets_at: null, code: null } });
    render(<WorkflowsView {...viewProps(value)} />);
    expect(one('workflow-detail').textContent).toContain('0 / —');
    expect(screen.queryByRole('spinbutton')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Continue with this cap' })).toBeNull();
  });

  it('shows only the selected local run questions and removes them when ownership moves away', () => {
    const questions = ['run', 'other'].map((run_id, index) => ({ requestId: index, run_id, run_name: run_id,
      session_id: 'child', call_id: 'call', tool: 'read', target: 'file', summary: 'Read', reason: '', standing: null,
      agent: { key: `key-${index}`, label: 'Reader', phase: null } }));
    const props = viewProps(run(), { questions });
    const view = render(<WorkflowsView {...props} />);
    expect(marked('workflow-question')).toHaveLength(1);
    act(() => vi.advanceTimersByTime(500));
    fireEvent.click(within(one('workflow-question')).getByRole('button', { name: 'Allow this once' }));
    expect(props.onAnswer).toHaveBeenCalledExactlyOnceWith(0, 'allowed-once', false);
    view.rerender(<WorkflowsView {...viewProps(run({ here: false }), { questions })} />);
    expect(marked('workflow-question')).toHaveLength(0);
  });

  it.each<WorkflowStatus>(['starting', 'running', 'paused', 'held', 'stopping'])(
    'offers only the applicable detail controls in %s', status => {
      render(<WorkflowsView {...viewProps(run({ status }))} />);
      expect(screen.queryByRole('button', { name: 'Stop' }) !== null).toBe(status !== 'stopping');
      expect(screen.queryByRole('button', { name: 'Pause' }) !== null).toBe(['starting', 'running'].includes(status));
      expect(screen.queryByRole('button', { name: 'Continue' }) !== null).toBe(['paused', 'held'].includes(status));
      expect(screen.queryByRole('button', { name: 'Resume' })).toBeNull();
    },
  );
});

describe('the sheet before leaving running workflows', () => {
  it.each(['en', 'zh', 'ja'])('gives the explicit close decision in %s and lists only local live runs', language => {
    const words = messagesFor(language);
    const cancel = vi.fn();
    const stop = vi.fn();
    render(<Words.Provider value={words}><CloseRuns runs={[run(), run({ name: 'Remote', here: false }), run({ name: 'Finished', status: 'completed' })]}
      reason="close" onCancel={cancel} onStopAndContinue={stop} /></Words.Provider>);
    const dialog = screen.getByRole('dialog');
    expect(dialog.textContent).toContain(words.hint.workflows['Workflows are running. Closing Clavilux stops them, and they can be resumed later in the view of workflows.']);
    expect(dialog.textContent).toContain('Review changes');
    expect(dialog.textContent).not.toContain('Remote');
    expect(dialog.textContent).not.toContain('Finished');
    const keep = screen.getByRole('button', { name: words.label.workflows['Keep Clavilux open'] });
    expect(document.activeElement).toBe(keep);
    fireEvent.click(keep);
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(stop).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Stop them and close'] }));
    expect(stop).toHaveBeenCalledTimes(1);
  });

  it.each(['en', 'zh', 'ja'].flatMap(language => (['project', 'chat'] as const).map(reason => ({ language, reason }))))(
    'keeps the $reason navigation callback separate from cancel and Escape in $language', ({ language, reason }) => {
    const words = messagesFor(language);
    const cancel = vi.fn();
    const stop = vi.fn();
    render(<Words.Provider value={words}><CloseRuns runs={[run()]} reason={reason} onCancel={cancel} onStopAndContinue={stop} /></Words.Provider>);
    const dialog = screen.getByRole('dialog');
    expect(dialog.textContent).toContain(words.hint.workflows[reason === 'project'
      ? 'Switching projects stops the running workflows. Their results are kept, and they can be resumed later.'
      : 'Opening chat stops the running workflows. Their results are kept, and they can be resumed later.']);
    expect(screen.queryByRole('button', { name: words.label.workflows['Stop them and close'] })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: words.label.cancel }));
    fireEvent(dialog, new Event('cancel', { bubbles: false, cancelable: true }));
    fireEvent.click(screen.getByRole('button', { name: words.label.close }));
    expect(cancel).toHaveBeenCalledTimes(3);
    expect(stop).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Stop them and continue'] }));
    expect(stop).toHaveBeenCalledTimes(1);
  });

  it.each(['en', 'zh', 'ja'])('offers to keep the runs going in the tray on close in %s, calling the close off first', language => {
    const words = messagesFor(language);
    const order: string[] = [];
    vi.stubGlobal('clavilux', { toTray: vi.fn(async () => { order.push('tray'); }) });
    const cancel = vi.fn(() => { order.push('cancel'); });
    const stop = vi.fn();
    render(<Words.Provider value={words}><CloseRuns runs={[run()]} reason="close" onCancel={cancel} onStopAndContinue={stop} /></Words.Provider>);
    // The answer that changes nothing still has the keyboard first.
    expect(document.activeElement).toBe(screen.getByRole('button', { name: words.label.workflows['Keep Clavilux open'] }));
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Keep running in the tray'] }));
    expect(order).toEqual(['cancel', 'tray']);
    expect(stop).not.toHaveBeenCalled();
  });

  it.each(['en', 'zh', 'ja'])('calls the tray the menu bar on macOS in %s, and the tray on Windows', language => {
    const said = messagesFor(language).label.workflows;
    const named = { darwin: said['Keep running in the menu bar'], win32: said['Keep running in the tray'] };
    for (const [platform, button] of Object.entries(named)) {
      cleanup();
      const toTray = vi.fn(async () => {});
      vi.stubGlobal('clavilux', { platform, toTray });
      render(<Words.Provider value={messagesFor(language)}>
        <CloseRuns runs={[run()]} reason="close" onCancel={vi.fn()} onStopAndContinue={vi.fn()} />
      </Words.Provider>);
      const tray = document.querySelector<HTMLButtonElement>('[data-test="close-runs-tray"]')!;
      expect(tray.textContent, platform).toBe(button);
      fireEvent.click(tray);
      expect(toTray, platform).toHaveBeenCalledOnce();
    }
    expect(named.darwin).not.toBe(named.win32);
  });

  it('offers no tray where the page has no shell, nor where it leaves for a project or chat', () => {
    render(<CloseRuns runs={[run()]} reason="close" onCancel={vi.fn()} onStopAndContinue={vi.fn()} />);
    expect(screen.queryByRole('button', { name: labels['Keep running in the tray'] })).toBeNull();
    cleanup();
    vi.stubGlobal('clavilux', { toTray: vi.fn(async () => {}) });
    for (const reason of ['project', 'chat'] as const) {
      render(<CloseRuns runs={[run()]} reason={reason} onCancel={vi.fn()} onStopAndContinue={vi.fn()} />);
      expect(screen.getByRole('dialog')).toBeDefined();
      expect(screen.queryByRole('button', { name: labels['Keep running in the tray'] })).toBeNull();
      cleanup();
    }
  });

  it('leaves the close called off without a complaint when the shell cannot put the window away', async () => {
    const toTray = vi.fn(async () => { throw new Error('The window is gone.'); });
    vi.stubGlobal('clavilux', { toTray });
    const cancel = vi.fn();
    render(<CloseRuns runs={[run()]} reason="close" onCancel={cancel} onStopAndContinue={vi.fn()} />);
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: labels['Keep running in the tray'] })); });
    expect(toTray).toHaveBeenCalledOnce();
    expect(cancel).toHaveBeenCalledOnce();
  });

  it('does not open a sheet when no local workflow is live', () => {
    render(<CloseRuns runs={[run({ here: false }), run({ status: 'stopped' })]} reason="close" onCancel={vi.fn()} onStopAndContinue={vi.fn()} />);
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

describe('saved workflows in the workflows view', () => {
  const saved: SavedWorkflow[] = [
    { name: 'judge', description: 'Judge attempts.', when_to_use: 'When many answers are good.', place: 'builtin' },
    { name: 'review', description: 'The review of the project.', when_to_use: null, place: 'project' },
    { name: 'review', description: 'My own review.', when_to_use: null, place: 'home', shadowed: true },
    { name: 'review', description: 'The built-in review.', when_to_use: null, place: 'builtin', shadowed: true },
  ];
  const taken = 'A saved workflow of this name is there already. Choose Replace to write over it, or give another name.';
  const rule = 'A name is made of lower-case letters, digits, dots, dashes and underscores, begins with a letter or a digit, and has at most 64 characters.';
  const notSaved = 'The script of the run was not saved as a workflow.';

  it.each(['en', 'zh', 'ja'])('lists where each lies and runs those that a name reaches in %s', language => {
    const words = messagesFor(language);
    const onRunSaved = vi.fn();
    render(<Words.Provider value={words}>
      <WorkflowsView {...viewProps(run(), { state: emptyRuns, detail: null })} saved={saved} onRunSaved={onRunSaved} />
    </Words.Provider>);
    const list = one('workflow-saved');
    expect(within(list).getAllByRole('listitem').map(item => item.querySelector('strong')?.textContent))
      .toEqual(['judge', 'review', 'review', 'builtin:review']);
    expect(list.textContent).toContain('When many answers are good.');
    expect(list.textContent).toContain('The review of the project.');
    for (const label of ['This project', 'All projects', 'Built in', 'Passed over'] as const) {
      expect(list.textContent).toContain(words.label.workflows[label]);
    }
    // The user's own one is passed over for the project's, and no name reaches it.
    const runs = within(list).getAllByRole('button', { name: words.label.workflows.Run });
    expect(runs).toHaveLength(3);
    for (const button of runs) fireEvent.click(button);
    expect(onRunSaved.mock.calls).toEqual([['judge'], ['review'], ['builtin:review']]);
    expect(screen.getByText(words.hint.workflows['No workflow has run in this project yet.'])).toBeTruthy();
  });

  it('lets the saved workflows scroll in the view where no workflow has run yet', () => {
    render(<WorkflowsView {...viewProps(run(), { state: emptyRuns, detail: null })} saved={saved} onRunSaved={vi.fn()} />);
    const alone = one('workflows-empty');
    expect(alone.classList.contains('workflow-runs')).toBe(true);
    expect(alone.contains(one('workflow-saved'))).toBe(true);
    const css = readFileSync('src/ui/workflows.css', 'utf8');
    expect(css).toMatch(/^\.workflow-runs \{ overflow: auto;/m);
    expect(css).toMatch(/^\.workflow-runs\[data-alone\] \{[^}]*height: 100%;[^}]*\}$/m);
  });

  it('shows the list beside the runs and nothing of saved workflows where the frontend gives none', () => {
    const view = render(<WorkflowsView {...viewProps()} saved={saved} />);
    expect(within(one('workflow-saved')).getAllByRole('listitem')).toHaveLength(4);
    expect(one('workflow-saved').closest('nav')).toBe(screen.getByRole('navigation', { name: 'Workflows' }));
    expect(screen.queryAllByRole('button', { name: 'Run' })).toEqual([]);
    expect(screen.queryByRole('button', { name: 'Save as workflow' })).toBeNull();
    view.rerender(<WorkflowsView {...viewProps()} />);
    expect(marked('workflow-saved')).toEqual([]);
  });

  it('saves a run under a name that is valid and free, and closes the form once it is saved', async () => {
    const onSave = vi.fn(async () => true);
    render(<WorkflowsView {...viewProps(run({ name: 'review' }))} saved={saved} onSave={onSave} />);
    fireEvent.click(screen.getByRole('button', { name: 'Save as workflow' }));
    const form = one('workflow-save-form');
    const name = within(form).getByRole('textbox', { name: 'Name' }) as HTMLInputElement;
    // The field looks as the other fields of the page do.
    expect(name.className).toBe('field');
    const save = within(form).getByRole('button', { name: 'Save' }) as HTMLButtonElement;
    expect(name.value).toBe('review');
    expect(within(form).getByRole('alert').textContent).toBe(taken);
    expect(save.disabled).toBe(true);
    // The user's own one of that name is there as well.
    fireEvent.click(within(form).getByRole('checkbox', { name: 'For all projects' }));
    expect(within(form).getByRole('alert').textContent).toBe(taken);
    for (const wrong of ['Review', 'con.x', '-x', 'x'.repeat(65)]) {
      fireEvent.change(name, { target: { value: wrong } });
      expect(within(form).getByRole('alert').textContent).toBe(rule);
      expect(name.getAttribute('aria-invalid')).toBe('true');
      expect(save.disabled).toBe(true);
    }
    fireEvent.change(name, { target: { value: 'kept' } });
    expect(within(form).queryByRole('alert')).toBeNull();
    expect(save.disabled).toBe(false);
    await act(async () => { fireEvent.click(save); });
    expect(onSave).toHaveBeenCalledExactlyOnceWith('run', 'kept', true, false);
    expect(marked('workflow-save-form')).toEqual([]);
  });

  it.each(['en', 'zh', 'ja'])('says in the form that a save failed until the next one succeeds in %s', async language => {
    const words = messagesFor(language);
    const told = words.hint.workflows[notSaved];
    const onSave = vi.fn<(id: string, name: string, home: boolean, replace: boolean) => Promise<boolean>>()
      .mockRejectedValueOnce(new Error('No service of workflows is there to save the run.'))
      .mockResolvedValueOnce(true);
    render(<Words.Provider value={words}>
      <WorkflowsView {...viewProps(run({ name: 'kept' }))} saved={saved} onSave={onSave} />
    </Words.Provider>);
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Save as workflow'] }));
    const form = one('workflow-save-form');
    const save = within(form).getByRole('button', { name: words.label.workflows.Save }) as HTMLButtonElement;
    await act(async () => { fireEvent.click(save); });
    expect(within(form).getByRole('alert').textContent).toBe(told);
    expect(marked('workflow-save-form')).toHaveLength(1);
    expect(save.disabled).toBe(false);
    await act(async () => { fireEvent.click(save); });
    expect(onSave).toHaveBeenCalledTimes(2);
    expect(marked('workflow-save-form')).toEqual([]);
  });

  it('writes over a saved workflow only with Replace, and keeps the form when it is not saved', async () => {
    const onSave = vi.fn(async () => false);
    render(<WorkflowsView {...viewProps(run({ name: 'Not a name' }))} saved={saved} onSave={onSave} />);
    fireEvent.click(screen.getByRole('button', { name: 'Save as workflow' }));
    const form = one('workflow-save-form');
    const name = within(form).getByRole('textbox', { name: 'Name' }) as HTMLInputElement;
    const save = within(form).getByRole('button', { name: 'Save' }) as HTMLButtonElement;
    expect(name.value).toBe('');
    expect(within(form).queryByRole('alert')).toBeNull();
    expect(save.disabled).toBe(true);
    fireEvent.change(name, { target: { value: 'review' } });
    expect(within(form).getByRole('alert').textContent).toBe(taken);
    fireEvent.click(within(form).getByRole('checkbox', { name: 'Replace' }));
    expect(within(form).queryByRole('alert')).toBeNull();
    await act(async () => { fireEvent.click(save); });
    expect(onSave).toHaveBeenCalledExactlyOnceWith('run', 'review', false, true);
    expect(marked('workflow-save-form')).toHaveLength(1);
    expect(within(form).getByRole('alert').textContent).toBe(notSaved);
    expect(save.disabled).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: 'Save as workflow' }));
    expect(marked('workflow-save-form')).toEqual([]);
  });

  it('keeps to the names the service takes and reaches a passed-over built-in one by its prefix', () => {
    for (const name of ['a', '0', 'a.b-c_d', 'x'.repeat(64), 'console', 'com10']) expect(validSavedName(name)).toBe(true);
    for (const name of ['', 'A', '-a', '.a', 'a b', 'x'.repeat(65), 'con', 'nul.x', 'lpt9']) expect(validSavedName(name)).toBe(false);
    expect(saved.map(savedName)).toEqual(['judge', 'review', 'review', 'builtin:review']);
  });
});

describe('a person controls a run while it runs', () => {
  it('says something to an agent at work and prompts a queued one anew, each from its own row', async () => {
    const onSteer = vi.fn();
    const onReprompt = vi.fn();
    const rows = [row('running'), row('queued', { session_id: null, started_at: null }), row('done')];
    render(<RunTree run={run()} rows={rows} onSkip={vi.fn()} onSteer={onSteer} onReprompt={onReprompt} />);
    const [running, queued, done] = marked('workflow-agent');
    expect(within(running).queryByRole('button', { name: 'Change the prompt' })).toBeNull();
    expect(within(queued).queryByRole('button', { name: 'Say something to it' })).toBeNull();
    expect(within(done).queryByRole('button', { name: 'Say something to it' })).toBeNull();
    fireEvent.click(within(running).getByRole('button', { name: 'Say something to it' }));
    const said = one('workflow-say');
    expect(said.textContent).toContain('The agent reads it at its next step.');
    const send = within(said).getByRole<HTMLButtonElement>('button', { name: 'Send' });
    expect(send.disabled).toBe(true);
    fireEvent.change(within(said).getByRole('textbox'), { target: { value: 'Look at the tests.' } });
    await act(async () => fireEvent.click(send));
    expect(onSteer).toHaveBeenCalledExactlyOnceWith('run', 'running', 'Look at the tests.');
    expect(marked('workflow-say')).toHaveLength(0);
    fireEvent.click(within(queued).getByRole('button', { name: 'Change the prompt' }));
    expect(one('workflow-say').textContent).toContain('so a resume reuses it');
    fireEvent.change(within(one('workflow-say')).getByRole('textbox'), { target: { value: 'Review only the docs.' } });
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Give this prompt' })));
    expect(onReprompt).toHaveBeenCalledExactlyOnceWith('run', 'queued', 'Review only the docs.');
    fireEvent.click(within(queued).getByRole('button', { name: 'Change the prompt' }));
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(marked('workflow-say')).toHaveLength(0);
    expect(onSteer).toHaveBeenCalledOnce();
  });

  it('keeps the draft but disables sending when the agent no longer hears it', () => {
    const view = render(<RunTree run={run()} rows={[row('queued')]} onSkip={vi.fn()} onReprompt={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: 'Change the prompt' }));
    expect(marked('workflow-say')).toHaveLength(1);
    view.rerender(<RunTree run={run()} rows={[row('queued', { state: 'running' })]} onSkip={vi.fn()} onReprompt={vi.fn()} />);
    expect(within(one('workflow-say')).getByRole<HTMLButtonElement>('button', { name: 'Give this prompt' }).disabled).toBe(true);
  });

  it.each([run({ here: false }), run({ status: 'stopping' }), run({ status: 'completed', ended_at: 9000 })])(
    'offers no words to the agents of a run that this window does not drive (%#)', value => {
      render(<RunTree run={value} rows={[row('running'), row('queued')]} onSkip={vi.fn()} onSteer={vi.fn()} onReprompt={vi.fn()} />);
      expect(screen.queryByRole('button', { name: 'Say something to it' })).toBeNull();
      expect(screen.queryByRole('button', { name: 'Change the prompt' })).toBeNull();
    },
  );

  it.each(['en', 'zh', 'ja'])('names the controls of a running agent in %s', language => {
    const words = messagesFor(language);
    render(<Words.Provider value={words}><RunTree run={run()} rows={[row('running')]} onSkip={vi.fn()} onSteer={vi.fn()} onOpenAgent={vi.fn()} /></Words.Provider>);
    fireEvent.click(screen.getByRole('button', { name: words.label.workflows['Say something to it'] }));
    expect(screen.getByRole('button', { name: words.label.workflows.Send })).toBeTruthy();
    expect(screen.getByRole('button', { name: words.label.workflows['Open the agent'] })).toBeTruthy();
    expect(one('workflow-say').textContent).toContain(words.hint.workflows['The agent reads it at its next step.']);
  });

  it('resumes an ended run reusing every finished call only where the frontend offers it', () => {
    const value = run({ status: 'stopped', ended_at: 9000 });
    const onResumeAll = vi.fn();
    const view = render(<WorkflowsView {...viewProps(value)} onResumeAll={onResumeAll} />);
    const all = screen.getByRole('button', { name: 'Resume and reuse all' });
    expect(all.getAttribute('title')).toContain('only new and failed calls run');
    fireEvent.click(all);
    expect(onResumeAll).toHaveBeenCalledExactlyOnceWith('run');
    view.unmount();
    render(<WorkflowsView {...viewProps(value)} />);
    expect(screen.queryByRole('button', { name: 'Resume and reuse all' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Open the agent' })).toBeNull();
  });

  it('opens what an agent did, page by page and read only, until it is closed', async () => {
    const events = log(begin(1), user('Read the docs.'));
    const agentEvents = vi.fn(async (_id: string, _key: string, from: number) =>
      from === 0 ? { events: events.slice(0, 1), next: 1 } : { events: events.slice(from), next: null });
    const value = run({ status: 'completed', ended_at: 9000 });
    const rows = [row('done'), row('queued', { session_id: null })];
    render(<WorkflowsView {...viewProps(value, { detail: detail(value, rows) })} agentEvents={agentEvents} locale="en" />);
    expect(screen.getAllByRole('button', { name: 'Open the agent' })).toHaveLength(1);
    const seen: Element[] = [];
    const asTheTestsHaveIt = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = function scrollIntoView(this: Element, options?: boolean | ScrollIntoViewOptions) {
      if (typeof options === 'object' && options.block === 'nearest' && this.matches('[data-test="workflow-agent-trace"]')) seen.push(this);
    };
    try {
      await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Open the agent' })); });
    } finally {
      Element.prototype.scrollIntoView = asTheTestsHaveIt;
    }
    await act(async () => {});
    const panel = one('workflow-agent-trace');
    // It opens below the agents, and is brought into sight.
    expect(seen).toEqual([panel]);
    expect(agentEvents.mock.calls).toEqual([['run', 'done', 0], ['run', 'done', 1]]);
    expect(panel.textContent).toContain('Read the docs.');
    expect(panel.textContent).toContain('Agent done');
    await act(async () => { vi.advanceTimersByTime(5000); });
    expect(agentEvents).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole('button', { name: 'Close the agent' }));
    expect(marked('workflow-agent-trace')).toHaveLength(0);
  });

  it('reads an agent at work again now and then, and says so where it cannot be read', async () => {
    const events = log(begin(1), user('Read the docs.'));
    const agentEvents = vi.fn<(id: string, key: string, from: number) => Promise<{ events: typeof events; next: number | null }>>()
      .mockResolvedValueOnce({ events: [], next: null })
      .mockResolvedValueOnce({ events, next: null })
      .mockRejectedValueOnce(new Error('gone'));
    render(<WorkflowsView {...viewProps()} agentEvents={agentEvents} />);
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Open the agent' })); });
    expect(one('workflow-agent-trace').textContent).toContain('Nothing is shown for this agent yet.');
    await act(async () => { vi.advanceTimersByTime(1500); });
    expect(one('workflow-agent-trace').textContent).toContain('Read the docs.');
    await act(async () => { vi.advanceTimersByTime(1500); });
    expect(agentEvents.mock.calls.map(call => call[2])).toEqual([0, 0, events.length]);
    expect(within(one('workflow-agent-trace')).getByRole('alert').textContent).toBe('What this agent did cannot be read.');
  });

  it('tries an agent at work again after a read fails, at the same pace, and says so only while reads fail', async () => {
    const events = log(begin(1), user('Read the docs.'));
    const agentEvents = vi.fn<(id: string, key: string, from: number) => Promise<{ events: typeof events; next: number | null }>>()
      .mockRejectedValueOnce(new Error('busy'))
      .mockResolvedValueOnce({ events, next: null })
      .mockRejectedValueOnce(new Error('busy'))
      .mockResolvedValueOnce({ events: [], next: null });
    render(<WorkflowsView {...viewProps()} agentEvents={agentEvents} />);
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Open the agent' })); });
    const alertIn = () => within(one('workflow-agent-trace')).queryByRole('alert');
    expect(alertIn()?.textContent).toBe('What this agent did cannot be read.');
    expect(one('workflow-agent-trace').textContent).not.toContain('Nothing is shown for this agent yet.');
    // A failed read is not tried again at once, only after the wait that a read that went well has.
    await act(async () => { vi.advanceTimersByTime(1499); });
    expect(agentEvents).toHaveBeenCalledTimes(1);
    await act(async () => { vi.advanceTimersByTime(1); });
    expect(agentEvents).toHaveBeenCalledTimes(2);
    expect(alertIn()).toBeNull();
    expect(one('workflow-agent-trace').textContent).toContain('Read the docs.');
    // A later failure keeps what was read in sight, and the same page is asked for again.
    await act(async () => { vi.advanceTimersByTime(1500); });
    expect(alertIn()?.textContent).toBe('What this agent did cannot be read.');
    expect(one('workflow-agent-trace').textContent).toContain('Read the docs.');
    await act(async () => { vi.advanceTimersByTime(1500); });
    expect(alertIn()).toBeNull();
    expect(one('workflow-agent-trace').textContent).toContain('Read the docs.');
    expect(agentEvents.mock.calls.map(call => call[2])).toEqual([0, 0, events.length, events.length]);
  });

  it('does not try an agent that is no longer at work again after a read fails', async () => {
    const agentEvents = vi.fn<(id: string, key: string, from: number) => Promise<{ events: []; next: null }>>()
      .mockRejectedValue(new Error('gone'));
    const value = run({ status: 'completed', ended_at: 9000 });
    render(<WorkflowsView {...viewProps(value, { detail: detail(value, [row('done')]) })} agentEvents={agentEvents} />);
    // The phase of a run that has ended comes folded.
    fireEvent.click(screen.getByRole('button', { name: 'Review' }));
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Open the agent' })); });
    expect(within(one('workflow-agent-trace')).getByRole('alert').textContent).toBe('What this agent did cannot be read.');
    await act(async () => { vi.advanceTimersByTime(10000); });
    expect(agentEvents).toHaveBeenCalledTimes(1);
  });
});

describe('the stylesheet of the workflow view', () => {
  it('has a rule for the form that speaks to an agent and for the trace of an agent, which scrolls within a bounded height', async () => {
    const css = readFileSync('src/ui/workflows.css', 'utf8');
    const agentEvents = vi.fn(async () => ({ events: log(begin(1), user('Read the docs.')), next: null }));
    render(<WorkflowsView {...viewProps()} onSteer={vi.fn()} agentEvents={agentEvents} />);
    fireEvent.click(screen.getByRole('button', { name: 'Say something to it' }));
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Open the agent' })); });
    const form = one('workflow-say');
    const panel = one('workflow-agent-trace');
    expect(panel.textContent).toContain('Read the docs.');
    // Each new part of the page that the view draws has its own block, in the same file as the rest of the view.
    for (const element of [form, panel]) {
      for (const name of element.classList) expect(() => blockOf(css, `.${name}`)).not.toThrow();
    }
    expect(blockOf(css, '.workflow-say')).toContain('flex-wrap: wrap;');
    expect(blockOf(css, '.workflow-say textarea')).toContain('max-height: 40vh;');
    const trace = blockOf(css, '.workflow-agent-trace');
    expect(trace).toContain('flex-direction: column;');
    expect(trace).toContain('max-height: 65vh;');
    expect(trace).toContain('overflow: hidden;');
    // With a trace in it the panel has a height of its own, so that the list of the trace scrolls inside it.
    expect(panel.querySelector('.trace-wrap .trace-scroll')).not.toBeNull();
    expect(css).toMatch(/^\.workflow-agent-trace:has\(\.trace-wrap\) \{ height: 600px; \}$/m);
    expect(css).toMatch(/^\.workflow-agent-trace \.trace-wrap \{ width: 100%; padding: 0; \}$/m);
    expect(blockOf(readFileSync('src/ui/trace.css', 'utf8'), '.trace-scroll')).toContain('overflow-y: auto;');
    // The buttons of an agent stand together at the end of its line rather than spread along it.
    expect(css).toMatch(/^\.workflow-agent header > button:first-of-type \{ margin-left: auto; \}$/m);
    // A row is of one height, and nothing in its head wraps: the name keeps some room, and the buttons are cut short before it.
    expect(css).toMatch(/^\.workflow-agent header \{ flex-wrap: nowrap;/m);
    expect(css).toMatch(/^\.workflow-agent header > strong \{ flex: 1 1 6em; min-width: 4em;[^}]*text-overflow: ellipsis;[^}]*\}$/m);
    expect(css).toMatch(/^\.workflow-agent header > button \{[^}]*min-width: 0;[^}]*text-overflow: ellipsis;[^}]*\}$/m);
    // The form that saves a run and the list of saved workflows have rules of their own.
    expect(blockOf(css, '.workflow-save-form')).toContain('flex-wrap: wrap;');
    expect(() => blockOf(css, '.workflow-saved')).not.toThrow();
    expect(css).not.toMatch(/^\.workflow-agent header > button \{[^}]*margin-left/m);
  });
});
