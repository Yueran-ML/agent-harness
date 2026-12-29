import { useMemo, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import type { Usage, WorkflowAgent, WorkflowAgentState, WorkflowPhase } from '../../protocol';
import type { WorkflowsLabel } from '../../messages/workflows';
import { useWindowed } from '../../studio/useWindowed';
import { useWords } from '../locale';
import { colonAfter } from '../../messages/spacing';
import { workflowExplanation } from './explanation';
import { countOf } from '../tell';
import { PhaseBar, useRunClock } from './RunCard';
import { grouped, isLive, moneyText, rowsShown, stateKey, type RowFilter, type RunTreeProps } from './runs';


const terminal: ReadonlySet<WorkflowAgentState> = new Set(['done', 'failed', 'skipped', 'stopped', 'cached', 'interrupted']);
const filters: [RowFilter, WorkflowsLabel][] = [
  ['all', 'All'], ['running', 'Only running'], ['failed', 'Only failed'], ['waiting', 'Only waiting for you'],
];
type Entry = { kind: 'phase'; phase: WorkflowPhase; open: boolean }
  | { kind: 'agent'; row: WorkflowAgent };
/** What an agent read: the input, from the cache too and written to it, as the trace of a conversation counts it. */
const readOf = (usage: Usage) => usage.input_tokens + usage.cache_read_tokens + usage.cache_write_tokens;
/** The agents that hear what a person says to them: those at work. */
const hearing: ReadonlySet<WorkflowAgentState> = new Set(['running', 'waiting', 'held']);

/** What a person may do with an agent while its run runs. A tree given none of these offers none. */
export interface RunTreeControls {
  /** Tell a running agent something, which it reads at its next step. */
  onSteer?(id: string, key: string, text: string): void | Promise<void>;
  /** Give a queued agent another prompt before it begins. */
  onReprompt?(id: string, key: string, prompt: string): void | Promise<void>;
  /** Show what an agent that has begun did, read only. */
  onOpenAgent?(key: string): void;
}

/** What a person writes to one agent: words for a running one, or a new prompt for a queued one. */
function SayForm({ steer, agent, onSend, onCancel, enabled }: { enabled: boolean; steer: boolean; agent: string; onSend(text: string): void | Promise<void>; onCancel(): void }) {
  const words = useWords();
  const labels = words.label.workflows;
  const hints = words.hint.workflows;
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState('');
  const label = steer ? labels['Say something to it'] : labels['Change the prompt'];
  return <form className="workflow-say" data-test="workflow-say" aria-label={`${label}: ${agent}`} onSubmit={event => {
    event.preventDefault();
    if (!busy && enabled && text.trim()) {
      setBusy(true);
      setFailure('');
      void Promise.resolve().then(() => onSend(text)).then(onCancel, problem => {
        setFailure(problem instanceof Error ? problem.message : String(problem));
        setBusy(false);
      });
    }
  }}>
    <label>{label}
      <textarea readOnly={busy} value={text} rows={2} required autoFocus onChange={event => setText(event.target.value)} />
    </label>
    <p className="caption">{steer ? hints['The agent reads it at its next step.']
      : hints['The new prompt is used when the agent begins. Its result stays under the call of the script, so a resume reuses it.']}</p>
    {!enabled && <p role="alert">{hints['The agent can no longer receive this message. Copy your draft before closing.']}</p>}
    {failure && <p role="alert">{words.hint.requestFailed} {failure}</p>}
    <button type="submit" className="btn" disabled={busy || !enabled || text.trim() === ''}>{steer ? labels.Send : labels['Give this prompt']}</button>
    <button type="button" className="btn btn-quiet" disabled={busy} onClick={onCancel}>{labels.Cancel}</button>
  </form>;
}

function Tree({ run, rows, onSkip, onSteer, onReprompt, onOpenAgent }: RunTreeProps & RunTreeControls) {
  const words = useWords();
  const labels = words.label.workflows;
  const [filter, setFilter] = useState<RowFilter>('all');
  // The one agent that a person writes to, and whether it is told something or prompted anew.
  const [saying, setSaying] = useState<{ key: string; steer: boolean } | null>(null);
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const windowed = useWindowed();
  const now = useRunClock(isLive(run));
  const locale = document.documentElement.lang || 'en';
  const entries = useMemo(() => {
    const result: Entry[] = [];
    for (const group of grouped(run, rows)) {
      const shown = rowsShown(group.rows, filter);
      if (filter !== 'all' && shown.length === 0) continue;
      const finished = group.rows.length > 0 && group.rows.every(row => terminal.has(row.state));
      const open = !(folded[group.phase.title] ?? (filter === 'all' && finished));
      result.push({ kind: 'phase', phase: group.phase, open });
      if (open) result.push(...shown.map(row => ({ kind: 'agent' as const, row })));
    }
    return result;
  }, [run, rows, filter, folded]);
  const offsets = useMemo(() => {
    const tops = [0];
    const narrow = windowed.width < 520;
    for (const entry of entries) {
      const height = entry.kind === 'phase' ? (entry.phase.detail ? 104 : 76)
        : (narrow ? 160 : 100) + (entry.row.result || entry.row.why ? 56 : 0);
      tops.push(tops[tops.length - 1] + height);
    }
    return tops;
  }, [entries, windowed.width]);
  const first = Math.max(0, offsets.findIndex(px => px > windowed.from) - 1);
  const last = offsets.findIndex(px => px >= windowed.to);
  const end = last === -1 ? entries.length : last;
  const controlled = run.here && isLive(run) && run.status !== 'stopping';
  // The form stays below the agents, out of their fixed slots, while its agent still hears it.
  const said = saying === null ? undefined : rows.find(row => row.key === saying.key);
  return <section className="workflow-tree" aria-label={labels.Agents} data-test="workflow-tree">
    <div className="workflow-filters" role="group" aria-label={labels.Agents}>
      {filters.map(([value, label]) => <button key={value} type="button" className="btn btn-quiet"
        aria-pressed={filter === value} onClick={() => {
          setFilter(value); setFolded({}); windowed.scrollTo(0);
        }}>{labels[label]}</button>)}
    </div>
    <div ref={windowed.ref} className="workflow-tree-window" data-test="workflow-tree-window"
      onScroll={windowed.onScroll} tabIndex={0} aria-label={labels.Phases}>
      <div className="workflow-tree-space" style={{ height: offsets[entries.length] }}>
        {entries.slice(first, end).map((entry, offset) => <div
          key={entry.kind === 'phase' ? `phase:${entry.phase.title}` : `agent:${entry.row.key}`}
          className="workflow-tree-slot" style={{ top: offsets[first + offset], height: offsets[first + offset + 1] - offsets[first + offset] }}>
          {entry.kind === 'phase' ? <div className="workflow-phase" data-test="workflow-phase">
            <button type="button" className="workflow-phase-toggle" aria-expanded={entry.open}
              onClick={() => setFolded(old => ({ ...old, [entry.phase.title]: entry.open }))}>
              {entry.open ? <ChevronDown size={15} aria-hidden="true" /> : <ChevronRight size={15} aria-hidden="true" />}
              <strong>{entry.phase.title === 'Agents' ? labels.Agents : entry.phase.title}</strong>
            </button>
            {entry.phase.detail && <p className="caption">{entry.phase.detail}</p>}
            <PhaseBar phase={entry.phase} />
          </div> : <article className="workflow-agent" data-test="workflow-agent" data-key={entry.row.key} data-state={entry.row.state}>
            <header><strong>{entry.row.label}</strong><span className="workflow-status" data-state={entry.row.state}>{labels[stateKey(entry.row.state)]}</span>
              {controlled && (entry.row.state === 'queued' || entry.row.state === 'running') &&
                <button type="button" className="btn btn-quiet" onClick={() => {
                  if (window.confirm(`${entry.row.label}\n${labels['Skip permanently?']}`)) onSkip(run.run_id, entry.row.key);
                }}>{labels.Skip}</button>}
              {controlled && onSteer && hearing.has(entry.row.state) &&
                <button type="button" className="btn btn-quiet" disabled={saying !== null} aria-expanded={saying?.key === entry.row.key && saying.steer}
                  onClick={() => setSaying({ key: entry.row.key, steer: true })}>{labels['Say something to it']}</button>}
              {controlled && onReprompt && entry.row.state === 'queued' &&
                <button type="button" className="btn btn-quiet" disabled={saying !== null} aria-expanded={saying?.key === entry.row.key && !saying.steer}
                  onClick={() => setSaying({ key: entry.row.key, steer: false })}>{labels['Change the prompt']}</button>}
              {onOpenAgent && entry.row.session_id !== null &&
                <button type="button" className="btn btn-quiet" onClick={() => onOpenAgent(entry.row.key)}>{labels['Open the agent']}</button>}
            </header>
            <p className="caption workflow-agent-meta">
              {colonAfter(labels.Model)}{entry.row.model ?? '—'} · {colonAfter(labels.Steps)}{entry.row.steps} · {colonAfter(labels.Calls)}{entry.row.calls} · {colonAfter(labels.Took)}{words.duration(Math.max(0, (entry.row.ended_at ?? run.ended_at ?? now) - (entry.row.started_at ?? entry.row.queued_at)) / 1000)}
              {' · '}{words.label.trace.tokens(countOf(readOf(entry.row.usage), locale), countOf(entry.row.usage.output_tokens, locale))} · {colonAfter(labels.Cost)}{moneyText(entry.row.spent) || '—'}
            </p>
            <div className="workflow-agent-content" tabIndex={0}>
              {(entry.row.tool || entry.row.doing) && <p>{[entry.row.tool, entry.row.doing].filter(Boolean).join(' · ')}</p>}
              {entry.row.worktree && <p>{colonAfter(labels.Worktree)}<code>{entry.row.worktree}</code></p>}
              {entry.row.result !== null && <p><strong>{colonAfter(labels.Result)}</strong>{entry.row.result}</p>}
              {entry.row.why !== null && <p><strong>{colonAfter(labels.Why)}</strong>{workflowExplanation(entry.row.why, words.hint.workflows)}</p>}
              {entry.row.result === null && entry.row.why === null && !entry.row.tool && !entry.row.doing && !entry.row.worktree &&
                <p className="caption">{words.hint.workflows['Nothing is shown for this agent yet.']}</p>}
            </div>
          </article>}
        </div>)}
      </div>
    </div>
    {saying !== null && <SayForm key={`${saying.key}:${String(saying.steer)}`} steer={saying.steer} agent={said?.label ?? saying.key}
        enabled={controlled && !!said && (saying.steer ? hearing.has(said.state) : said.state === 'queued')}
        onCancel={() => setSaying(null)} onSend={text => {
          return saying.steer ? onSteer?.(run.run_id, saying.key, text) : onReprompt?.(run.run_id, saying.key, text);
        }} />}
  </section>;
}

export function RunTree(props: RunTreeProps & RunTreeControls) {
  return <Tree key={props.run.run_id} {...props} />;
}
