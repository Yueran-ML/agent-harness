import { useMemo, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import type { WorkflowAgent, WorkflowAgentState, WorkflowPhase } from '../../protocol';
import type { WorkflowsLabel } from '../../messages/workflows';
import { useWindowed } from '../../studio/useWindowed';
import { itemsIn } from '../../studio/windowing';
import { useWords } from '../locale';
import { PhaseBar, useRunClock } from './RunCard';
import { grouped, isLive, moneyText, rowsShown, stateKey, type RowFilter, type RunTreeProps } from './runs';

/** A phase heading and an agent each occupy one fixed slot in the scroll window. */
const ROW_HEIGHT = 152;
const terminal: ReadonlySet<WorkflowAgentState> = new Set(['done', 'failed', 'skipped', 'stopped', 'cached', 'interrupted']);
const filters: [RowFilter, WorkflowsLabel][] = [
  ['all', 'All'], ['running', 'Only running'], ['failed', 'Only failed'], ['waiting', 'Only waiting for you'],
];
type Entry = { kind: 'phase'; phase: WorkflowPhase; open: boolean }
  | { kind: 'agent'; row: WorkflowAgent };

function Tree({ run, rows, onSkip }: RunTreeProps) {
  const words = useWords();
  const labels = words.label.workflows;
  const [filter, setFilter] = useState<RowFilter>('all');
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const windowed = useWindowed();
  const now = useRunClock(isLive(run));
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
  const { from: first, to: last } = itemsIn(windowed, ROW_HEIGHT, entries.length);
  return <section className="workflow-tree" aria-label={labels.Agents} data-test="workflow-tree">
    <div className="workflow-filters" role="group" aria-label={labels.Agents}>
      {filters.map(([value, label]) => <button key={value} type="button" className="btn btn-quiet"
        aria-pressed={filter === value} onClick={() => {
          setFilter(value); setFolded({}); windowed.scrollTo(0);
        }}>{labels[label]}</button>)}
    </div>
    <div ref={windowed.ref} className="workflow-tree-window" data-test="workflow-tree-window"
      onScroll={windowed.onScroll} tabIndex={0} aria-label={labels.Phases}>
      <div className="workflow-tree-space" style={{ height: entries.length * ROW_HEIGHT }}>
        {entries.slice(first, last).map((entry, offset) => <div
          key={entry.kind === 'phase' ? `phase:${entry.phase.title}` : `agent:${entry.row.key}`}
          className="workflow-tree-slot" style={{ top: (first + offset) * ROW_HEIGHT, height: ROW_HEIGHT }}>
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
              {run.here && isLive(run) && run.status !== 'stopping' && (entry.row.state === 'queued' || entry.row.state === 'running') &&
                <button type="button" className="btn btn-quiet" onClick={() => onSkip(run.run_id, entry.row.key)}>{labels.Skip}</button>}
            </header>
            <p className="caption workflow-agent-meta">
              {labels.Model}: {entry.row.model ?? '—'} · {labels.Steps}: {entry.row.steps} · {labels.Calls}: {entry.row.calls} · {labels.Took}: {words.duration(Math.max(0, (entry.row.ended_at ?? run.ended_at ?? now) - (entry.row.started_at ?? entry.row.queued_at)) / 1000)}
              {' · '}{words.label.trace.tokens(String(entry.row.usage.input_tokens), String(entry.row.usage.output_tokens))} · {labels.Cost}: {moneyText(entry.row.spent) || '—'}
            </p>
            <div className="workflow-agent-content" tabIndex={0}>
              {(entry.row.tool || entry.row.doing) && <p>{[entry.row.tool, entry.row.doing].filter(Boolean).join(' · ')}</p>}
              {entry.row.worktree && <p>{labels.Worktree}: <code>{entry.row.worktree}</code></p>}
              {entry.row.result !== null && <p><strong>{labels.Result}: </strong>{entry.row.result}</p>}
              {entry.row.why !== null && <p><strong>{labels.Why}: </strong>{entry.row.why}</p>}
              {entry.row.result === null && entry.row.why === null && !entry.row.tool && !entry.row.doing && !entry.row.worktree &&
                <p className="caption">{words.hint.workflows['Nothing is shown for this agent yet.']}</p>}
            </div>
          </article>}
        </div>)}
      </div>
    </div>
  </section>;
}

export function RunTree(props: RunTreeProps) {
  return <Tree key={props.run.run_id} {...props} />;
}
